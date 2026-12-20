use crate::appearance;
use crate::attachments::{Draft, Files};
use crate::gif_picker::{Composer, GifPicker};
use crate::theme::{self, Density, ThemeDoc};
use crate::view::members::Panel;
use crate::{
    link_preview, media, mentions, notify, palette, popout, prefs, reactions, reply_edit, settings, signin,
};
use rixmat_sdk::{Action, AuthState, Backend, FakeBackend, Snapshot, gif::parse_gif_command};
use rune::{AppHandle, TextEdit};
use std::collections::HashMap;
use std::path::PathBuf;

pub(crate) struct AppState {
    pub(crate) backend: Box<dyn Backend>,
    pub(crate) snap: Snapshot,
    pub(crate) signin: signin::SignInForm,
    /// The open room's draft; the others wait in `drafts` by room ID.
    pub(crate) draft: TextEdit,
    pub(crate) drafts: HashMap<String, TextEdit>,
    /// The open thread's draft; the others wait in `thread_drafts` by root event ID.
    pub(crate) thread_draft: TextEdit,
    pub(crate) thread_drafts: HashMap<String, TextEdit>,
    pub(crate) recovery_key: TextEdit,
    pub(crate) invite: TextEdit,
    /// Room details shows the invite field instead of its Invite button.
    pub(crate) inviting: bool,
    /// In a narrow window, the room list shows in place of the room.
    pub(crate) nav_open: bool,
    /// The space switcher's menu is open.
    pub(crate) switcher_open: bool,
    pub(crate) members: Panel,
    pub(crate) pins_open: bool,
    pub(crate) join: crate::join::Join,
    pub(crate) leave_menu: Option<String>,
    pub(crate) dm_id: TextEdit,
    pub(crate) new_name: TextEdit,
    pub(crate) creating: bool,
    /// Which of the "+" form's choices shows.
    pub(crate) new_kind: crate::view::sidebar::NewKind,
    pub(crate) new_encrypted: bool,
    /// Message whose raw event the debug inspector shows.
    pub(crate) inspected: Option<String>,
    pub(crate) gifs: GifPicker,
    pub(crate) mentions: mentions::Completer,
    pub(crate) files: Files,
    pub(crate) playback: Option<crate::playback::Playback>,
    pub(crate) profile: Option<crate::profile::Card>,
    pub(crate) emoji: Option<reactions::Picker>,
    /// Waiting replies, the message being edited and the delete prompt.
    pub(crate) respond: reply_edit::Respond,
    /// A context menu Rune asked this app to draw, and the window it belongs to.
    pub(crate) menu: Option<(Option<String>, rune::PopupMenuRequest)>,
    /// A failure on this side of the backend, such as a GIF search.
    pub(crate) error: Option<String>,
    /// A quiet line that isn't a failure, such as where a file was saved.
    pub(crate) notice: Option<String>,
    /// Lets background work reach the UI; `None` with fake data.
    pub(crate) handle: Option<AppHandle<AppState>>,
    pub(crate) palette: palette::Palette,
    pub(crate) settings: Option<settings::Section>,
    pub(crate) theme: ThemeDoc,
    /// The custom themes, saved alongside the active one.
    pub(crate) custom_themes: Vec<ThemeDoc>,
    pub(crate) text_size: u8,
    pub(crate) density: Density,
    pub(crate) appearance: appearance::Form,
    /// Desired setting; the Matrix snapshot can lag a click or arrive after sign-in.
    pub(crate) debug_inspector: bool,
    pub(crate) send_typing: bool,
    pub(crate) send_read_receipts: bool,
    pub(crate) presence: crate::presence::Presence,
    /// Where preferences are saved; `None` with fake data, so those runs leave no trace.
    pub(crate) prefs_path: Option<PathBuf>,
    /// Last room opened in this account, reopened automatically on startup.
    pub(crate) last_room: Option<String>,
    pub(crate) images: media::Images,
    pub(crate) viewers: HashMap<String, crate::viewer::Viewer>,
    pub(crate) links: link_preview::Links,
    pub(crate) popouts: Vec<popout::Popout>,
    pub(crate) notifier: notify::Notifier,
    /// Whether the window has focus, so the open room doesn't notify.
    pub(crate) focused: bool,
    /// `--scene controls` shows the controls sheet instead of the app.
    pub(crate) controls_sheet: bool,
    /// The "New" line Escape dismissed, by the message it stood above.
    pub(crate) new_line_seen: Option<String>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(Box::new(FakeBackend::new()))
    }
}

