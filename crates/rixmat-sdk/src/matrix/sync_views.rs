//! Live Matrix views: room list, spaces, the active room's timeline, the
//! open thread and pinned popouts. Each subscription runs as its own task and
//! keeps only its newest projected, Matrix-free value in a [`Feed`]; the actor
//! reads whatever is latest when it wakes, so a busy actor never queues stale
//! copies. Dropping a [`Task`] ends it.

mod details;
mod pins;

use super::media::MediaStore;
use crate::pending::{self, Pending};
use crate::{
    Action, Clip, Invite, Message, MessageKind, NotificationMode, Person, Reaction, ReplyTo, Room, Snapshot,
    Space, excerpt, mentions,
};
use anyhow::{Context, Result};
use futures_util::StreamExt;
use matrix_sdk::{
    Client, RoomMemberships, RoomState,
    attachment::{AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo},
    notification_settings::{IsEncrypted, IsOneToOne, NotificationSettings, RoomNotificationMode},
    room::edit::EditedContent,
    ruma::{
        EventId, OwnedEventId, OwnedServerName, OwnedUserId, RoomId, RoomOrAliasId, ServerName, UInt, UserId,
        api::client::{
            receipt::create_receipt::v3::ReceiptType,
            room::{
                Visibility,
                create_room::v3::{CreationContent, Request as CreateRoomRequest, RoomPreset},
            },
        },
        api::error::{ErrorBody, ErrorKind},
        events::{
            InitialStateEvent, Mentions,
            room::{
                encryption::RoomEncryptionEventContent,
                message::{
                    EmoteMessageEventContent, MessageFormat, MessageType, RoomMessageEventContent,
                    RoomMessageEventContentWithoutRelation, TextMessageEventContent,
                },
            },
            space::{child::SpaceChildEventContent, parent::SpaceParentEventContent},
        },
        profile::{AvatarUrl, DisplayName},
        room::RoomType,
        serde::Raw,
    },
};
use matrix_sdk_ui::{
    RoomListService, Timeline,
    eyeball_im::Vector,
    room_list_service::filters::{new_filter_any, new_filter_invite, new_filter_joined},
    spaces::SpaceService,
    timeline::{
        AttachmentConfig, AttachmentSource, EventSendState, EventTimelineItem, InReplyToDetails, MsgLikeKind,
        RoomExt, TimelineDetails, TimelineEventItemId, TimelineFocus, TimelineItem,
        TimelineReadReceiptTracking,
    },
};
use std::{
    collections::{HashMap, VecDeque},
    cell::Cell,
    pin::pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Notify, broadcast::error::RecvError, mpsc, watch},
    task::JoinHandle,
};

const ROOM_PAGE: usize = 1000;
const BACKFILL: u16 = 50;

pub(super) enum Update {
    /// A feed has a newer value; read them all.
    Changed,
    Select(String),
    Direct(String),
    Failed(String),
    /// A failure about one room, shown only while it is the room on screen.
    RoomFailed {
        room_id: String,
        message: String,
    },
    UploadLimit(u64),
    OwnProfile {
        name: String,
        avatar: Option<String>,
    },
}

type RoomList = (Vec<Room>, Vec<Invite>);
type SpaceGraph = (Vec<Space>, HashMap<String, Vec<String>>);

/// Background work that stops when dropped.
struct Task(Vec<JoinHandle<()>>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.iter().for_each(JoinHandle::abort);
    }
}

/// The newest value a background task produced, and the task.
struct Feed<T> {
    latest: watch::Receiver<T>,
    _task: Task,
}

impl<T: Clone> Feed<T> {
    /// The value, if it changed since the last call.
    fn fresh(&mut self) -> Option<T> {
        self.latest.has_changed().unwrap_or(false).then(|| self.latest.borrow_and_update().clone())
    }
}

/// A task's end of a [`Feed`]: replaces the value and wakes the actor.
struct Publisher<T> {
    tx: watch::Sender<T>,
    changed: Arc<Notify>,
}

impl<T> Publisher<T> {
    /// False once the feed is gone, so the task can stop.
    fn publish(&self, value: T) -> bool {
        if self.tx.is_closed() {
            return false;
        }
        self.tx.send_replace(value);
        self.changed.notify_one();
        true
    }
}

/// A timeline the views keep open, and its projected messages.
struct Live {
    room_id: String,
    root: Option<String>,
    timeline: Arc<Timeline>,
    messages: Feed<Vec<Message>>,
    /// Who is typing in this room; only main timelines listen.
    typing: Option<Feed<Vec<Person>>>,
    /// The last event the user had read when a room with unread messages was opened.
    read_up_to: Option<String>,
}

pub(super) struct Views {
    client: Client,
    /// One-off events from spawned actions; feeds go through `changed`.
    tx: mpsc::UnboundedSender<Update>,
    rx: mpsc::UnboundedReceiver<Update>,
    changed: Arc<Notify>,
    debug: watch::Sender<bool>,
    rooms: Feed<RoomList>,
    rooms_refresh: Arc<Notify>,
    settings: NotificationSettings,
    spaces: Feed<SpaceGraph>,
    room_list: Arc<RoomListService>,
    /// Recently visited rooms kept subscribed in sliding sync so returning doesn't reset members.
    recent_rooms: VecDeque<String>,
    /// Last set of room IDs passed to `set_room_subscriptions`.
    subscribed_rooms: std::collections::HashSet<String>,
    details: HashMap<String, Feed<crate::RoomDetails>>,
    previews: Option<Feed<Arc<[Message]>>>,
    pin_writes: Arc<tokio::sync::Mutex<()>>,
    timeline: Option<Live>,
    thread: Option<Live>,
    _profile: Option<Task>,
    /// Rooms and threads a popout keeps open.
    pinned: HashMap<(String, Option<String>), Live>,
    media: Arc<MediaStore>,
    parents: HashMap<String, Vec<String>>,
    /// Failed sends already reported in `last_error`.
    reported: std::collections::HashSet<String>,
    pending: Arc<Mutex<Pending>>,
    /// The intent of the action being dispatched; the call it spawns settles it.
    ticket: Cell<Option<u64>>,
}

