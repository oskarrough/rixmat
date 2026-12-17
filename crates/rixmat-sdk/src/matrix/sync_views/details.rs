use super::{Feed, Task, Update, Views};
use crate::{Member, Role, RoomDetails, Snapshot};
use matrix_sdk::{
    Room, RoomMemberships, RoomState,
    room::RoomMemberRole,
    ruma::{
        RoomId,
        events::{StateEventType, room::member::MembershipState},
    },
    sync::{RoomUpdate, State},
};
use tokio::sync::broadcast::error::RecvError;

impl Views {
    pub(super) fn details_task(&self, id: &str) -> Option<Feed<RoomDetails>> {
        let room = self.client.get_room(&RoomId::parse(id).ok()?)?;
        let mut changes = room.subscribe_to_updates();
        let (tx, latest) = Self::publisher(&self.changed, RoomDetails::default());
        let errors = self.tx.clone();
        let task = tokio::spawn(async move {
            loop {
                match details(&room).await {
                    Ok(value) => {
                        tx.publish(value);
                    }
                    Err(e) => {
                        let _ = errors.send(Update::Failed(format!("Cannot load members: {e}")));
                    }
                }
                loop {
                    match changes.recv().await {
                        Ok(RoomUpdate::Joined { updates, .. }) => {
                            let (State::Before(events) | State::After(events)) = updates.state;
                            let timeline = updates.timeline.events.iter().any(|e| {
                                matches!(
                                    e.kind.event_type().as_deref(),
                                    Some(
                                        "m.room.member"
                                            | "m.room.power_levels"
                                            | "m.room.topic"
                                            | "m.room.redaction"
                                    )
                                )
                            });
                            if !events.is_empty() || timeline {
                                break;
                            }
                        }
                        Err(RecvError::Lagged(_)) => break,
                        _ => return,
                    }
                }
            }
        });
        Some(Feed { latest, _task: Task(vec![task]) })
    }

    // Follow the synced membership, not the click: a failed leave must keep the room open.
    pub(super) async fn follow_leave(&mut self, state: &mut Snapshot, rooms: &[crate::Room]) {
        let Some(id) = state.active_room.as_deref() else { return };
        if rooms.iter().any(|r| r.id == id) {
            return;
        }
        let Some(room) = RoomId::parse(id).ok().and_then(|id| self.client.get_room(&id)) else { return };
        if !matches!(room.state(), RoomState::Left | RoomState::Banned) {
            return;
        }
        let next = state.neighbour(id).filter(|id| rooms.iter().any(|r| &r.id == id));
        if let Some(next) = next {
            self.select_room(next, state).await;
        } else {
            self.details = None;
            self.timeline = None;
            self.thread = None;
            state.details = RoomDetails::default();
            state.active_room = None;
            state.active_thread = None;
        }
    }
}

async fn details(room: &Room) -> matrix_sdk::Result<RoomDetails> {
    let members = room.members(RoomMemberships::ACTIVE).await?;
    let me = members.iter().find(|m| m.user_id() == room.own_user_id());
    let mut roster: Vec<_> = members
        .iter()
        .map(|member| Member {
            user_id: member.user_id().to_string(),
            name: member.name().to_owned(),
            avatar_url: member.avatar_url().map(ToString::to_string),
            role: match member.suggested_role_for_power_level() {
                RoomMemberRole::Creator | RoomMemberRole::Administrator => Role::Admin,
                RoomMemberRole::Moderator => Role::Moderator,
                _ => Role::Member,
            },
            invited: member.membership() == &MembershipState::Invite,
            can_remove: me.is_some_and(|me| me.can_kick() && me.power_level() > member.power_level()),
        })
        .collect();
    roster.sort_by_cached_key(|m| (m.role, m.name.to_lowercase()));
    Ok(RoomDetails {
        topic: room.topic().unwrap_or_default(),
        can_rename: me.is_some_and(|m| m.can_send_state(StateEventType::RoomName)),
        can_set_topic: me.is_some_and(|m| m.can_send_state(StateEventType::RoomTopic)),
        can_mention_room: me.is_some_and(|m| m.can_trigger_room_notification()),
        members: roster.into(),
    })
}
