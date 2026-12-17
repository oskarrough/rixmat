#![forbid(unsafe_code)]

mod avatar;
mod fake_gif;
mod gif_picker;
mod media;
mod menus;
mod notify;
mod palette;
mod popout;
mod prefs;
mod reactions;
mod settings;
mod signin;
mod theme;

use avatar::Shape;
use gif_picker::{Composer, GifPicker};
use rixmat_sdk::{
    Action, AuthState, Backend, FakeBackend, MatrixBackend, Message, Snapshot, VerifyState,
    gif::parse_gif_command,
};
use rune::tok::{radius, type_};
use rune::{
    Align, App, AppHandle, AppSpec, Color, Cursor, Cx, El, KeyEvent, ScrollSpec, Spring, TextEdit, Tx,
    auto_grow, col, el, hairline, row, spacer, text, text_input,
};
use std::collections::HashMap;
use std::path::PathBuf;
use theme::{Colors, ThemeDoc};

const COMPOSER_H: f32 = 36.0;
const RAIL_W: f32 = 60.0;
const SIDEBAR_W: f32 = 240.0;
const THREAD_W: f32 = 300.0;
/// The narrowest the room column (timeline and composer) gets; below it another column yields.
const ROOM_MIN_W: f32 = 360.0;

/// Which columns of the main row fit the window. Wide: rail, room list, room and thread side
/// by side. Narrower, an open thread takes the room's place; narrower still, the rail and room
/// list hide behind the top bar's Rooms toggle and show in the room's place when it's on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Columns {
    /// The room list lives behind the Rooms toggle.
    compact: bool,
    nav: bool,
    room: bool,
    thread: bool,
    /// The thread sits beside the room rather than in its place.
    thread_beside: bool,
}

impl Columns {
    fn fit(s: &AppState, width: f32) -> Self {
        let nav_w = RAIL_W + SIDEBAR_W;
        let thread_open = s.snap.active_thread.is_some();
        let compact = width < nav_w + ROOM_MIN_W;
        let nav = !compact || s.nav_open;
        let nav_only = compact && s.nav_open;
        let thread_beside = thread_open && width >= nav_w + ROOM_MIN_W + THREAD_W;
        let thread = thread_open && !nav_only;
        Self { compact, nav, room: !nav_only && (!thread_open || thread_beside), thread, thread_beside }
    }
}

