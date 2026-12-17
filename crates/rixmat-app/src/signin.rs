//! Sign-in screen shown whenever the backend isn't signed in.

use crate::theme::Colors;
use crate::{AppState, field, pill_btn};
use rixmat_sdk::{Action, AuthState};
use rune::tok::type_;
use rune::{El, TextEdit, Tx, col, row, spacer, text};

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

fn primary(key: &str, label: &str, t: Colors) -> El {
    pill_btn(key, label, true, t).w_full().h(crate::COMPOSER_H)
}

fn form(s: &AppState, notice: Option<&str>, error: Option<&str>, t: Colors) -> El {
    let f = &s.signin;
    let mut card = col().gap(12.0).child(text("Sign in to Matrix").font(type_::TITLE).color(t.text)).child(
        col().gap(6.0).child(text("Homeserver").font(type_::LABEL).color(t.text_secondary)).child(
            field(&f.homeserver, "homeserver-input", "Homeserver", "matrix.org".into(), t)
                .w_full()
                .on_edit(|s: &mut AppState| &mut s.signin.homeserver),
        ),
    );

    if let Some(notice) = notice {
        card = card.child(
            text(notice.to_owned()).key("signin-notice").font(type_::LABEL).color(t.text_secondary).wrap(),
        );
    }
    if let Some(error) = error {
        card =
            card.child(text(error.to_owned()).key("signin-error").font(type_::LABEL).color(t.danger).wrap());
    }

    if f.use_password {
        card = card
            .child(
                field(&f.username, "username-input", "Username", "Username".into(), t)
                    .w_full()
                    .on_edit(|s: &mut AppState| &mut s.signin.username),
            )
            .child(
                field(&f.password, "password-input", "Password", "Password".into(), t)
                    .secure()
                    .w_full()
                    .on_edit(|s: &mut AppState| &mut s.signin.password)
                    .on_submit(|s: &mut AppState, _| s.sign_in_password()),
            )
            .child(
                primary("signin-password", "Sign in", t).on_press(|s: &mut AppState| s.sign_in_password()),
            );
    } else {
        card = card.child(
            primary("signin-browser", "Sign in in browser", t)
                .on_press(|s: &mut AppState| s.dispatch(s.signin.browser_action())),
        );
    }

    let toggle = if f.use_password { "Use browser sign-in" } else { "Use password (local dev)" };
    card.child(
        row().child(spacer()).child(
            pill_btn("toggle-password", toggle, false, t)
                .on_press(|s: &mut AppState| s.signin.use_password = !s.signin.use_password),
        ),
    )
}

fn waiting(auth_url: &str, t: Colors) -> El {
    col()
        .gap(12.0)
        .child(text("Finish sign-in in your browser").font(type_::TITLE).color(t.text))
        .child(
            text("If no browser opened, copy this link into one:").font(type_::LABEL).color(t.text_secondary),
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
                    pill_btn("copy-auth-url", "Copy link", false, t)
                        .on_press(move |_: &mut AppState, tx: &mut Tx| tx.copy(url.clone()))
                })
                .child(
                    pill_btn("cancel-signin", "Cancel", false, t)
                        .on_press(|s: &mut AppState| s.dispatch(Action::CancelSignIn)),
                ),
        )
}

pub fn view(s: &AppState, t: Colors) -> El {
    let body = match &s.snap.auth {
        AuthState::Restoring => text("Restoring session...").font(type_::BODY).color(t.text_secondary),
        AuthState::SigningIn { auth_url } => waiting(auth_url, t),
        AuthState::Failed(error) => form(s, None, Some(error), t),
        AuthState::Notice(notice) => form(s, Some(notice), None, t),
        AuthState::SignedOut | AuthState::SignedIn => form(s, None, None, t),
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
