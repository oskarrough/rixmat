#![forbid(unsafe_code)]

mod fake_gif;
mod gif_picker;
mod media;
mod notify;
mod palette;
mod popout;
mod prefs;
mod settings;
mod signin;
mod theme;

use gif_picker::{Composer, GifPicker};
use rixmat_sdk::{
    Action, AuthState, Backend, FakeBackend, Feature, MatrixBackend, Message, Snapshot, VerifyState,
    gif::parse_gif_command,
};
use rune::tok::{radius, type_};
use rune::{
    Align, App, AppHandle, AppSpec, Color, Cursor, Cx, El, KeyEvent, ScrollSpec, Spring, TextEdit, Tx, col,
    el, hairline, row, spacer, text, text_input,
};
use std::path::PathBuf;
use theme::{Colors, ThemeDoc};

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
    palette: palette::Palette,
    settings: Option<settings::Section>,
    theme: ThemeDoc,
    /// Where preferences are saved; `None` with fake data, so those runs leave no trace.
    prefs_path: Option<PathBuf>,
    images: media::Images,
    popouts: Vec<popout::Popout>,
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
            gifs: GifPicker::default(),
            error: None,
            handle: None,
            palette: palette::Palette::default(),
            settings: None,
            theme: ThemeDoc::default(),
            prefs_path: None,
            images: media::Images::default(),
            popouts: Vec::new(),
            notifier: notify::Notifier::default(),
            focused: true,
        }
    }

    /// Reads saved preferences from `path`, applies them, and saves there from now on.
    fn with_prefs(mut self, path: PathBuf) -> Self {
        match prefs::load(&path) {
            Ok(saved) => {
                self.theme = saved.theme();
                if let Some(flags) = &saved.features {
                    let want = rixmat_sdk::Features::from(flags);
                    for feature in [
                        Feature::Spaces,
                        Feature::Invites,
                        Feature::Threads,
                        Feature::VerifyBanner,
                        Feature::DebugInspector,
                    ] {
                        if feature_on(&self.snap.features, feature) != feature_on(&want, feature) {
                            self.dispatch(Action::ToggleFeature(feature));
                        }
                    }
                }
            }
            Err(e) => self.error = Some(e),
        }
        self.prefs_path = Some(path);
        self
    }

    fn save_prefs(&mut self) {
        let Some(path) = &self.prefs_path else {
            return;
        };
        if let Err(e) = prefs::save(path, &prefs::Prefs::new(&self.theme, &self.snap.features)) {
            self.error = Some(e);
        }
    }

    fn toggle(&mut self, feature: Feature) {
        self.dispatch(Action::ToggleFeature(feature));
        self.save_prefs();
    }

    fn set_theme(&mut self, theme: ThemeDoc) {
        self.theme = theme;
        self.save_prefs();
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
        let Some(m) = self.snap.messages.iter().find(|m| m.id == event_id && m.acknowledged()) else {
            return;
        };
        let room_id = m.room_id.clone();
        self.dispatch(Action::ToggleReaction { room_id, event_id, key: key.into() });
    }

    fn refresh(&mut self) {
        let before = account(&self.snap).map(str::to_owned);
        self.snap = self.backend.snapshot();
        if before.is_some() && account(&self.snap) != before.as_deref() {
            self.forget_account();
        }
        let notes = self.notifier.diff(&self.snap, self.focused);
        if self.handle.is_some() {
            notify::post(notes);
        }
    }

    /// Drops everything typed, opened or loaded for the account that just left,
    /// so none of it shows to the next one.
    fn forget_account(&mut self) {
        self.settings = None;
        self.close_palette();
        for edit in [
            &mut self.draft,
            &mut self.thread_draft,
            &mut self.recovery_key,
            &mut self.invite,
            &mut self.new_name,
        ] {
            edit.replace_text("");
        }
        self.creating = false;
        self.inspected = None;
        self.gifs = GifPicker::default();
        self.error = None;
        self.images.clear();
        self.notifier = notify::Notifier::default();
        self.popouts.drain(..).for_each(popout::Popout::close);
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
        if parse_gif_command(&body).is_some() {
            return self.gif_submit(Composer::Main);
        }
        self.draft.replace_text("");
        self.dispatch(Action::SendMessage { room_id, body, thread_root: None });
    }

    fn send_thread(&mut self) {
        let (Some(room_id), Some(root_id)) = (self.snap.active_room.clone(), self.snap.active_thread.clone())
        else {
            return;
        };
        let body = self.thread_draft.text.clone();
        if body.trim().is_empty() {
            return;
        }
        if parse_gif_command(&body).is_some() {
            return self.gif_submit(Composer::Thread);
        }
        self.thread_draft.replace_text("");
        self.dispatch(Action::SendMessage { room_id, body, thread_root: Some(root_id) });
    }
}

