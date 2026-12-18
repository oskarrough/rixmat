use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::theme::Colors;
use crate::view::controls::{Look, button};
use crate::view::timeline::sender_name;
use rixmat_sdk::{Action, Message, Role};
use rune::tok::radius;
use rune::{Align, Cursor, El, HasPopup, Side, Tx, col, row, text};

#[derive(Clone)]
pub(crate) struct Card {
    room: String,
    user: String,
    anchor: String,
    window: Option<String>,
}

impl Card {
    pub(crate) fn sender(m: &Message, thread: bool, window: Option<&str>) -> Self {
        let prefix = if thread { "sender-thread" } else { "sender" };
        Self {
            room: m.room_id.clone(),
            user: m.sender.clone(),
            anchor: format!("{prefix}-{}", m.id),
            window: window.map(str::to_owned),
        }
    }

    /// Your own card, from your name in the top bar.
    pub(crate) fn me(user: &str) -> Self {
        Self { room: String::new(), user: user.into(), anchor: "me".into(), window: None }
    }

    pub(crate) fn member(room: &str, user: &str) -> Self {
        Self { room: room.into(), user: user.into(), anchor: format!("member-{user}"), window: None }
    }

    pub(crate) fn in_window(&self, window: Option<&str>) -> bool {
        self.window.as_deref() == window
    }

    pub(crate) fn trigger(self, el: El) -> El {
        let el = el.key(self.anchor.clone()).focusable(true).press_on_return();
        self.clickable(el)
    }

    pub(crate) fn clickable(self, el: El) -> El {
        el.role("button")
            .has_popup(HasPopup::Dialog)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState| s.profile = Some(self.clone()))
    }
}

pub(crate) fn popover(s: &AppState, window: Option<&str>, t: Colors) -> Option<El> {
    let p = s.profile.as_ref().filter(|p| p.in_window(window))?;
    let me = p.user == s.snap.user_id;
    let member = s.snap.room_details(&p.room).and_then(|d| d.members.iter().find(|m| m.user_id == p.user));
    let (name, image, role) = if me && member.is_none() {
        let name = s.snap.user_name.trim();
        let name = if name.is_empty() { avatar::localpart(&p.user) } else { name };
        (name, s.snap.user_avatar.as_deref(), "")
    } else if let Some(m) = member {
        let role = match m.role {
            _ if m.invited => "Invited",
            Role::Admin => "Admin",
            Role::Moderator => "Moderator",
            Role::Member => "Member",
        };
        (m.name.as_str(), m.avatar_url.as_deref(), role)
    } else {
        let m = s.snap.messages.iter().find(|m| m.room_id == p.room && m.sender == p.user)?;
        (sender_name(m), m.sender_avatar.as_deref(), "")
    };
    let id = p.user.clone();
    let info = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(
            text(name.to_owned())
                .font(t.title())
                .color(t.text)
                .truncate()
                .help_when_truncated(name.to_owned()),
        )
        .child(
            text(id.clone())
                .key("profile-id")
                .font(t.label())
                .color(t.accent)
                .truncate()
                .help(format!("Copy {id}"))
                .label(format!("Copy {id}"))
                .role("button")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .on_press(move |_: &mut AppState, tx: &mut Tx| tx.copy(id.clone())),
        )
        .children((!role.is_empty()).then(|| text(role).font(t.label()).color(t.text_secondary)));
    let mut card = col()
        .key("profile-card")
        .role("dialog")
        .label(name.to_owned())
        .w(272.0)
        .padding(14.0)
        .gap(t.feed_gap())
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(6.0, 20.0, t.scrim())
        .anchored(p.anchor.clone(), Side::Top, Align::Start, 6.0)
        .hit()
        .on_press(|_: &mut AppState, tx: &mut Tx| tx.live_only())
        .focus_return(p.anchor.clone())
        .on_escape(|s: &mut AppState, _| s.profile = None)
        .on_any_press(|s: &mut AppState, _, p, tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                s.profile = None;
            } else {
                tx.live_only();
            }
        })
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(avatar::avatar(s, &p.user, name, image, t.body().size * 4.0, Shape::Person, t))
                .child(info),
        );
    if me {
        card = card.child(row().w_full().child(
            button("profile-settings", "Settings", Look::Default, t).on_press(|s: &mut AppState| {
                s.profile = None;
                s.open_settings();
            }),
        ));
    } else {
        let user = p.user.clone();
        let mut actions = row().w_full().gap(6.0).flex_wrap().child(
            button("member-message", "Message", Look::Primary, t).on_press(move |s: &mut AppState| {
                s.profile = None;
                s.start_dm(user.clone());
            }),
        );
        if member.is_some_and(|m| m.can_remove) {
            let user_id = p.user.clone();
            let room_id = p.room.clone();
            actions = actions.child(button("member-remove", "Remove from room", Look::Danger, t).on_press(
                move |s: &mut AppState| {
                    s.profile = None;
                    s.dispatch(Action::RemoveMember { room_id: room_id.clone(), user_id: user_id.clone() });
                },
            ));
        }
        card = card.child(actions);
    }
    Some(card)
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;

    #[test]
    fn name_and_avatar_open_the_same_card_and_copy_the_matrix_id() {
        let mut rt = app_rt();
        rt.click("sender-m1");
        assert!(rt.find("profile-card").is_some());
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Moderator")));
        rt.click("profile-id");
        assert_eq!(rt.take_copy_request().as_deref(), Some("@kumbel:matrix.org"));
        assert!(rt.find("profile-card").is_some());
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("profile-card").is_none());
        rt.click("msg-m1/avatar-@kumbel:matrix.org");
        assert!(rt.find("profile-card").is_some());
        rt.click("draft-input");
        assert!(rt.find("profile-card").is_none());
        assert_eq!(rt.presented_focus_key(), Some("draft-input"));
        rt.click("sender-m8");
        rt.click("member-message");
        assert_eq!(rt.state.snap.active_room_info().unwrap().name, "Alex Rivera");
    }

    #[test]
    fn thread_card_anchors_to_its_copy_of_the_root() {
        let mut rt = app_rt();
        rt.click("sender-thread-m2");
        let [x, _, width, _] = rect(&rt, "profile-card").unwrap();
        let [anchor, _, _, _] = rect(&rt, "sender-thread-m2").unwrap();
        assert!((x..=x + width).contains(&anchor), "{x} + {width} should reach {anchor}");
        assert!(rt.find("member-message").is_none() && rt.find("member-remove").is_none());
        press(&mut rt, Key::Escape, Mods::NONE);
        rt.click("sender-thread-m3");
        rt.click("member-remove");
        assert!(!rt.state.snap.details.members.iter().any(|m| m.user_id == "@kumbel:matrix.org"));
    }

    #[test]
    fn your_name_in_the_top_bar_opens_your_card_with_settings() {
        let mut rt = app_rt();
        rt.click("me");
        assert!(rt.find("profile-card").is_some());
        assert!(rt.find("member-message").is_none() && rt.find("member-remove").is_none());
        let [x, _, width, _] = rect(&rt, "profile-card").unwrap();
        let [anchor, _, _, _] = rect(&rt, "me").unwrap();
        assert!((x..=x + width).contains(&anchor), "card at {x} should reach {anchor}");
        rt.click("profile-settings");
        assert!(rt.find("profile-card").is_none());
        assert!(rt.find("settings").is_some());
    }
}
