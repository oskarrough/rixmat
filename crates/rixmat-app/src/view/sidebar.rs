use super::controls::{
    GAP, Look, button, field, icon_btn, labelled_switch, primary_row, search_button, segment, segmented,
};
use super::{SIDEBAR_W, members, switcher};
use crate::avatar::{self, Shape};
use crate::room_prefs;
use crate::state::AppState;
use crate::{menus, theme::Colors, theme::contrast};
use rixmat_sdk::{Action, Room};
use rune::tok::radius;
use rune::{Color, Cursor, El, GrowthSpec, ScrollSpec, Tx, col, edge, el, hairline, row, spacer, text};
use rune_kit::glyphs;
use std::rc::Rc;

const INSTANT_GROWTH: GrowthSpec = GrowthSpec { spring: rune::GROWTH, edge: edge::NO_MASK };

enum SidebarRow {
    InvitesHeading,
    Invite { key: String, idx: usize },
    FavouritesHeading,
    RoomsHeader { header_top: bool },
    CreateForm,
    LowPriorityHeading,
    Pending { key: String, idx: usize },
    Room { key: String, id: String },
    LeaveConfirm { key: String, id: String },
}

impl SidebarRow {
    fn key(&self) -> &str {
        match self {
            Self::InvitesHeading => "invites-heading",
            Self::Invite { key, .. }
            | Self::Pending { key, .. }
            | Self::Room { key, .. }
            | Self::LeaveConfirm { key, .. } => key,
            Self::FavouritesHeading => "favourites-heading",
            Self::RoomsHeader { .. } => "rooms-header",
            Self::CreateForm => "create-form",
            Self::LowPriorityHeading => "low-priority-heading",
        }
    }
}

