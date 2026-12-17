use crate::appearance;
use crate::avatar;
use crate::state::AppState;
use crate::theme::Colors;
use crate::view::widgets::{field, pill_btn};
use rixmat_sdk::{Action, VerifyState};
use rune::tok::radius;
use rune::{Cursor, El, ScrollSpec, col, el, hairline, row, spacer, text};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Account,
    Appearance,
    Advanced,
}

impl AppState {
    pub fn open_settings(&mut self) {
        self.close_palette();
        self.settings = Some(Section::Account);
    }

    pub fn open_appearance(&mut self, dark: bool) {
        self.close_palette();
        self.settings = Some(Section::Appearance);
        self.sync_appearance(dark);
    }

    fn close_settings(&mut self) {
        self.recovery_key.replace_text("");
        self.settings = None;
    }

    fn unlock(&mut self) {
        let key = self.recovery_key.text.clone();
        self.recovery_key.replace_text("");
        if !key.trim().is_empty() {
            self.dispatch(Action::UnlockWithKey(key));
        }
    }
}

pub(crate) fn control(key: &str, label: &str, t: Colors) -> El {
    row()
        .key(key.to_owned())
        .label(label.to_owned())
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 0.0, t.accent)
        .cursor(Cursor::Pointer)
        .w_full()
        .center_y()
        .gap(10.0)
        .px(10.0)
        .py(10.0)
        .radius(radius::SM)
        .hover_fill(t.hover)
        .press_fill(t.press)
}

fn choice(key: &str, label: &str, selected: bool, t: Colors) -> El {
    let button = control(key, label, t)
        .a11y_selected(selected)
        .child(text(label.to_owned()).font(t.body()).color(t.text).shrink().truncate());
    if selected { button.fill(t.accent.alpha(0.18)) } else { button }
}

fn toggle_row(key: &str, label: &str, detail: &str, on: bool, t: Colors) -> El {
    let switch =
        row().w(36.0).h(20.0).center_y().radius(10.0).fill(if on { t.accent } else { t.control_off }).child(
            el().w(14.0).h(14.0).radius(7.0).ml(if on { 19.0 } else { 3.0 }).fill(if on {
                t.on_accent
            } else {
                t.text_secondary
            }),
        );
    let copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(label.to_owned()).font(t.body()).color(t.text).w_full().wrap())
        .child(text(detail.to_owned()).font(t.label()).color(t.text_secondary).w_full().wrap());
    control(key, label, t).role("switch").checked(on).child(copy).child(switch)
}

fn advanced(s: &AppState, t: Colors) -> El {
    let previews = toggle_row(
        "link-previews",
        "Link previews",
        "Show a card under messages with links. Your homeserver fetches the page, not this app.",
        s.links.on,
        t,
    )
    .on_press(AppState::toggle_link_previews);
    let encrypted = toggle_row(
        "link-previews-encrypted",
        "Also in encrypted rooms",
        "Asking for a preview tells your homeserver which link was shared.",
        s.links.in_encrypted,
        t,
    )
    .on_press(AppState::toggle_encrypted_previews);
    let debug = toggle_row(
        "debug-inspector",
        "Debug inspector",
        "Show performance stats and click any message to see its raw event.",
        s.debug_inspector,
        t,
    )
    .on_press(AppState::toggle_debug);
    col().w_full().gap(4.0).child(previews).children(s.links.on.then_some(encrypted)).child(debug)
}

fn verification_status(s: &AppState) -> &'static str {
    match &s.snap.verify {
        VerifyState::Verified => "Verified",
        VerifyState::ComparingEmojis(_) | VerifyState::Waiting => "Verifying",
        VerifyState::IncomingRequest { .. } => "Verification request",
        VerifyState::NeedsUnlock | VerifyState::Failed(_) => "Unverified",
    }
}

