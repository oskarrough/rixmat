use super::composer::COMPOSER_H;
use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::VerifyState;
use rune::tok::radius;
use rune::{Align, Cursor, El, Icon, TextEdit, el, icon, row, text, text_input};

fn button_base(base: El, key: &str, label: &str, active: bool, t: Colors) -> El {
    base.key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(26.0)
        .radius(radius::SM)
        .fill(if active { t.accent.alpha(0.22) } else { t.control_off })
        .hover_fill(t.hover)
        .press_fill(t.press)
}

fn ink(active: bool, t: Colors) -> rune::Color {
    if active { t.accent } else { t.text_secondary }
}

pub(crate) fn pill_btn(key: &str, label: &str, active: bool, t: Colors) -> El {
    button_base(el(), key, label, active, t)
        .px(10.0)
        .center()
        .child(text(label.to_owned()).font(t.label()).color(ink(active, t)))
}

/// A compact glyph button with an optional count; its label doubles as the tooltip.
pub(crate) fn icon_btn(
    key: &str,
    glyph: &'static Icon,
    count: Option<usize>,
    label: &str,
    active: bool,
    t: Colors,
) -> El {
    let name = count.map_or_else(|| label.to_owned(), |n| format!("{label} {n}"));
    button_base(row(), key, &name, active, t)
        .px(7.0)
        .gap(4.0)
        .center_y()
        .help(label.to_owned())
        .child(icon(glyph, t.label().size + 2.0).color(ink(active, t)))
        .children(count.map(|n| text(n.to_string()).font(t.label()).color(ink(active, t))))
}

/// Mutually exclusive `segment`s drawn as one control.
pub(crate) fn segmented(segments: impl IntoIterator<Item = El>, t: Colors) -> El {
    row().gap(2.0).padding(2.0).radius(radius::SM + 2.0).fill(t.control_off).children(segments)
}

pub(crate) fn segment(key: &str, label: &str, on: bool, t: Colors) -> El {
    let segment = pill_btn(key, label, on, t).h(22.0).a11y_selected(on);
    if on { segment } else { segment.fill(t.control_off.alpha(0.0)) }
}

pub(crate) fn field(edit: &TextEdit, key: &str, label: &str, placeholder: String, t: Colors) -> El {
    text_input(edit, t.body())
        .key(key.to_owned())
        .label(label.to_owned())
        .single_line()
        .align_y(Align::Center)
        .placeholder(placeholder, t.text_secondary)
        .color(t.text)
        .h(COMPOSER_H)
        .px(10.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(t.accent)
}

/// The height every form field and button shares, and the one gap between form rows.
pub(crate) const CONTROL_H: f32 = 30.0;
pub(crate) const GAP: f32 = 8.0;

/// A form button at `CONTROL_H`; `primary` is the accent fill a form's one main action gets.
pub(crate) fn button(key: &str, label: &str, primary: bool, t: Colors) -> El {
    if !primary {
        return pill_btn(key, label, false, t).h(CONTROL_H).px(12.0);
    }
    button_base(el(), key, label, false, t)
        .h(CONTROL_H)
        .px(12.0)
        .center()
        .fill(t.accent)
        .hover_fill(t.accent.alpha(0.85))
        .press_fill(t.accent.alpha(0.7))
        .child(text(label.to_owned()).font(t.label()).color(t.on_accent))
}

/// A form's main action, at the right edge of its own row.
pub(crate) fn primary_row(action: El) -> El {
    row().w_full().child(rune::spacer()).child(action)
}

/// A single-line form field at `CONTROL_H`.
pub(crate) fn input(edit: &TextEdit, key: &str, label: &str, placeholder: &str, t: Colors) -> El {
    field(edit, key, label, placeholder.to_owned(), t).h(CONTROL_H).min_w(0.0)
}

/// A labelled on/off switch, the whole row pressable.
pub(crate) fn switch(key: &str, label: &str, on: bool, t: Colors) -> El {
    let track =
        row().w(30.0).h(18.0).center_y().radius(9.0).fill(if on { t.accent } else { t.control_off }).child(
            el().w(12.0).h(12.0).radius(6.0).ml(if on { 15.0 } else { 3.0 }).fill(if on {
                t.on_accent
            } else {
                t.text_secondary
            }),
        );
    row()
        .key(key.to_owned())
        .role("switch")
        .label(label.to_owned())
        .checked(on)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(CONTROL_H)
        .gap(GAP)
        .center_y()
        .child(track)
        .child(text(label.to_owned()).font(t.label()).color(t.text))
}

pub(crate) fn error_bar(s: &AppState, t: Colors) -> Option<El> {
    let message = s.error()?;
    Some(
        row()
            .key("error-bar")
            .w_full()
            .px(16.0)
            .py(8.0)
            .gap(10.0)
            .center_y()
            .fill(t.danger.alpha(0.14))
            .child(text(message.to_owned()).font(t.label()).color(t.text).grow(1.0).shrink().wrap())
            .child(
                pill_btn("dismiss-error", "Dismiss", false, t).on_press(|s: &mut AppState| s.dismiss_error()),
            ),
    )
}

pub(super) fn verification_notice(s: &AppState, t: Colors) -> Option<El> {
    if s.snap.verify == VerifyState::Verified {
        return None;
    }
    Some(
        row()
            .key("verification-notice")
            .w_full()
            .px(12.0)
            .py(4.0)
            .gap(8.0)
            .center_y()
            .fill(t.accent.alpha(0.1))
            .child(
                text("Unverified device. Encrypted history is locked.")
                    .font(t.label())
                    .color(t.text)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(pill_btn("verify-device", "Verify", true, t).on_press(AppState::open_settings)),
    )
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;

    #[test]
    fn errors_show_until_dismissed() {
        let mut rt = rt();
        rt.state.error = Some("GIF search failed".into());
        // Direct state edits don't rerun the view; any click does.
        rt.click("settings-open");
        rt.click("settings-close");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("error-bar").is_some());
        rt.click("dismiss-error");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("error-bar").is_none());
    }
}
