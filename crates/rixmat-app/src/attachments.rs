//! Files belong to a draft, not to whichever room is visible when a read completes.

use crate::reply_edit;
use crate::state::AppState;
use crate::theme::Colors;
use crate::view::controls::{Look, pressable};
use rixmat_sdk::{Action, Media};
use rune::tok::radius;
use rune::{
    ClipboardContent, ClipboardImage, Cursor, El, FileDialogError, FileDialogOptions, Icon, Image, SurfaceFit, Tx, col, el,
    icon, row, text,
};
use rune_kit::glyphs;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

static CLIP: Icon = Icon {
    name: "paperclip",
    view: 24.0,
    body: r#"<path d="M20 11 11 20a6 6 0 0 1-8-9l9-9a4 4 0 0 1 6 6l-9 9a2 2 0 0 1-3-3l8-8" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#,
};

#[derive(Default)]
pub(crate) struct Files {
    staged: HashMap<String, Vec<Staged>>,
    hovering: Option<String>,
    saves: Vec<(String, SaveTo)>,
    /// The built-in file list, open when the system has no file picker.
    pub(crate) browser: Option<crate::file_browser::Browser>,
    pub(crate) browser_path: rune::TextEdit,
    next_id: u64,
    pub(crate) session: u64,
}

struct Staged {
    id: u64,
    name: String,
    mime: &'static str,
    bytes: Option<Vec<u8>>,
    preview: Option<Image>,
}

impl Files {
    pub fn clear(&mut self) {
        *self = Self { next_id: self.next_id, session: self.session + 1, ..Default::default() };
    }

    pub fn forget(&mut self, key: &str) {
        self.staged.remove(key);
        if self.browser.as_ref().is_some_and(|b| b.draft == key) {
            self.browser = None;
        }
        if self.hovering.as_deref() == Some(key) {
            self.hovering = None;
        }
    }

    fn reserve(&mut self, key: &str, name: String) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        let mime = mime_guess::from_path(&name).first_raw().unwrap_or("application/octet-stream");
        self.staged.entry(key.to_owned()).or_default().push(Staged {
            id,
            name,
            mime,
            bytes: None,
            preview: None,
        });
        id
    }

    fn remove(&mut self, key: &str, id: u64) {
        if let Some(files) = self.staged.get_mut(key) {
            files.retain(|f| f.id != id);
            if files.is_empty() {
                self.staged.remove(key);
            }
        }
    }
}

/// Room IDs, root event IDs and popout window keys occupy distinct namespaces.
#[derive(Clone, Copy)]
pub(crate) enum Draft<'a> {
    Room,
    Thread,
    Popout(&'a str),
}

