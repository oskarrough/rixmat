use crate::{FakeBackend, NotificationMode, Room, Snapshot};
use matrix_sdk::ruma::UserId;
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Admin,
    Moderator,
    Member,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub user_id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub role: Role,
    pub invited: bool,
    pub can_remove: bool,
}

/// One open room. Keep the roster cheap to share across timeline updates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomDetails {
    pub topic: String,
    pub can_rename: bool,
    pub can_set_topic: bool,
    /// The user may notify everyone with `@room`.
    pub can_mention_room: bool,
    pub can_pin: bool,
    pub pins: Arc<[String]>,
    pub members: Arc<[Member]>,
}

impl Snapshot {
    pub fn room_details(&self, room: &str) -> Option<&RoomDetails> {
        if self.active_room.as_deref() == Some(room) {
            Some(&self.details)
        } else {
            self.popout_details.get(room)
        }
    }

    pub fn is_pinned(&self, room: &str, id: &str) -> bool {
        self.room_details(room).is_some_and(|d| d.pins.iter().any(|pin| pin == id))
    }

    /// The visible room after `id`, or before it when it is last.
    pub fn neighbour(&self, id: &str) -> Option<String> {
        let rooms = self.visible_rooms();
        let i = rooms.iter().position(|r| r.id == id);
        let next = match i {
            Some(i) => rooms.get(i + 1).or_else(|| rooms[..i].last()),
            None => rooms.first(),
        };
        next.map(|r| r.id.clone())
    }
}

fn sample(id: &str, name: &str, role: Role) -> Member {
    Member {
        user_id: format!("@{id}:matrix.org"),
        name: name.into(),
        avatar_url: matches!(id, "oskar" | "maya").then(|| format!("mxc://fake/avatar-{id}")),
        role,
        invited: false,
        can_remove: role != Role::Admin,
    }
}

pub(super) fn empty_room() -> RoomDetails {
    RoomDetails {
        can_rename: true,
        can_set_topic: true,
        can_mention_room: true,
        can_pin: true,
        members: [sample("oskar", "Oskar", Role::Admin)].into(),
        ..Default::default()
    }
}

pub(super) fn samples() -> HashMap<String, RoomDetails> {
    let me = sample("oskar", "Oskar", Role::Admin);
    let general = RoomDetails {
        pins: ["m1".into(), "m8".into()].into(),
        topic: "Team news, release notes and Friday demos".into(),
        members: [
            me.clone(),
            sample("kumbel", "Kumbel Nilsen", Role::Moderator),
            sample("alex", "Alex Rivera", Role::Member),
            sample("maya", "Maya", Role::Member),
            Member { invited: true, ..sample("sam", "Sam Park", Role::Member) },
        ]
        .into(),
        ..empty_room()
    };
    let dm = RoomDetails { members: [me, sample("maya", "Maya", Role::Admin)].into(), ..empty_room() };
    let design = RoomDetails {
        members: [
            sample("maya", "Maya", Role::Admin),
            Member { can_remove: false, ..sample("oskar", "Oskar", Role::Member) },
        ]
        .into(),
        ..Default::default()
    };
    HashMap::from([("r-general".into(), general), ("r-maya".into(), dm), ("r-design".into(), design)])
}

impl FakeBackend {
    pub(super) fn update_member(&mut self, room_id: String, user_id: String, invite: bool) {
        let Ok(id) = UserId::parse(&user_id) else {
            self.state.last_error = Some("Enter a Matrix ID like @user:server".into());
            return;
        };
        let details = self.details.entry(room_id).or_insert_with(empty_room);
        let mut members = details.members.to_vec();
        if invite {
            if members.iter().any(|m| m.user_id == user_id) {
                self.state.last_error = Some("Already in this room".into());
                return;
            }
            members.push(Member {
                user_id,
                name: id.localpart().into(),
                avatar_url: None,
                role: Role::Member,
                invited: true,
                can_remove: true,
            });
        } else {
            members.retain(|m| m.user_id != user_id || !m.can_remove);
        }
        details.members = members.into();
    }

    pub(super) fn start_dm(&mut self, user_id: &str) {
        let Ok(user) = UserId::parse(user_id) else {
            self.state.last_error = Some("Enter a Matrix ID like @user:server".into());
            return;
        };
        if user_id == self.state.user_id {
            self.state.last_error = Some("Choose someone else to message".into());
            return;
        }
        self.state.active_space = None;
        if let Some(room) = self.state.rooms.iter().find(|r| {
            r.is_dm
                && self
                    .details
                    .get(&r.id)
                    .is_some_and(|d| d.members.len() == 2 && d.members.iter().any(|m| m.user_id == user_id))
        }) {
            self.open_room(Some(room.id.clone()));
            return;
        }
        let id = format!("r-{}", self.next_id());
        let name = self
            .details
            .values()
            .flat_map(|d| d.members.iter())
            .find(|m| m.user_id == user_id)
            .map_or_else(|| user.localpart().into(), |m| m.name.clone());
        self.state.rooms.push(Room {
            id: id.clone(),
            space_ids: Vec::new(),
            name: name.clone(),
            avatar_url: None,
            unread: 0,
            encrypted: true,
            is_dm: true,
            mentions: 0,
            preview: None,
            notification_mode: NotificationMode::All,
            favourite: false,
            low_priority: false,
        });
        let invited = Member {
            user_id: user_id.into(),
            name,
            avatar_url: None,
            role: Role::Admin,
            invited: true,
            can_remove: false,
        };
        self.details.insert(
            id.clone(),
            RoomDetails { members: [sample("oskar", "Oskar", Role::Admin), invited].into(), ..empty_room() },
        );
        self.open_room(Some(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Backend};

    #[test]
    fn a_dm_that_grew_into_a_group_is_no_longer_private() {
        let mut fake = FakeBackend::new();
        fake.dispatch(Action::InviteUser { room_id: "r-maya".into(), user_id: "@sam:matrix.org".into() });
        fake.dispatch(Action::StartDm("@maya:matrix.org".into()));
        let s = fake.snapshot();
        assert_ne!(s.active_room.as_deref(), Some("r-maya"));
        assert_eq!(s.details.members.len(), 2);
    }
}
