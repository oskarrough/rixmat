//! Sign-in screen shown whenever the backend isn't signed in.

use crate::{AppState, field, pill_btn};
use rixmax_sdk::{Action, AuthState};
use rune::tok::{Theme, type_};
use rune::{Color, El, TextEdit, Tx, col, oklch, row, spacer, text};

const CARD_W: f32 = 380.0;

#[derive(Default)]
pub struct SignInForm {
    pub homeserver: TextEdit,
    pub username: TextEdit,
    pub password: TextEdit,
    pub use_password: bool,
}

impl SignInForm {
    fn homeserver(&self) -> String {
        let hs = self.homeserver.text.trim();
        if hs.is_empty() { "matrix.org".into() } else { hs.to_owned() }
    }

    pub fn browser_action(&self) -> Action {
        Action::SignIn { homeserver: self.homeserver() }
    }

    /// Clears the password field so it doesn't linger in UI state.
    pub fn password_action(&mut self) -> Action {
        let password = self.password.text.clone();
        self.password.replace_text("");
        Action::SignInPassword {
            homeserver: self.homeserver(),
            username: self.username.text.trim().to_owned(),
            password,
        }
    }
}

pub fn danger(dark: bool) -> Color {
    if dark { oklch(0.74, 0.14, 25.0) } else { oklch(0.52, 0.18, 25.0) }
}

fn primary(key: &str, label: &str, t: Theme, dark: bool) -> El {
    pill_btn(key, label, true, t, dark).w_full().h(crate::COMPOSER_H)
}

fn form(s: &AppState, error: Option<&str>, t: Theme, dark: bool) -> El {
    let f = &s.signin;
    let mut card = col()
        .gap(12.0)
        .child(text("Sign in to Matrix").font(type_::TITLE).color(t.text))
        .child(
            col()
                .gap(6.0)
                .child(text("Homeserver").font(type_::LABEL).color(t.text_secondary))
                .child(
                    field(&f.homeserver, "homeserver-input", "Homeserver", "matrix.org".into(), t, dark)
                        .w_full()
                        .on_edit(|s: &mut AppState| &mut s.signin.homeserver),
                ),
        );

    if let Some(error) = error {
        card = card.child(text(error.to_owned()).font(type_::LABEL).color(danger(dark)).wrap());
    }

    if f.use_password {
        card = card
            .child(
                field(&f.username, "username-input", "Username", "Username".into(), t, dark)
                    .w_full()
                    .on_edit(|s: &mut AppState| &mut s.signin.username),
            )
            .child(
                field(&f.password, "password-input", "Password", "Password".into(), t, dark)
                    .secure()
                    .w_full()
                    .on_edit(|s: &mut AppState| &mut s.signin.password)
                    .on_submit(|s: &mut AppState, _| s.sign_in_password()),
            )
            .child(primary("signin-password", "Sign in", t, dark).on_press(|s: &mut AppState| s.sign_in_password()));
    } else {
        card = card.child(
            primary("signin-browser", "Sign in in browser", t, dark)
                .on_press(|s: &mut AppState| s.dispatch(s.signin.browser_action())),
        );
    }

    let toggle = if f.use_password { "Use browser sign-in" } else { "Use password (local dev)" };
    card.child(
        row().child(spacer()).child(
            pill_btn("toggle-password", toggle, false, t, dark)
                .on_press(|s: &mut AppState| s.signin.use_password = !s.signin.use_password),
        ),
    )
}

fn waiting(auth_url: &str, t: Theme, dark: bool) -> El {
    col()
        .gap(12.0)
        .child(text("Finish sign-in in your browser").font(type_::TITLE).color(t.text))
        .child(
            text("If no browser opened, copy this link into one:")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(
            text(auth_url.to_owned())
                .key("auth-url")
                .font(type_::LABEL)
                .color(t.text)
                .selectable(true)
                .wrap_anywhere()
                .max_lines(4),
        )
        .child(
            row()
                .gap(8.0)
                .child(spacer())
                .child({
                    let url = auth_url.to_owned();
                    pill_btn("copy-auth-url", "Copy link", false, t, dark)
                        .on_press(move |_: &mut AppState, tx: &mut Tx| tx.copy(url.clone()))
                })
                .child(
                    pill_btn("cancel-signin", "Cancel", false, t, dark)
                        .on_press(|s: &mut AppState| s.dispatch(Action::CancelSignIn)),
                ),
        )
}

pub fn view(s: &AppState, t: Theme, dark: bool) -> El {
    let body = match &s.snap.auth {
        AuthState::Restoring => text("Restoring session...").font(type_::BODY).color(t.text_secondary),
        AuthState::SigningIn { auth_url } => waiting(auth_url, t, dark),
        AuthState::Failed(error) => form(s, Some(error), t, dark),
        AuthState::SignedOut | AuthState::SignedIn => form(s, None, t, dark),
    };
    let card = if matches!(s.snap.auth, AuthState::Restoring) {
        body
    } else {
        col()
            .key("signin-card")
            .w(CARD_W)
            .padding(24.0)
            .radius(rune::tok::radius::MD)
            .fill(t.card)
            .border(1.0, t.card_border)
            .child(body)
    };
    col().w_full().h_full().center().fill(t.bg).child(card)
}
