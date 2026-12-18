use crate::gif_picker::Composer;
use crate::mentions::Field;
use crate::state::AppState;
use crate::view::sidebar::NewKind;
use crate::{reactions, reply_edit, settings, theme};
use rixmat_sdk::{Action, AuthState, Person, mentions};

/// A `--scene` name and how it sets the app up.
type Scene = (&'static str, fn(&mut AppState));

pub(crate) const SCENES: &[Scene] = &[
    ("controls", |s| controls_scene(s, false)),
    ("controls-paper", |s| controls_scene(s, true)),
    ("settings", AppState::open_settings),
    ("settings-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.open_settings();
    }),
    ("appearance", |s| {
        if let Ok(doc) = theme::import("background = '#11141a'\nforeground = '#e8ebf2'\naccent = '#ff9e64'") {
            s.custom_themes.push(doc.clone());
            s.theme = doc;
        }
        s.open_appearance(true);
    }),
    ("appearance-new", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.open_appearance(false);
        s.new_theme();
    }),
    ("appearance-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.open_appearance(false);
    }),
    ("compact", |s| {
        s.dispatch(Action::OpenThread(None));
        s.text_size = 16;
        s.density = theme::Density::Compact;
    }),
    ("advanced", |s| s.settings = Some(settings::Section::Advanced)),
    ("palette", |s| {
        s.palette.open = true;
        s.palette.query.replace_text("a");
        s.palette.selected = 1;
    }),
    ("palette-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.palette.open = true;
        s.palette.query.replace_text("a");
        s.palette.selected = 1;
    }),
    ("paper", |s| s.theme = theme::preset("Paper Light").unwrap_or_default()),
    ("sas", |s| {
        s.open_settings();
        s.dispatch(Action::StartEmojiVerify);
    }),
    ("room", |s| s.dispatch(Action::OpenThread(None))),
    ("rooms", |s| s.nav_open = true),
    ("switcher", |s| {
        s.dispatch(Action::OpenThread(None));
        s.switcher_open = true;
    }),
    ("switcher-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.dispatch(Action::OpenThread(None));
        s.switcher_open = true;
    }),
    ("pins", AppState::toggle_pins),
    ("pins-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.toggle_pins();
    }),
    ("profile", profile),
    ("profile-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        profile(s);
    }),
    ("members", AppState::open_members),
    ("members-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.open_members();
    }),
    ("join", |s| new_scene(s, NewKind::Join, false)),
    ("join-paper", |s| new_scene(s, NewKind::Join, true)),
    ("new-room", |s| new_scene(s, NewKind::Room, false)),
    ("new-room-paper", |s| new_scene(s, NewKind::Room, true)),
    ("new-space", |s| new_scene(s, NewKind::Space, false)),
    ("new-space-paper", |s| new_scene(s, NewKind::Space, true)),
    ("new-dm", |s| new_scene(s, NewKind::Message, false)),
    ("new-dm-paper", |s| new_scene(s, NewKind::Message, true)),
    ("room-prefs", room_prefs_scene),
    ("room-prefs-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        room_prefs_scene(s);
    }),
    ("feed", |s| feed_scene(s, false)),
    ("feed-paper", |s| feed_scene(s, true)),
    ("code", |s| code_scene(s, false)),
    ("code-paper", |s| code_scene(s, true)),
    ("typing", |s| typing_scene(s, false)),
    ("typing-paper", |s| typing_scene(s, true)),
    ("shortcodes", |s| shortcode_scene(s, false)),
    ("shortcodes-paper", |s| shortcode_scene(s, true)),
    ("invite", |s| {
        s.open_members();
        s.inviting = true;
        s.invite.replace_text("@bob:localhost");
    }),
    ("gif", |s| {
        // The picker belongs to the room's composer, which an open thread covers in a narrow window.
        s.dispatch(Action::OpenThread(None));
        s.draft.replace_text("/gif party");
        s.gif_draft_changed(Composer::Main);
        s.gifs.select(5);
    }),
    ("mentions", |s| mention_scene(s, false)),
    ("mentions-paper", |s| mention_scene(s, true)),
    ("viewer", viewer),
    ("viewer-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        viewer(s);
    }),
    ("links", |s| links_scene(s, false)),
    ("links-paper", |s| links_scene(s, true)),
    ("media", |s| s.open_room("r-design".into())),
    ("media-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.open_room("r-design".into());
    }),
    ("files", files),
    ("files-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        files(s);
    }),
    ("actions", |s| reaction_scene(s, false, false)),
    ("actions-paper", |s| reaction_scene(s, true, false)),
    ("emoji", |s| reaction_scene(s, false, true)),
    ("emoji-paper", |s| reaction_scene(s, true, true)),
    ("draft", |s| {
        s.dispatch(Action::OpenThread(None));
        if let Some(room_id) = s.snap.active_room.clone() {
            let body = "Sent on two lines:\nthe break survives.".into();
            s.dispatch(Action::SendMessage { room_id, body, thread_root: None });
        }
        s.draft.replace_text("Four lines to check the composer:\nit grows with each one\nand the Send button\nstays level with the last.");
    }),
    ("reply", |s| respond_scene(s, false)),
    ("reply-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        respond_scene(s, false);
    }),
    ("edit", |s| respond_scene(s, true)),
    ("edit-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        respond_scene(s, true);
    }),
    ("debug", |s| {
        s.toggle_debug();
        s.dispatch(Action::OpenThread(None));
        s.inspected = Some("m2".into());
        s.creating = true;
        s.dispatch(Action::DismissError);
        s.snap.last_error = Some("Cannot invite @bob:localhost: User not found".into());
    }),
    ("signin", |s| s.dispatch(Action::SignOut)),
    ("signin-paper", |s| {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
        s.dispatch(Action::SignOut);
    }),
    ("signin-password", |s| {
        s.dispatch(Action::SignOut);
        s.signin.use_password = true;
        s.signin.homeserver.replace_text("http://127.0.0.1:6167");
        s.snap.auth = AuthState::Failed("Password sign-in failed: Invalid username or password".into());
    }),
    ("signin-password-only", |s| {
        s.dispatch(Action::SignOut);
        s.signin.use_password = true;
        s.signin.homeserver.replace_text("example.org");
        s.snap.auth = AuthState::PasswordOnly(
            "This server doesn't offer browser sign-in. Sign in with your password.".into(),
        );
    }),
    ("signin-keyring", |s| {
        s.dispatch(Action::SignOut);
        s.snap.auth = AuthState::Notice(
            "Sessions can't be saved because no system keyring is running. Start GNOME Keyring or KWallet, or set RIXMAT_INSECURE_SESSION_FILE=1 to keep the session in a plain file.".into(),
        );
    }),
    ("signing-in", |s| {
        s.dispatch(Action::SignOut);
        s.snap.auth = AuthState::SigningIn {
            auth_url: "https://account.matrix.org/authorize?response_type=code&client_id=01JRIXMAT&redirect_uri=http%3A%2F%2F127.0.0.1%3A41234%2Fcallback&state=abc123".into(),
        };
    }),
];

