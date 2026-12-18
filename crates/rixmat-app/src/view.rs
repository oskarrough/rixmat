pub(crate) mod composer;
pub(crate) mod controls;
pub(crate) mod feed;
pub(crate) mod members;
pub(crate) mod pins;
pub(crate) mod presence;
pub(crate) mod room_header;
pub(crate) mod sidebar;
pub(crate) mod thread;
pub(crate) mod timeline;
pub(crate) mod top_bar;
pub(crate) mod widgets;

use crate::attachments::Draft;
use crate::state::AppState;
use crate::{gif_picker, keys::on_key, mentions, menus, palette, reactions, settings, signin};
use composer::composer_lines;
use rixmat_sdk::AuthState;
use rune::{Cx, El, Spring, col, hairline, row};
use sidebar::{room_sidebar, space_rail};
use thread::thread_pane;
use timeline::timeline_pane;
use top_bar::top_bar;

const RAIL_W: f32 = 60.0;

const SIDEBAR_W: f32 = 240.0;

const THREAD_W: f32 = 300.0;

/// The narrowest the room column (timeline and composer) gets; below it another column yields.
const ROOM_MIN_W: f32 = 360.0;

/// Which columns of the main row fit the window. Wide: rail, room list, room and thread side
/// by side. Narrower, an open thread takes the room's place; narrower still, the rail and room
/// list hide behind the top bar's Rooms toggle and show in the room's place when it's on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Columns {
    /// The room list lives behind the Rooms toggle.
    compact: bool,
    nav: bool,
    room: bool,
    thread: bool,
    /// The thread sits beside the room rather than in its place.
    thread_beside: bool,
}

impl Columns {
    fn fit(s: &AppState, width: f32) -> Self {
        let nav_w = RAIL_W + SIDEBAR_W;
        let thread_open = s.pins_open || s.members.open || s.snap.active_thread.is_some();
        let compact = width < nav_w + ROOM_MIN_W;
        let nav = !compact || s.nav_open;
        let nav_only = compact && s.nav_open;
        let thread_beside = thread_open && width >= nav_w + ROOM_MIN_W + THREAD_W;
        let thread = thread_open && !nav_only;
        Self { compact, nav, room: !nav_only && (!thread_open || thread_beside), thread, thread_beside }
    }
}

/// Colour changes (a selected row, a switch): Rune's default is a 0.3 s spring that
/// takes ~0.7 s to rest. Layout, entrances and exits land at once (`instant_changes` on the
/// root), as Zed's do; hover keeps Rune's instant-on, 0.1 s-off fade.
const UI_MOTION: Spring = Spring::new(0.12, 0.0);

pub(crate) fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let t = s.colors(cx.system_dark());
    if s.controls_sheet {
        return controls::sheet(t);
    }
    if s.snap.auth != AuthState::SignedIn {
        return signin::view(s, t);
    }

    let (width, height) = cx.window_size();
    let cols = Columns::fit(s, width);
    let lines = composer_lines(height, t);
    let mut main = row().w_full().grow(1.0).min_h(0.0);
    if cols.nav {
        main = main.child(space_rail(s, t));
        let sidebar = room_sidebar(s, t);
        main = main.child(if cols.room || cols.thread { sidebar } else { sidebar.grow(1.0) });
    }
    if cols.room {
        main = main.child(timeline_pane(s, lines, t));
    }
    if cols.thread {
        main = main.child(if s.pins_open {
            pins::pane(s, cols.thread_beside, t)
        } else if s.members.open {
            members::pane(s, cols.thread_beside, t)
        } else {
            thread_pane(s, cols.thread_beside, lines, t)
        });
    }

    let root = col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .motion(UI_MOTION)
        .instant_changes()
        // Global shortcuts from inside a field or any focused control; `AppSpec::on_key` covers no focus.
        .on_key_preview(on_key)
        .child(top_bar(s, cols, t))
        .child(hairline(t.card_border))
        .child(main)
        .children(gif_picker::popover(s, t))
        .children(mentions::popover(s, None, t))
        .children(crate::profile::popover(s, None, t))
        .children(reactions::popover(s, None, t))
        .children(menus::overlay(s, cx.window_key(), t))
        .children(palette::overlay(s, t))
        .children(settings::overlay(s, t));
    if let Some(viewer) = crate::viewer::overlay(s, cx, t) {
        return root.child(viewer);
    }
    if s.settings.is_some()
        || s.palette.open
        || (!cols.room && (!cols.thread || s.members.open || s.pins_open))
    {
        return root;
    }
    let target = if cols.room { Draft::Room } else { Draft::Thread };
    target.drop_target(s, root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn an_open_thread_takes_the_rooms_place_when_both_dont_fit() {
        let mut rt = sized_rt(1100.0, 720.0);
        rt.click("open-thread-m5");
        assert!(rect(&rt, "timeline-pane").is_some() && rect(&rt, "thread-pane").is_some());
        assert!(rect(&rt, "room-sidebar").is_some());

        let mut rt = sized_rt(800.0, 600.0);
        rt.click("open-thread-m5");
        assert!(rect(&rt, "timeline-pane").is_none(), "the thread replaces the room");
        assert!(rect(&rt, "room-sidebar").is_some());
        let pane = rect(&rt, "thread-pane").unwrap();
        assert!(pane[2] >= ROOM_MIN_W, "thread is {} wide", pane[2]);
        rt.click("close-thread");
        assert!(rect(&rt, "thread-pane").is_none() && rect(&rt, "timeline-pane").is_some());
    }

    #[test]
    fn a_narrow_window_keeps_the_room_and_hides_the_room_list_behind_a_toggle() {
        let mut rt = sized_rt(480.0, 400.0);
        assert!(rect(&rt, "room-sidebar").is_none() && rect(&rt, "space-rail").is_none());
        let composer = rect(&rt, "draft-input").unwrap();
        assert!(composer[2] >= 300.0, "composer is {} wide", composer[2]);
        let feed = rect(&rt, "feed-scroll").unwrap();
        assert!(feed[2] >= 470.0, "timeline is {} wide", feed[2]);
        for key in ["send-main", "pins-open", "members-open", "popout-room", "settings-open", "nav-toggle"] {
            let r = rect(&rt, key).unwrap();
            assert!(r[0] >= 0.0 && r[0] + r[2] <= 480.0, "{key} at {r:?} is clipped");
        }

        rt.click("nav-toggle");
        assert!(rect(&rt, "timeline-pane").is_none());
        assert!(rect(&rt, "space-rail").is_some());
        rt.click("room-r-design");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-design"));
        assert!(rect(&rt, "room-sidebar").is_none() && rect(&rt, "timeline-pane").is_some());
        rt.click("nav-toggle");
        rt.click("room-r-general");

        rt.click("open-thread-m9");
        assert!(rect(&rt, "timeline-pane").is_none() && rect(&rt, "thread-pane").is_some());
        rt.click("close-thread");
        assert!(rect(&rt, "timeline-pane").is_some());
    }
}