/// Who is signed in, if anyone.
fn account(snap: &Snapshot) -> Option<&str> {
    (snap.auth == AuthState::SignedIn).then_some(snap.user_id.as_str())
}

fn feature_on(f: &rixmat_sdk::Features, feature: Feature) -> bool {
    match feature {
        Feature::Spaces => f.spaces,
        Feature::Invites => f.invites,
        Feature::Threads => f.threads,
        Feature::VerifyBanner => f.verify_banner,
        Feature::DebugInspector => f.debug_inspector,
    }
}

fn pill_btn(key: &str, label: &str, active: bool, t: Colors) -> El {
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

fn field(edit: &TextEdit, key: &str, label: &str, placeholder: String, t: Colors) -> El {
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

fn verification_status(s: &AppState) -> &'static str {
    match &s.snap.verify {
        VerifyState::Verified => "Verified",
        VerifyState::ComparingEmojis(_) | VerifyState::Waiting => "Verifying",
        VerifyState::IncomingRequest { .. } => "Verification request",
        VerifyState::NeedsUnlock | VerifyState::Failed(_) => "Unverified",
    }
}

fn top_bar(s: &AppState, t: Colors) -> El {
    let status = verification_status(s);
    row()
        .key("top-bar")
        .w_full()
        .h(46.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .fill(t.card)
        .child(text("RIXMAT").font(type_::TITLE).color(t.text))
        .child(
            text(format!("{} · {}", s.snap.user_id, status))
                .shrink()
                .truncate()
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(spacer())
        .child(
            pill_btn("palette-open", &format!("Search  {}", palette::shortcut_label()), false, t)
                .fill(Color::TRANSPARENT)
                .border(1.0, t.card_border)
                .help("Jump to a room, person or action")
                .on_press(|s: &mut AppState, tx: &mut Tx| s.open_palette(tx)),
        )
        .child(pill_btn("settings-open", "Settings", false, t).on_press(AppState::open_settings))
}

fn space_rail(s: &AppState, t: Colors) -> El {
    let accent = t.accent;
    let all_active = s.snap.active_space.is_none();
    let mut rail =
        col().key("space-rail").w(60.0).h_full().py(12.0).gap(8.0).items_center().fill(t.card).child(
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
                .child(text("All").font(type_::LABEL).color(if all_active { t.on_accent } else { t.text })),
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
                .child(text(space.badge.clone()).font(type_::TITLE).color(if active {
                    t.on_accent
                } else {
                    t.text
                })),
        );
    }
    rail
}

fn room_sidebar(s: &AppState, t: Colors) -> El {
    let accent = t.accent;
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
                            .child(pill_btn(&format!("accept-{}", inv.room_id), "Join", true, t).on_press(
                                move |s: &mut AppState| s.dispatch(Action::AcceptInvite(accept_id.clone())),
                            ))
                            .child(pill_btn(&format!("decline-{}", inv.room_id), "Skip", false, t).on_press(
                                move |s: &mut AppState| s.dispatch(Action::DeclineInvite(decline_id.clone())),
                            )),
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
            pill_btn("new-toggle", if s.creating { "×" } else { "+" }, s.creating, t)
                .h(22.0)
                .px(8.0)
                .help(if s.creating { "Cancel" } else { "New room or space" })
                .on_press(|s: &mut AppState| s.creating = !s.creating),
        );
    list = list.child(if show_invites { rooms_header.pt(10.0) } else { rooms_header });
    if s.creating {
        list = list.child(create_form(s, t));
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
                    .child(text(room.unread.to_string()).font(type_::LABEL).color(t.on_accent)),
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

fn create_form(s: &AppState, t: Colors) -> El {
    col()
        .key("create-form")
        .w_full()
        .gap(6.0)
        .pb(6.0)
        .child(
            field(&s.new_name, "new-name-input", "Name", "Name".into(), t)
                .w_full()
                .on_edit(|s: &mut AppState| &mut s.new_name)
                .on_submit(|s: &mut AppState, _| s.create(false)),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(
                    pill_btn("new-encrypted", "Encrypted", s.new_encrypted, t)
                        .on_press(|s: &mut AppState| s.new_encrypted = !s.new_encrypted),
                )
                .child(spacer())
                .child(
                    pill_btn("create-space", "Space", false, t).on_press(|s: &mut AppState| s.create(true)),
                )
                .child(pill_btn("create-room", "Room", true, t).on_press(|s: &mut AppState| s.create(false))),
        )
}

fn error_bar(s: &AppState, t: Colors) -> Option<El> {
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

fn verify_banner(s: &AppState, t: Colors) -> Option<El> {
    if !s.snap.features.verify_banner {
        return None;
    }
    let accent = t.accent;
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
                    field(&s.recovery_key, "recovery-key-input", "Recovery key", "Recovery key".into(), t)
                        .secure()
                        .w(180.0)
                        .on_edit(|s: &mut AppState| &mut s.recovery_key)
                        .on_submit(|s: &mut AppState, _| {
                            let k = s.recovery_key.text.clone();
                            s.recovery_key.replace_text("");
                            s.dispatch(Action::UnlockWithKey(k));
                        }),
                )
                .child(
                    pill_btn("start-sas", "Verify with emojis", true, t)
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
                    pill_btn("decline-verify", "Decline", false, t)
                        .on_press(|s: &mut AppState| s.dispatch(Action::CancelVerification)),
                )
                .child(
                    pill_btn("accept-verify", "Verify", true, t)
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
                    pill_btn("dismiss-verify", "Dismiss", true, t)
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
                    pill_btn("cancel-verify", "Cancel", false, t)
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
                                pill_btn("mismatch-sas", "They don't match", false, t)
                                    .on_press(|s: &mut AppState| s.dispatch(Action::MismatchEmojis)),
                            )
                            .child(
                                pill_btn("confirm-sas", "They match", true, t)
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
fn message_row(s: &AppState, m: &Message, in_thread: bool, t: Colors) -> El {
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
                .child(text(media::clock(m)).font(type_::LABEL).color(t.text_secondary))
                .children(send_status(m, t)),
        )
        .child(media::body(s, m, t));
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

    // Until the server acknowledges it, there is no event to react to or reply under.
    if !m.acknowledged() {
        return card;
    }
    let mut actions = row().gap(6.0).center_y();
    for r in &m.reactions {
        let (id, key) = (m.id.clone(), r.key.clone());
        actions = actions.child(
            pill_btn(&format!("react-{}-{}", m.id, r.key), &format!("{} {}", r.key, r.count), r.by_me, t)
                .h(22.0)
                .px(8.0)
                .on_press(move |s: &mut AppState| s.react(id.clone(), &key)),
        );
    }
    if !m.reactions.iter().any(|r| r.key == QUICK_REACTION) {
        let id = m.id.clone();
        actions = actions.child(
            pill_btn(&format!("quick-react-{}", m.id), &format!("+{QUICK_REACTION}"), false, t)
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
            pill_btn(&format!("open-thread-{}", m.id), &label, replies > 0, t)
                .h(22.0)
                .px(8.0)
                .fill(if replies > 0 { t.accent.alpha(0.22) } else { Color::TRANSPARENT })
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
                .child(text(raw).font(type_::LABEL.mono()).color(t.text).wrap().w_full().selectable(true)),
        );
    }
    card
}

/// "Sending…" or "Not sent" beside our own message until the server has it.
fn send_status(m: &Message, t: Colors) -> Option<El> {
    let (label, color) = match (&m.failed, m.pending) {
        (Some(_), _) => ("Not sent", t.danger),
        (None, true) => ("Sending…", t.text_secondary),
        (None, false) => return None,
    };
    let mut status = text(label).font(type_::LABEL).color(color).key(format!("status-{}", m.id));
    if let Some(why) = &m.failed {
        status = status.help(why.clone());
    }
    Some(status)
}

fn timeline_pane(s: &AppState, t: Colors) -> El {
    let title = s.snap.active_room_info().map(|r| r.name.clone()).unwrap_or_else(|| "No room".into());

    let mut feed = col().w_full().gap(10.0).padding(16.0);
    for m in s.snap.timeline_messages() {
        feed = feed.child(message_row(s, m, false, t));
    }

    let composer = row()
        .key("composer")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .center_y()
        .child(
            field(&s.draft, "draft-input", "Message", format!("Message {title}  ·  /gif to search"), t)
                .grow(1.0)
                .shrink()
                .on_edit(|s: &mut AppState| &mut s.draft)
                .on_input_change(|s: &mut AppState, _: &mut Tx| s.gif_draft_changed(Composer::Main))
                .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                    s.gif_key(Composer::Main, ev, tx)
                })
                .on_submit(|s: &mut AppState, _| s.send_main()),
        )
        .child(
            pill_btn("send-main", "Send", true, t)
                .h(COMPOSER_H)
                .px(14.0)
                .on_press(|s: &mut AppState| s.send_main()),
        );

    let mut pane = col()
        .key("timeline-pane")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .child(room_header(s, title, t))
        .child(hairline(t.card_border));

    if s.snap.features.debug_inspector
        && let Some(perf) = rixmat_obs::snapshot()
    {
        let rss = perf.rss_mb.map_or_else(|| "–".into(), |n| format!("{n:.0}"));
        let threads = perf.threads.map_or_else(|| "–".into(), |n| n.to_string());
        let label = format!(
            "RSS {rss} MB · {threads} threads · frame p50/p95 {:.1}/{:.1} ms · logs/events.jsonl",
            perf.frames.p50_ms, perf.frames.p95_ms
        );
        pane = pane.child(
            text(label).key("perf-strip").font(type_::LABEL).color(t.text_secondary).truncate().px(12.0),
        );
    }
    for bar in [error_bar(s, t), verify_banner(s, t)].into_iter().flatten() {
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
    .child(composer)
}

fn room_header(s: &AppState, title: String, t: Colors) -> El {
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
    if let Some(room) = room {
        let room_id = room.id.clone();
        header = header
            .child(
                field(&s.invite, "invite-input", "Invite", "Invite @user:server".into(), t)
                    .w(200.0)
                    .h(28.0)
                    .on_edit(|s: &mut AppState| &mut s.invite)
                    .on_submit(|s: &mut AppState, _| s.invite()),
            )
            .child(
                pill_btn("popout-room", "Pop out", false, t)
                    .help("Open this room in its own window")
                    .on_press(move |s: &mut AppState, tx: &mut rune::Tx| {
                        s.pop_out(popout::Target::Room(room_id.clone()), tx)
                    }),
            );
    }
    header
}

fn thread_pane(s: &AppState, t: Colors) -> El {
    let mut feed = col().w_full().gap(10.0).padding(14.0);
    for m in s.snap.thread_messages() {
        feed = feed.child(message_row(s, m, true, t));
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
                .gap(6.0)
                .child(text("Thread").font(type_::TITLE).color(t.text))
                .child(spacer())
                .child(
                    pill_btn("popout-thread", "Pop out", false, t)
                        .help("Open this thread in its own window")
                        .on_press(|s: &mut AppState, tx: &mut rune::Tx| {
                            let (Some(room_id), Some(root)) =
                                (s.snap.active_room.clone(), s.snap.active_thread.clone())
                            else {
                                return;
                            };
                            s.pop_out(popout::Target::Thread { room_id, root }, tx);
                        }),
                )
                .child(
                    pill_btn("close-thread", "Close", false, t)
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
                    field(&s.thread_draft, "thread-input", "Thread reply", "Reply in thread".into(), t)
                        .grow(1.0)
                        .shrink()
                        .on_edit(|s: &mut AppState| &mut s.thread_draft)
                        .on_input_change(|s: &mut AppState, _: &mut Tx| s.gif_draft_changed(Composer::Thread))
                        .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                            s.gif_key(Composer::Thread, ev, tx)
                        })
                        .on_submit(|s: &mut AppState, _| s.send_thread()),
                )
                .child(
                    pill_btn("send-thread", "Reply", true, t)
                        .h(COMPOSER_H)
                        .px(14.0)
                        .on_press(|s: &mut AppState| s.send_thread()),
                ),
        )
}

/// Colour changes (a selected row, a toggled feature): Rune's default is a 0.3 s spring that
/// takes ~0.7 s to rest. Layout, entrances and exits land at once (`instant_changes` on the
/// root), as Zed's do; hover keeps Rune's instant-on, 0.1 s-off fade.
const UI_MOTION: Spring = Spring::new(0.12, 0.0);

fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let t = theme::resolve(&s.theme, cx.system_dark());
    if s.snap.auth != AuthState::SignedIn {
        return signin::view(s, t);
    }

    let mut main = row().w_full().grow(1.0).min_h(0.0);
    if s.snap.features.spaces {
        main = main.child(space_rail(s, t));
    }
    main = main.child(room_sidebar(s, t)).child(timeline_pane(s, t));
    if s.snap.features.threads && s.snap.active_thread.is_some() {
        main = main.child(thread_pane(s, t));
    }

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .motion(UI_MOTION)
        .instant_changes()
        // Global shortcuts from inside a field or any focused control; `AppSpec::on_key` covers no focus.
        .on_key_preview(on_key)
        .child(top_bar(s, t))
        .child(hairline(t.card_border))
        .child(main)
        .children(gif_picker::popover(s, t))
        .children(palette::overlay(s, t))
        .children(settings::overlay(s, t, cx))
}

fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.snap.auth != AuthState::SignedIn || s.settings.is_some() || ev.mods.shift {
        return false;
    }
    if ev.is_command(',') {
        s.open_settings();
        return true;
    }
    palette::on_key(s, ev, tx)
}

fn spec() -> AppSpec<AppState> {
    AppSpec {
        scenes: &[
            ("settings", AppState::open_settings),
            ("palette", |s| {
                s.palette.open = true;
                s.palette.query.replace_text("a");
                s.palette.selected = 1;
            }),
            ("paper", |s| s.theme = theme::preset("Paper Light").unwrap_or_default()),
            ("sas", |s| s.dispatch(Action::StartEmojiVerify)),
            ("gif", |s| {
                s.draft.replace_text("/gif party");
                s.gif_draft_changed(Composer::Main);
                s.gifs.select(5);
            }),
            ("debug", |s| {
                s.dispatch(Action::ToggleFeature(Feature::DebugInspector));
                s.dispatch(Action::OpenThread(None));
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
                s.snap.auth =
                    AuthState::Failed("Password sign-in failed: Invalid username or password".into());
            }),
            ("signin-keyring", |s| {
                s.dispatch(Action::SignOut);
                s.snap.auth = AuthState::Notice(
                    "Sessions can't be saved because no system keyring is running. Start GNOME Keyring or KWallet, or set RIXMAT_INSECURE_SESSION_FILE=1 to keep the session in a plain file.".into(),
                );
            }),
            ("signing-in", |s| {
                s.dispatch(Action::SignOut);
                s.snap.auth = AuthState::SigningIn {
                    auth_url: "https://account.matrix.org/authorize?response_type=code&client_id=01JRIXMAT&redirect_uri=http%3A%2F%2F127.0.0.1%3A41234%2Fcallback&state=abc123".into(),
                };
            }),
        ],
        on_key: Some(on_key),
        setup: Some(|s, waker| s.images = media::Images::new(waker)),
        ..AppSpec::new("RIXMAT", (1100.0, 720.0), AppState::default, view)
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
    if let Some(path) = prefs::default_path()
        && let Some(dir) = path.parent()
    {
        let version = env!("CARGO_PKG_VERSION");
        if let Err(e) = rixmat_obs::init(dir, version) {
            eprintln!("Cannot start local logs: {e}");
        }
        if let Err(e) = rixmat_obs::install_panic_hook(dir, version) {
            eprintln!("Cannot save crash reports: {e}");
        }
    }
    let app = app.on_frame_encoded(|frame| {
        if let Some(start) = frame.started() {
            rixmat_obs::record("frame", frame.at().saturating_duration_since(start), false);
        }
    });
    let handle = app.handle();
    notify::on_click(handle.clone());
    app.init(move || {
        let ui = handle.clone();
        let state = match MatrixBackend::new(move || ui.update(|s: &mut AppState, _| s.refresh())) {
            Ok(backend) => AppState { handle: Some(handle), ..AppState::new(Box::new(backend)) },
            Err(e) => {
                let mut state = AppState::new(Box::new(FakeBackend::new()));
                state.snap.auth = AuthState::Failed(format!("Cannot start the Matrix backend: {e}"));
                return state;
            }
        };
        match prefs::default_path() {
            Some(path) => state.with_prefs(path),
            None => state,
        }
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rixmat_sdk::MessageKind;
    use rune::{Env, Key, Mods, Runtime};

    fn rt() -> Runtime<AppState> {
        let mut rt = Runtime::new(AppState::default(), view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn settings_toggles_panels() {
        let mut rt = rt();
        assert!(rt.find("space-rail").is_some());
        assert!(rt.find("thread-pane").is_some());
        assert!(rt.find("verify-banner").is_some());
        assert!(rt.find("inv-r-rune").is_some());

        rt.click("settings-open");
        assert!(rt.find("settings").is_some());
        for key in ["feat-spaces", "feat-threads", "feat-verify", "feat-invites"] {
            rt.click(key);
        }
        rt.click("settings-close");
        assert!(rt.state.settings.is_none());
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

        rt.click("settings-open");
        rt.click("feat-debug");
        rt.click("settings-close");
        rt.frame(1.0 / 60.0);
        rt.click("msg-m1");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("raw-m1").is_some());
        rt.click("msg-m1");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("raw-m1").is_none());
    }

    #[test]
    fn images_show_inline() {
        let rt = rt();
        assert!(rt.find("img-m5").is_some());
        assert!(rt.state.images_decoded("mxc://fake/ship-it"));
    }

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

    /// A runtime with the app's own key hook, as the real window has.
    fn app_rt() -> Runtime<AppState> {
        let mut rt = App::new(spec()).headless_runtime((1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt
    }

    fn press(rt: &mut Runtime<AppState>, key: Key, mods: Mods) {
        rt.key(KeyEvent { key, mods });
        rt.frame(1.0 / 60.0);
    }

    fn type_text(rt: &mut Runtime<AppState>, t: &str) {
        press(rt, Key::Text(t.into()), Mods::NONE);
    }

    #[test]
    fn settings_shortcut_and_palette() {
        let mut rt = app_rt();
        press(&mut rt, Key::Command(','), Mods::CMD);
        assert_eq!(rt.presented_focus_key(), Some("settings-features"));
        rt.click("settings-appearance");
        rt.click("theme-1");
        assert_eq!(rt.state.theme.name, "Dusk");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("settings").is_none());
        assert_eq!(rt.presented_focus_key(), Some("settings-open"));

        press(&mut rt, Key::Command('k'), Mods::CMD);
        type_text(&mut rt, "!settings");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("palette").is_none());
        assert!(rt.find("settings").is_some());
        rt.set_viewport((600.0, 420.0), 2.0);
        rt.frame(0.0);
        assert_eq!(rt.find("settings"), Some((300.0, 210.0)));
        rt.pointer_down(5.0, 5.0);
        rt.pointer_up(5.0, 5.0);
        rt.frame(0.0);
        assert!(rt.find("settings").is_none());
    }

    #[test]
    fn cmd_k_opens_palette_and_keys_run_it() {
        let mut rt = app_rt();
        assert!(rt.find("palette").is_none());
        press(&mut rt, Key::Command('k'), Mods::CMD);
        assert!(rt.find("palette").is_some());

        type_text(&mut rt, "#des");
        assert_eq!(rt.state.palette.query.text, "#des");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-design"));
        assert!(!rt.state.palette.open);
        assert!(rt.find("palette").is_none());

        // From inside the composer too, and Escape closes it.
        rt.click("draft-input");
        press(&mut rt, Key::Command('k'), Mods::CMD);
        assert!(rt.find("palette").is_some());
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("palette").is_none());
    }

    #[test]
    fn palette_arrows_actions_and_clicks() {
        let mut rt = app_rt();
        rt.click("space-s-arbe");
        rt.click("palette-open");
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "@");
        rt.click("pal-0");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-maya"));
        assert!(rt.find("palette").is_none());

        rt.click("palette-open");
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "!toggle");
        press(&mut rt, Key::Down, Mods::NONE);
        press(&mut rt, Key::Down, Mods::NONE);
        press(&mut rt, Key::Up, Mods::NONE);
        assert_eq!(rt.state.palette.selected, 1);
        let chosen = rt.state.palette_results()[1].label.clone();
        press(&mut rt, Key::Enter, Mods::NONE);
        // Equal prefix matches rank the shorter label first: Debug, then Spaces.
        assert_eq!(chosen, "Toggle Spaces");
        assert!(!rt.state.snap.features.spaces);

        rt.click("palette-open");
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "!paper");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.theme.name, "Paper Light");
    }

    #[test]
    fn pasting_a_theme_into_the_palette_uses_it() {
        let mut rt = app_rt();
        press(&mut rt, Key::Command('k'), Mods::CMD);
        rt.paste("background = \"#101418\"\nforeground = \"#e0e6f0\"\naccent = \"#ff9e64\"");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("pal-0").is_some(), "{:?}", rt.state.palette.query.text);
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.theme.name, "Omarchy");
        assert_eq!(rt.state.theme.dark.as_ref().unwrap().accent, "#ff9e64");
    }

    fn last_gif(rt: &Runtime<AppState>) -> (String, String, Option<String>) {
        let m = rt.state.snap.messages.last().unwrap();
        assert!(matches!(&m.kind, MessageKind::Image { mime: Some(mime), .. } if mime == "image/gif"));
        (m.body.clone(), m.room_id.clone(), m.thread_root.clone())
    }

    #[test]
    fn typing_gif_opens_the_picker_and_arrows_enter_send() {
        let mut rt = app_rt();
        rt.click("room-r-design");
        rt.click("draft-input");
        let before = rt.state.snap.messages.len();
        type_text(&mut rt, "/gif cats");
        assert!(rt.find("gif-picker").is_some(), "opens without Enter");
        assert!(rt.find("gif-11").is_some());
        assert_eq!(rt.state.snap.messages.len(), before);

        press(&mut rt, Key::Down, Mods::NONE);
        assert_eq!(rt.state.gifs.selected(), 4, "Down keeps the column");
        press(&mut rt, Key::Tab, Mods::NONE);
        press(&mut rt, Key::Tab, Mods::NONE);
        press(&mut rt, Key::Tab, Mods { shift: true, ..Mods::NONE });
        assert_eq!(rt.state.gifs.selected(), 5, "Tab steps through tiles");
        assert_eq!(rt.presented_focus_key(), Some("draft-input"), "Tab keeps focus");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(last_gif(&rt), ("cats nodding".into(), "r-design".into(), None));
        assert_eq!(rt.state.snap.messages.len(), before + 1);
        assert!(rt.state.draft.text.is_empty());
        assert!(rt.find("gif-picker").is_none());
    }

    #[test]
    fn left_and_right_move_the_caret_not_the_selection() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "/gif cats");
        press(&mut rt, Key::Down, Mods::NONE);
        press(&mut rt, Key::Left, Mods::NONE);
        press(&mut rt, Key::Left, Mods::NONE);
        press(&mut rt, Key::Right, Mods::NONE);
        assert_eq!(rt.state.gifs.selected(), 4);
        type_text(&mut rt, "x");
        assert_eq!(rt.state.draft.text, "/gif catxs");
        assert!(rt.find("gif-picker").is_some());
    }

    #[test]
    fn escape_closes_the_picker_and_keeps_the_draft() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "/gif dogs");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("gif-picker").is_none());
        assert_eq!(rt.state.draft.text, "/gif dogs");
        type_text(&mut rt, "!");
        assert!(rt.find("gif-picker").is_some(), "editing the query reopens it");
    }

    #[test]
    fn a_gif_command_never_goes_out_as_text() {
        let mut rt = app_rt();
        rt.click("draft-input");
        let before = rt.state.snap.messages.len();
        type_text(&mut rt, "/gif");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.messages.len(), before);
        assert!(rt.find("gif-picker").is_some() && rt.find("gif-0").is_none(), "shows the hint");

        // Dismissed, then Enter: reopens rather than sending.
        press(&mut rt, Key::Escape, Mods::NONE);
        press(&mut rt, Key::Enter, Mods::NONE);
        rt.click("send-main");
        assert_eq!(rt.state.snap.messages.len(), before);
        assert_eq!(rt.state.draft.text, "/gif");
    }

    #[test]
    fn clicking_a_gif_in_the_thread_composer_replies_in_the_thread() {
        let mut rt = app_rt();
        rt.click("room-r-general");
        rt.click("open-thread-m1");
        rt.frame(1.0 / 60.0);
        rt.click("thread-input");
        type_text(&mut rt, "/gif wow");
        assert!(rt.find("gif-picker").is_some());
        rt.click("gif-2");
        rt.frame(1.0 / 60.0);
        assert_eq!(last_gif(&rt), ("wow mind blown".into(), "r-general".into(), Some("m1".into())));
        assert!(rt.state.thread_draft.text.is_empty() && rt.find("gif-picker").is_none());
    }

    #[test]
    fn prefs_save_only_with_a_path_and_come_back() {
        let mut fake = AppState::default();
        fake.toggle(Feature::DebugInspector);
        assert!(fake.prefs_path.is_none());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rixmat/prefs.json");
        let mut live = AppState::default().with_prefs(path.clone());
        assert!(!path.exists());
        live.toggle(Feature::Spaces);
        live.set_theme(theme::preset("Dusk").unwrap());
        assert!(path.exists());

        let again = AppState::default().with_prefs(path);
        assert_eq!(again.theme.name, "Dusk");
        assert!(!again.snap.features.spaces);
        assert!(again.error.is_none());
    }

    fn sign_out(rt: &mut Runtime<AppState>) {
        rt.click("settings-open");
        rt.click("settings-account");
        rt.click("sign-out");
        assert!(rt.state.settings.is_none());
    }

    #[test]
    fn sign_out_then_sign_in_with_browser_or_password() {
        let mut rt = rt();
        sign_out(&mut rt);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.snap.auth, AuthState::SignedOut);
        assert!(rt.find("signin-card").is_some());
        assert!(rt.find("top-bar").is_none());
        assert!(rt.find("password-input").is_none());

        rt.click("signin-browser");
        assert_eq!(rt.state.snap.auth, AuthState::SignedIn);

        sign_out(&mut rt);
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

    #[test]
    fn sign_in_keyring_notice_is_not_an_error() {
        let mut rt = rt();
        sign_out(&mut rt);
        rt.state.snap.auth = AuthState::Notice("No keyring is running".into());
        // Direct state edits don't rerun the view; a click does.
        rt.click("toggle-password");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("signin-notice").is_some());
        assert!(rt.find("signin-error").is_none());
        rt.state.snap.auth = AuthState::Failed("Keyring is locked".into());
        rt.click("toggle-password");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("signin-error").is_some());
        assert!(rt.find("signin-notice").is_none());
    }

    #[test]
    fn sign_out_forgets_what_the_account_left_behind() {
        let mut rt = rt();
        rt.state.draft.replace_text("half a thought");
        rt.state.thread_draft.replace_text("reply");
        rt.state.recovery_key.replace_text("EsTj 3yST");
        rt.state.invite.replace_text("@bob:x");
        rt.state.error = Some("old failure".into());
        rt.state.search_gifs("cats");
        sign_out(&mut rt);
        let s = &rt.state;
        for edit in [&s.draft, &s.thread_draft, &s.recovery_key, &s.invite] {
            assert!(edit.text.is_empty());
        }
        assert!(s.error.is_none() && !s.gifs.is_open());
    }

    #[test]
    fn unacknowledged_messages_offer_no_thread_or_reaction() {
        let mut state = AppState::default();
        for (id, failed) in [("~txn1", None), ("~txn2", Some("M_FORBIDDEN".to_owned()))] {
            state.snap.messages.push(Message {
                id: id.into(),
                room_id: "r-general".into(),
                sender: state.snap.user_id.clone(),
                body: "in flight".into(),
                pending: true,
                failed,
                ..Default::default()
            });
        }
        let mut rt = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        for id in ["~txn1", "~txn2"] {
            assert!(rt.find(&format!("msg-{id}")).is_some() && rt.find(&format!("status-{id}")).is_some());
            assert!(rt.find(&format!("open-thread-{id}")).is_none(), "no thread under a local echo");
            assert!(rt.find(&format!("quick-react-{id}")).is_none(), "no reaction to a local echo");
        }
        assert!(rt.find("open-thread-m1").is_some() && rt.find("status-m1").is_none());
        rt.state.react("~txn1".into(), QUICK_REACTION);
        assert!(rt.state.snap.messages.iter().all(|m| m.id != "~txn1" || m.reactions.is_empty()));
    }
}
