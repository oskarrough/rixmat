use super::composer::COMPOSER_H;
use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::VerifyState;
use rune::tok::{radius, type_};
use rune::{Align, Cursor, El, TextEdit, el, row, text, text_input};

pub(crate) fn pill_btn(key: &str, label: &str, active: bool, t: Colors) -> El {
    let accent = t.accent;
    let bg = if active { accent.alpha(0.22) } else { t.control_off };
    let fg = if active { accent } else { t.text_secondary };
    el().key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(26.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(bg)
        .hover_fill(t.hover)
        .press_fill(t.press)
        .child(text(label.to_owned()).font(type_::LABEL).color(fg))
}

pub(crate) fn field(edit: &TextEdit, key: &str, label: &str, placeholder: String, t: Colors) -> El {
    text_input(edit, type_::BODY)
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

pub(super) fn error_bar(s: &AppState, t: Colors) -> Option<El> {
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
            .child(text(message.to_owned()).font(type_::LABEL).color(t.text).grow(1.0).shrink().wrap())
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
                    .font(type_::LABEL)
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