impl Draft<'_> {
    fn key<'s>(&'s self, s: &'s AppState) -> Option<&'s str> {
        match self {
            Self::Room => s.snap.active_room.as_deref(),
            Self::Thread => s.snap.active_thread.as_deref(),
            Self::Popout(key) => Some(key),
        }
    }

    pub fn row(self) -> &'static str {
        match self {
            Self::Room => "composer",
            Self::Thread => "thread-composer",
            Self::Popout(_) => "popout-composer",
        }
    }

    pub(crate) fn input(self) -> &'static str {
        match self {
            Self::Room => "draft-input",
            Self::Thread => "thread-input",
            Self::Popout(_) => "popout-input",
        }
    }

    pub fn drop_target(self, s: &AppState, pane: El) -> El {
        let Some(key) = self.key(s) else { return pane };
        let paste = key.to_owned();
        let hover = key.to_owned();
        let target = key.to_owned();
        let input = self.input();
        pane.on_paste_content(move |s: &mut AppState, content, tx| {
            if s.paste_image(&paste, content, tx) {
                tx.focus(input, false);
            }
        })
        .on_drop_hover(move |s: &mut AppState, over, _| {
            if over {
                s.files.hovering = Some(hover.clone());
            } else if s.files.hovering.as_ref() == Some(&hover) {
                s.files.hovering = None;
            }
        })
        .on_drop_files(move |s: &mut AppState, paths, tx| {
            s.files.hovering = None;
            s.stage_paths(&target, paths);
            tx.focus(input, false);
        })
    }

    pub fn hint(self, s: &AppState, t: Colors) -> Option<El> {
        let key = self.key(s)?;
        if s.files.hovering.as_deref() != Some(key) {
            return None;
        }
        let name = match self {
            Self::Room => s.snap.active_room_info()?.name.clone(),
            Self::Thread => "this thread".into(),
            Self::Popout(_) => "this conversation".into(),
        };
        Some(
            el().key("drop-hint")
                .w_full()
                .h(36.0)
                .center()
                .fill(t.accent.alpha(0.1))
                .child(text(format!("Drop to send to {name}")).font(t.label()).color(t.accent).truncate()),
        )
    }

    pub fn paste(self, s: &AppState, field: El) -> El {
        let Some(key) = self.key(s).map(str::to_owned) else { return field };
        field.on_input_paste(move |s: &mut AppState, content, tx| s.paste_image(&key, content, tx))
    }

    pub fn attach(self, s: &AppState, t: Colors) -> Option<El> {
        let key = self.key(s)?.to_owned();
        let input = self.input();
        let row = self.row();
        let window = matches!(self, Self::Popout(_)).then(|| key.clone());
        Some(
            button(format!("{}-attach", self.row()), "Attach files".into(), t)
                .w(22.0)
                .h(t.body().line_px())
                .child(icon(&CLIP, 16.0).color(t.text_secondary))
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    let session = s.files.session;
                    let key = key.clone();
                    let window = window.clone();
                    let options = FileDialogOptions { title: "Attach files".into(), ..Default::default() };
                    tx.open_files(options, move |s: &mut AppState, result, tx| {
                        if s.files.session != session {
                            return;
                        }
                        match result {
                            Ok(Some(paths)) => {
                                s.stage_paths(&key, &paths);
                                tx.focus(input, false);
                            }
                            Ok(None) => (),
                            Err(e) if portal_missing(&e) => {
                                s.open_browser(key.clone(), row, input, window.clone(), tx);
                            }
                            Err(e) => s.error = Some(format!("Cannot open file picker: {e}")),
                        }
                    });
                }),
        )
    }

    pub fn chips(self, s: &AppState, t: Colors) -> Option<El> {
        let key = self.key(s)?;
        let files = s.files.staged.get(key)?;
        let input = self.input();
        let thumb = 2.0 * t.label().line_px();
        let height = thumb + 2.0 * t.message_py();
        let gap = t.message_gap() + 2.0;
        let chips = files.iter().enumerate().map(|(i, file)| {
            let id = file.id;
            let target = key.to_owned();
            let remove = button(format!("{}-remove-{i}", self.row()), format!("Remove {}", file.name), t)
                .w(20.0)
                .h(22.0)
                .child(icon(&glyphs::CLOSE, 12.0).color(t.text_secondary))
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    s.files.remove(&target, id);
                    tx.focus(input, false);
                });
            let size = file.bytes.as_ref().map_or_else(|| "Reading…".into(), |b| size_label(b.len() as u64));
            let preview = file.preview.as_ref().filter(|image| image.error().is_none()).map(|image| {
                el().w(thumb).h(thumb).radius(radius::SM).pixels_fit(image.pixels(), SurfaceFit::Fill)
            });
            row()
                .key(format!("attachment-{id}"))
                .h(height)
                .gap(gap)
                .pl(6.0)
                .pr(3.0)
                .center_y()
                .radius(radius::SM)
                .fill(t.control_off)
                .children(preview)
                .child(file_label(&file.name, &size, t).max_w(112.0))
                .child(remove)
        });
        Some(
            row()
                .key(format!("{}-files", self.row()))
                .w_full()
                .h(height + gap)
                .gap(gap)
                .scroll_x()
                .children(chips),
        )
    }
}

