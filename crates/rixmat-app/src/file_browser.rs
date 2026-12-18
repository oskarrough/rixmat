//! A small file list above the composer, for attaching when the system has no file picker
//! (no XDG desktop portal). Drag-and-drop and paste stay the other routes.

use crate::state::AppState;
use crate::theme::Colors;
use crate::view::controls::{field, icon_btn, row_btn};
use rune::tok::radius;
use rune::{Align, El, ScrollSpec, Side, TextEdit, Tx, col, hairline, icon, row, text};
use rune_kit::glyphs;
use std::path::{Path, PathBuf};

pub(crate) const PATH_KEY: &str = "file-browser-path";
/// More entries than anyone scrolls through; type the path instead.
const MAX_ENTRIES: usize = 500;
const WIDTH: f32 = 380.0;

pub(crate) struct Browser {
    /// The draft the file goes to.
    pub(crate) draft: String,
    row: &'static str,
    input: &'static str,
    /// The popout window it opened in, or `None` for the main window.
    window: Option<String>,
    dir: PathBuf,
    entries: Vec<Entry>,
    error: Option<String>,
}

struct Entry {
    name: String,
    folder: bool,
}

impl Browser {
    /// Lists `dir`; on success answers the path field's new text.
    fn enter(&mut self, dir: PathBuf) -> Option<String> {
        match list(&dir) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
                let text = with_slash(&dir);
                self.dir = dir;
                Some(text)
            }
            Err(e) => {
                self.error = Some(format!("Cannot open {}: {e}", dir.display()));
                None
            }
        }
    }

    /// What the path field names: a folder to enter or a file to attach.
    fn typed(&self, text: &str) -> PathBuf {
        let text = text.trim();
        let text = text.strip_prefix("file://").unwrap_or(text);
        let path = match text.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => std::env::var_os("HOME")
                .map_or_else(|| PathBuf::from(text), |h| PathBuf::from(h).join(rest.trim_start_matches('/'))),
            _ => PathBuf::from(text),
        };
        if path.is_absolute() { path } else { self.dir.join(path) }
    }
}

fn with_slash(dir: &Path) -> String {
    let s = dir.display().to_string();
    if s.ends_with('/') { s } else { format!("{s}/") }
}

/// Folders first, then files, each by name; hidden ones left out.
fn list(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (!name.starts_with('.')).then(|| Entry { folder: e.path().is_dir(), name })
        })
        .collect();
    entries.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    entries.truncate(MAX_ENTRIES);
    Ok(entries)
}

impl AppState {
    /// Opens the list in home, for the draft `draft` whose composer is `row`.
    pub(crate) fn open_browser(
        &mut self,
        draft: String,
        row: &'static str,
        input: &'static str,
        window: Option<String>,
        tx: &mut Tx,
    ) {
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        let b = Browser { draft, row, input, window, dir: home.clone(), entries: Vec::new(), error: None };
        self.files.browser = Some(b);
        self.browse_to(home, tx);
    }

    fn browse_to(&mut self, path: PathBuf, tx: &mut Tx) {
        let Some(b) = &mut self.files.browser else { return };
        if path.is_dir() {
            if let Some(text) = b.enter(path) {
                self.files.browser_path = TextEdit::new(text);
            }
            tx.focus(PATH_KEY, false);
        } else if path.is_file() {
            let (draft, input) = (b.draft.clone(), b.input);
            self.files.browser = None;
            self.stage_paths(&draft, &[path]);
            tx.focus(input, false);
        } else {
            b.error = Some(format!("Nothing at {}", path.display()));
        }
    }

    fn close_browser(&mut self, tx: &mut Tx) {
        if let Some(b) = self.files.browser.take() {
            tx.focus(b.input, false);
        }
    }
}