struct AppState {
    backend: Box<dyn Backend>,
    snap: Snapshot,
    signin: signin::SignInForm,
    /// The open room's draft; the others wait in `drafts` by room ID.
    draft: TextEdit,
    drafts: HashMap<String, TextEdit>,
    /// The open thread's draft; the others wait in `thread_drafts` by root event ID.
    thread_draft: TextEdit,
    thread_drafts: HashMap<String, TextEdit>,
    recovery_key: TextEdit,
    invite: TextEdit,
    /// The room header shows the invite field instead of its Invite button.
    inviting: bool,
    /// In a narrow window, the room list shows in place of the room.
    nav_open: bool,
    new_name: TextEdit,
    creating: bool,
    new_encrypted: bool,
    /// Message whose raw event the debug inspector shows.
    inspected: Option<String>,
    gifs: GifPicker,
    emoji: Option<reactions::Picker>,
    /// A context menu Rune asked this app to draw, and the window it belongs to.
    menu: Option<(Option<String>, rune::PopupMenuRequest)>,
    /// A failure on this side of the backend, such as a GIF search.
    error: Option<String>,
    /// Lets background work reach the UI; `None` with fake data.
    handle: Option<AppHandle<AppState>>,
    palette: palette::Palette,
    settings: Option<settings::Section>,
    theme: ThemeDoc,
    /// Desired setting; the Matrix snapshot can lag a click or arrive after sign-in.
    debug_inspector: bool,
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
            drafts: HashMap::new(),
            thread_draft: TextEdit::default(),
            thread_drafts: HashMap::new(),
            recovery_key: TextEdit::default(),
            invite: TextEdit::default(),
            inviting: false,
            nav_open: false,
            new_name: TextEdit::default(),
            creating: false,
            new_encrypted: true,
            inspected: None,
            gifs: GifPicker::default(),
            emoji: None,
            menu: None,
            error: None,
            handle: None,
            palette: palette::Palette::default(),
            settings: None,
            theme: ThemeDoc::default(),
            debug_inspector: false,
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
                self.debug_inspector = saved.features.is_some_and(|f| f.debug_inspector);
                self.restore_debug();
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
        if let Err(e) = prefs::save(path, &prefs::Prefs::new(&self.theme, self.debug_inspector)) {
            self.error = Some(e);
        }
    }

    fn restore_debug(&mut self) {
        if account(&self.snap).is_some() && self.debug_inspector != self.snap.debug_inspector {
            self.backend.dispatch(Action::SetDebugInspector(self.debug_inspector));
            self.snap = self.backend.snapshot();
        }
    }

    fn toggle_debug(&mut self) {
        self.debug_inspector = !self.debug_inspector;
        self.inspected = None;
        self.dispatch(Action::SetDebugInspector(self.debug_inspector));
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
        self.close_invite();
        self.dispatch(Action::InviteUser { room_id, user_id });
    }

    fn close_invite(&mut self) {
        self.inviting = false;
        self.invite.replace_text("");
    }

    /// Goes to a room the person picked, leaving the room list a narrow window had open.
    fn open_room(&mut self, room_id: String) {
        self.nav_open = false;
        self.dispatch(Action::SelectRoom(room_id));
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
        let room_before = self.snap.active_room.take();
        let thread_before = self.snap.active_thread.clone();
        self.snap = self.backend.snapshot();
        if self.snap.active_room != room_before || self.snap.active_thread != thread_before {
            self.emoji = None;
        }
        if account(&self.snap) != before.as_deref() {
            if before.is_some() {
                self.forget_account();
            }
            self.restore_debug();
        }
        if self.snap.active_room != room_before {
            self.close_invite();
            swap_draft(&mut self.drafts, &mut self.draft, room_before, self.snap.active_room.as_ref());
            self.gif_draft_changed(Composer::Main);
        }
        if self.snap.active_thread != thread_before {
            let next = self.snap.active_thread.as_ref();
            swap_draft(&mut self.thread_drafts, &mut self.thread_draft, thread_before, next);
            self.gif_draft_changed(Composer::Thread);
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
        self.drafts.clear();
        self.thread_drafts.clear();
        self.creating = false;
        self.inviting = false;
        self.nav_open = false;
        self.inspected = None;
        self.gifs = GifPicker::default();
        self.emoji = None;
        self.menu = None;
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

/// Puts `draft` away under the room or thread just `left` and takes out `next`'s.
fn swap_draft(
    store: &mut HashMap<String, TextEdit>,
    draft: &mut TextEdit,
    left: Option<String>,
    next: Option<&String>,
) {
    let old = std::mem::replace(draft, next.and_then(|id| store.remove(id)).unwrap_or_default());
    if let Some(id) = left
        && !old.text.is_empty()
    {
        store.insert(id, old);
    }
}

/// Who is signed in, if anyone.
fn account(snap: &Snapshot) -> Option<&str> {
    (snap.auth == AuthState::SignedIn).then_some(snap.user_id.as_str())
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

/// Most lines a composer grows to before it scrolls: eight, or 40% of the window.
fn composer_lines(window_h: f32) -> usize {
    ((window_h * 0.4 / type_::BODY.line_px()) as usize).clamp(1, 8)
}

/// A message field: Enter sends, Shift-Enter breaks the line. Attach its handlers, then
/// hand it to [`composer`].
fn composer_input(edit: &TextEdit, key: &str, label: &str, placeholder: String, t: Colors) -> El {
    text_input(edit, type_::BODY)
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder, t.text_secondary)
        .color(t.text)
        .w_full()
}

/// The composer row: `input` grows from one line to `lines`, then scrolls inside, and the
/// `send` button stays level with its last line.
fn composer(key: &str, input: El, lines: usize, send: El, t: Colors) -> El {
    let pad_y = (COMPOSER_H - type_::BODY.line_px()) / 2.0;
    let frame = col()
        .key(format!("{key}-frame"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(10.0)
        .py(pad_y)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_within_ring(1.0, -1.0, t.accent)
        .child(auto_grow(input, 1, lines).key(format!("{key}-scroll")));
    row()
        .key(key.to_owned())
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .items_end()
        .child(frame)
        .child(send.h(COMPOSER_H).px(14.0))
}

fn top_bar(s: &AppState, cols: Columns, t: Colors) -> El {
    let name = if s.snap.user_name.trim().is_empty() {
        avatar::localpart(&s.snap.user_id)
    } else {
        s.snap.user_name.as_str()
    };
    let mut bar = row().key("top-bar").w_full().h(46.0).px(14.0).gap(8.0).center_y().fill(t.card);
    if cols.compact {
        let unread = !s.nav_open && s.snap.rooms.iter().any(|r| r.unread > 0);
        let mut toggle = pill_btn("nav-toggle", "Rooms", s.nav_open, t)
            .help(if s.nav_open { "Back to the room" } else { "Show spaces and rooms" })
            .on_press(|s: &mut AppState| s.nav_open = !s.nav_open);
        if unread {
            toggle = toggle.child(el().key("nav-unread").size(6.0, 6.0).radius(3.0).fill(t.accent).ml(6.0));
        }
        bar = bar.child(toggle);
    }
    bar.child(text("RIXMAT").font(type_::TITLE).color(t.text))
        .child(avatar::avatar(
            s,
            &s.snap.user_id,
            name,
            s.snap.user_avatar.as_deref(),
            24.0,
            Shape::Person,
            t,
        ))
        .child(
            text(name.to_owned())
                .shrink()
                .truncate()
                .help(s.snap.user_id.clone())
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
        col().key("space-rail").w(RAIL_W).h_full().py(12.0).gap(8.0).items_center().fill(t.card).child(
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

    let show_invites = !s.snap.invites.is_empty();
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
                    .child(text(inv.name.clone()).font(type_::BODY).color(t.text).truncate())
                    .child(text(inv.inviter.clone()).font(type_::LABEL).color(t.text_secondary).truncate())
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
            .on_press(move |s: &mut AppState| s.open_room(id.clone()))
            .child(avatar::avatar(
                s,
                &room.id,
                &room.name,
                room.avatar_url.as_deref(),
                28.0,
                if room.is_dm { Shape::Person } else { Shape::Room },
                t,
            ))
            .child(text(room.name.clone()).font(type_::BODY).color(t.text).grow(1.0).truncate());
        r = menus::room(r, &room.id);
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
        .w(SIDEBAR_W)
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

fn verification_notice(s: &AppState, t: Colors) -> Option<El> {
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

/// One message: sender and time, body (or an image badge), reactions, thread
/// link, and the raw event when the debug inspector has it open.
fn message_row(s: &AppState, m: &Message, in_thread: bool, window: Option<&str>, t: Colors) -> El {
    let debug = s.debug_inspector;
    let inspected = debug && s.inspected.as_deref() == Some(m.id.as_str());
    let sender_name =
        if m.sender_name.is_empty() { avatar::localpart(&m.sender) } else { m.sender_name.as_str() };
    let mut header = row()
        .w_full()
        // Leave the name and time clear even while the bar floats over this row.
        .pr(if !m.acknowledged() {
            0.0
        } else if in_thread {
            104.0
        } else {
            150.0
        })
        .gap(8.0)
        .center_y()
        .child(avatar::avatar(s, &m.sender, sender_name, m.sender_avatar.as_deref(), 22.0, Shape::Person, t))
        .child(
            text(sender_name.to_owned())
                .key(format!("sender-{}", m.id))
                .selectable(true)
                .selection_color(t.accent.alpha(0.3))
                .font(type_::LABEL)
                .color(t.text)
                .shrink()
                .truncate()
                .help(m.sender.clone()),
        );
    if m.sender_ambiguous {
        header = header
            .child(text(m.sender.clone()).font(type_::LABEL).color(t.text_secondary).shrink().truncate());
    }
    header = header
        .child(text(media::clock(m)).font(type_::LABEL).color(t.text_secondary))
        .children(send_status(m, t));
    let menu = menus::MessageMenu::new(m, in_thread, window, reactions::add_key(m, in_thread));
    let mut card = col()
        .key(format!("msg-{}", m.id))
        .w_full()
        .gap(4.0)
        .py(4.0)
        .px(6.0)
        .radius(radius::SM)
        .child(header)
        .child(menu.text(media::body(s, m, t)));
    card = menu.row(card);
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
    card = reactions::attach(card, s, m, in_thread, window, t);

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

fn timeline_pane(s: &AppState, lines: usize, t: Colors) -> El {
    let title = s.snap.active_room_info().map(|r| r.name.clone()).unwrap_or_else(|| "No room".into());

    let mut feed =
        col().w_full().gap(10.0).padding(16.0).selection_group(true).selection_copy(menus::transcript);
    for m in s.snap.timeline_messages() {
        feed = feed.child(message_row(s, m, false, None, t));
    }

    let input =
        composer_input(&s.draft, "draft-input", "Message", format!("Message {title}  ·  /gif to search"), t)
            .on_edit(|s: &mut AppState| &mut s.draft)
            .on_input_change(|s: &mut AppState, _: &mut Tx| s.gif_draft_changed(Composer::Main))
            .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.gif_key(Composer::Main, ev, tx))
            .on_submit(|s: &mut AppState, _| s.send_main());
    let send = pill_btn("send-main", "Send", true, t).on_press(|s: &mut AppState| s.send_main());
    let composer = composer("composer", input, lines, send, t);

    let mut pane = col()
        .key("timeline-pane")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .child(room_header(s, title, t))
        .child(hairline(t.card_border));

    if s.debug_inspector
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
    for bar in [error_bar(s, t), verification_notice(s, t)].into_iter().flatten() {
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
    let mut left = row().gap(8.0).center_y().shrink().min_w(0.0);
    if let Some(room) = room {
        left = left.child(avatar::avatar(
            s,
            &room.id,
            &room.name,
            room.avatar_url.as_deref(),
            28.0,
            if room.is_dm { Shape::Person } else { Shape::Room },
            t,
        ));
    }
    let left = left.child(text(title).font(type_::TITLE).color(t.text).shrink().truncate());
    let mut header = row().key("room-header").w_full().h(46.0).px(16.0).gap(8.0).center_y().child(left);
    // An open invite field needs the room more than the label does.
    if room.is_some_and(|r| r.encrypted) && !s.inviting {
        header = header.child(text("Encrypted").font(type_::LABEL).color(t.text_secondary));
    }
    header = header.child(spacer());
    if let Some(room) = room {
        let room_id = room.id.clone();
        let invite = if s.inviting {
            field(&s.invite, "invite-input", "Invite", "@user:server".into(), t)
                .w(200.0)
                .min_w(120.0)
                .shrink()
                .h(28.0)
                .on_edit(|s: &mut AppState| &mut s.invite)
                .on_submit(|s: &mut AppState, _| s.invite())
                .on_escape(|s: &mut AppState, tx: &mut Tx| {
                    s.close_invite();
                    tx.return_focus("invite-open", false);
                })
                .on_focus_change(|s: &mut AppState, focused: bool, _: &mut Tx| {
                    if !focused {
                        s.close_invite();
                    }
                })
        } else {
            pill_btn("invite-open", "Invite", false, t).help("Invite someone to this room").on_press(
                |s: &mut AppState, tx: &mut Tx| {
                    s.inviting = true;
                    tx.focus("invite-input", false);
                },
            )
        };
        header = header.child(invite).child(
            pill_btn("popout-room", "Pop out", false, t).help("Open this room in its own window").on_press(
                move |s: &mut AppState, tx: &mut rune::Tx| {
                    s.pop_out(popout::Target::Room(room_id.clone()), tx)
                },
            ),
        );
    }
    header
}

/// The open thread: a 300-point column beside the room, or in the room's place when `beside`
/// doesn't fit, with a Back button where Close was.
fn thread_pane(s: &AppState, beside: bool, lines: usize, t: Colors) -> El {
    let mut feed =
        col().w_full().gap(10.0).padding(14.0).selection_group(true).selection_copy(menus::transcript);
    for m in s.snap.thread_messages() {
        feed = feed.child(message_row(s, m, true, None, t));
    }
    let root = s.snap.active_thread.as_deref().and_then(|root| s.snap.messages.iter().find(|m| m.id == root));
    let close = |label: &str| {
        pill_btn("close-thread", label, false, t)
            .on_press(|s: &mut AppState| s.dispatch(Action::OpenThread(None)))
    };
    let mut header = row().w_full().h(42.0).px(14.0).center_y().gap(6.0);
    if !beside {
        header = header.child(close("← Back").help("Back to the room"));
    }
    header = header
        .children(root.map(|m| {
            let name =
                if m.sender_name.is_empty() { avatar::localpart(&m.sender) } else { m.sender_name.as_str() };
            avatar::avatar(s, &m.sender, name, m.sender_avatar.as_deref(), 22.0, Shape::Person, t)
        }))
        .child(text("Thread").font(type_::TITLE).color(t.text).shrink().truncate())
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
        );
    if beside {
        header = header.child(close("Close"));
    }

    let input = composer_input(&s.thread_draft, "thread-input", "Thread reply", "Reply in thread".into(), t)
        .on_edit(|s: &mut AppState| &mut s.thread_draft)
        .on_input_change(|s: &mut AppState, _: &mut Tx| s.gif_draft_changed(Composer::Thread))
        .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.gif_key(Composer::Thread, ev, tx))
        .on_submit(|s: &mut AppState, _| s.send_thread());
    let send = pill_btn("send-thread", "Reply", true, t).on_press(|s: &mut AppState| s.send_thread());

    let pane = col().key("thread-pane").h_full().min_h(0.0).fill(t.card);
    if beside { pane.w(THREAD_W) } else { pane.grow(1.0).shrink() }
        .child(header)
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
        .child(composer("thread-composer", input, lines, send, t))
}

/// Colour changes (a selected row, a switch): Rune's default is a 0.3 s spring that
/// takes ~0.7 s to rest. Layout, entrances and exits land at once (`instant_changes` on the
/// root), as Zed's do; hover keeps Rune's instant-on, 0.1 s-off fade.
const UI_MOTION: Spring = Spring::new(0.12, 0.0);

fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let t = theme::resolve(&s.theme, cx.system_dark());
    if s.snap.auth != AuthState::SignedIn {
        return signin::view(s, t);
    }

    let (width, height) = cx.window_size();
    let cols = Columns::fit(s, width);
    let lines = composer_lines(height);
    let mut main = row().w_full().grow(1.0).min_h(0.0);
    if cols.nav {
        main = main.child(space_rail(s, t));
        let sidebar = room_sidebar(s, t);
        main = main.child(if cols.room || cols.thread { sidebar } else { sidebar.grow(1.0) });
    }
    if cols.room {
        main = main.child(timeline_pane(s, lines, t));
    }
    if cols.thread {
        main = main.child(thread_pane(s, cols.thread_beside, lines, t));
    }

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .motion(UI_MOTION)
        .instant_changes()
        // Global shortcuts from inside a field or any focused control; `AppSpec::on_key` covers no focus.
        .on_key_preview(on_key)
        .child(top_bar(s, cols, t))
        .child(hairline(t.card_border))
        .child(main)
        .children(gif_picker::popover(s, t))
        .children(reactions::popover(s, None, t))
        .children(menus::overlay(s, cx.window_key(), t))
        .children(palette::overlay(s, t))
        .children(settings::overlay(s, t))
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

fn reaction_scene(s: &mut AppState, paper: bool, picker: bool) {
    if paper {
        s.theme = theme::preset("Paper Light").unwrap_or_default();
    }
    s.react("m2".into(), "❤️");
    // Narrow windows show an open thread in the room's place.
    s.dispatch(Action::OpenThread(None));
    // The newest message, the one a narrow window still shows.
    let Some(id) = s.snap.timeline_messages().last().map(|m| m.id.clone()) else { return };
    if picker {
        s.emoji = Some(reactions::Picker::new(&id, None, &format!("add-reaction-{id}")));
    } else {
        rune::scene_hover(format!("msg-{id}"));
    }
}

fn spec() -> AppSpec<AppState> {
    AppSpec {
        scenes: &[
            ("settings", AppState::open_settings),
            ("appearance", |s| s.settings = Some(settings::Section::Appearance)),
            ("advanced", |s| s.settings = Some(settings::Section::Advanced)),
            ("palette", |s| {
                s.palette.open = true;
                s.palette.query.replace_text("a");
                s.palette.selected = 1;
            }),
            ("paper", |s| s.theme = theme::preset("Paper Light").unwrap_or_default()),
            ("sas", |s| {
                s.open_settings();
                s.dispatch(Action::StartEmojiVerify);
            }),
            ("room", |s| s.dispatch(Action::OpenThread(None))),
            ("rooms", |s| s.nav_open = true),
            ("invite", |s| {
                s.dispatch(Action::OpenThread(None));
                s.inviting = true;
                s.invite.replace_text("@bob:localhost");
            }),
            ("gif", |s| {
                // The picker belongs to the room's composer, which an open thread covers in a narrow window.
                s.dispatch(Action::OpenThread(None));
                s.draft.replace_text("/gif party");
                s.gif_draft_changed(Composer::Main);
                s.gifs.select(5);
            }),
            ("actions", |s| reaction_scene(s, false, false)),
            ("actions-paper", |s| reaction_scene(s, true, false)),
            ("emoji", |s| reaction_scene(s, false, true)),
            ("emoji-paper", |s| reaction_scene(s, true, true)),
            ("draft", |s| {
                s.dispatch(Action::OpenThread(None));
                if let Some(room_id) = s.snap.active_room.clone() {
                    let body = "Sent on two lines:\nthe break survives.".into();
                    s.dispatch(Action::SendMessage { room_id, body, thread_root: None });
                }
                s.draft.replace_text("Four lines to check the composer:\nit grows with each one\nand the Send button\nstays level with the last.");
            }),
            ("debug", |s| {
                s.toggle_debug();
                s.dispatch(Action::OpenThread(None));
                s.inspected = Some("m2".into());
                s.creating = true;
                s.dispatch(Action::DismissError);
                s.snap.last_error = Some("Cannot invite @bob:localhost: User not found".into());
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
        min_size: Some((480.0, 400.0)),
        ..AppSpec::new("RIXMAT", (1100.0, 720.0), AppState::default, view)
    }
}

/// Fake data with `--fake`, and always for headless renders so they never touch the network
/// or the session on disk.
fn app() -> App<AppState> {
    App::new(spec()).on_popup_menu(menus::on_popup_menu)
}

fn use_fake() -> bool {
    rune::is_headless() || rune::extra_args().iter().any(|a| a == "--fake")
}

fn main() {
    let app = app().on_focus(|s, focused, _| s.focused = focused);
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
        rt.click("quick-m1-👍");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.snap.messages[0].reactions.len(), 1);
        rt.click("react-m1-👍");
        assert!(rt.state.snap.messages[0].reactions.is_empty());

        rt.click("settings-open");
        rt.click("settings-advanced");
        rt.click("debug-inspector");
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
    fn messages_show_display_names_not_matrix_ids() {
        let rt = rt();
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(texts.iter().any(|text| text == "Kumbel Nilsen"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "@kumbel:matrix.org"), "{texts:?}");
        assert!(rt.find("msg-m1/avatar-@kumbel:matrix.org").is_some());
        assert!(rt.find("avatar-mxc://fake/avatar-oskar").is_none(), "avatars are keyed by Matrix ID");
        assert!(rt.find("avatar-@oskar:matrix.org").is_some());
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
        let mut rt = app().headless_runtime((1100.0, 720.0), Env::new(true, 2.0));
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
    fn actions_float_on_hover_and_take_keyboard_focus() {
        let mut rt = app_rt();
        let opacity = |rt: &Runtime<AppState>| {
            rt.elements().into_iter().find(|e| e.key.as_deref() == Some("actions-m1")).unwrap().opacity
        };
        let at_rest = rt.find("msg-m1").unwrap();
        assert_eq!(opacity(&rt), 0.0);
        assert!(rt.find("more-reactions-m1").is_none() && rt.find("replies-m1").is_none());
        assert!(rt.find("more-reactions-m2").is_some() && rt.find("replies-m2").is_some());
        rt.pointer_move(at_rest.0, at_rest.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(opacity(&rt), 1.0);
        assert_eq!(rt.find("msg-m1"), Some(at_rest));
        rt.pointer_move(0.0, 0.0);
        rt.settle_all();
        rt.focus_by_role_in("msg-m1", "button", "React with thumbs up");
        press(&mut rt, Key::Right, Mods::NONE);
        assert_eq!(rt.presented_focus_key(), Some("quick-m1-❤️"));
        assert_eq!(opacity(&rt), 1.0);
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("react-m1-❤️").is_some());
    }

    #[test]
    fn pick_reactions_by_search_and_grid_and_dismiss_without_picking() {
        let mut rt = app_rt();
        rt.click("add-reaction-m1");
        assert_eq!(rt.presented_focus_key(), Some("emoji-search"));
        press(&mut rt, Key::Down, Mods::NONE);
        type_text(&mut rt, "RoCket");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("emoji-picker").is_none());
        assert!(rt.find("react-m1-🚀").is_some());
        rt.click("more-reactions-m1");
        press(&mut rt, Key::Right, Mods::NONE);
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("react-m1-❤️").is_some());
        rt.click("add-reaction-m1");
        type_text(&mut rt, "no such emoji");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("emoji-picker").is_some());
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("emoji-picker").is_none());
        rt.click("more-reactions-m1");
        rt.click("draft-input");
        assert!(rt.state.emoji.is_none());
        assert_eq!(rt.state.snap.messages[0].reactions.len(), 2);
    }

    #[test]
    fn thread_picker_anchors_in_the_panel_and_reacts_to_the_right_event() {
        let mut rt = app_rt();
        rt.click("more-reactions-thread-m2");
        let picker = rt.find("emoji-picker").unwrap();
        assert!(picker.0 > rt.find("msg-m2").unwrap().0);
        rt.click("emoji-0");
        assert!(rt.state.snap.messages[1].reactions.iter().any(|r| r.key == "👍" && r.by_me));
        rt.click("add-reaction-thread-m3");
        type_text(&mut rt, "coffee");
        rt.click("emoji-0");
        assert!(rt.find("react-m3-☕").is_some());
        rt.click("add-reaction-thread-m3");
        rt.state.dispatch(Action::SelectRoom("r-maya".into()));
        assert!(rt.state.emoji.is_none());
    }

    #[test]
    fn settings_shortcut_and_palette() {
        let mut rt = app_rt();
        press(&mut rt, Key::Command(','), Mods::CMD);
        assert_eq!(rt.presented_focus_key(), Some("settings-account"));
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
        type_text(&mut rt, "!");
        press(&mut rt, Key::Down, Mods::NONE);
        press(&mut rt, Key::Down, Mods::NONE);
        press(&mut rt, Key::Up, Mods::NONE);
        assert_eq!(rt.state.palette.selected, 1);
        let chosen = rt.state.palette_results()[1].label.clone();
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(chosen, "Toggle Debug");
        assert!(rt.state.snap.debug_inspector);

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
        fake.toggle_debug();
        assert!(fake.prefs_path.is_none());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rixmat/prefs.json");
        let live = AppState::default().with_prefs(path.clone());
        assert!(!path.exists());
        let mut rt = Runtime::new(live, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("settings-open");
        rt.click("settings-advanced");
        rt.click("debug-inspector");
        rt.click("settings-appearance");
        rt.click("theme-1");
        assert!(path.exists());

        let again = AppState::default().with_prefs(path);
        assert_eq!(again.theme.name, "Dusk");
        assert!(again.snap.debug_inspector);
        assert!(again.error.is_none());

        rt.click("settings-account");
        rt.click("sign-out");
        rt.click("signin-browser");
        assert!(rt.state.snap.debug_inspector);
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
        rt.state.inviting = true;
        rt.state.nav_open = true;
        rt.state.error = Some("old failure".into());
        rt.state.search_gifs("cats");
        sign_out(&mut rt);
        let s = &rt.state;
        for edit in [&s.draft, &s.thread_draft, &s.recovery_key, &s.invite] {
            assert!(edit.text.is_empty());
        }
        assert!(s.error.is_none() && !s.gifs.is_open() && !s.inviting && !s.nav_open);
        assert!(!s.images_decoded("mxc://fake/avatar-oskar"), "decoded avatars go with the account");
    }

    #[test]
    fn invite_opens_from_the_button_and_closes_on_enter_escape_or_room_change() {
        let mut rt = app_rt();
        assert!(rt.find("invite-input").is_none());
        rt.click("invite-open");
        assert_eq!(rt.presented_focus_key(), Some("invite-input"));
        assert!(rt.find("invite-open").is_none());
        type_text(&mut rt, "@bob:localhost");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("invite-input").is_none() && rt.find("invite-open").is_some());
        assert!(rt.state.invite.text.is_empty() && !rt.state.inviting);

        rt.click("invite-open");
        type_text(&mut rt, "@half");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("invite-input").is_none());
        assert!(rt.state.invite.text.is_empty());
        assert_eq!(rt.presented_focus_key(), Some("invite-open"));

        rt.click("invite-open");
        rt.state.open_room("r-design".into());
        rt.click("settings-open");
        rt.click("settings-close");
        assert!(!rt.state.inviting && rt.find("invite-input").is_none());
    }

    fn rect(rt: &Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
        rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).map(|e| e.rect)
    }

    /// The app at `w`×`h` with the fake account's open thread closed.
    fn sized_rt(w: f32, h: f32) -> Runtime<AppState> {
        let mut rt = App::new(spec()).headless_runtime((w, h), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("close-thread");
        assert!(rect(&rt, "thread-pane").is_none());
        rt
    }

    #[test]
    fn an_open_thread_takes_the_rooms_place_when_both_dont_fit() {
        let mut rt = sized_rt(1100.0, 720.0);
        rt.click("open-thread-m5");
        assert!(rect(&rt, "timeline-pane").is_some() && rect(&rt, "thread-pane").is_some());
        assert!(rect(&rt, "room-sidebar").is_some());

        let mut rt = sized_rt(800.0, 600.0);
        rt.click("open-thread-m5");
        assert!(rect(&rt, "timeline-pane").is_none(), "the thread replaces the room");
        assert!(rect(&rt, "room-sidebar").is_some());
        let pane = rect(&rt, "thread-pane").unwrap();
        assert!(pane[2] >= ROOM_MIN_W, "thread is {} wide", pane[2]);
        rt.click("close-thread");
        assert!(rect(&rt, "thread-pane").is_none() && rect(&rt, "timeline-pane").is_some());
    }

    #[test]
    fn a_narrow_window_keeps_the_room_and_hides_the_room_list_behind_a_toggle() {
        let mut rt = sized_rt(480.0, 400.0);
        assert!(rect(&rt, "room-sidebar").is_none() && rect(&rt, "space-rail").is_none());
        let composer = rect(&rt, "draft-input").unwrap();
        assert!(composer[2] >= 300.0, "composer is {} wide", composer[2]);
        let feed = rect(&rt, "feed-scroll").unwrap();
        assert!(feed[2] >= 470.0, "timeline is {} wide", feed[2]);
        for key in ["send-main", "invite-open", "popout-room", "settings-open", "nav-toggle"] {
            let r = rect(&rt, key).unwrap();
            assert!(r[0] >= 0.0 && r[0] + r[2] <= 480.0, "{key} at {r:?} is clipped");
        }

        rt.click("nav-toggle");
        assert!(rect(&rt, "timeline-pane").is_none());
        assert!(rect(&rt, "space-rail").is_some());
        rt.click("room-r-design");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-design"));
        assert!(rect(&rt, "room-sidebar").is_none() && rect(&rt, "timeline-pane").is_some());
        rt.click("nav-toggle");
        rt.click("room-r-general");

        rt.click("open-thread-m5");
        assert!(rect(&rt, "timeline-pane").is_none() && rect(&rt, "thread-pane").is_some());
        rt.click("close-thread");
        assert!(rect(&rt, "timeline-pane").is_some());
    }

    fn frame_h(rt: &Runtime<AppState>, key: &str) -> f32 {
        rect(rt, &format!("{key}-frame")).unwrap()[3]
    }

    #[test]
    fn shift_enter_breaks_the_line_and_enter_sends_every_line() {
        let mut rt = app_rt();
        rt.click("draft-input");
        let one_line = frame_h(&rt, "composer");
        assert!((one_line - COMPOSER_H).abs() < 0.5, "one line is {one_line} tall");
        let before = rt.state.snap.timeline_messages().len();
        type_text(&mut rt, "first");
        press(&mut rt, Key::Enter, Mods::SHIFT);
        type_text(&mut rt, "second");
        assert_eq!(rt.state.draft.text, "first\nsecond");
        assert_eq!(rt.state.snap.timeline_messages().len(), before, "Shift-Enter doesn't send");
        assert!(frame_h(&rt, "composer") > one_line + 10.0, "grows by a line");
        let send = rect(&rt, "send-main").unwrap();
        let frame = rect(&rt, "composer-frame").unwrap();
        assert!((send[1] + send[3] - frame[1] - frame[3]).abs() < 0.5, "Send sits on the bottom edge");

        press(&mut rt, Key::Up, Mods::NONE);
        type_text(&mut rt, "!");
        assert_eq!(rt.state.draft.text, "first!\nsecond", "Up moves the caret to the line above");

        press(&mut rt, Key::Enter, Mods::NONE);
        let sent = rt.state.snap.timeline_messages().last().unwrap().body.clone();
        assert_eq!(sent, "first!\nsecond");
        assert!(rt.state.draft.text.is_empty());
        rt.frame(2.0 / 60.0);
        assert!((frame_h(&rt, "composer") - one_line).abs() < 0.5, "back to one line");

        rt.paste("  \n \n");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.timeline_messages().len(), before + 1, "blank lines don't send");
    }

    #[test]
    fn pasted_lines_stay_and_the_composer_caps_its_growth() {
        let mut rt = app_rt();
        let feed = rect(&rt, "feed-scroll").unwrap()[3];
        rt.click("draft-input");
        rt.paste("one\ntwo\nthree");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.draft.text, "one\ntwo\nthree");
        rt.frame(1.0 / 60.0);
        let three = frame_h(&rt, "composer");
        assert!(rect(&rt, "feed-scroll").unwrap()[3] < feed, "the timeline makes room");

        rt.paste("\nmore".repeat(20));
        rt.frame(1.0 / 60.0);
        let line = type_::BODY.line_px();
        let capped = frame_h(&rt, "composer");
        assert!(capped > three && capped <= COMPOSER_H + 7.0 * line + 0.5, "caps at 8 lines, is {capped}");

        // A short window caps it sooner.
        let mut rt = sized_rt(1100.0, 300.0);
        rt.click("draft-input");
        rt.paste("line\n".repeat(20));
        rt.frame(1.0 / 60.0);
        let lines = composer_lines(300.0);
        assert!(lines < 8);
        assert!(frame_h(&rt, "composer") <= COMPOSER_H + (lines - 1) as f32 * line + 0.5);

        // In the narrow layout the timeline keeps room and Send stays on screen.
        let mut rt = sized_rt(480.0, 400.0);
        rt.click("draft-input");
        rt.paste("line\n".repeat(20));
        rt.frame(1.0 / 60.0);
        assert!(frame_h(&rt, "composer") <= 400.0 * 0.4 + 2.0 * COMPOSER_H);
        assert!(rect(&rt, "feed-scroll").unwrap()[3] > 60.0);
        let send = rect(&rt, "send-main").unwrap();
        assert!(send[0] + send[2] <= 480.0 && send[1] + send[3] <= 400.0, "{send:?}");
    }

    #[test]
    fn the_thread_composer_takes_lines_too() {
        let mut rt = app_rt();
        rt.click("thread-input");
        type_text(&mut rt, "a");
        press(&mut rt, Key::Enter, Mods::SHIFT);
        type_text(&mut rt, "b");
        assert!(frame_h(&rt, "thread-composer") > COMPOSER_H + 10.0);
        press(&mut rt, Key::Enter, Mods::NONE);
        let sent = rt.state.snap.messages.last().unwrap();
        assert_eq!((sent.body.as_str(), sent.thread_root.is_some()), ("a\nb", true));
    }

    #[test]
    fn each_room_keeps_its_own_draft() {
        let mut rt = rt();
        rt.click("room-r-general");
        rt.click("draft-input");
        rt.paste("for general\nonly");
        rt.frame(1.0 / 60.0);
        rt.click("room-r-design");
        assert!(rt.state.draft.text.is_empty());
        rt.click("room-r-general");
        assert_eq!(rt.state.draft.text, "for general\nonly");
        rt.state.forget_account();
        assert!(rt.state.drafts.is_empty());
    }

    #[test]
    fn each_thread_keeps_its_own_draft() {
        let mut rt = rt();
        rt.click("thread-input");
        rt.paste("on m2");
        rt.frame(1.0 / 60.0);
        rt.click("open-thread-m1");
        assert!(rt.state.thread_draft.text.is_empty());
        rt.click("open-thread-m2");
        assert_eq!(rt.state.thread_draft.text, "on m2");
        rt.click("open-thread-m1");
        rt.state.forget_account();
        assert!(rt.state.thread_drafts.is_empty());
    }

    #[test]
    fn a_sent_message_shows_and_copies_its_line_breaks() {
        let mut rt = app_rt();
        rt.click("draft-input");
        rt.paste("upper line\nlower line");
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter, Mods::NONE);
        rt.frame(2.0 / 60.0);
        let body = text_at(&rt, "upper line");
        assert!(body[3] > 30.0, "two lines tall, not one: {body:?}");
        let bottom = body[1] + body[3] - 4.0;
        rt.pointer_down(body[0] + 1.0, body[1] + 4.0);
        rt.pointer_move(body[0] + body[2] - 1.0, bottom);
        rt.pointer_up(body[0] + body[2] - 1.0, bottom);
        rt.frame(3.0 / 60.0);
        press(&mut rt, Key::Command('c'), Mods::CMD);
        let copied = rt.take_copy_request().map(|c| c.to_string()).unwrap_or_default();
        assert!(copied.ends_with("upper line\nlower line"), "{copied:?}");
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
            assert!(rt.find(&format!("actions-{id}")).is_none(), "no reaction to a local echo");
            assert!(rt.find(&format!("add-reaction-{id}")).is_none());
        }
        assert!(rt.find("open-thread-m1").is_some() && rt.find("status-m1").is_none());
        rt.state.react("~txn1".into(), "👍");
        assert!(rt.state.snap.messages.iter().all(|m| m.id != "~txn1" || m.reactions.is_empty()));

        rt.set_on_popup_menu(Some(menus::on_popup_menu));
        right_click_row(&mut rt, "msg-~txn1");
        assert_eq!(menu_ids(&rt), ["copy-text"], "a local echo can only be copied");
    }

    fn rect_where(rt: &Runtime<AppState>, pick: impl Fn(&rune::ElementInfo) -> bool) -> [f32; 4] {
        rt.elements().into_iter().find(|e| pick(e)).map(|e| e.rect).unwrap()
    }

    /// Right-clicks the row clear of its text and of the floating bar; the last row with
    /// that key, so the thread panel's copy of a root once the thread is open.
    fn right_click_row(rt: &mut Runtime<AppState>, key: &str) {
        let [x, y, w, h] =
            rt.elements().into_iter().rev().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
        right_click(rt, (x + w - 4.0, y + h - 4.0));
    }

    fn text_at(rt: &Runtime<AppState>, starts: &str) -> [f32; 4] {
        rect_where(rt, |e| e.text.as_deref().is_some_and(|t| t.starts_with(starts)))
    }

    fn right_click(rt: &mut Runtime<AppState>, (x, y): (f32, f32)) {
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
    }

    fn menu_ids(rt: &Runtime<AppState>) -> Vec<String> {
        let (_, req) = rt.state.menu.as_ref().unwrap();
        req.menu()
            .entries()
            .iter()
            .filter_map(|e| match e {
                rune::PopupEntry::Item(i) => Some(i.id().to_owned()),
                _ => None,
            })
            .collect()
    }

    fn pick(rt: &mut Runtime<AppState>, id: &str) {
        rt.click(&format!("context-menu-item-{id}"));
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn right_click_a_message_for_its_menu() {
        let mut rt = app_rt();
        right_click_row(&mut rt, "msg-m1");
        assert_eq!(menu_ids(&rt), ["copy-text", "copy-message-link", "reply-in-thread", "add-reaction"]);
        pick(&mut rt, "copy-message-link");
        assert!(rt.state.menu.is_none());
        assert_eq!(
            rt.take_copy_request().as_deref(),
            Some(menus::permalink("r-general", Some("m1")).as_str())
        );

        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "copy-text");
        let body = rt.state.snap.messages[0].body.clone();
        assert_eq!(rt.take_copy_request().as_deref(), Some(body.as_str()));

        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "add-reaction");
        assert!(rt.find("emoji-picker").is_some());
        press(&mut rt, Key::Escape, Mods::NONE);

        rt.state.toggle_debug();
        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "view-source");
        assert!(rt.find("raw-m1").is_some());

        right_click_row(&mut rt, "msg-m1");
        pick(&mut rt, "reply-in-thread");
        assert_eq!(rt.state.snap.active_thread.as_deref(), Some("m1"));
        right_click_row(&mut rt, "msg-m1");
        assert!(!menu_ids(&rt).contains(&"reply-in-thread".to_owned()), "already in the thread");
        assert!(rt.find("add-reaction-thread-m1").is_some());
    }

    #[test]
    fn right_click_on_text_keeps_copy_and_on_a_link_only_the_link_menu() {
        let mut rt = app_rt();
        let [x, y, ..] = text_at(&rt, "Sliding Sync");
        right_click(&mut rt, (x + 20.0, y + 6.0));
        let ids = menu_ids(&rt);
        assert_eq!(ids.first().map(String::as_str), Some("copy"), "{ids:?}");
        assert!(ids.contains(&"copy-message-link".to_owned()), "{ids:?}");
        pick(&mut rt, "copy-message-link");
        assert_eq!(
            rt.take_copy_request().as_deref(),
            Some(menus::permalink("r-general", Some("m1")).as_str())
        );

        let link = rect_where(&rt, |e| e.key.as_deref() == Some("https://spec.matrix.org"));
        // The link wraps, so aim at its first word at the end of the first line.
        right_click(&mut rt, (link[0] + link[2] - 8.0, link[1] + 6.0));
        let ids = menu_ids(&rt);
        assert!(
            ids.contains(&"open-link".to_owned()) && !ids.contains(&"copy-message-link".to_owned()),
            "{ids:?}"
        );
    }

    #[test]
    fn right_click_a_room_to_copy_its_link() {
        let mut rt = app_rt();
        let room = rt.find("room-r-design").unwrap();
        right_click(&mut rt, room);
        assert_eq!(menu_ids(&rt), ["pop-out", "copy-room-link"]);
        pick(&mut rt, "copy-room-link");
        assert_eq!(rt.take_copy_request().as_deref(), Some(menus::permalink("r-design", None).as_str()));
    }

    #[test]
    fn a_drag_across_messages_copies_them_with_their_senders() {
        let mut rt = app_rt();
        let from = text_at(&rt, "Kumbel Nilsen");
        let to = text_at(&rt, "Nice. Can we");
        rt.pointer_down(from[0] + 1.0, from[1] + 4.0);
        rt.pointer_move(to[0] + 30.0, to[1] + 4.0);
        rt.pointer_up(to[0] + 30.0, to[1] + 4.0);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Command('c'), Mods::CMD);
        let copied = rt.take_copy_request().map(|c| c.to_string()).unwrap_or_default();
        let first = &rt.state.snap.messages[0].body;
        assert_eq!(copied, format!("Kumbel Nilsen\n{first}\n\nOskar\nNice."));

        rt.click("quick-m2-👍");
        press(&mut rt, Key::Command('c'), Mods::CMD);
        let again = rt.take_copy_request().map(|c| c.to_string());
        assert_eq!(again.as_deref(), Some(copied.as_str()), "reacting keeps the selection");
    }

    #[test]
    fn bar_and_picker_stay_inside_a_small_window() {
        let mut rt = app().headless_runtime((480.0, 400.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("close-thread");
        let feed = rect(&rt, "timeline-pane").unwrap();
        let bar = rect(&rt, "actions-m5").unwrap();
        assert!(bar[0] >= feed[0] && bar[0] + bar[2] <= feed[0] + feed[2], "{bar:?} in {feed:?}");
        rt.click("add-reaction-m5");
        rt.frame(1.0 / 60.0);
        let picker = rect(&rt, "emoji-picker").unwrap();
        assert!(picker[1] >= 0.0 && picker[1] + picker[3] <= 400.0, "{picker:?}");
    }
}
