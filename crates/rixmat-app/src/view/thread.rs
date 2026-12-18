use super::THREAD_W;
use super::composer::{composer, composer_input};
use super::controls::{Look, button};
use super::feed::feed;
use crate::attachments::Draft;
use crate::gif_picker::Composer;
use crate::mentions::Field;
use crate::state::AppState;
use crate::{popout, reply_edit, theme::Colors};
use rixmat_sdk::Action;
use rune::{El, KeyEvent, ScrollSpec, Tx, col, hairline, row, spacer, text};

/// The open thread: a 300-point column beside the room, or in the room's place when `beside`
/// doesn't fit, with a Back button where Close was.
pub(super) fn thread_pane(s: &AppState, beside: bool, lines: usize, t: Colors) -> El {
    let feed =
        feed(s, &s.snap.thread_messages(), true, None, None, t).px(t.feed_pad() - 8.0).py(t.feed_pad() - 6.0);
    let close = |label: &str| {
        button("close-thread", label, Look::Ghost, t)
            .on_press(|s: &mut AppState| s.dispatch(Action::OpenThread(None)))
    };
    let mut header = row().w_full().h(42.0).px(14.0).center_y().gap(6.0);
    if !beside {
        header = header.child(close("← Back").help("Back to the room"));
    }
    header =
        header.child(text("Thread").font(t.title()).color(t.text).shrink().truncate()).child(spacer()).child(
            button("popout-thread", "Pop out", Look::Ghost, t)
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
        .on_input_change(|s: &mut AppState, _: &mut Tx| {
            s.gif_draft_changed(Composer::Thread);
            s.mention_draft_changed(Field::Thread);
        })
        .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.gif_key(Composer::Thread, ev, tx))
        .chain_on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
            s.mention_key(Field::Thread, ev, tx)
        })
        .chain_on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
            let surface = s.snap.active_thread.as_deref().map(reply_edit::thread_surface).unwrap_or_default();
            s.composer_key(&surface, ev, tx)
        })
        .on_submit(|s: &mut AppState, _| s.send_thread());
    let send = button("send-thread", "Reply", Look::Primary, t).on_press(|s: &mut AppState| s.send_thread());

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
        .children(
            s.snap.active_thread.as_deref().and_then(|root| {
                reply_edit::strip(s, &reply_edit::thread_surface(root), "thread-composer", t)
            }),
        )
        .children(Draft::Thread.hint(s, t))
        .child(composer(s, Draft::Thread, input, lines, send, t))
}
