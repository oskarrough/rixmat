//! Replying to, editing and deleting messages, all inline: a reply waits in a strip above
//! its composer, an edit turns the message body into a field, and Delete asks once on the row.
//!
//! Each composer is a "surface": the room's (`room:<id>`), the open thread's (`thread:<root>`)
//! or a popout window's (its window key). A pending reply belongs to one surface, and an edit
//! or delete prompt shows only in the copy of the message where it started.

use crate::shortcodes::Body;
use crate::state::AppState;
use crate::theme::Colors;
use crate::view::composer::composer_input;
use crate::view::widgets::pill_btn;
use rixmat_sdk::{Action, Message, MessageKind, ReplyTo, excerpt};
use rune::tok::radius;
use rune::{Cursor, El, Icon, Key, KeyEvent, TextEdit, Tx, auto_grow, col, el, icon, row, spacer, text};

pub static REPLY: Icon = Icon {
    name: "reply",
    view: 20.0,
    body: r#"<path d="M8 4 3 9l5 5M3 9h9q5 0 5 5v2" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static EDIT: Icon = Icon {
    name: "edit",
    view: 20.0,
    body: r#"<path d="M13 4l3 3-9 9H4v-3zM11 6l3 3" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

#[derive(Default)]
pub struct Respond {
    /// A quoted message waiting for the next send, by surface.
    replying: std::collections::HashMap<String, ReplyTo>,
    editing: Option<Editing>,
    /// The message whose row asks "Delete?", and the surface it asks on.
    deleting: Option<(String, String)>,
}

struct Editing {
    id: String,
    room_id: String,
    surface: String,
    text: TextEdit,
}

impl Respond {
    /// Whether Escape has something here to drop: a waiting reply, an edit or a delete prompt.
    pub fn holds(&self, surface: &str) -> bool {
        self.replying.contains_key(surface) || self.editing.is_some() || self.deleting.is_some()
    }
}

pub fn room_surface(room_id: &str) -> String {
    format!("room:{room_id}")
}

pub fn thread_surface(root: &str) -> String {
    format!("thread:{root}")
}

/// The surface a message row belongs to.
pub fn surface(m: &Message, in_thread: bool, window: Option<&str>) -> String {
    match window {
        Some(window) => window.to_owned(),
        None if in_thread => thread_surface(m.thread_root.as_deref().unwrap_or(&m.id)),
        None => room_surface(&m.room_id),
    }
}

/// The scroll view showing a surface's messages.
fn scroll_key(surface: &str) -> &'static str {
    if surface.starts_with("room:") {
        "feed-scroll"
    } else if surface.starts_with("thread:") {
        "thread-scroll"
    } else {
        "popout-scroll"
    }
}

fn input_key(surface: &str) -> &'static str {
    match scroll_key(surface) {
        "feed-scroll" => "draft-input",
        "thread-scroll" => "thread-input",
        _ => "popout-input",
    }
}

pub fn can_reply(m: &Message) -> bool {
    m.acknowledged() && m.kind != MessageKind::Redacted
}

pub fn can_edit(s: &AppState, m: &Message) -> bool {
    m.acknowledged() && m.sender == s.snap.user_id && m.kind == MessageKind::Text
}

pub fn can_delete(s: &AppState, m: &Message) -> bool {
    m.acknowledged() && m.sender == s.snap.user_id && m.kind != MessageKind::Redacted
}

impl AppState {
    fn message(&self, id: &str) -> Option<&Message> {
        self.snap.messages.iter().find(|m| m.id == id)
    }

    /// Quotes `id` in the surface's composer; the next send goes as a reply to it.
    pub fn start_reply(&mut self, surface: &str, id: &str, tx: &mut Tx) {
        if self.begin_reply(surface, id) {
            tx.focus(input_key(surface), false);
        }
    }

    pub fn begin_reply(&mut self, surface: &str, id: &str) -> bool {
        let Some(m) = self.message(id).filter(|m| can_reply(m)) else {
            return false;
        };
        let quote =
            ReplyTo { event_id: m.id.clone(), sender_name: m.sender_name.clone(), excerpt: excerpt(&m.body) };
        self.respond.replying.insert(surface.to_owned(), quote);
        true
    }

    pub fn begin_delete(&mut self, surface: &str, id: &str) {
        self.respond.deleting = Some((id.to_owned(), surface.to_owned()));
    }

