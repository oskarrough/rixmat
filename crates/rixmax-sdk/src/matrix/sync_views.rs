//! Live Matrix views: room list, spaces, the active room's timeline and the
//! open thread. Each subscription runs as its own task and sends a projected,
//! Matrix-free update back to the actor; dropping a [`Task`] ends it.

use crate::{
    Action, Feature, Invite, Message, MessageKind, Reaction, Room, Snapshot, Space,
};
use super::media::MediaStore;
use anyhow::{Context, Result};
use futures_util::StreamExt;
use matrix_sdk::{
    Client, RoomState,
    attachment::{AttachmentInfo, BaseImageInfo},
    ruma::{
        EventId, OwnedServerName, RoomId, UInt, UserId,
        api::client::{
            receipt::create_receipt::v3::ReceiptType,
            room::{
                Visibility,
                create_room::v3::{CreationContent, Request as CreateRoomRequest, RoomPreset},
            },
        },
        events::{
            InitialStateEvent,
            room::{
                MediaSource,
                encryption::RoomEncryptionEventContent,
                message::{MessageType, RoomMessageEventContent, TextMessageEventContent},
            },
            space::{child::SpaceChildEventContent, parent::SpaceParentEventContent},
        },
        room::RoomType,
        serde::Raw,
    },
};
use matrix_sdk_ui::{
    RoomListService, Timeline,
    eyeball_im::Vector,
    room_list_service::filters::{
        BoxedFilterFn, new_filter_any, new_filter_invite, new_filter_joined,
    },
    spaces::SpaceService,
    timeline::{
        AttachmentConfig, AttachmentSource, EventTimelineItem, MsgLikeKind, RoomExt,
        TimelineEventItemId, TimelineFocus, TimelineItem,
    },
};
use std::{collections::HashMap, pin::pin, sync::Arc, time::Duration};
use tokio::{
    sync::{broadcast::error::RecvError, mpsc, watch},
    task::JoinHandle,
};

const ROOM_PAGE: usize = 1000;
const BACKFILL: u16 = 50;

pub(super) enum Update {
    Rooms { rooms: Vec<Room>, invites: Vec<Invite> },
    Spaces { spaces: Vec<Space>, parents: HashMap<String, Vec<String>> },
    Timeline { room_id: String, root: Option<String>, messages: Vec<Message> },
    Select(String),
    Failed(String),
}

/// Background work that stops when dropped.
struct Task(Vec<JoinHandle<()>>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.iter().for_each(JoinHandle::abort);
    }
}

struct Live {
    room_id: String,
    root: Option<String>,
    timeline: Arc<Timeline>,
    _task: Task,
}

pub(super) struct Views {
    client: Client,
    room_list: Arc<RoomListService>,
    tx: mpsc::UnboundedSender<Update>,
    rx: mpsc::UnboundedReceiver<Update>,
    debug: watch::Sender<bool>,
    rooms: Option<Task>,
    spaces: Option<Task>,
    timeline: Option<Live>,
    thread: Option<Live>,
    /// Rooms and threads a popout keeps open, with their latest messages.
    pinned: HashMap<(String, Option<String>), (Live, Vec<Message>)>,
    media: Arc<MediaStore>,
    parents: HashMap<String, Vec<String>>,
    main: Vec<Message>,
    replies: Vec<Message>,
}

impl Views {
    pub(super) fn start(
        client: Client,
        room_list: Arc<RoomListService>,
        media: Arc<MediaStore>,
        state: &Snapshot,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut views = Self {
            client,
            room_list,
            tx,
            rx,
            debug: watch::Sender::new(state.features.debug_inspector),
            rooms: None,
            spaces: None,
            timeline: None,
            thread: None,
            pinned: HashMap::new(),
            media,
            parents: HashMap::new(),
            main: Vec::new(),
            replies: Vec::new(),
        };
        views.rooms = Some(views.rooms_task(state.features.invites));
        if state.features.spaces {
            views.spaces = Some(views.spaces_task());
        }
        views
    }

    pub(super) async fn next(&mut self) -> Update {
        // `self.tx` keeps the channel open, so this never ends.
        self.rx.recv().await.expect("views hold their own sender")
    }

