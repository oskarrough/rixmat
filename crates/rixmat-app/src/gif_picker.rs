//! `/gif` in a composer: a popover above it that searches as you type, shows a
//! grid of animated previews, and sends the chosen GIF as an attachment.

use crate::fake_gif;
use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::gif::{self, GifClient, GifResult, parse_gif_command};
use rixmat_sdk::{Action, AuthState};
use rune::tok::radius;
use rune::{
    Align, Color, Cursor, El, Image, Key, KeyEvent, ScrollSpec, Side, SurfaceFit, Tx, col, el, hairline, row,
    spacer, text,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How many results a search asks for.
const LIMIT: usize = 24;
const COLS: usize = 4;
const TILE: (f32, f32) = (104.0, 78.0);
const GAP: f32 = 6.0;
/// Quiet time after the last keystroke before a search goes out.
const DEBOUNCE: Duration = Duration::from_millis(250);
/// The size of a fake pick, as sent; previews are smaller.
const FAKE_SENT: (u16, u16) = (240, 160);

/// Which composer the picker belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Composer {
    #[default]
    Main,
    Thread,
}

impl Composer {
    fn input_key(self) -> &'static str {
        match self {
            Self::Main => "draft-input",
            Self::Thread => "thread-input",
        }
    }

    /// The field's frame, which the popover sits above.
    fn frame_key(self) -> &'static str {
        match self {
            Self::Main => "composer-frame",
            Self::Thread => "thread-composer-frame",
        }
    }
}

#[derive(Default)]
pub struct GifPicker {
    composer: Composer,
    query: String,
    phase: Phase,
    selected: usize,
    source: Source,
    /// The composer and draft Escape closed the picker on; it stays shut until that draft changes.
    dismissed: Option<(Composer, String)>,
    previews: HashMap<String, Preview>,
}

#[derive(Default)]
enum Phase {
    #[default]
    Closed,
    /// Open with nothing typed after `/gif`.
    Hint,
    /// `id` tells this search's answer from a late one for an earlier search.
    Searching {
        id: u64,
    },
    Results(Vec<GifResult>),
    Failed(String),
}

/// Where results come from, said in the popover's footer.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Source {
    #[default]
    Samples,
    Keyless,
    Giphy,
}

enum Preview {
    Loading,
    Ready(Image),
    Failed,
}

/// Where a picked GIF goes, fixed at the pick: the download can land after the
/// person has moved to another room or signed in as someone else.
struct Target {
    user_id: String,
    room_id: String,
    thread_root: Option<String>,
}

/// The newest search; an older one still waiting out its debounce gives up.
static LATEST: AtomicU64 = AtomicU64::new(0);

impl GifPicker {
    pub fn is_open(&self) -> bool {
        !matches!(self.phase, Phase::Closed)
    }

    /// Moves the selection, as the arrows do.
    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.results().len().saturating_sub(1));
    }

    #[cfg(test)]
    pub fn selected(&self) -> usize {
        self.selected
    }

    fn results(&self) -> &[GifResult] {
        match &self.phase {
            Phase::Results(r) => r,
            _ => &[],
        }
    }

    /// Closes the picker and drops its previews.
    fn close(&mut self) {
        *self = Self { dismissed: self.dismissed.take(), ..Self::default() };
    }
}

impl AppState {
    fn composer_draft(&mut self, composer: Composer) -> &mut rune::TextEdit {
        match composer {
            Composer::Main => &mut self.draft,
            Composer::Thread => &mut self.thread_draft,
        }
    }

