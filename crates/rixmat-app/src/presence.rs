//! Typing notices and read receipts: telling the room we're typing or looking, and
//! remembering what we already told it so frames don't repeat requests.

use crate::state::{AppState, account};
use rixmat_sdk::Action;
use rune::{Tx, WakeKey};
use std::collections::HashMap;
use std::time::Duration;

/// How long after the last edit we tell the room typing stopped.
const TYPING_IDLE: f64 = 4.0;
/// Matrix typing notices outlive this briefly; refresh just before they lapse.
const TYPING_RESEND: f64 = 3.0;
const TYPING_WAKE: WakeKey = WakeKey::new(0x7479);

#[derive(Default)]
pub(crate) struct Presence {
    /// The room we last told we're typing in, until we tell it we stopped.
    typing_room: Option<String>,
    typing_since: f64,
    typing_until: f64,
    /// The newest message we sent a read receipt for, per room.
    read_mark: HashMap<String, String>,
}

impl Presence {
    pub(crate) fn typing_room(&self) -> Option<&str> {
        self.typing_room.as_deref()
    }
}

impl AppState {
    pub(crate) fn toggle_typing_notices(&mut self) {
        self.send_typing = !self.send_typing;
        if !self.send_typing {
            self.typing_stop();
        }
        self.save_prefs();
    }

    pub(crate) fn toggle_read_receipts(&mut self) {
        self.send_read_receipts = !self.send_read_receipts;
        self.save_prefs();
    }

    /// Follows the room composer's text: tells the room we're typing while there is text,
    /// stops when it is cleared, sent or idle for a few seconds.
    pub(crate) fn typing_changed(&mut self, room_id: Option<String>, has_text: bool, tx: &mut Tx) {
        let room = if self.send_typing && account(&self.snap).is_some() && has_text { room_id } else { None };
        let Some(room) = room else {
            self.typing_stop();
            tx.cancel_wake(TYPING_WAKE);
            return;
        };
        let clock = tx.clock();
        let active =
            self.presence.typing_room.as_deref() == Some(room.as_str()) && clock < self.presence.typing_until;
        if !active {
            self.typing_stop();
            self.presence.typing_room = Some(room.clone());
            self.presence.typing_since = clock;
            self.backend.dispatch(Action::SetTyping { room_id: room, typing: true });
        } else if clock - self.presence.typing_since >= TYPING_RESEND {
            self.presence.typing_since = clock;
            if let Some(room) = self.presence.typing_room.clone() {
                self.backend.dispatch(Action::SetTyping { room_id: room, typing: true });
            }
        }
        self.presence.typing_until = clock + TYPING_IDLE;
        tx.wake_after_key(TYPING_WAKE, Duration::from_secs_f64(TYPING_IDLE));
    }

    pub(crate) fn typing_stop(&mut self) {
        if let Some(room) = self.presence.typing_room.take() {
            self.backend.dispatch(Action::SetTyping { room_id: room, typing: false });
        }
    }
}

