use super::controls::icon_btn;
use super::pins::PIN;
use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::{popout, theme::Colors};
use rune::{Cursor, El, Icon, col, icon, row, text};
use rune_kit::glyphs;

static PEOPLE: Icon = Icon {
    name: "people",
    view: 16.0,
    body: r#"<path d="M6 8a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM1.5 13.5q0-4 4.5-4t4.5 4M10.5 3.2a2.5 2.5 0 0 1 0 4.6M12 9.8q2.5.8 2.5 3.7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};
static POPOUT: Icon = Icon {
    name: "pop-out",
    view: 16.0,
    body: r#"<path d="M9 2.5h4.5V7M13.5 2.5 8 8M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(super) fn room_header(s: &AppState, title: String, compact: bool, t: Colors) -> El {
    let room = s.snap.active_room_info();
    let mut left = row().gap(t.sp(4)).center_y().shrink().min_w(0.0);
    if compact {
        left = left.child(super::nav_toggle(s, t));
    }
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
    let mut name = row().w_full().gap(t.sp(3)).center_y().child(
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
    let mut title = col().min_w(0.0).grow(1.0).shrink().child(name);
    let details = &s.snap.details;
    if !details.topic.is_empty() {
        let topic = details.topic.replace(['\r', '\n'], " ");
        title = title.child(
            text(topic.clone())
                .key("header-topic")
                .help_when_truncated(topic)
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
        .py(t.sp(2))
        .px(t.sp(5))
        .gap(t.sp(2))
        .center_y()
        .child(left.grow(1.0).child(title));
    if let Some(room) = room {
        let room_id = room.id.clone();
        if !details.pins.is_empty() {
            header = header.child(
                icon_btn("pins-open", &PIN, Some(details.pins.len()), "Pinned messages", s.pins_open, t)
                    .on_press(AppState::toggle_pins),
            );
        }
        let count = details.members.len();
        header = header.child(
            icon_btn(
                "members-open",
                &PEOPLE,
                (count > 0).then_some(count),
                "Room details",
                s.members.open,
                t,
            )
            .on_press(|s: &mut AppState| {
                if s.members.open {
                    s.close_members();
                } else {
                    s.open_members();
                }
            }),
        );
        header = header.child(
            icon_btn("popout-room", &POPOUT, None, "Pop out", false, t)
                .help("Open this room in its own window")
                .on_press(move |s: &mut AppState, tx: &mut rune::Tx| {
                    s.pop_out(popout::Target::Room(room_id.clone()), tx)
                }),
        );
    }
    header
}
