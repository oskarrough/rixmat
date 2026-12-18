//! Per-room notification mode, favourite and low-priority controls, shared by the
//! room menu, the sidebar and the Room details panel.

use crate::state::AppState;
use crate::theme::Colors;
use crate::view::controls::{icon_btn, segment, segmented};
use rixmat_sdk::{Action, NotificationMode, Room};
use rune::{El, Icon, PopupItem, PopupMenu, Tx, icon, row, spacer, text};
use rune_kit::glyphs;

static MUTED: Icon = Icon {
    name: "rixmat-muted",
    view: 16.0,
    body: r#"<path d="M2 6H4.5L8 3V13L4.5 10H2V6Z" fill="currentColor"/><path d="M10.5 6L13.5 10M13.5 6L10.5 10" stroke="currentColor" stroke-linecap="round"/>"#,
};

pub enum Badge {
    Mentions(u32),
    Unread(u32),
    Dot,
}

/// What the room list shows beside a room: a mention count, an unread count, or a quiet dot.
pub fn badge(room: &Room) -> Option<Badge> {
    match room.notification_mode {
        NotificationMode::Muted => (room.unread > 0).then_some(Badge::Dot),
        NotificationMode::Mentions => (room.mentions > 0).then_some(Badge::Mentions(room.mentions)),
        NotificationMode::All => {
            if room.mentions > 0 {
                Some(Badge::Mentions(room.mentions))
            } else {
                (room.unread > 0).then_some(Badge::Unread(room.unread))
            }
        }
    }
}

/// Whether the room should raise attention outside the room list, such as the narrow nav toggle.
pub fn has_alert(room: &Room) -> bool {
    !matches!(badge(room), None | Some(Badge::Dot))
}

pub fn muted_icon(t: Colors) -> El {
    icon(&MUTED, 13.0).color(t.text_secondary).label("Muted").help("Muted")
}

pub fn menu(s: &AppState, room_id: &str) -> PopupMenu {
    let room = s.snap.rooms.iter().find(|r| r.id == room_id);
    let favourite = room.is_some_and(|r| r.favourite);
    let low = room.is_some_and(|r| r.low_priority);
    let mode = room.map_or(NotificationMode::All, |r| r.notification_mode);
    let notifications = PopupMenu::new()
        .item(PopupItem::new("room-notify-all", "All messages").checked(mode == NotificationMode::All))
        .item(
            PopupItem::new("room-notify-mentions", "Mentions only")
                .checked(mode == NotificationMode::Mentions),
        )
        .item(PopupItem::new("room-notify-muted", "Muted").checked(mode == NotificationMode::Muted));
    PopupMenu::new()
        .item(PopupItem::new(
            "room-favourite",
            if favourite { "Remove from favourites" } else { "Add to favourites" },
        ))
        .item(PopupItem::new(
            "room-low-priority",
            if low { "Remove from low priority" } else { "Add to low priority" },
        ))
        .separator()
        .submenu("Notifications", notifications)
        .separator()
        .item(PopupItem::new("invite", "Invite…"))
        .item(PopupItem::new("pop-out", "Pop out"))
        .item(PopupItem::new("copy-room-link", "Copy room link"))
        .separator()
        .item(PopupItem::new("leave-room", "Leave room"))
}

pub fn act(s: &mut AppState, room_id: &str, id: &str, tx: &mut Tx) {
    let room = s.snap.rooms.iter().find(|r| r.id == room_id);
    match id {
        "room-favourite" => {
            let favourite = !room.is_some_and(|r| r.favourite);
            s.dispatch(Action::SetRoomFavourite { room_id: room_id.into(), favourite });
        }
        "room-low-priority" => {
            let low_priority = !room.is_some_and(|r| r.low_priority);
            s.dispatch(Action::SetRoomLowPriority { room_id: room_id.into(), low_priority });
        }
        "room-notify-all" => {
            s.dispatch(Action::SetRoomNotification { room_id: room_id.into(), mode: NotificationMode::All })
        }
        "room-notify-mentions" => s.dispatch(Action::SetRoomNotification {
            room_id: room_id.into(),
            mode: NotificationMode::Mentions,
        }),
        "room-notify-muted" => {
            s.dispatch(Action::SetRoomNotification { room_id: room_id.into(), mode: NotificationMode::Muted })
        }
        "invite" => {
            if s.snap.active_room.as_deref() != Some(room_id) {
                s.open_room(room_id.to_owned());
            }
            s.open_members();
            s.inviting = true;
            tx.focus("invite-input", false);
        }
        "pop-out" => s.pop_out(crate::popout::Target::Room(room_id.to_owned()), tx),
        "copy-room-link" => tx.copy(crate::menus::permalink(room_id, None)),
        "leave-room" => {
            s.leave_menu = Some(room_id.to_owned());
            tx.scroll_into_view("menu-leave-yes");
        }
        _ => {}
    }
}