fn profile(s: &mut AppState) {
    s.dispatch(Action::OpenThread(None));
    s.profile =
        s.snap.messages.iter().find(|m| m.id == "m8").map(|m| crate::profile::Card::sender(m, false, None));
}

/// A favourite room with its details and notification controls open, beside the grouped room list.
fn room_prefs_scene(s: &mut AppState) {
    s.dispatch(Action::SelectRoom("r-design".into()));
    s.open_members();
}

/// The room with two people typing above the composer and read receipts under the messages.
fn typing_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.dispatch(Action::OpenThread(None));
    let Some(room) = s.snap.active_room.clone() else { return };
    if let Some(msg) = s.snap.messages.iter_mut().rev().find(|m| m.room_id == room && m.thread_root.is_none())
    {
        msg.read_by = vec![
            Person {
                user_id: "@maya:matrix.org".into(),
                name: "Maya".into(),
                avatar: Some("mxc://fake/avatar-maya".into()),
            },
            Person { user_id: "@kumbel:matrix.org".into(), name: "Kumbel Nilsen".into(), avatar: None },
            Person { user_id: "@jo:matrix.org".into(), name: "Jo".into(), avatar: None },
            Person { user_id: "@sam:matrix.org".into(), name: "Sam".into(), avatar: None },
        ];
    }
    s.snap.typing.insert(
        room,
        vec![
            Person {
                user_id: "@maya:matrix.org".into(),
                name: "Maya".into(),
                avatar: Some("mxc://fake/avatar-maya".into()),
            },
            Person { user_id: "@alex:matrix.org".into(), name: "Alex Rivera".into(), avatar: None },
        ],
    );
}

/// The room with its thread closed, hovering a message drawn under an earlier one's header.
fn feed_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.dispatch(Action::OpenThread(None));
    rune::scene_hover("msg-m6");
}

