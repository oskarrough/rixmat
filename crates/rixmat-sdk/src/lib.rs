#![forbid(unsafe_code)]
#![recursion_limit = "256"]

pub mod directory;
pub mod gif;
mod matrix;
pub mod mentions;
mod pending;
mod preview;
mod rooms;
pub use directory::{Directory, DirectoryQuery, PublicRoom, RoomAddress};
pub use matrix::MatrixBackend;
pub use pending::Pending;
pub use preview::{LinkPreview, Preview};
pub use rooms::{Member, Role, RoomDetails};

use std::time::{SystemTime, UNIX_EPOCH};
use std::{collections::HashMap, sync::Arc};

/// A message's file, as far as the backend has got with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Media {
    Loading,
    /// Downloaded and, for encrypted rooms, decrypted.
    Ready(Arc<[u8]>),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AuthState {
    #[default]
    SignedOut,
    SigningIn {
        auth_url: String,
    },
    Restoring,
    SignedIn,
    Failed(String),
    /// Something to tell the user before they act, not a failed attempt.
    Notice(String),
    /// Browser sign-in isn't offered by this server; the form switches to password.
    PasswordOnly(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VerifyState {
    #[default]
    NeedsUnlock,
    /// Another of the user's devices asks to verify this one.
    IncomingRequest {
        sender: String,
        flow_id: String,
    },
    /// Waiting on the other device or the homeserver.
    Waiting,
    ComparingEmojis(Vec<(String, String)>),
    Verified,
    /// Unlock or verification failed; dismiss with `CancelVerification`.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    pub id: String,
    pub name: String,
    /// The space's avatar, an mxc URI.
    pub avatar_url: Option<String>,
}

/// How loudly a room may bother the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationMode {
    #[default]
    All,
    Mentions,
    Muted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub id: String,
    pub space_ids: Vec<String>,
    pub name: String,
    /// The room's avatar, an mxc URI; for a direct message, the other person's.
    pub avatar_url: Option<String>,
    pub unread: u32,
    pub encrypted: bool,
    pub is_dm: bool,
    /// Unread messages that mention the user.
    pub mentions: u32,
    /// Text of the latest message, when known.
    pub preview: Option<String>,
    pub notification_mode: NotificationMode,
    /// Tagged `m.favourite`, so it sits at the top of the room list.
    pub favourite: bool,
    /// Tagged `m.lowpriority`, so it sits at the bottom.
    pub low_priority: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub room_id: String,
    pub name: String,
    pub inviter: String,
}

/// A room the user asked to join or create that the server hasn't confirmed yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRoom {
    /// The room ID, address or name it was asked for by; unique among pending rooms.
    pub key: String,
    pub name: String,
    pub status: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub key: String,
    pub count: u32,
    pub by_me: bool,
}

/// A room member as the UI shows them: who is typing, or who has read a message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub user_id: String,
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clip {
    pub mxc_url: String,
    pub filename: String,
    pub mime: Option<String>,
    pub duration: Option<std::time::Duration>,
    pub size: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MessageKind {
    #[default]
    Text,
    Image {
        mxc_url: String,
        filename: String,
        mime: Option<String>,
        width: Option<u32>,
        height: Option<u32>,
    },
    File {
        mxc_url: String,
        filename: String,
        size: Option<u64>,
    },
    Audio(Clip),
    Video {
        clip: Clip,
        thumbnail: Option<String>,
    },
    Notice,
    /// An `m.emote`, as `/me` sends: the body is what the sender does.
    Emote,
    /// Deleted by its sender or a moderator; the row stays as a quiet "Message deleted".
    Redacted,
    Other,
}

/// The message a reply answers, as its quoted line shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplyTo {
    pub event_id: String,
    /// Both empty while the backend is still fetching the original.
    pub sender_name: String,
    pub excerpt: String,
}

