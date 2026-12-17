#![forbid(unsafe_code)]

mod signin;

use rixmax_sdk::{
    Action, AuthState, Backend, FakeBackend, Feature, MatrixBackend, Message, Snapshot, VerifyState,
};
use rune::tok::{self, Theme, radius, type_};
use rune::{
    Align, App, AppSpec, Color, Cursor, Cx, El, ScrollSpec, TextEdit, col, el, hairline, row, spacer, text,
    text_input,
};

const COMPOSER_H: f32 = 36.0;

struct AppState {
    backend: Box<dyn Backend>,
    snap: Snapshot,
    signin: signin::SignInForm,
    draft: TextEdit,
    thread_draft: TextEdit,
    recovery_key: TextEdit,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(Box::new(FakeBackend::new()))
    }
}

impl AppState {
    fn new(backend: Box<dyn Backend>) -> Self {
        Self {
            snap: backend.snapshot(),
            backend,
            signin: signin::SignInForm::default(),
            draft: TextEdit::default(),
            thread_draft: TextEdit::default(),
            recovery_key: TextEdit::default(),
        }
    }

    fn refresh(&mut self) {
        self.snap = self.backend.snapshot();
    }

    fn dispatch(&mut self, action: Action) {
        self.backend.dispatch(action);
        self.refresh();
    }

    fn sign_in_password(&mut self) {
        let action = self.signin.password_action();
        self.dispatch(action);
    }

    fn send_main(&mut self) {
        let Some(room_id) = self.snap.active_room.clone() else {
            return;
        };
        let body = self.draft.text.clone();
        if body.trim().is_empty() {
            return;
        }
        self.draft.replace_text("");
        self.dispatch(Action::SendMessage {
            room_id,
            body,
            thread_root: None,
        });
    }

    fn send_thread(&mut self) {
        let (Some(room_id), Some(root_id)) =
            (self.snap.active_room.clone(), self.snap.active_thread.clone())
        else {
            return;
        };
        let body = self.thread_draft.text.clone();
        if body.trim().is_empty() {
            return;
        }
        self.thread_draft.replace_text("");
        self.dispatch(Action::SendMessage {
            room_id,
            body,
            thread_root: Some(root_id),
        });
    }
}

