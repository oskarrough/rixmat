use super::{Feed, Task, Update, Views};
use crate::{Message, Snapshot, excerpt};
use anyhow::{Context, Result};
use futures_util::{StreamExt, stream};
use matrix_sdk::{
    Room,
    ruma::{
        EventId, RoomId,
        events::{
            AnySyncMessageLikeEvent, AnySyncTimelineEvent, room::pinned_events::RoomPinnedEventsEventContent,
        },
    },
};
use std::sync::Arc;

impl Views {
    pub(super) fn pin_message(&self, room_id: String, event_id: String, pinned: bool) {
        let writes = self.pin_writes.clone();
        self.spawn(async move |client, _| {
            let room = client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
            let id = EventId::parse(event_id)?;
            // Every write replaces the list. A second click can beat the first write's sync echo.
            let _guard = writes.lock().await;
            let mut ids = room.load_pinned_events().await?.unwrap_or_default();
            if ids.contains(&id) != pinned {
                if pinned {
                    ids.push(id);
                } else {
                    ids.retain(|e| e != &id);
                }
                room.send_state_event(RoomPinnedEventsEventContent::new(ids)).await?;
            }
            Ok(())
        });
    }

    pub(super) fn pin_previews(&self, state: &Snapshot, pins: &[String]) -> Option<Feed<Arc<[Message]>>> {
        let loaded: std::collections::HashSet<_> =
            state.timeline_messages().into_iter().map(|m| &m.id).collect();
        let missing: Vec<_> = pins.iter().filter(|id| !loaded.contains(*id)).cloned().collect();
        if missing.is_empty() {
            return None;
        }
        let room = self.client.get_room(&RoomId::parse(state.active_room.as_ref()?).ok()?)?;
        let (tx, latest) = Self::publisher(&self.changed, Arc::default());
        let errors = self.tx.clone();
        let task = tokio::spawn(async move {
            let mut jobs = stream::iter(missing).map(|id| preview(&room, id)).buffer_unordered(4);
            let mut previews = vec![];
            while let Some(result) = jobs.next().await {
                match result {
                    Ok(m) => previews.push(m),
                    Err(e) => {
                        let _ = errors.send(Update::Failed(format!("Cannot load pinned message: {e}")));
                    }
                }
            }
            tx.publish(previews.into());
        });
        Some(Feed { latest, _task: Task(vec![task]) })
    }
}

async fn preview(room: &Room, id: String) -> Result<Message> {
    let event = room.load_or_fetch_event(&EventId::parse(&id)?, None).await?.raw().deserialize()?;
    let sender = event.sender();
    let body = match &event {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(m)) => {
            m.as_original().map_or_else(|| "Message deleted".into(), |m| excerpt(m.content.body()))
        }
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(_)) => {
            "Unable to decrypt this message".into()
        }
        _ => "Unsupported event".into(),
    };
    Ok(Message {
        id,
        room_id: room.room_id().to_string(),
        sender: sender.to_string(),
        sender_name: room
            .get_member_no_sync(sender)
            .await?
            .map_or_else(|| sender.localpart().to_owned(), |m| m.name().to_owned()),
        timestamp_ms: Some(event.origin_server_ts().0.into()),
        body,
        ..Default::default()
    })
}