    pub fn cancel_reply(&mut self, surface: &str) {
        self.respond.replying.remove(surface);
    }

    /// The event a surface's next send answers, clearing its strip.
    pub fn take_reply(&mut self, surface: &str) -> Option<String> {
        self.respond.replying.remove(surface).map(|quote| quote.event_id)
    }

    /// Sends `body` from a surface's composer, as a reply when one is waiting there.
    pub fn send_from(&mut self, surface: &str, room_id: String, body: Body, thread_root: Option<String>) {
        let action = match (body, self.take_reply(surface)) {
            (Body::Emote(body), in_reply_to) => Action::SendEmote { room_id, body, thread_root, in_reply_to },
            (Body::Text(body), Some(in_reply_to)) => {
                Action::Reply { room_id, body, thread_root, in_reply_to }
            }
            (Body::Text(body), None) => Action::SendMessage { room_id, body, thread_root },
        };
        self.dispatch(action);
    }

    /// Turns the message's body into a field holding its text; false if it can't be edited.
    pub fn begin_edit(&mut self, surface: &str, id: &str) -> bool {
        let Some(m) = self.message(id).filter(|m| can_edit(self, m)) else {
            return false;
        };
        let text = crate::mentions::editable(&m.body);
        let (id, room_id) = (m.id.clone(), m.room_id.clone());
        self.respond.editing = Some(Editing { id, room_id, surface: surface.to_owned(), text });
        true
    }

    pub fn start_edit(&mut self, surface: &str, id: &str, tx: &mut Tx) {
        if self.begin_edit(surface, id) {
            tx.focus("edit-input", false);
        }
    }

    fn save_edit(&mut self, tx: &mut Tx) {
        let Some(e) = &self.respond.editing else {
            return;
        };
        let body = crate::mentions::outgoing(&e.text).trim().to_owned();
        if body.is_empty() {
            return;
        }
        let unchanged = self.message(&e.id).is_some_and(|m| m.body == body);
        let Some(e) = self.respond.editing.take() else {
            return;
        };
        tx.focus(input_key(&e.surface), false);
        if !unchanged {
            self.dispatch(Action::Edit { room_id: e.room_id, event_id: e.id, body });
        }
    }

    fn cancel_edit(&mut self, tx: &mut Tx) {
        if let Some(e) = self.respond.editing.take() {
            tx.focus(input_key(&e.surface), false);
        }
    }

    pub fn ask_delete(&mut self, surface: &str, id: &str, tx: &mut Tx) {
        self.begin_delete(surface, id);
        tx.focus(format!("delete-cancel-{id}"), true);
    }

    fn confirm_delete(&mut self) {
        let Some((id, _)) = self.respond.deleting.take() else {
            return;
        };
        if let Some(m) = self.message(&id).filter(|m| can_delete(self, m)) {
            let room_id = m.room_id.clone();
            self.dispatch(Action::Redact { room_id, event_id: id });
        }
    }

    /// The messages a surface shows, and whether its composer is empty.
    fn surface_state(&self, surface: &str) -> (Vec<&Message>, bool) {
        if let Some(room) = surface.strip_prefix("room:") {
            (self.snap.room_messages(room), self.draft.text.is_empty())
        } else if let Some(root) = surface.strip_prefix("thread:") {
            (self.snap.thread_of(root), self.thread_draft.text.is_empty())
        } else {
            self.popout_messages(surface)
        }
    }