/// A reply with its quote, an edited and a deleted message, then a reply waiting in the
/// composer, or with `editing`, a message open for editing and another asking to be deleted.
fn respond_scene(s: &mut AppState, editing: bool) {
    s.dispatch(Action::OpenThread(None));
    let room_id = "r-general".to_owned();
    let surface = reply_edit::room_surface(&room_id);
    let send = |s: &mut AppState, body: &str| {
        s.dispatch(Action::SendMessage { room_id: room_id.clone(), body: body.into(), thread_root: None });
        s.snap.messages.last().map(|m| m.id.clone()).unwrap_or_default()
    };
    let wrong = send(s, "wrong room, sorry");
    s.dispatch(Action::Redact { room_id: room_id.clone(), event_id: wrong });
    s.begin_reply(&surface, "m1");
    let body = crate::shortcodes::Body::Text("Even with five hundred, it stays snappy.".into());
    s.send_from(&surface, room_id.clone(), body, None);
    let typo = send(s, "Pop out works for thraeds too");
    s.dispatch(Action::Edit {
        room_id: room_id.clone(),
        event_id: typo.clone(),
        body: "Pop out works for threads too.".into(),
    });
    if editing {
        let last = send(s, "Shiping it tonight");
        s.begin_delete(&surface, &typo);
        s.begin_edit(&surface, &last);
    } else {
        s.begin_reply(&surface, "m5");
    }
}

fn reaction_scene(s: &mut AppState, paper: bool, picker: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.react("m2".into(), "❤️");
    // Narrow windows show an open thread in the room's place.
    s.dispatch(Action::OpenThread(None));
    // The newest message, the one a narrow window still shows.
    let Some(id) = s.snap.timeline_messages().last().map(|m| m.id.clone()) else { return };
    if picker {
        s.emoji = Some(reactions::Picker::new(&id, None, &format!("add-reaction-{id}")));
    } else {
        rune::scene_hover(format!("msg-{id}"));
    }
}

/// A sent mention of someone else under one of the user, and the popover over a draft that
/// already holds a pill.
fn mention_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.dispatch(Action::OpenThread(None));
    if let Some(room_id) = s.snap.active_room.clone() {
        let body =
            format!("Signed, {} has the notes.", mentions::link("@Kumbel Nilsen", "@kumbel:matrix.org"));
        s.dispatch(Action::SendMessage { room_id, body, thread_root: None });
    }
    s.draft.insert_pill("@maya:matrix.org", "@Maya");
    s.draft.insert(" and @a");
    s.mention_draft_changed(Field::Main);
}

/// A sent `/me` and `/shrug` under the emoji popover for `:pa`, or, on paper, the command list.
fn shortcode_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.dispatch(Action::OpenThread(None));
    for line in ["/me is making tea", "/shrug no idea"] {
        s.draft.replace_text(line);
        s.send_main();
    }
    s.draft.replace_text(if paper { "/" } else { "that went well :pa" });
    s.mention_draft_changed(Field::Main);
}

fn viewer(s: &mut AppState) {
    s.dispatch(Action::OpenThread(None));
    s.open_image(None, "m5");
}

/// Fenced code blocks across Rust, diff, and plain text.
fn code_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.dispatch(Action::OpenThread(None));
    let Some(room_id) = s.snap.active_room.clone() else { return };
    let body = concat!(
        "Here is the small fix:\n\n",
        "```rust\n",
        "// Keep plain fences uncoloured\n",
        "fn greet(name: &str) -> String {\n",
        "    let count = 3;\n",
        "    format!(\"hi {name} x{count}\")\n",
        "}\n",
        "```\n\n",
        "```diff\n",
        "-features = [\"markdown\"]\n",
        "+features = [\"markdown\", \"syntax\"]\n",
        "```\n\n",
        "```\n",
        "plain output without a tag\n",
        "```",
    );
    s.dispatch(Action::SendMessage { room_id, body: body.into(), thread_root: None });
}

/// #scratch, unencrypted, with a YouTube card and an article card, the first one hovered.
fn links_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.open_room("r-notes".into());
    rune::scene_hover("link-n1");
}

fn files(s: &mut AppState) {
    s.dispatch(Action::OpenThread(None));
    let Some(room) = s.snap.active_room.clone() else { return };
    s.stage_bytes(&room, "notes.txt", b"One last thing before Friday.".to_vec());
    s.send_main();
    s.stage_bytes(&room, "ship-it.gif", rixmat_sdk::FAKE_GIF.to_vec());
    s.stage_bytes(&room, "release-plan.pdf", vec![0; 32000]);
    s.draft.replace_text("Friday’s release");
}

/// The sidebar's "+" form on one of its choices; the room list shows even in a narrow window.
fn new_scene(s: &mut AppState, kind: NewKind, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.dispatch(Action::OpenThread(None));
    s.creating = true;
    s.new_kind = kind;
    s.nav_open = true;
}

/// Every control in every state; one real hover sits beside its painted twin.
fn controls_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.controls_sheet = true;
    rune::scene_hover("sheet-ghost-hover");
}
