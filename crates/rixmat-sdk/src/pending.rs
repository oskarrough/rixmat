//! Pending intent: what the user just asked the server for, laid over every snapshot
//! at once so the UI never waits on a round trip. An intent goes as soon as the server's
//! own state agrees, shortly after its call succeeds, or at once when the call fails, which
//! rolls the change back. It is not a cache.

use crate::{
    Action, Member, Message, MessageKind, NotificationMode, PendingRoom, Reaction, Role, Room, RoomDetails, Snapshot,
};
use std::time::{Duration, Instant};

/// How long a call that succeeded may wait for sync to agree before its intent goes.
const GRACE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Pending {
    intents: Vec<Intent>,
    next: u64,
}

struct Intent {
    ticket: u64,
    change: Change,
    succeeded: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Change {
    Decline(String),
    Accept { room_id: String, name: String },
    /// A room joined by address, created, or a DM started: shown as pending until it lands.
    Arrive { key: String, name: String, status: &'static str, space: bool },
    Leave(String),
    Name { room_id: String, name: String },
    Topic { room_id: String, topic: String },
    Notify { room_id: String, mode: NotificationMode },
    Favourite { room_id: String, on: bool },
    LowPriority { room_id: String, on: bool },
    Member { room_id: String, user_id: String, present: bool },
    PinMessage { room_id: String, event_id: String, on: bool },
    Reaction { event_id: String, key: String, on: bool },
    Edit { event_id: String, body: String },
    Redact(String),
    Read(String),
}

impl Change {
    fn of(action: &Action, shown: &Snapshot) -> Option<Self> {
        let named = |name: &str| (!name.trim().is_empty()).then(|| name.trim().to_owned());
        Some(match action.clone() {
            Action::DeclineInvite(room_id) => Self::Decline(room_id),
            Action::AcceptInvite(room_id) => {
                let invite = shown.invites.iter().find(|i| i.room_id == room_id)?;
                Self::Accept { name: invite.name.clone(), room_id }
            }
            Action::JoinRoom(address) => {
                if shown.rooms.iter().any(|r| r.id == address.room) {
                    return None;
                }
                let key = address.room;
                Self::Arrive { name: key.clone(), key, status: "Joining…", space: false }
            }
            Action::CreateRoom { name, .. } => {
                let name = named(&name)?;
                Self::Arrive { key: format!("new:{name}"), name, status: "Creating…", space: false }
            }
            Action::CreateSpace { name } => {
                let name = named(&name)?;
                Self::Arrive { key: format!("new:{name}"), name, status: "Creating space…", space: true }
            }
            Action::StartDm(user_id) => {
                let user_id = named(&user_id)?;
                Self::Arrive { key: user_id.clone(), name: user_id, status: "Starting…", space: false }
            }
            Action::LeaveRoom(room_id) => Self::Leave(room_id),
            Action::RenameRoom { room_id, name } => Self::Name { room_id, name },
            Action::SetTopic { room_id, topic } => Self::Topic { room_id, topic },
            Action::SetRoomNotification { room_id, mode } => Self::Notify { room_id, mode },
            Action::SetRoomFavourite { room_id, favourite } => Self::Favourite { room_id, on: favourite },
            Action::SetRoomLowPriority { room_id, low_priority } => {
                Self::LowPriority { room_id, on: low_priority }
            }
            Action::InviteUser { room_id, user_id } => {
                Self::Member { room_id, user_id: named(&user_id)?, present: true }
            }
            Action::RemoveMember { room_id, user_id } => Self::Member { room_id, user_id, present: false },
            Action::PinMessage { room_id, event_id, pinned } => Self::PinMessage { room_id, event_id, on: pinned },
            Action::ToggleReaction { event_id, key, .. } => {
                let mine = message(shown, &event_id)?.reactions.iter().any(|r| r.key == key && r.by_me);
                Self::Reaction { event_id, key, on: !mine }
            }
            Action::Edit { event_id, body, .. } => Self::Edit { event_id, body: named(&body)? },
            Action::Redact { event_id, .. } => Self::Redact(event_id),
            Action::MarkRead { room_id, .. } => Self::Read(room_id),
            _ => return None,
        })
    }

    /// Which part of the state this sets; a newer change to it replaces the older one.
    fn slot(&self) -> String {
        match self {
            Self::Decline(id) | Self::Accept { room_id: id, .. } => format!("invite:{id}"),
            Self::Arrive { key, .. } => format!("arrive:{key}"),
            Self::Leave(id) => format!("leave:{id}"),
            Self::Name { room_id, .. } => format!("name:{room_id}"),
            Self::Topic { room_id, .. } => format!("topic:{room_id}"),
            Self::Notify { room_id, .. } => format!("notify:{room_id}"),
            // Favourite and low priority exclude each other, so they share a slot.
            Self::Favourite { room_id, .. } | Self::LowPriority { room_id, .. } => format!("tag:{room_id}"),
            Self::Member { room_id, user_id, .. } => format!("member:{room_id}:{user_id}"),
            Self::PinMessage { room_id, event_id, .. } => format!("pin:{room_id}:{event_id}"),
            Self::Reaction { event_id, key, .. } => format!("react:{event_id}:{key}"),
            Self::Edit { event_id, .. } | Self::Redact(event_id) => format!("body:{event_id}"),
            Self::Read(id) => format!("read:{id}"),
        }
    }

    /// The server's state already shows it.
    fn holds(&self, server: &Snapshot) -> bool {
        let room = |id: &str| server.rooms.iter().find(|r| r.id == id);
        match self {
            Self::Decline(id) => !server.invites.iter().any(|i| &i.room_id == id),
            Self::Accept { room_id, .. } => room(room_id).is_some(),
            Self::Arrive { key, name, space, .. } => {
                room(key).is_some()
                    || key.starts_with("new:")
                        && if *space {
                            server.spaces.iter().any(|s| &s.name == name)
                        } else {
                            server.rooms.iter().any(|r| &r.name == name)
                        }
            }
            Self::Leave(id) => room(id).is_none(),
            Self::Name { room_id, name } => room(room_id).is_some_and(|r| &r.name == name),
            Self::Topic { room_id, topic } => server.room_details(room_id).is_some_and(|d| &d.topic == topic),
            Self::Notify { room_id, mode } => room(room_id).is_some_and(|r| r.notification_mode == *mode),
            Self::Favourite { room_id, on } => room(room_id).is_some_and(|r| r.favourite == *on),
            Self::LowPriority { room_id, on } => room(room_id).is_some_and(|r| r.low_priority == *on),
            Self::Member { room_id, user_id, present } => server
                .room_details(room_id)
                .is_some_and(|d| d.members.iter().any(|m| &m.user_id == user_id) == *present),
            Self::PinMessage { room_id, event_id, on } => server.is_pinned(room_id, event_id) == *on,
            Self::Reaction { event_id, key, on } => message(server, event_id)
                .is_some_and(|m| m.reactions.iter().any(|r| &r.key == key && r.by_me) == *on),
            Self::Edit { event_id, body } => message(server, event_id).is_some_and(|m| &m.body == body),
            Self::Redact(id) => message(server, id).is_none_or(|m| m.kind == MessageKind::Redacted),
            Self::Read(id) => room(id).is_none_or(|r| r.unread == 0 && r.mentions == 0),
        }
    }

    /// A successful call is all the confirmation it gets: the backend then opens the room,
    /// which may not carry the name or address it was asked by.
    fn answered_by_success(&self) -> bool {
        matches!(self, Self::Arrive { key, .. } if !key.starts_with("new:"))
    }

    fn apply(&self, snap: &mut Snapshot) {
        match self {
            Self::Decline(id) => snap.invites.retain(|i| &i.room_id != id),
            Self::Accept { room_id, name } => {
                snap.invites.retain(|i| &i.room_id != room_id);
                snap.pending_rooms.push(PendingRoom { key: room_id.clone(), name: name.clone(), status: "Joining…" });
            }
            Self::Arrive { key, name, status, .. } => {
                snap.pending_rooms.push(PendingRoom { key: key.clone(), name: name.clone(), status });
            }
            Self::Leave(id) => snap.rooms.retain(|r| &r.id != id),
            Self::Name { room_id, name } => edit_room(snap, room_id, |r| r.name.clone_from(name)),
            Self::Topic { room_id, topic } => edit_details(snap, room_id, |d| d.topic.clone_from(topic)),
            Self::Notify { room_id, mode } => edit_room(snap, room_id, |r| r.notification_mode = *mode),
            Self::Favourite { room_id, on } => edit_room(snap, room_id, |r| {
                r.favourite = *on;
                r.low_priority &= !on;
            }),
            Self::LowPriority { room_id, on } => edit_room(snap, room_id, |r| {
                r.low_priority = *on;
                r.favourite &= !on;
            }),
            Self::Member { room_id, user_id, present } => edit_details(snap, room_id, |d| {
                let mut members: Vec<Member> = d.members.iter().filter(|m| &m.user_id != user_id).cloned().collect();
                if *present {
                    let joined = d.members.iter().find(|m| &m.user_id == user_id).cloned();
                    members.push(joined.unwrap_or_else(|| Member {
                        user_id: user_id.clone(),
                        name: user_id.trim_start_matches('@').split(':').next().unwrap_or(user_id).to_owned(),
                        avatar_url: None,
                        role: Role::Member,
                        invited: true,
                        can_remove: false,
                    }));
                }
                d.members = members.into();
            }),
            Self::PinMessage { room_id, event_id, on } => edit_details(snap, room_id, |d| {
                let mut pins: Vec<String> = d.pins.iter().filter(|p| *p != event_id).cloned().collect();
                if *on {
                    pins.push(event_id.clone());
                }
                d.pins = pins.into();
            }),
            Self::Reaction { event_id, key, on } => edit_message(snap, event_id, |m| {
                let i = m.reactions.iter().position(|r| &r.key == key);
                match (i, *on) {
                    (Some(i), on) if m.reactions[i].by_me != on => {
                        let r = &mut m.reactions[i];
                        r.by_me = on;
                        r.count = if on { r.count + 1 } else { r.count.saturating_sub(1) };
                        if r.count == 0 {
                            m.reactions.remove(i);
                        }
                    }
                    (None, true) => m.reactions.push(Reaction { key: key.clone(), count: 1, by_me: true }),
                    _ => {}
                }
            }),
            Self::Edit { event_id, body } => edit_message(snap, event_id, |m| {
                m.body.clone_from(body);
                m.edited = true;
            }),
            Self::Redact(id) => edit_message(snap, id, |m| {
                m.kind = MessageKind::Redacted;
                m.body = "Message deleted".into();
                m.reactions.clear();
                m.edited = false;
                m.reply_to = None;
            }),
            Self::Read(id) => edit_room(snap, id, |r| {
                r.unread = 0;
                r.mentions = 0;
            }),
        }
    }
}

fn message<'a>(snap: &'a Snapshot, id: &str) -> Option<&'a Message> {
    snap.messages.iter().find(|m| m.id == id)
}

