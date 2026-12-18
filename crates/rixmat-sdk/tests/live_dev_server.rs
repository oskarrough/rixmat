//! End-to-end checks against a local dev server. Run with:
//! `scripts/dev-server.sh start`
//! `scripts/dev-server.sh user alice secret123 && scripts/dev-server.sh user bob secret123`
//! `XDG_DATA_HOME=$(mktemp -d) cargo test -p rixmat-sdk --test live_dev_server -- --ignored --test-threads 1`
//! Sessions go to the system keyring; without one, add `RIXMAT_INSECURE_SESSION_FILE=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rixmat_sdk::{
    Action, AuthState, Backend, DirectoryQuery, FAKE_GIF, MatrixBackend, Media, Message, MessageKind,
    Preview, RoomAddress, Snapshot,
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// The dev server, or another one's port in `RIXMAT_TUWUNEL_PORT`, as `scripts/dev-server.sh` takes.
fn server() -> String {
    format!("http://127.0.0.1:{}", std::env::var("RIXMAT_TUWUNEL_PORT").unwrap_or_else(|_| "6167".into()))
}

fn wait(backend: &MatrixBackend, rx: &mpsc::Receiver<()>, want: impl Fn(&AuthState) -> bool) -> AuthState {
    loop {
        let auth = backend.snapshot().auth;
        if want(&auth) {
            return auth;
        }
        rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| panic!("stuck at {auth:?}"));
    }
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with user alice"]
fn password_sign_in_restore_and_out() {
    let start = || {
        let (tx, rx) = mpsc::channel();
        let backend = MatrixBackend::new(move || {
            let _ = tx.send(());
        })
        .unwrap();
        (backend, rx)
    };
    let (mut backend, rx) = start();
    wait(&backend, &rx, |a| matches!(a, AuthState::SignedOut));
    backend.dispatch(Action::SignInPassword {
        homeserver: server(),
        username: "alice".into(),
        password: "secret123".into(),
    });
    let auth = wait(&backend, &rx, |a| matches!(a, AuthState::SignedIn | AuthState::Failed(_)));
    assert_eq!(auth, AuthState::SignedIn);
    assert_eq!(backend.snapshot().user_id, "@alice:localhost");

    // A fresh start restores the saved session once the old actor lets go of the store.
    drop(backend);
    let (mut backend, rx, auth) = (0..20)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(500));
            let (backend, rx) = start();
            let auth = wait(&backend, &rx, |a| !matches!(a, AuthState::Restoring));
            let busy = auth == AuthState::Failed("Data directory already in use".into());
            (!busy).then_some((backend, rx, auth))
        })
        .expect("old session never let go of the store");
    assert_eq!(auth, AuthState::SignedIn);
    backend.dispatch(Action::SignOut);
    wait(&backend, &rx, |a| matches!(a, AuthState::SignedOut));
}

struct User {
    backend: MatrixBackend,
    rx: mpsc::Receiver<()>,
    _dir: tempfile::TempDir,
}

impl User {
    fn sign_in(name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let backend = MatrixBackend::with_data_dir(dir.path().join("rixmat"), move || {
            let _ = tx.send(());
        })
        .unwrap();
        let mut user = Self { backend, rx, _dir: dir };
        user.until(&format!("{name} signed out"), |s| s.auth == AuthState::SignedOut);
        user.backend.dispatch(Action::SignInPassword {
            homeserver: server(),
            username: name.into(),
            password: "secret123".into(),
        });
        user.until(&format!("{name} signed in"), |s| s.auth == AuthState::SignedIn);
        user.backend.dispatch(Action::SetDebugInspector(true));
        user.until("debug on", |s| s.debug_inspector);
        user
    }

    fn act(&mut self, action: Action) {
        self.backend.dispatch(action);
    }

    /// Waits for `want`, failing on any surfaced error.
    fn until(&self, what: &str, want: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let snap = self.backend.snapshot();
            assert_eq!(snap.last_error, None, "while waiting for {what}");
            if let AuthState::Failed(e) = &snap.auth {
                panic!("{what}: {e}");
            }
            if want(&snap) {
                return snap;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what} at {:?}", snap.auth);
            let _ = self.rx.recv_timeout(left.min(Duration::from_millis(500)));
        }
    }

    fn sign_out(mut self) {
        self.act(Action::SignOut);
        self.until("signed out", |s| s.auth == AuthState::SignedOut);
    }
}

