//! Bars and notices shared by several panes; the controls themselves live in `controls`.

use super::controls::{Look, button};
use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::VerifyState;
use rune::{El, row, text};

/// The newest failure, or else a quiet notice such as where a file was saved.
pub(crate) fn error_bar(s: &AppState, t: Colors) -> Option<El> {
    let Some(message) = s.error() else { return notice_bar(s, t) };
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

fn notice_bar(s: &AppState, t: Colors) -> Option<El> {
    let message = s.notice.as_ref()?;
    Some(
        row()
            .key("notice-bar")
            .w_full()
            .px(16.0)
            .py(4.0)
            .gap(10.0)
            .center_y()
            .child(
                text(message.clone())
                    .font(t.label())
                    .color(t.text_secondary)
                    .grow(1.0)
                    .shrink()
                    .wrap()
                    .selectable(true),
            )
            .child(
                button("dismiss-notice", "Dismiss", Look::Ghost, t)
                    .on_press(|s: &mut AppState| s.notice = None),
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
        open_settings(&mut rt);
        rt.click("settings-close");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("error-bar").is_some());
        rt.click("dismiss-error");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("error-bar").is_none());
    }
}