fn edit_message(snap: &mut Snapshot, id: &str, f: impl FnOnce(&mut Message)) {
    if let Some(m) = snap.messages.iter_mut().find(|m| m.id == id) {
        f(m);
    }
}

fn edit_room(snap: &mut Snapshot, id: &str, f: impl FnOnce(&mut Room)) {
    if let Some(r) = snap.rooms.iter_mut().find(|r| r.id == id) {
        f(r);
    }
}

/// The room's details wherever they show: the open room's, or a popout's.
fn edit_details(snap: &mut Snapshot, id: &str, f: impl Fn(&mut RoomDetails)) {
    if snap.active_room.as_deref() == Some(id) {
        f(&mut snap.details);
    }
    if let Some(d) = snap.popout_details.get_mut(id) {
        f(d);
    }
}

impl Pending {
    /// Records the intent behind `action`, as it would change what is `shown`; the ticket
    /// travels with the action so its outcome can settle it.
    pub fn begin(&mut self, action: &Action, shown: &Snapshot) -> Option<u64> {
        let change = Change::of(action, shown)?;
        let slot = change.slot();
        self.intents.retain(|i| i.change.slot() != slot);
        self.next += 1;
        self.intents.push(Intent { ticket: self.next, change, succeeded: None });
        Some(self.next)
    }