/// A glyph button inside the composer frame, at the frame's line height.
fn button(key: String, label: String, t: Colors) -> El {
    pressable(&key, &label, Look::Ghost, t).help(label).px(0.0)
}

fn file_label(name: &str, size: &str, t: Colors) -> El {
    col()
        .shrink()
        .min_w(0.0)
        .child(text(name.to_owned()).font(t.label()).color(t.text).truncate_middle())
        .child(text(size.to_owned()).font(t.label()).color(t.text_secondary))
}

pub(crate) fn size_label(n: u64) -> String {
    match n {
        ..1000 => format!("{n} B"),
        1000..1_000_000 => format!("{:.1} KB", n as f64 / 1000.0),
        _ => format!("{:.1} MB", n as f64 / 1_000_000.0),
    }
}

/// A clipboard image type we can stage, and the extension to send it under; BMP goes as PNG.
fn pasted_type(mime: &str) -> Option<(String, &'static str)> {
    let ext = match mime.split(';').next()?.trim().to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" | "image/x-bmp" | "image/x-ms-bmp" => "png",
        _ => return None,
    };
    Some((mime.to_owned(), ext))
}

fn to_png(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let image = rune::ImageCache::new(std::sync::Arc::new(|| {})).load(bytes);
    image.wait().map_err(|e| format!("Couldn't read the pasted image: {e}"))?;
    image
        .to_rgba()
        .and_then(|(w, h, rgba)| ClipboardImage::from_rgba(w, h, &rgba))
        .map(|png| png.png().to_vec())
        .ok_or_else(|| "Couldn't convert the pasted image".to_owned())
}

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let meta = path.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Choose a regular file".into());
    }
    if meta.len() > limit {
        return Err(format!("Upload limit is {}", size_label(limit)));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

impl AppState {
    fn upload_limit(&self) -> u64 {
        self.snap.max_upload_size.unwrap_or(100_000_000)
    }

    pub(crate) fn stage_paths(&mut self, key: &str, paths: &[PathBuf]) {
        let limit = self.upload_limit();
        let jobs: Vec<_> = paths
            .iter()
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                (self.files.reserve(key, name), path.clone())
            })
            .collect();
        if let Some(handle) = self.handle.clone() {
            let key = key.to_owned();
            std::thread::spawn(move || {
                for (id, path) in jobs {
                    let result = read_file(&path, limit);
                    let key = key.clone();
                    handle.update(move |s, _| s.file_loaded(&key, id, result));
                }
            });
        } else {
            for (id, path) in jobs {
                self.file_loaded(key, id, read_file(&path, limit));
            }
        }
    }

    /// Rune decodes only a PNG into `content.image()`; WSLg offers Windows images as `image/bmp`
    /// alone, so other image types are read by MIME, and only when there's no text to paste.
    fn paste_image(&mut self, key: &str, content: &ClipboardContent, tx: &mut Tx) -> bool {
        if let Some(image) = content.image() {
            self.stage_bytes(key, "pasted-image.png", image.png().to_vec());
            return true;
        }
        if !content.files().is_empty() {
            self.stage_paths(key, content.files());
            return true;
        }
        if !content.text().trim().is_empty() {
            return false;
        }
        let Some((mime, ext)) = content.offered_types().iter().find_map(|t| pasted_type(t)) else {
            return false;
        };
        let id = self.files.reserve(key, format!("pasted-image.{ext}"));
        let key = key.to_owned();
        tx.read_clipboard_format(mime, move |s: &mut AppState, bytes, _| {
            let convert = ext == "png";
            let result = bytes.ok_or_else(|| "The clipboard no longer holds the image".to_owned());
            match s.handle.clone() {
                Some(handle) if convert => {
                    std::thread::spawn(move || {
                        let result = result.and_then(to_png);
                        handle.update(move |s, _| s.file_loaded(&key, id, result));
                    });
                }
                _ => s.file_loaded(&key, id, if convert { result.and_then(to_png) } else { result }),
            }
        });
        true
    }

    pub fn stage_bytes(&mut self, key: &str, name: &str, bytes: Vec<u8>) {
        let id = self.files.reserve(key, name.to_owned());
        self.file_loaded(key, id, Ok(bytes));
    }

    fn file_loaded(&mut self, key: &str, id: u64, result: Result<Vec<u8>, String>) {
        let limit = self.upload_limit();
        let Some(file) =
            self.files.staged.get_mut(key).and_then(|files| files.iter_mut().find(|f| f.id == id))
        else {
            return;
        };
        let error = match result {
            Ok(bytes) if bytes.len() as u64 <= limit => {
                if file.mime.starts_with("image/") {
                    file.preview = Some(self.images.decode(bytes.as_slice()));
                }
                file.bytes = Some(bytes);
                return;
            }
            Ok(_) => format!("Upload limit is {}", size_label(limit)),
            Err(e) => e,
        };
        self.error = Some(format!("{}: {error}", file.name));
        self.files.remove(key, id);
    }

    /// Returns true if the files handled this submit, including a refusal that leaves the draft intact.
    pub fn send_files(&mut self, draft: Draft<'_>) -> bool {
        let Some(key) = draft.key(self).map(str::to_owned) else { return false };
        let Some(files) = self.files.staged.get(&key) else { return false };
        let limit = self.upload_limit();
        for f in files {
            let Some(bytes) = &f.bytes else {
                self.error = Some(format!("Still reading {}. Send again when ready.", f.name));
                return true;
            };
            if bytes.len() as u64 > limit {
                self.error = Some(format!("{} exceeds the {} upload limit", f.name, size_label(limit)));
                return true;
            }
        }
        if !self.backend.can_dispatch(files.len()) {
            self.error = Some("Send queue full. Try again later or send fewer files at once.".into());
            return true;
        }
        let (room_id, thread_root, edit) = match draft {
            Draft::Room => (key.clone(), None, &mut self.draft),
            Draft::Thread => {
                let Some(room) = self.snap.active_room.clone() else { return true };
                (room, Some(key.clone()), &mut self.thread_draft)
            }
            Draft::Popout(_) => {
                let Some(p) = self.popouts.iter_mut().find(|p| p.key == key) else { return true };
                (p.target.room_id().to_owned(), p.target.thread_root().map(str::to_owned), &mut p.draft)
            }
        };
        let mut caption = edit.text.clone();
        edit.replace_text("");
        self.typing_stop();
        let surface = match draft {
            Draft::Room => reply_edit::room_surface(&key),
            Draft::Thread => reply_edit::thread_surface(&key),
            Draft::Popout(_) => key.clone(),
        };
        let mut in_reply_to = self.take_reply(&surface);
        for file in self.files.staged.remove(&key).unwrap_or_default() {
            let size = file.preview.as_ref().and_then(Image::size);
            self.backend.dispatch(Action::SendAttachment {
                room_id: room_id.clone(),
                thread_root: thread_root.clone(),
                filename: file.name,
                mime: file.mime.into(),
                bytes: file.bytes.unwrap_or_default(),
                width: size.map(|s| s[0]),
                height: size.map(|s| s[1]),
                body: std::mem::take(&mut caption),
                in_reply_to: in_reply_to.take(),
            });
        }
        self.refresh();
        true
    }
}

