#![forbid(unsafe_code)]

mod gif_picker;
mod notify;
mod signin;

use gif_picker::GifPicker;
use rixmax_sdk::{
    Action, AuthState, Backend, FakeBackend, Feature, MatrixBackend, Message, MessageKind, Snapshot, VerifyState,
    gif::parse_gif_command,
};
use rune::tok::{self, Theme, radius, type_};
use rune::{
    Align, App, AppHandle, AppSpec, Color, Cursor, Cx, El, ScrollSpec, TextEdit, col, el, hairline, row, spacer,
    text, text_input,
};

const COMPOSER_H: f32 = 36.0;

struct AppState {
    backend: Box<dyn Backend>,
    snap: Snapshot,
    signin: signin::SignInForm,
    draft: TextEdit,
    thread_draft: TextEdit,
    recovery_key: TextEdit,
    invite: TextEdit,
    new_name: TextEdit,
    creating: bool,
    new_encrypted: bool,
    /// Message whose raw event the debug inspector shows.
    inspected: Option<String>,
    gifs: GifPicker,
    /// A failure on this side of the backend, such as a GIF search.
    error: Option<String>,
    /// Lets background work reach the UI; `None` with fake data.
    handle: Option<AppHandle<AppState>>,
    notifier: notify::Notifier,
    /// Whether the window has focus, so the open room doesn't notify.
    focused: bool,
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
            invite: TextEdit::default(),
            new_name: TextEdit::default(),
            creating: false,
            new_encrypted: true,
            inspected: None,
            gifs: GifPicker::Closed,
            error: None,
            handle: None,
            notifier: notify::Notifier::default(),
            focused: true,
        }
    }

    fn error(&self) -> Option<&str> {
        self.error.as_deref().or(self.snap.last_error.as_deref())
    }

    fn dismiss_error(&mut self) {
        self.error = None;
        self.dispatch(Action::DismissError);
    }

    fn create(&mut self, space: bool) {
        let name = self.new_name.text.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.new_name.replace_text("");
        self.creating = false;
        self.dispatch(if space {
            Action::CreateSpace { name }
        } else {
            Action::CreateRoom {
                name,
                encrypted: self.new_encrypted,
                space_id: self.snap.active_space.clone(),
            }
        });
    }

    fn invite(&mut self) {
        let user_id = self.invite.text.trim().to_owned();
        let Some(room_id) = self.snap.active_room.clone() else {
            return;
        };
        if user_id.is_empty() {
            return;
        }
        self.invite.replace_text("");
        self.dispatch(Action::InviteUser { room_id, user_id });
    }

    fn react(&mut self, event_id: String, key: &str) {
        let Some(room_id) = self.snap.active_room.clone() else {
            return;
        };
        self.dispatch(Action::ToggleReaction { room_id, event_id, key: key.into() });
    }

    fn refresh(&mut self) {
        self.snap = self.backend.snapshot();
        let notes = self.notifier.diff(&self.snap, self.focused);
        if self.handle.is_some() {
            notify::post(notes);
        }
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
        if let Some(query) = parse_gif_command(&body) {
            return self.search_gifs(query);
        }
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
        VerifyState::ComparingEmojis(_) | VerifyState::Waiting => "Verifying",
        VerifyState::IncomingRequest { .. } => "Verification request",
        VerifyState::NeedsUnlock | VerifyState::Failed(_) => "Unverified",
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
        .children(
            [
                ("feat-spaces", "Spaces", Feature::Spaces, f.spaces),
                ("feat-invites", "Invites", Feature::Invites, f.invites),
                ("feat-threads", "Threads", Feature::Threads, f.threads),
                ("feat-verify", "Verify", Feature::VerifyBanner, f.verify_banner),
                ("feat-debug", "Debug", Feature::DebugInspector, f.debug_inspector),
            ]
            .map(|(key, label, feature, on)| {
                pill_btn(key, label, on, t, dark)
                    .on_press(move |s: &mut AppState| s.dispatch(Action::ToggleFeature(feature)))
            }),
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

    let rooms_header = row()
        .w_full()
        .center_y()
        .child(text("Rooms").font(type_::LABEL).color(t.text_secondary))
        .child(spacer())
        .child(
            pill_btn("new-toggle", if s.creating { "×" } else { "+" }, s.creating, t, dark)
                .h(22.0)
                .px(8.0)
                .help(if s.creating { "Cancel" } else { "New room or space" })
                .on_press(|s: &mut AppState| s.creating = !s.creating),
        );
    list = list.child(if show_invites { rooms_header.pt(10.0) } else { rooms_header });
    if s.creating {
        list = list.child(create_form(s, t, dark));
    }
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

fn create_form(s: &AppState, t: Theme, dark: bool) -> El {
    col()
        .key("create-form")
        .w_full()
        .gap(6.0)
        .pb(6.0)
        .child(
            field(&s.new_name, "new-name-input", "Name", "Name".into(), t, dark)
                .w_full()
                .on_edit(|s: &mut AppState| &mut s.new_name)
                .on_submit(|s: &mut AppState, _| s.create(false)),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(
                    pill_btn("new-encrypted", "Encrypted", s.new_encrypted, t, dark)
                        .on_press(|s: &mut AppState| s.new_encrypted = !s.new_encrypted),
                )
                .child(spacer())
                .child(pill_btn("create-space", "Space", false, t, dark).on_press(|s: &mut AppState| s.create(true)))
                .child(pill_btn("create-room", "Room", true, t, dark).on_press(|s: &mut AppState| s.create(false))),
        )
}

fn error_bar(s: &AppState, t: Theme, dark: bool) -> Option<El> {
    let message = s.error()?;
    Some(
        row()
            .key("error-bar")
            .w_full()
            .px(16.0)
            .py(8.0)
            .gap(10.0)
            .center_y()
            .fill(signin::danger(dark).alpha(0.14))
            .child(text(message.to_owned()).font(type_::LABEL).color(t.text).grow(1.0).shrink().wrap())
            .child(pill_btn("dismiss-error", "Dismiss", false, t, dark).on_press(|s: &mut AppState| s.dismiss_error())),
    )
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
        VerifyState::IncomingRequest { sender, .. } => Some(
            row()
                .key("verify-incoming")
                .w_full()
                .px(16.0)
                .py(10.0)
                .gap(10.0)
                .center_y()
                .fill(accent.alpha(0.14))
                .child(
                    text(format!("{sender} wants to verify from another device."))
                        .font(type_::LABEL)
                        .color(t.text)
                        .grow(1.0)
                        .shrink()
                        .wrap(),
                )
                .child(
                    pill_btn("decline-verify", "Decline", false, t, dark)
                        .on_press(|s: &mut AppState| s.dispatch(Action::CancelVerification)),
                )
                .child(
                    pill_btn("accept-verify", "Verify", true, t, dark)
                        .on_press(|s: &mut AppState| s.dispatch(Action::AcceptVerification)),
                ),
        ),
        VerifyState::Failed(msg) => Some(
            row()
                .key("verify-failed")
                .w_full()
                .px(16.0)
                .py(10.0)
                .gap(10.0)
                .center_y()
                .fill(accent.alpha(0.12))
                .child(text(msg.clone()).font(type_::LABEL).color(t.text).grow(1.0).shrink().wrap())
                .child(
                    pill_btn("dismiss-verify", "Dismiss", true, t, dark)
                        .on_press(|s: &mut AppState| s.dispatch(Action::CancelVerification)),
                ),
        ),
        VerifyState::Waiting => Some(
            row()
                .key("verify-waiting")
                .w_full()
                .px(16.0)
                .py(10.0)
                .gap(10.0)
                .center_y()
                .fill(accent.alpha(0.12))
                .child(
                    text("Waiting for your other device…")
                        .font(type_::LABEL)
                        .color(t.text)
                        .grow(1.0)
                        .shrink()
                        .wrap(),
                )
                .child(
                    pill_btn("cancel-verify", "Cancel", false, t, dark)
                        .on_press(|s: &mut AppState| s.dispatch(Action::CancelVerification)),
                ),
        ),
        VerifyState::ComparingEmojis(emojis) => {
            let emojis = row().gap(2.0).children(emojis.iter().map(|(sym, name)| {
                col()
                    .w(60.0)
                    .gap(2.0)
                    .items_center()
                    .child(text(sym.clone()).font(rune::TextStyle::new(22.0, 400.0)))
                    .child(text(name.clone()).font(type_::LABEL).color(t.text_secondary))
            }));
            Some(
                col()
                    .key("verify-sas")
                    .w_full()
                    .px(16.0)
                    .py(10.0)
                    .gap(8.0)
                    .fill(accent.alpha(0.14))
                    .child(text("Do these match your other device?").font(type_::LABEL).color(t.text))
                    .child(emojis)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .child(spacer())
                            .child(
                                pill_btn("mismatch-sas", "They don't match", false, t, dark)
                                    .on_press(|s: &mut AppState| s.dispatch(Action::MismatchEmojis)),
                            )
                            .child(
                                pill_btn("confirm-sas", "They match", true, t, dark)
                                    .on_press(|s: &mut AppState| s.dispatch(Action::ConfirmEmojis)),
                            ),
                    ),
            )
        }
    }
}