fn pill_btn(key: &str, label: &str, active: bool, t: Theme, dark: bool) -> El {
    let accent = tok::accent(0, dark);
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

fn field(edit: &TextEdit, key: &str, label: &str, placeholder: String, t: Theme, dark: bool) -> El {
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
        .focus_border(tok::accent(0, dark))
}

fn top_bar(s: &AppState, t: Theme, dark: bool) -> El {
    let f = &s.snap.features;
    let status = match &s.snap.verify {
        VerifyState::Verified => "Verified",
        VerifyState::ComparingEmojis(_) => "Verifying",
        VerifyState::NeedsUnlock => "Unverified",
    };
    row()
        .key("top-bar")
        .w_full()
        .h(46.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .fill(t.card)
        .child(text("RIXMAX").font(type_::TITLE).color(t.text))
        .child(text(format!("{} · {}", s.snap.user_id, status)).font(type_::LABEL).color(t.text_secondary))
        .child(spacer())
        .child(
            pill_btn("feat-spaces", "Spaces", f.spaces, t, dark)
                .on_press(|s: &mut AppState| s.dispatch(Action::ToggleFeature(Feature::Spaces))),
        )
        .child(
            pill_btn("feat-invites", "Invites", f.invites, t, dark)
                .on_press(|s: &mut AppState| s.dispatch(Action::ToggleFeature(Feature::Invites))),
        )
        .child(
            pill_btn("feat-threads", "Threads", f.threads, t, dark)
                .on_press(|s: &mut AppState| s.dispatch(Action::ToggleFeature(Feature::Threads))),
        )
        .child(
            pill_btn("feat-verify", "Verify", f.verify_banner, t, dark)
                .on_press(|s: &mut AppState| s.dispatch(Action::ToggleFeature(Feature::VerifyBanner))),
        )
        .child(el().w(1.0).h(18.0).mx(4.0).fill(t.card_border))
        .child(
            pill_btn("sign-out", "Sign out", false, t, dark)
                .on_press(|s: &mut AppState| s.dispatch(Action::SignOut)),
        )
}

fn space_rail(s: &AppState, t: Theme, dark: bool) -> El {
    let accent = tok::accent(0, dark);
    let all_active = s.snap.active_space.is_none();
    let mut rail = col()
        .key("space-rail")
        .w(60.0)
        .h_full()
        .py(12.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .child(
            el().key("space-all")
                .role("button")
                .label("All spaces")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .size(38.0, 38.0)
                .center()
                .radius(radius::MD)
                .fill(if all_active { accent } else { t.control_off })
                .on_press(|s: &mut AppState| s.dispatch(Action::SelectSpace(None)))
                .child(text("All").font(type_::LABEL).color(if all_active { Color::WHITE } else { t.text })),
        );
    for space in &s.snap.spaces {
        let id = space.id.clone();
        let active = s.snap.active_space.as_deref() == Some(space.id.as_str());
        rail = rail.child(
            el().key(format!("space-{}", space.id))
                .role("button")
                .label(space.name.clone())
                .help(space.name.clone())
                .focusable(true)
                .cursor(Cursor::Pointer)
                .size(38.0, 38.0)
                .center()
                .radius(radius::MD)
                .fill(if active { accent } else { t.control_off })
                .on_press(move |s: &mut AppState| s.dispatch(Action::SelectSpace(Some(id.clone()))))
                .child(text(space.badge.clone()).font(type_::TITLE).color(if active { Color::WHITE } else { t.text })),
        );
    }
    rail
}

fn room_sidebar(s: &AppState, t: Theme, dark: bool) -> El {
    let accent = tok::accent(0, dark);
    let mut list = col().w_full().gap(4.0);

    let show_invites = s.snap.features.invites && !s.snap.invites.is_empty();
    if show_invites {
        list = list.child(text("Invites").font(type_::LABEL).color(t.text_secondary));
        for inv in &s.snap.invites {
            let accept_id = inv.room_id.clone();
            let decline_id = inv.room_id.clone();
            list = list.child(
                col()
                    .key(format!("inv-{}", inv.room_id))
                    .w_full()
                    .padding(8.0)
                    .gap(6.0)
                    .radius(radius::SM)
                    .fill(t.card)
                    .border(1.0, t.card_border)
                    .child(text(inv.name.clone()).font(type_::BODY).color(t.text))
                    .child(text(inv.inviter.clone()).font(type_::LABEL).color(t.text_secondary))
                    .child(
                        row()
                            .gap(6.0)
                            .child(
                                pill_btn(&format!("accept-{}", inv.room_id), "Join", true, t, dark)
                                    .on_press(move |s: &mut AppState| {
                                        s.dispatch(Action::AcceptInvite(accept_id.clone()))
                                    }),
                            )
                            .child(
                                pill_btn(&format!("decline-{}", inv.room_id), "Skip", false, t, dark)
                                    .on_press(move |s: &mut AppState| {
                                        s.dispatch(Action::DeclineInvite(decline_id.clone()))
                                    }),
                            ),
                    ),
            );
        }
    }

    let rooms_label = text("Rooms").font(type_::LABEL).color(t.text_secondary);
    list = list.child(if show_invites { rooms_label.pt(10.0) } else { rooms_label });
    for room in s.snap.visible_rooms() {
        let id = room.id.clone();
        let selected = s.snap.active_room.as_deref() == Some(room.id.as_str());
        let mut r = row()
            .key(format!("room-{}", room.id))
            .role("option")
            .focusable(true)
            .cursor(Cursor::Pointer)
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(8.0)
            .center_y()
            .radius(radius::SM)
            .fill(if selected { accent.alpha(0.18) } else { Color::TRANSPARENT })
            .hover_fill(t.hover)
            .on_press(move |s: &mut AppState| s.dispatch(Action::SelectRoom(id.clone())))
            .child(text(room.name.clone()).font(type_::BODY).color(t.text).grow(1.0).truncate());
        if room.unread > 0 {
            r = r.child(
                el().px(6.0)
                    .py(2.0)
                    .radius(9.0)
                    .fill(accent)
                    .child(text(room.unread.to_string()).font(type_::LABEL).color(Color::WHITE)),
            );
        }
        list = list.child(r);
    }

    col()
        .key("room-sidebar")
        .w(240.0)
        .h_full()
        .min_h(0.0)
        .padding(12.0)
        .gap(8.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(list)
}

fn verify_banner(s: &AppState, t: Theme, dark: bool) -> Option<El> {
    if !s.snap.features.verify_banner {
        return None;
    }
    let accent = tok::accent(0, dark);
    match &s.snap.verify {
        VerifyState::Verified => None,
        VerifyState::NeedsUnlock => Some(
            row()
                .key("verify-banner")
                .w_full()
                .px(16.0)
                .py(10.0)
                .gap(10.0)
                .center_y()
                .fill(accent.alpha(0.12))
                .child(
                    text("Unverified device. Unlock to read encrypted history.")
                        .font(type_::LABEL)
                        .color(t.text)
                        .grow(1.0)
                        .shrink()
                        .wrap(),
                )
                .child(
                    field(&s.recovery_key, "recovery-key-input", "Recovery key", "Recovery key".into(), t, dark)
                        .w(180.0)
                        .on_edit(|s: &mut AppState| &mut s.recovery_key)
                        .on_submit(|s: &mut AppState, _| {
                            let k = s.recovery_key.text.clone();
                            s.recovery_key.replace_text("");
                            s.dispatch(Action::UnlockWithKey(k));
                        }),
                )
                .child(
                    pill_btn("start-sas", "Verify with emojis", true, t, dark)
                        .on_press(|s: &mut AppState| s.dispatch(Action::StartEmojiVerify)),
                ),
        ),
        VerifyState::ComparingEmojis(emojis) => {
            let labels = emojis
                .iter()
                .map(|(sym, name)| format!("{sym} {name}"))
                .collect::<Vec<_>>()
                .join("  ");
            Some(
                row()
                    .key("verify-sas")
                    .w_full()
                    .px(16.0)
                    .py(10.0)
                    .gap(10.0)
                    .center_y()
                    .fill(accent.alpha(0.14))
                    .child(text(labels).font(type_::BODY).color(t.text).grow(1.0).shrink().wrap())
                    .child(
                        pill_btn("confirm-sas", "They match", true, t, dark)
                            .on_press(|s: &mut AppState| s.dispatch(Action::ConfirmEmojis)),
                    ),
            )
        }
    }
}

fn message_row(m: &Message, reply_count: usize, show_threads: bool, t: Theme, dark: bool) -> El {
    let id = m.id.clone();
    let mut card = col()
        .key(format!("msg-{}", m.id))
        .w_full()
        .gap(3.0)
        .py(4.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(text(m.sender.clone()).font(type_::LABEL).color(t.text))
                .child(text(m.time.clone()).font(type_::LABEL).color(t.text_secondary)),
        )
        .child(text(m.body.clone()).font(type_::BODY).color(t.text).wrap());

    if show_threads {
        let label = if reply_count > 0 {
            format!("{reply_count} {}", if reply_count == 1 { "reply" } else { "replies" })
        } else {
            "Reply in thread".into()
        };
        card = card.child(
            row().child(
                pill_btn(&format!("open-thread-{}", m.id), &label, reply_count > 0, t, dark)
                    .on_press(move |s: &mut AppState| s.dispatch(Action::OpenThread(Some(id.clone())))),
            ),
        );
    }
    card
}

fn timeline_pane(s: &AppState, t: Theme, dark: bool) -> El {
    let title = s
        .snap
        .active_room_info()
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "No room".into());

    let mut feed = col().w_full().gap(10.0).padding(16.0);
    for m in s.snap.timeline_messages() {
        let replies = s.snap.thread_reply_count(&m.id);
        feed = feed.child(message_row(m, replies, s.snap.features.threads, t, dark));
    }

    let composer = row()
        .key("composer")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .center_y()
        .child(
            field(&s.draft, "draft-input", "Message", format!("Message {title}"), t, dark)
                .grow(1.0)
                .shrink()
                .on_edit(|s: &mut AppState| &mut s.draft)
                .on_submit(|s: &mut AppState, _| s.send_main()),
        )
        .child(pill_btn("send-main", "Send", true, t, dark).h(COMPOSER_H).px(14.0).on_press(|s: &mut AppState| s.send_main()));

    let mut pane = col()
        .key("timeline-pane")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .child(
            row()
                .w_full()
                .h(42.0)
                .px(16.0)
                .center_y()
                .child(text(title).font(type_::TITLE).color(t.text)),
        )
        .child(hairline(t.card_border));

    if let Some(banner) = verify_banner(s, t, dark) {
        pane = pane.child(banner).child(hairline(t.card_border));
    }

    pane.child(
        col()
            .key("feed-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec { stick_bottom: true })
            .child(feed),
    )
    .child(hairline(t.card_border))
    .child(composer)
}

fn thread_pane(s: &AppState, t: Theme, dark: bool) -> El {
    let mut feed = col().w_full().gap(10.0).padding(14.0);
    for m in s.snap.thread_messages() {
        feed = feed.child(message_row(m, 0, false, t, dark));
    }

    col()
        .key("thread-pane")
        .w(300.0)
        .h_full()
        .min_h(0.0)
        .fill(t.card)
        .child(
            row()
                .w_full()
                .h(42.0)
                .px(14.0)
                .center_y()
                .justify_between()
                .child(text("Thread").font(type_::TITLE).color(t.text))
                .child(
                    pill_btn("close-thread", "Close", false, t, dark)
                        .on_press(|s: &mut AppState| s.dispatch(Action::OpenThread(None))),
                ),
        )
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
        .child(
            row()
                .w_full()
                .padding(12.0)
                .gap(8.0)
                .center_y()
                .child(
                    field(&s.thread_draft, "thread-input", "Thread reply", "Reply in thread".into(), t, dark)
                        .grow(1.0)
                        .shrink()
                        .on_edit(|s: &mut AppState| &mut s.thread_draft)
                        .on_submit(|s: &mut AppState, _| s.send_thread()),
                )
                .child(
                    pill_btn("send-thread", "Reply", true, t, dark)
                        .h(COMPOSER_H)
                        .px(14.0)
                        .on_press(|s: &mut AppState| s.send_thread()),
                ),
        )
}

fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    if s.snap.auth != AuthState::SignedIn {
        return signin::view(s, t, dark);
    }

    let mut main = row().w_full().grow(1.0).min_h(0.0);
    if s.snap.features.spaces {
        main = main.child(space_rail(s, t, dark));
    }
    main = main.child(room_sidebar(s, t, dark)).child(timeline_pane(s, t, dark));
    if s.snap.features.threads && s.snap.active_thread.is_some() {
        main = main.child(thread_pane(s, t, dark));
    }

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(top_bar(s, t, dark))
        .child(hairline(t.card_border))
        .child(main)
}

fn spec() -> AppSpec<AppState> {
    AppSpec {
        scenes: &[
            ("sas", |s| s.dispatch(Action::StartEmojiVerify)),
            ("minimal", |s| {
                s.dispatch(Action::ToggleFeature(Feature::Spaces));
                s.dispatch(Action::ToggleFeature(Feature::Invites));
                s.dispatch(Action::ToggleFeature(Feature::Threads));
                s.dispatch(Action::ConfirmEmojis);
            }),
            ("signin", |s| s.dispatch(Action::SignOut)),
            ("signin-password", |s| {
                s.dispatch(Action::SignOut);
                s.signin.use_password = true;
                s.signin.homeserver.replace_text("http://127.0.0.1:6167");
                s.snap.auth = AuthState::Failed("Password sign-in failed: Invalid username or password".into());
            }),
            ("signing-in", |s| {
                s.dispatch(Action::SignOut);
                s.snap.auth = AuthState::SigningIn {
                    auth_url: "https://account.matrix.org/authorize?response_type=code&client_id=01JRIXMAX&redirect_uri=http%3A%2F%2F127.0.0.1%3A41234%2Fcallback&state=abc123".into(),
                };
            }),
        ],
        ..AppSpec::new("RIXMAX", (1100.0, 720.0), AppState::default, view)
    }
}

/// Fake data with `--fake`, and always for headless renders so they never touch the network
/// or the session on disk.
fn use_fake() -> bool {
    rune::is_headless() || rune::extra_args().iter().any(|a| a == "--fake")
}

fn main() {
    let app = App::new(spec());
    if use_fake() {
        return app.run();
    }
    let handle = app.handle();
    app.init(move || {
        let backend = MatrixBackend::new(move || handle.update(|s: &mut AppState, _| s.refresh()))
            .expect("start the Matrix backend thread");
        AppState::new(Box::new(backend))
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn rt() -> Runtime<AppState> {
        let mut rt = Runtime::new(AppState::default(), view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn top_bar_toggles_panels() {
        let mut rt = rt();
        assert!(rt.find("space-rail").is_some());
        assert!(rt.find("thread-pane").is_some());
        assert!(rt.find("verify-banner").is_some());
        assert!(rt.find("inv-r-rune").is_some());

        for key in ["feat-spaces", "feat-threads", "feat-verify", "feat-invites"] {
            rt.click(key);
        }
        rt.frame(1.0 / 60.0);
        assert!(rt.find("space-rail").is_none());
        assert!(rt.find("thread-pane").is_none());
        assert!(rt.find("verify-banner").is_none());
        assert!(rt.find("inv-r-rune").is_none());
    }

    #[test]
    fn navigation_and_sending_go_through_backend() {
        let mut rt = rt();
        rt.click("space-s-home");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-maya"));
        rt.click("room-r-notes");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-notes"));

        rt.click("accept-r-rune");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-rune"));
        assert!(rt.state.snap.invites.is_empty());

        rt.click("space-s-arbe");
        rt.click("room-r-general");
        rt.click("open-thread-m1");
        assert_eq!(rt.state.snap.active_thread.as_deref(), Some("m1"));
        rt.state.thread_draft.replace_text("threaded");
        rt.click("send-thread");
        assert_eq!(rt.state.snap.thread_reply_count("m1"), 1);

        let before = rt.state.snap.timeline_messages().len();
        rt.state.draft.replace_text("hello matrix");
        rt.click("send-main");
        assert_eq!(rt.state.snap.timeline_messages().len(), before + 1);
        assert!(rt.state.draft.text.is_empty());
    }

    #[test]
    fn sign_out_then_sign_in_with_browser_or_password() {
        let mut rt = rt();
        rt.click("sign-out");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.snap.auth, AuthState::SignedOut);
        assert!(rt.find("signin-card").is_some());
        assert!(rt.find("top-bar").is_none());
        assert!(rt.find("password-input").is_none());

        rt.click("signin-browser");
        assert_eq!(rt.state.snap.auth, AuthState::SignedIn);

        rt.click("sign-out");
        rt.click("toggle-password");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("signin-browser").is_none());
        assert!(rt.find("username-input").is_some());
        rt.state.signin.username.replace_text("test");
        rt.state.signin.password.replace_text("hunter2");
        rt.click("signin-password");
        assert_eq!(rt.state.snap.auth, AuthState::SignedIn);
        assert!(rt.state.signin.password.text.is_empty());
    }
}
