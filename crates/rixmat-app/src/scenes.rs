use crate::gif_picker::Composer;
use crate::state::AppState;
use crate::{reactions, settings, theme};
use rixmat_sdk::{Action, AuthState};

/// A `--scene` name and how it sets the app up.
type Scene = (&'static str, fn(&mut AppState));

pub(crate) const SCENES: &[Scene] = &[
    ("settings", AppState::open_settings),
    ("appearance", |s| {
        if let Ok(doc) = theme::import("background = '#11141a'\nforeground = '#e8ebf2'\naccent = '#ff9e64'") {
            s.custom_themes.push(doc.clone());
            s.theme = doc;
        }
        s.open_appearance(true);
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
    ("paper", |s| s.theme = theme::preset("Paper Light").unwrap_or_default()),
    ("sas", |s| {
        s.open_settings();
        s.dispatch(Action::StartEmojiVerify);
    }),
    ("room", |s| s.dispatch(Action::OpenThread(None))),
    ("rooms", |s| s.nav_open = true),
    ("feed", |s| feed_scene(s, false)),
    ("feed-paper", |s| feed_scene(s, true)),
    ("invite", |s| {
        s.dispatch(Action::OpenThread(None));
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
    ("debug", |s| {
        s.toggle_debug();
        s.dispatch(Action::OpenThread(None));
        s.inspected = Some("m2".into());
        s.creating = true;
        s.dispatch(Action::DismissError);
        s.snap.last_error = Some("Cannot invite @bob:localhost: User not found".into());
    }),
    ("signin", |s| s.dispatch(Action::SignOut)),
    ("signin-password", |s| {
        s.dispatch(Action::SignOut);
        s.signin.use_password = true;
        s.signin.homeserver.replace_text("http://127.0.0.1:6167");
        s.snap.auth = AuthState::Failed("Password sign-in failed: Invalid username or password".into());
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

/// The room with its thread closed, hovering a message drawn under an earlier one's header.
fn feed_scene(s: &mut AppState, paper: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.dispatch(Action::OpenThread(None));
    rune::scene_hover("msg-m6");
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

fn files(s: &mut AppState) {
    s.dispatch(Action::OpenThread(None));
    let Some(room) = s.snap.active_room.clone() else { return };
    s.stage_bytes(&room, "notes.txt", b"One last thing before Friday.".to_vec());
    s.send_main();
    s.stage_bytes(&room, "ship-it.gif", rixmat_sdk::FAKE_GIF.to_vec());
    s.stage_bytes(&room, "release-plan.pdf", vec![0; 32000]);
    s.draft.replace_text("Friday’s release");
}