    pub(super) async fn apply(&mut self, update: Update, state: &mut Snapshot) {
        match update {
            Update::Rooms { rooms, invites } => {
                state.rooms = rooms;
                state.invites = if state.features.invites { invites } else { Vec::new() };
                self.fill_space_ids(state);
            }
            Update::Spaces { spaces, parents } if state.features.spaces => {
                state.spaces = spaces;
                self.parents = parents;
                if state
                    .active_space
                    .as_ref()
                    .is_some_and(|id| !state.spaces.iter().any(|s| &s.id == id))
                {
                    state.active_space = None;
                }
                self.fill_space_ids(state);
            }
            Update::Spaces { .. } => (),
            Update::Timeline { room_id, root: None, messages } => {
                if let Some((_, pinned)) = self.pinned.get_mut(&(room_id.clone(), None)) {
                    pinned.clone_from(&messages);
                }
                if state.active_room.as_ref() == Some(&room_id) {
                    self.main = messages;
                }
                self.merge(state);
            }
            Update::Timeline { room_id, root: Some(root), messages } => {
                if let Some((_, pinned)) = self.pinned.get_mut(&(room_id, Some(root.clone()))) {
                    pinned.clone_from(&messages);
                }
                if state.active_thread.as_ref() == Some(&root) {
                    self.replies = messages;
                }
                self.merge(state);
            }
            Update::Select(room_id) => self.select_room(room_id, state).await,
            Update::Failed(message) => state.last_error = Some(message),
        }
    }

    pub(super) async fn dispatch(&mut self, action: Action, state: &mut Snapshot) {
        match action {
            Action::SelectSpace(space_id) => {
                if state.features.spaces || space_id.is_none() {
                    state.active_space = space_id;
                }
            }
            Action::SelectRoom(room_id) => self.select_room(room_id, state).await,
            Action::OpenThread(root) => {
                if root.is_none() || state.features.threads {
                    state.active_thread = root;
                    self.open_thread(state).await;
                }
            }
            Action::Pin { room_id, thread_root, pinned } => {
                let key = (room_id, thread_root);
                if !pinned {
                    self.pinned.remove(&key);
                    self.merge(state);
                } else if !self.pinned.contains_key(&key) {
                    self.pin(key, state).await;
                }
            }
            Action::AcceptInvite(room_id) => self.spawn(async move |client, tx| {
                let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
                room.join().await?;
                let _ = tx.send(Update::Select(room_id));
                Ok(())
            }),
            Action::DeclineInvite(room_id) => self.spawn(async move |client, _| {
                let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
                Ok(room.leave().await?)
            }),
            Action::InviteUser { room_id, user_id } => self.spawn(async move |client, _| {
                let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
                Ok(room.invite_user_by_id(&UserId::parse(user_id.trim())?).await?)
            }),
            Action::SendMessage { room_id, body, thread_root } => {
                let body = body.trim().to_owned();
                if body.is_empty() {
                    return;
                }
                let timeline = self.timeline_for(&room_id, thread_root.as_deref());
                self.spawn(async move |client, _| {
                    let timeline = timeline.get(&client).await?;
                    timeline.send(RoomMessageEventContent::text_plain(body).into()).await?;
                    Ok(())
                });
            }
            Action::SendAttachment {
                room_id,
                filename,
                mime,
                bytes,
                width,
                height,
                body,
                thread_root,
            } => {
                if bytes.is_empty() {
                    return;
                }
                let timeline = self.timeline_for(&room_id, thread_root.as_deref());
                self.spawn(async move |client, _| {
                    let timeline = timeline.get(&client).await?;
                    let mime: mime::Mime = mime.parse().context("Invalid MIME type")?;
                    let config = attachment_config(&mime, bytes.len(), width, height, &body, &filename);
                    timeline
                        .send_attachment(AttachmentSource::Data { bytes, filename }, mime, config)
                        .use_send_queue()
                        .await?;
                    Ok(())
                });
            }
            Action::ToggleReaction { room_id, event_id, key } => {
                let candidates: Vec<_> = [&self.thread, &self.timeline]
                    .into_iter()
                    .flatten()
                    .chain(self.pinned.values().map(|(live, _)| live))
                    .filter(|live| live.room_id == room_id)
                    .map(|live| live.timeline.clone())
                    .collect();
                self.spawn(async move |_, _| {
                    let id = TimelineEventItemId::EventId(EventId::parse(&event_id)?);
                    for timeline in candidates {
                        if timeline.toggle_reaction(&id, &key).await.is_ok() {
                            return Ok(());
                        }
                    }
                    anyhow::bail!("Event is not in an open timeline")
                });
            }
            Action::CreateRoom { name, encrypted, space_id } => {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                self.spawn(async move |client, tx| {
                    let room_id = create_room(&client, name, encrypted, false).await?;
                    if let Some(space_id) = space_id {
                        link_to_space(&client, &room_id, &space_id).await?;
                    }
                    let _ = tx.send(Update::Select(room_id));
                    Ok(())
                });
            }
            Action::CreateSpace { name } => {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                self.spawn(async move |client, _| {
                    create_room(&client, name, false, true).await.map(drop)
                });
            }
            _ => (),
        }
    }

