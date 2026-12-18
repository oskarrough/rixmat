//! The space switcher at the top of the sidebar: which space's rooms show, and the way to
//! your account's Settings.

use super::controls::{Look, pressable, row_btn};
use crate::avatar::{self, Shape};
use crate::room_prefs::has_alert;
use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::{Action, Space};
use rune::tok::radius;
use rune::{Align, El, HasPopup, Icon, Side, Tx, col, el, hairline, icon, spacer, text};
use rune_kit::glyphs;

static HOME: Icon = Icon {
    name: "home",
    view: 16.0,
    body: r#"<path d="M2.5 7 8 2.5 13.5 7v6a.5.5 0 0 1-.5.5h-3v-4H6v4H3a.5.5 0 0 1-.5-.5z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
};
static GEAR: Icon = Icon {
    name: "gear",
    view: 24.0,
    body: r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/><circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="1.8"/>"#,
};

/// Whether a room in `space` (any room for `None`) wants your attention.
fn alert(s: &AppState, space: Option<&str>) -> bool {
    s.snap.rooms.iter().any(|r| space.is_none_or(|id| r.space_ids.iter().any(|s| s == id)) && has_alert(r))
}

fn space_avatar(s: &AppState, space: Option<&Space>, size: f32, t: Colors) -> El {
    match space {
        Some(sp) => avatar::avatar(s, &sp.id, &sp.name, sp.avatar_url.as_deref(), size, Shape::Room, t),
        None => el()
            .size(size, size)
            .center()
            .radius(radius::SM)
            .fill(t.step(2.0))
            .child(icon(&HOME, size * 0.6).color(t.text)),
    }
}

fn dot(key: String, t: Colors) -> El {
    el().key(key).size(7.0, 7.0).radius(3.5).fill(t.accent)
}

/// The button showing the current space; it opens the menu.
pub(super) fn trigger(s: &AppState, t: Colors) -> El {
    let space = s.snap.active_space.as_deref().and_then(|id| s.snap.spaces.iter().find(|sp| sp.id == id));
    let name = space.map_or("All rooms", |sp| sp.name.as_str());
    let elsewhere = s.snap.active_space.is_some()
        && s.snap
            .spaces
            .iter()
            .any(|sp| Some(sp.id.as_str()) != s.snap.active_space.as_deref() && alert(s, Some(&sp.id)));
    pressable("space-switcher", name, Look::Ghost, t)
        .px(t.sp(4))
        .gap(t.sp(4))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .expanded(s.switcher_open)
        .has_popup(HasPopup::Menu)
        .help("Switch space or open Settings")
        .on_press(|s: &mut AppState| s.switcher_open = !s.switcher_open)
        .child(space_avatar(s, space, 22.0, t))
        .child(text(name.to_owned()).font(t.title()).color(t.text).shrink().truncate())
        .children(elsewhere.then(|| dot("switcher-unread".into(), t)))
        .child(icon(&glyphs::CHEVRON_DOWN, 12.0).color(t.text_secondary))
        .child(spacer())
}

pub(crate) fn popover(s: &AppState, t: Colors) -> Option<El> {
    if !s.switcher_open {
        return None;
    }
    let close = |s: &mut AppState| s.switcher_open = false;
    let item = |key: String, label: &str, selected: bool, lead: El, alerting: bool| {
        row_btn(&key, label, selected, t)
            .py(t.sp(3))
            .gap(t.sp(4))
            .child(lead)
            .child(text(label.to_owned()).font(t.body()).color(t.text).grow(1.0).shrink().truncate())
            .children(alerting.then(|| dot(format!("{key}-unread"), t)))
    };
    let mut menu = col()
        .key("switcher-menu")
        .role("menu")
        .w(248.0)
        .padding(t.sp(2))
        .gap(1.0)
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(6.0, 20.0, t.scrim())
        .anchored("space-switcher", Side::Bottom, Align::Start, 4.0)
        .hit()
        .focus_return("space-switcher")
        .on_press(|_: &mut AppState, tx: &mut Tx| tx.live_only())
        .on_escape(move |s: &mut AppState, _| close(s))
        .on_any_press(move |s: &mut AppState, _, p, tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                close(s);
            } else {
                tx.live_only();
            }
        })
        .child(
            item(
                "space-all".into(),
                "All rooms",
                s.snap.active_space.is_none(),
                space_avatar(s, None, 20.0, t),
                false,
            )
            .on_press(move |s: &mut AppState| {
                close(s);
                s.dispatch(Action::SelectSpace(None));
            }),
        );
    for sp in &s.snap.spaces {
        let id = sp.id.clone();
        let active = s.snap.active_space.as_deref() == Some(sp.id.as_str());
        menu = menu.child(
            item(
                format!("space-{}", sp.id),
                &sp.name,
                active,
                space_avatar(s, Some(sp), 20.0, t),
                !active && alert(s, Some(&sp.id)),
            )
            .on_press(move |s: &mut AppState| {
                close(s);
                s.dispatch(Action::SelectSpace(Some(id.clone())));
            }),
        );
    }
    let me = s.my_name().to_owned();
    let my_avatar =
        avatar::avatar(s, &s.snap.user_id, &me, s.snap.user_avatar.as_deref(), 20.0, Shape::Person, t);
    Some(
        menu.child(hairline(t.card_border).my(t.sp(2))).child(
            item("settings-open".into(), &me, false, my_avatar, false)
                .label("Settings")
                .help(format!("Settings · {}", s.snap.user_id))
                .child(icon(&GEAR, 14.0).color(t.text_secondary))
                .on_press(move |s: &mut AppState| {
                    close(s);
                    s.open_settings();
                }),
        ),
    )
}
