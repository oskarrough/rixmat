use super::widgets::{field, pill_btn};
use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::{popout, theme::Colors};
use rune::{Cursor, El, Tx, col, icon, row, spacer, text};
use rune_kit::glyphs;

pub(super) fn room_header(s: &AppState, title: String, t: Colors) -> El {
    let room = s.snap.active_room_info();
    let mut left = row().gap(8.0).center_y().shrink().min_w(0.0);
    if let Some(room) = room {
        left = left.child(avatar::avatar(
            s,
            &room.id,
            &room.name,
            room.avatar_url.as_deref(),
            28.0,
            if room.is_dm { Shape::Person } else { Shape::Room },
            t,
        ));
    }
    let mut name = row().w_full().gap(6.0).center_y().child(
        text(title.clone()).help_when_truncated(title).font(t.title()).color(t.text).shrink().truncate(),
    );
    if room.is_some_and(|r| r.encrypted) {
        name = name.child(
            icon(&glyphs::LOCK, t.label().size + 2.0)
                .color(t.text_secondary)
                .label("Encrypted")
                .help("Encrypted"),
        );
    }
    let mut title = col().min_w(0.0).shrink().child(name);
    let details = &s.snap.details;
    if !details.topic.is_empty() {
        title = title.child(
            text(details.topic.replace(['\r', '\n'], " "))
                .key("header-topic")
                .font(t.label())
                .color(t.text_secondary)
                .truncate()
                .cursor(Cursor::Pointer)
                .on_press(AppState::open_members),
        );
    }
    let mut header = row()
        .key("room-header")
        .w_full()
        .min_h(46.0)
        .py(4.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .child(left.child(title))
        .child(spacer());
    if let Some(room) = room {
        let room_id = room.id.clone();
        if !s.inviting || s.members.open {
            if !details.pins.is_empty() {
                let pins = format!("Pins {}", details.pins.len());
                header = header.child(
                    pill_btn("pins-open", &pins, s.pins_open, t).px(7.0).on_press(AppState::toggle_pins),
                );
            }
            let count = details.members.len();
            let label = if count == 0 { "Members".into() } else { format!("Members {count}") };
            header = header.child(pill_btn("members-open", &label, s.members.open, t).px(7.0).on_press(
                |s: &mut AppState| {
                    if s.members.open {
                        s.close_members();
                    } else {
                        s.open_members();
                    }
                },
            ));
        }
        if !s.members.open {
            header = header.child(invite(s, t));
        }
        header = header.child(
            pill_btn("popout-room", "Pop out", false, t)
                .px(7.0)
                .help("Open this room in its own window")
                .on_press(move |s: &mut AppState, tx: &mut rune::Tx| {
                    s.pop_out(popout::Target::Room(room_id.clone()), tx)
                }),
        );
    }
    header
}

pub(super) fn invite(s: &AppState, t: Colors) -> El {
    if s.inviting {
        field(&s.invite, "invite-input", "Invite", "@user:server".into(), t)
            .w(200.0)
            .min_w(120.0)
            .shrink()
            .h(28.0)
            .on_edit(|s: &mut AppState| &mut s.invite)
            .on_submit(|s: &mut AppState, _| s.invite())
            .on_escape(|s: &mut AppState, tx: &mut Tx| {
                s.close_invite();
                tx.return_focus("invite-open", false);
            })
            .on_focus_change(|s: &mut AppState, focused: bool, _: &mut Tx| {
                if !focused {
                    s.close_invite();
                }
            })
    } else {
        pill_btn("invite-open", "Invite", false, t).px(7.0).help("Invite someone to this room").on_press(
            |s: &mut AppState, tx: &mut Tx| {
                s.inviting = true;
                tx.focus("invite-input", false);
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use rune::{Key, Mods};

    #[test]
    fn invite_opens_from_the_button_and_closes_on_enter_escape_or_room_change() {
        let mut rt = app_rt();
        assert!(rt.find("invite-input").is_none());
        rt.click("invite-open");
        assert_eq!(rt.presented_focus_key(), Some("invite-input"));
        assert!(rt.find("invite-open").is_none());
        type_text(&mut rt, "@bob:localhost");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("invite-input").is_none() && rt.find("invite-open").is_some());
        assert!(rt.state.invite.text.is_empty() && !rt.state.inviting);

        rt.click("invite-open");
        type_text(&mut rt, "@half");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("invite-input").is_none());
        assert!(rt.state.invite.text.is_empty());
        assert_eq!(rt.presented_focus_key(), Some("invite-open"));

        rt.click("invite-open");
        rt.state.open_room("r-design".into());
        rt.click("settings-open");
        rt.click("settings-close");
        assert!(!rt.state.inviting && rt.find("invite-input").is_none());
    }
}