    /// Follows a feature that `Snapshot::toggle_feature` just flipped.
    pub(super) async fn toggled(&mut self, feature: Feature, state: &mut Snapshot) {
        let f = &state.features;
        match feature {
            Feature::Spaces if f.spaces => self.spaces = Some(self.spaces_task()),
            Feature::Spaces => {
                self.spaces = None;
                self.parents.clear();
                state.spaces.clear();
                self.fill_space_ids(state);
            }
            Feature::Invites => {
                if !f.invites {
                    state.invites.clear();
                }
                self.rooms = Some(self.rooms_task(f.invites));
            }
            Feature::Threads => {
                if !f.threads {
                    self.open_thread(state).await;
                }
                // Replies move between the thread panel and the main timeline.
                if let Some(room_id) = state.active_room.clone() {
                    self.open_timeline(&room_id, state).await;
                }
            }
            Feature::VerifyBanner => (),
            Feature::DebugInspector => {
                self.debug.send_replace(f.debug_inspector);
            }
        }
    }

    async fn select_room(&mut self, room_id: String, state: &mut Snapshot) {
        state.active_room = Some(room_id.clone());
        state.active_thread = None;
        self.open_thread(state).await;
        self.open_timeline(&room_id, state).await;
    }

    async fn open_timeline(&mut self, room_id: &str, state: &mut Snapshot) {
        self.timeline = None;
        self.main.clear();
        self.merge(state);
        let focus = TimelineFocus::Live { hide_threaded_events: state.features.threads };
        match self.build(room_id, focus).await {
            Ok(timeline) => {
                let task = self.timeline_task(timeline.clone(), room_id.to_owned(), None);
                self.timeline = Some(Live { room_id: room_id.to_owned(), root: None, timeline, _task: task });
            }
            Err(e) => state.last_error = Some(format!("Cannot open room: {e:#}")),
        }
    }

    async fn open_thread(&mut self, state: &mut Snapshot) {
        self.thread = None;
        self.replies.clear();
        self.merge(state);
        let (Some(room_id), Some(root)) = (state.active_room.clone(), state.active_thread.clone()) else {
            return;
        };
        let focus = match EventId::parse(&root) {
            Ok(thread_id) => TimelineFocus::Thread { thread_id },
            Err(_) => return,
        };
        match self.build(&room_id, focus).await {
            Ok(timeline) => {
                let task = self.timeline_task(timeline.clone(), room_id.clone(), Some(root.clone()));
                self.thread = Some(Live { room_id, root: Some(root), timeline, _task: task });
            }
            Err(e) => state.last_error = Some(format!("Cannot open thread: {e:#}")),
        }
    }

    async fn pin(&mut self, (room_id, root): (String, Option<String>), state: &mut Snapshot) {
        let focus = match &root {
            None => TimelineFocus::Live { hide_threaded_events: state.features.threads },
            Some(root) => match EventId::parse(root) {
                Ok(thread_id) => TimelineFocus::Thread { thread_id },
                Err(_) => return,
            },
        };
        match self.build(&room_id, focus).await {
            Ok(timeline) => {
                let task = self.timeline_task(timeline.clone(), room_id.clone(), root.clone());
                let live = Live { room_id: room_id.clone(), root: root.clone(), timeline, _task: task };
                self.pinned.insert((room_id, root), (live, Vec::new()));
            }
            Err(e) => state.last_error = Some(format!("Cannot open popout: {e:#}")),
        }
    }

    async fn build(&self, room_id: &str, focus: TimelineFocus) -> Result<Arc<Timeline>> {
        let room = self.client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
        Ok(Arc::new(room.timeline_builder().with_focus(focus).build().await?))
    }

