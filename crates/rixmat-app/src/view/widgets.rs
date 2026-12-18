//! Bars and notices shared by several panes; the controls themselves live in `controls`.

use super::controls::{Look, button};
use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::VerifyState;
use rune::{El, row, text};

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
                button("dismiss-error", "Dismiss", Look::Default, t)
                    .on_press(|s: &mut AppState| s.dismiss_error()),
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
            .child(button("verify-device", "Verify", Look::Primary, t).on_press(AppState::open_settings)),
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