fn find<'a>(snap: &'a Snapshot, body: &str) -> Option<&'a Message> {
    snap.messages.iter().find(|m| m.body == body && m.id.starts_with('$'))
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn two_users_talk_in_an_encrypted_room() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    let name = format!("e2e-{}", std::process::id());

    alice.act(Action::CreateRoom { name: name.clone(), encrypted: true, space_id: None });
    let snap =
        alice.until("room created", |s| s.active_room_info().is_some_and(|r| r.name == name && r.encrypted));
    let room_id = snap.active_room.unwrap();
    alice.act(Action::InviteUser { room_id: room_id.clone(), user_id: "@bob:localhost".into() });

    bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room_id));
    bob.act(Action::AcceptInvite(room_id.clone()));
    bob.until("joined", |s| s.active_room.as_ref() == Some(&room_id));
    bob.act(Action::SendMessage { room_id: room_id.clone(), body: "hello alice".into(), thread_root: None });
    let snap = bob.until("message echoed", |s| find(s, "hello alice").is_some());
    let root = find(&snap, "hello alice").unwrap().id.clone();
    bob.act(Action::ToggleReaction { room_id: room_id.clone(), event_id: root.clone(), key: "👍".into() });
    bob.act(Action::SendMessage {
        room_id: room_id.clone(),
        body: "in a thread".into(),
        thread_root: Some(root.clone()),
    });

    let snap = alice.until("bob's message, reaction and reply", |s| {
        find(s, "hello alice").is_some_and(|m| {
            m.reactions.iter().any(|r| r.key == "👍" && r.count == 1 && !r.by_me)
                && s.thread_reply_count(&m.id) == 1
        })
    });
    let m = find(&snap, "hello alice").unwrap();
    assert_eq!(m.sender, "@bob:localhost");
    let raw = m.raw_json.as_deref().expect("raw JSON with the inspector on");
    // The inspector shows the decrypted event; the room itself only takes encrypted ones.
    assert!(raw.contains("\"body\": \"hello alice\"") && raw.contains(&root), "{raw}");
    assert!(snap.active_room_info().is_some_and(|r| r.encrypted));

    alice.act(Action::OpenThread(Some(root.clone())));
    let snap = alice.until("thread reply decrypted", |s| {
        s.thread_messages().iter().any(|m| m.body == "in a thread" && m.sender == "@bob:localhost")
    });
    assert!(snap.messages.iter().all(|m| !m.body.starts_with("Unable to decrypt")));

    // An encrypted image arrives as bytes Bob's side can decrypt.
    alice.act(Action::SendAttachment {
        room_id: room_id.clone(),
        filename: "ship-it.gif".into(),
        mime: "image/gif".into(),
        bytes: FAKE_GIF.to_vec(),
        width: Some(240),
        height: Some(135),
        body: String::new(),
        thread_root: None,
        in_reply_to: None,
    });
    let snap = bob.until("image", |s| find(s, "ship-it.gif").is_some());
    let MessageKind::Image { mxc_url, .. } = find(&snap, "ship-it.gif").unwrap().kind.clone() else {
        panic!("not an image");
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let bytes = loop {
        match bob.backend.media(&mxc_url) {
            Media::Ready(bytes) => break bytes,
            Media::Failed(e) => panic!("{e}"),
            Media::Loading => {
                assert!(Instant::now() < deadline, "image never downloaded");
                let _ = bob.rx.recv_timeout(Duration::from_millis(500));
            }
        }
    };
    assert_eq!(&*bytes, FAKE_GIF);

    // A pinned room stays live while Bob looks elsewhere, as a popout needs.
    bob.act(Action::Pin { room_id: room_id.clone(), thread_root: None, pinned: true });
    bob.act(Action::CreateRoom { name: format!("{name}-other"), encrypted: false, space_id: None });
    bob.until("moved away", |s| s.active_room.as_ref().is_some_and(|r| *r != room_id));
    alice.act(Action::SendMessage {
        room_id: room_id.clone(),
        body: "still there?".into(),
        thread_root: None,
    });
    bob.until("pinned room still live", |s| {
        s.room_messages(&room_id).iter().any(|m| m.body == "still there?")
    });

    // Without a popout supplying messages, the first snapshot back must stand on its own.
    bob.act(Action::Pin { room_id: room_id.clone(), thread_root: None, pinned: false });
    bob.until("popout closed", |s| s.room_messages(&room_id).is_empty());
    bob.act(Action::SelectRoom(room_id.clone()));
    let first = bob.until("back in room", |s| s.active_room.as_ref() == Some(&room_id));
    assert!(first.room_messages(&room_id).iter().any(|m| m.body == "still there?"));

    bob.sign_out();
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn attachments_round_trip_in_plain_and_encrypted_rooms() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    for encrypted in [false, true] {
        let name = format!("files-{}-{encrypted}", std::process::id());
        alice.act(Action::CreateRoom { name: name.clone(), encrypted, space_id: None });
        let snap = alice.until("room and upload limit", |s| {
            s.active_room_info().is_some_and(|r| r.name == name && r.encrypted == encrypted)
                && s.max_upload_size.is_some()
        });
        let room_id = snap.active_room.unwrap();
        alice.act(Action::InviteUser { room_id: room_id.clone(), user_id: "@bob:localhost".into() });
        bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room_id));
        bob.act(Action::AcceptInvite(room_id.clone()));
        bob.until("joined", |s| s.active_room.as_ref() == Some(&room_id));
        // Bob speaks first so Alice knows he has joined before sending room keys.
        bob.act(Action::SendMessage { room_id: room_id.clone(), body: "ready".into(), thread_root: None });
        let snap = alice.until("ready", |s| find(s, "ready").is_some());
        let root = find(&snap, "ready").unwrap().id.clone();
        for (filename, mime, bytes, body, thread_root) in [
            ("ship-it.gif", "image/gif", FAKE_GIF, "Look", None),
            ("sunset.webm", "video/webm", include_bytes!("../assets/sunset.webm").as_slice(), "Watch", None),
            ("chime.ogg", "audio/ogg", include_bytes!("../assets/chime.ogg").as_slice(), "Listen", None),
            ("data.bin", "application/octet-stream", b"\x00\xff\x01".as_slice(), "Here", Some(root.clone())),
        ] {
            if thread_root.is_some() {
                alice.act(Action::OpenThread(thread_root.clone()));
                bob.act(Action::OpenThread(thread_root.clone()));
            }
            alice.act(Action::SendAttachment {
                room_id: room_id.clone(),
                filename: filename.into(),
                mime: mime.into(),
                bytes: bytes.to_vec(),
                width: None,
                height: None,
                body: body.into(),
                thread_root: thread_root.clone(),
                in_reply_to: None,
            });
            alice.until("local echo", |s| {
                s.messages.iter().any(|m| m.body == body && m.pending && m.thread_root == thread_root)
            });
            let snap =
                bob.until("attachment", |s| find(s, body).is_some_and(|m| m.thread_root == thread_root));
            let msg = find(&snap, body).unwrap();
            let url = match &msg.kind {
                MessageKind::Image { mxc_url, filename: name, .. } if mime == "image/gif" => {
                    assert_eq!(name, filename);
                    mxc_url
                }
                MessageKind::Video { clip, .. } | MessageKind::Audio(clip) => {
                    assert_eq!(matches!(msg.kind, MessageKind::Video { .. }), mime.starts_with("video/"));
                    assert_eq!(clip.filename, filename);
                    assert_eq!(clip.mime.as_deref(), Some(mime));
                    assert_eq!(clip.size, Some(bytes.len() as u64));
                    &clip.mxc_url
                }
                MessageKind::File { mxc_url, filename: name, size } if mime == "application/octet-stream" => {
                    assert_eq!(name, filename);
                    assert_eq!(*size, Some(bytes.len() as u64));
                    mxc_url
                }
                _ => panic!("wrong attachment kind: {:?}", msg.kind),
            };
            bob.until("download", |_| match bob.backend.media(url) {
                Media::Ready(data) => {
                    assert_eq!(data.as_ref(), bytes);
                    true
                }
                Media::Failed(e) => panic!("{e}"),
                Media::Loading => false,
            });
        }
    }
    alice.sign_out();
    bob.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn replies_edits_and_deletes_reach_the_other_side() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    let name = format!("e2e-edit-{}", std::process::id());
    alice.act(Action::CreateRoom { name: name.clone(), encrypted: true, space_id: None });
    let room_id = alice
        .until("room created", |s| s.active_room_info().is_some_and(|r| r.name == name))
        .active_room
        .unwrap();
    alice.act(Action::InviteUser { room_id: room_id.clone(), user_id: "@bob:localhost".into() });
    bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room_id));
    bob.act(Action::AcceptInvite(room_id.clone()));
    bob.until("joined", |s| s.active_room.as_ref() == Some(&room_id));

    alice.act(Action::SendMessage {
        room_id: room_id.clone(),
        body: "original\nsecond line".into(),
        thread_root: None,
    });
    let snap = bob.until("original", |s| find(s, "original\nsecond line").is_some());
    let original = find(&snap, "original\nsecond line").unwrap().id.clone();
    bob.act(Action::Reply {
        room_id: room_id.clone(),
        body: "a reply".into(),
        thread_root: None,
        in_reply_to: original.clone(),
    });
    let snap = alice.until("reply with its quote", |s| {
        find(s, "a reply").and_then(|m| m.reply_to.as_ref()).is_some_and(|r| r.excerpt == "original")
    });
    let quote = find(&snap, "a reply").unwrap().reply_to.clone().unwrap();
    assert_eq!(quote.event_id, original);
    assert!(quote.sender_name.starts_with("alice"), "{}", quote.sender_name);

    // A reply inside a thread stays in the thread and quotes the message it answers.
    alice.act(Action::SendMessage {
        room_id: room_id.clone(),
        body: "t1".into(),
        thread_root: Some(original.clone()),
    });
    bob.act(Action::OpenThread(Some(original.clone())));
    let snap =
        bob.until("thread", |s| s.thread_messages().iter().any(|m| m.body == "t1" && m.id.starts_with('$')));
    let t1 = find(&snap, "t1").unwrap().id.clone();
    bob.act(Action::Reply {
        room_id: room_id.clone(),
        body: "t2".into(),
        thread_root: Some(original.clone()),
        in_reply_to: t1.clone(),
    });
    alice.act(Action::OpenThread(Some(original.clone())));
    let snap = alice.until("in-thread reply", |s| s.thread_messages().iter().any(|m| m.body == "t2"));
    let t2 = snap.thread_messages().into_iter().find(|m| m.body == "t2").unwrap().clone();
    assert_eq!(t2.thread_root.as_deref(), Some(original.as_str()));
    assert_eq!(t2.reply_to.map(|r| r.event_id), Some(t1));
    assert!(
        snap.thread_messages().iter().all(|m| m.body != "t1" || m.reply_to.is_none()),
        "no fallback quote"
    );

    alice.act(Action::Edit { room_id: room_id.clone(), event_id: original.clone(), body: "changed".into() });
    bob.until("edit", |s| s.messages.iter().any(|m| m.id == original && m.body == "changed" && m.edited));
    alice.act(Action::Redact { room_id: room_id.clone(), event_id: original.clone() });
    bob.until("deleted", |s| s.messages.iter().any(|m| m.id == original && m.kind == MessageKind::Redacted));

    bob.sign_out();
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn room_details_members_leave_and_direct_messages() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    let id = "@bob:localhost";
    alice.act(Action::CreateRoom { name: "Planning".into(), encrypted: true, space_id: None });
    let initial = alice.until("admin rights", |s| s.details.can_rename && s.details.can_set_topic);
    let room = initial.active_room.unwrap();
    alice.act(Action::RenameRoom { room_id: room.clone(), name: "Launch".into() });
    alice.act(Action::SetTopic { room_id: room.clone(), topic: "Friday".into() });
    alice.until("name and topic", |s| {
        s.active_room_info().is_some_and(|r| r.name == "Launch") && s.details.topic == "Friday"
    });
    alice.act(Action::InviteUser { room_id: room.clone(), user_id: id.into() });
    alice.until("pending invite", |s| s.details.members.iter().any(|m| m.user_id == id && m.invited));
    bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room));
    bob.act(Action::AcceptInvite(room.clone()));
    let joined =
        bob.until("topic and members", |s| s.details.members.len() == 2 && s.details.topic == "Friday");
    assert!(!joined.details.can_rename && !joined.details.can_set_topic);
    assert!(joined.details.members.iter().all(|m| !m.can_remove));
    alice
        .until("joined", |s| s.details.members.iter().any(|m| m.user_id == id && !m.invited && m.can_remove));
    alice.act(Action::RemoveMember { room_id: room.clone(), user_id: id.into() });
    alice.until("removed", |s| s.details.members.len() == 1);
    bob.until("left after removal", |s| {
        s.active_room.as_ref() != Some(&room) && !s.rooms.iter().any(|r| r.id == room)
    });

    alice.act(Action::StartDm(id.into()));
    let snap = alice.until("encrypted DM", |s| s.active_room_info().is_some_and(|r| r.is_dm && r.encrypted));
    let dm = snap.active_room.unwrap();
    bob.until("DM invite", |s| s.invites.iter().any(|i| i.room_id == dm));
    bob.act(Action::AcceptInvite(dm.clone()));
    bob.until("DM joined", |s| s.active_room.as_ref() == Some(&dm) && s.details.members.len() == 2);
    alice.act(Action::SelectRoom(room.clone()));
    alice.until("back in room", |s| s.active_room.as_ref() == Some(&room) && s.details.topic == "Friday");
    alice.act(Action::StartDm(id.into()));
    alice.until("same DM", |s| s.active_room.as_ref() == Some(&dm));
    alice.act(Action::LeaveRoom(dm.clone()));
    alice
        .until("neighbour", |s| s.active_room.as_ref() == Some(&room) && !s.rooms.iter().any(|r| r.id == dm));
    bob.sign_out();
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn pins_reach_other_members_even_outside_the_main_timeline() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    let name = format!("pins-{}", std::process::id());
    alice.act(Action::CreateRoom { name: name.clone(), encrypted: true, space_id: None });
    let snap = alice.until("pin permission", |s| {
        s.active_room_info().is_some_and(|r| r.name == name) && s.details.can_pin
    });
    let room_id = snap.active_room.unwrap();
    alice.act(Action::InviteUser { room_id: room_id.clone(), user_id: "@bob:localhost".into() });
    bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room_id));
    bob.act(Action::AcceptInvite(room_id.clone()));
    let snap =
        bob.until("joined", |s| s.active_room.as_ref() == Some(&room_id) && s.details.members.len() == 2);
    assert!(!snap.details.can_pin);
    bob.act(Action::SendMessage { room_id: room_id.clone(), body: "release".into(), thread_root: None });
    let snap = alice.until("root", |s| find(s, "release").is_some());
    let root = find(&snap, "release").unwrap().id.clone();
    alice.act(Action::OpenThread(Some(root.clone())));
    alice.act(Action::SendMessage {
        room_id: room_id.clone(),
        body: "ship Friday".into(),
        thread_root: Some(root.clone()),
    });
    let snap = alice.until("thread reply", |s| find(s, "ship Friday").is_some_and(Message::acknowledged));
    let reply = find(&snap, "ship Friday").unwrap().id.clone();
    let pin = |id: &str, pinned| Action::PinMessage { room_id: room_id.clone(), event_id: id.into(), pinned };
    alice.act(pin(&root, true));
    alice.act(pin(&reply, true));
    bob.until("both pins, including the hidden reply", |s| {
        s.is_pinned(&room_id, &root)
            && s.is_pinned(&room_id, &reply)
            && s.pin_previews.iter().any(|m| {
                m.id == reply
                    && m.body == "ship Friday"
                    && m.sender_name.starts_with("alice")
                    && m.timestamp_ms.is_some()
            })
    });
    alice.act(pin(&reply, false));
    bob.until("only root remains", |s| s.details.pins.as_ref() == [root.as_str()]);
    bob.sign_out();
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn typing_and_read_receipts_round_trip() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    let name = format!("presence-{}", std::process::id());
    alice.act(Action::CreateRoom { name: name.clone(), encrypted: true, space_id: None });
    let snap = alice.until("room created", |s| s.active_room_info().is_some_and(|r| r.name == name));
    let room_id = snap.active_room.unwrap();
    alice.act(Action::InviteUser { room_id: room_id.clone(), user_id: "@bob:localhost".into() });
    bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room_id));
    bob.act(Action::AcceptInvite(room_id.clone()));
    bob.until("joined", |s| s.active_room.as_ref() == Some(&room_id));

    bob.act(Action::SendMessage {
        room_id: room_id.clone(),
        body: "are you there?".into(),
        thread_root: None,
    });
    alice.until("message", |s| find(s, "are you there?").is_some());
    alice.until("unread before receipt", |s| s.active_room_info().is_some_and(|r| r.unread > 0));

    // Alice types; Bob sees her name, then sees her stop.
    alice.act(Action::SetTyping { room_id: room_id.clone(), typing: true });
    let snap = bob.until("alice typing", |s| {
        s.typing.get(&room_id).is_some_and(|p| p.iter().any(|u| u.user_id == "@alice:localhost"))
    });
    let typer = &snap.typing.get(&room_id).unwrap()[0];
    assert!(!typer.name.is_empty());
    alice.act(Action::SetTyping { room_id: room_id.clone(), typing: false });
    bob.until("typing stopped", |s| s.typing.get(&room_id).is_none_or(Vec::is_empty));

    // A public read receipt clears Alice's unread count and shows on Bob's message.
    alice.act(Action::MarkRead { room_id: room_id.clone(), private: false });
    alice.until("unread cleared", |s| s.active_room_info().is_some_and(|r| r.unread == 0));
    bob.until("alice read", |s| {
        find(s, "are you there?").is_some_and(|m| m.read_by.iter().any(|p| p.user_id == "@alice:localhost"))
    });

    // A private receipt still clears Alice's unread count but stays off Bob's screen.
    bob.act(Action::SendMessage {
        room_id: room_id.clone(),
        body: "private check".into(),
        thread_root: None,
    });
    alice.until("second message", |s| find(s, "private check").is_some());
    alice.until("unread before private receipt", |s| s.active_room_info().is_some_and(|r| r.unread > 0));
    alice.act(Action::MarkRead { room_id: room_id.clone(), private: true });
    alice.until("unread cleared privately", |s| s.active_room_info().is_some_and(|r| r.unread == 0));
    std::thread::sleep(Duration::from_millis(1200));
    let snap = bob.backend.snapshot();
    let private = find(&snap, "private check").expect("bob still has his message");
    assert!(
        private.read_by.iter().all(|p| p.user_id != "@alice:localhost"),
        "a private receipt stays private: {:?}",
        private.read_by
    );

    bob.sign_out();
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn a_mention_pings_the_mentioned_user() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    let name = format!("mentions-{}", std::process::id());
    alice.act(Action::CreateRoom { name: name.clone(), encrypted: true, space_id: None });
    let snap = alice.until("room", |s| s.active_room_info().is_some_and(|r| r.name == name));
    let room_id = snap.active_room.unwrap();
    alice.act(Action::InviteUser { room_id: room_id.clone(), user_id: "@bob:localhost".into() });
    bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room_id));
    bob.act(Action::AcceptInvite(room_id.clone()));
    let snap =
        bob.until("joined", |s| s.active_room.as_ref() == Some(&room_id) && s.details.members.len() == 2);
    assert!(!snap.details.can_mention_room, "a plain member can't notify the room");
    bob.act(Action::SendMessage { room_id: room_id.clone(), body: "ready".into(), thread_root: None });
    let snap = alice.until("ready", |s| find(s, "ready").is_some());
    assert!(snap.details.can_mention_room, "the creator can");

    // Bob looks elsewhere, so the mention waits for him as an unread one.
    bob.act(Action::CreateRoom { name: format!("{name}-other"), encrypted: false, space_id: None });
    bob.until("moved away", |s| s.active_room.as_ref().is_some_and(|r| *r != room_id));
    let body = format!("{} look", rixmat_sdk::mentions::link("@bob", "@bob:localhost"));
    alice.act(Action::SendMessage { room_id: room_id.clone(), body: body.clone(), thread_root: None });
    alice.until("own message stays plain", |s| find(s, &body).is_some_and(|m| !m.highlighted));
    bob.until("unread mention", |s| s.rooms.iter().any(|r| r.id == room_id && r.mentions == 1));
    bob.act(Action::SelectRoom(room_id.clone()));
    let snap = bob.until("mention highlighted", |s| find(s, &body).is_some_and(|m| m.highlighted));
    let raw = find(&snap, &body).unwrap().raw_json.clone().expect("raw JSON with the inspector on");
    assert!(raw.contains("\"m.mentions\"") && raw.contains("\"@bob:localhost\""), "{raw}");
    assert!(raw.contains("\"body\": \"@bob look\""), "{raw}");
    assert!(raw.contains("<a href=\\\"https://matrix.to/#/@bob:localhost\\\">@bob</a> look"), "{raw}");

    // A reply keeps the mention too.
    let event = find(&snap, &body).unwrap().id.clone();
    let answer = format!("{} yes", rixmat_sdk::mentions::link("@alice", "@alice:localhost"));
    bob.act(Action::Reply {
        room_id: room_id.clone(),
        body: answer.clone(),
        thread_root: None,
        in_reply_to: event,
    });
    alice.until("reply mentions alice", |s| find(s, &answer).is_some_and(|m| m.highlighted));
    alice.sign_out();
    bob.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with user alice, and internet for the server"]
