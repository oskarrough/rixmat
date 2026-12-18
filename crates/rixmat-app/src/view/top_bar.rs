use super::Columns;
use super::controls::{Look, button, pressable, search_button, toggle};
use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::{palette, theme::Colors};
use rune::{El, Tx, el, row, spacer, text};

pub(super) fn top_bar(s: &AppState, cols: Columns, t: Colors) -> El {
    let name = if s.snap.user_name.trim().is_empty() {
        avatar::localpart(&s.snap.user_id)
    } else {
        s.snap.user_name.as_str()
    };
    let mut bar = row().key("top-bar").w_full().h(46.0).px(14.0).gap(8.0).center_y().fill(t.card);
    if cols.compact {
        let unread = !s.nav_open && s.snap.rooms.iter().any(crate::room_prefs::has_alert);
        let mut rooms = toggle("nav-toggle", "Rooms", s.nav_open, t)
            .help(if s.nav_open { "Back to the room" } else { "Show spaces and rooms" })
            .on_press(|s: &mut AppState| s.nav_open = !s.nav_open);
        if unread {
            rooms = rooms.child(el().key("nav-unread").size(6.0, 6.0).radius(3.0).fill(t.accent));
        }
        bar = bar.child(rooms);
    }
    let me = pressable("me", name, Look::Ghost, t)
        .pl(4.0)
        .shrink()
        .min_w(0.0)
        .help(s.snap.user_id.clone())
        .child(avatar::avatar(
            s,
            &s.snap.user_id,
            name,
            s.snap.user_avatar.as_deref(),
            20.0,
            Shape::Person,
            t,
        ))
        .child(text(name.to_owned()).font(t.label()).color(t.text_secondary).shrink().truncate());
    let me = crate::profile::Card::me(&s.snap.user_id).clickable(me);
    bar.child(text("RIXMAT").font(t.title()).color(t.text))
        .child(me)
        .child(spacer())
        .child(
            search_button("palette-open", "Search", palette::shortcut_label(), t)
                .w(200.0)
                .shrink()
                .min_w(0.0)
                .help("Jump to a room, person or action")
                .on_press(|s: &mut AppState, tx: &mut Tx| s.open_palette(tx)),
        )
        .child(button("settings-open", "Settings", Look::Ghost, t).on_press(AppState::open_settings))
}
