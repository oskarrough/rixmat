//! System notifications for new messages, following each room's notification mode.
//! Clicking one opens that room and raises the window.

use crate::state::AppState;
use rixmat_sdk::{AuthState, NotificationMode, Snapshot};
use rune::AppHandle;
use rune_notify::Notification;
use std::collections::HashMap;

/// Remembers each room's counts so only growth notifies.
#[derive(Default)]
pub struct Notifier {
    /// Unread and mention counts per room id, as last seen.
    seen: HashMap<String, (u32, u32)>,
}

impl Notifier {
    /// Notifications for what arrived since the last snapshot. Rooms seen for
    /// the first time only set the baseline, so sign-in doesn't flood.
    pub fn diff(&mut self, snap: &Snapshot, focused: bool) -> Vec<Notification> {
        if snap.auth != AuthState::SignedIn {
            self.seen.clear();
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen = HashMap::with_capacity(snap.rooms.len());
        for room in &snap.rooms {
            let now = (room.unread, room.mentions);
            seen.insert(room.id.clone(), now);
            let Some(&(unread, mentions)) = self.seen.get(&room.id) else {
                continue;
            };
            let watching = focused && snap.active_room.as_deref() == Some(room.id.as_str());
            let mentioned = room.mentions > mentions;
            let notify = match room.notification_mode {
                NotificationMode::All => true,
                NotificationMode::Mentions => mentioned,
                NotificationMode::Muted => false,
            };
            if watching || room.unread <= unread || !notify {
                continue;
            }
            let body = room.preview.clone().unwrap_or_else(|| match (mentioned, room.unread) {
                (true, _) => "Mentioned you".into(),
                (false, 1) => "New message".into(),
                (false, n) => format!("{n} new messages"),
            });
            out.push(
                Notification::new(format!("room-{}", room.id), room.name.clone())
                    .body(body)
                    .group(room.id.clone())
                    .info("room", room.id.clone()),
            );
        }
        self.seen = seen;
        out
    }
}

/// Posts off the UI thread: the first post on Linux may wait on the bus.
pub fn post(notes: Vec<Notification>) {
    if notes.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new().name("rixmat-notify".into()).spawn(move || {
        for n in &notes {
            rune_notify::post(n);
        }
    });
    if let Err(e) = spawned {
        eprintln!("Cannot post notifications: {e}");
    }
}

/// A click opens the notification's room and brings the window forward.
pub fn on_click(handle: AppHandle<AppState>) {
    let handle = std::sync::Mutex::new(handle);
    rune_notify::on_click(move |click| {
        let Some(room) = click.get("room").map(str::to_owned) else {
            return;
        };
        let handle = match handle.lock() {
            Ok(h) => h.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        handle.update(move |s, _| s.open_room(room));
        match click.activation_token() {
            Some(token) => handle.activate(token),
            None => {
                handle.focus();
                rune_notify::bring_to_front();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rixmat_sdk::Room;

    fn room(id: &str, unread: u32, mentions: u32, is_dm: bool) -> Room {
        Room {
            id: id.into(),
            space_ids: Vec::new(),
            name: id.to_uppercase(),
            avatar_url: None,
            unread,
            encrypted: true,
            is_dm,
            mentions,
            preview: (id == "dm").then(|| "hi there".into()),
            notification_mode: if is_dm { NotificationMode::All } else { NotificationMode::Mentions },
            favourite: false,
            low_priority: false,
        }
    }

    fn snap(rooms: Vec<Room>, active: Option<&str>) -> Snapshot {
        Snapshot {
            auth: AuthState::SignedIn,
            rooms,
            active_room: active.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn notifies_dms_and_mentions_once_they_grow() {
        let mut n = Notifier::default();
        let base = vec![room("dm", 0, 0, true), room("group", 3, 0, false)];
        assert!(n.diff(&snap(base, None), true).is_empty(), "first sight is the baseline");

        let grown = vec![room("dm", 1, 0, true), room("group", 5, 0, false)];
        let out = n.diff(&snap(grown, None), true);
        assert_eq!(out.len(), 1, "plain group chatter stays quiet");

        let mention = vec![room("dm", 1, 0, true), room("group", 6, 1, false)];
        assert_eq!(n.diff(&snap(mention, None), true).len(), 1);

        let same = vec![room("dm", 1, 0, true), room("group", 6, 1, false)];
        assert!(n.diff(&snap(same, None), true).is_empty());
    }

    #[test]
    fn active_room_is_quiet_only_while_focused() {
        let mut n = Notifier::default();
        n.diff(&snap(vec![room("dm", 0, 0, true)], Some("dm")), true);
        assert!(n.diff(&snap(vec![room("dm", 1, 0, true)], Some("dm")), true).is_empty());
        assert_eq!(n.diff(&snap(vec![room("dm", 2, 0, true)], Some("dm")), false).len(), 1);
    }

    #[test]
    fn room_mode_decides_what_notifies() {
        let mut n = Notifier::default();
        let mut group = room("group", 0, 0, false);
        group.notification_mode = NotificationMode::All;
        let mut muted = room("muted", 0, 0, true);
        muted.notification_mode = NotificationMode::Muted;
        let mut mentions = room("mentions", 0, 0, false);
        mentions.notification_mode = NotificationMode::Mentions;
        n.diff(&snap(vec![group.clone(), muted.clone(), mentions.clone()], None), true);

        group.unread = 1;
        muted.unread = 1;
        muted.mentions = 1;
        mentions.unread = 3;
        assert_eq!(n.diff(&snap(vec![group.clone(), muted.clone(), mentions.clone()], None), true).len(), 1);

        mentions.mentions = 1;
        mentions.unread = 4;
        assert_eq!(n.diff(&snap(vec![group, muted, mentions], None), true).len(), 1);
    }

    #[test]
    fn signing_out_resets_the_baseline() {
        let mut n = Notifier::default();
        n.diff(&snap(vec![room("dm", 0, 0, true)], None), true);
        n.diff(&Snapshot::default(), true);
        assert!(n.diff(&snap(vec![room("dm", 4, 0, true)], None), true).is_empty());
    }
}