fn verification(s: &AppState, t: Colors) -> Option<El> {
    let body = col().w_full().gap(10.0);
    let actions = || row().w_full().center_y().flex_wrap().gap(8.0);
    let detail = |message: String| text(message).w_full().wrap_anywhere().font(t.body()).color(t.text);
    let cancel = |key, label| {
        pill_btn(key, label, false, t).on_press(|s: &mut AppState| s.dispatch(Action::CancelVerification))
    };
    Some(match &s.snap.verify {
        VerifyState::Verified => return None,
        VerifyState::NeedsUnlock => body
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        field(
                            &s.recovery_key,
                            "recovery-key-input",
                            "Recovery key",
                            "Recovery key".into(),
                            t,
                        )
                        .secure()
                        .grow(1.0)
                        .min_w(0.0)
                        .fill(t.card)
                        .on_edit(|s: &mut AppState| &mut s.recovery_key)
                        .on_submit(|s: &mut AppState, _| s.unlock()),
                    )
                    .child(pill_btn("unlock-key", "Unlock", true, t).on_press(AppState::unlock)),
            )
            .child(actions().child(pill_btn("start-sas", "Verify with emojis", false, t).on_press(
                |s: &mut AppState| {
                    s.recovery_key.replace_text("");
                    s.dispatch(Action::StartEmojiVerify);
                },
            ))),
        VerifyState::IncomingRequest { sender, .. } => body
            .key("verify-incoming")
            .child(detail(format!("{sender} wants to verify from another device.")))
            .child(
                actions().child(cancel("decline-verify", "Decline")).child(
                    pill_btn("accept-verify", "Verify", true, t)
                        .on_press(|s: &mut AppState| s.dispatch(Action::AcceptVerification)),
                ),
            ),
        VerifyState::Waiting => body
            .key("verify-waiting")
            .child(detail("Waiting for your other device…".into()))
            .child(actions().child(cancel("cancel-verify", "Cancel"))),
        VerifyState::Failed(msg) => body
            .key("verify-failed")
            .child(detail(msg.clone()).color(t.danger))
            .child(actions().child(cancel("dismiss-verify", "Dismiss"))),
        VerifyState::ComparingEmojis(emojis) => body
            .key("verify-sas")
            .child(detail("Same emojis in the same order on both devices?".into()))
            .child(row().w_full().flex_wrap().gap(8.0).children(emojis.iter().map(|(sym, name)| {
                col()
                    .w(76.0)
                    .gap(3.0)
                    .items_center()
                    .child(text(sym.clone()).font(rune::TextStyle::new(22.0, 400.0)).color(t.text))
                    .child(text(name.clone()).font(t.label()).color(t.text_secondary))
            })))
            .child(
                actions()
                    .child(
                        pill_btn("mismatch-sas", "They don’t match", false, t)
                            .on_press(|s: &mut AppState| s.dispatch(Action::MismatchEmojis)),
                    )
                    .child(
                        pill_btn("confirm-sas", "They match", true, t)
                            .on_press(|s: &mut AppState| s.dispatch(Action::ConfirmEmojis)),
                    ),
            ),
    })
}

fn account(s: &AppState, t: Colors) -> El {
    let name = if s.snap.user_name.trim().is_empty() {
        avatar::localpart(&s.snap.user_id)
    } else {
        s.snap.user_name.as_str()
    };
    col()
        .w_full()
        .padding(10.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(avatar::avatar(
                    s,
                    &s.snap.user_id,
                    name,
                    s.snap.user_avatar.as_deref(),
                    40.0,
                    avatar::Shape::Person,
                    t,
                ))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(name.to_owned())
                                .font(t.body())
                                .color(t.text)
                                .w_full()
                                .truncate()
                                .help(s.snap.user_id.clone()),
                        )
                        .child(
                            text(s.snap.user_id.clone())
                                .font(t.label())
                                .color(t.text_secondary)
                                .w_full()
                                .truncate(),
                        ),
                ),
        )
        .child(text(verification_status(s)).font(t.label()).color(t.text_secondary))
        .children(verification(s, t))
        .child(hairline(t.separator))
        .child(
            col()
                .key("presence-settings")
                .w_full()
                .gap(4.0)
                .child(
                    toggle_row(
                        "typing-notices",
                        "Send typing notices",
                        "Let people in a room see when you're typing.",
                        s.send_typing,
                        t,
                    )
                    .on_press(AppState::toggle_typing_notices),
                )
                .child(
                    toggle_row(
                        "read-receipts",
                        "Send read receipts",
                        "Show others when you reach their messages. When off, only your own unread counts update.",
                        s.send_read_receipts,
                        t,
                    )
                    .on_press(AppState::toggle_read_receipts),
                ),
        )
        .child(hairline(t.separator))
        .child(
            row().child(
                control("sign-out", "Sign out", t)
                    .w(90.0)
                    .center()
                    .fill(t.danger.alpha(0.12))
                    .child(text("Sign out").font(t.body()).color(t.danger))
                    .on_press(|s: &mut AppState| s.dispatch(Action::SignOut)),
            ),
        )
}