fn the_homeserver_previews_links() {
    let alice = User::sign_in("alice");
    let ask = |url: &str| loop {
        match alice.backend.link_preview(url) {
            Preview::Loading => {
                let _ = alice.rx.recv_timeout(Duration::from_secs(30));
            }
            other => return other,
        }
    };
    let Preview::Ready(video) = ask("https://www.youtube.com/watch?v=jNQXAC9IVRw") else {
        panic!("no preview; does the server allow previews and reach the internet?");
    };
    assert_eq!(video.title.as_deref(), Some("Me at the zoo"));
    let thumb = video.image.expect("the server stores the thumbnail");
    let bytes = loop {
        match alice.backend.media(&thumb) {
            Media::Loading => {
                let _ = alice.rx.recv_timeout(Duration::from_secs(30));
            }
            Media::Ready(bytes) => break bytes,
            Media::Failed(e) => panic!("{e}"),
        }
    };
    assert!(bytes.len() > 1000);
    assert_eq!(ask("https://invalid.invalid/"), Preview::Unavailable, "a failure is just no card");
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with user alice"]
fn notification_mode_favourite_and_low_priority_round_trip() {
    let mut alice = User::sign_in("alice");
    let name = format!("prefs-{}", std::process::id());
    alice.act(Action::CreateRoom { name: name.clone(), encrypted: false, space_id: None });
    let snap = alice.until("room created", |s| s.active_room_info().is_some_and(|r| r.name == name));
    let room = snap.active_room.unwrap();

    alice.act(Action::SetRoomNotification {
        room_id: room.clone(),
        mode: rixmat_sdk::NotificationMode::Muted,
    });
    alice.until("muted", |s| {
        s.rooms.iter().any(|r| r.id == room && r.notification_mode == rixmat_sdk::NotificationMode::Muted)
    });
    alice.act(Action::SetRoomNotification {
        room_id: room.clone(),
        mode: rixmat_sdk::NotificationMode::Mentions,
    });
    alice.until("mentions only", |s| {
        s.rooms.iter().any(|r| r.id == room && r.notification_mode == rixmat_sdk::NotificationMode::Mentions)
    });
    alice.act(Action::SetRoomNotification { room_id: room.clone(), mode: rixmat_sdk::NotificationMode::All });
    alice.until("all messages", |s| {
        s.rooms.iter().any(|r| r.id == room && r.notification_mode == rixmat_sdk::NotificationMode::All)
    });

    alice.act(Action::SetRoomFavourite { room_id: room.clone(), favourite: true });
    alice.until("favourite", |s| s.rooms.iter().any(|r| r.id == room && r.favourite));
    alice.act(Action::SetRoomLowPriority { room_id: room.clone(), low_priority: true });
    alice.until("low priority", |s| s.rooms.iter().any(|r| r.id == room && r.low_priority && !r.favourite));
    alice.act(Action::SetRoomFavourite { room_id: room.clone(), favourite: true });
    alice
        .until("favourite again", |s| s.rooms.iter().any(|r| r.id == room && r.favourite && !r.low_priority));
    alice.act(Action::SetRoomFavourite { room_id: room.clone(), favourite: false });
    alice.until("not favourite", |s| s.rooms.iter().any(|r| r.id == room && !r.favourite));
    alice.act(Action::SetRoomLowPriority { room_id: room.clone(), low_priority: false });
    alice.until("not low priority", |s| {
        s.rooms.iter().any(|r| r.id == room && !r.low_priority && !r.favourite)
    });
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn an_emote_arrives_as_an_emote() {
    let mut alice = User::sign_in("alice");
    let mut bob = User::sign_in("bob");
    let name = format!("emote-{}", std::process::id());
    alice.act(Action::CreateRoom { name: name.clone(), encrypted: true, space_id: None });
    let snap = alice.until("room", |s| s.active_room_info().is_some_and(|r| r.name == name));
    let room_id = snap.active_room.unwrap();
    alice.act(Action::InviteUser { room_id: room_id.clone(), user_id: "@bob:localhost".into() });
    bob.until("invite", |s| s.invites.iter().any(|i| i.room_id == room_id));
    bob.act(Action::AcceptInvite(room_id.clone()));
    bob.until("joined", |s| s.active_room.as_ref() == Some(&room_id) && s.details.members.len() == 2);
    bob.act(Action::SendMessage { room_id: room_id.clone(), body: "ready".into(), thread_root: None });
    let snap = alice.until("ready", |s| find(s, "ready").is_some());
    let ready = find(&snap, "ready").unwrap().id.clone();

    alice.act(Action::SendEmote {
        room_id: room_id.clone(),
        body: "waves".into(),
        thread_root: None,
        in_reply_to: None,
    });
    let snap = bob.until("emote", |s| find(s, "waves").is_some_and(|m| m.kind == MessageKind::Emote));
    let raw = find(&snap, "waves").unwrap().raw_json.clone().expect("raw JSON with the inspector on");
    assert!(raw.contains("\"msgtype\": \"m.emote\""), "{raw}");

    alice.act(Action::SendEmote {
        room_id: room_id.clone(),
        body: "nods".into(),
        thread_root: None,
        in_reply_to: Some(ready.clone()),
    });
    bob.until("emote reply", |s| {
        find(s, "nods").is_some_and(|m| {
            m.kind == MessageKind::Emote && m.reply_to.as_ref().is_some_and(|r| r.event_id == ready)
        })
    });
    alice.sign_out();
    bob.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn an_invite_never_loads_members() {
    use matrix_sdk::ruma::{
        api::client::room::create_room::v3::Request,
        events::{
            InitialStateEvent,
            room::history_visibility::{HistoryVisibility, RoomHistoryVisibilityEventContent},
        },
        user_id,
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut alice = User::sign_in("alice");
    // A world-readable room is one the SDK would ask the members of while only invited.
    let room = runtime.block_on(async {
        let bob = matrix_sdk::Client::builder().homeserver_url(server()).build().await.unwrap();
        bob.matrix_auth().login_username("bob", "secret123").send().await.unwrap();
        let mut request = Request::new();
        request.invite = vec![user_id!("@alice:localhost").to_owned()];
        request.initial_state = vec![
            InitialStateEvent::with_empty_state_key(RoomHistoryVisibilityEventContent::new(
                HistoryVisibility::WorldReadable,
            ))
            .to_raw_any(),
        ];
        bob.create_room(request).await.unwrap().room_id().to_string()
    });
    alice.until("invite", |s| s.invites.iter().any(|i| i.room_id == room));
    // As a click on the invite's notification would.
    alice.act(Action::SelectRoom(room.clone()));
    alice.until("invite open", |s| s.active_room.as_ref() == Some(&room));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(alice.backend.snapshot().last_error, None);
    alice.act(Action::DeclineInvite(room.clone()));
    alice.until("declined", |s| !s.invites.iter().any(|i| i.room_id == room));
    alice.sign_out();
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with users alice and bob"]
fn find_a_public_room_in_the_directory_and_join_it_by_alias() {
    let name = format!("lobby{}", std::process::id());
    let alias = format!("#{name}:localhost");
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        use matrix_sdk::ruma::api::client::room::{
            Visibility, create_room::v3::Request, create_room::v3::RoomPreset,
        };
        let bob = matrix_sdk::Client::builder().homeserver_url(server()).build().await.unwrap();
        bob.matrix_auth().login_username("bob", "secret123").send().await.unwrap();
        let mut request = Request::new();
        request.name = Some(format!("Lobby {name}"));
        request.room_alias_name = Some(name.clone());
        request.preset = Some(RoomPreset::PublicChat);
        request.visibility = Visibility::Public;
        bob.create_room(request).await.unwrap();
        bob.logout().await.unwrap();
    });

    let mut alice = User::sign_in("alice");
    let query = DirectoryQuery { server: String::new(), filter: name.clone(), pages: 1 };
    let deadline = Instant::now() + Duration::from_secs(30);
    let found = loop {
        let directory = alice.backend.public_rooms(&query);
        assert_eq!(directory.error, None);
        if let Some(room) = directory.rooms.into_iter().find(|r| r.alias.as_deref() == Some(alias.as_str())) {
            break room;
        }
        assert!(Instant::now() < deadline, "{alias} never showed in the directory");
        let _ = alice.rx.recv_timeout(Duration::from_millis(500));
    };
    assert_eq!(found.name, format!("Lobby {name}"));
    assert_eq!(found.members, 1);

    alice.act(Action::JoinRoom(RoomAddress::parse(&alias).unwrap()));
    alice.until("joined and open", |s| s.active_room.as_ref() == Some(&found.id));
    alice.act(Action::JoinRoom(RoomAddress::parse("#nowhere:localhost").unwrap()));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(error) = alice.backend.snapshot().last_error {
            assert_eq!(error, "No room found at #nowhere:localhost");
            break;
        }
        assert!(Instant::now() < deadline, "no error for a missing alias");
        let _ = alice.rx.recv_timeout(Duration::from_millis(500));
    }
    alice.act(Action::DismissError);
    while alice.backend.snapshot().last_error.is_some() {
        let _ = alice.rx.recv_timeout(Duration::from_millis(500));
    }
    alice.sign_out();
}

fn rss_mb() -> f64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: f64 = statm.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0.0);
    pages * 4096.0 / 1048576.0
}