/// A message's first line, cut to fit a one-line quote.
pub fn excerpt(body: &str) -> String {
    let plain = mentions::outgoing(body).body;
    let line = plain.trim().lines().next().unwrap_or_default();
    let mut out: String = line.chars().take(80).collect();
    if out.len() < line.len() {
        out.push('…');
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub room_id: String,
    pub sender: String,
    /// The sender's display name in the room, or their localpart when they have none.
    pub sender_name: String,
    /// The sender's avatar, an mxc URI, when they have one.
    pub sender_avatar: Option<String>,
    /// Another member of the room has the same display name, so the ID belongs beside it.
    pub sender_ambiguous: bool,
    pub body: String,
    /// Preformatted time, for messages without a timestamp.
    pub time: String,
    /// When the server received it; the app shows it in local time.
    pub timestamp_ms: Option<u64>,
    pub thread_root: Option<String>,
    pub kind: MessageKind,
    pub reactions: Vec<Reaction>,
    /// Other room members whose latest read receipt points at this message.
    pub read_by: Vec<Person>,
    /// Replies the server reports for a thread root, loaded or not.
    pub thread_replies: u32,
    /// The event as received; only filled while `Snapshot::debug_inspector` is on.
    pub raw_json: Option<String>,
    /// Our own message the server hasn't acknowledged yet. It has no event ID, so nobody can
    /// reply in a thread to it or react to it until it lands.
    pub pending: bool,
    /// Why the send queue gave up on our own message; it never reached the room.
    pub failed: Option<String>,
    pub edited: bool,
    pub reply_to: Option<ReplyTo>,
    /// It mentions the user, by name or `@room`, as their push rules decide.
    pub highlighted: bool,
}

impl Message {
    /// Whether the server has it, so replies and reactions can point at it.
    pub fn acknowledged(&self) -> bool {
        !self.pending && self.failed.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub auth: AuthState,
    pub user_id: String,
    /// The signed-in user's own display name and avatar.
    pub user_name: String,
    pub user_avatar: Option<String>,
    pub verify: VerifyState,
    pub debug_inspector: bool,
    /// Per-file byte limit advertised by this homeserver, when known.
    pub max_upload_size: Option<u64>,
    pub spaces: Vec<Space>,
    pub active_space: Option<String>,
    pub rooms: Vec<Room>,
    pub invites: Vec<Invite>,
    /// Rooms on their way in: joins and creations the server hasn't confirmed.
    pub pending_rooms: Vec<PendingRoom>,
    pub active_room: Option<String>,
    pub details: RoomDetails,
    pub popout_details: HashMap<String, RoomDetails>,
    /// Previews for pins outside the active room's main timeline.
    pub pin_previews: Arc<[Message]>,
    pub messages: Vec<Message>,
    pub active_thread: Option<String>,
    /// The first message in the open room that came after the user last read it, as it stood
    /// when the room was opened; it stays put while the room is open.
    pub first_unread: Option<String>,
    /// Who is typing in each room, by room ID.
    pub typing: HashMap<String, Vec<Person>>,
    /// The last live action that failed, until `Action::DismissError`.
    pub last_error: Option<String>,
}

impl Snapshot {
    pub fn visible_rooms(&self) -> Vec<&Room> {
        self.rooms
            .iter()
            .filter(|room| match &self.active_space {
                None => true,
                Some(space_id) => room.space_ids.contains(space_id),
            })
            .collect()
    }

    pub fn active_room_info(&self) -> Option<&Room> {
        let id = self.active_room.as_deref()?;
        self.rooms.iter().find(|r| r.id == id)
    }

    pub fn timeline_messages(&self) -> Vec<&Message> {
        self.active_room.as_deref().map_or_else(Vec::new, |id| self.room_messages(id))
    }

    /// A room's main timeline, without thread replies.
    pub fn room_messages(&self, room_id: &str) -> Vec<&Message> {
        self.messages.iter().filter(|m| m.room_id == room_id && m.thread_root.is_none()).collect()
    }

    pub fn thread_reply_count(&self, root_id: &str) -> usize {
        let loaded = self.messages.iter().filter(|m| m.thread_root.as_deref() == Some(root_id)).count();
        let reported =
            self.messages.iter().find(|m| m.id == root_id).map_or(0, |m| m.thread_replies as usize);
        loaded.max(reported)
    }

    pub fn thread_messages(&self) -> Vec<&Message> {
        self.active_thread.as_deref().map_or_else(Vec::new, |root| self.thread_of(root))
    }

    /// A thread's root followed by its loaded replies.
    pub fn thread_of(&self, root_id: &str) -> Vec<&Message> {
        self.messages
            .iter()
            .filter(|m| m.id == root_id || m.thread_root.as_deref() == Some(root_id))
            .collect()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    SignIn {
        homeserver: String,
    },
    SignInPassword {
        homeserver: String,
        username: String,
        password: String,
    },
    CancelSignIn,
    SignOut,
    SelectSpace(Option<String>),
    SelectRoom(String),
    OpenThread(Option<String>),
    /// Keeps a room's timeline (or one thread) loaded while it isn't the active
    /// one, as for a popout window; `pinned: false` lets it go again.
    Pin {
        room_id: String,
        thread_root: Option<String>,
        pinned: bool,
    },
    AcceptInvite(String),
    DeclineInvite(String),
    /// Joins a room by alias or ID and opens it.
    JoinRoom(RoomAddress),
    SendMessage {
        room_id: String,
        body: String,
        thread_root: Option<String>,
    },
    /// An action in the third person, as `/me` sends; with `in_reply_to` it answers that event.
    SendEmote {
        room_id: String,
        body: String,
        thread_root: Option<String>,
        in_reply_to: Option<String>,
    },
    SendAttachment {
        room_id: String,
        filename: String,
        mime: String,
        bytes: Vec<u8>,
        width: Option<u32>,
        height: Option<u32>,
        body: String,
        thread_root: Option<String>,
        /// The event this file answers, as for `Reply`.
        in_reply_to: Option<String>,
    },
    ToggleReaction {
        room_id: String,
        event_id: String,
        key: String,
    },
    /// Sends `body` quoting `in_reply_to`; inside a thread it stays in the thread.
    Reply {
        room_id: String,
        body: String,
        thread_root: Option<String>,
        in_reply_to: String,
    },
    Edit {
        room_id: String,
        event_id: String,
        body: String,
    },
    Redact {
        room_id: String,
        event_id: String,
    },
    /// Tells the room whether we are typing; the UI sends true while editing and false when
    /// sending, clearing or pausing.
    SetTyping {
        room_id: String,
        typing: bool,
    },
    /// Marks the room read up to its newest event, privately when `private` is set.
    MarkRead {
        room_id: String,
        private: bool,
    },
    CreateRoom {
        name: String,
        encrypted: bool,
        space_id: Option<String>,
    },
    CreateSpace {
        name: String,
    },
    PinMessage {
        room_id: String,
        event_id: String,
        pinned: bool,
    },
    StartDm(String),
    LeaveRoom(String),
    RemoveMember {
        room_id: String,
        user_id: String,
    },
    RenameRoom {
        room_id: String,
        name: String,
    },
    SetTopic {
        room_id: String,
        topic: String,
    },
    InviteUser {
        room_id: String,
        user_id: String,
    },
    SetRoomNotification {
        room_id: String,
        mode: NotificationMode,
    },
    SetRoomFavourite {
        room_id: String,
        favourite: bool,
    },
    SetRoomLowPriority {
        room_id: String,
        low_priority: bool,
    },
    StartEmojiVerify,
    AcceptVerification,
    CancelVerification,
    MismatchEmojis,
    ConfirmEmojis,
    UnlockWithKey(String),
    SetDebugInspector(bool),
    DismissError,
}

impl Action {
    pub fn is_verification(&self) -> bool {
        matches!(
            self,
            Self::UnlockWithKey(_)
                | Self::StartEmojiVerify
                | Self::AcceptVerification
                | Self::CancelVerification
                | Self::MismatchEmojis
                | Self::ConfirmEmojis
        )
    }
}

// Do not log recovery keys or message bodies, even in channel errors.
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Self::SendAttachment { mime, bytes, .. } = self {
            return write!(f, "SendAttachment({mime}, {} bytes)", bytes.len());
        }
        f.write_str(match self {
            Self::SignIn { .. } => "SignIn",
            Self::SignInPassword { .. } => "SignInPassword([redacted])",
            Self::CancelSignIn { .. } => "CancelSignIn",
            Self::SignOut { .. } => "SignOut",
            Self::SelectSpace { .. } => "SelectSpace",
            Self::SelectRoom { .. } => "SelectRoom",
            Self::OpenThread { .. } => "OpenThread",
            Self::Pin { .. } => "Pin",
            Self::PinMessage { .. } => "PinMessage",
            Self::AcceptInvite { .. } => "AcceptInvite",
            Self::DeclineInvite { .. } => "DeclineInvite",
            Self::JoinRoom(_) => "JoinRoom",
            Self::SendMessage { .. } => "SendMessage",
            Self::SendEmote { .. } => "SendEmote",
            Self::SendAttachment { .. } => "SendAttachment",
            Self::ToggleReaction { .. } => "ToggleReaction",
            Self::Reply { .. } => "Reply",
            Self::Edit { .. } => "Edit",
            Self::Redact { .. } => "Redact",
            Self::SetTyping { .. } => "SetTyping",
            Self::MarkRead { .. } => "MarkRead",
            Self::CreateRoom { .. } => "CreateRoom",
            Self::CreateSpace { .. } => "CreateSpace",
            Self::StartDm(_) => "StartDm",
            Self::LeaveRoom(_) => "LeaveRoom",
            Self::RemoveMember { .. } => "RemoveMember",
            Self::RenameRoom { .. } => "RenameRoom",
            Self::SetTopic { .. } => "SetTopic",
            Self::InviteUser { .. } => "InviteUser",
            Self::SetRoomNotification { .. } => "SetRoomNotification",
            Self::SetRoomFavourite { .. } => "SetRoomFavourite",
            Self::SetRoomLowPriority { .. } => "SetRoomLowPriority",
            Self::StartEmojiVerify { .. } => "StartEmojiVerify",
            Self::AcceptVerification { .. } => "AcceptVerification",
            Self::CancelVerification { .. } => "CancelVerification",
            Self::MismatchEmojis { .. } => "MismatchEmojis",
            Self::ConfirmEmojis { .. } => "ConfirmEmojis",
            Self::UnlockWithKey { .. } => "UnlockWithKey([redacted])",
            Self::SetDebugInspector(_) => "SetDebugInspector",
            Self::DismissError => "DismissError",
        })
    }
}

pub trait Backend {
    fn snapshot(&self) -> Snapshot;
    fn dispatch(&mut self, action: Action);
    /// Takes in whatever the server answered since the last look; the fake delivers held
    /// answers here, the live backend needs nothing.
    fn catch_up(&mut self) {}
    /// Whether a batch fits without losing actions to a full queue.
    fn can_dispatch(&self, _count: usize) -> bool {
        true
    }
    /// The file behind a message's `mxc_url`. The first ask starts a
    /// download and answers `Loading`; the backend wakes the UI when it lands.
    fn media(&self, mxc_url: &str) -> Media;
    /// What the homeserver says about a web link; the first ask starts the fetch, like `media`.
    fn link_preview(&self, _url: &str) -> Preview {
        Preview::Unavailable
    }
    /// A server's public rooms; the first ask (or one for more pages) starts the fetch.
    fn public_rooms(&self, _query: &DirectoryQuery) -> Directory {
        Directory::default()
    }
}

/// The GIF fake image messages show, so headless renders have a real image.
pub const FAKE_GIF: &[u8] = include_bytes!("../assets/ship-it.gif");
const SUNSET: &[u8] = include_bytes!("../assets/sunset.webm");
const CHIME: &[u8] = include_bytes!("../assets/chime.ogg");
const FAKE_AVATAR_OSKAR: &[u8] = include_bytes!("../assets/avatar-oskar.png");
const FAKE_AVATAR_MAYA: &[u8] = include_bytes!("../assets/avatar-maya.png");
const FAKE_AVATAR_DESIGN: &[u8] = include_bytes!("../assets/avatar-design.png");

pub struct FakeBackend {
    state: Snapshot,
    /// With `held`, server calls wait here until the test answers them.
    server: Option<FakeServer>,
    pending: Pending,
    details: HashMap<String, RoomDetails>,
    next_msg: u64,
    media: HashMap<String, Arc<[u8]>>,
    previews: HashMap<String, LinkPreview>,
}

/// Links in the fake #scratch room that have canned previews.
pub const FAKE_VIDEO_LINK: &str = "https://www.youtube.com/watch?v=rixmat-demo";
pub const FAKE_ARTICLE_LINK: &str = "https://blog.example.org/sliding-sync";

impl Default for FakeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeBackend {
    pub fn new() -> Self {
        let state = Snapshot {
            auth: AuthState::SignedIn,
            user_id: "@oskar:matrix.org".into(),
            user_name: "Oskar".into(),
            user_avatar: Some("mxc://fake/avatar-oskar".into()),
            verify: VerifyState::NeedsUnlock,
            debug_inspector: false,
            max_upload_size: None,
            spaces: vec![
                Space { id: "s-home".into(), name: "Home".into(), avatar_url: None },
                Space { id: "s-arbe".into(), name: "Arbe".into(), avatar_url: None },
            ],
            active_space: None,
            rooms: vec![
                Room { id: "r-general".into(), space_ids: vec!["s-arbe".into()], name: "#general".into(), avatar_url: None, unread: 0, encrypted: true, is_dm: false, mentions: 0, preview: None, notification_mode: NotificationMode::Mentions, favourite: false, low_priority: false },
                Room { id: "r-design".into(), space_ids: vec!["s-arbe".into()], name: "#design".into(), avatar_url: Some("mxc://fake/avatar-design".into()), unread: 3, encrypted: true, is_dm: false, mentions: 1, preview: None, notification_mode: NotificationMode::Mentions, favourite: true, low_priority: false },
                Room { id: "r-maya".into(), space_ids: vec!["s-home".into()], name: "Maya".into(), avatar_url: Some("mxc://fake/avatar-maya".into()), unread: 1, encrypted: true, is_dm: true, mentions: 0, preview: Some("see you at 6?".into()), notification_mode: NotificationMode::All, favourite: false, low_priority: false },
                Room { id: "r-notes".into(), space_ids: vec!["s-home".into()], name: "#scratch".into(), avatar_url: None, unread: 2, encrypted: false, is_dm: false, mentions: 0, preview: None, notification_mode: NotificationMode::Muted, favourite: false, low_priority: false },
            ],
            invites: vec![Invite {
                room_id: "r-rune".into(),
                name: "#rune-ui".into(),
                inviter: "Alex Rivera".into(),
            }],
            pending_rooms: Vec::new(),
            active_room: Some("r-general".into()),
            details: RoomDetails::default(),
            popout_details: HashMap::new(),
            pin_previews: Arc::default(),
            messages: vec![
                Message {
                    id: "m1".into(),
                    room_id: "r-general".into(),
                    sender: "@kumbel:matrix.org".into(),
                    sender_name: "Kumbel Nilsen".into(),
                    body: "Sliding Sync keeps room switching instant even with hundreds of rooms.".into(),
                    time: "15:40".into(),
                    thread_root: None,
                    timestamp_ms: fake_at(1, 15, 40),
                    ..Default::default()
                },
                Message {
                    id: "m2".into(),
                    room_id: "r-general".into(),
                    sender: "@oskar:matrix.org".into(),
                    sender_name: "Oskar".into(),
                    sender_avatar: Some("mxc://fake/avatar-oskar".into()),
                    body: "Nice. Can we open **rooms** and *threads* in separate windows? See [the spec](https://spec.matrix.org).".into(),
                    time: "15:42".into(),
                    thread_root: None,
                    reactions: vec![Reaction { key: "🎉".into(), count: 2, by_me: false }],
                    timestamp_ms: fake_at(1, 15, 42),
                    ..Default::default()
                },
                Message {
                    id: "m3".into(),
                    room_id: "r-general".into(),
                    sender: "@kumbel:matrix.org".into(),
                    sender_name: "Kumbel Nilsen".into(),
                    body: "Yes, use Pop out at the top right.".into(),
                    time: "15:43".into(),
                    thread_root: Some("m2".into()),
                    timestamp_ms: fake_at(1, 15, 43),
                    ..Default::default()
                },
                Message {
                    id: "m5".into(),
                    room_id: "r-general".into(),
                    sender: "@kumbel:matrix.org".into(),
                    sender_name: "Kumbel Nilsen".into(),
                    body: "ship it".into(),
                    time: "15:45".into(),
                    kind: MessageKind::Image {
                        mxc_url: "mxc://fake/ship-it".into(),
                        filename: "ship-it.gif".into(),
                        mime: Some("image/gif".into()),
                        width: Some(240),
                        height: Some(135),
                    },
                    timestamp_ms: fake_at(0, 9, 12),
                    ..Default::default()
                },
                Message {
                    id: "m4".into(),
                    room_id: "r-maya".into(),
                    sender: "@maya:matrix.org".into(),
                    sender_name: "Maya".into(),
                    sender_avatar: Some("mxc://fake/avatar-maya".into()),
                    body: "Did the new desktop client boot yet?".into(),
                    time: "15:10".into(),
                    thread_root: None,
                    timestamp_ms: fake_at(0, 8, 50),
                    ..Default::default()
                },
                fake_msg("m6", "@kumbel:matrix.org", "Kumbel Nilsen", fake_at(0, 9, 13), "Tagged the release, notes are up."),
                fake_msg("m7", "@kumbel:matrix.org", "Kumbel Nilsen", fake_at(0, 9, 15), "Popouts and reactions made it in."),
                Message {
                    room_id: "r-design".into(),
                    sender_avatar: Some("mxc://fake/avatar-maya".into()),
                    highlighted: true,
                    ..fake_msg("d1", "@maya:matrix.org", "Maya", fake_at(0, 11, 5), "[@Oskar](https://matrix.to/#/@oskar:matrix.org) the new icons are in Figma.")
                },
                Message {
                    room_id: "r-design".into(),
                    kind: MessageKind::Video { clip: Clip {
                        mxc_url: "mxc://fake/sunset".into(), filename: "Sunset.webm".into(), mime: Some("video/webm".into()),
                        size: Some(SUNSET.len() as u64), duration: Some(std::time::Duration::from_secs(6)),
                    }, thumbnail: Some("mxc://fake/poster".into()) },
                    ..fake_msg("d2", "@maya:matrix.org", "Maya", fake_at(0, 11, 6), "Sunset.webm")
                },
                Message {
                    room_id: "r-design".into(),
                    kind: MessageKind::Audio(Clip {
                        mxc_url: "mxc://fake/chime".into(), filename: "Chime.ogg".into(), mime: Some("audio/ogg".into()),
                        size: Some(CHIME.len() as u64), duration: Some(std::time::Duration::from_secs(4)),
                    }),
                    ..fake_msg("d3", "@maya:matrix.org", "Maya", fake_at(0, 11, 7), "Chime.ogg")
                },
                Message {
                    highlighted: true,
                    ..fake_msg("m8", "@alex:matrix.org", "Alex Rivera", fake_at(0, 10, 31), "Trying it on Windows now, [@Oskar](https://matrix.to/#/@oskar:matrix.org) is the installer signed?")
                },
                fake_msg("m9", "@alex:matrix.org", "Alex Rivera", fake_at(0, 10, 32), "Popouts work, and the emoji picker is lovely."),
                Message {
                    room_id: "r-notes".into(),
                    ..fake_msg("n1", "@maya:matrix.org", "Maya", fake_at(0, 11, 2), &format!("The talk about the timeline rewrite: {FAKE_VIDEO_LINK}"))
                },
                Message {
                    room_id: "r-notes".into(),
                    ..fake_msg("n2", "@alex:matrix.org", "Alex Rivera", fake_at(0, 11, 20), &format!("Good write-up on why big accounts stay fast ({FAKE_ARTICLE_LINK})."))
                },
            ],
            active_thread: Some("m2".into()),
            first_unread: Some("m8".into()),
            typing: HashMap::new(),
            last_error: None,
        };
        let media = HashMap::from([
            ("mxc://fake/sunset".to_owned(), Arc::from(SUNSET)),
            ("mxc://fake/poster".to_owned(), Arc::from(include_bytes!("../assets/sunset.jpg").as_slice())),
            ("mxc://fake/chime".to_owned(), Arc::from(CHIME)),
            ("mxc://fake/ship-it".to_owned(), Arc::from(FAKE_GIF)),
            ("mxc://fake/avatar-oskar".to_owned(), Arc::from(FAKE_AVATAR_OSKAR)),
            ("mxc://fake/avatar-maya".to_owned(), Arc::from(FAKE_AVATAR_MAYA)),
            ("mxc://fake/avatar-design".to_owned(), Arc::from(FAKE_AVATAR_DESIGN)),
        ]);
        let previews = HashMap::from([
            (FAKE_VIDEO_LINK.to_owned(), LinkPreview {
                site_name: Some("YouTube".into()),
                title: Some("Rewriting a Matrix timeline in Rust, one diff at a time".into()),
                description: Some("How the client keeps thousands of events smooth.".into()),
                image: Some("mxc://fake/ship-it".into()),
                author: Some("Rixmat Dev Diaries".into()),
            }),
            (FAKE_ARTICLE_LINK.to_owned(), LinkPreview {
                site_name: Some("Example Engineering".into()),
                title: Some("Sliding Sync: why big accounts open instantly".into()),
                description: Some("The server sends only the rooms on screen, sorted, and fills in the rest as you scroll. Here is what that means for a client with five hundred rooms.".into()),
                image: Some("mxc://fake/avatar-design".into()),
                author: None,
            }),
        ]);
        Self { details: rooms::samples(), state, server: None, pending: Pending::default(), next_msg: 10, media, previews }
    }
}

/// A time on today's UTC date, or `days_ago` days before, so renders keep the same clock.
fn fake_at(days_ago: u64, hour: u64, minute: u64) -> Option<u64> {
    const DAY: u64 = 86_400_000;
    let now = now_ms().unwrap_or(0);
    Some(now - now % DAY - days_ago * DAY + (hour * 60 + minute) * 60_000)
}

fn fake_msg(id: &str, sender: &str, name: &str, timestamp_ms: Option<u64>, body: &str) -> Message {
    Message {
        id: id.into(),
        room_id: "r-general".into(),
        sender: sender.into(),
        sender_name: name.into(),
        body: body.into(),
        timestamp_ms,
        ..Default::default()
    }
}

fn fake_person(user_id: &str, name: &str, avatar: Option<&str>) -> Person {
    Person { user_id: user_id.into(), name: name.into(), avatar: avatar.map(str::to_owned) }
}

fn now_ms() -> Option<u64> {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok())
}