pub(super) fn room_sidebar(s: &AppState, compact: bool, t: Colors) -> El {
    let mut rows = Vec::with_capacity(s.snap.rooms.len() + s.snap.invites.len() + 6);
    let show_invites = !s.snap.invites.is_empty();
    if show_invites {
        rows.push(SidebarRow::InvitesHeading);
        for (idx, inv) in s.snap.invites.iter().enumerate() {
            rows.push(SidebarRow::Invite { key: format!("inv-{}", inv.room_id), idx });
        }
    }

    let visible = s.snap.visible_rooms();
    let (favourites, rest): (Vec<&Room>, Vec<&Room>) = visible.into_iter().partition(|room| room.favourite);
    let (low, rooms): (Vec<&Room>, Vec<&Room>) = rest.into_iter().partition(|room| room.low_priority);
    if !favourites.is_empty() {
        rows.push(SidebarRow::FavouritesHeading);
        push_rooms(&mut rows, s, &favourites);
    }
    let header_top = show_invites || !favourites.is_empty();
    rows.push(SidebarRow::RoomsHeader { header_top });
    if s.creating {
        rows.push(SidebarRow::CreateForm);
    }
    for (idx, room) in s.snap.pending_rooms.iter().enumerate() {
        rows.push(SidebarRow::Pending { key: format!("pending-{}", room.key), idx });
    }
    push_rooms(&mut rows, s, &rooms);
    if !low.is_empty() {
        rows.push(SidebarRow::LowPriorityHeading);
        push_rooms(&mut rows, s, &low);
    }

    let count = rows.len();
    let rows = Rc::new(rows);
    let key_rows = Rc::clone(&rows);
    let est = 28.0 + t.room_py() * 2.0;
    let list = col()
        .key("room-list")
        .w_full()
        .gap(t.list_gap())
        .growth(INSTANT_GROWTH)
        .virtual_overscan(0.5, 0.25)
        .virtual_rows_key_with(
            count,
            est,
            move |_s: &AppState, i, emit| emit(key_rows[i].key()),
            move |s: &AppState, i| match &rows[i] {
                SidebarRow::InvitesHeading => text("Invites").font(t.label()).color(t.text_secondary),
                SidebarRow::Invite { idx, .. } => match s.snap.invites.get(*idx) {
                    Some(inv) => invite_card(inv, t),
                    None => el(),
                },
                SidebarRow::FavouritesHeading => {
                    text("Favourites").key("favourites-heading").font(t.label()).color(t.text_secondary)
                }
                SidebarRow::RoomsHeader { header_top } => {
                    let h = row()
                        .key("rooms-header")
                        .w_full()
                        .center_y()
                        .child(text("Rooms").font(t.label()).color(t.text_secondary))
                        .child(spacer())
                        .child(
                            icon_btn(
                                "new-toggle",
                                if s.creating { &glyphs::CLOSE } else { &glyphs::PLUS },
                                None,
                                if s.creating { "Close" } else { "New" },
                                s.creating,
                                t,
                            )
                            .help(if s.creating {
                                "Close"
                            } else {
                                "Join or start a room, space or direct message"
                            })
                            .on_press(|s: &mut AppState, tx: &mut Tx| {
                                if s.creating {
                                    s.close_new();
                                } else {
                                    s.open_new(s.new_kind, tx);
                                }
                            }),
                        );
                    if *header_top { h.pt(t.sp(5)) } else { h }
                }
                SidebarRow::CreateForm => create_form(s, t),
                SidebarRow::LowPriorityHeading => text("Low priority")
                    .key("low-priority-heading")
                    .font(t.label())
                    .color(t.text_secondary)
                    .pt(t.sp(5)),
                SidebarRow::Pending { idx, .. } => match s.snap.pending_rooms.get(*idx) {
                    Some(room) => pending_row(s, room, t),
                    None => el(),
                },
                SidebarRow::Room { id, .. } => match s.snap.rooms.iter().find(|r| r.id == *id) {
                    Some(room) => room_row(s, room, t),
                    None => el(),
                },
                SidebarRow::LeaveConfirm { id, .. } => members::leave_confirm(id, "menu", t),
            },
        );

    col()
        .key("room-sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .min_h(0.0)
        .padding(t.sidebar_pad())
        .gap(t.sp(4))
        .scroll(ScrollSpec { stick_bottom: false })
        .child(sidebar_head(s, compact, t))
        .child(list)
}

/// The space switcher and search; in a narrow window also the way back to the room.
fn sidebar_head(s: &AppState, compact: bool, t: Colors) -> El {
    let mut top = row().key("sidebar-head").w_full().gap(t.sp(2)).center_y().child(switcher::trigger(s, t));
    if compact {
        top = top.child(super::nav_toggle(s, t));
    }
    col().w_full().gap(t.sp(4)).pb(t.sp(2)).child(top).child(
        search_button("palette-open", "Search", crate::palette::shortcut_label(), t)
            .w_full()
            .help("Jump to a room, person or action")
            .on_press(|s: &mut AppState, tx: &mut Tx| s.open_palette(tx)),
    )
}

fn push_rooms(rows: &mut Vec<SidebarRow>, s: &AppState, rooms: &[&Room]) {
    for room in rooms {
        rows.push(SidebarRow::Room { key: format!("room-{}", room.id), id: room.id.clone() });
        if s.leave_menu.as_ref() == Some(&room.id) {
            rows.push(SidebarRow::LeaveConfirm {
                key: format!("leave-confirm-menu-{}", room.id),
                id: room.id.clone(),
            });
        }
    }
}

fn invite_card(inv: &rixmat_sdk::Invite, t: Colors) -> El {
    let accept_id = inv.room_id.clone();
    let decline_id = inv.room_id.clone();
    col()
        .key(format!("inv-{}", inv.room_id))
        .w_full()
        .padding(t.sp(4))
        .gap(t.sp(3))
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.card_border)
        .min_w(0.0)
        .child(
            text(inv.name.clone())
                .help_when_truncated(inv.name.clone())
                .font(t.body())
                .color(t.text)
                .w_full()
                .truncate(),
        )
        .child(text(inv.inviter.clone()).font(t.label()).color(t.text_secondary).w_full().truncate())
        .child(
            row()
                .gap(t.sp(3))
                .child(
                    button(&format!("accept-{}", inv.room_id), "Join", Look::Primary, t).on_press(
                        move |s: &mut AppState| s.dispatch(Action::AcceptInvite(accept_id.clone())),
                    ),
                )
                .child(
                    button(&format!("decline-{}", inv.room_id), "Skip", Look::Default, t).on_press(
                        move |s: &mut AppState| s.dispatch(Action::DeclineInvite(decline_id.clone())),
                    ),
                ),
        )
}

