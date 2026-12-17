use crate::{AppState, Colors, feature_on, pill_btn, theme, verification_status};
use rixmat_sdk::{Action, Feature};
use rune::tok::{radius, type_};
use rune::{Cursor, Cx, El, ScrollSpec, col, el, hairline, row, spacer, text};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Features,
    Appearance,
    Account,
}

impl AppState {
    pub fn open_settings(&mut self) {
        self.close_palette();
        self.settings = Some(Section::Features);
    }

    fn close_settings(&mut self) {
        self.settings = None;
    }
}

fn control(key: &str, label: &str, t: Colors) -> El {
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
        .child(text(label.to_owned()).font(type_::BODY).color(t.text).shrink().truncate());
    if selected { button.fill(t.accent.alpha(0.18)) } else { button }
}

fn features(s: &AppState, t: Colors, compact: bool) -> El {
    let mut list = col().w_full().gap(4.0);
    for (key, label, feature, detail) in [
        ("feat-spaces", "Spaces", Feature::Spaces, "Show the space switcher beside your rooms."),
        ("feat-invites", "Invites", Feature::Invites, "Show invitations above the room list."),
        ("feat-threads", "Threads", Feature::Threads, "Show replies in a side panel."),
        (
            "feat-verify",
            "Verification banner",
            Feature::VerifyBanner,
            "Show verification prompts above the conversation.",
        ),
        ("feat-debug", "Debug inspector", Feature::DebugInspector, "Click a message to see its raw event."),
    ] {
        let on = feature_on(&s.snap.features, feature);
        let switch = row()
            .w(36.0)
            .h(20.0)
            .center_y()
            .radius(10.0)
            .fill(if on { t.accent } else { t.control_off })
            .child(el().w(14.0).h(14.0).radius(7.0).ml(if on { 19.0 } else { 3.0 }).fill(if on {
                t.on_accent
            } else {
                t.text_secondary
            }));
        let copy = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(4.0)
            .child(text(label).font(type_::BODY).color(t.text).w_full().wrap())
            .child(text(detail).font(type_::LABEL).color(t.text_secondary).w_full().wrap());
        list = list.child(
            control(key, label, t)
                .role("switch")
                .checked(on)
                .py(if compact { 8.0 } else { 14.0 })
                .on_press(move |s: &mut AppState| s.toggle(feature))
                .child(copy)
                .child(switch),
        );
    }
    list
}

fn appearance(s: &AppState, t: Colors) -> El {
    let mut themes = theme::presets();
    if !themes.contains(&s.theme) {
        themes.push(s.theme.clone());
    }
    col().w_full().gap(4.0).children(themes.into_iter().enumerate().map(|(i, doc)| {
        let active = doc == s.theme;
        let mut button = choice(&format!("theme-{i}"), &doc.name, active, t)
            .on_press(move |s: &mut AppState| s.set_theme(doc.clone()));
        if active {
            button = button.child(spacer()).child(text("Active").font(type_::LABEL).color(t.text));
        }
        button
    }))
}

fn account(s: &AppState, t: Colors) -> El {
    col()
        .w_full()
        .px(10.0)
        .gap(10.0)
        .child(text(s.snap.user_id.clone()).font(type_::BODY).color(t.text).w_full().wrap_anywhere())
        .child(text(verification_status(s)).font(type_::LABEL).color(t.text_secondary))
        .child(
            row().pt(12.0).child(
                control("sign-out", "Sign out", t)
                    .w(90.0)
                    .center()
                    .fill(t.danger.alpha(0.12))
                    .child(text("Sign out").font(type_::BODY).color(t.danger))
                    .on_press(|s: &mut AppState| s.dispatch(Action::SignOut)),
            ),
        )
}

pub fn overlay(s: &AppState, t: Colors, cx: &Cx<AppState>) -> Option<El> {
    let current = s.settings?;
    let mut nav =
        col().w_frac(0.24).min_w(134.0).h_full().fill(t.card).px(10.0).gap(4.0).child(
            row().h(60.0).center_y().px(10.0).child(text("Settings").font(type_::TITLE).color(t.text)),
        );
    let mut title = "";
    for (section, key, label) in [
        (Section::Features, "settings-features", "Features"),
        (Section::Appearance, "settings-appearance", "Appearance"),
        (Section::Account, "settings-account", "Account"),
    ] {
        let mut button = choice(key, label, current == section, t)
            .on_press(move |s: &mut AppState| s.settings = Some(section));
        if current == section {
            title = label;
            button = button.autofocus();
        }
        nav = nav.child(button);
    }
    let content = match current {
        Section::Features => features(s, t, cx.window_height() < 480.0),
        Section::Appearance => appearance(s, t),
        Section::Account => account(s, t),
    };
    let header = row()
        .w_full()
        .h(60.0)
        .center_y()
        .px(22.0)
        .child(text(title).font(type_::TITLE).color(t.text))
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
