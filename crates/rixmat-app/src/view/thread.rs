use super::THREAD_W;
use super::composer::{composer, composer_input};
use super::timeline::message_row;
use super::widgets::pill_btn;
use crate::attachments::Draft;
use crate::avatar::{self, Shape};
use crate::gif_picker::Composer;
use crate::state::AppState;
use crate::{menus, popout, theme::Colors};
use rixmat_sdk::Action;
use rune::{El, KeyEvent, ScrollSpec, Tx, col, hairline, row, spacer, text};

/// The open thread: a 300-point column beside the room, or in the room's place when `beside`
/// doesn't fit, with a Back button where Close was.
pub(super) fn thread_pane(s: &AppState, beside: bool, lines: usize, t: Colors) -> El {
    let mut feed = col()
        .w_full()
        .gap(t.feed_gap())
        .padding(t.feed_pad() - 2.0)
        .selection_group(true)
        .selection_copy(menus::transcript);
    for m in s.snap.thread_messages() {
        feed = feed.child(message_row(s, m, true, None, t));
    }
    let root = s.snap.active_thread.as_deref().and_then(|root| s.snap.messages.iter().find(|m| m.id == root));
    let close = |label: &str| {
        pill_btn("close-thread", label, false, t)
            .on_press(|s: &mut AppState| s.dispatch(Action::OpenThread(None)))
    };
    let mut header = row().w_full().h(42.0).px(14.0).center_y().gap(6.0);
    if !beside {
        header = header.child(close("← Back").help("Back to the room"));
    }
    header = header
        .children(root.map(|m| {
            let name =
                if m.sender_name.is_empty() { avatar::localpart(&m.sender) } else { m.sender_name.as_str() };
            avatar::avatar(s, &m.sender, name, m.sender_avatar.as_deref(), 22.0, Shape::Person, t)
        }))
        .child(text("Thread").font(t.title()).color(t.text).shrink().truncate())
        .child(spacer())
        .child(
            pill_btn("popout-thread", "Pop out", false, t)
                .help("Open this thread in its own window")
                .on_press(|s: &mut AppState, tx: &mut rune::Tx| {
                    let (Some(room_id), Some(root)) =
                        (s.snap.active_room.clone(), s.snap.active_thread.clone())
                    else {
                        return;
                    };
                    s.pop_out(popout::Target::Thread { room_id, root }, tx);
                }),
        );
    if beside {
        header = header.child(close("Close"));
    }

    let input = composer_input(&s.thread_draft, "thread-input", "Thread reply", "Reply in thread".into(), t)
        .on_edit(|s: &mut AppState| &mut s.thread_draft)
        .on_input_change(|s: &mut AppState, _: &mut Tx| s.gif_draft_changed(Composer::Thread))
        .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.gif_key(Composer::Thread, ev, tx))
        .on_submit(|s: &mut AppState, _| s.send_thread());
    let send = pill_btn("send-thread", "Reply", true, t).on_press(|s: &mut AppState| s.send_thread());

    let pane = col().key("thread-pane").h_full().min_h(0.0).fill(t.card);
    let pane = if beside {
        Draft::Thread.drop_target(s, pane.w(THREAD_W))
    } else {
        pane.grow(1.0).shrink().children(super::widgets::error_bar(s, t))
    };
    pane.child(header)
        .child(hairline(t.card_border))
        .child(
            col()
                .key("thread-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(feed),
        )
        .child(hairline(t.card_border))
        .children(Draft::Thread.hint(s, t))
        .child(composer(s, Draft::Thread, input, lines, send, t))
}