/// A room the server hasn't confirmed yet: its name, dimmed, and what it's waiting on.
fn pending_row(s: &AppState, room: &rixmat_sdk::PendingRoom, t: Colors) -> El {
    row()
        .key(format!("pending-{}", room.key))
        .w_full()
        .px(t.sp(4))
        .py(t.room_py())
        .gap(t.sp(4))
        .center_y()
        .opacity(0.6)
        .child(avatar::avatar(s, &room.key, &room.name, None, 28.0, Shape::Room, t))
        .child(text(room.name.clone()).font(t.body()).color(t.text).grow(1.0).truncate())
        .child(text(room.status).font(t.label()).color(t.text_secondary))
}

fn room_row(s: &AppState, room: &Room, t: Colors) -> El {
    let accent = t.accent;
    let id = room.id.clone();
    let selected = s.snap.active_room.as_deref() == Some(room.id.as_str());
    let muted = room.notification_mode == rixmat_sdk::NotificationMode::Muted;
    let mut r = row()
        .key(format!("room-{}", room.id))
        .role("option")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .px(t.sp(4))
        .py(t.room_py())
        .gap(t.sp(4))
        .center_y()
        .radius(radius::SM)
        .fill(if selected { accent.alpha(0.18) } else { Color::TRANSPARENT })
        .hover_fill(t.hover)
        .on_press(move |s: &mut AppState| s.open_room(id.clone()))
        .child(avatar::avatar(
            s,
            &room.id,
            &room.name,
            room.avatar_url.as_deref(),
            28.0,
            if room.is_dm { Shape::Person } else { Shape::Room },
            t,
        ))
        .child(
            text(room.name.clone())
                .font(t.body())
                .color(if muted { t.text_secondary } else { t.text })
                .grow(1.0)
                .truncate(),
        );
    if muted {
        r = r.child(room_prefs::muted_icon(t).key(format!("room-muted-{}", room.id)));
    }
    r = menus::room(r, &room.id);
    match room_prefs::badge(room) {
        Some(room_prefs::Badge::Mentions(n)) => {
            // A mention outranks plain unread: the danger fill, and an @ beside the count.
            let ink = if contrast(t.bg, t.danger) >= contrast(t.text, t.danger) { t.bg } else { t.text };
            r = r.child(
                el().key(format!("mentions-{}", room.id))
                    .px(t.sp(3))
                    .py(t.sp(1))
                    .radius(9.0)
                    .fill(t.danger)
                    .child(text(format!("@{n}")).font(t.label()).color(ink)),
            );
        }
        Some(room_prefs::Badge::Unread(n)) => {
            r = r.child(
                el().key(format!("room-badge-{}", room.id))
                    .px(t.sp(3))
                    .py(t.sp(1))
                    .radius(9.0)
                    .fill(accent)
                    .child(text(n.to_string()).font(t.label()).color(t.on_accent)),
            );
        }
        Some(room_prefs::Badge::Dot) => {
            r = r.child(
                el().key(format!("room-dot-{}", room.id)).size(6.0, 6.0).radius(3.0).fill(t.text_secondary),
            );
        }
        None => {}
    }
    r
}

/// What the "+" form is for; each choice shows only its own fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NewKind {
    #[default]
    Join,
    Room,
    Space,
    Message,
}

impl NewKind {
    fn field(self) -> &'static str {
        match self {
            Self::Join => "join-input",
            Self::Room | Self::Space => "new-name-input",
            Self::Message => "dm-input",
        }
    }
}

impl AppState {
    pub(crate) fn open_new(&mut self, kind: NewKind, tx: &mut Tx) {
        self.creating = true;
        self.new_kind = kind;
        tx.focus(kind.field(), false);
    }

    pub(crate) fn close_new(&mut self) {
        self.creating = false;
        self.close_join();
    }
}