const QUICK_REACTION: &str = "👍";

/// One message: sender and time, body (or an image badge), reactions, thread
/// link, and the raw event when the debug inspector has it open.
fn message_row(s: &AppState, m: &Message, in_thread: bool, t: Theme, dark: bool) -> El {
    let debug = s.snap.features.debug_inspector;
    let inspected = debug && s.inspected.as_deref() == Some(m.id.as_str());
    let mut card = col()
        .key(format!("msg-{}", m.id))
        .w_full()
        .gap(4.0)
        .py(4.0)
        .px(6.0)
        .radius(radius::SM)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(text(m.sender.clone()).font(type_::LABEL).color(t.text))
                .child(text(m.time.clone()).font(type_::LABEL).color(t.text_secondary)),
        )
        .child(message_body(m, t, dark));
    if debug {
        let id = m.id.clone();
        card = card
            .cursor(Cursor::Pointer)
            .hover_fill(t.hover)
            .fill(if inspected { t.control_off } else { Color::TRANSPARENT })
            .on_press(move |s: &mut AppState| {
                s.inspected = if s.inspected.as_ref() == Some(&id) { None } else { Some(id.clone()) };
            });
    }

    let mut actions = row().gap(6.0).center_y();
    for r in &m.reactions {
        let (id, key) = (m.id.clone(), r.key.clone());
        actions = actions.child(
            pill_btn(&format!("react-{}-{}", m.id, r.key), &format!("{} {}", r.key, r.count), r.by_me, t, dark)
                .h(22.0)
                .px(8.0)
                .on_press(move |s: &mut AppState| s.react(id.clone(), &key)),
        );
    }
    if !m.reactions.iter().any(|r| r.key == QUICK_REACTION) {
        let id = m.id.clone();
        actions = actions.child(
            pill_btn(&format!("quick-react-{}", m.id), &format!("+{QUICK_REACTION}"), false, t, dark)
                .h(22.0)
                .px(8.0)
                .fill(Color::TRANSPARENT)
                .help("React")
                .on_press(move |s: &mut AppState| s.react(id.clone(), QUICK_REACTION)),
        );
    }
    if !in_thread && s.snap.features.threads {
        let replies = s.snap.thread_reply_count(&m.id);
        let label = match replies {
            0 => "Reply in thread".to_owned(),
            1 => "1 reply".to_owned(),
            n => format!("{n} replies"),
        };
        let id = m.id.clone();
        actions = actions.child(
            pill_btn(&format!("open-thread-{}", m.id), &label, replies > 0, t, dark)
                .h(22.0)
                .px(8.0)
                .fill(if replies > 0 { tok::accent(0, dark).alpha(0.22) } else { Color::TRANSPARENT })
                .on_press(move |s: &mut AppState| s.dispatch(Action::OpenThread(Some(id.clone())))),
        );
    }
    card = card.child(actions);

    if inspected {
        let raw = m.raw_json.clone().unwrap_or_else(|| "No raw event for this message yet.".into());
        card = card.child(
            el().key(format!("raw-{}", m.id))
                .w_full()
                .padding(10.0)
                .radius(radius::SM)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .child(text(raw).font(type_::LABEL.mono()).color(t.text).wrap().selectable(true)),
        );
    }
    card
}

