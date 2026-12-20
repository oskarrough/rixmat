//! Pending intent: what the user just asked the server for, laid over every snapshot
//! at once so the UI never waits on a round trip. An intent goes as soon as the server's
//! own state agrees, shortly after its call succeeds, or at once when the call fails, which
//! rolls the change back. It is not a cache.

use crate::{Action, PendingRoom, Snapshot};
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
}

impl Change {
    fn of(action: &Action, shown: &Snapshot) -> Option<Self> {
        Some(match action {
            Action::DeclineInvite(room_id) => Self::Decline(room_id.clone()),
            Action::AcceptInvite(room_id) => {
                let invite = shown.invites.iter().find(|i| &i.room_id == room_id)?;
                Self::Accept { room_id: room_id.clone(), name: invite.name.clone() }
            }
            _ => return None,
        })
    }

    /// Which part of the state this sets; a newer change to it replaces the older one.
    fn slot(&self) -> String {
        match self {
            Self::Decline(id) | Self::Accept { room_id: id, .. } => format!("invite:{id}"),
        }
    }

    /// The server's state already shows it.
    fn holds(&self, server: &Snapshot) -> bool {
        match self {
            Self::Decline(id) => !server.invites.iter().any(|i| &i.room_id == id),
            Self::Accept { room_id, .. } => server.rooms.iter().any(|r| &r.id == room_id),
        }
    }

    fn apply(&self, snap: &mut Snapshot) {
        match self {
            Self::Decline(id) => snap.invites.retain(|i| &i.room_id != id),
            Self::Accept { room_id, name } => {
                snap.invites.retain(|i| &i.room_id != room_id);
                snap.pending_rooms.push(PendingRoom {
                    key: room_id.clone(),
                    name: name.clone(),
                    status: "Joining…",
                });
            }
        }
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
            !i.change.holds(server) && i.succeeded.is_none_or(|at| at.elapsed() < GRACE)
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
}
