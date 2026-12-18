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
use std::collections::HashSet;
use tokio::sync::broadcast::error::RecvError;

const RECENT_SUBSCRIPTIONS: usize = 12;

impl Views {
    // Sliding sync only includes m.room.pinned_events for subscribed rooms.
    // Keep recently visited rooms subscribed so returning doesn't reset member sync.
    pub(super) async fn follow_rooms(&mut self, state: &Snapshot) {
        if let Some(active) = &state.active_room {
            self.recent_rooms.retain(|id| id != active);
            self.recent_rooms.push_front(active.clone());
            self.recent_rooms.truncate(RECENT_SUBSCRIPTIONS);
        }
        let sub_set: HashSet<String> =
            self.recent_rooms.iter().chain(self.pinned.keys().map(|(id, _)| id)).cloned().collect();
        if sub_set != self.subscribed_rooms {
            let ids: Vec<_> = sub_set.iter().filter_map(|id| <&RoomId>::try_from(id.as_str()).ok()).collect();
            self.room_list.set_room_subscriptions(&ids).await;
            self.subscribed_rooms = sub_set;
        }
        let open: HashSet<_> = state.active_room.iter().chain(self.pinned.keys().map(|(id, _)| id)).collect();
        self.details.retain(|id, _| open.contains(id));
        for id in &open {
            if !self.details.contains_key(*id)
                && let Some(feed) = self.details_task(id)
            {
                self.details.insert((*id).clone(), feed);
            }
        }
    }

    pub(super) fn merge_details(&mut self, state: &mut Snapshot) {
        state.popout_details.clear();
        let mut active = RoomDetails::default();
        for (room, feed) in &self.details {
            let details = feed.latest.borrow().clone();
            if Some(room) == state.active_room.as_ref() {
                active = details;
            } else {
                state.popout_details.insert(room.clone(), details);
            }
        }
        if active.pins != state.details.pins {
            self.previews = self.pin_previews(state, &active.pins);
        }
        state.pin_previews =
            self.previews.as_ref().map(|feed| feed.latest.borrow().clone()).unwrap_or_default();
        state.details = active;
    }

    fn details_task(&self, id: &str) -> Option<Feed<RoomDetails>> {
        let room = self.client.get_room(&RoomId::parse(id).ok()?)?;
        let mut changes = room.subscribe_to_updates();
        let (tx, latest) = Self::publisher(&self.changed, RoomDetails::default());
        let errors = self.tx.clone();
        let room_id = id.to_owned();
        let task = tokio::spawn(async move {
            let mut reported = false;
            let mut synced = room.are_members_synced();
            loop {
                // Members of a room we haven't joined are forbidden (invites, left rooms).
                if room.state() == RoomState::Joined {
                    match details_no_sync(&room).await {
                        Ok(value) => {
                            tx.publish(value);
                        }
                        // Once per opening: the next room change retries quietly.
                        Err(e) if !reported => {
                            reported = true;
                            let message = format!("Cannot load members: {e}");
                            let _ = errors.send(Update::RoomFailed { room_id: room_id.clone(), message });
                        }
                        Err(_) => (),
                    }
                    if !synced {
                        match room.sync_members().await {
                            Ok(()) => {
                                synced = true;
                                if let Ok(value) = details_no_sync(&room).await {
                                    tx.publish(value);
                                }
                            }
                            Err(e) if !reported => {
                                reported = true;
                                let message = format!("Cannot load members: {e}");
                                let _ = errors.send(Update::RoomFailed { room_id: room_id.clone(), message });
                            }
                            Err(_) => (),
                        }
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
                                            | "m.room.pinned_events"
                                            | "m.room.redaction"
                                    )
                                )
                            });
                            if !events.is_empty() || timeline {
                                break;
                            }
                        }
                        Ok(_) => (),
                        Err(RecvError::Lagged(_)) => break,
                        Err(RecvError::Closed) => return,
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
        self.recent_rooms.retain(|r| r != id);
        let next = state.neighbour(id).filter(|id| rooms.iter().any(|r| &r.id == id));
        if let Some(next) = next {
            self.select_room(next, state).await;
        } else {
            self.timeline = None;
            self.thread = None;
            state.active_room = None;
            self.follow_rooms(state).await;
            state.active_thread = None;
        }
    }
}

async fn details_no_sync(room: &Room) -> matrix_sdk::Result<RoomDetails> {
    let members = room.members_no_sync(RoomMemberships::ACTIVE).await?;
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
        can_pin: me.is_some_and(|m| m.can_send_state(StateEventType::RoomPinnedEvents)),
        pins: room.pinned_event_ids().unwrap_or_default().into_iter().map(String::from).collect(),
        members: roster.into(),
    })
}