impl AppState {
    /// Your display name, or your Matrix ID's local part when there is none.
    pub(crate) fn my_name(&self) -> &str {
        if self.snap.user_name.trim().is_empty() {
            crate::avatar::localpart(&self.snap.user_id)
        } else {
            &self.snap.user_name
        }
    }

    pub(crate) fn new(backend: Box<dyn Backend>) -> Self {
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
            switcher_open: false,
            members: Panel::default(),
            pins_open: false,
            join: crate::join::Join::default(),
            leave_menu: None,
            dm_id: TextEdit::default(),
            new_name: TextEdit::default(),
            creating: false,
            new_kind: Default::default(),
            new_encrypted: true,
            inspected: None,
            gifs: GifPicker::default(),
            mentions: mentions::Completer::default(),
            files: Files::default(),
            playback: None,
            profile: None,
            emoji: None,
            respond: reply_edit::Respond::default(),
            menu: None,
            error: None,
            notice: None,
            handle: None,
            palette: palette::Palette::default(),
            settings: None,
            theme: ThemeDoc::default(),
            custom_themes: Vec::new(),
            text_size: theme::BASE_TEXT_SIZE,
            density: Density::Comfortable,
            appearance: appearance::Form::default(),
            debug_inspector: false,
            send_typing: true,
            send_read_receipts: true,
            presence: crate::presence::Presence::default(),
            prefs_path: None,
            last_room: None,
            images: media::Images::default(),
            viewers: HashMap::new(),
            links: link_preview::Links::default(),
            popouts: Vec::new(),
            notifier: notify::Notifier::default(),
            focused: true,
            controls_sheet: false,
            new_line_seen: None,
        }
    }

    /// Reads saved preferences from `path`, applies them, and saves there from now on.
    pub(crate) fn with_prefs(mut self, path: PathBuf) -> Self {
        match prefs::load(&path) {
            Ok(saved) => {
                self.custom_themes = saved.custom_themes();
                self.theme = saved.theme();
                self.text_size = saved.text_size();
                self.density = saved.density();
                self.debug_inspector = saved.features.as_ref().is_some_and(|f| f.debug_inspector);
                self.send_typing = saved.typing_notices();
                self.send_read_receipts = saved.read_receipts();
                self.links.on = saved.link_previews.unwrap_or(true);
                self.links.in_encrypted = saved.link_previews_encrypted.unwrap_or(false);
                self.last_room = saved.last_room;
                self.restore_debug();
            }
            Err(e) => self.error = Some(e),
        }
        self.prefs_path = Some(path);
        self
    }

    pub(crate) fn save_prefs(&mut self) {
        let Some(path) = &self.prefs_path else {
            return;
        };
        let prefs = prefs::Prefs {
            link_previews: Some(self.links.on),
            link_previews_encrypted: Some(self.links.in_encrypted),
            last_room: self.last_room.clone(),
            ..prefs::Prefs::new(
                &self.theme,
                &self.custom_themes,
                self.text_size,
                self.density,
                self.debug_inspector,
                self.send_typing,
                self.send_read_receipts,
            )
        };
        if let Err(e) = prefs::save(path, &prefs) {
            self.error = Some(e);
        }
    }

    fn restore_debug(&mut self) {
        if account(&self.snap).is_some() && self.debug_inspector != self.snap.debug_inspector {
            self.backend.dispatch(Action::SetDebugInspector(self.debug_inspector));
            self.snap = self.backend.snapshot();
        }
    }

    pub(crate) fn toggle_debug(&mut self) {
        self.debug_inspector = !self.debug_inspector;
        self.inspected = None;
        self.dispatch(Action::SetDebugInspector(self.debug_inspector));
        self.save_prefs();
    }

    pub(crate) fn set_theme(&mut self, theme: ThemeDoc) {
        if theme::preset(&theme.name).is_none() {
            match self.custom_themes.iter_mut().find(|t| t.name == theme.name) {
                Some(entry) => *entry = theme.clone(),
                None => self.custom_themes.push(theme.clone()),
            }
        }
        self.theme = theme;
        self.save_prefs();
    }

    /// The theme plus the text size and density, as the view root paints with.
    pub(crate) fn colors(&self, dark: bool) -> theme::Colors {
        theme::resolve_with(&self.theme, dark, self.text_size, self.density)
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref().or(self.snap.last_error.as_deref())
    }

    pub(crate) fn dismiss_error(&mut self) {
        self.error = None;
        self.dispatch(Action::DismissError);
    }

    pub(crate) fn create(&mut self, space: bool) {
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

    pub(crate) fn start_dm(&mut self, user_id: String) {
        let id = user_id.trim();
        if id.is_empty() {
            return;
        }
        self.dm_id = TextEdit::default();
        self.creating = false;
        self.nav_open = false;
        self.dispatch(Action::StartDm(id.into()));
    }

    pub(crate) fn invite(&mut self) {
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

    pub(crate) fn close_invite(&mut self) {
        self.inviting = false;
        self.invite.replace_text("");
    }

    /// Goes to a room the person picked, leaving the room list a narrow window had open.
    pub(crate) fn open_room(&mut self, room_id: String) {
        self.nav_open = false;
        self.dispatch(Action::SelectRoom(room_id));
    }

    /// Leaves `room_id`, stepping to its neighbour first if it is open, so nothing waits on the server.
    pub(crate) fn leave(&mut self, room_id: String) {
        if self.snap.active_room.as_ref() == Some(&room_id)
            && let Some(next) = self.snap.neighbour(&room_id)
        {
            self.open_room(next);
        }
        self.dispatch(Action::LeaveRoom(room_id));
    }

    pub(crate) fn react(&mut self, event_id: String, key: &str) {
        let Some(m) = self.snap.messages.iter().find(|m| m.id == event_id && m.acknowledged()) else {
            return;
        };
        let room_id = m.room_id.clone();
        self.dispatch(Action::ToggleReaction { room_id, event_id, key: key.into() });
    }

    pub(crate) fn refresh(&mut self) {
        let before = account(&self.snap).map(str::to_owned);
        let room_before = self.snap.active_room.take();
        let thread_before = self.snap.active_thread.clone();
        self.backend.catch_up();
        self.snap = self.backend.snapshot();
        if matches!(self.snap.auth, AuthState::PasswordOnly(_)) {
            self.signin.use_password = true;
        }
        if self.snap.active_room != room_before || self.snap.active_thread != thread_before {
            self.emoji = None;
            if self.profile.as_ref().is_some_and(|p| p.in_window(None)) {
                self.profile = None;
            }
        }
        if account(&self.snap) != before.as_deref() {
            if before.is_some() {
                self.forget_account();
            }
            self.restore_debug();
        }
        if self.snap.active_room != room_before {
            self.members = Panel::default();
            self.join_landed();
            self.pins_open = false;
            self.leave_menu = None;
            self.close_invite();
            let typing_elsewhere =
                self.presence.typing_room().is_some_and(|r| Some(r) != self.snap.active_room.as_deref());
            if typing_elsewhere {
                self.typing_stop();
            }
            swap_draft(&mut self.drafts, &mut self.draft, room_before, self.snap.active_room.as_ref());
            self.gif_draft_changed(Composer::Main);
            self.mention_draft_changed(mentions::Field::Main);
            if let Some(id) = &self.snap.active_room
                && self.last_room.as_deref() != Some(id.as_str())
            {
                self.last_room = Some(id.clone());
                self.save_prefs();
            }
        }
        if self.snap.auth == AuthState::SignedIn
            && self.snap.active_room.is_none()
            && let Some(id) = self.last_room.clone()
            && self.snap.rooms.iter().any(|r| r.id == id)
        {
            self.backend.dispatch(Action::SelectRoom(id));
        }
        if self.snap.active_thread != thread_before {
            let next = self.snap.active_thread.as_ref();
            swap_draft(&mut self.thread_drafts, &mut self.thread_draft, thread_before, next);
            self.gif_draft_changed(Composer::Thread);
            self.mention_draft_changed(mentions::Field::Thread);
        }
        self.viewers.retain(|_, v| v.message(&self.snap).is_some());
        self.finish_saves();
        self.refresh_playback();
        let notes = self.notifier.diff(&self.snap, self.focused);
        if self.handle.is_some() {
            notify::post(notes);
        }
    }

    /// Drops everything typed, opened or loaded for the account that just left,
    /// so none of it shows to the next one.
    fn forget_account(&mut self) {
        self.settings = None;
        self.switcher_open = false;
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
        self.members = Panel::default();
        self.pins_open = false;
        self.close_join();
        self.leave_menu = None;
        self.dm_id = TextEdit::default();
        self.drafts.clear();
        self.thread_drafts.clear();
        self.creating = false;
        self.inviting = false;
        self.nav_open = false;
        self.inspected = None;
        self.gifs = GifPicker::default();
        self.mentions = mentions::Completer::default();
        self.files.clear();
        self.playback = None;
        self.profile = None;
        self.emoji = None;
        self.forget_responses();
        self.menu = None;
        self.error = None;
        self.notice = None;
        self.images.clear();
        self.viewers.clear();
        self.links.hidden.clear();
        self.notifier = notify::Notifier::default();
        self.presence = crate::presence::Presence::default();
        self.new_line_seen = None;
        self.last_room = None;
        self.save_prefs();
        self.popouts.drain(..).for_each(popout::Popout::close);
    }

    pub(crate) fn dispatch(&mut self, action: Action) {
        if matches!(action, Action::OpenThread(Some(_)) | Action::SelectRoom(_) | Action::StartDm(_)) {
            self.members = Panel::default();
            self.pins_open = false;
        }
        self.backend.dispatch(action);
        self.refresh();
    }

    pub(crate) fn sign_in_password(&mut self) {
        let action = self.signin.password_action();
        self.dispatch(action);
    }

    pub(crate) fn send_main(&mut self) {
        if self.send_files(Draft::Room) {
            return;
        }
        let Some(room_id) = self.snap.active_room.clone() else {
            return;
        };
        let body = mentions::outgoing(&self.draft);
        if body.trim().is_empty() {
            return;
        }
        if parse_gif_command(&body).is_some() {
            return self.gif_submit(Composer::Main);
        }
        let Some(body) = self.command(mentions::Field::Main, body) else {
            return;
        };
        self.draft.replace_text("");
        self.typing_stop();
        self.send_from(&reply_edit::room_surface(&room_id), room_id, body, None);
    }

    pub(crate) fn send_thread(&mut self) {
        if self.send_files(Draft::Thread) {
            return;
        }
        let (Some(room_id), Some(root_id)) = (self.snap.active_room.clone(), self.snap.active_thread.clone())
        else {
            return;
        };
        let body = mentions::outgoing(&self.thread_draft);
        if body.trim().is_empty() {
            return;
        }
        if parse_gif_command(&body).is_some() {
            return self.gif_submit(Composer::Thread);
        }
        let Some(body) = self.command(mentions::Field::Thread, body) else {
            return;
        };
        self.thread_draft.replace_text("");
        self.send_from(&reply_edit::thread_surface(&root_id), room_id, body, Some(root_id));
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

pub(crate) fn account(snap: &Snapshot) -> Option<&str> {
    (snap.auth == AuthState::SignedIn).then_some(snap.user_id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use crate::view::view;
    use rune::{Env, Runtime};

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
        open_settings(&mut rt);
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

    #[test]
    fn presence_switches_default_on_and_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rixmat/prefs.json");
        let live = AppState::default().with_prefs(path.clone());
        assert!(live.send_typing && live.send_read_receipts);
        let mut rt = Runtime::new(live, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        open_settings(&mut rt);
        rt.click("settings-account");
        rt.click("typing-notices");
        rt.click("read-receipts");
        assert!(!rt.state.send_typing && !rt.state.send_read_receipts);
        let saved = prefs::load(&path).unwrap();
        assert!(!saved.typing_notices() && !saved.read_receipts());

        let again = AppState::default().with_prefs(path);
        assert!(!again.send_typing && !again.send_read_receipts);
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
        assert!(!s.images_decoded("avatar:mxc://fake/avatar-oskar"), "decoded avatars go with the account");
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
}