fn create_form(s: &AppState, t: Colors) -> El {
    let kinds = [
        (NewKind::Join, "new-join", "Join"),
        (NewKind::Room, "new-room", "Room"),
        (NewKind::Space, "new-space", "Space"),
        (NewKind::Message, "new-dm", "DM"),
    ];
    let choose = segmented(
        kinds.map(|(kind, key, label)| {
            segment(key, label, s.new_kind == kind, t)
                .grow(1.0)
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.open_new(kind, tx))
        }),
        t,
    )
    .w_full();
    let close = |s: &mut AppState, _: &mut Tx| s.close_new();
    let name = |placeholder: &str, space: bool| {
        field(&s.new_name, "new-name-input", "Name", placeholder.into(), t)
            .w_full()
            .on_edit(|s: &mut AppState| &mut s.new_name)
            .on_submit(move |s: &mut AppState, _| s.create(space))
            .on_escape(close)
    };
    let body: Vec<El> = match s.new_kind {
        NewKind::Join => crate::join::form(s, t),
        NewKind::Room => vec![
            name("Room name", false),
            row()
                .w_full()
                .center_y()
                .child(
                    labelled_switch("new-encrypted", "Encrypted", s.new_encrypted, t)
                        .on_press(|s: &mut AppState| s.new_encrypted = !s.new_encrypted),
                )
                .child(spacer())
                .child(
                    button("create-room", "Create", Look::Primary, t)
                        .on_press(|s: &mut AppState| s.create(false)),
                ),
        ],
        NewKind::Space => vec![
            name("Space name", true),
            primary_row(
                button("create-space", "Create", Look::Primary, t)
                    .on_press(|s: &mut AppState| s.create(true)),
            ),
        ],
        NewKind::Message => {
            let mut out = vec![
                field(&s.dm_id, "dm-input", "Matrix ID", "@user:server".into(), t)
                    .w_full()
                    .on_edit(|s: &mut AppState| &mut s.dm_id)
                    .on_submit(|s: &mut AppState, _| s.start_dm(s.dm_id.text.clone()))
                    .on_escape(close),
            ];
            out.extend(suggestions(s, t));
            out.push(primary_row(
                button("start-dm", "Start", Look::Primary, t)
                    .on_press(|s: &mut AppState| s.start_dm(s.dm_id.text.clone())),
            ));
            out
        }
    };
    col()
        .key("create-form")
        .w_full()
        .gap(GAP)
        .pb(GAP)
        .child(choose)
        .children(body)
        .child(hairline(t.card_border).mt(GAP / 2.0))
}

