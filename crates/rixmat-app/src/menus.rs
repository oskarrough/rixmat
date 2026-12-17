//! Right-click menus for messages and rooms. Rune opens them natively where the
//! platform has menus; elsewhere (Linux) the request lands in `on_popup_menu` and
//! the window it came from draws it.

use crate::state::AppState;
use crate::{popout, reactions, reply_edit, theme::Colors};
use rixmat_sdk::Message;
use rune::{El, PointerPress, PopupEntry, PopupItem, PopupMenu, PopupMenuRequest, SelectionMenuContext, Tx};
use rune_kit::{Kit, Menu, PaletteSeed};

/// What a message menu acts on, captured when the row is built.
#[derive(Clone)]
pub struct MessageMenu {
    id: String,
    room_id: String,
    body: String,
    in_thread: bool,
    acknowledged: bool,
    window: Option<String>,
    anchor: String,
    surface: String,
}

fn items(s: &AppState, m: &MessageMenu) -> PopupMenu {
    let message = s.snap.messages.iter().find(|msg| msg.id == m.id);
    let mut menu = PopupMenu::new();
    if message.is_some_and(|msg| matches!(msg.kind, rixmat_sdk::MessageKind::Image { .. })) {
        menu = menu
            .item(PopupItem::new("save-image", "Save image"))
            .item(PopupItem::new("copy-image", "Copy image"))
            .separator();
    }
    menu = menu.item(PopupItem::new("copy-text", "Copy text"));
    if !m.acknowledged {
        return menu;
    }
    menu = menu.item(PopupItem::new("copy-message-link", "Copy link to message"));
    menu = menu.separator();
    if message.is_some_and(reply_edit::can_reply) {
        menu = menu.item(PopupItem::new("reply", "Reply"));
    }
    if !m.in_thread {
        menu = menu.item(PopupItem::new("reply-in-thread", "Reply in thread"));
    }
    menu = menu.item(PopupItem::new("add-reaction", "Add reaction…"));
    if s.snap.room_details(&m.room_id).is_some_and(|d| d.can_pin) {
        if s.snap.is_pinned(&m.room_id, &m.id) {
            menu = menu.item(PopupItem::new("unpin-message", "Unpin message"));
        } else if message.is_some_and(reply_edit::can_reply) {
            menu = menu.item(PopupItem::new("pin-message", "Pin message"));
        }
    }
    let edit = message.is_some_and(|msg| reply_edit::can_edit(s, msg));
    let delete = message.is_some_and(|msg| reply_edit::can_delete(s, msg));
    if edit || delete {
        menu = menu.separator();
    }
    if edit {
        menu = menu.item(PopupItem::new("edit", "Edit"));
    }
    if delete {
        menu = menu.item(PopupItem::new("delete", "Delete…"));
    }
    if s.debug_inspector {
        menu = menu.separator().item(PopupItem::new("view-source", "View source"));
    }
    menu
}

fn act(s: &mut AppState, m: &MessageMenu, id: &str, tx: &mut Tx) {
    match id {
        "save-image" => crate::viewer::save(s, &m.id, tx),
        "copy-image" => crate::viewer::copy(s, &m.id, tx),
        "copy-text" => tx.copy(m.body.clone()),
        "copy-message-link" => tx.copy(permalink(&m.room_id, Some(&m.id))),
        "pin-message" | "unpin-message" => s.dispatch(rixmat_sdk::Action::PinMessage {
            room_id: m.room_id.clone(),
            event_id: m.id.clone(),
            pinned: id == "pin-message",
        }),
        "reply" => s.start_reply(&m.surface, &m.id, tx),
        "edit" => s.start_edit(&m.surface, &m.id, tx),
        "delete" => s.ask_delete(&m.surface, &m.id, tx),
        "reply-in-thread" => reactions::reply_in_thread(s, &m.room_id, &m.id, m.window.is_some(), tx),
        "add-reaction" => {
            s.emoji = Some(reactions::Picker::new(&m.id, m.window.as_deref(), &m.anchor));
        }
        "view-source" => s.inspected = Some(m.id.clone()),
        _ => {}
    }
}

impl MessageMenu {
    pub fn new(m: &Message, in_thread: bool, window: Option<&str>, anchor: String) -> Self {
        Self {
            id: m.id.clone(),
            room_id: m.room_id.clone(),
            body: m.body.clone(),
            in_thread,
            acknowledged: m.acknowledged(),
            window: window.map(str::to_owned),
            anchor,
            surface: reply_edit::surface(m, in_thread, window),
        }
    }

    /// Right-click anywhere on the row opens the message menu.
    pub fn row(&self, card: El) -> El {
        let m = self.clone();
        card.on_secondary_press(move |s: &mut AppState, at: PointerPress, tx: &mut Tx| {
            let m = m.clone();
            tx.popup_menu(items(s, &m), at, move |s: &mut AppState, id: Option<&str>, tx: &mut Tx| {
                if let Some(id) = id {
                    act(s, &m, id, tx);
                }
            });
        })
    }

    /// On the text itself, Rune's Copy comes first and a link keeps only its own menu.
    /// This has to sit below the row's handler, which would otherwise win.
    pub fn text(&self, body: El) -> El {
        let (build, pick) = (self.clone(), self.clone());
        body.selection_menu(
            move |s: &AppState, cx: &SelectionMenuContext, builtin: PopupMenu| {
                if cx.link_url().is_some() {
                    return builtin;
                }
                let mut menu = if builtin.entries().is_empty() { builtin } else { builtin.separator() };
                for entry in items(s, &build).entries() {
                    menu = match entry {
                        PopupEntry::Item(i) => menu.item(i.clone()),
                        _ => menu.separator(),
                    };
                }
                menu
            },
            move |s: &mut AppState, id: &str, _: &SelectionMenuContext, tx: &mut Tx| act(s, &pick, id, tx),
        )
    }
}

