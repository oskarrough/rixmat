use crate::palette;
use crate::reply_edit::room_surface;
use crate::state::AppState;
use rixmat_sdk::{Action, AuthState, NotificationMode};
use rune::{Key, KeyEvent, Tx};

pub(crate) fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.snap.auth != AuthState::SignedIn
        || s.settings.is_some()
        || s.viewers.contains_key(tx.window_key().unwrap_or("main"))
    {
        return false;
    }
    let plain_alt = ev.mods.alt && !ev.mods.cmd && !ev.mods.ctrl;
    if plain_alt && !s.palette.open && matches!(ev.key, Key::Up | Key::Down) {
        s.step_room(if ev.key == Key::Up { -1 } else { 1 }, ev.mods.shift);
        return true;
    }
    if ev.mods.shift {
        return false;
    }
    if ev.is_command(',') {
        s.open_settings();
        return true;
    }
    palette::on_key(s, ev, tx)
}

/// Keys nothing focused took: the global shortcuts, then Escape.
pub(crate) fn on_app_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    on_key(s, ev, tx) || s.escape(ev, tx)
}

impl AppState {
    /// Opens the room `by` places along the list as shown; with `unread`, the nearest one that
    /// way with something unread, counting a muted room only for a mention.
    pub(crate) fn step_room(&mut self, by: isize, unread: bool) {
        let mut rooms = self.snap.visible_rooms();
        // The sidebar's grouping: favourites, the rest, then low priority.
        rooms.sort_by_key(|r| {
            if r.favourite {
                0
            } else if r.low_priority {
                2
            } else {
                1
            }
        });
        let at = rooms.iter().position(|r| self.snap.active_room.as_deref() == Some(r.id.as_str()));
        let start = at.map_or(if by > 0 { -1 } else { rooms.len() as isize }, |i| i as isize);
        let next = std::iter::successors(Some(start + by), |i| Some(i + by))
            .map_while(|i| usize::try_from(i).ok().and_then(|i| rooms.get(i)))
            .find(|r| {
                !unread || r.mentions > 0 || (r.unread > 0 && r.notification_mode != NotificationMode::Muted)
            })
            .map(|r| r.id.clone());
        if let Some(id) = next {
            self.open_room(id);
        }
    }

    /// Escape with nothing else to close marks the room in view read and drops its "New" line.
    pub(crate) fn escape(&mut self, ev: &KeyEvent, tx: &Tx) -> bool {
        if ev.key != Key::Escape || ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.shift {
            return false;
        }
        let Some(room_id) = self.snap.active_room.clone() else {
            return false;
        };
        let busy = self.settings.is_some()
            || self.palette.open
            || self.nav_open
            || self.menu.is_some()
            || self.emoji.is_some()
            || self.gifs.is_open()
            || self.mentions.is_open()
            || self.respond.holds(&room_surface(&room_id))
            || self.viewers.contains_key(tx.window_key().unwrap_or("main"));
        if busy {
            return false;
        }
        self.mark_room_read();
        true
    }

    pub(crate) fn mark_room_read(&mut self) {
        let Some(room_id) = self.snap.active_room.clone() else {
            return;
        };
        self.new_line_seen = self.snap.first_unread.clone();
        let private = !self.send_read_receipts;
        self.dispatch(Action::MarkRead { room_id, private });
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use rune::{Key, Mods};

    #[test]
    fn settings_shortcut_and_palette() {
        let mut rt = app_rt();
        press(&mut rt, Key::Command(','), Mods::CMD);
        assert_eq!(rt.presented_focus_key(), Some("settings-account"));
        rt.click("settings-appearance");
        rt.click("theme-1");
        assert_eq!(rt.state.theme.name, "Dusk");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("settings").is_none());
        assert_eq!(rt.presented_focus_key(), Some("space-switcher"));

        press(&mut rt, Key::Command('k'), Mods::CMD);
        type_text(&mut rt, "!settings");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("palette").is_none());
        assert!(rt.find("settings").is_some());
        rt.set_viewport((600.0, 420.0), 2.0);
        rt.frame(0.0);
        assert_eq!(rt.find("settings"), Some((300.0, 210.0)));
        rt.pointer_down(5.0, 5.0);
        rt.pointer_up(5.0, 5.0);
        rt.frame(0.0);
        assert!(rt.find("settings").is_none());
    }

    fn room(rt: &Runtime<AppState>) -> &str {
        rt.state.snap.active_room.as_deref().unwrap_or_default()
    }

    #[test]
    fn alt_arrows_walk_the_room_list_and_shift_skips_to_unread() {
        let alt = Mods { alt: true, ..Mods::NONE };
        let alt_shift = Mods { alt: true, shift: true, ..Mods::NONE };
        // As shown: #design (a favourite), #general, Maya, #scratch (muted).
        let mut rt = app_rt();
        rt.click("draft-input");
        press(&mut rt, Key::Down, alt);
        assert_eq!(room(&rt), "r-maya");
        press(&mut rt, Key::Up, alt);
        press(&mut rt, Key::Up, alt);
        assert_eq!(room(&rt), "r-design");
        press(&mut rt, Key::Up, alt);
        assert_eq!(room(&rt), "r-design", "stops at the top");

        // Rooms read on a visit; a muted room's unread messages don't count.
        let mut rt = app_rt();
        press(&mut rt, Key::Down, alt_shift);
        assert_eq!(room(&rt), "r-maya");
        press(&mut rt, Key::Down, alt_shift);
        assert_eq!(room(&rt), "r-maya", "#scratch is muted");
        press(&mut rt, Key::Up, alt_shift);
        assert_eq!(room(&rt), "r-design", "skipping read #general");
    }

    #[test]
    fn escape_with_nothing_open_marks_the_room_read() {
        let mut rt = app_rt();
        rt.click("close-thread");
        rt.click("draft-input");
        assert!(rt.find("new-line").is_some());
        type_text(&mut rt, "@ma");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("mentions").is_none() && rt.find("new-line").is_some(), "first the popover");
        rt.state.draft.replace_text("");
        rt.click("reply-m9");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("new-line").is_some(), "then the reply strip");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("new-line").is_none());

        // With nothing focused too, and the palette offers it with its key.
        rt.click("room-r-design");
        assert!(rt.find("new-line").is_some());
        press(&mut rt, Key::Command('k'), Mods::CMD);
        type_text(&mut rt, "!mark room");
        assert_eq!(rt.state.palette_results()[0].hint, "Esc");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("palette").is_none() && rt.find("new-line").is_some(), "Escape closed the palette");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("new-line").is_none());
        assert!(rt.state.snap.rooms.iter().all(|r| r.id != "r-design" || r.unread == 0));
    }
}
