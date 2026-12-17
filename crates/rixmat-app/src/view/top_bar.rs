use super::Columns;
use super::widgets::pill_btn;
use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::{palette, theme::Colors};
use rune::tok::type_;
use rune::{Color, El, Tx, el, row, spacer, text};

pub(super) fn top_bar(s: &AppState, cols: Columns, t: Colors) -> El {
    let name = if s.snap.user_name.trim().is_empty() {
        avatar::localpart(&s.snap.user_id)
    } else {
        s.snap.user_name.as_str()
    };
    let mut bar = row().key("top-bar").w_full().h(46.0).px(14.0).gap(8.0).center_y().fill(t.card);
    if cols.compact {
        let unread = !s.nav_open && s.snap.rooms.iter().any(|r| r.unread > 0);
        let mut toggle = pill_btn("nav-toggle", "Rooms", s.nav_open, t)
            .help(if s.nav_open { "Back to the room" } else { "Show spaces and rooms" })
            .on_press(|s: &mut AppState| s.nav_open = !s.nav_open);
        if unread {
            toggle = toggle.child(el().key("nav-unread").size(6.0, 6.0).radius(3.0).fill(t.accent).ml(6.0));
        }
        bar = bar.child(toggle);
    }
    bar.child(text("RIXMAT").font(type_::TITLE).color(t.text))
        .child(avatar::avatar(
            s,
            &s.snap.user_id,
            name,
            s.snap.user_avatar.as_deref(),
            24.0,
            Shape::Person,
            t,
        ))
        .child(
            text(name.to_owned())
                .shrink()
                .truncate()
                .help(s.snap.user_id.clone())
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(spacer())
        .child(
            pill_btn("palette-open", &format!("Search  {}", palette::shortcut_label()), false, t)
                .fill(Color::TRANSPARENT)
                .border(1.0, t.card_border)
                .help("Jump to a room, person or action")
                .on_press(|s: &mut AppState, tx: &mut Tx| s.open_palette(tx)),
        )
        .child(pill_btn("settings-open", "Settings", false, t).on_press(AppState::open_settings))
}
