//! Right-click menus for messages and rooms. Rune opens them natively where the
//! platform has menus; elsewhere (Linux) the request lands in `on_popup_menu` and
//! the window it came from draws it.

use crate::{AppState, popout, reactions, theme::Colors};
use rixmat_sdk::Message;
use rune::{
    El, PointerPress, PopupEntry, PopupItem, PopupMenu, PopupMenuRequest, SelectionMenuContext,
    TextSelection, Tx,
};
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
}

fn items(s: &AppState, m: &MessageMenu) -> PopupMenu {
    let mut menu = PopupMenu::new().item(PopupItem::new("copy-text", "Copy text"));
    if !m.acknowledged {
        return menu;
    }
    menu = menu.item(PopupItem::new("copy-message-link", "Copy link to message"));
    menu = menu.separator();
    if !m.in_thread {
        menu = menu.item(PopupItem::new("reply-in-thread", "Reply in thread"));
    }
    menu = menu.item(PopupItem::new("add-reaction", "Add reaction…"));
    if s.debug_inspector {
        menu = menu.separator().item(PopupItem::new("view-source", "View source"));
    }
    menu
}

fn act(s: &mut AppState, m: &MessageMenu, id: &str, tx: &mut Tx) {
    match id {
        "copy-text" => tx.copy(m.body.clone()),
        "copy-message-link" => tx.copy(permalink(&m.room_id, Some(&m.id))),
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
            .item(PopupItem::new("copy-room-link", "Copy room link"));
        tx.popup_menu(menu, at, move |s: &mut AppState, id: Option<&str>, tx: &mut Tx| match id {
            Some("pop-out") => s.pop_out(popout::Target::Room(room_id), tx),
            Some("copy-room-link") => tx.copy(permalink(&room_id, None)),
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

/// A selection across messages copies as a transcript: each sender's name on its own
/// line above what they said, and a blank line between messages.
pub fn transcript(sel: &TextSelection) -> Option<String> {
    let mut out = String::new();
    for t in sel.texts().iter().filter(|t| !t.text.is_empty()) {
        let sender = t.key.as_deref().is_some_and(|k| k.starts_with("sender-"));
        if !out.is_empty() {
            out.push_str(if sender { "\n\n" } else { "\n" });
        }
        out.push_str(&t.text);
    }
    Some(out)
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

    #[test]
    fn permalinks_escape_slashes_and_route_via_the_room_server() {
        assert_eq!(
            permalink("!abc:example.org", Some("$a/b+c")),
            "https://matrix.to/#/!abc:example.org/$a%2Fb+c?via=example.org"
        );
        assert_eq!(permalink("!v12room", None), "https://matrix.to/#/!v12room");
    }
}