    /// The open timeline that sends into `room_id` (and `thread_root`), or how
    /// to build one if it isn't open.
    fn timeline_for(&self, room_id: &str, thread_root: Option<&str>) -> Target {
        let open = if thread_root.is_some() { &self.thread } else { &self.timeline };
        let key = (room_id.to_owned(), thread_root.map(str::to_owned));
        let open = open
            .as_ref()
            .filter(|live| live.room_id == room_id && live.root.as_deref() == thread_root)
            .or_else(|| self.pinned.get(&key).map(|(live, _)| live));
        match open {
            Some(live) => Target::Open(live.timeline.clone()),
            None => Target::Build(key.0, key.1),
        }
    }

    fn spawn<F>(&self, op: impl FnOnce(Client, mpsc::UnboundedSender<Update>) -> F)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        let tx = self.tx.clone();
        let fut = op(self.client.clone(), tx.clone());
        tokio::spawn(async move {
            if let Err(e) = fut.await {
                tracing::warn!("Matrix action failed: {e:#}");
                let _ = tx.send(Update::Failed(format!("{e:#}")));
            }
        });
    }

    fn fill_space_ids(&self, state: &mut Snapshot) {
        for room in &mut state.rooms {
            room.space_ids = self.parents.get(&room.id).cloned().unwrap_or_default();
        }
    }

    fn merge(&self, state: &mut Snapshot) {
        let mut seen = std::collections::HashSet::new();
        let pinned = self.pinned.values().flat_map(|(_, messages)| messages);
        state.messages = self
            .main
            .iter()
            .chain(&self.replies)
            .chain(pinned)
            .filter(|m| seen.insert(m.id.as_str()))
            .cloned()
            .collect();
    }

    fn rooms_task(&self, invites: bool) -> Task {
        let service = self.room_list.clone();
        let tx = self.tx.clone();
        Task(vec![tokio::spawn(async move {
            let list = match service.all_rooms().await {
                Ok(list) => list,
                Err(e) => return tracing::warn!("Cannot list rooms: {e}"),
            };
            let (stream, controller) = list.entries_with_dynamic_adapters(ROOM_PAGE);
            let joined: BoxedFilterFn = Box::new(new_filter_joined());
            controller.set_filter(if invites {
                Box::new(new_filter_any(vec![joined, Box::new(new_filter_invite())]))
            } else {
                joined
            });
            let mut stream = pin!(stream);
            let mut items = Vector::new();
            while let Some(diffs) = stream.next().await {
                diffs.into_iter().for_each(|diff| diff.apply(&mut items));
                let mut rooms = Vec::new();
                let mut invites = Vec::new();
                for item in &items {
                    let room: &matrix_sdk::Room = item;
                    let id = room.room_id().to_string();
                    let name = room.cached_display_name().map_or_else(|| id.clone(), |n| n.to_string());
                    if room.state() == RoomState::Invited {
                        let inviter = match room.invite_details().await {
                            Ok(i) => i.inviter.map_or_else(|| i.inviter_id.to_string(), |m| m.name().to_owned()),
                            Err(_) => String::new(),
                        };
                        invites.push(Invite { room_id: id, name, inviter });
                    } else if !room.is_space() {
                        rooms.push(Room {
                            id,
                            space_ids: Vec::new(),
                            name,
                            unread: u32::try_from(room.num_unread_messages()).unwrap_or(u32::MAX),
                            encrypted: room.encryption_state().is_encrypted(),
                            is_dm: room.is_direct().await.unwrap_or(false),
                        });
                    }
                }
                if tx.send(Update::Rooms { rooms, invites }).is_err() {
                    break;
                }
            }
            drop(controller);
        })])
    }

    fn spaces_task(&self) -> Task {
        let client = self.client.clone();
        let tx = self.tx.clone();
        Task(vec![tokio::spawn(async move {
            let service = SpaceService::new(client.clone()).await;
            let mut changes = client.subscribe_to_all_room_updates();
            loop {
                // Rebuilds the space graph before the ancestor lookups below.
                let spaces = service
                    .top_level_joined_spaces()
                    .await
                    .into_iter()
                    .map(|s| Space {
                        id: s.room_id.to_string(),
                        badge: badge(&s.display_name),
                        name: s.display_name,
                    })
                    .collect();
                let mut parents = HashMap::new();
                for room in client.joined_rooms() {
                    if room.is_space() {
                        continue;
                    }
                    let mut ids: Vec<String> = service
                        .top_level_ancestors_of(room.room_id())
                        .await
                        .into_iter()
                        .map(|id| id.to_string())
                        .collect();
                    if !ids.is_empty() {
                        ids.sort();
                        parents.insert(room.room_id().to_string(), ids);
                    }
                }
                if tx.send(Update::Spaces { spaces, parents }).is_err() {
                    break;
                }
                if let Err(RecvError::Closed) = changes.recv().await {
                    break;
                }
                // Coalesce a burst of sync updates into one rebuild.
                tokio::time::sleep(Duration::from_millis(300)).await;
                changes = changes.resubscribe();
            }
        })])
    }

    fn timeline_task(&self, timeline: Arc<Timeline>, room_id: String, root: Option<String>) -> Task {
        let tx = self.tx.clone();
        let mut debug = self.debug.subscribe();
        let me = self.client.user_id().map(ToOwned::to_owned);
        let media = self.media.clone();
        let live = timeline.clone();
        let is_main = root.is_none();
        let watch = tokio::spawn(async move {
            let (mut items, stream) = live.subscribe().await;
            let mut stream = pin!(stream);
            loop {
                let show_json = *debug.borrow_and_update();
                let messages = items
                    .iter()
                    .filter_map(|item| project(item, &room_id, root.as_deref(), me.as_deref(), show_json, &media))
                    .collect();
                let update = Update::Timeline { room_id: room_id.clone(), root: root.clone(), messages };
                if tx.send(update).is_err() {
                    break;
                }
                if is_main {
                    let _ = live.mark_as_read(ReceiptType::Read).await;
                }
                tokio::select! {
                    diffs = stream.next() => match diffs {
                        Some(diffs) => diffs.into_iter().for_each(|diff| diff.apply(&mut items)),
                        None => break,
                    },
                    changed = debug.changed() => if changed.is_err() { break },
                }
            }
        });
        let backfill = tokio::spawn(async move {
            if let Err(e) = timeline.paginate_backwards(BACKFILL).await {
                tracing::warn!("Cannot load history: {e}");
            }
        });
        Task(vec![watch, backfill])
    }
}