    /// Escape drops a waiting reply; Up in an empty composer edits your last message there.
    pub fn composer_key(&mut self, surface: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if ev.mods.cmd || ev.mods.ctrl || ev.mods.shift || ev.mods.alt {
            return false;
        }
        match ev.key {
            Key::Escape => self.respond.replying.remove(surface).is_some(),
            Key::Up => {
                let (messages, empty) = self.surface_state(surface);
                let last = messages.iter().rev().find(|m| can_edit(self, m)).map(|m| m.id.clone());
                match last.filter(|_| empty) {
                    Some(id) => {
                        self.start_edit(surface, &id, tx);
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Drops every reply, edit and prompt, as when the account changes.
    pub fn forget_responses(&mut self) {
        self.respond = Respond::default();
    }
}

/// "Replying to NAME: excerpt" above a composer, with an x; `key` is the composer's.
pub fn strip(s: &AppState, surface: &str, key: &str, t: Colors) -> Option<El> {
    let quote = s.respond.replying.get(surface)?;
    let target = surface.to_owned();
    Some(
        row()
            .key(format!("{key}-reply"))
            .w_full()
            .px(14.0)
            .pt(8.0)
            .gap(6.0)
            .items_center()
            .child(icon(&REPLY, 14.0).color(t.text_secondary))
            .child(text("Replying to").font(t.label()).color(t.text_secondary))
            .child(text(quote.sender_name.clone()).font(t.label()).color(t.text).shrink().truncate())
            .child(
                text(quote.excerpt.clone())
                    .font(t.label().italic())
                    .color(t.text_secondary)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                el().key(format!("{key}-reply-cancel"))
                    .role("button")
                    .label("Cancel reply")
                    .help("Cancel reply (Esc)")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .size(20.0, 20.0)
                    .center()
                    .radius(radius::SM)
                    .hover_fill(t.hover)
                    .child(text("×").font(t.body()).color(t.text_secondary))
                    .on_press(move |s: &mut AppState| s.cancel_reply(&target)),
            ),
    )
}

/// What a message row shows under its header: the quote it replies to, then its body (or the
/// field editing it), "(edited)", and the delete prompt.
pub fn content(s: &AppState, m: &Message, surface: &str, body: El, t: Colors) -> El {
    let mut out = col().w_full().gap(4.0).children(m.reply_to.as_ref().map(|r| quote(m, r, surface, t)));
    if let Some(e) = s.respond.editing.as_ref().filter(|e| e.id == m.id && e.surface == surface) {
        return out.child(editor(&e.text, t));
    }
    out = if m.kind == MessageKind::Redacted {
        out.child(
            text("Message deleted")
                .key(format!("deleted-{}", m.id))
                .font(t.body().italic())
                .color(t.text_secondary),
        )
    } else {
        out.child(body)
    };
    if m.edited {
        out = out
            .child(text("(edited)").key(format!("edited-{}", m.id)).font(t.label()).color(t.text_secondary));
    }
    if s.respond.deleting.as_ref().is_some_and(|(id, at)| *id == m.id && at == surface) {
        out = out.child(delete_prompt(&m.id, t));
    }
    out
}

pub(crate) fn jump_to_message(surface: &str, id: &str, tx: &mut Tx) {
    tx.scroll_center_in(scroll_key(surface), format!("msg-{id}"));
}

/// The small quoted line above a reply; a press scrolls to the original when it's loaded.
fn quote(m: &Message, r: &ReplyTo, surface: &str, t: Colors) -> El {
    let loading = r.sender_name.is_empty() && r.excerpt.is_empty();
    let id = r.event_id.clone();
    let surface = surface.to_owned();
    row()
        .key(format!("quote-{}", m.id))
        .role("link")
        .label("Go to the original message")
        .cursor(Cursor::Pointer)
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .on_press(move |_: &mut AppState, tx: &mut Tx| jump_to_message(&surface, &id, tx))
        .child(el().w(2.0).h(14.0).radius(1.0).fill(t.text_secondary.alpha(0.5)))
        .children(
            (!r.sender_name.is_empty())
                .then(|| text(r.sender_name.clone()).font(t.label()).color(t.text).shrink().truncate()),
        )
        .child(
            text(if loading { "Loading reply…".into() } else { r.excerpt.clone() })
                .font(t.label())
                .color(t.text_secondary)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

fn editor(edit: &TextEdit, t: Colors) -> El {
    let input = composer_input(edit, "edit-input", "Edit message", String::new(), t)
        .on_edit_opt(|s: &mut AppState| s.respond.editing.as_mut().map(|e| &mut e.text))
        .on_submit(|s: &mut AppState, tx: &mut Tx| s.save_edit(tx))
        .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key != Key::Escape {
                return false;
            }
            s.cancel_edit(tx);
            true
        });
    col()
        .w_full()
        .gap(6.0)
        .child(
            col()
                .key("edit-frame")
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(radius::SM)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .focus_within_ring(1.0, -1.0, t.accent)
                .child(auto_grow(input, 1, 8)),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(text("Esc to cancel · Enter to save").font(t.label()).color(t.text_secondary))
                .child(spacer())
                .child(
                    pill_btn("edit-cancel", "Cancel", false, t)
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.cancel_edit(tx)),
                )
                .child(
                    pill_btn("edit-save", "Save", true, t)
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.save_edit(tx)),
                ),
        )
}

fn delete_prompt(id: &str, t: Colors) -> El {
    row()
        .key(format!("delete-prompt-{id}"))
        .w_full()
        .gap(6.0)
        .items_center()
        .on_key(|s: &mut AppState, ev: &KeyEvent, _: &mut Tx| {
            ev.key == Key::Escape && s.respond.deleting.take().is_some()
        })
        .child(text("Delete this message for everyone?").font(t.label()).color(t.text).shrink().truncate())
        .child(
            pill_btn(&format!("delete-cancel-{id}"), "Cancel", false, t)
                .on_press(|s: &mut AppState| s.respond.deleting = None),
        )
        .child(
            el().key(format!("delete-confirm-{id}"))
                .role("button")
                .label("Delete")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(26.0)
                .px(10.0)
                .center()
                .radius(radius::SM)
                .fill(t.danger.alpha(0.16))
                .hover_fill(t.danger.alpha(0.28))
                .child(text("Delete").font(t.label()).color(t.danger))
                .on_press(|s: &mut AppState| s.confirm_delete()),
        )
}

/// Reply, and Edit for your own text, in the hover bar.
pub fn bar_buttons(s: &AppState, m: &Message, in_thread: bool, window: Option<&str>, t: Colors) -> Vec<El> {
    let surface = surface(m, in_thread, window);
    let suffix = if in_thread { format!("thread-{}", m.id) } else { m.id.clone() };
    let width = if in_thread { 24.0 } else { 27.0 };
    let mut out = Vec::new();
    if can_reply(m) {
        let (id, at) = (m.id.clone(), surface.clone());
        out.push(
            crate::reactions::button(format!("reply-{suffix}"), "Reply", t)
                .w(width)
                .help("Reply")
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.start_reply(&at, &id, tx))
                .child(icon(&REPLY, 17.0).color(t.text_secondary)),
        );
    }
    if can_edit(s, m) {
        let id = m.id.clone();
        out.push(
            crate::reactions::button(format!("edit-{suffix}"), "Edit", t)
                .w(width)
                .help("Edit")
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.start_edit(&surface, &id, tx))
                .child(icon(&EDIT, 17.0).color(t.text_secondary)),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use rixmat_sdk::MessageKind;

    fn last(rt: &Runtime<AppState>) -> rixmat_sdk::Message {
        rt.state.snap.messages.last().cloned().unwrap()
    }

    #[test]
    fn reply_from_the_bar_quotes_and_sends_as_a_reply() {
        let mut rt = app_rt();
        rt.click("reply-m1");
        assert_eq!(rt.presented_focus_key(), Some("draft-input"));
        assert!(rt.find("composer-reply").is_some());
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("composer-reply").is_none(), "Esc drops the reply");

        rt.click("reply-m1");
        type_text(&mut rt, "agreed");
        press(&mut rt, Key::Enter, Mods::NONE);
        let sent = last(&rt);
        assert_eq!(sent.reply_to.as_ref().map(|r| r.event_id.as_str()), Some("m1"));
        assert!(rt.find("composer-reply").is_none(), "sending uses the reply up");
        assert!(rt.find(&format!("quote-{}", sent.id)).is_some());

        type_text(&mut rt, "plain");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(last(&rt).reply_to.is_none());
    }

    #[test]
    fn reply_in_the_thread_pane_stays_in_the_thread() {
        let mut rt = app_rt();
        rt.click("reply-thread-m3");
        assert_eq!(rt.presented_focus_key(), Some("thread-input"));
        assert!(rt.find("thread-composer-reply").is_some() && rt.find("composer-reply").is_none());
        rt.click("thread-composer-reply-cancel");
        assert!(rt.find("thread-composer-reply").is_none());

        right_click_row(&mut rt, "msg-m3");
        pick(&mut rt, "reply");
        type_text(&mut rt, "in thread");
        press(&mut rt, Key::Enter, Mods::NONE);
        let sent = last(&rt);
        assert_eq!(sent.thread_root.as_deref(), Some("m2"));
        assert_eq!(sent.reply_to.map(|r| r.event_id), Some("m3".into()));
    }

    #[test]
    fn files_sent_while_replying_go_as_the_reply() {
        let mut rt = app_rt();
        for (reply, key, send, root) in [
            ("reply-m1", "r-general", "send-main", None),
            ("reply-thread-m3", "m2", "send-thread", Some("m2")),
        ] {
            rt.click(reply);
            rt.state.stage_bytes(key, "a.txt", b"a".to_vec());
            rt.state.stage_bytes(key, "b.txt", b"b".to_vec());
            rt.frame(1.0 / 60.0);
            rt.click(send);
            let n = rt.state.snap.messages.len();
            let (first, second) = (&rt.state.snap.messages[n - 2], &rt.state.snap.messages[n - 1]);
            let quoted = if root.is_some() { "m3" } else { "m1" };
            assert_eq!(first.reply_to.as_ref().map(|r| r.event_id.as_str()), Some(quoted));
            assert!(second.reply_to.is_none(), "only the first file carries the reply");
            assert_eq!(first.thread_root.as_deref(), root);
            assert!(rt.state.respond.replying.is_empty(), "the strip clears");
        }
    }

    #[test]
    fn edit_in_place_saves_on_enter_and_cancels_on_escape() {
        let mut rt = app_rt();
        rt.click("edit-m2");
        assert_eq!(rt.presented_focus_key(), Some("edit-input"));
        assert!(rt.find("edit-thread-m2").is_some(), "the thread copy offers Edit too");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("edit-frame").is_none());
        assert_eq!(rt.presented_focus_key(), Some("draft-input"));

        right_click_row(&mut rt, "msg-m2");
        pick(&mut rt, "edit");
        rt.state.respond.editing.as_mut().unwrap().text.replace_text("");
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("edit-frame").is_some(), "empty text doesn't save");
        type_text(&mut rt, "Rewritten");
        press(&mut rt, Key::Enter, Mods::SHIFT);
        type_text(&mut rt, "on two lines");
        press(&mut rt, Key::Enter, Mods::NONE);
        let m2 = rt.state.snap.messages.iter().find(|m| m.id == "m2").unwrap();
        assert!(m2.edited && m2.body == "Rewritten\non two lines");
        assert!(rt.find("edit-frame").is_none() && rt.find("edited-m2").is_some());
        assert!(rt.find("edit-m1").is_none(), "only your own messages");
    }

