use super::widgets::{field, pill_btn};
use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::{popout, theme::Colors};
use rune::tok::type_;
use rune::{El, Tx, row, spacer, text};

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
    let left = left.child(text(title).font(type_::TITLE).color(t.text).shrink().truncate());
    let mut header = row().key("room-header").w_full().h(46.0).px(16.0).gap(8.0).center_y().child(left);
    // An open invite field needs the room more than the label does.
    if room.is_some_and(|r| r.encrypted) && !s.inviting {
        header = header.child(text("Encrypted").font(type_::LABEL).color(t.text_secondary));
    }
    header = header.child(spacer());
    if let Some(room) = room {
        let room_id = room.id.clone();
        let invite = if s.inviting {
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
            pill_btn("invite-open", "Invite", false, t).help("Invite someone to this room").on_press(
                |s: &mut AppState, tx: &mut Tx| {
                    s.inviting = true;
                    tx.focus("invite-input", false);
                },
            )
        };
        header = header.child(invite).child(
            pill_btn("popout-room", "Pop out", false, t).help("Open this room in its own window").on_press(
                move |s: &mut AppState, tx: &mut rune::Tx| {
                    s.pop_out(popout::Target::Room(room_id.clone()), tx)
                },
            ),
        );
    }
    header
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