enum Target {
    Open(Arc<Timeline>),
    Build(String, Option<String>),
}

impl Target {
    async fn get(self, client: &Client) -> Result<Arc<Timeline>> {
        let (room_id, root) = match self {
            Self::Open(timeline) => return Ok(timeline),
            Self::Build(room_id, root) => (room_id, root),
        };
        let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
        let focus = match root {
            Some(root) => TimelineFocus::Thread { thread_id: EventId::parse(&root)? },
            None => TimelineFocus::Live { hide_threaded_events: false },
        };
        Ok(Arc::new(room.timeline_builder().with_focus(focus).build().await?))
    }
}

fn project(
    item: &TimelineItem,
    room_id: &str,
    root: Option<&str>,
    me: Option<&UserId>,
    show_json: bool,
    media: &MediaStore,
) -> Option<Message> {
    let event = item.as_event()?;
    let msglike = event.content().as_msglike()?;
    let id = event_id(event)?;
    let (body, kind) = match &msglike.kind {
        MsgLikeKind::Message(m) => (m.body().to_owned(), message_kind(m.msgtype(), media)),
        MsgLikeKind::Sticker(s) => (s.content().body.clone(), MessageKind::Other),
        MsgLikeKind::Redacted => ("Message deleted".into(), MessageKind::Other),
        MsgLikeKind::UnableToDecrypt(_) => ("Unable to decrypt this message".into(), MessageKind::Other),
        _ => ("Unsupported event".into(), MessageKind::Other),
    };
    let reactions = event
        .reactions()
        .iter()
        .map(|(key, senders)| Reaction {
            key: key.clone(),
            count: u32::try_from(senders.len()).unwrap_or(u32::MAX),
            by_me: me.is_some_and(|me| senders.contains_key(me)),
        })
        .collect();
    let raw_json = show_json
        .then(|| event.original_json())
        .flatten()
        .map(|raw| pretty_json(raw.json().get()));
    Some(Message {
        thread_root: root.filter(|root| *root != id).map(str::to_owned),
        id,
        room_id: room_id.to_owned(),
        sender: event.sender().to_string(),
        body,
        time: String::new(),
        timestamp_ms: Some(u64::from(event.timestamp().0)),
        kind,
        reactions,
        thread_replies: msglike.thread_summary.as_ref().map_or(0, |s| s.num_replies),
        raw_json,
    })
}