/// Runs at the start of every frame: stops typing once the draft has been idle, and marks the
/// room in view read when the window is focused and the newest message is on screen.
pub(crate) fn poll(s: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = crate::join::poll(s, clock, tx);
    if let Some(room) = s.presence.typing_room.clone() {
        if clock >= s.presence.typing_until {
            s.backend.dispatch(Action::SetTyping { room_id: room, typing: false });
            s.presence.typing_room = None;
            changed = true;
        } else if clock - s.presence.typing_since >= TYPING_RESEND {
            s.presence.typing_since = clock;
            s.backend.dispatch(Action::SetTyping { room_id: room, typing: true });
            let left = (s.presence.typing_until - clock).max(0.1);
            tx.wake_after_key(TYPING_WAKE, Duration::from_secs_f64(left));
        }
    }
    let room_in_view =
        s.focused && account(&s.snap).is_some() && s.settings.is_none() && !s.palette.open && !s.nav_open;
    if !room_in_view {
        return changed;
    }
    let Some(room_id) = s.snap.active_room.clone() else {
        return changed;
    };
    let latest =
        s.snap.timeline_messages().into_iter().rev().find(|m| m.acknowledged()).map(|m| m.id.clone());
    let Some(latest) = latest else {
        return changed;
    };
    let unread = s.snap.active_room_info().is_some_and(|r| r.unread > 0);
    let sent = match s.presence.read_mark.get(&room_id) {
        Some(id) => id != &latest,
        None => unread,
    };
    if sent {
        s.presence.read_mark.insert(room_id.clone(), latest);
        let private = !s.send_read_receipts;
        s.dispatch(Action::MarkRead { room_id, private });
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use std::sync::{Arc, Mutex};

    fn typing_calls(actions: &Arc<Mutex<Vec<Action>>>) -> Vec<(String, bool)> {
        actions
            .lock()
            .map(|log| {
                log.iter()
                    .filter_map(|action| match action {
                        Action::SetTyping { room_id, typing } => Some((room_id.clone(), *typing)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn read_calls(actions: &Arc<Mutex<Vec<Action>>>) -> Vec<(String, bool)> {
        actions
            .lock()
            .map(|log| {
                log.iter()
                    .filter_map(|action| match action {
                        Action::MarkRead { room_id, private } => Some((room_id.clone(), *private)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn typing_starts_with_text_and_stops_on_idle_send_or_clear() {
        let (mut rt, actions) = recording_rt();
        rt.click("draft-input");
        type_text(&mut rt, "hi");
        assert_eq!(typing_calls(&actions), [("r-general".into(), true)]);

        rt.frame(1.0);
        assert_eq!(typing_calls(&actions).len(), 1, "still within a few seconds idle");
        rt.frame(3.2);
        assert_eq!(typing_calls(&actions).last(), Some(&("r-general".into(), false)), "idle stops it");

        press(&mut rt, Key::Backspace, Mods::NONE);
        assert_eq!(typing_calls(&actions).last(), Some(&("r-general".into(), true)));
        press(&mut rt, Key::Backspace, Mods::NONE);
        assert_eq!(typing_calls(&actions).last(), Some(&("r-general".into(), false)), "clearing stops it");

        type_text(&mut rt, "again");
        let before = typing_calls(&actions).len();
        press(&mut rt, Key::Enter, Mods::NONE);
        let calls = typing_calls(&actions);
        assert!(calls.len() > before && calls.last() == Some(&("r-general".into(), false)), "send stops it");
    }

    #[test]
    fn typing_switch_off_sends_nothing() {
        let (mut rt, actions) = recording_rt();
        rt.click("settings-open");
        rt.click("settings-account");
        rt.click("typing-notices");
        rt.click("settings-close");
        rt.click("draft-input");
        type_text(&mut rt, "quiet");
        assert!(typing_calls(&actions).is_empty(), "{:?}", typing_calls(&actions));
    }

    #[test]
    fn read_receipt_waits_for_focus_and_respects_privacy_switch() {
        let (mut rt, actions) = recording_rt();
        rt.click("room-r-maya");
        rt.frame(1.0 / 60.0);
        assert_eq!(read_calls(&actions), [("r-maya".into(), false)]);
        assert_eq!(rt.state.snap.rooms.iter().find(|r| r.id == "r-maya").unwrap().unread, 0);

        let (mut rt, actions) = recording_rt();
        rt.state.focused = false;
        rt.click("room-r-maya");
        rt.frame(1.0 / 60.0);
        assert!(read_calls(&actions).is_empty(), "unfocused windows don't mark read");
        assert_eq!(rt.state.snap.rooms.iter().find(|r| r.id == "r-maya").unwrap().unread, 1);
        rt.state.focused = true;
        rt.frame(1.0 / 60.0);
        assert_eq!(read_calls(&actions), [("r-maya".into(), false)]);
        assert_eq!(rt.state.snap.rooms.iter().find(|r| r.id == "r-maya").unwrap().unread, 0);

        let (mut rt, actions) = recording_rt();
        rt.click("settings-open");
        rt.click("settings-account");
        rt.click("read-receipts");
        rt.click("settings-close");
        rt.click("room-r-maya");
        rt.frame(1.0 / 60.0);
        assert_eq!(read_calls(&actions), [("r-maya".into(), true)], "receipts off sends private receipts");
    }
}