fn message_body(m: &Message, t: Theme, dark: bool) -> El {
    let MessageKind::Image { mime, width, height, .. } = &m.kind else {
        return text(m.body.clone()).font(type_::BODY).color(t.text).wrap();
    };
    let badge = if mime.as_deref() == Some("image/gif") { "GIF" } else { "Image" };
    let mut r = row()
        .gap(8.0)
        .center_y()
        .padding(8.0)
        .radius(radius::SM)
        .fill(t.control_off)
        .w_fit()
        .child(
            el().px(6.0)
                .py(2.0)
                .radius(radius::SM)
                .fill(tok::accent(0, dark))
                .child(text(badge).font(type_::LABEL).color(Color::WHITE)),
        )
        .child(text(m.body.clone()).font(type_::BODY).color(t.text).shrink().truncate());
    if let (Some(w), Some(h)) = (width, height) {
        r = r.child(text(format!("{w}×{h}")).font(type_::LABEL).color(t.text_secondary));
    }
    r
}

fn timeline_pane(s: &AppState, t: Theme, dark: bool) -> El {
    let title = s
        .snap
        .active_room_info()
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "No room".into());

    let mut feed = col().w_full().gap(10.0).padding(16.0);
    for m in s.snap.timeline_messages() {
        feed = feed.child(message_row(s, m, false, t, dark));
    }

    let composer = row()
        .key("composer")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .center_y()
        .child(
            field(&s.draft, "draft-input", "Message", format!("Message {title}  ·  /gif to search"), t, dark)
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
        .child(room_header(s, title, t, dark))
        .child(hairline(t.card_border));

    for bar in [error_bar(s, t, dark), verify_banner(s, t, dark)].into_iter().flatten() {
        pane = pane.child(bar).child(hairline(t.card_border));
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
    .children(gif_picker::strip(s, t, dark))
    .child(composer)
}

fn room_header(s: &AppState, title: String, t: Theme, dark: bool) -> El {
    let room = s.snap.active_room_info();
    let mut header = row()
        .key("room-header")
        .w_full()
        .h(46.0)
        .px(16.0)
        .gap(8.0)
        .center_y()
        .child(text(title).font(type_::TITLE).color(t.text).shrink().truncate());
    if room.is_some_and(|r| r.encrypted) {
        header = header.child(text("Encrypted").font(type_::LABEL).color(t.text_secondary));
    }
    header = header.child(spacer());
    if room.is_some() {
        header = header.child(
            field(&s.invite, "invite-input", "Invite", "Invite @user:server".into(), t, dark)
                .w(200.0)
                .h(28.0)
                .on_edit(|s: &mut AppState| &mut s.invite)
                .on_submit(|s: &mut AppState, _| s.invite()),
        );
    }
    header
}

fn thread_pane(s: &AppState, t: Theme, dark: bool) -> El {
    let mut feed = col().w_full().gap(10.0).padding(14.0);
    for m in s.snap.thread_messages() {
        feed = feed.child(message_row(s, m, true, t, dark));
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
            ("debug", |s| {
                s.dispatch(Action::ToggleFeature(Feature::DebugInspector));
                s.dispatch(Action::OpenThread(None));
                s.search_gifs("party");
                s.inspected = Some("m2".into());
                s.creating = true;
                s.dispatch(Action::DismissError);
                s.snap.last_error = Some("Cannot invite @bob:localhost: User not found".into());
            }),
            ("minimal", |s| {
                s.dispatch(Action::ToggleFeature(Feature::Spaces));
                s.dispatch(Action::ToggleFeature(Feature::Invites));
                s.dispatch(Action::ToggleFeature(Feature::Threads));
                s.dispatch(Action::StartEmojiVerify);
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
    let app = App::new(spec()).on_focus(|s, focused, _| s.focused = focused);
    if use_fake() {
        return app.run();
    }
    let handle = app.handle();
    notify::on_click(handle.clone());
    app.init(move || {
        let ui = handle.clone();
        match MatrixBackend::new(move || ui.update(|s: &mut AppState, _| s.refresh())) {
            Ok(backend) => AppState { handle: Some(handle), ..AppState::new(Box::new(backend)) },
            Err(e) => {
                let mut state = AppState::new(Box::new(FakeBackend::new()));
                state.snap.auth = AuthState::Failed(format!("Cannot start the Matrix backend: {e}"));
                state
            }
        }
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
    fn create_invite_react_and_inspect() {
        let mut rt = rt();
        rt.click("new-toggle");
        rt.frame(1.0 / 60.0);
        rt.state.new_name.replace_text("#ops");
        rt.click("new-encrypted");
        rt.click("create-room");
        let room = rt.state.snap.active_room_info().unwrap();
        assert!(room.name == "#ops" && !room.encrypted);
        assert!(!rt.state.creating);

        rt.click("room-r-general");
        rt.frame(1.0 / 60.0);
        rt.click("quick-react-m1");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.snap.messages[0].reactions.len(), 1);
        rt.click("react-m1-👍");
        assert!(rt.state.snap.messages[0].reactions.is_empty());

        rt.state.invite.replace_text("@bob:localhost");
        rt.state.invite();
        assert!(rt.state.invite.text.is_empty());

        rt.click("feat-debug");
        rt.frame(1.0 / 60.0);
        rt.click("msg-m1");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("raw-m1").is_some());
        rt.click("msg-m1");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("raw-m1").is_none());
    }

    #[test]
    fn gif_command_offers_picks_and_sends_one() {
        let mut rt = rt();
        rt.state.draft.replace_text("/gif cats");
        rt.click("send-main");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("gif-strip").is_some());
        assert!(rt.state.draft.text.is_empty());
        rt.click("gif-pick-1");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("gif-strip").is_none());
        let sent = rt.state.snap.messages.last().unwrap();
        assert_eq!(sent.body, "cats thumbs up");
        assert!(matches!(&sent.kind, MessageKind::Image { mime: Some(m), .. } if m == "image/gif"));
    }

    #[test]
    fn errors_show_until_dismissed() {
        let mut rt = rt();
        rt.state.error = Some("GIF search failed".into());
        // Direct state edits don't rerun the view; any click does.
        rt.click("feat-debug");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("error-bar").is_some());
        rt.click("dismiss-error");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("error-bar").is_none());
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