    #[test]
    fn up_in_an_empty_composer_edits_your_last_message() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "x");
        press(&mut rt, Key::Up, Mods::NONE);
        assert!(rt.state.respond.editing.is_none(), "not while there's a draft");
        rt.state.draft.replace_text("");
        type_text(&mut rt, "mine");
        press(&mut rt, Key::Enter, Mods::NONE);
        let mine = last(&rt).id;
        press(&mut rt, Key::Up, Mods::NONE);
        assert_eq!(rt.state.respond.editing.as_ref().map(|e| e.id.as_str()), Some(mine.as_str()));
        assert_eq!(rt.presented_focus_key(), Some("edit-input"));
    }

    #[test]
    fn delete_asks_once_on_the_row() {
        let mut rt = app_rt();
        right_click_row(&mut rt, "msg-m1");
        assert!(!menu_ids(&rt).contains(&"delete".to_owned()), "not someone else's");
        press(&mut rt, Key::Escape, Mods::NONE);
        right_click_row(&mut rt, "msg-m2");
        assert!(menu_ids(&rt).ends_with(&["edit".to_owned(), "delete".to_owned()]));
        pick(&mut rt, "delete");
        assert!(rt.find("delete-prompt-m2").is_some());
        rt.click("delete-cancel-m2");
        assert!(rt.find("delete-prompt-m2").is_none());
        let m2 =
            |rt: &Runtime<AppState>| rt.state.snap.messages.iter().find(|m| m.id == "m2").cloned().unwrap();
        assert_eq!(m2(&rt).kind, MessageKind::Text);

        right_click_row(&mut rt, "msg-m2");
        pick(&mut rt, "delete");
        rt.click("delete-confirm-m2");
        assert_eq!(m2(&rt).kind, MessageKind::Redacted);
        assert!(rt.find("deleted-m2").is_some() && rt.find("reply-m2").is_none());
    }

    #[test]
    fn sign_out_forgets_replies_and_edits() {
        let mut rt = app_rt();
        rt.click("reply-m1");
        rt.click("edit-m2");
        sign_out(&mut rt);
        assert!(rt.state.respond.replying.is_empty() && rt.state.respond.editing.is_none());
    }
}