impl Views {
    pub(super) async fn start(
        client: Client,
        room_list: Arc<RoomListService>,
        media: Arc<MediaStore>,
        pending: Arc<Mutex<Pending>>,
        state: &Snapshot,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let changed = Arc::new(Notify::new());
        let settings = client.notification_settings().await;
        let rooms_refresh = Arc::new(Notify::new());
        let mut views = Self {
            rooms: Self::rooms_task(
                room_list.clone(),
                &changed,
                client.user_id().map(ToOwned::to_owned),
                settings.clone(),
                rooms_refresh.clone(),
                client.clone(),
            ),
            rooms_refresh,
            settings,
            spaces: Self::spaces_task(client.clone(), &changed),
            client,
            tx,
            rx,
            changed,
            debug: watch::Sender::new(state.debug_inspector),
            room_list,
            recent_rooms: VecDeque::new(),
            subscribed_rooms: std::collections::HashSet::new(),
            details: HashMap::new(),
            previews: None,
            pin_writes: Arc::default(),
            timeline: None,
            thread: None,
            _profile: None,
            pinned: HashMap::new(),
            media,
            parents: HashMap::new(),
            reported: std::collections::HashSet::new(),
            pending,
            ticket: Cell::new(None),
        };
        let profile_client = views.client.clone();
        let profile_tx = views.tx.clone();
        views._profile = Some(Task(vec![tokio::spawn(async move {
            let (name, avatar) = own_profile(&profile_client).await;
            let _ = profile_tx.send(Update::OwnProfile { name, avatar });
        })]));
        views.spawn(async move |client, tx| {
            if let Ok(limit) = client.load_or_fetch_max_upload_size().await {
                let _ = tx.send(Update::UploadLimit(limit.into()));
            }
            Ok(())
        });
        views
    }

    pub(super) async fn next(&mut self) -> Update {
        // `self.tx` keeps the channel open, so `recv` never ends.
        tokio::select! {
            Some(update) = self.rx.recv() => update,
            () = self.changed.notified() => Update::Changed,
        }
    }

    fn publisher<T>(changed: &Arc<Notify>, initial: T) -> (Publisher<T>, watch::Receiver<T>) {
        let (tx, latest) = watch::channel(initial);
        (Publisher { tx, changed: changed.clone() }, latest)
    }

    pub(super) async fn apply(&mut self, update: Update, state: &mut Snapshot) {
        match update {
            Update::Changed => {
                let start = std::time::Instant::now();
                if let Some((rooms, invites)) = self.rooms.fresh() {
                    self.follow_leave(state, &rooms).await;
                    state.rooms = rooms;
                    state.invites = invites;
                }
                if let Some((spaces, parents)) = self.spaces.fresh() {
                    state.spaces = spaces;
                    self.parents = parents;
                    if state.active_space.as_ref().is_some_and(|id| !state.spaces.iter().any(|s| &s.id == id))
                    {
                        state.active_space = None;
                    }
                }
                self.fill_space_ids(state);
                self.merge(state);
                self.report_failed_sends(state);
                rixmat_obs::record("sync", start.elapsed(), false);
            }
            Update::Select(room_id) => self.select_room(room_id, state).await,
            Update::Direct(room_id) => {
                state.active_space = None;
                self.select_room(room_id, state).await;
            }
            Update::UploadLimit(limit) => state.max_upload_size = Some(limit),
            Update::Failed(message) => state.last_error = Some(message),
            Update::RoomFailed { room_id, message } => {
                if state.active_room.as_ref() == Some(&room_id) {
                    state.last_error = Some(message);
                }
            }
            Update::OwnProfile { name, avatar } => {
                if !name.is_empty() {
                    state.user_name = name;
                }
                state.user_avatar = avatar;
            }
        }
    }

    pub(super) async fn dispatch(&mut self, action: Action, ticket: Option<u64>, state: &mut Snapshot) {
        self.ticket.set(ticket);
        self.act(action, state).await;
        // Nothing went to the server, so nothing will confirm the change.
        if let Some(ticket) = self.ticket.take() {
            pending::lock(&self.pending).failed(ticket);
        }
    }

