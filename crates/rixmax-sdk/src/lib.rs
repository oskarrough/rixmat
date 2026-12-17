#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Spaces,
    Invites,
    Threads,
    VerifyBanner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Features {
    pub spaces: bool,
    pub invites: bool,
    pub threads: bool,
    pub verify_banner: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            spaces: true,
            invites: true,
            threads: true,
            verify_banner: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyState {
    NeedsUnlock,
    ComparingEmojis(Vec<(String, String)>),
    Verified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub badge: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub id: String,
    pub space_id: Option<String>,
    pub name: String,
    pub unread: u32,
    pub encrypted: bool,
    pub is_dm: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub room_id: String,
    pub name: String,
    pub inviter: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub room_id: String,
    pub sender: String,
    pub body: String,
    pub time: String,
    pub thread_root: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub user_id: String,
    pub verify: VerifyState,
    pub features: Features,
    pub spaces: Vec<Space>,
    pub active_space: Option<String>,
    pub rooms: Vec<Room>,
    pub invites: Vec<Invite>,
    pub active_room: Option<String>,
    pub messages: Vec<Message>,
    pub active_thread: Option<String>,
}

impl Snapshot {
    pub fn visible_rooms(&self) -> Vec<&Room> {
        self.rooms
            .iter()
            .filter(|room| match &self.active_space {
                None => true,
                Some(space_id) => room.space_id.as_deref() == Some(space_id.as_str()),
            })
            .collect()
    }

    pub fn active_room_info(&self) -> Option<&Room> {
        let id = self.active_room.as_deref()?;
        self.rooms.iter().find(|r| r.id == id)
    }

    pub fn timeline_messages(&self) -> Vec<&Message> {
        let Some(room_id) = self.active_room.as_deref() else {
            return Vec::new();
        };
        self.messages
            .iter()
            .filter(|m| m.room_id == room_id && m.thread_root.is_none())
            .collect()
    }

    pub fn thread_reply_count(&self, root_id: &str) -> usize {
        self.messages
            .iter()
            .filter(|m| m.thread_root.as_deref() == Some(root_id))
            .count()
    }

    pub fn thread_messages(&self) -> Vec<&Message> {
        let Some(root_id) = self.active_thread.as_deref() else {
            return Vec::new();
        };
        self.messages
            .iter()
            .filter(|m| m.id == root_id || m.thread_root.as_deref() == Some(root_id))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    SelectSpace(Option<String>),
    SelectRoom(String),
    OpenThread(Option<String>),
    AcceptInvite(String),
    DeclineInvite(String),
    SendMessage {
        room_id: String,
        body: String,
        thread_root: Option<String>,
    },
    StartEmojiVerify,
    ConfirmEmojis,
    UnlockWithKey(String),
    ToggleFeature(Feature),
}

pub trait Backend {
    fn snapshot(&self) -> Snapshot;
    fn dispatch(&mut self, action: Action);
}

pub struct FakeBackend {
    state: Snapshot,
    next_msg: u64,
}

impl Default for FakeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeBackend {
    pub fn new() -> Self {
        let state = Snapshot {
            user_id: "@oskar:matrix.org".into(),
            verify: VerifyState::NeedsUnlock,
            features: Features::default(),
            spaces: vec![
                Space { id: "s-home".into(), name: "Home".into(), badge: "H".into() },
                Space { id: "s-arbe".into(), name: "Arbe".into(), badge: "A".into() },
            ],
            active_space: None,
            rooms: vec![
                Room { id: "r-general".into(), space_id: Some("s-arbe".into()), name: "#general".into(), unread: 2, encrypted: true, is_dm: false },
                Room { id: "r-design".into(), space_id: Some("s-arbe".into()), name: "#design".into(), unread: 0, encrypted: true, is_dm: false },
                Room { id: "r-maya".into(), space_id: Some("s-home".into()), name: "Maya".into(), unread: 1, encrypted: true, is_dm: true },
                Room { id: "r-notes".into(), space_id: Some("s-home".into()), name: "#scratch".into(), unread: 0, encrypted: false, is_dm: false },
            ],
            invites: vec![Invite {
                room_id: "r-rune".into(),
                name: "#rune-ui".into(),
                inviter: "@alex:matrix.org".into(),
            }],
            active_room: Some("r-general".into()),
            messages: vec![
                Message {
                    id: "m1".into(),
                    room_id: "r-general".into(),
                    sender: "@kumbel:matrix.org".into(),
                    body: "Sliding Sync keeps room switching instant even with hundreds of rooms.".into(),
                    time: "15:40".into(),
                    thread_root: None,
                },
                Message {
                    id: "m2".into(),
                    room_id: "r-general".into(),
                    sender: "@oskar:matrix.org".into(),
                    body: "Nice. Can we toggle spaces and threads on and off cleanly?".into(),
                    time: "15:42".into(),
                    thread_root: None,
                },
                Message {
                    id: "m3".into(),
                    room_id: "r-general".into(),
                    sender: "@kumbel:matrix.org".into(),
                    body: "Yes, each panel is just a pure view gated by Features.".into(),
                    time: "15:43".into(),
                    thread_root: Some("m2".into()),
                },
                Message {
                    id: "m4".into(),
                    room_id: "r-maya".into(),
                    sender: "@maya:matrix.org".into(),
                    body: "Did the new desktop client boot yet?".into(),
                    time: "15:10".into(),
                    thread_root: None,
                },
            ],
            active_thread: Some("m2".into()),
        };
        Self { state, next_msg: 10 }
    }
}

impl Backend for FakeBackend {
    fn snapshot(&self) -> Snapshot {
        self.state.clone()
    }

    fn dispatch(&mut self, action: Action) {
        match action {
            Action::SelectSpace(space_id) => {
                self.state.active_space = space_id;
                let visible: Vec<String> = self
                    .state
                    .visible_rooms()
                    .into_iter()
                    .map(|r| r.id.clone())
                    .collect();
                if !self
                    .state
                    .active_room
                    .as_ref()
                    .is_some_and(|id| visible.contains(id))
                {
                    self.state.active_room = visible.first().cloned();
                    self.state.active_thread = None;
                }
            }
            Action::SelectRoom(room_id) => {
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.unread = 0;
                }
                self.state.active_room = Some(room_id);
                self.state.active_thread = None;
            }
            Action::OpenThread(root_id) => {
                self.state.active_thread = root_id;
            }
            Action::AcceptInvite(room_id) => {
                if let Some(pos) = self.state.invites.iter().position(|i| i.room_id == room_id) {
                    let inv = self.state.invites.remove(pos);
                    self.state.rooms.push(Room {
                        id: inv.room_id.clone(),
                        space_id: self.state.active_space.clone(),
                        name: inv.name,
                        unread: 0,
                        encrypted: true,
                        is_dm: false,
                    });
                    self.state.active_room = Some(inv.room_id);
                    self.state.active_thread = None;
                }
            }
            Action::DeclineInvite(room_id) => {
                self.state.invites.retain(|i| i.room_id != room_id);
            }
            Action::SendMessage { room_id, body, thread_root } => {
                let trimmed = body.trim();
                if trimmed.is_empty() {
                    return;
                }
                let id = format!("m{}", self.next_msg);
                self.next_msg += 1;
                self.state.messages.push(Message {
                    id,
                    room_id,
                    sender: self.state.user_id.clone(),
                    body: trimmed.to_owned(),
                    time: "now".into(),
                    thread_root,
                });
            }
            Action::StartEmojiVerify => {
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
                self.state.verify = VerifyState::Verified;
            }
            Action::UnlockWithKey(key) => {
                if !key.trim().is_empty() {
                    self.state.verify = VerifyState::Verified;
                }
            }
            Action::ToggleFeature(f) => match f {
                Feature::Spaces => {
                    self.state.features.spaces = !self.state.features.spaces;
                    if !self.state.features.spaces {
                        self.state.active_space = None;
                    }
                }
                Feature::Invites => {
                    self.state.features.invites = !self.state.features.invites;
                }
                Feature::Threads => {
                    self.state.features.threads = !self.state.features.threads;
                    if !self.state.features.threads {
                        self.state.active_thread = None;
                    }
                }
                Feature::VerifyBanner => {
                    self.state.features.verify_banner = !self.state.features.verify_banner;
                }
            },
        }
    }
}