/// Where a download goes: a path the person chose, or a fresh name in Downloads.
enum SaveTo {
    Chosen(PathBuf),
    Downloads(String),
}

/// Rune reports a missing XDG portal only in its error text; there is no typed variant.
pub(crate) fn portal_missing(e: &FileDialogError) -> bool {
    e.0.contains("no XDG desktop portal")
}

/// The XDG Downloads folder, else `~/Downloads`, else home.
fn downloads_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let xdg = std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|dirs| {
        dirs.lines().find_map(|line| {
            let value = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?.trim().trim_matches('"');
            let path = match value.strip_prefix("$HOME") {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(value),
            };
            (path.is_absolute() && path != home).then_some(path)
        })
    });
    xdg.into_iter().chain([home.join("Downloads")]).find(|d| d.is_dir()).or(Some(home))
}

/// Writes `bytes` as `name` in `dir`, or as "name (2)" and so on, never replacing a file.
fn save_new(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    let name = Path::new(name);
    let stem = name.file_stem().map_or_else(|| "file".into(), |s| s.to_string_lossy().into_owned());
    let ext = name.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 1..1000 {
        let path =
            if n == 1 { dir.join(format!("{stem}{ext}")) } else { dir.join(format!("{stem} ({n}){ext}")) };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                return file.write_all(bytes).map(|()| path).map_err(|e| format!("Cannot save file: {e}"));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Cannot save file in {}: {e}", dir.display())),
        }
    }
    Err(format!("Cannot save file: too many copies of it in {}", dir.display()))
}

