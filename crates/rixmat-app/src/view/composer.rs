use crate::attachments::Draft;
use crate::state::AppState;
use crate::theme::Colors;
use rune::tok::radius;
use rune::{El, TextEdit, auto_grow, col, row, text_input};

pub(crate) const COMPOSER_H: f32 = 36.0;

/// Most lines a composer grows to before it scrolls: eight, or 40% of the window.
pub(crate) fn composer_lines(window_h: f32, t: Colors) -> usize {
    ((window_h * 0.4 / t.body().line_px()) as usize).clamp(1, 8)
}

/// A message field: Enter sends, Shift-Enter breaks the line. Attach its handlers, then
/// hand it to [`composer`].
pub(crate) fn composer_input(edit: &TextEdit, key: &str, label: &str, placeholder: String, t: Colors) -> El {
    text_input(edit, t.body())
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder, t.text_secondary)
        .color(t.text)
        .pill_colors(t.accent.alpha(0.16), Some(t.text))
        .w_full()
}

/// The composer row: `input` grows from one line to `lines`, then scrolls inside, and the
/// `send` button stays level with its last line.
pub(crate) fn composer(s: &AppState, draft: Draft<'_>, input: El, lines: usize, send: El, t: Colors) -> El {
    let key = draft.row();
    let input = draft.paste(s, input);
    let pad_y = (COMPOSER_H - t.body().line_px()) / 2.0;
    let frame = col()
        .key(format!("{key}-frame"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .pl(t.sp(3))
        .pr(t.sp(4))
        .py(pad_y)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .hover_border(t.step(6.0))
        .focus_within_ring(1.0, -1.0, t.accent)
        .children(draft.chips(s, t))
        .child(
            row()
                .w_full()
                .items_end()
                .gap(t.sp(3))
                .children(draft.attach(s, t))
                .child(auto_grow(input, 1, lines).key(format!("{key}-scroll")).min_w(0.0)),
        );
    // The typing strip takes the place of the row's top padding, so it's always there and
    // nothing moves when someone starts or stops typing.
    col()
        .key(key.to_owned())
        .w_full()
        .padding(t.sp(5))
        .pt(t.sp(2))
        .gap(t.sp(2))
        .child(super::presence::typing_strip(s, draft, t))
        .child(row().w_full().gap(t.sp(4)).items_end().child(frame).child(send.h(COMPOSER_H).px(14.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;
    use crate::test_support::*;
    use rune::{Key, Mods, Runtime};

    fn frame_h(rt: &Runtime<AppState>, key: &str) -> f32 {
        rect(rt, &format!("{key}-frame")).unwrap()[3]
    }

    #[test]
    fn shift_enter_breaks_the_line_and_enter_sends_every_line() {
        let mut rt = app_rt();
        rt.click("draft-input");
        let one_line = frame_h(&rt, "composer");
        assert!((one_line - COMPOSER_H).abs() < 0.5, "one line is {one_line} tall");
        let before = rt.state.snap.timeline_messages().len();
        type_text(&mut rt, "first");
        press(&mut rt, Key::Enter, Mods::SHIFT);
        type_text(&mut rt, "second");
        assert_eq!(rt.state.draft.text, "first\nsecond");
        assert_eq!(rt.state.snap.timeline_messages().len(), before, "Shift-Enter doesn't send");
        assert!(frame_h(&rt, "composer") > one_line + 10.0, "grows by a line");
        let send = rect(&rt, "send-main").unwrap();
        let frame = rect(&rt, "composer-frame").unwrap();
        assert!((send[1] + send[3] - frame[1] - frame[3]).abs() < 0.5, "Send sits on the bottom edge");

        press(&mut rt, Key::Up, Mods::NONE);
        type_text(&mut rt, "!");
        assert_eq!(rt.state.draft.text, "first!\nsecond", "Up moves the caret to the line above");

        press(&mut rt, Key::Enter, Mods::NONE);
        let sent = rt.state.snap.timeline_messages().last().unwrap().body.clone();
        assert_eq!(sent, "first!\nsecond");
        assert!(rt.state.draft.text.is_empty());
        rt.frame(2.0 / 60.0);
        assert!((frame_h(&rt, "composer") - one_line).abs() < 0.5, "back to one line");

        rt.paste("  \n \n");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.timeline_messages().len(), before + 1, "blank lines don't send");
    }

    #[test]
    fn pasted_lines_stay_and_the_composer_caps_its_growth() {
        let mut rt = app_rt();
        let feed = rect(&rt, "feed-scroll").unwrap()[3];
        rt.click("draft-input");
        rt.paste("one\ntwo\nthree");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.draft.text, "one\ntwo\nthree");
        rt.frame(1.0 / 60.0);
        let three = frame_h(&rt, "composer");
        assert!(rect(&rt, "feed-scroll").unwrap()[3] < feed, "the timeline makes room");

        rt.paste("\nmore".repeat(20));
        rt.frame(1.0 / 60.0);
        let line = rt.state.colors(true).body().line_px();
        let capped = frame_h(&rt, "composer");
        assert!(capped > three && capped <= COMPOSER_H + 7.0 * line + 0.5, "caps at 8 lines, is {capped}");

        // A short window caps it sooner.
        let mut rt = sized_rt(1100.0, 300.0);
        rt.click("draft-input");
        rt.paste("line\n".repeat(20));
        rt.frame(1.0 / 60.0);
        let lines = composer_lines(300.0, rt.state.colors(true));
        assert!(lines < 8);
        assert!(frame_h(&rt, "composer") <= COMPOSER_H + (lines - 1) as f32 * line + 0.5);

        // In the narrow layout the timeline keeps room and Send stays on screen.
        let mut rt = sized_rt(480.0, 400.0);
        rt.click("draft-input");
        rt.paste("line\n".repeat(20));
        rt.frame(1.0 / 60.0);
        assert!(frame_h(&rt, "composer") <= 400.0 * 0.4 + 2.0 * COMPOSER_H);
        assert!(rect(&rt, "feed-scroll").unwrap()[3] > 60.0);
        let send = rect(&rt, "send-main").unwrap();
        assert!(send[0] + send[2] <= 480.0 && send[1] + send[3] <= 400.0, "{send:?}");
    }

    #[test]
    fn the_thread_composer_takes_lines_too() {
        let mut rt = app_rt();
        rt.click("thread-input");
        type_text(&mut rt, "a");
        press(&mut rt, Key::Enter, Mods::SHIFT);
        type_text(&mut rt, "b");
        assert!(frame_h(&rt, "thread-composer") > COMPOSER_H + 10.0);
        press(&mut rt, Key::Enter, Mods::NONE);
        let sent = rt.state.snap.messages.last().unwrap();
        assert_eq!((sent.body.as_str(), sent.thread_root.is_some()), ("a\nb", true));
    }
}