    /// The server took the call; sync has `GRACE` to show it.
    pub fn succeeded(&mut self, ticket: u64) {
        if let Some(i) = self.intents.iter_mut().find(|i| i.ticket == ticket) {
            i.succeeded = Some(Instant::now());
        }
    }

    /// The call failed or never went out: the change rolls back.
    pub fn failed(&mut self, ticket: u64) {
        self.intents.retain(|i| i.ticket != ticket);
    }

    /// Forgets what the server now shows, or confirmed long enough ago.
    pub fn prune(&mut self, server: &Snapshot) {
        self.intents.retain(|i| {
            let answered = i.succeeded.is_some_and(|at| i.change.answered_by_success() || at.elapsed() >= GRACE);
            !answered && !i.change.holds(server)
        });
    }

    pub fn overlay(&self, snap: &mut Snapshot) {
        for i in &self.intents {
            i.change.apply(snap);
        }
    }

    pub fn clear(&mut self) {
        self.intents.clear();
    }
}

/// Locks a shared `Pending`, even after a panic elsewhere poisoned it.
pub(crate) fn lock(p: &std::sync::Mutex<Pending>) -> std::sync::MutexGuard<'_, Pending> {
    p.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Backend, FakeBackend};

    #[test]
    fn skip_hides_the_invite_until_the_server_answers_and_comes_back_on_failure() {
        let mut p = Pending::default();
        let server = FakeBackend::new().snapshot();
        let t = p.begin(&Action::DeclineInvite("r-rune".into()), &server).unwrap();
        let mut shown = server.clone();
        p.prune(&server);
        p.overlay(&mut shown);
        assert!(shown.invites.is_empty());
        p.failed(t);
        let mut shown = server.clone();
        p.overlay(&mut shown);
        assert_eq!(shown.invites.len(), 1);
    }

    #[test]
    fn an_intent_goes_once_sync_agrees() {
        let mut p = Pending::default();
        let mut server = FakeBackend::new().snapshot();
        p.begin(&Action::DeclineInvite("r-rune".into()), &server);
        server.invites.clear();
        p.prune(&server);
        server.invites = FakeBackend::new().snapshot().invites;
        p.overlay(&mut server);
        assert_eq!(server.invites.len(), 1, "a re-sent invite shows again");
    }

    /// Every action that asks the server for something shows its result before the server
    /// answers, rolls back exactly when it refuses, and settles on the same result otherwise.
    #[test]
    fn every_server_action_shows_at_once_and_rolls_back_on_failure() {
        let room = || "r-general".to_owned();
        let actions = [
            Action::DeclineInvite("r-rune".into()),
            Action::AcceptInvite("r-rune".into()),
            Action::JoinRoom(crate::RoomAddress { room: "!hq:matrix.org".into(), via: vec![] }),
            Action::CreateRoom { name: "#ops".into(), encrypted: true, space_id: None },
            Action::CreateSpace { name: "Work".into() },
            Action::StartDm("@new:matrix.org".into()),
            Action::LeaveRoom("r-notes".into()),
            Action::RenameRoom { room_id: room(), name: "#all-hands".into() },
            Action::SetTopic { room_id: room(), topic: "Quiet please".into() },
            Action::SetRoomNotification { room_id: room(), mode: NotificationMode::Muted },
            Action::SetRoomFavourite { room_id: room(), favourite: true },
            Action::SetRoomLowPriority { room_id: "r-design".into(), low_priority: true },
            Action::InviteUser { room_id: room(), user_id: "@bob:matrix.org".into() },
            Action::RemoveMember { room_id: room(), user_id: "@alex:matrix.org".into() },
            Action::PinMessage { room_id: room(), event_id: "m5".into(), pinned: true },
            Action::PinMessage { room_id: room(), event_id: "m1".into(), pinned: false },
            Action::ToggleReaction { room_id: room(), event_id: "m2".into(), key: "🎉".into() },
            Action::ToggleReaction { room_id: room(), event_id: "m1".into(), key: "👍".into() },
            Action::Edit { room_id: room(), event_id: "m2".into(), body: "Edited".into() },
            Action::Redact { room_id: room(), event_id: "m1".into() },
            Action::MarkRead { room_id: "r-design".into(), private: false },
        ];
        for action in actions {
            let name = format!("{action:?}");
            let (mut fake, server) = FakeBackend::held();
            let before = fake.snapshot();
            fake.dispatch(action.clone());
            let shown = fake.snapshot();
            assert_eq!(server.waiting(), 1, "{name} goes to the server");
            assert_ne!(shown, before, "{name} shows before the server answers");

            server.answer(Some("refused"));
            fake.catch_up();
            let back = fake.snapshot();
            assert_eq!(back.last_error.as_deref(), Some("refused"), "{name}");
            assert_eq!(Snapshot { last_error: None, ..back }, before, "{name} rolls back");

            let (mut fake, server) = FakeBackend::held();
            fake.dispatch(action);
            server.answer(None);
            fake.catch_up();
            let landed = fake.snapshot();
            assert!(landed.last_error.is_none() && landed.pending_rooms.is_empty(), "{name}: {landed:?}");
            assert!(fake.pending.intents.is_empty(), "{name} leaves no intent once the server agrees");
        }
    }
}