    /// Opens, updates or closes the picker to follow what the composer now says.
    pub fn gif_draft_changed(&mut self, composer: Composer) {
        let text = self.composer_draft(composer).text.clone();
        let Some(query) = parse_gif_command(&text).map(str::to_owned) else {
            if self.gifs.composer == composer {
                self.gifs.dismissed = None;
                self.gifs.close();
            }
            return;
        };
        if self.gifs.dismissed.as_ref().is_some_and(|(c, t)| *c == composer && *t == text) {
            return;
        }
        self.gifs.dismissed = None;
        if self.gifs.is_open() && self.gifs.composer == composer && self.gifs.query == query {
            return;
        }
        if self.gifs.composer != composer {
            self.gifs.close();
        }
        self.gifs.composer = composer;
        self.gifs.selected = 0;
        if query.is_empty() {
            self.gifs.query = query;
            self.gifs.phase = Phase::Hint;
        } else {
            self.search_gifs(&query);
        }
    }

    /// Starts a search after the debounce; without a live app handle (fake or
    /// headless) it answers at once with sample GIFs.
    pub fn search_gifs(&mut self, query: &str) {
        self.gifs.query = query.to_owned();
        let Some(handle) = self.handle.clone() else {
            self.gifs.source = Source::Samples;
            let results = fake_results(query);
            for r in &results {
                if self.gifs.previews.contains_key(&r.id) {
                    continue;
                }
                if let Some(n) = fake_index(&r.preview_url) {
                    let image = self.images.decode(fake_gif::sample(n, 96, 72));
                    self.gifs.previews.insert(r.id.clone(), Preview::Ready(image));
                }
            }
            self.gifs.phase = Phase::Results(results);
            return;
        };
        let client = GifClient::from_env();
        self.gifs.source = if client.keyless() { Source::Keyless } else { Source::Giphy };
        let id = LATEST.fetch_add(1, Ordering::Relaxed) + 1;
        self.gifs.phase = Phase::Searching { id };
        let q = query.to_owned();
        gif::in_background(
            async move {
                // This thread is the search's own, so blocking it is the debounce.
                std::thread::sleep(DEBOUNCE);
                if LATEST.load(Ordering::Relaxed) != id {
                    return Ok(None);
                }
                let start = std::time::Instant::now();
                let result = client.search(&q, LIMIT, 0).await;
                rixmat_obs::record("gif_search", start.elapsed(), result.is_err());
                result.map(Some)
            },
            move |result| {
                // `None`: a newer keystroke took over during the debounce.
                if let Some(result) = result.transpose() {
                    handle.update(move |s: &mut AppState, _| s.gifs_found(id, result));
                }
            },
        );
    }

    /// The answer to search `id`. Ignored, good or bad, once the picker closed
    /// or a newer search took over, so a late failure can't clear newer results.
    fn gifs_found(&mut self, id: u64, result: Result<Vec<GifResult>, String>) {
        if !matches!(&self.gifs.phase, Phase::Searching { id: open } if *open == id) {
            return;
        }
        self.gifs.selected = 0;
        match result {
            Ok(results) => {
                self.gifs.previews.retain(|id, _| results.iter().any(|r| r.id == *id));
                self.fetch_previews(&results);
                self.gifs.phase = Phase::Results(results);
            }
            Err(e) => self.gifs.phase = Phase::Failed(e),
        }
    }