pub fn room(row: El, room_id: &str) -> El {
    let room_id = room_id.to_owned();
    row.on_secondary_press(move |_: &mut AppState, at: PointerPress, tx: &mut Tx| {
        let room_id = room_id.clone();
        let menu = PopupMenu::new()
            .item(PopupItem::new("pop-out", "Pop out"))
            .item(PopupItem::new("copy-room-link", "Copy room link"))
            .separator()
            .item(PopupItem::new("leave-room", "Leave room"));
        tx.popup_menu(menu, at, move |s: &mut AppState, id: Option<&str>, tx: &mut Tx| match id {
            Some("pop-out") => s.pop_out(popout::Target::Room(room_id), tx),
            Some("copy-room-link") => tx.copy(permalink(&room_id, None)),
            Some("leave-room") => {
                s.leave_menu = Some(room_id);
                tx.scroll_into_view("menu-leave-yes");
            }
            _ => {}
        });
    })
}

/// A matrix.to link. Room IDs and event IDs keep their sigils; anything that would
/// end the fragment's path segment is escaped.
pub fn permalink(room_id: &str, event_id: Option<&str>) -> String {
    fn escape(id: &str) -> String {
        id.chars()
            .map(|c| match c {
                '/' => "%2F".into(),
                '?' => "%3F".into(),
                '#' => "%23".into(),
                '%' => "%25".into(),
                '&' => "%26".into(),
                c => c.to_string(),
            })
            .collect()
    }
    let mut link = format!("https://matrix.to/#/{}", escape(room_id));
    if let Some(event_id) = event_id {
        link = format!("{link}/{}", escape(event_id));
    }
    if room_id.starts_with('!')
        && let Some((_, server)) = room_id.split_once(':')
    {
        link = format!("{link}?via={}", escape(server));
    }
    link
}

/// Where no native menu exists, Rune hands the menu here to draw in its window.
pub fn on_popup_menu(s: &mut AppState, req: PopupMenuRequest, tx: &mut Tx) {
    s.menu = Some((tx.window_key().map(str::to_owned), req));
}

pub fn overlay(s: &AppState, window: Option<&str>, t: Colors) -> Vec<El> {
    let mut layer = Vec::new();
    if let Some((_, req)) = s.menu.as_ref().filter(|(w, req)| w.as_deref() == window && req.is_open()) {
        let kit = Kit::from_palette(PaletteSeed { bg: t.card, fg: t.text, accent: t.accent });
        Menu::from_popup_menu("context-menu", req, |s: &mut AppState, picked: Option<&str>, tx: &mut Tx| {
            s.menu = None;
            tx.resolve_popup_menu(picked);
        })
        .build_overlay(&kit, &mut layer);
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::permalink;
    use crate::menus;
    use crate::test_support::*;

    #[test]
    fn permalinks_escape_slashes_and_route_via_the_room_server() {
        assert_eq!(
            permalink("!abc:example.org", Some("$a/b+c")),
            "https://matrix.to/#/!abc:example.org/$a%2Fb+c?via=example.org"
        );
        assert_eq!(permalink("!v12room", None), "https://matrix.to/#/!v12room");
    }

    #[test]
    fn right_click_a_message_for_its_menu() {
        let mut rt = app_rt();
        right_click_row(&mut rt, "msg-m1");
        assert_eq!(
            menu_ids(&rt),
            ["copy-text", "copy-message-link", "reply", "reply-in-thread", "add-reaction", "unpin-message"]
        );
        pick(&mut rt, "copy-message-link");
        assert!(rt.state.menu.is_none());
        assert_eq!(
            rt.take_copy_request().as_deref(),
            Some(menus::permalink("r-general", Some("m1")).as_str())
        );

        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "copy-text");
        let body = rt.state.snap.messages[0].body.clone();
        assert_eq!(rt.take_copy_request().as_deref(), Some(body.as_str()));

        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "add-reaction");
        assert!(rt.find("emoji-picker").is_some());
        press(&mut rt, Key::Escape, Mods::NONE);

        rt.state.toggle_debug();
        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "view-source");
        assert!(rt.find("raw-m1").is_some());

        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "reply-in-thread");
        assert_eq!(rt.state.snap.active_thread.as_deref(), Some("m1"));
        right_click_row(&mut rt, "msg-m1");
        assert!(!menu_ids(&rt).contains(&"reply-in-thread".to_owned()), "already in the thread");
        assert!(rt.find("add-reaction-thread-m1").is_some());
    }

    #[test]
    fn right_click_on_text_keeps_copy_and_on_a_link_only_the_link_menu() {
        let mut rt = app_rt();
        let [x, y, ..] = text_at(&rt, "Sliding Sync");
        right_click(&mut rt, (x + 20.0, y + 6.0));
        let ids = menu_ids(&rt);
        assert_eq!(ids.first().map(String::as_str), Some("copy"), "{ids:?}");
        assert!(ids.contains(&"copy-message-link".to_owned()), "{ids:?}");
        pick(&mut rt, "copy-message-link");
        assert_eq!(
            rt.take_copy_request().as_deref(),
            Some(menus::permalink("r-general", Some("m1")).as_str())
        );

        let link = rect_where(&rt, |e| e.key.as_deref() == Some("https://spec.matrix.org"));
        // The link wraps, so aim at its first word at the end of the first line.
        right_click(&mut rt, (link[0] + link[2] - 8.0, link[1] + 6.0));
        let ids = menu_ids(&rt);
        assert!(
            ids.contains(&"open-link".to_owned()) && !ids.contains(&"copy-message-link".to_owned()),
            "{ids:?}"
        );
    }
}