    async fn act(&mut self, action: Action, state: &mut Snapshot) {
        match action {
            Action::SetDebugInspector(on) => {
                state.debug_inspector = on;
                self.debug.send_replace(on);
            }
            Action::SelectSpace(space_id) => state.active_space = space_id,
            Action::SelectRoom(room_id) => self.select_room(room_id, state).await,
            Action::OpenThread(root) => {
                // A local echo's transaction ID can't root a thread until the server acknowledges it.
                let acknowledged = root.as_deref().is_none_or(|root| EventId::parse(root).is_ok());
                if acknowledged {
                    state.active_thread = root;
                    self.open_thread(state).await;
                }
            }
            Action::Pin { room_id, thread_root, pinned } => {
                let key = (room_id, thread_root);
                if !pinned {
                    self.pinned.remove(&key);
                    self.follow_rooms(state).await;
                    self.merge(state);
                } else if !self.pinned.contains_key(&key) {
                    match self.live(&key.0, key.1.clone()).await {
                        Ok(live) => {
                            self.pinned.insert(key, live);
                            self.follow_rooms(state).await;
                            self.merge(state);
                        }
                        Err(e) => state.last_error = Some(format!("Cannot open popout: {e:#}")),
                    }
                }
            }
            Action::PinMessage { room_id, event_id, pinned } => {
                self.pin_message(room_id, event_id, pinned);
            }
            Action::AcceptInvite(room_id) => self.spawn(async move |client, tx| {
                let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
                room.join().await?;
                let _ = tx.send(Update::Select(room_id));
                Ok(())
            }),
            Action::JoinRoom(address) => self.spawn(async move |client, tx| {
                let room_id = join(&client, &address).await?;
                let _ = tx.send(Update::Direct(room_id));
                Ok(())
            }),
            Action::DeclineInvite(room_id) | Action::LeaveRoom(room_id) => {
                self.spawn(async move |client, _| {
                    let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
                    Ok(room.leave().await?)
                })
            }
            Action::StartDm(user_id) => self.spawn(async move |client, tx| {
                let user = UserId::parse(user_id.trim()).context("Enter a Matrix ID like @user:server")?;
                anyhow::ensure!(client.user_id() != Some(user.as_ref()), "Choose someone else to message");
                // m.direct can still point at a room that has become a group.
                for room in client.get_dm_rooms(&user).filter(|r| r.state() == RoomState::Joined) {
                    let members = room.members(RoomMemberships::ACTIVE).await?;
                    if members.len() == 2 && members.iter().any(|m| m.user_id() == user) {
                        let _ = tx.send(Update::Direct(room.room_id().to_string()));
                        return Ok(());
                    }
                }
                let room = client.create_dm(&user).await?;
                let _ = tx.send(Update::Direct(room.room_id().to_string()));
                Ok(())
            }),
            Action::RemoveMember { room_id, user_id } => self.spawn(async move |client, _| {
                let room = client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
                Ok(room.kick_user(&UserId::parse(user_id)?, None).await?)
            }),
            Action::RenameRoom { room_id, name } => self.spawn(async move |client, _| {
                let room = client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
                room.set_name(name).await?;
                Ok(())
            }),
            Action::SetTopic { room_id, topic } => self.spawn(async move |client, _| {
                let room = client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
                room.set_room_topic(&topic).await?;
                Ok(())
            }),
            Action::InviteUser { room_id, user_id } => self.spawn(async move |client, _| {
                let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
                Ok(room.invite_user_by_id(&UserId::parse(user_id.trim())?).await?)
            }),
            Action::SetRoomNotification { room_id, mode } => {
                let settings = self.settings.clone();
                let refresh = self.rooms_refresh.clone();
                self.spawn(async move |client, _| {
                    let id = RoomId::parse(room_id)?;
                    client.get_room(&id).context("Unknown room")?;
                    settings.set_room_notification_mode(&id, sdk_mode(mode)).await?;
                    refresh.notify_one();
                    Ok(())
                });
            }
            Action::SetRoomFavourite { room_id, favourite } => {
                let refresh = self.rooms_refresh.clone();
                self.spawn(async move |client, _| {
                    let room = client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
                    room.set_is_favourite(favourite, None).await?;
                    refresh.notify_one();
                    Ok(())
                });
            }
            Action::SetRoomLowPriority { room_id, low_priority } => {
                let refresh = self.rooms_refresh.clone();
                self.spawn(async move |client, _| {
                    let room = client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
                    room.set_is_low_priority(low_priority, None).await?;
                    refresh.notify_one();
                    Ok(())
                });
            }
            Action::SendMessage { room_id, body, thread_root } => {
                let body = body.trim().to_owned();
                if body.is_empty() {
                    return;
                }
                let timeline = self.timeline_for(&room_id, thread_root.as_deref());
                self.spawn(async move |client, _| {
                    let timeline = timeline.get(&client).await?;
                    timeline.send(RoomMessageEventContent::from(message_content(&body)?).into()).await?;
                    Ok(())
                });
            }
            Action::SendEmote { room_id, body, thread_root, in_reply_to } => {
                let body = body.trim().to_owned();
                if body.is_empty() {
                    return;
                }
                let timeline = self.timeline_for(&room_id, thread_root.as_deref());
                self.spawn(async move |client, _| {
                    let timeline = timeline.get(&client).await?;
                    let content = emote_content(&body)?;
                    match in_reply_to {
                        Some(id) => timeline.send_reply(content, OwnedEventId::try_from(id)?).await?,
                        None => timeline.send(RoomMessageEventContent::from(content).into()).await?,
                    };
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
                in_reply_to,
            } => {
                if state.max_upload_size.is_some_and(|max| bytes.len() as u64 > max) {
                    state.last_error = Some(format!("{filename} exceeds the server’s upload limit"));
                    return;
                }
                let timeline = self.timeline_for(&room_id, thread_root.as_deref());
                self.spawn(async move |client, _| {
                    let timeline = timeline.get(&client).await?;
                    let mime: mime::Mime = mime.parse().context("Invalid MIME type")?;
                    let mut config = attachment_config(&mime, bytes.len(), width, height, &body, &filename);
                    config.in_reply_to = in_reply_to.map(OwnedEventId::try_from).transpose()?;
                    timeline
                        .send_attachment(AttachmentSource::Data { bytes, filename }, mime, config)
                        .use_send_queue()
                        .await?;
                    Ok(())
                });
            }
            Action::Reply { room_id, body, thread_root, in_reply_to } => {
                let body = body.trim().to_owned();
                if body.is_empty() {
                    return;
                }
                let timeline = self.timeline_for(&room_id, thread_root.as_deref());
                self.spawn(async move |client, _| {
                    let timeline = timeline.get(&client).await?;
                    let content = message_content(&body)?;
                    timeline.send_reply(content, OwnedEventId::try_from(in_reply_to)?).await?;
                    Ok(())
                });
            }
            Action::Edit { room_id, event_id, body } => {
                let body = body.trim().to_owned();
                if body.is_empty() {
                    return;
                }
                let candidates = self.open_timelines(&room_id);
                self.spawn(async move |_, _| {
                    let id = TimelineEventItemId::EventId(EventId::parse(&event_id)?);
                    let content = message_content(&body)?;
                    for timeline in candidates {
                        let edit = EditedContent::RoomMessage(content.clone());
                        if timeline.edit(&id, edit).await.is_ok() {
                            return Ok(());
                        }
                    }
                    anyhow::bail!("Cannot edit: message is not in an open timeline")
                });
            }
            Action::Redact { room_id, event_id } => {
                let candidates = self.open_timelines(&room_id);
                self.spawn(async move |_, _| {
                    let id = TimelineEventItemId::EventId(EventId::parse(&event_id)?);
                    for timeline in candidates {
                        if timeline.redact(&id, None).await.is_ok() {
                            return Ok(());
                        }
                    }
                    anyhow::bail!("Cannot delete: message is not in an open timeline")
                });
            }
            Action::ToggleReaction { room_id, event_id, key } => {
                let candidates = self.open_timelines(&room_id);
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
            Action::SetTyping { room_id, typing } => {
                self.spawn(async move |client, _| {
                    let room = client.get_room(&RoomId::parse(&room_id)?).context("Unknown room")?;
                    room.typing_notice(typing).await?;
                    Ok(())
                });
            }
            Action::MarkRead { room_id, private } => {
                let timeline = self
                    .timeline
                    .as_ref()
                    .filter(|live| live.room_id == room_id && live.root.is_none())
                    .or_else(|| self.pinned.get(&(room_id, None)))
                    .map(|live| live.timeline.clone());
                let Some(timeline) = timeline else {
                    return;
                };
                self.spawn(async move |_, _| {
                    let receipt = if private { ReceiptType::ReadPrivate } else { ReceiptType::Read };
                    let _ = timeline.mark_as_read(receipt).await?;
                    Ok(())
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
                self.spawn(async move |client, _| create_room(&client, name, false, true).await.map(drop));
            }
            _ => (),
        }
    }

    async fn select_room(&mut self, room_id: String, state: &mut Snapshot) {
        let start = std::time::Instant::now();
        state.active_room = Some(room_id.clone());
        state.active_thread = None;
        self.thread = None;
        self.previews = None;
        state.details = Default::default();
        self.open_timeline(&room_id, state).await;
        self.follow_rooms(state).await;
        self.merge_details(state);
        rixmat_obs::record("room_switch", start.elapsed(), self.timeline.is_none());
    }

    async fn open_timeline(&mut self, room_id: &str, state: &mut Snapshot) {
        self.timeline = match self.live(room_id, None).await {
            Ok(live) => Some(live),
            Err(e) => {
                state.last_error = Some(format!("Cannot open room: {e:#}"));
                None
            }
        };
        self.merge(state);
    }

    async fn open_thread(&mut self, state: &mut Snapshot) {
        self.thread = None;
        if let (Some(room_id), Some(root)) = (&state.active_room, &state.active_thread) {
            match self.live(room_id, Some(root.clone())).await {
                Ok(live) => self.thread = Some(live),
                Err(e) => state.last_error = Some(format!("Cannot open thread: {e:#}")),
            }
        }
        self.merge(state);
    }

    /// Opens `room_id`'s main timeline, or the thread under `root`, and starts following it.
    async fn live(&self, room_id: &str, root: Option<String>) -> Result<Live> {
        let focus = focus(root.as_deref(), true)?;
        let timeline = build_timeline(&self.client, room_id, focus).await?;
        // Read before the timeline task marks the room read.
        let read_up_to = if root.is_none() { self.read_up_to(room_id, &timeline).await } else { None };
        let messages = self.timeline_task(timeline.clone(), room_id.to_owned(), root.clone()).await;
        let typing = if root.is_none() { self.typing_task(room_id) } else { None };
        Ok(Live { room_id: room_id.to_owned(), root, timeline, messages, typing, read_up_to })
    }

    async fn read_up_to(&self, room_id: &str, timeline: &Timeline) -> Option<String> {
        let room = self.client.get_room(&RoomId::parse(room_id).ok()?)?;
        if room.num_unread_messages() == 0 {
            return None;
        }
        let me = self.client.user_id()?;
        timeline.latest_user_read_receipt_timeline_event_id(me).await.map(|id| id.to_string())
    }

    /// The open timeline that sends into `room_id` (and `thread_root`), or how
    /// to build one if it isn't open.
    fn timeline_for(&self, room_id: &str, thread_root: Option<&str>) -> Target {
        let open = if thread_root.is_some() { &self.thread } else { &self.timeline };
        let key = (room_id.to_owned(), thread_root.map(str::to_owned));
        let open = open
            .as_ref()
            .filter(|live| live.room_id == room_id && live.root.as_deref() == thread_root)
            .or_else(|| self.pinned.get(&key));
        match open {
            Some(live) => Target::Open(live.timeline.clone()),
            None => Target::Build(key.0, key.1),
        }
    }

    /// Every open timeline of `room_id`: its thread, main line, then popouts.
    fn open_timelines(&self, room_id: &str) -> Vec<Arc<Timeline>> {
        [&self.thread, &self.timeline]
            .into_iter()
            .flatten()
            .chain(self.pinned.values())
            .filter(|live| live.room_id == room_id)
            .map(|live| live.timeline.clone())
            .collect()
    }

    fn spawn<F>(&self, op: impl FnOnce(Client, mpsc::UnboundedSender<Update>) -> F)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        let tx = self.tx.clone();
        let fut = op(self.client.clone(), tx.clone());
        let (pending, ticket) = (self.pending.clone(), self.ticket.take());
        tokio::spawn(async move {
            let result = fut.await;
            if let Some(ticket) = ticket {
                let mut pending = pending::lock(&pending);
                if result.is_ok() { pending.succeeded(ticket) } else { pending.failed(ticket) }
            }
            if let Err(e) = result {
                tracing::error!(cat = "matrix", op = "action", msg = "action failed");
                let _ = tx.send(Update::Failed(format!("{e:#}")));
            }
        });
    }

    fn fill_space_ids(&self, state: &mut Snapshot) {
        for room in &mut state.rooms {
            room.space_ids = self.parents.get(&room.id).cloned().unwrap_or_default();
        }
    }

    /// Every open timeline's latest messages, each once: the room, its thread, then popouts.
    fn merge(&mut self, state: &mut Snapshot) {
        let mut seen = std::collections::HashSet::new();
        let main = self.timeline.iter().filter(|live| state.active_room.as_ref() == Some(&live.room_id));
        let mut messages = Vec::new();
        for live in main.chain(&self.thread).chain(self.pinned.values()) {
            let latest = live.messages.latest.borrow();
            messages.extend(latest.iter().filter(|m| seen.insert(m.id.clone())).cloned());
        }
        state.first_unread =
            self.timeline.as_ref().filter(|live| state.active_room.as_ref() == Some(&live.room_id)).and_then(
                |live| {
                    let read = live.read_up_to.as_deref()?;
                    let latest = live.messages.latest.borrow();
                    let at = latest.iter().position(|m| m.id == read)?;
                    latest.iter().skip(at + 1).find(|m| m.sender != state.user_id).map(|m| m.id.clone())
                },
            );
        state.messages = messages;
        self.merge_details(state);
        let mut typing = HashMap::new();
        for live in self.timeline.iter().chain(self.pinned.values()) {
            if let Some(feed) = &live.typing {
                let people = feed.latest.borrow();
                if !people.is_empty() {
                    typing.insert(live.room_id.clone(), people.clone());
                }
            }
        }
        state.typing = typing;
    }

    /// Puts each newly failed send in `last_error` once, so it isn't only a mark on the message.
    fn report_failed_sends(&mut self, state: &mut Snapshot) {
        for m in &state.messages {
            if let Some(why) = &m.failed
                && self.reported.insert(m.id.clone())
            {
                tracing::error!(cat = "matrix", op = "send", msg = "message not sent");
                state.last_error = Some(format!("Message not sent: {why}"));
            }
        }
    }

    fn rooms_task(
        service: Arc<RoomListService>,
        changed: &Arc<Notify>,
        me: Option<OwnedUserId>,
        settings: NotificationSettings,
        refresh: Arc<Notify>,
        client: Client,
    ) -> Feed<RoomList> {
        let (tx, latest) = Self::publisher(changed, Default::default());
        let task = Task(vec![tokio::spawn(async move {
            let list = match service.all_rooms().await {
                Ok(list) => list,
                Err(_) => return tracing::error!(cat = "matrix", op = "sync", msg = "cannot list rooms"),
            };
            let (stream, controller) = list.entries_with_dynamic_adapters(ROOM_PAGE);
            controller.set_filter(Box::new(new_filter_any(vec![
                Box::new(new_filter_joined()),
                Box::new(new_filter_invite()),
            ])));
            let mut stream = pin!(stream);
            let mut items = Vector::new();
            let mut settings_changes = settings.subscribe_to_changes();
            let mut room_updates = client.subscribe_to_all_room_updates();
            loop {
                tokio::select! {
                    diffs = stream.next() => match diffs {
                        Some(diffs) => diffs.into_iter().for_each(|diff| diff.apply(&mut items)),
                        None => break,
                    },
                    changed = settings_changes.recv() => {
                        if matches!(changed, Err(RecvError::Closed)) {
                            break;
                        }
                    }
                    update = room_updates.recv() => match update {
                        Ok(update) => {
                            if !update.joined.values().any(|u| !u.account_data.is_empty()) {
                                continue;
                            }
                        }
                        Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => break,
                    },
                    () = refresh.notified() => {}
                }
                let defaults = [
                    [
                        notification_mode(
                            settings
                                .get_default_room_notification_mode(IsEncrypted::No, IsOneToOne::No)
                                .await,
                        ),
                        notification_mode(
                            settings
                                .get_default_room_notification_mode(IsEncrypted::No, IsOneToOne::Yes)
                                .await,
                        ),
                    ],
                    [
                        notification_mode(
                            settings
                                .get_default_room_notification_mode(IsEncrypted::Yes, IsOneToOne::No)
                                .await,
                        ),
                        notification_mode(
                            settings
                                .get_default_room_notification_mode(IsEncrypted::Yes, IsOneToOne::Yes)
                                .await,
                        ),
                    ],
                ];
                let mut rooms = Vec::new();
                let mut invites = Vec::new();
                for item in &items {
                    let room: &matrix_sdk::Room = item;
                    let id = room.room_id().to_string();
                    let name = room.cached_display_name().map_or_else(|| id.clone(), |n| n.to_string());
                    if room.state() == RoomState::Invited {
                        let inviter = match room.invite_details().await {
                            Ok(i) => {
                                i.inviter.map_or_else(|| i.inviter_id.to_string(), |m| m.name().to_owned())
                            }
                            Err(_) => String::new(),
                        };
                        invites.push(Invite { room_id: id, name, inviter });
                    } else if !room.is_space() {
                        let is_dm = room.is_direct().await.unwrap_or(false);
                        let avatar_url = room_avatar(room, me.as_deref(), is_dm).await;
                        let encrypted = room.encryption_state().is_encrypted();
                        let notification_mode =
                            match settings.get_user_defined_room_notification_mode(room.room_id()).await {
                                Some(mode) => notification_mode(mode),
                                None => {
                                    defaults[usize::from(encrypted)]
                                        [usize::from(room.active_members_count() == 2)]
                                }
                            };
                        let unread = u32::try_from(room.num_unread_messages()).unwrap_or(u32::MAX);
                        let mentions = u32::try_from(room.num_unread_mentions()).unwrap_or(u32::MAX);
                        let preview = if unread > 0 || mentions > 0 { preview(room).await } else { None };
                        rooms.push(Room {
                            id,
                            space_ids: Vec::new(),
                            name,
                            avatar_url,
                            unread,
                            encrypted,
                            is_dm,
                            mentions,
                            preview,
                            notification_mode,
                            favourite: room.is_favourite(),
                            low_priority: room.is_low_priority(),
                        });
                    }
                }
                if !tx.publish((rooms, invites)) {
                    break;
                }
            }
            drop(controller);
        })]);
        Feed { latest, _task: task }
    }

    fn spaces_task(client: Client, changed: &Arc<Notify>) -> Feed<SpaceGraph> {
        let (tx, latest) = Self::publisher(changed, Default::default());
        let task = Task(vec![tokio::spawn(async move {
            let service = SpaceService::new(client.clone()).await;
            let mut changes = client.subscribe_to_all_room_updates();
            loop {
                let spaces = service
                    .top_level_joined_spaces()
                    .await
                    .into_iter()
                    .map(|s| Space {
                        id: s.room_id.to_string(),
                        name: s.display_name,
                        avatar_url: s.avatar_url.map(|url| url.to_string()),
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
                if !tx.publish((spaces, parents)) {
                    break;
                }
                loop {
                    match changes.recv().await {
                        Ok(update) => {
                            let relevant = !update.left.is_empty()
                                || update.joined.values().any(|u| {
                                    let (matrix_sdk::sync::State::Before(s)
                                    | matrix_sdk::sync::State::After(s)) = &u.state;
                                    !s.is_empty()
                                        || u.timeline.events.iter().any(|e| {
                                            matches!(
                                                e.kind.event_type().as_deref(),
                                                Some("m.space.child" | "m.space.parent" | "m.room.name")
                                            )
                                        })
                                });
                            if relevant {
                                break;
                            }
                        }
                        Err(RecvError::Lagged(_)) => break,
                        Err(RecvError::Closed) => return,
                    }
                }
                // Coalesce a burst of sync updates into one rebuild.
                tokio::time::sleep(Duration::from_millis(300)).await;
                changes = changes.resubscribe();
            }
        })]);
        Feed { latest, _task: task }
    }

    fn typing_task(&self, room_id: &str) -> Option<Feed<Vec<Person>>> {
        let room = self.client.get_room(&RoomId::parse(room_id).ok()?)?;
        let (guard, mut rx) = room.subscribe_to_typing_notifications();
        let (tx, latest) = Self::publisher(&self.changed, Vec::new());
        let task = tokio::spawn(async move {
            let _guard = guard;
            let mut cache: HashMap<String, Person> = HashMap::new();
            loop {
                let ids = match rx.recv().await {
                    Ok(ids) => ids,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                let mut people = Vec::with_capacity(ids.len());
                for id in ids {
                    let person = if let Some(person) = cache.get(id.as_str()) {
                        person.clone()
                    } else {
                        let member = room.get_member_no_sync(&id).await.ok().flatten();
                        let display = member.as_ref().and_then(|m| m.display_name());
                        let avatar = member.as_ref().and_then(|m| m.avatar_url()).map(ToString::to_string);
                        let (name, _, avatar) =
                            sender_identity(display, false, avatar.as_deref(), id.as_str());
                        let person = Person { user_id: id.to_string(), name, avatar };
                        cache.insert(id.to_string(), person.clone());
                        person
                    };
                    people.push(person);
                }
                if !tx.publish(people) {
                    break;
                }
            }
        });
        Some(Feed { latest, _task: Task(vec![task]) })
    }

    async fn timeline_task(
        &self,
        timeline: Arc<Timeline>,
        room_id: String,
        root: Option<String>,
    ) -> Feed<Vec<Message>> {
        let mut debug = self.debug.subscribe();
        let me = self.client.user_id().map(ToOwned::to_owned);
        let me_for_messages = me.clone();
        let media = self.media.clone();
        let live = timeline.clone();
        let room = RoomId::parse(&room_id).ok().and_then(|id| self.client.get_room(&id));
        let messages =
            move |items: &Vector<Arc<TimelineItem>>, show_json, profiles: &HashMap<String, Person>| {
                items
                    .iter()
                    .filter_map(|item| {
                        project(
                            item,
                            &room_id,
                            root.as_deref(),
                            me_for_messages.as_deref(),
                            show_json,
                            &media,
                            profiles,
                        )
                    })
                    .collect()
            };
        // Publish the room and the SDK's initial items together, without waiting for backfill.
        let (mut items, stream) = live.subscribe().await;
        let mut profiles = HashMap::new();
        if let Some(room) = &room {
            refresh_profiles(room, &items, me.as_deref(), &mut profiles).await;
        }
        let (tx, latest) =
            Self::publisher(&self.changed, messages(&items, *debug.borrow_and_update(), &profiles));
        let initial_len = items.len();
        let watch = tokio::spawn(async move {
            let mut stream = pin!(stream);
            let mut asked = std::collections::HashSet::new();
            loop {
                fetch_replied_to(&live, &items, &mut asked);
                tokio::select! {
                    diffs = stream.next() => match diffs {
                        Some(diffs) => diffs.into_iter().for_each(|diff| diff.apply(&mut items)),
                        None => break,
                    },
                    changed = debug.changed() => if changed.is_err() { break },
                }
                if let Some(room) = &room {
                    refresh_profiles(room, &items, me.as_deref(), &mut profiles).await;
                }
                if !tx.publish(messages(&items, *debug.borrow_and_update(), &profiles)) {
                    break;
                }
            }
        });
        let mut tasks = vec![watch];
        if initial_len < usize::from(BACKFILL) {
            tasks.push(tokio::spawn(async move {
                if timeline.paginate_backwards(BACKFILL).await.is_err() {
                    tracing::error!(cat = "matrix", op = "history", msg = "cannot load history");
                }
            }));
        }
        Feed { latest, _task: Task(tasks) }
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
        build_timeline(client, &room_id, focus(root.as_deref(), false)?).await
    }
}

/// What a timeline follows: the room's main line, or the thread under `root`.
fn focus(root: Option<&str>, hide_threaded_events: bool) -> Result<TimelineFocus> {
    Ok(match root {
        Some(root) => TimelineFocus::Thread { thread_id: EventId::parse(root)? },
        None => TimelineFocus::Live { hide_threaded_events },
    })
}

async fn build_timeline(client: &Client, room_id: &str, focus: TimelineFocus) -> Result<Arc<Timeline>> {
    let room = client.get_room(&RoomId::parse(room_id)?).context("Unknown room")?;
    Ok(Arc::new(
        room.timeline_builder()
            .track_read_marker_and_receipts(TimelineReadReceiptTracking::AllEvents)
            .with_focus(focus)
            .build()
            .await?,
    ))
}

/// A sender's display label, disambiguation flag and avatar from the room's
/// cached profile; no network request for a profile we don't have.
fn sender_identity(
    display_name: Option<&str>,
    ambiguous: bool,
    avatar: Option<&str>,
    sender: &str,
) -> (String, bool, Option<String>) {
    let display = display_name.map(str::trim).filter(|name| !name.is_empty());
    let name = match display {
        Some(name) => name.to_owned(),
        None => sender.trim_start_matches('@').split(':').next().unwrap_or(sender).to_owned(),
    };
    (name, display.is_some() && ambiguous, avatar.map(str::to_owned))
}

fn pick_room_avatar(own: Option<String>, is_dm: bool, other: Option<String>) -> Option<String> {
    own.or(if is_dm { other } else { None })
}

/// The room's own avatar, or for a DM the other member's.
async fn room_avatar(room: &matrix_sdk::Room, me: Option<&UserId>, is_dm: bool) -> Option<String> {
    let own = room.avatar_url().map(|url| url.to_string());
    if own.is_some() || !is_dm {
        return pick_room_avatar(own, is_dm, None);
    }
    let target = room
        .direct_targets()
        .into_iter()
        .filter_map(|target| OwnedUserId::try_from(target).ok())
        .find(|id| Some(id.as_ref()) != me);
    let target = match target {
        Some(id) => Some(id),
        None => room
            .members_no_sync(RoomMemberships::JOIN)
            .await
            .ok()?
            .into_iter()
            .map(|member| member.user_id().to_owned())
            .find(|id| Some(id.as_ref()) != me),
    };
    let other = match target {
        Some(id) => room.get_member_no_sync(&id).await.ok().flatten(),
        None => None,
    }
    .and_then(|member| member.avatar_url().map(ToString::to_string));
    pick_room_avatar(own, is_dm, other)
}

async fn own_profile(client: &Client) -> (String, Option<String>) {
    let Some(me) = client.user_id() else {
        return (String::new(), None);
    };
    let mut name = None;
    let mut avatar = None;
    for room in client.joined_rooms() {
        if let Ok(Some(member)) = room.get_member_no_sync(me).await {
            if name.is_none() {
                name = member.display_name().map(str::to_owned);
            }
            if avatar.is_none() {
                avatar = member.avatar_url().map(ToString::to_string);
            }
        }
        if name.is_some() && avatar.is_some() {
            break;
        }
    }
    if name.is_none()
        && let Ok(profile) = client.account().fetch_user_profile().await
    {
        name = profile.get_static::<DisplayName>().ok().flatten();
        if avatar.is_none() {
            avatar = profile.get_static::<AvatarUrl>().ok().flatten().map(|url| url.to_string());
        }
    }
    (name.unwrap_or_else(|| me.localpart().to_owned()), avatar)
}

async fn refresh_profiles(
    room: &matrix_sdk::Room,
    items: &Vector<Arc<TimelineItem>>,
    me: Option<&UserId>,
    cache: &mut HashMap<String, Person>,
) {
    let mut missing: Vec<OwnedUserId> = Vec::new();
    for item in items {
        let Some(event) = item.as_event() else { continue };
        for user in event.read_receipts().keys() {
            let user_id: &UserId = user;
            if Some(user_id) == me || user_id == event.sender() {
                continue;
            }
            let id = user.to_string();
            if !cache.contains_key(&id) && !missing.iter().any(|seen| seen == user) {
                missing.push(user.clone());
            }
        }
    }
    for user in missing {
        let member = room.get_member_no_sync(&user).await.ok().flatten();
        let display = member.as_ref().and_then(|m| m.display_name());
        let avatar = member.as_ref().and_then(|m| m.avatar_url()).map(ToString::to_string);
        let (name, _, avatar) = sender_identity(display, false, avatar.as_deref(), user.as_str());
        cache.insert(user.to_string(), Person { user_id: user.to_string(), name, avatar });
    }
}

fn project(
    item: &TimelineItem,
    room_id: &str,
    root: Option<&str>,
    me: Option<&UserId>,
    show_json: bool,
    media: &MediaStore,
    profiles: &HashMap<String, Person>,
) -> Option<Message> {
    let event = item.as_event()?;
    let msglike = event.content().as_msglike()?;
    let id = event_id(event)?;
    let body = match &msglike.kind {
        MsgLikeKind::Message(m) => linked_body(m.msgtype()),
        other => text_of(other),
    };
    let kind = match &msglike.kind {
        MsgLikeKind::Message(m) => message_kind(m.msgtype(), media),
        MsgLikeKind::Redacted => MessageKind::Redacted,
        _ => MessageKind::Other,
    };
    let edited = matches!(&msglike.kind, MsgLikeKind::Message(m) if m.is_edited());
    let reactions = event
        .reactions()
        .iter()
        .map(|(key, senders)| Reaction {
            key: key.clone(),
            count: u32::try_from(senders.len()).unwrap_or(u32::MAX),
            by_me: me.is_some_and(|me| senders.contains_key(me)),
        })
        .collect();
    let read_by = event
        .read_receipts()
        .keys()
        .filter(|user| {
            let user: &UserId = user;
            Some(user) != me && user != event.sender()
        })
        .map(|user| {
            profiles.get(user.as_str()).cloned().unwrap_or_else(|| Person {
                user_id: user.to_string(),
                name: sender_identity(None, false, None, user.as_str()).0,
                avatar: None,
            })
        })
        .collect();
    let raw_json =
        show_json.then(|| event.original_json()).flatten().map(|raw| pretty_json(raw.json().get()));
    let (sender_name, sender_ambiguous, sender_avatar) = match event.sender_profile() {
        TimelineDetails::Ready(p) => {
            let avatar = p.avatar_url.as_ref().map(ToString::to_string);
            sender_identity(
                p.display_name.as_deref(),
                p.display_name_ambiguous,
                avatar.as_deref(),
                event.sender().as_str(),
            )
        }
        _ => sender_identity(None, false, None, event.sender().as_str()),
    };
    Some(Message {
        thread_root: root.filter(|root| *root != id).map(str::to_owned),
        id,
        room_id: room_id.to_owned(),
        sender: event.sender().to_string(),
        sender_name,
        sender_avatar,
        sender_ambiguous,
        body,
        time: String::new(),
        timestamp_ms: Some(u64::from(event.timestamp().0)),
        kind,
        reactions,
        read_by,
        thread_replies: msglike.thread_summary.as_ref().map_or(0, |s| s.num_replies),
        raw_json,
        pending: event.event_id().is_none(),
        failed: match event.send_state() {
            Some(EventSendState::SendingFailed { error, .. }) => Some(error.to_string()),
            _ => None,
        },
        edited,
        reply_to: msglike.in_reply_to.as_ref().map(reply_to),
        highlighted: event.is_highlighted(),
    })
}

/// Asks the server for the originals of replies whose quote isn't loaded, once per reply.
fn fetch_replied_to(
    timeline: &Arc<Timeline>,
    items: &Vector<Arc<TimelineItem>>,
    asked: &mut std::collections::HashSet<OwnedEventId>,
) {
    for event in items.iter().filter_map(|item| item.as_event()) {
        let unloaded =
            event.content().in_reply_to().is_some_and(|r| matches!(r.event, TimelineDetails::Unavailable));
        if let Some(id) = event.event_id().filter(|_| unloaded)
            && asked.insert(id.to_owned())
        {
            let (timeline, id) = (timeline.clone(), id.to_owned());
            tokio::spawn(async move {
                if timeline.fetch_details_for_event(&id).await.is_err() {
                    tracing::warn!(cat = "matrix", op = "reply", msg = "cannot load replied-to message");
                }
            });
        }
    }
}

/// What a reply quotes: who wrote the original and its first line, or a placeholder.
fn reply_to(details: &InReplyToDetails) -> ReplyTo {
    let (sender_name, excerpt) = match &details.event {
        TimelineDetails::Ready(e) => {
            let name = match &e.sender_profile {
                TimelineDetails::Ready(p) => p.display_name.as_deref(),
                _ => None,
            };
            let body =
                e.content.as_msglike().map_or_else(|| "Unsupported event".into(), |m| text_of(&m.kind));
            (sender_identity(name, false, None, e.sender.as_str()).0, excerpt(&body))
        }
        TimelineDetails::Error(_) => (String::new(), "Original message unavailable".into()),
        _ => (String::new(), String::new()),
    };
    ReplyTo { event_id: details.event_id.to_string(), sender_name, excerpt }
}

/// A message's text with the people its HTML links to as mention links.
fn linked_body(msgtype: &MessageType) -> String {
    let formatted = match msgtype {
        MessageType::Text(c) => c.formatted.as_ref(),
        MessageType::Notice(c) => c.formatted.as_ref(),
        MessageType::Emote(c) => c.formatted.as_ref(),
        _ => None,
    };
    match formatted.filter(|f| f.format == MessageFormat::Html) {
        Some(f) => mentions::linked_body(msgtype.body(), &f.body),
        None => msgtype.body().to_owned(),
    }
}

/// A text message, with `m.mentions` and an HTML body when it mentions anyone.
fn message_content(body: &str) -> Result<RoomMessageEventContentWithoutRelation> {
    let out = mentions::outgoing(body);
    let content = match out.html.clone() {
        Some(html) => RoomMessageEventContentWithoutRelation::text_html(out.body.clone(), html),
        None => RoomMessageEventContentWithoutRelation::text_plain(out.body.clone()),
    };
    tag_mentions(content, &out)
}

/// An `m.emote`, tagged like a text message.
fn emote_content(body: &str) -> Result<RoomMessageEventContentWithoutRelation> {
    let out = mentions::outgoing(body);
    let emote = match out.html.clone() {
        Some(html) => EmoteMessageEventContent::html(out.body.clone(), html),
        None => EmoteMessageEventContent::plain(out.body.clone()),
    };
    tag_mentions(RoomMessageEventContentWithoutRelation::new(MessageType::Emote(emote)), &out)
}

fn tag_mentions(
    content: RoomMessageEventContentWithoutRelation,
    out: &mentions::Outgoing,
) -> Result<RoomMessageEventContentWithoutRelation> {
    if out.user_ids.is_empty() && !out.room {
        return Ok(content);
    }
    let mut tagged = Mentions::with_user_ids(
        out.user_ids.iter().map(|id| UserId::parse(id.as_str())).collect::<Result<Vec<_>, _>>()?,
    );
    tagged.room = out.room;
    Ok(content.add_mentions(tagged))
}

fn text_of(kind: &MsgLikeKind) -> String {
    match kind {
        MsgLikeKind::Message(m) => m.body().to_owned(),
        MsgLikeKind::Sticker(s) => s.content().body.clone(),
        MsgLikeKind::Redacted => "Message deleted".into(),
        MsgLikeKind::UnableToDecrypt(_) => "Unable to decrypt this message".into(),
        _ => "Unsupported event".into(),
    }
}

fn event_id(event: &EventTimelineItem) -> Option<String> {
    event.event_id().map(ToString::to_string).or_else(|| event.transaction_id().map(ToString::to_string))
}

fn message_kind(msgtype: &MessageType, media: &MediaStore) -> MessageKind {
    match msgtype {
        MessageType::File(f) => MessageKind::File {
            mxc_url: media.note(&f.source),
            filename: f.filename().to_owned(),
            size: f.info.as_ref().and_then(|i| i.size).map(u64::from),
        },
        MessageType::Audio(f) => {
            let info = f.info.as_deref();
            MessageKind::Audio(Clip {
                mxc_url: media.note(&f.source),
                filename: f.filename().to_owned(),
                size: info.and_then(|i| i.size).map(u64::from),
                mime: info.and_then(|i| i.mimetype.clone()),
                duration: info.and_then(|i| i.duration).or_else(|| f.audio.as_ref().map(|a| a.duration)),
            })
        }
        MessageType::Video(f) => {
            let info = f.info.as_deref();
            let clip = Clip {
                mxc_url: media.note(&f.source),
                filename: f.filename().to_owned(),
                size: info.and_then(|i| i.size).map(u64::from),
                mime: info.and_then(|i| i.mimetype.clone()),
                duration: info.and_then(|i| i.duration),
            };
            let thumbnail = info
                .and_then(|i| i.thumbnail_source.as_ref())
                .map(|source| media.note(source))
                .filter(|url| url != &clip.mxc_url);
            MessageKind::Video { clip, thumbnail }
        }
        MessageType::Text(_) => MessageKind::Text,
        MessageType::Emote(_) => MessageKind::Emote,
        MessageType::Notice(_) => MessageKind::Notice,
        MessageType::Image(image) => {
            let info = image.info.as_deref();
            MessageKind::Image {
                mxc_url: media.note(&image.source),
                filename: image.filename().to_owned(),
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
    let size = UInt::new(size as u64);
    let info = match mime.type_() {
        mime::IMAGE => AttachmentInfo::Image(BaseImageInfo {
            width: width.map(UInt::from),
            height: height.map(UInt::from),
            size,
            ..Default::default()
        }),
        mime::AUDIO => AttachmentInfo::Audio(BaseAudioInfo { size, ..Default::default() }),
        mime::VIDEO => AttachmentInfo::Video(BaseVideoInfo { size, ..Default::default() }),
        _ => AttachmentInfo::File(BaseFileInfo { size }),
    };
    let caption = (!body.is_empty() && body != filename).then(|| TextMessageEventContent::plain(body));
    AttachmentConfig { info: Some(info), caption, ..Default::default() }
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
    space.send_state_event_for_key(&room_id, SpaceChildEventContent::new(via.clone())).await?;
    room.send_state_event_for_key(&space_id, SpaceParentEventContent::new(via)).await?;
    Ok(())
}

fn to_u32(n: UInt) -> Option<u32> {
    u32::try_from(u64::from(n)).ok()
}

fn notification_mode(mode: RoomNotificationMode) -> NotificationMode {
    match mode {
        RoomNotificationMode::AllMessages => NotificationMode::All,
        RoomNotificationMode::MentionsAndKeywordsOnly => NotificationMode::Mentions,
        RoomNotificationMode::Mute => NotificationMode::Muted,
    }
}

fn sdk_mode(mode: NotificationMode) -> RoomNotificationMode {
    match mode {
        NotificationMode::All => RoomNotificationMode::AllMessages,
        NotificationMode::Mentions => RoomNotificationMode::MentionsAndKeywordsOnly,
        NotificationMode::Muted => RoomNotificationMode::Mute,
    }
}

fn pretty_json(json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(json)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or_else(|_| json.to_owned())
}

/// The body of the room's latest message from someone else, for a notification.
async fn preview(room: &matrix_sdk::Room) -> Option<String> {
    let matrix_sdk_ui::timeline::LatestEventValue::Remote { is_own: false, content, .. } =
        room.latest_event().await
    else {
        return None;
    };
    let body = content.as_message()?.body();
    Some(body.chars().take(140).collect())
}

/// Joins by alias or ID, turning the server's refusal into one plain line.
async fn join(client: &Client, address: &crate::RoomAddress) -> Result<String> {
    let room = &address.room;
    let id = RoomOrAliasId::parse(room).context("Enter a room address like #room:server")?;
    let via: Vec<_> = address.via.iter().filter_map(|s| ServerName::parse(s).ok()).collect();
    let error = match client.join_room_by_id_or_alias(&id, &via).await {
        Ok(joined) => return Ok(joined.room_id().to_string()),
        Err(e) => e,
    };
    let said = error.as_client_api_error().and_then(|e| match &e.body {
        ErrorBody::Standard(body) => Some(body.message.trim_end_matches('.').to_owned()),
        _ => None,
    });
    anyhow::bail!(match (error.client_api_error_kind(), said) {
        (Some(ErrorKind::NotFound), _) => format!("No room found at {room}"),
        (Some(ErrorKind::Forbidden), Some(said)) => format!("Can't join {room}: {said}"),
        (Some(ErrorKind::Forbidden), None) => format!("Can't join {room} without an invite"),
        _ => format!("Can't join {room}: {error}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_keep_voice_duration_and_video_poster() {
        let (media, _) = MediaStore::new();
        let audio = serde_json::from_value(serde_json::json!({
            "msgtype": "m.audio", "body": "Voice", "url": "mxc://example.org/a",
            "org.matrix.msc3245.voice": {},
            "org.matrix.msc1767.audio": {"duration":3200,"waveform":[]}
        }))
        .unwrap();
        let MessageKind::Audio(clip) = message_kind(&audio, &media) else { panic!() };
        assert_eq!(clip.duration.unwrap().as_millis(), 3200);
        let video = serde_json::from_value(serde_json::json!({
            "msgtype": "m.video", "body": "Watch", "url": "mxc://example.org/v",
            "info": {"duration":4300,"thumbnail_url":"mxc://example.org/thumb"}
        }))
        .unwrap();
        let MessageKind::Video { clip, thumbnail } = message_kind(&video, &media) else { panic!() };
        assert_eq!(thumbnail.as_deref(), Some("mxc://example.org/thumb"));
        assert_eq!(clip.duration.unwrap().as_millis(), 4300);
    }

    #[test]
    fn sender_names_fall_back_and_flag_duplicates() {
        let (name, ambiguous, avatar) =
            sender_identity(Some("Maya"), false, Some("mxc://a/b"), "@maya:example.org");
        assert_eq!((name.as_str(), ambiguous, avatar.as_deref()), ("Maya", false, Some("mxc://a/b")));
        let (name, ambiguous, avatar) = sender_identity(Some("Maya"), true, None, "@maya:example.org");
        assert_eq!((name.as_str(), ambiguous, avatar), ("Maya", true, None));
        let (name, ambiguous, avatar) = sender_identity(None, false, None, "@kumbel:matrix.org");
        assert_eq!((name.as_str(), ambiguous, avatar), ("kumbel", false, None));
        let (name, _, _) = sender_identity(Some("  "), true, None, "@kumbel:matrix.org");
        assert_eq!(name, "kumbel");
    }

    #[test]
    fn dm_rooms_borrow_the_other_members_avatar() {
        assert_eq!(pick_room_avatar(None, true, Some("mxc://maya".into())), Some("mxc://maya".into()));
        assert_eq!(
            pick_room_avatar(Some("mxc://room".into()), true, Some("mxc://maya".into())),
            Some("mxc://room".into())
        );
        assert_eq!(pick_room_avatar(None, false, Some("mxc://maya".into())), None);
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
        assert!(file.caption.is_none());
        assert!(
            matches!(file.info, Some(AttachmentInfo::File(BaseFileInfo { size })) if size == UInt::new(10))
        );
    }
}