fn fake_event_json(m: &Message) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "type": "m.room.message",
        "event_id": m.id,
        "room_id": m.room_id,
        "sender": m.sender,
        "content": { "msgtype": "m.text", "body": m.body },
    }))
    .unwrap_or_default()
}

/// The fake's slow server: calls queue until `answer` lets them through.
#[derive(Clone, Default)]
pub struct FakeServer(Arc<std::sync::Mutex<FakeCalls>>);

#[derive(Default)]
struct FakeCalls {
    waiting: Vec<(Action, u64)>,
    answered: Vec<(Action, u64, Option<String>)>,
}

impl FakeServer {
    /// Answers every waiting call: applied, or failed with `error`.
    pub fn answer(&self, error: Option<&str>) {
        let mut calls = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let waiting = std::mem::take(&mut calls.waiting);
        calls.answered.extend(waiting.into_iter().map(|(a, t)| (a, t, error.map(str::to_owned))));
    }

    pub fn waiting(&self) -> usize {
        self.0.lock().map_or(0, |c| c.waiting.len())
    }
}

impl FakeBackend {
    /// A fake whose server calls wait for `FakeServer::answer`, to prove the UI doesn't.
    pub fn held() -> (Self, FakeServer) {
        let server = FakeServer::default();
        (Self { server: Some(server.clone()), ..Self::new() }, server)
    }