fn suggestions(s: &AppState, t: Colors) -> Vec<El> {
    let query = s.dm_id.text.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    s.snap
        .details
        .members
        .iter()
        .filter(|m| m.user_id != s.snap.user_id && members::matches(m, &query))
        .take(3)
        .map(|m| {
            let id = m.user_id.clone();
            col()
                .key(format!("dm-{id}"))
                .w_full()
                .px(t.sp(3))
                .py(t.sp(2))
                .radius(radius::SM)
                .hover_fill(t.hover)
                .role("button")
                .label(id.clone())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .child(text(m.name.clone()).font(t.body()).color(t.text).truncate())
                .child(text(id.clone()).font(t.label()).color(t.text_secondary).truncate())
                .on_press(move |s: &mut AppState| s.start_dm(id.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::menus;
    use crate::test_support::*;

    #[test]
    fn navigation_and_sending_go_through_backend() {
        let mut rt = rt();
        pick_space(&mut rt, Some("s-home"));
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-maya"));
        rt.click("room-r-notes");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-notes"));

        rt.click("accept-r-rune");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-rune"));
        assert!(rt.state.snap.invites.is_empty());
        assert!(rt.state.snap.pending_rooms.is_empty());

        pick_space(&mut rt, Some("s-arbe"));
        rt.click("room-r-general");
        rt.click("open-thread-m1");
        assert_eq!(rt.state.snap.active_thread.as_deref(), Some("m1"));
        rt.state.thread_draft.replace_text("threaded");
        rt.click("send-thread");
        assert_eq!(rt.state.snap.thread_reply_count("m1"), 1);

        let before = rt.state.snap.timeline_messages().len();
        rt.state.draft.replace_text("hello matrix");
        rt.click("send-main");
        assert_eq!(rt.state.snap.timeline_messages().len(), before + 1);
        assert!(rt.state.draft.text.is_empty());
    }

    #[test]
    fn a_room_that_mentions_you_shows_it_in_its_badge() {
        let mut rt = app_rt();
        let badge = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("@1"));
        assert!(badge.is_some() && rt.find("mentions-r-design").is_some());
        assert!(rt.find("mentions-r-maya").is_none(), "plain unread keeps its own badge");
        rt.click("room-r-design");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("mentions-r-design").is_none(), "read now");
    }

    #[test]
    fn right_click_a_room_to_copy_its_link() {
        let mut rt = app_rt();
        let room = rt.find("room-r-design").unwrap();
        right_click(&mut rt, room);
        assert_eq!(
            menu_ids(&rt),
            ["room-favourite", "room-low-priority", "invite", "pop-out", "copy-room-link", "leave-room"]
        );
        pick(&mut rt, "copy-room-link");
        assert_eq!(rt.take_copy_request().as_deref(), Some(menus::permalink("r-design", None).as_str()));
    }

    #[test]
    fn leave_a_different_room_from_its_menu() {
        let mut rt = app_rt();
        for choice in ["cancel", "yes"] {
            let room = rt.find("room-r-design").unwrap();
            right_click(&mut rt, room);
            pick(&mut rt, "leave-room");
            assert!(rt.find("room-r-design").is_some());
            rt.click(&format!("menu-leave-{choice}"));
        }
        assert!(rt.find("room-r-design").is_none());
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-general"));
    }

    #[test]
    fn dm_by_suggestion_or_id_and_reuse_the_existing_room() {
        let mut rt = app_rt();
        pick_space(&mut rt, Some("s-arbe"));
        rt.click("new-toggle");
        rt.click("new-dm");
        type_text(&mut rt, "alex");
        rt.click("dm-@alex:matrix.org");
        let room = rt.state.snap.active_room_info().unwrap();
        assert!(room.is_dm && room.encrypted);
        assert!(rt.state.snap.active_space.is_none());
        let id = room.id.clone();
        rt.click("room-r-general");
        rt.click("new-toggle");
        rt.click("new-dm");
        type_text(&mut rt, "@alex:matrix.org");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.active_room.as_ref(), Some(&id));
        rt.click("new-toggle");
        rt.click("new-dm");
        type_text(&mut rt, "not an ID");
        rt.click("start-dm");
        assert!(rt.state.snap.last_error.is_some());
        assert!(rt.find("error-bar").is_some());
    }

    /// The fake's server holds every call, so anything that shows did so without it.
    fn held_rt() -> (rune::Runtime<crate::state::AppState>, rixmat_sdk::FakeServer) {
        let (fake, server) = rixmat_sdk::FakeBackend::held();
        let state = crate::state::AppState::new(Box::new(fake));
        let mut rt = crate::app()
            .with_state(state)
            .headless_runtime((1100.0, 720.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        (rt, server)
    }

    #[test]
    fn skip_hides_the_invite_before_the_server_answers() {
        let (mut rt, server) = held_rt();
        rt.click("decline-r-rune");
        assert_eq!(server.waiting(), 1);
        assert!(rect(&rt, "inv-r-rune").is_none(), "gone in the same frame");
        server.answer(None);
        rt.update(|s, _| s.refresh());
        rt.frame(1.0 / 60.0);
        assert!(rect(&rt, "inv-r-rune").is_none() && rt.state.snap.last_error.is_none());
    }

    #[test]
    fn a_skip_the_server_refuses_brings_the_invite_back() {
        let (mut rt, server) = held_rt();
        rt.click("decline-r-rune");
        server.answer(Some("Cannot leave room: offline"));
        rt.update(|s, _| s.refresh());
        rt.frame(1.0 / 60.0);
        assert!(rect(&rt, "inv-r-rune").is_some());
        assert_eq!(rt.state.snap.last_error.as_deref(), Some("Cannot leave room: offline"));
    }

    #[test]
    fn join_shows_the_room_joining_at_once() {
        let (mut rt, server) = held_rt();
        rt.click("accept-r-rune");
        rt.frame(1.0 / 60.0);
        assert!(rect(&rt, "inv-r-rune").is_none());
        assert!(rect(&rt, "pending-r-rune").is_some());
        server.answer(None);
        rt.update(|s, _| s.refresh());
        rt.frame(1.0 / 60.0);
        assert!(rect(&rt, "pending-r-rune").is_none());
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-rune"));
    }

    #[test]
    fn leaving_the_open_room_moves_on_at_once_and_a_refusal_brings_it_back() {
        let (mut rt, server) = held_rt();
        let room = rt.find("room-r-general").unwrap();
        right_click(&mut rt, room);
        pick(&mut rt, "leave-room");
        rt.click("menu-leave-yes");
        assert!(rect(&rt, "room-r-general").is_none());
        assert_ne!(rt.state.snap.active_room.as_deref(), Some("r-general"));
        server.answer(Some("Cannot leave: offline"));
        rt.update(|s, _| s.refresh());
        rt.frame(1.0 / 60.0);
        assert!(rect(&rt, "room-r-general").is_some());
    }
}