    fn fetch_previews(&mut self, results: &[GifResult]) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let mut wanted = Vec::new();
        for r in results {
            if !self.gifs.previews.contains_key(&r.id) {
                self.gifs.previews.insert(r.id.clone(), Preview::Loading);
                wanted.push((r.id.clone(), r.preview_url.clone()));
            }
        }
        if wanted.is_empty() {
            return;
        }
        gif::fetch_each(GifClient::from_env(), wanted, move |id, bytes| {
            handle.update(move |s: &mut AppState, _| s.preview_landed(&id, bytes))
        });
    }

    /// A preview download finished; kept only if the picker still waits for it.
    fn preview_landed(&mut self, id: &str, bytes: Result<Vec<u8>, String>) {
        let Some(slot @ Preview::Loading) = self.gifs.previews.get_mut(id) else {
            return;
        };
        *slot = match bytes {
            Ok(bytes) => Preview::Ready(self.images.decode(bytes)),
            Err(_) => Preview::Failed,
        };
    }

    /// Enter or Send on a `/gif` draft: sends the selected GIF, or reopens a
    /// dismissed picker. The command text itself never goes out.
    pub fn gif_submit(&mut self, composer: Composer) {
        if self.gifs.is_open() && self.gifs.composer == composer {
            if !self.gifs.results().is_empty() {
                self.pick_gif(self.gifs.selected);
            }
            return;
        }
        self.gifs.dismissed = None;
        self.gif_draft_changed(composer);
    }

    /// Up/Down, Tab, Enter and Escape while the picker is open over `composer`;
    /// Left and Right stay with the text field.
    pub fn gif_key(&mut self, composer: Composer, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.gifs.is_open() || self.gifs.composer != composer || ev.mods.cmd || ev.mods.ctrl {
            return false;
        }
        let n = self.gifs.results().len();
        let step: isize = match ev.key {
            Key::Escape => {
                let text = self.composer_draft(composer).text.clone();
                self.gifs.close();
                self.gifs.dismissed = Some((composer, text));
                return true;
            }
            Key::Enter => {
                self.gif_submit(composer);
                return true;
            }
            Key::Tab if ev.mods.shift => -1,
            Key::Tab => 1,
            Key::Up => -(COLS as isize),
            Key::Down => COLS as isize,
            _ => return false,
        };
        if n == 0 {
            return true;
        }
        let next = (self.gifs.selected as isize + step).clamp(0, n as isize - 1) as usize;
        self.gifs.selected = next;
        tx.scroll_into_view(format!("gif-{next}"));
        true
    }

    fn pick_gif(&mut self, index: usize) {
        let composer = self.gifs.composer;
        let Some(gif) = self.gifs.results().get(index).cloned() else {
            return;
        };
        let Some(room_id) = self.snap.active_room.clone() else {
            return;
        };
        let thread_root = match composer {
            Composer::Main => None,
            Composer::Thread => match self.snap.active_thread.clone() {
                Some(root) => Some(root),
                None => return,
            },
        };
        self.gifs.dismissed = None;
        self.gifs.close();
        self.composer_draft(composer).replace_text("");
        let target = Target { user_id: self.snap.user_id.clone(), room_id, thread_root };
        if let Some(n) = fake_index(&gif.original_url) {
            return self.send_gif(target, gif, fake_gif::sample(n, FAKE_SENT.0, FAKE_SENT.1));
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let url = gif.original_url.clone();
        gif::in_background(async move { GifClient::from_env().fetch_bytes(&url).await }, move |bytes| {
            handle.update(move |s: &mut AppState, _| match bytes {
                Ok(bytes) => s.send_gif(target, gif, bytes),
                Err(e) => s.error = Some(e),
            })
        });
    }

    /// Sends to the picked room and thread, unless the account that picked it is gone.
    fn send_gif(&mut self, target: Target, gif: GifResult, bytes: Vec<u8>) {
        if self.snap.auth != AuthState::SignedIn || self.snap.user_id != target.user_id {
            return;
        }
        let body = if gif.alt_text.is_empty() { gif.title.clone() } else { gif.alt_text.clone() };
        self.dispatch(Action::SendAttachment {
            room_id: target.room_id,
            filename: format!("{}.gif", gif.id),
            mime: "image/gif".into(),
            bytes,
            width: gif.width,
            height: gif.height,
            body,
            thread_root: target.thread_root,
            in_reply_to: None,
        });
    }
}

const FAKE_URL: &str = "fake-gif:";

fn fake_index(url: &str) -> Option<usize> {
    url.strip_prefix(FAKE_URL)?.parse().ok()
}