fn event_id(event: &EventTimelineItem) -> Option<String> {
    event
        .event_id()
        .map(ToString::to_string)
        .or_else(|| event.transaction_id().map(ToString::to_string))
}

fn message_kind(msgtype: &MessageType, media: &MediaStore) -> MessageKind {
    match msgtype {
        MessageType::Text(_) | MessageType::Emote(_) => MessageKind::Text,
        MessageType::Notice(_) => MessageKind::Notice,
        MessageType::Image(image) => {
            let info = image.info.as_deref();
            let mxc_url = match &image.source {
                MediaSource::Plain(uri) => uri.to_string(),
                MediaSource::Encrypted(file) => file.url.to_string(),
            };
            media.note(&mxc_url, &image.source);
            MessageKind::Image {
                mxc_url,
                mime: info.and_then(|i| i.mimetype.clone()),
                width: info.and_then(|i| i.width).and_then(to_u32),
                height: info.and_then(|i| i.height).and_then(to_u32),
            }
        }
        _ => MessageKind::Other,
    }
}

fn attachment_config(
    mime: &mime::Mime,
    size: usize,
    width: Option<u32>,
    height: Option<u32>,
    body: &str,
    filename: &str,
) -> AttachmentConfig {
    let body = body.trim();
    let info = (mime.type_() == mime::IMAGE).then(|| {
        AttachmentInfo::Image(BaseImageInfo {
            width: width.map(UInt::from),
            height: height.map(UInt::from),
            size: UInt::new(size as u64),
            ..Default::default()
        })
    });
    let caption = (!body.is_empty() && body != filename).then(|| TextMessageEventContent::plain(body));
    AttachmentConfig { info, caption, ..Default::default() }
}

async fn create_room(client: &Client, name: String, encrypted: bool, space: bool) -> Result<String> {
    let mut request = CreateRoomRequest::new();
    request.name = Some(name);
    request.preset = Some(RoomPreset::PrivateChat);
    request.visibility = Visibility::Private;
    if encrypted {
        request.initial_state = vec![
            InitialStateEvent::with_empty_state_key(RoomEncryptionEventContent::with_recommended_defaults())
                .to_raw_any(),
        ];
    }
    if space {
        let mut content = CreationContent::new();
        content.room_type = Some(RoomType::Space);
        request.creation_content = Some(Raw::new(&content)?);
    }
    Ok(client.create_room(request).await?.room_id().to_string())
}

async fn link_to_space(client: &Client, room_id: &str, space_id: &str) -> Result<()> {
    let space_id = RoomId::parse(space_id)?;
    let room_id = RoomId::parse(room_id)?;
    let space = client.get_room(&space_id).context("Unknown space")?;
    let room = client.get_room(&room_id).context("Unknown room")?;
    let via: Vec<OwnedServerName> = vec![client.user_id().context("No user")?.server_name().to_owned()];
    space
        .send_state_event_for_key(&room_id, SpaceChildEventContent::new(via.clone()))
        .await?;
    room.send_state_event_for_key(&space_id, SpaceParentEventContent::new(via))
        .await?;
    Ok(())
}

fn to_u32(n: UInt) -> Option<u32> {
    u32::try_from(u64::from(n)).ok()
}

fn badge(name: &str) -> String {
    name.trim_start_matches(['#', '!'])
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

fn pretty_json(json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(json)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or_else(|_| json.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges() {
        assert_eq!(badge("#arbe"), "A");
        assert_eq!(badge(""), "");
    }

    #[test]
    fn image_attachments_carry_dimensions_and_caption() {
        let config = attachment_config(&mime::IMAGE_PNG, 10, Some(4), Some(3), "look", "a.png");
        assert!(matches!(
            config.info,
            Some(AttachmentInfo::Image(BaseImageInfo { width: Some(w), height: Some(h), .. }))
                if w == UInt::from(4u32) && h == UInt::from(3u32)
        ));
        assert!(config.caption.is_some());
        let file = attachment_config(&mime::APPLICATION_PDF, 10, None, None, "a.pdf", "a.pdf");
        assert!(file.info.is_none() && file.caption.is_none());
    }
}
