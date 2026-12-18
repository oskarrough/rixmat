//! A room or a thread in its own slim native window. It shares `AppState`
//! with the main window, pins its target in the backend so it stays live
//! while the main window moves on, and has a composer of its own.

use crate::attachments::Draft;
use crate::state::AppState;
use crate::view::composer::{composer, composer_input, composer_lines};
use crate::view::controls::{Look, button};
use crate::view::feed::feed;
use rixmat_sdk::Action;
use rune::{
    Cx, El, ScrollSpec, SharedWindowSpec, TextEdit, Tx, WindowHandle, col, hairline, row, spacer, text,
};

const SIZE: (f32, f32) = (460.0, 640.0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Room(String),
    Thread { room_id: String, root: String },
}

impl Target {
    fn key(&self) -> String {
        match self {
            Self::Room(room_id) => format!("popout:{room_id}"),
            Self::Thread { root, .. } => format!("popout-thread:{root}"),
        }
    }

    pub(crate) fn room_id(&self) -> &str {
        match self {
            Self::Room(room_id) | Self::Thread { room_id, .. } => room_id,
        }
    }

    pub(crate) fn thread_root(&self) -> Option<&str> {
        match self {
            Self::Room(_) => None,
            Self::Thread { root, .. } => Some(root),
        }
    }

    fn pin(&self, pinned: bool) -> Action {
        Action::Pin {
            room_id: self.room_id().to_owned(),
            thread_root: self.thread_root().map(str::to_owned),
            pinned,
        }
    }
}

pub struct Popout {
    pub(crate) key: String,
    pub target: Target,
    pub draft: TextEdit,
    /// `None` until the window opens; headless runs never get one.
    handle: Option<WindowHandle>,
}

impl Popout {
    /// Closes the window, as on sign-out; its pin goes with the old session.
    pub fn close(self) {
        if let Some(handle) = self.handle {
            handle.close();
        }
    }
}

impl AppState {
    /// Opens `target` in its own window, or brings its open window forward.
    pub fn pop_out(&mut self, target: Target, tx: &mut Tx) {
        let key = target.key();
        if let Some(handle) = self.popout(&key).and_then(|p| p.handle.as_ref()).filter(|h| !h.is_closed()) {
            return handle.focus();
        }
        self.popouts.retain(|p| p.key != key);
        self.dispatch(target.pin(true));
        let title = format!("{} · RIXMAT", self.popout_title(&target));
        let spec =
            SharedWindowSpec::new(key.clone(), title, SIZE, view).min_size((320.0, 280.0)).on_close(closed);
        let handle = Some(tx.open_shared_window(spec));
        self.popouts.push(Popout { key, target, draft: TextEdit::default(), handle });
    }

    fn popout(&self, key: &str) -> Option<&Popout> {
        self.popouts.iter().find(|p| p.key == key)
    }

    fn popout_title(&self, target: &Target) -> String {
        let room = self
            .snap
            .rooms
            .iter()
            .find(|r| r.id == target.room_id())
            .map_or_else(|| target.room_id().to_owned(), |r| r.name.clone());
        match target {
            Target::Room(_) => room,
            Target::Thread { .. } => format!("Thread in {room}"),
        }
    }

    fn send_popout(&mut self, key: &str) {
        if self.send_files(Draft::Popout(key)) {
            return;
        }
        let Some(body) =
            self.popouts.iter().find(|p| p.key == key).map(|p| crate::mentions::outgoing(&p.draft))
        else {
            return;
        };
        if body.trim().is_empty() {
            return;
        }
        let Some(body) = self.command(crate::mentions::Field::Popout(key.to_owned()), body) else {
            return;
        };
        let Some(p) = self.popouts.iter_mut().find(|p| p.key == key) else {
            return;
        };
        p.draft.replace_text("");
        let (room_id, thread_root) =
            (p.target.room_id().to_owned(), p.target.thread_root().map(str::to_owned));
        self.typing_stop();
        self.send_from(key, room_id, body, thread_root);
    }

    /// What the popout keyed `key` shows, and whether its composer is empty.
    pub fn popout_messages(&self, key: &str) -> (Vec<&rixmat_sdk::Message>, bool) {
        let Some(p) = self.popout(key) else {
            return (Vec::new(), false);
        };
        let messages = match &p.target {
            Target::Room(room_id) => self.snap.room_messages(room_id),
            Target::Thread { root, .. } => self.snap.thread_of(root),
        };
        (messages, p.draft.text.is_empty())
    }
}

fn closed(s: &mut AppState, tx: &mut Tx) {
    let Some(key) = tx.window_key().map(str::to_owned) else {
        return;
    };
    s.viewers.remove(&key);
    if s.profile.as_ref().is_some_and(|p| p.in_window(Some(&key))) {
        s.profile = None;
    }
    if s.emoji.as_ref().is_some_and(|p| p.in_window(Some(&key))) {
        s.emoji = None;
    }
    if let Some(i) = s.popouts.iter().position(|p| p.key == key) {
        s.files.forget(&key);
        let popout = s.popouts.remove(i);
        s.dispatch(popout.target.pin(false));
    }
}