impl SaveTo {
    /// Writes the file; a save to Downloads answers where it went.
    fn write(self, bytes: &[u8]) -> Result<Option<PathBuf>, String> {
        match self {
            Self::Chosen(path) => {
                std::fs::write(path, bytes).map(|()| None).map_err(|e| format!("Cannot save file: {e}"))
            }
            Self::Downloads(name) => {
                let dir = downloads_dir().ok_or("Cannot save file: no home folder")?;
                save_new(&dir, &name, bytes).map(Some)
            }
        }
    }
}

fn safe_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().filter(|n| !n.is_empty() && *n != "." && *n != "..").unwrap_or("file")
}

pub(crate) fn file_row(
    s: &AppState,
    m: &rixmat_sdk::Message,
    url: &str,
    name: &str,
    size: Option<u64>,
    t: Colors,
) -> El {
    let filename = name.to_owned();
    let saving = s.files.saves.iter().any(|(u, _)| u == url);
    let url = url.to_owned();
    let size = size.map(size_label).unwrap_or_default();
    let mut tile = row()
        .key(format!("file-{}", m.id))
        .max_w(240.0)
        .center_y()
        .gap(t.feed_gap())
        .px(10.0)
        .py(t.message_py() + 2.0)
        .radius(radius::SM)
        .fill(t.control_off)
        .child(icon(&CLIP, 16.0).color(t.text_secondary))
        .child(file_label(name, &size, t).grow(1.0));
    if m.acknowledged() && !saving {
        tile = tile
            .child(text("Save").font(t.label()).color(t.accent))
            .label(format!("Save {}", safe_name(&filename)))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .hover_fill(t.hover)
            .press_fill(t.press)
            .on_press(move |s: &mut AppState, tx: &mut Tx| {
                s.save_file(&url, &filename, tx);
            });
    } else if saving {
        tile = tile.child(text("Saving…").font(t.label()).color(t.text_secondary));
    }
    col().w_full().gap(t.message_gap()).child(tile).children(
        (name != m.body)
            .then(|| text(m.body.clone()).font(t.body()).color(t.text).wrap().w_full().selectable(true)),
    )
}

impl AppState {
    pub fn save_file(&self, url: &str, filename: &str, tx: &mut Tx) {
        let session = self.files.session;
        let url = url.to_owned();
        let name = safe_name(filename).to_owned();
        let options =
            FileDialogOptions { title: "Save file".into(), file_name: Some(name.clone()), ..Default::default() };
        tx.save_file(options, move |s: &mut AppState, result, _| {
            if s.files.session != session {
                return;
            }
            match result {
                Ok(Some(path)) => s.save_to(url, SaveTo::Chosen(path)),
                Ok(None) => (),
                Err(e) if portal_missing(&e) => s.save_to(url, SaveTo::Downloads(name)),
                Err(e) => s.error = Some(format!("Cannot open save dialog: {e}")),
            }
        });
    }