    /// Pretends another of the user's devices asked to verify this one.
    pub fn incoming_verification(&mut self, sender: &str) {
        self.state.verify =
            VerifyState::IncomingRequest { sender: sender.into(), flow_id: "fake-flow".into() };
    }

    /// Opens `room_id`, marking it read; its unread messages keep a "New" line until it is left.
    /// Joins a room from the canned directory, or explains why not as a server would.
    fn join(&mut self, room: &str) {
        let mut all = directory::fake_rooms("").unwrap_or_default();
        all.extend(directory::fake_rooms("gnome.org").unwrap_or_default());
        let found = all.into_iter().find(|r| r.id == room || r.alias.as_deref() == Some(room));
        let Some(found) = found else {
            if self.state.rooms.iter().any(|r| r.id == room) {
                return self.open_room(Some(room.to_owned()));
            }
            self.state.last_error = Some(format!("No room found at {room}"));
            return;
        };
        if found.id == "!inner:matrix.org" {
            self.state.last_error = Some(format!("Can't join {room}: it only takes knocks"));
            return;
        }
        if !self.state.rooms.iter().any(|r| r.id == found.id) {
            self.state.rooms.push(Room {
                id: found.id.clone(),
                space_ids: Vec::new(),
                name: found.name,
                avatar_url: found.avatar_url,
                unread: 0,
                encrypted: false,
                is_dm: false,
                mentions: 0,
                preview: None,
                notification_mode: NotificationMode::Mentions,
                favourite: false,
                low_priority: false,
            });
        }
        self.state.active_space = None;
        self.open_room(Some(found.id));
    }