fn fake_results(query: &str) -> Vec<GifResult> {
    [
        "dancing",
        "thumbs up",
        "mind blown",
        "high five",
        "slow clap",
        "nodding",
        "shrug",
        "party",
        "facepalm",
        "wave",
        "yes!",
        "nope",
    ]
    .iter()
    .enumerate()
    .map(|(i, what)| GifResult {
        id: format!("fake{i}"),
        title: format!("{query} {what}"),
        alt_text: format!("{query} {what}"),
        preview_url: format!("{FAKE_URL}{i}"),
        original_url: format!("{FAKE_URL}{i}"),
        width: Some(u32::from(FAKE_SENT.0)),
        height: Some(u32::from(FAKE_SENT.1)),
        size: None,
    })
    .collect()
}

/// The picker above its composer, or nothing while it's closed. Attach at the root.
pub fn popover(s: &AppState, t: Colors) -> Option<El> {
    let p = &s.gifs;
    let thread_shown = s.snap.active_thread.is_some();
    if !p.is_open() || (p.composer == Composer::Thread && !thread_shown) {
        return None;
    }
    let width = TILE.0 * COLS as f32 + GAP * (COLS - 1) as f32 + 2.0 * 10.0;
    let note = |label: String| {
        el().w_full()
            .h(TILE.1 * 2.0 + GAP)
            .center()
            .child(text(label).font(t.body()).color(t.text_secondary).wrap().max_w(width - 40.0))
    };
    let (status, body) = match &p.phase {
        Phase::Closed | Phase::Hint => ("GIFs".to_owned(), note("Type to search GIFs".into())),
        Phase::Searching { .. } => (format!("Searching “{}”…", p.query), grid(s, 8, t)),
        Phase::Results(r) if r.is_empty() => {
            (format!("GIFs · {}", p.query), note(format!("No GIFs for “{}”", p.query)))
        }
        Phase::Results(r) => (format!("GIFs · {}", p.query), grid(s, r.len(), t)),
        Phase::Failed(e) => (
            format!("GIFs · {}", p.query),
            el().w_full()
                .h(TILE.1 * 2.0 + GAP)
                .center()
                .child(text(e.clone()).font(t.body()).color(t.danger).wrap().max_w(width - 40.0)),
        ),
    };
    let source = match p.source {
        Source::Samples => "Sample GIFs, offline",
        Source::Keyless => "No GIPHY_API_KEY: searching through Raycast's proxy",
        Source::Giphy => "Powered by GIPHY",
    };
    let header = row()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .child(text(status).font(t.label()).color(t.text).shrink().truncate())
        .child(spacer())
        .child(text("↑↓ ⇥ choose · ↵ send · esc close").font(t.label()).color(t.text_secondary));
    let footer = row()
        .w_full()
        .px(12.0)
        .py(6.0)
        .child(text(source).font(t.label()).color(t.text_secondary).shrink().truncate());
    Some(
        col()
            .key("gif-picker")
            .role("listbox")
            .label("GIFs")
            .w(width)
            .radius(radius::MD)
            .fill(t.card)
            .border(1.0, t.card_border)
            .shadow(8.0, 24.0, Color::BLACK.alpha(if t.dark { 0.4 } else { 0.15 }))
            .clip_corners([radius::MD; 4])
            .anchored_fit(p.composer.frame_key(), Side::Top, Align::Start, 8.0)
            .child(header)
            .child(hairline(t.card_border))
            .child(
                col()
                    .key("gif-scroll")
                    .w_full()
                    .max_h(TILE.1 * 3.0 + GAP * 2.0 + 20.0)
                    .shrink()
                    .min_h(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(body),
            )
            .child(hairline(t.card_border))
            .child(footer),
    )
}

/// `count` tiles in rows of `COLS`: previews once results are in, blank ones while searching.
fn grid(s: &AppState, count: usize, t: Colors) -> El {
    let results = s.gifs.results();
    let mut rows = col().w_full().padding(10.0).gap(GAP);
    for start in (0..count).step_by(COLS) {
        let mut line = row().gap(GAP);
        for i in start..(start + COLS).min(count) {
            line = line.child(match results.get(i) {
                Some(gif) => tile(s, i, gif, t),
                None => el().w(TILE.0).h(TILE.1).radius(radius::SM).fill(t.control_off),
            });
        }
        rows = rows.child(line);
    }
    rows
}

fn tile(s: &AppState, i: usize, gif: &GifResult, t: Colors) -> El {
    let selected = i == s.gifs.selected;
    let composer = s.gifs.composer;
    let mut tile = el()
        .key(format!("gif-{i}"))
        .role("option")
        .label(gif.title.clone())
        .a11y_selected(selected)
        .help(gif.title.clone())
        .cursor(Cursor::Pointer)
        .w(TILE.0)
        .h(TILE.1)
        .radius(radius::SM)
        .fill(t.control_off)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            s.pick_gif(i);
            tx.focus(composer.input_key(), false);
        });
    tile = match s.gifs.previews.get(&gif.id) {
        Some(Preview::Ready(image)) if image.error().is_none() => {
            tile.pixels_fit(image.pixels(), SurfaceFit::Fill)
        }
        Some(Preview::Loading) => tile,
        _ => tile
            .center()
            .child(text(gif.title.clone()).font(t.label()).color(t.text_secondary).truncate().px(6.0)),
    };
    // An outline, not a border: the picture paints over the border box.
    if selected { tile.outline(2.0, 2.0, t.accent) } else { tile.hover_fill(t.hover) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rixmat_sdk::MessageKind;

    #[test]
    fn a_late_answer_for_an_older_search_changes_nothing() {
        let mut s = AppState::default();
        s.gifs.phase = Phase::Searching { id: 2 };
        s.gifs_found(1, Err("GIF search failed: timed out".into()));
        assert!(matches!(&s.gifs.phase, Phase::Searching { id: 2 }));
        s.gifs_found(2, Ok(fake_results("dogs")));
        s.gifs_found(1, Err("GIF search failed: timed out".into()));
        assert_eq!(s.gifs.results().len(), 12);
        assert!(s.error.is_none());
    }

    #[test]
    fn failures_and_empty_answers_stay_in_the_popover() {
        let mut s = AppState::default();
        s.gifs.phase = Phase::Searching { id: 7 };
        s.gifs_found(7, Ok(Vec::new()));
        assert!(matches!(&s.gifs.phase, Phase::Results(r) if r.is_empty()));
        s.gifs.phase = Phase::Searching { id: 8 };
        s.gifs_found(8, Err("GIF search failed: HTTP 429".into()));
        assert!(matches!(&s.gifs.phase, Phase::Failed(_)) && s.error.is_none());
    }

    #[test]
    fn a_late_preview_after_the_picker_closed_is_dropped() {
        let mut s = AppState::default();
        s.gifs.previews.insert("a".into(), Preview::Loading);
        s.gifs.close();
        s.preview_landed("a", Ok(fake_gif::sample(0, 8, 8)));
        assert!(s.gifs.previews.is_empty());
    }

    #[test]
    fn a_picked_gif_goes_where_it_was_picked_and_only_for_that_account() {
        let mut s = AppState::default();
        let gif = || fake_results("x").remove(0);
        let bytes = || fake_gif::sample(0, 8, 8);
        let target = |user: &str| Target {
            user_id: user.into(),
            room_id: "r-maya".into(),
            thread_root: Some("m9".into()),
        };
        let before = s.snap.messages.len();
        s.send_gif(target("@someone-else:matrix.org"), gif(), bytes());
        assert_eq!(s.snap.messages.len(), before, "another account's pick is dropped");

        let me = s.snap.user_id.clone();
        s.dispatch(Action::SelectRoom("r-general".into()));
        s.send_gif(target(&me), gif(), bytes());
        let sent = s.snap.messages.last().map(|m| (m.room_id.as_str(), m.thread_root.as_deref()));
        assert_eq!(sent, Some(("r-maya", Some("m9"))));
    }

    fn last_gif(rt: &Runtime<AppState>) -> (String, String, Option<String>) {
        let m = rt.state.snap.messages.last().unwrap();
        assert!(matches!(&m.kind, MessageKind::Image { mime: Some(mime), .. } if mime == "image/gif"));
        (m.body.clone(), m.room_id.clone(), m.thread_root.clone())
    }

    #[test]
    fn typing_gif_opens_the_picker_and_arrows_enter_send() {
        let mut rt = app_rt();
        rt.click("room-r-design");
        rt.click("draft-input");
        let before = rt.state.snap.messages.len();
        type_text(&mut rt, "/gif cats");
        assert!(rt.find("gif-picker").is_some(), "opens without Enter");
        assert!(rt.find("gif-11").is_some());
        assert_eq!(rt.state.snap.messages.len(), before);

        press(&mut rt, Key::Down, Mods::NONE);
        assert_eq!(rt.state.gifs.selected(), 4, "Down keeps the column");
        press(&mut rt, Key::Tab, Mods::NONE);
        press(&mut rt, Key::Tab, Mods::NONE);
        press(&mut rt, Key::Tab, Mods { shift: true, ..Mods::NONE });
        assert_eq!(rt.state.gifs.selected(), 5, "Tab steps through tiles");
        assert_eq!(rt.presented_focus_key(), Some("draft-input"), "Tab keeps focus");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(last_gif(&rt), ("cats nodding".into(), "r-design".into(), None));
        assert_eq!(rt.state.snap.messages.len(), before + 1);
        assert!(rt.state.draft.text.is_empty());
        assert!(rt.find("gif-picker").is_none());
    }

    #[test]
    fn left_and_right_move_the_caret_not_the_selection() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "/gif cats");
        press(&mut rt, Key::Down, Mods::NONE);
        press(&mut rt, Key::Left, Mods::NONE);
        press(&mut rt, Key::Left, Mods::NONE);
        press(&mut rt, Key::Right, Mods::NONE);
        assert_eq!(rt.state.gifs.selected(), 4);
        type_text(&mut rt, "x");
        assert_eq!(rt.state.draft.text, "/gif catxs");
        assert!(rt.find("gif-picker").is_some());
    }

    #[test]
    fn escape_closes_the_picker_and_keeps_the_draft() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "/gif dogs");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("gif-picker").is_none());
        assert_eq!(rt.state.draft.text, "/gif dogs");
        type_text(&mut rt, "!");
        assert!(rt.find("gif-picker").is_some(), "editing the query reopens it");
    }

    #[test]
    fn a_gif_command_never_goes_out_as_text() {
        let mut rt = app_rt();
        rt.click("draft-input");
        let before = rt.state.snap.messages.len();
        type_text(&mut rt, "/gif");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.messages.len(), before);
        assert!(rt.find("gif-picker").is_some() && rt.find("gif-0").is_none(), "shows the hint");

        // Dismissed, then Enter: reopens rather than sending.
        press(&mut rt, Key::Escape, Mods::NONE);
        press(&mut rt, Key::Enter, Mods::NONE);
        rt.click("send-main");
        assert_eq!(rt.state.snap.messages.len(), before);
        assert_eq!(rt.state.draft.text, "/gif");
    }

    #[test]
    fn clicking_a_gif_in_the_thread_composer_replies_in_the_thread() {
        let mut rt = app_rt();
        rt.click("room-r-general");
        rt.click("open-thread-m1");
        rt.frame(1.0 / 60.0);
        rt.click("thread-input");
        type_text(&mut rt, "/gif wow");
        assert!(rt.find("gif-picker").is_some());
        rt.click("gif-2");
        rt.frame(1.0 / 60.0);
        assert_eq!(last_gif(&rt), ("wow mind blown".into(), "r-general".into(), Some("m1".into())));
        assert!(rt.state.thread_draft.text.is_empty() && rt.find("gif-picker").is_none());
    }
}