    fn save_to(&mut self, url: String, to: SaveTo) {
        self.files.saves.push((url, to));
        self.finish_saves();
    }

    pub fn finish_saves(&mut self) {
        let session = self.files.session;
        let mut done = Vec::new();
        for (url, to) in std::mem::take(&mut self.files.saves) {
            match self.backend.media(&url) {
                Media::Loading => self.files.saves.push((url, to)),
                Media::Failed(e) => self.error = Some(e),
                Media::Ready(bytes) => done.push((to, bytes)),
            }
        }
        for (to, bytes) in done {
            let Some(handle) = self.handle.clone() else {
                self.saved(to.write(&bytes));
                continue;
            };
            std::thread::spawn(move || {
                let result = to.write(&bytes);
                handle.update(move |s, _| {
                    if s.files.session == session {
                        s.saved(result);
                    }
                });
            });
        }
    }

    fn saved(&mut self, result: Result<Option<PathBuf>, String>) {
        match result {
            Ok(Some(path)) => self.notice = Some(format!("Saved to {}", path.display())),
            Ok(None) => (),
            Err(e) => self.error = Some(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rixmat_sdk::MessageKind;

    fn clipboard() -> ClipboardContent {
        let png = include_bytes!("../../rixmat-sdk/assets/avatar-design.png");
        ClipboardContent::new("fallback").with_image(ClipboardImage::from_png(png.as_slice()).unwrap())
    }

    #[test]
    fn chips_and_saved_files_follow_appearance() {
        let mut s = AppState::default();
        s.stage_bytes("r-general", "sent.txt", vec![1]);
        s.send_main();
        let row = format!("file-{}", s.snap.messages.last().unwrap().id);
        s.stage_bytes("r-general", "draft.txt", vec![2]);
        let mut rt = Runtime::new(s, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        let heights =
            |rt: &Runtime<AppState>| ["composer-files", row.as_str()].map(|key| rect(rt, key).unwrap()[3]);
        let normal = heights(&rt);
        open_settings(&mut rt);
        rt.click("settings-appearance");
        rt.click("density-compact");
        rt.click("settings-close");
        let compact = heights(&rt);
        assert!(compact[0] < normal[0] && compact[1] < normal[1]);
        open_settings(&mut rt);
        rt.click("settings-appearance");
        rt.click("text-size-16");
        rt.click("settings-close");
        let large = heights(&rt);
        assert!(large[0] > compact[0] && large[1] > compact[1]);
    }

    #[test]
    fn pick_several_remove_one_and_save_a_sent_file() {
        let mut rt = sized_rt(480.0, 400.0);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "abc").unwrap();
        let before = rt.state.snap.messages.len();
        rt.click("composer-attach");
        assert!(rt.file_dialog_multiple());
        rt.resolve_file_dialog_files(Some(vec![path.clone(), path])).unwrap();
        rt.frame(0.1);
        assert!(rt.find("composer-remove-1").is_some());
        assert_eq!(rt.state.snap.messages.len(), before);
        rt.click("composer-remove-0");
        assert!(rt.find("composer-remove-1").is_none());
        assert_eq!(rt.presented_focus_key(), Some("draft-input"));
        rt.paste("for tomorrow");
        rt.frame(0.2);
        rt.paste_content(clipboard());
        rt.frame(0.3);
        assert_eq!(rt.state.draft.text, "for tomorrow");
        press(&mut rt, Key::Enter, Mods::NONE);
        let messages = &rt.state.snap.messages[before..];
        assert_eq!(messages.len(), 2);
        assert!(
            matches!(&messages[0].kind, MessageKind::File { filename, size: Some(3), .. } if filename == "notes.txt")
        );
        assert_eq!(messages[0].body, "for tomorrow");
        assert_eq!(messages[1].body, "pasted-image.png");
        assert!(matches!(&messages[1].kind, MessageKind::Image { mime: Some(m), .. } if m == "image/png"));
        assert!(rt.state.draft.text.is_empty() && rt.find("composer-files").is_none());
        let key = format!("file-{}", messages[0].id);
        rt.click(&key);
        assert_eq!(rt.file_dialog().unwrap().1.file_name.as_deref(), Some("notes.txt"));
        let saved = dir.path().join("saved");
        rt.resolve_file_dialog(Some(saved.clone())).unwrap();
        rt.frame(0.4);
        assert_eq!(std::fs::read(saved).unwrap(), b"abc");
    }

    #[test]
    fn saving_to_downloads_never_replaces_a_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cat.jpg"), b"old").unwrap();
        let second = save_new(dir.path(), "cat.jpg", b"new").unwrap();
        let third = save_new(dir.path(), "cat.jpg", b"newer").unwrap();
        assert_eq!(second, dir.path().join("cat (2).jpg"));
        assert_eq!(third, dir.path().join("cat (3).jpg"));
        assert_eq!(std::fs::read(dir.path().join("cat.jpg")).unwrap(), b"old");
        let mut s = AppState::default();
        s.saved(Ok(Some(second)));
        assert!(s.error.is_none() && s.notice.as_deref().is_some_and(|n| n.ends_with("cat (2).jpg")));
    }

    #[test]
    fn drop_targets_the_thread_and_follows_its_draft() {
        let mut rt = app_rt();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"data").unwrap();
        let paths = vec![file.path().to_owned()];
        let room = rt.find("feed-scroll");
        rt.drag_files(paths.clone(), room);
        rt.frame(0.1);
        assert!(rt.find("drop-hint").is_some());
        text_at(&rt, "Drop to send to #general");
        let thread = rt.find("thread-scroll");
        rt.drop_files(paths, thread);
        rt.frame(0.2);
        assert!(rt.find("drop-hint").is_none() && rt.find("composer-files").is_none());
        assert!(rt.find("thread-composer-files").is_some());
        rt.click("open-thread-m1");
        assert!(rt.find("thread-composer-files").is_none());
        rt.click("open-thread-m2");
        assert!(rt.find("thread-composer-files").is_some());
        rt.click("send-thread");
        let sent = rt.state.snap.messages.last().unwrap();
        assert_eq!(sent.thread_root.as_deref(), Some("m2"));
        assert!(matches!(sent.kind, MessageKind::File { size: Some(4), .. }));
    }

    #[test]
    fn images_stay_with_the_room_and_leave_with_the_account() {
        let mut rt = app_rt();
        rt.click("draft-input");
        rt.paste_content(clipboard());
        rt.frame(0.1);
        assert!(rt.find("composer-files").is_some());
        rt.click("room-r-design");
        assert!(rt.find("composer-files").is_none());
        rt.click("room-r-general");
        assert!(rt.find("composer-files").is_some());
        sign_out(&mut rt);
        assert!(rt.state.files.staged.is_empty());
    }

    /// A 2×1 32-bit `BI_BITFIELDS` bitmap, the shape WSLg hands over for a Windows image.
    fn wslg_bmp() -> Vec<u8> {
        let le = |n: u32| n.to_le_bytes();
        let mut b = b"BM".to_vec();
        b.extend(le(66 + 8));
        b.extend([0; 4]);
        b.extend(le(66));
        b.extend(le(40));
        b.extend(le(2));
        b.extend(le(1));
        b.extend([1, 0, 32, 0]);
        b.extend(le(3));
        b.extend(le(8));
        b.extend([0; 16]);
        for mask in [0x00ff_0000, 0x0000_ff00, 0x0000_00ff] {
            b.extend(le(mask));
        }
        b.extend([0, 0, 255, 0, 255, 0, 0, 0]);
        b
    }

    /// Ctrl-V into the focused room composer with `offer` on the clipboard, then sends.
    fn paste_and_send(offer: rune::ClipboardOffer) -> Runtime<AppState> {
        let mut rt = app_rt();
        let board = rune::clipboard::memory();
        board.set_offer(offer);
        rt.use_clipboard(&board);
        rt.click("draft-input");
        press(&mut rt, Key::Command('v'), Mods::CMD);
        for i in 0..200 {
            let files = rt.state.files.staged.values().flatten();
            let staged = !rt.state.files.staged.is_empty() && files.clone().all(|f| f.bytes.is_some());
            if staged || !rt.state.draft.text.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            rt.frame(1.0 + f64::from(i) / 60.0);
        }
        rt
    }

    fn sent(rt: &mut Runtime<AppState>) -> rixmat_sdk::Message {
        assert!(rt.find("composer-files").is_some());
        let before = rt.state.snap.messages.len();
        press(rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.messages.len(), before + 1);
        rt.state.snap.messages.last().unwrap().clone()
    }

    #[test]
    fn pastes_a_windows_bitmap_as_png() {
        let mut rt = paste_and_send(
            rune::ClipboardOffer::new().mime("text/html", "<img>").mime("image/bmp", wslg_bmp()),
        );
        let png = rt.state.files.staged.values().flatten().next().unwrap().bytes.clone().unwrap();
        let rgba = rune::image::png_rgba8(&png).unwrap();
        assert_eq!(rgba.dimensions(), (2, 1));
        assert_eq!(rgba.get_pixel(0, 0).0, [255, 0, 0, 255]);
        let msg = sent(&mut rt);
        assert_eq!(msg.body, "pasted-image.png");
        assert!(matches!(&msg.kind, MessageKind::Image { mime: Some(m), .. } if m == "image/png"));
        assert!(rt.state.draft.text.is_empty());
    }

    #[test]
    fn pastes_a_jpeg_as_it_is() {
        let jpeg = include_bytes!("../../rixmat-sdk/assets/sunset.jpg").to_vec();
        let mut rt = paste_and_send(rune::ClipboardOffer::new().mime("image/jpeg", jpeg.clone()));
        assert_eq!(rt.state.files.staged.values().flatten().next().unwrap().bytes.as_ref(), Some(&jpeg));
        let msg = sent(&mut rt);
        assert_eq!(msg.body, "pasted-image.jpg");
        assert!(matches!(&msg.kind, MessageKind::Image { mime: Some(m), .. } if m == "image/jpeg"));
    }

    #[test]
    fn pastes_a_file_copied_in_a_file_manager() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cat.jpg");
        std::fs::write(&path, include_bytes!("../../rixmat-sdk/assets/sunset.jpg")).unwrap();
        let offer = rune::ClipboardOffer::new()
            .mime("text/uri-list", format!("file://{}\r\n", path.display()))
            .text(path.to_string_lossy());
        let mut rt = paste_and_send(offer);
        let msg = sent(&mut rt);
        assert_eq!(msg.body, "cat.jpg");
        assert!(matches!(&msg.kind, MessageKind::Image { mime: Some(m), .. } if m == "image/jpeg"));
    }

    #[test]
    fn text_beside_a_bitmap_still_pastes_as_text() {
        let rt = paste_and_send(rune::ClipboardOffer::new().text("A1\tB1").mime("image/bmp", wslg_bmp()));
        assert!(rt.state.files.staged.is_empty());
        assert_eq!(rt.state.draft.text, "A1\tB1");
    }

    #[test]
    fn refuses_oversized_files_before_reading_them() {
        let mut rt = app_rt();
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(100_000_001).unwrap();
        rt.drop_files(vec![file.path().to_owned()], rt.find("feed-scroll"));
        rt.frame(0.1);
        assert!(rt.state.files.staged.is_empty());
        assert!(rt.find("error-bar").is_some());
        assert!(rt.state.error().unwrap().contains("100.0 MB"));
    }
}