/// The list above its composer, while open in this window. Attach at the window's root.
pub(crate) fn popover(s: &AppState, window: Option<&str>, t: Colors) -> Option<El> {
    let b = s.files.browser.as_ref().filter(|b| b.window.as_deref() == window)?;
    let up = b.dir.parent().map(Path::to_path_buf);
    let header = row()
        .w_full()
        .padding(8.0)
        .gap(6.0)
        .center_y()
        .children(up.map(|parent| {
            icon_btn("file-browser-up", &glyphs::CHEVRON_UP, None, "Up a folder", false, t)
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.browse_to(parent.clone(), tx))
        }))
        .child(
            field(&s.files.browser_path, PATH_KEY, "Path", "Type or paste a path".into(), t)
                .grow(1.0)
                .on_edit(|s: &mut AppState| &mut s.files.browser_path)
                .on_submit(|s: &mut AppState, tx: &mut Tx| {
                    let text = &s.files.browser_path.text;
                    if let Some(path) = s.files.browser.as_ref().map(|b| b.typed(text)) {
                        s.browse_to(path, tx);
                    }
                })
                .on_escape(|s: &mut AppState, tx: &mut Tx| s.close_browser(tx)),
        );
    let rows = b.entries.iter().enumerate().map(|(i, e)| {
        let path = b.dir.join(&e.name);
        let glyph = if e.folder { &glyphs::FOLDER } else { &glyphs::FILE };
        row_btn(&format!("file-browser-{i}"), &e.name, false, t)
            .py(5.0)
            .child(icon(glyph, t.body().size).color(t.text_secondary))
            .child(text(e.name.clone()).font(t.body()).color(t.text).grow(1.0).shrink().truncate())
            .on_press(move |s: &mut AppState, tx: &mut Tx| s.browse_to(path.clone(), tx))
    });
    let note = |label: String, color| text(label).font(t.label()).color(color).px(12.0).py(6.0).w_full().wrap();
    Some(
        col()
            .key("file-browser")
            .label("Attach a file")
            .w(WIDTH)
            .radius(radius::MD)
            .fill(t.card)
            .border(1.0, t.card_border)
            .shadow(6.0, 20.0, t.scrim())
            .clip_corners([radius::MD; 4])
            .anchored_fit(format!("{}-frame", b.row), Side::Top, Align::Start, 8.0)
            .hit()
            .on_escape(|s: &mut AppState, tx: &mut Tx| s.close_browser(tx))
            .on_any_press(|s: &mut AppState, _, p, tx| {
                if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                    s.close_browser(tx);
                } else {
                    tx.live_only();
                }
            })
            .child(header)
            .children(b.error.clone().map(|e| note(e, t.danger)))
            .child(hairline(t.card_border))
            .child(
                col()
                    .key("file-browser-list")
                    .w_full()
                    .max_h(280.0)
                    .shrink()
                    .min_h(0.0)
                    .padding(4.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .children(rows)
                    .children(b.entries.is_empty().then(|| note("Empty folder".into(), t.text_secondary))),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn walks_folders_and_attaches_a_typed_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("photos")).unwrap();
        std::fs::write(dir.path().join("photos/cat.txt"), b"meow").unwrap();
        std::fs::write(dir.path().join(".hidden"), b"").unwrap();
        let mut rt = rt();
        let key = rt.state.snap.active_room.clone().unwrap();
        rt.state.files.browser = Some(Browser {
            draft: key.clone(),
            row: "composer",
            input: "draft-input",
            window: None,
            dir: PathBuf::new(),
            entries: Vec::new(),
            error: None,
        });
        let start = dir.path().to_path_buf();
        rt.update(move |s, tx| s.browse_to(start, tx));
        rt.frame(0.1);
        assert_eq!(rt.state.files.browser.as_ref().unwrap().entries.len(), 1);
        rt.click("file-browser-0");
        rt.frame(0.2);
        assert_eq!(rt.state.files.browser.as_ref().unwrap().entries[0].name, "cat.txt");
        rt.click("file-browser-up");
        rt.frame(0.3);
        assert_eq!(rt.state.files.browser.as_ref().unwrap().dir, dir.path());
        assert_eq!(rt.presented_focus_key(), Some(PATH_KEY));
        type_text(&mut rt, "photos/cat.txt");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.state.files.browser.is_none());
        assert!(rt.find("composer-remove-0").is_some());
        assert_eq!(rt.presented_focus_key(), Some("draft-input"));
    }
}