/// The popout window's view: whichever popout this window's key names.
pub(crate) fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let key = cx.window_key().unwrap_or_default().to_owned();
    let dark = cx.system_dark();
    let t = s.colors(dark);
    let root = window(s, &key, dark, composer_lines(cx.window_size().1, t));
    root.children(crate::viewer::overlay(s, cx, t))
}

pub fn window(s: &AppState, key: &str, dark: bool, lines: usize) -> El {
    let t = s.colors(dark);
    let Some(p) = s.popout(key) else {
        return col().w_full().h_full().fill(t.bg).center().child(text("Closed").color(t.text_secondary));
    };
    let (messages, _) = s.popout_messages(key);
    let feed =
        feed(s, &messages, p.target.thread_root().is_some(), Some(key), None, t).px(t.sp(4)).py(t.sp(5));

    let send_key = key.to_owned();
    let submit_key = key.to_owned();
    let edit_key = key.to_owned();
    let key_key = key.to_owned();
    let change_key = key.to_owned();
    let field = crate::mentions::Field::Popout(key.to_owned());
    let key_field = field.clone();
    let placeholder = match p.target {
        Target::Room(_) => format!("Message {}", s.popout_title(&p.target)),
        Target::Thread { .. } => "Reply in thread".into(),
    };
    let input = composer_input(&p.draft, "popout-input", "Message", placeholder, t)
        .on_edit_opt(move |s: &mut AppState| {
            s.popouts.iter_mut().find(|p| p.key == edit_key).map(|p| &mut p.draft)
        })
        .on_input_key(move |s: &mut AppState, ev: &rune::KeyEvent, tx: &mut Tx| {
            s.mention_key(key_field.clone(), ev, tx)
        })
        .chain_on_input_key(move |s: &mut AppState, ev: &rune::KeyEvent, tx: &mut Tx| {
            s.composer_key(&key_key, ev, tx)
        })
        .on_input_change(move |s: &mut AppState, tx: &mut Tx| {
            let popout = s.popouts.iter().find(|p| p.key == change_key);
            let room =
                popout.filter(|p| p.target.thread_root().is_none()).map(|p| p.target.room_id().to_owned());
            let has_text = popout.is_some_and(|p| !p.draft.text.trim().is_empty());
            s.typing_changed(room, has_text, tx);
            s.mention_draft_changed(field.clone());
        })
        .on_submit(move |s: &mut AppState, _| s.send_popout(&submit_key));
    let send = button("popout-send", "Send", Look::Primary, t)
        .on_press(move |s: &mut AppState| s.send_popout(&send_key));
    let draft = Draft::Popout(key);
    let composer = composer(s, draft, input, lines, send, t);

    let root = col()
        .key("popout")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(
            row()
                .w_full()
                .h(42.0)
                .px(14.0)
                .center_y()
                .child(text(s.popout_title(&p.target)).font(t.title()).color(t.text).shrink().truncate())
                .child(spacer()),
        )
        .child(hairline(t.card_border))
        .children(crate::view::widgets::error_bar(s, t))
        .child(
            col()
                .key("popout-wrap")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .key("popout-scroll")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec { stick_bottom: true })
                        .child(feed),
                )
                .children(
                    p.target
                        .thread_root()
                        .is_none()
                        .then(|| crate::view::presence::typing_line(s, Some(p.target.room_id()), t))
                        .flatten(),
                ),
        )
        .child(hairline(t.card_border))
        .children(crate::reply_edit::strip(s, key, "popout-composer", t))
        .children(draft.hint(s, t))
        .child(composer)
        .children(crate::mentions::popover(s, Some(key), t))
        .children(crate::file_browser::popover(s, Some(key), t))
        .children(crate::profile::popover(s, Some(key), t))
        .children(crate::reactions::popover(s, Some(key), t))
        .children(crate::menus::overlay(s, Some(key), t));
    draft.drop_target(s, root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::view as main_view;
    use rune::{Env, Runtime};

    /// The main window until a popout opens, then that popout's window.
    fn either(s: &AppState, cx: &mut Cx<AppState>) -> El {
        match s.popouts.first() {
            None => main_view(s, cx),
            Some(p) => window(s, &p.key, true, 8),
        }
    }

    #[test]
    fn room_popout_stays_on_its_room_and_sends_there() {
        let mut rt = Runtime::new(AppState::default(), either, (480.0, 640.0), Env::new(true, 2.0));
        rt.frame(0.0);
        // At this width the open thread covers the room and its header.
        rt.click("close-thread");
        rt.click("popout-room");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.popouts.len(), 1);
        assert_eq!(rt.state.popouts[0].target, Target::Room("r-general".into()));
        assert!(rt.find("popout").is_some() && rt.find("msg-m1").is_some());

        rt.state.dispatch(Action::SelectRoom("r-maya".into()));
        rt.state.popouts[0].draft.replace_text("from the popout");
        rt.click("popout-send");
        rt.frame(2.0 / 60.0);
        let sent = rt.state.snap.messages.last().unwrap();
        assert_eq!((sent.room_id.as_str(), sent.body.as_str()), ("r-general", "from the popout"));
        assert!(rt.state.popouts[0].draft.text.is_empty());
        assert!(rt.find("msg-m1").is_some(), "popout keeps its room after the main window moves");
    }

    #[test]
    fn room_popout_reactions_stay_in_their_window() {
        let mut rt = Runtime::new(AppState::default(), either, (480.0, 640.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("close-thread");
        rt.click("popout-room");
        rt.click("add-reaction-m1");
        assert!(rt.find("emoji-picker").is_some());
        assert!(rt.state.emoji.as_ref().unwrap().in_window(Some("popout:r-general")));
        rt.click("emoji-0");
        assert!(rt.find("react-m1-👍").is_some());
        rt.click("open-thread-m1");
        assert_eq!(
            rt.state.popouts[1].target,
            Target::Thread { room_id: "r-general".into(), root: "m1".into() }
        );
    }

    #[test]
    fn popout_profile_uses_its_own_room_after_navigation() {
        let mut rt = Runtime::new(AppState::default(), either, (480.0, 640.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("popout-thread");
        rt.state.open_room("r-design".into());
        rt.click("sender-thread-m3");
        assert!(rt.find("profile-card").is_some());
        assert!(rt.state.profile.as_ref().unwrap().in_window(Some("popout-thread:m2")));
        rt.click("member-remove");
        let details = rt.state.snap.room_details("r-general").unwrap();
        assert!(!details.members.iter().any(|m| m.user_id == "@kumbel:matrix.org"));
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-design"));
    }

    fn popout_look(compact: bool) -> (f32, f32, rune::Color) {
        let mut state = AppState::default();
        let custom =
            crate::theme::import("background = '#101418'\nforeground = '#e0e6f0'\naccent = '#ff9e64'")
                .unwrap();
        state.set_theme(custom);
        state.density =
            if compact { crate::theme::Density::Compact } else { crate::theme::Density::Comfortable };
        state.text_size = 16;
        let mut rt = Runtime::new(state, either, (480.0, 640.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("close-thread");
        rt.click("popout-room");
        rt.frame(1.0 / 60.0);
        let elements = rt.elements();
        let root = elements.iter().find(|e| e.key.as_deref() == Some("popout")).unwrap();
        let height = elements.iter().find(|e| e.key.as_deref() == Some("msg-m1")).unwrap().rect[3];
        let body = elements
            .iter()
            .find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Nice")))
            .and_then(|e| e.text_style.as_ref())
            .map_or(0.0, |s| s.size);
        (height, body, root.fill)
    }

    #[test]
    fn popout_follows_theme_text_size_and_density() {
        let (wide, body, bg) = popout_look(false);
        let (tight, tight_body, tight_bg) = popout_look(true);
        assert_eq!((body, tight_body), (16.0, 16.0), "popout message text follows text size");
        assert!(tight < wide, "compact rows are shorter: {tight} vs {wide}");
        assert_eq!(bg, tight_bg, "both use the custom background");
        assert_eq!(
            bg,
            crate::theme::resolve(
                &crate::theme::import("background = '#101418'\nforeground = '#e0e6f0'\naccent = '#ff9e64'")
                    .unwrap(),
                true
            )
            .bg
        );
    }

    #[test]
    fn files_dropped_in_a_popout_send_to_the_pinned_thread() {
        let mut rt = Runtime::new(AppState::default(), either, (480.0, 400.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("popout-thread");
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        rt.drop_files(vec![path], rt.find("popout-scroll"));
        rt.frame(0.1);
        assert!(rt.find("popout-composer-files").is_some());
        rt.click("popout-send");
        let sent = rt.state.snap.messages.last().unwrap();
        assert_eq!(sent.thread_root.as_deref(), Some("m2"));
        assert_eq!(sent.body, "Cargo.toml");
    }

    #[test]
    fn thread_popout_replies_into_its_thread() {
        let mut rt = Runtime::new(AppState::default(), either, (480.0, 640.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("popout-thread");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.popouts[0].target,
            Target::Thread { room_id: "r-general".into(), root: "m2".into() }
        );
        assert!(rt.find("msg-m2").is_some() && rt.find("msg-m3").is_some());
        rt.state.popouts[0].draft.replace_text("threaded");
        rt.click("popout-send");
        assert_eq!(rt.state.snap.thread_reply_count("m2"), 2);

        rt.click("popout-input");
        rt.paste("two\nlines");
        rt.frame(2.0 / 60.0);
        rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
        rt.frame(3.0 / 60.0);
        assert_eq!(rt.state.snap.messages.last().unwrap().body, "two\nlines");
    }
}