    fn open_room(&mut self, room_id: Option<String>) {
        let unread = room_id
            .as_ref()
            .and_then(|id| self.state.rooms.iter().find(|r| &r.id == id))
            .map_or(0, |room| room.unread as usize);
        let main = room_id.as_deref().map(|id| self.state.room_messages(id)).unwrap_or_default();
        self.state.first_unread = main
            .len()
            .checked_sub(unread)
            .filter(|_| unread > 0)
            .and_then(|i| main.get(i))
            .map(|m| m.id.clone());
        self.state.active_room = room_id;
        self.state.active_thread = None;
    }

    /// How a reply to `id` quotes it, if it's loaded.
    fn quote(&self, id: &str) -> Option<ReplyTo> {
        let m = self.state.messages.iter().find(|m| m.id == id)?;
        Some(ReplyTo {
            event_id: m.id.clone(),
            sender_name: m.sender_name.clone(),
            excerpt: excerpt(&m.body),
        })
    }

    /// Refreshes the quoted line of every reply to `event_id`.
    fn requote(&mut self, event_id: &str) {
        let Some(body) = self.state.messages.iter().find(|m| m.id == event_id).map(|m| excerpt(&m.body))
        else {
            return;
        };
        for r in self.state.messages.iter_mut().filter_map(|m| m.reply_to.as_mut()) {
            if r.event_id == event_id {
                r.excerpt.clone_from(&body);
            }
        }
    }

    /// Who in the fake room reads what the user sends, so receipts show without a server.
    fn fake_readers(&self, room_id: &str) -> Vec<Person> {
        let maya = || fake_person("@maya:matrix.org", "Maya", Some("mxc://fake/avatar-maya"));
        let room = self.state.rooms.iter().find(|r| r.id == room_id);
        match room {
            Some(room) if room.is_dm => vec![maya()],
            Some(_) => vec![maya(), fake_person("@kumbel:matrix.org", "Kumbel Nilsen", None)],
            None => Vec::new(),
        }
    }

    fn next_id(&mut self) -> String {
        self.next_msg += 1;
        format!("m{}", self.next_msg - 1)
    }
}

impl Backend for FakeBackend {
    fn snapshot(&self) -> Snapshot {
        let mut state = self.server_view();
        self.pending.overlay(&mut state);
        state
    }

    fn media(&self, mxc_url: &str) -> Media {
        match self.media.get(mxc_url) {
            Some(bytes) => Media::Ready(bytes.clone()),
            None => Media::Failed("No such fake media".into()),
        }
    }

    fn link_preview(&self, url: &str) -> Preview {
        self.previews.get(url).cloned().map_or(Preview::Unavailable, Preview::Ready)
    }

    fn public_rooms(&self, query: &DirectoryQuery) -> Directory {
        let Some(rooms) = directory::fake_rooms(&query.server) else {
            return Directory {
                error: Some(format!("Cannot reach {}", query.server.trim())),
                ..Default::default()
            };
        };
        let filter = query.filter.trim().to_lowercase();
        let found: Vec<PublicRoom> = rooms
            .into_iter()
            .filter(|r| {
                let alias = r.alias.as_deref().unwrap_or_default();
                [r.name.as_str(), alias, r.topic.as_str()].iter().any(|s| s.to_lowercase().contains(&filter))
            })
            .collect();
        let shown = query.pages.max(1) * directory::FAKE_PAGE;
        Directory {
            more: found.len() > shown,
            rooms: found.into_iter().take(shown).collect(),
            ..Default::default()
        }
    }

    fn dispatch(&mut self, action: Action) {
        if let Some(server) = &self.server {
            let shown = self.snapshot();
            if let Some(ticket) = self.pending.begin(&action, &shown) {
                let mut calls = server.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                calls.waiting.push((action, ticket));
                return;
            }
        }
        self.apply(action);
        self.pending.prune(&self.server_view());
    }

    fn catch_up(&mut self) {
        let Some(server) = &self.server else { return };
        let answered = {
            let mut calls = server.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut calls.answered)
        };
        for (action, ticket, error) in answered {
            match error {
                Some(e) => {
                    self.pending.failed(ticket);
                    self.state.last_error = Some(e);
                }
                None => {
                    self.apply(action);
                    self.pending.succeeded(ticket);
                }
            }
        }
        self.pending.prune(&self.server_view());
    }
}

impl FakeBackend {
    /// What the fake server itself holds, before any pending intent.
    fn server_view(&self) -> Snapshot {
        let mut state = self.state.clone();
        if let Some(room) = &state.active_room {
            state.details = self.details.get(room).cloned().unwrap_or_else(rooms::empty_room);
            state.popout_details.clone_from(&self.details);
        }
        if state.debug_inspector {
            for m in &mut state.messages {
                m.raw_json = Some(fake_event_json(m));
            }
        }
        state
    }