pub fn overlay(s: &AppState, t: Colors) -> Option<El> {
    let current = s.settings?;
    let mut nav = col()
        .w_frac(0.24)
        .min_w(134.0)
        .h_full()
        .fill(t.card)
        .px(10.0)
        .gap(4.0)
        .child(row().h(60.0).center_y().px(10.0).child(text("Settings").font(t.title()).color(t.text)));
    let mut title = "";
    for (section, key, label) in [
        (Section::Account, "settings-account", "Account"),
        (Section::Appearance, "settings-appearance", "Appearance"),
        (Section::Advanced, "settings-advanced", "Advanced"),
    ] {
        let mut button =
            choice(key, label, current == section, t).on_press(move |s: &mut AppState| match section {
                Section::Appearance => s.open_appearance(t.prefer_dark),
                _ => s.settings = Some(section),
            });
        if current == section {
            title = label;
            button = button.autofocus();
        }
        nav = nav.child(button);
    }
    let content = match current {
        Section::Advanced => advanced(s, t),
        Section::Appearance => appearance::section(s, t),
        Section::Account => account(s, t),
    };
    let header = row()
        .w_full()
        .h(60.0)
        .center_y()
        .px(22.0)
        .child(text(title).font(t.title()).color(t.text))
        .child(spacer())
        .child(pill_btn("settings-close", "Close", false, t).on_press(AppState::close_settings));
    let body = col().h_full().grow(1.0).min_w(0.0).child(header).child(hairline(t.separator)).child(
        col()
            .key(format!("settings-{title}-scroll"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(col().w_full().padding(12.0).child(content)),
    );
    let panel = row()
        .key("settings")
        .role("dialog")
        .label("Settings")
        .modal(true, AppState::close_settings)
        .focus_return("settings-open")
        .w_frac(0.9)
        .max_w(1000.0)
        .h_frac(0.9)
        .fill(t.bg)
        .radius(radius::MD)
        .clip_rounded(radius::MD)
        .border(1.0, t.card_border)
        .child(nav)
        .child(body);
    Some(
        col()
            .key("settings-scrim")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(t.scrim())
            .center()
            .child(panel),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rixmat_sdk::FakeBackend;

    #[test]
    fn verify_from_room_with_emojis() {
        let mut rt = rt();
        assert!(rt.find("recovery-key-input").is_none());
        rt.click("verify-device");
        assert!(rt.find("recovery-key-input").is_some());
        rt.click("start-sas");
        rt.click("mismatch-sas");
        rt.click("dismiss-verify");
        rt.click("start-sas");
        rt.click("confirm-sas");
        assert_eq!(rt.state.snap.verify, VerifyState::Verified);
        rt.click("settings-close");
        assert!(rt.find("verification-notice").is_none());
    }

    #[test]
    fn accept_verification_in_account() {
        let mut backend = FakeBackend::new();
        backend.incoming_verification("@oskar:matrix.org");
        let state = AppState::new(Box::new(backend));
        let mut rt = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("verify-device");
        rt.click("accept-verify");
        assert!(rt.find("verify-sas").is_some());
    }

    #[test]
    fn unlock_from_room_with_recovery_key() {
        let mut rt = app_rt();
        rt.click("verify-device");
        rt.click("recovery-key-input");
        type_text(&mut rt, "EsTc abcd");
        rt.click("unlock-key");
        assert!(rt.state.recovery_key.text.is_empty());
        assert_eq!(rt.state.snap.verify, VerifyState::Verified);
    }
}