/// The Room details star: on keeps the room at the top of the room list.
pub fn favourite_toggle(room: &Room, t: Colors) -> El {
    let room_id = room.id.clone();
    let favourite = !room.favourite;
    let (glyph, label) = if room.favourite {
        (&glyphs::STAR_FILLED, "Remove from favourites")
    } else {
        (&glyphs::STAR, "Add to favourites")
    };
    icon_btn("panel-favourite", glyph, None, label, room.favourite, t).checked(room.favourite).on_press(
        move |s: &mut AppState| {
            s.dispatch(Action::SetRoomFavourite { room_id: room_id.clone(), favourite });
        },
    )
}

pub fn notifications(room: &Room, t: Colors) -> El {
    let modes = [
        (NotificationMode::All, "all", "All", "All messages"),
        (NotificationMode::Mentions, "mentions", "Mentions", "Mentions only"),
        (NotificationMode::Muted, "muted", "Muted", "Muted"),
    ]
    .map(|(mode, key, label, help)| {
        let room_id = room.id.clone();
        segment(&format!("panel-mode-{key}"), label, room.notification_mode == mode, t).help(help).on_press(
            move |s: &mut AppState| {
                s.dispatch(Action::SetRoomNotification { room_id: room_id.clone(), mode });
            },
        )
    });
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text("Notifications").font(t.label()).color(t.text_secondary))
        .child(spacer())
        .child(segmented(modes, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn room_menu_sets_mode_and_favourite() {
        let mut rt = app_rt();
        right_click_row(&mut rt, "room-r-general");
        assert_eq!(
            menu_ids(&rt),
            ["room-favourite", "room-low-priority", "invite", "pop-out", "copy-room-link", "leave-room"]
        );
        let (_, req) = rt.state.menu.as_ref().unwrap();
        assert!(req.menu().find("room-notify-mentions").unwrap().is_checked());
        rt.click("context-menu-sub-3");
        rt.frame(1.0 / 60.0);
        pick(&mut rt, "room-notify-muted");
        let room = rt.state.snap.rooms.iter().find(|r| r.id == "r-general").unwrap();
        assert_eq!(room.notification_mode, NotificationMode::Muted);

        right_click_row(&mut rt, "room-r-general");
        rt.click("context-menu-sub-3");
        rt.frame(1.0 / 60.0);
        pick(&mut rt, "room-notify-mentions");
        assert_eq!(
            rt.state.snap.rooms.iter().find(|r| r.id == "r-general").unwrap().notification_mode,
            NotificationMode::Mentions
        );

        right_click_row(&mut rt, "room-r-design");
        pick(&mut rt, "room-favourite");
        assert!(!rt.state.snap.rooms.iter().find(|r| r.id == "r-design").unwrap().favourite);
        right_click_row(&mut rt, "room-r-design");
        assert_eq!(menu_ids(&rt)[0], "room-favourite");
    }

    #[test]
    fn muted_room_shows_a_quiet_dot_and_a_glyph_but_no_count() {
        let mut rt = app_rt();
        assert!(rt.find("room-muted-r-notes").is_some());
        assert!(rt.find("room-dot-r-notes").is_some());
        assert!(rt.find("room-badge-r-notes").is_none());
        assert!(rt.find("room-badge-r-maya").is_some());

        let notes = rt.find("room-r-notes").unwrap();
        right_click(&mut rt, notes);
        rt.click("context-menu-sub-3");
        rt.frame(1.0 / 60.0);
        pick(&mut rt, "room-notify-all");
        assert!(rt.find("room-dot-r-notes").is_none());
        assert!(rt.find("room-badge-r-notes").is_some());
        assert!(rt.find("room-muted-r-notes").is_none());
    }

    #[test]
    fn favourites_sit_above_rooms_and_panel_controls_follow() {
        let mut rt = app_rt();
        let fav = rect(&rt, "room-r-design").unwrap();
        let general = rect(&rt, "room-r-general").unwrap();
        assert!(fav[1] < general[1], "favourite sits above the other rooms");
        assert!(text_at(&rt, "Favourites")[1] < general[1]);

        rt.click("members-open");
        rt.click("panel-mode-muted");
        assert_eq!(
            rt.state.snap.rooms.iter().find(|r| r.id == "r-general").unwrap().notification_mode,
            NotificationMode::Muted
        );
        rt.click("panel-favourite");
        assert!(rt.state.snap.rooms.iter().find(|r| r.id == "r-general").unwrap().favourite);
    }
}