    /// What the fake server does with an action, at once.
    fn apply(&mut self, action: Action) {
        match action {
            Action::SignIn { .. } | Action::SignInPassword { .. } => *self = Self::new(),
            Action::CancelSignIn | Action::SignOut => self.state = Snapshot::default(),
            Action::CancelVerification => self.state.verify = VerifyState::NeedsUnlock,
            Action::MismatchEmojis => {
                if matches!(self.state.verify, VerifyState::ComparingEmojis(_)) {
                    self.state.verify = VerifyState::Failed(
                        "Verification stopped: The short auth strings did not match".into(),
                    );
                }
            }
            Action::SelectSpace(space_id) => {
                self.state.active_space = space_id;
                let visible: Vec<String> =
                    self.state.visible_rooms().into_iter().map(|r| r.id.clone()).collect();
                if !self.state.active_room.as_ref().is_some_and(|id| visible.contains(id)) {
                    self.open_room(visible.first().cloned());
                }
            }
            Action::SelectRoom(room_id) => self.open_room(Some(room_id)),
            Action::OpenThread(root_id) => {
                self.state.active_thread = root_id;
            }
            // Fake rooms keep every message loaded anyway.
            Action::Pin { .. } => {}
            Action::PinMessage { room_id, event_id, pinned } => {
                let details = self.details.entry(room_id).or_insert_with(rooms::empty_room);
                if details.can_pin {
                    let mut pins = details.pins.to_vec();
                    pins.retain(|id| id != &event_id);
                    if pinned {
                        pins.push(event_id);
                    }
                    details.pins = pins.into();
                } else {
                    self.state.last_error = Some("Cannot change pins in this room".into());
                }
            }
            Action::AcceptInvite(room_id) => {
                if let Some(pos) = self.state.invites.iter().position(|i| i.room_id == room_id) {
                    let inv = self.state.invites.remove(pos);
                    self.state.rooms.push(Room {
                        id: inv.room_id.clone(),
                        space_ids: self.state.active_space.clone().into_iter().collect(),
                        name: inv.name,
                        avatar_url: None,
                        unread: 0,
                        encrypted: true,
                        is_dm: false,
                        mentions: 0,
                        preview: None,
                        notification_mode: NotificationMode::Mentions,
                        favourite: false,
                        low_priority: false,
                    });
                    self.open_room(Some(inv.room_id));
                }
            }
            Action::DeclineInvite(room_id) => {
                self.state.invites.retain(|i| i.room_id != room_id);
            }
            Action::JoinRoom(address) => self.join(&address.room),
            Action::SendMessage { room_id, body, thread_root } => {
                let trimmed = body.trim();
                if trimmed.is_empty() {
                    return;
                }
                let id = self.next_id();
                let read_by = self.fake_readers(&room_id);
                self.state.messages.push(Message {
                    id,
                    room_id,
                    sender: self.state.user_id.clone(),
                    sender_name: self.state.user_name.clone(),
                    sender_avatar: self.state.user_avatar.clone(),
                    body: trimmed.to_owned(),
                    time: "now".into(),
                    timestamp_ms: now_ms(),
                    thread_root,
                    read_by,
                    ..Default::default()
                });
            }
            Action::SendEmote { room_id, body, thread_root, in_reply_to } => {
                let reply_to = in_reply_to.and_then(|id| self.quote(&id));
                let before = self.state.messages.len();
                self.apply(Action::SendMessage { room_id, body, thread_root });
                if self.state.messages.len() > before
                    && let Some(sent) = self.state.messages.last_mut()
                {
                    sent.kind = MessageKind::Emote;
                    sent.reply_to = reply_to;
                }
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
                let reply_to = in_reply_to.and_then(|id| self.quote(&id));
                let mxc_url = format!("mxc://fake/{}", self.next_msg);
                let size = Some(bytes.len() as u64);
                self.media.insert(mxc_url.clone(), Arc::from(bytes));
                let kind = if mime.starts_with("image/") {
                    MessageKind::Image {
                        mxc_url,
                        filename: filename.clone(),
                        mime: Some(mime),
                        width,
                        height,
                    }
                } else if mime.starts_with("video/") || mime.starts_with("audio/") {
                    let video = mime.starts_with("video/");
                    let clip =
                        Clip { mxc_url, filename: filename.clone(), mime: Some(mime), size, duration: None };
                    if video {
                        MessageKind::Video { clip, thumbnail: None }
                    } else {
                        MessageKind::Audio(clip)
                    }
                } else {
                    MessageKind::File { mxc_url, filename: filename.clone(), size }
                };
                let body = if body.trim().is_empty() { filename } else { body.trim().to_owned() };
                let id = self.next_id();
                let read_by = self.fake_readers(&room_id);
                self.state.messages.push(Message {
                    id,
                    room_id,
                    sender: self.state.user_id.clone(),
                    sender_name: self.state.user_name.clone(),
                    sender_avatar: self.state.user_avatar.clone(),
                    body,
                    time: "now".into(),
                    timestamp_ms: now_ms(),
                    thread_root,
                    kind,
                    reply_to,
                    read_by,
                    ..Default::default()
                });
            }
            Action::SetTyping { .. } => {}
            Action::MarkRead { room_id, .. } => {
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.unread = 0;
                    room.mentions = 0;
                }
            }
            Action::ToggleReaction { event_id, key, .. } => {
                let Some(m) = self.state.messages.iter_mut().find(|m| m.id == event_id) else {
                    return;
                };
                match m.reactions.iter().position(|r| r.key == key) {
                    Some(i) if m.reactions[i].by_me => {
                        m.reactions[i].count -= 1;
                        m.reactions[i].by_me = false;
                        if m.reactions[i].count == 0 {
                            m.reactions.remove(i);
                        }
                    }
                    Some(i) => {
                        m.reactions[i].count += 1;
                        m.reactions[i].by_me = true;
                    }
                    None => m.reactions.push(Reaction { key, count: 1, by_me: true }),
                }
            }
            Action::Reply { room_id, body, thread_root, in_reply_to } => {
                let Some(reply_to) = self.quote(&in_reply_to) else {
                    self.state.last_error = Some("Cannot reply: message not loaded".into());
                    return;
                };
                let before = self.state.messages.len();
                self.apply(Action::SendMessage { room_id, body, thread_root });
                if self.state.messages.len() > before
                    && let Some(sent) = self.state.messages.last_mut()
                {
                    sent.reply_to = Some(reply_to);
                }
            }
            Action::Edit { event_id, body, .. } => {
                let me = self.state.user_id.clone();
                let body = body.trim();
                let Some(m) = self.state.messages.iter_mut().find(|m| m.id == event_id) else {
                    return;
                };
                if body.is_empty() || m.sender != me || m.kind != MessageKind::Text {
                    self.state.last_error = Some("Cannot edit this message".into());
                    return;
                }
                m.body = body.to_owned();
                m.edited = true;
                self.requote(&event_id);
            }
            Action::Redact { event_id, .. } => {
                let Some(m) = self.state.messages.iter_mut().find(|m| m.id == event_id) else {
                    return;
                };
                m.kind = MessageKind::Redacted;
                m.body = "Message deleted".into();
                m.reactions.clear();
                m.edited = false;
                m.reply_to = None;
                self.requote(&event_id);
            }
            Action::CreateRoom { name, encrypted, space_id } => {
                let name = name.trim();
                if name.is_empty() {
                    return;
                }
                let id = format!("r-{}", self.next_id());
                self.state.rooms.push(Room {
                    id: id.clone(),
                    space_ids: space_id.into_iter().collect(),
                    name: name.to_owned(),
                    avatar_url: None,
                    unread: 0,
                    encrypted,
                    is_dm: false,
                    mentions: 0,
                    preview: None,
                    notification_mode: NotificationMode::Mentions,
                    favourite: false,
                    low_priority: false,
                });
                self.open_room(Some(id));
            }
            Action::CreateSpace { name } => {
                let name = name.trim();
                if name.is_empty() {
                    return;
                }
                let id = format!("s-{}", self.next_id());
                self.state.spaces.push(Space { id, name: name.to_owned(), avatar_url: None });
            }
            Action::StartDm(user_id) => self.start_dm(&user_id),
            Action::LeaveRoom(room_id) => {
                let next = self.state.neighbour(&room_id);
                self.state.rooms.retain(|r| r.id != room_id);
                self.details.remove(&room_id);
                if self.state.active_room.as_ref() == Some(&room_id) {
                    self.open_room(next);
                }
            }
            Action::RenameRoom { room_id, name } => {
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.name = name;
                }
            }
            Action::SetTopic { room_id, topic } => {
                self.details.entry(room_id).or_insert_with(rooms::empty_room).topic = topic;
            }
            Action::SetRoomNotification { room_id, mode } => {
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.notification_mode = mode;
                } else {
                    self.state.last_error = Some("Unknown room".into());
                }
            }
            Action::SetRoomFavourite { room_id, favourite } => {
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.favourite = favourite;
                    if favourite {
                        room.low_priority = false;
                    }
                } else {
                    self.state.last_error = Some("Unknown room".into());
                }
            }
            Action::SetRoomLowPriority { room_id, low_priority } => {
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.low_priority = low_priority;
                    if low_priority {
                        room.favourite = false;
                    }
                } else {
                    self.state.last_error = Some("Unknown room".into());
                }
            }
            Action::InviteUser { room_id, user_id } => self.update_member(room_id, user_id, true),
            Action::RemoveMember { room_id, user_id } => self.update_member(room_id, user_id, false),
            Action::AcceptVerification
                if !matches!(self.state.verify, VerifyState::IncomingRequest { .. }) => {}
            Action::StartEmojiVerify | Action::AcceptVerification => {
                self.state.verify = VerifyState::ComparingEmojis(vec![
                    ("🐱".into(), "Cat".into()),
                    ("🧭".into(), "Compass".into()),
                    ("🎸".into(), "Guitar".into()),
                    ("🍄".into(), "Mushroom".into()),
                    ("🚀".into(), "Rocket".into()),
                    ("🔑".into(), "Key".into()),
                    ("🌙".into(), "Moon".into()),
                ]);
            }
            Action::ConfirmEmojis => {
                if matches!(self.state.verify, VerifyState::ComparingEmojis(_)) {
                    self.state.verify = VerifyState::Verified;
                }
            }
            Action::UnlockWithKey(key) => {
                if !key.trim().is_empty() {
                    self.state.verify = VerifyState::Verified;
                }
            }
            Action::SetDebugInspector(on) => self.state.debug_inspector = on,
            Action::DismissError => self.state.last_error = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn debug_redacts_secrets() {
        let password = Action::SignInPassword {
            homeserver: "localhost".into(),
            username: "test".into(),
            password: "secret".into(),
        };
        assert!(!format!("{password:?}").contains("secret"));
        let action = Action::UnlockWithKey("secret".into());
        assert_eq!(format!("{action:?}"), "UnlockWithKey([redacted])");
    }

    #[test]
    fn fake_supports_multiple_spaces_and_sign_out() {
        let mut fake = FakeBackend::new();
        fake.state.rooms[0].space_ids.push("s-home".into());
        fake.dispatch(Action::SelectSpace(Some("s-home".into())));
        assert_eq!(fake.snapshot().visible_rooms().len(), 3);
        fake.dispatch(Action::StartEmojiVerify);
        assert!(matches!(fake.snapshot().verify, VerifyState::ComparingEmojis(v) if v.len() == 7));
        fake.dispatch(Action::SignOut);
        assert_eq!(fake.snapshot(), Snapshot::default());
    }

    #[test]
    fn fake_toggles_reactions() {
        let mut fake = FakeBackend::new();
        let react = || Action::ToggleReaction {
            room_id: "r-general".into(),
            event_id: "m1".into(),
            key: "👍".into(),
        };
        fake.dispatch(react());
        let m1 = |f: &FakeBackend| f.snapshot().messages[0].reactions.clone();
        assert_eq!(m1(&fake), vec![Reaction { key: "👍".into(), count: 1, by_me: true }]);
        fake.dispatch(react());
        assert!(m1(&fake).is_empty());
    }

    #[test]
    fn raw_json_only_with_debug_inspector() {
        let mut fake = FakeBackend::new();
        assert!(fake.snapshot().messages.iter().all(|m| m.raw_json.is_none()));
        fake.dispatch(Action::SetDebugInspector(true));
        let snap = fake.snapshot();
        assert!(snap.debug_inspector);
        assert!(snap.messages[0].raw_json.as_deref().unwrap().contains("\"event_id\": \"m1\""));
        fake.dispatch(Action::SetDebugInspector(false));
        assert!(fake.snapshot().messages.iter().all(|m| m.raw_json.is_none()));
    }

    #[test]
    fn fake_creates_rooms_and_spaces() {
        let mut fake = FakeBackend::new();
        fake.dispatch(Action::CreateSpace { name: "work".into() });
        let space = fake.snapshot().spaces.last().cloned().unwrap();
        assert_eq!(space.name, "work");
        fake.dispatch(Action::CreateRoom { name: " ".into(), encrypted: true, space_id: None });
        assert_eq!(fake.snapshot().rooms.len(), 4);
        fake.dispatch(Action::CreateRoom {
            name: "#ops".into(),
            encrypted: true,
            space_id: Some(space.id.clone()),
        });
        fake.dispatch(Action::SelectSpace(Some(space.id)));
        let snap = fake.snapshot();
        let rooms = snap.visible_rooms();
        assert_eq!(rooms.len(), 1);
        assert!(rooms[0].encrypted && rooms[0].name == "#ops");
        assert_eq!(snap.active_room.as_deref(), Some(rooms[0].id.as_str()));
    }

    #[test]
    fn fake_sends_attachments_without_logging_bytes() {
        let mut fake = FakeBackend::new();
        let action = Action::SendAttachment {
            room_id: "r-general".into(),
            filename: "cat.png".into(),
            mime: "image/png".into(),
            bytes: b"secretbytes".to_vec(),
            width: Some(640),
            height: Some(480),
            body: String::new(),
            thread_root: Some("m2".into()),
            in_reply_to: None,
        };
        let debug = format!("{action:?}");
        assert!(!debug.contains("cat.png") && !debug.contains("115"), "{debug}");
        assert_eq!(debug, "SendAttachment(image/png, 11 bytes)");
        fake.dispatch(action);
        let snap = fake.snapshot();
        let sent = snap.messages.last().unwrap();
        assert_eq!(sent.body, "cat.png");
        assert_eq!(sent.thread_root.as_deref(), Some("m2"));
        assert!(
            matches!(&sent.kind, MessageKind::Image { width: Some(640), height: Some(480), mime: Some(m), .. } if m == "image/png")
        );
        assert_eq!(snap.thread_reply_count("m2"), 2);
    }

    #[test]
    fn fake_serves_image_bytes_including_sent_ones() {
        let mut fake = FakeBackend::new();
        assert_eq!(fake.media("mxc://fake/ship-it"), Media::Ready(Arc::from(FAKE_GIF)));
        assert!(matches!(fake.media("mxc://fake/missing"), Media::Failed(_)));
        fake.dispatch(Action::SendAttachment {
            room_id: "r-general".into(),
            filename: "a.gif".into(),
            mime: "image/gif".into(),
            bytes: b"GIF89a".to_vec(),
            width: None,
            height: None,
            body: String::new(),
            thread_root: None,
            in_reply_to: None,
        });
        let MessageKind::Image { mxc_url, .. } = fake.snapshot().messages.last().unwrap().kind.clone() else {
            panic!("sent an image");
        };
        assert_eq!(fake.media(&mxc_url), Media::Ready(Arc::from(&b"GIF89a"[..])));
    }

    #[test]
    fn fake_replies_edits_and_redacts() {
        let mut fake = FakeBackend::new();
        fake.dispatch(Action::Reply {
            room_id: "r-general".into(),
            body: "agreed".into(),
            thread_root: None,
            in_reply_to: "m1".into(),
        });
        let reply = fake.snapshot().messages.last().cloned().unwrap();
        let quote = reply.reply_to.clone().unwrap();
        assert_eq!((quote.event_id.as_str(), quote.sender_name.as_str()), ("m1", "Kumbel Nilsen"));
        assert!(quote.excerpt.starts_with("Sliding Sync"));

        let edit = |id: &str, body: &str| Action::Edit {
            room_id: "r-general".into(),
            event_id: id.into(),
            body: body.into(),
        };
        fake.dispatch(edit(&reply.id, "  "));
        assert_eq!(fake.snapshot().messages.last().unwrap().body, "agreed");
        fake.dispatch(edit("m1", "not mine"));
        assert!(fake.snapshot().last_error.is_some());
        fake.dispatch(edit(&reply.id, "agreed, mostly"));
        let edited = fake.snapshot().messages.last().cloned().unwrap();
        assert!(edited.edited && edited.body == "agreed, mostly");

        fake.dispatch(Action::Redact { room_id: "r-general".into(), event_id: "m1".into() });
        let snap = fake.snapshot();
        assert_eq!(snap.messages[0].kind, MessageKind::Redacted);
        assert_eq!(snap.messages.last().unwrap().reply_to.as_ref().unwrap().excerpt, "Message deleted");
    }

    #[test]
    fn excerpts_keep_the_first_line_and_cut_long_ones() {
        assert_eq!(excerpt("  one\ntwo"), "one");
        let long = excerpt(&"é".repeat(100));
        assert_eq!(long.chars().count(), 81);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn fake_incoming_verification_flow() {
        let mut fake = FakeBackend::new();
        fake.dispatch(Action::AcceptVerification);
        assert_eq!(fake.snapshot().verify, VerifyState::NeedsUnlock);
        fake.incoming_verification("@oskar:matrix.org");
        assert!(matches!(fake.snapshot().verify, VerifyState::IncomingRequest { .. }));
        fake.dispatch(Action::AcceptVerification);
        assert!(matches!(fake.snapshot().verify, VerifyState::ComparingEmojis(v) if v.len() == 7));
        fake.dispatch(Action::MismatchEmojis);
        assert!(matches!(fake.snapshot().verify, VerifyState::Failed(_)));
        fake.dispatch(Action::CancelVerification);
        assert_eq!(fake.snapshot().verify, VerifyState::NeedsUnlock);

        fake.incoming_verification("@oskar:matrix.org");
        fake.dispatch(Action::CancelVerification);
        assert_eq!(fake.snapshot().verify, VerifyState::NeedsUnlock);
        fake.dispatch(Action::ConfirmEmojis);
        assert_eq!(fake.snapshot().verify, VerifyState::NeedsUnlock);
        fake.dispatch(Action::StartEmojiVerify);
        fake.dispatch(Action::ConfirmEmojis);
        assert_eq!(fake.snapshot().verify, VerifyState::Verified);
    }

    #[test]
    fn fake_sent_messages_get_receipts_and_mark_read_clears_unread() {
        let mut fake = FakeBackend::new();
        fake.dispatch(Action::SendMessage {
            room_id: "r-general".into(),
            body: "hello".into(),
            thread_root: None,
        });
        let sent = fake.snapshot().messages.last().cloned().unwrap();
        assert_eq!(sent.read_by.len(), 2);
        assert!(sent.read_by.iter().all(|p| p.user_id != fake.snapshot().user_id));

        fake.dispatch(Action::SendMessage {
            room_id: "r-maya".into(),
            body: "see you".into(),
            thread_root: None,
        });
        let dm = fake.snapshot().messages.last().cloned().unwrap();
        assert_eq!(dm.read_by.len(), 1, "a DM receipt reads as seen");
        assert_eq!(fake.snapshot().rooms.iter().find(|r| r.id == "r-maya").unwrap().unread, 1);
        fake.dispatch(Action::MarkRead { room_id: "r-maya".into(), private: false });
        assert_eq!(fake.snapshot().rooms.iter().find(|r| r.id == "r-maya").unwrap().unread, 0);
        fake.dispatch(Action::SetTyping { room_id: "r-general".into(), typing: true });
    }

    #[test]
    fn fake_unlock_ignores_blank_keys() {
        let mut fake = FakeBackend::new();
        fake.dispatch(Action::UnlockWithKey("  ".into()));
        assert_eq!(fake.snapshot().verify, VerifyState::NeedsUnlock);
        fake.dispatch(Action::UnlockWithKey("EsTc abcd".into()));
        assert_eq!(fake.snapshot().verify, VerifyState::Verified);
    }
}