/// Prints RSS while switching rooms and opening threads; a leak climbs in a straight line.
/// `VISITS=n` sets the rounds, `MODE=room` or `MODE=thread` isolates one kind of visit.
#[test]
#[ignore = "needs scripts/dev-server.sh running with user alice; measures, run with --nocapture"]
fn memory_stays_flat_across_room_and_thread_visits() {
    let mut alice = User::sign_in("alice");
    let mut rooms = Vec::new();
    for r in 0..4 {
        let name = format!("mem-{}-{r}", std::process::id());
        alice.act(Action::CreateRoom { name: name.clone(), encrypted: r % 2 == 0, space_id: None });
        let room_id = alice
            .until("room created", |s| s.active_room_info().is_some_and(|i| i.name == name))
            .active_room
            .unwrap();
        for i in 0..40 {
            alice.act(Action::SendMessage { room_id: room_id.clone(), body: format!("{name} message {i}"), thread_root: None });
        }
        let last = format!("{name} message 39");
        let snap = alice.until("sent", |s| find(s, &last).is_some());
        let root = find(&snap, &last).unwrap().id.clone();
        for i in 0..10 {
            alice.act(Action::SendMessage { room_id: room_id.clone(), body: format!("{name} reply {i}"), thread_root: Some(root.clone()) });
        }
        alice.act(Action::OpenThread(Some(root.clone())));
        let last = format!("{name} reply 9");
        alice.until("replies", |s| s.thread_messages().iter().any(|m| m.body == last && m.id.starts_with('$')));
        rooms.push((room_id, root, last));
    }
    let visits = std::env::var("VISITS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let start = rss_mb();
    let t0 = Instant::now();
    for v in 1..=visits {
        let mode = std::env::var("MODE").unwrap_or_default();
        for (room_id, root, last) in &rooms {
            if mode == "thread" {
                alice.act(Action::SelectRoom(rooms[0].0.clone()));
                alice.until("room", |s| s.active_room.as_ref() == Some(&rooms[0].0));
                let (_, root, last) = &rooms[0];
                alice.act(Action::OpenThread(Some(root.clone())));
                alice.until("thread", |s| s.thread_messages().iter().any(|m| &m.body == last));
                alice.act(Action::OpenThread(None));
                alice.until("closed", |s| s.active_thread.is_none());
                continue;
            }
            alice.act(Action::SelectRoom(room_id.clone()));
            alice.until("room", |s| s.active_room.as_ref() == Some(room_id) && s.messages.iter().any(|m| &m.id == root));
            if mode == "room" {
                continue;
            }
            alice.act(Action::OpenThread(Some(root.clone())));
            alice.until("thread", |s| s.thread_messages().iter().any(|m| &m.body == last));
            alice.act(Action::OpenThread(None));
            alice.until("closed", |s| s.active_thread.is_none());
        }
        if v % 25 == 0 {
            let rss = rss_mb();
            println!("visit {v:4}: RSS {rss:.1} MB (+{:.1}) {:.0}s", rss - start, t0.elapsed().as_secs_f64());
        }
    }
    alice.sign_out();
}
