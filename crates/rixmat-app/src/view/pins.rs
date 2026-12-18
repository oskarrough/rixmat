use super::controls::{Look, button};
use super::timeline::sender_name;
use super::widgets::error_bar;
use crate::state::AppState;
use crate::{media, reply_edit, theme::Colors};
use rixmat_sdk::{Action, Message, excerpt};
use rune::tok::radius;
use rune::{Cursor, El, Icon, ScrollSpec, Tx, col, hairline, icon, row, spacer, text};

pub(super) static PIN: Icon = Icon {
    name: "pin",
    view: 16.0,
    body: r#"<path d="M8 1l7 7-2 1-1-1-3 4v2L2 7h2l4-3-1-1zM5 10l1 1-5 4z" fill="currentColor"/>"#,
};

pub(super) fn glyph(m: &Message, t: Colors) -> El {
    icon(&PIN, t.label().size).key(format!("pinned-{}", m.id)).color(t.accent).label("Pinned").help("Pinned")
}

impl AppState {
    pub(crate) fn toggle_pins(&mut self) {
        if self.snap.active_thread.is_some() {
            self.dispatch(Action::OpenThread(None));
        }
        self.close_members();
        self.pins_open = !self.pins_open;
    }
}

pub(super) fn pane(s: &AppState, beside: bool, t: Colors) -> El {
    let mut pane = col().key("pins-pane").h_full().min_h(0.0).fill(t.card);
    pane = if beside { pane.w(super::THREAD_W) } else { pane.grow(1.0).shrink().children(error_bar(s, t)) };
    let close = button("pins-close", if beside { "Close" } else { "← Back" }, Look::Ghost, t)
        .on_press(|s: &mut AppState| s.pins_open = false);
    let mut head = row().w_full().h(46.0).px(14.0).gap(8.0).center_y();
    let label = text("Pinned messages").font(t.title()).color(t.text);
    head =
        if beside { head.child(label).child(spacer()).child(close) } else { head.child(close).child(label) };
    let mut list =
        col().w_full().min_h(0.0).grow(1.0).padding(8.0).scroll(ScrollSpec { stick_bottom: false });
    if s.snap.details.pins.is_empty() {
        list = list.child(text("No pinned messages").font(t.body()).color(t.text_secondary).padding(6.0));
    }
    for id in s.snap.details.pins.iter().rev() {
        list = list.child(pin(s, id, beside, t));
    }
    pane.child(head).child(hairline(t.card_border)).child(list)
}

fn pin(s: &AppState, id: &str, beside: bool, t: Colors) -> El {
    let loaded =
        s.snap.messages.iter().find(|m| m.id == id && Some(&m.room_id) == s.snap.active_room.as_ref());
    let msg = loaded.or_else(|| s.snap.pin_previews.iter().find(|m| m.id == id));
    let mut head = row().w_full().gap(8.0).center_y();
    if let Some(m) = msg {
        head = head
            .child(text(sender_name(m).to_owned()).font(t.label()).color(t.text).shrink().truncate())
            .child(text(media::clock(m)).font(t.label()).color(t.text_secondary));
    }
    if s.snap.details.can_pin
        && let Some(room_id) = s.snap.active_room.clone()
    {
        let event_id = id.to_owned();
        head = head.child(spacer()).child(
            button(&format!("unpin-{id}"), "Unpin", Look::Default, t).group_opacity(0.0, 1.0).on_press(
                move |s: &mut AppState| {
                    s.dispatch(Action::PinMessage {
                        room_id: room_id.clone(),
                        event_id: event_id.clone(),
                        pinned: false,
                    })
                },
            ),
        );
    }
    let mut item = col()
        .key(format!("pin-{id}"))
        .w_full()
        .hover_group()
        .gap(3.0)
        .px(8.0)
        .py(t.room_py() + 2.0)
        .radius(radius::SM)
        .child(head)
        .child(
            text(msg.map_or_else(|| "Message unavailable".into(), |m| excerpt(&m.body)))
                .font(t.body())
                .color(t.text)
                .w_full()
                .wrap(),
        );
    if let Some(m) = loaded {
        let id = id.to_owned();
        let thread = m.thread_root.clone();
        let surface = reply_edit::surface(m, thread.is_some(), None);
        item = item
            .role("link")
            .label("Go to message")
            .cursor(Cursor::Pointer)
            .focusable(true)
            .press_on_return()
            .hover_fill(t.hover)
            .on_press(move |s: &mut AppState, tx: &mut Tx| {
                if thread.is_some() {
                    s.dispatch(Action::OpenThread(thread.clone()));
                } else if !beside {
                    s.pins_open = false;
                }
                reply_edit::jump_to_message(&surface, &id, tx);
            });
    }
    item
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;

    #[test]
    fn menu_and_list_follow_the_same_room_pins() {
        let mut rt = app_rt();
        rt.click("pins-open");
        assert!(rt.find("pins-pane").is_some() && rt.find("thread-pane").is_none());
        assert!(rt.find("pinned-m8").is_some() && rt.find("pin-m8").is_some());
        rt.click("unpin-m8");
        assert!(rt.find("pin-m8").is_none() && rt.find("pinned-m8").is_none());
        right_click_row(&mut rt, "msg-m9");
        pick(&mut rt, "pin-message");
        assert!(rt.find("pinned-m9").is_some() && rt.find("pin-m9").is_some());
        right_click_row(&mut rt, "msg-m9");
        pick(&mut rt, "unpin-message");
        assert!(rt.find("pin-m9").is_none());
        rt.click("members-open");
        assert!(rt.find("pins-pane").is_none());
        rt.click("pins-open");
        assert!(rt.find("members-pane").is_none());
        rt.click("open-thread-m5");
        assert!(rt.find("pins-pane").is_none());
        rt.click("pins-open");
        rt.click("room-r-design");
        assert!(rt.find("pins-pane").is_none() && rt.find("pins-open").is_none());
        rt.click("draft-input");
        type_text(&mut rt, "no permission");
        press(&mut rt, Key::Enter, Mods::NONE);
        let id = rt.state.snap.messages.last().unwrap().id.clone();
        right_click_row(&mut rt, &format!("msg-{id}"));
        assert!(!menu_ids(&rt).iter().any(|id| id == "pin-message"));
    }

    #[test]
    fn narrow_pins_go_back_to_the_selected_message() {
        let mut rt = sized_rt(480.0, 400.0);
        rt.click("pins-open");
        assert!(rt.find("timeline-pane").is_none());
        rt.click("pins-close");
        rt.click("pins-open");
        rt.click("pin-m1");
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        let [_, y, _, h] = rect(&rt, "feed-scroll").unwrap();
        let top = rect(&rt, "msg-m1").unwrap()[1];
        assert!((y..y + h).contains(&top), "{top} in {y} + {h}");
    }
}
