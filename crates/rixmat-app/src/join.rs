//! Join a room: one field for an address or link (Enter joins) that also searches the
//! server's public directory listed below it, in the sidebar's "+" form.

use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::theme::Colors;
use crate::view::controls::{GAP, Look, button, field, primary_row, search_field};
use crate::view::sidebar::NewKind;
use rixmat_sdk::{Action, DirectoryQuery, PublicRoom, RoomAddress};
use rune::{El, TextEdit, Tx, WakeKey, col, row, text};
use std::time::Duration;

const DEBOUNCE: f64 = 0.3;
const SEARCH_WAKE: WakeKey = WakeKey::new(0x6a6e);

#[derive(Default)]
pub(crate) struct Join {
    address: TextEdit,
    server: TextEdit,
    /// The search the list shows; it follows the fields once they rest.
    query: DirectoryQuery,
    /// What the fields said when `poll` last looked, and when.
    typed: (String, String, f64),
    /// What the field said when a join was asked for; its failure shows until the field changes.
    asked: Option<String>,
    error_before: Option<String>,
}

impl Join {
    fn wanted(&self) -> (String, String) {
        let text = self.address.text.trim();
        let filter = if RoomAddress::parse(text).is_some() {
            self.query.filter.clone()
        } else {
            text.trim_start_matches('#').to_owned()
        };
        (filter, self.server.text.trim().to_owned())
    }

    fn settle(&mut self) {
        let (filter, server) = self.wanted();
        if filter != self.query.filter || server != self.query.server {
            self.query = DirectoryQuery { server, filter, pages: 1 };
        }
    }
}

impl AppState {
    /// Opens the "+" form on Join, with `address` typed in if given.
    pub(crate) fn open_join(&mut self, address: Option<&str>, tx: &mut Tx) {
        self.open_new(NewKind::Join, tx);
        self.nav_open = true;
        if let Some(address) = address {
            self.join.address.replace_text(address);
            self.join.settle();
        }
    }

    /// The room changed: a join just asked for has landed, so the form has done its job.
    pub(crate) fn join_landed(&mut self) {
        if self.join.asked.is_some() {
            self.creating = false;
            self.join = Join::default();
        }
    }

    pub(crate) fn close_join(&mut self) {
        self.join = Join::default();
    }

    /// Joins `address`, which opens the room once the server lets us in.
    pub(crate) fn join_room(&mut self, address: RoomAddress) {
        self.join.asked = Some(self.join.address.text.clone());
        self.join.error_before = self.snap.last_error.clone();
        self.dispatch(Action::JoinRoom(address));
    }

    fn join_typed(&mut self) {
        if let Some(address) = RoomAddress::parse(&self.join.address.text) {
            self.join_room(address);
        }
    }

    /// A matrix.to room link someone clicked: the room if we're in it, else the join form.
    pub(crate) fn follow_room_link(&mut self, address: RoomAddress, link: &str, tx: &mut Tx) {
        if self.snap.rooms.iter().any(|r| r.id == address.room) {
            self.dispatch(Action::SelectSpace(None));
            self.open_room(address.room);
        } else {
            self.open_join(Some(link), tx);
        }
    }

    /// The failure of the join just asked for, shown under the field.
    fn join_error(&self) -> Option<&str> {
        (self.join.asked.as_ref()? == &self.join.address.text).then_some(())?;
        let now = self.snap.last_error.as_deref()?;
        (self.join.error_before.as_deref() != Some(now)).then_some(now)
    }
}

/// Follows the fields into the directory search once they've rested for `DEBOUNCE`;
/// with fake data (no app handle) at once.
pub(crate) fn poll(s: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    if !(s.creating && s.new_kind == NewKind::Join) {
        return false;
    }
    let (filter, server) = s.join.wanted();
    if (filter.as_str(), server.as_str()) == (s.join.query.filter.as_str(), s.join.query.server.as_str()) {
        return false;
    }
    if s.handle.is_some()
        && (filter.clone(), server.clone()) != (s.join.typed.0.clone(), s.join.typed.1.clone())
    {
        s.join.typed = (filter, server, clock);
        tx.wake_after_key(SEARCH_WAKE, Duration::from_secs_f64(DEBOUNCE));
        return false;
    }
    if s.handle.is_some() && clock - s.join.typed.2 < DEBOUNCE {
        return false;
    }
    s.join.settle();
    true
}

/// The "+" form's Join choice: the address field, then the public rooms it searches.
pub(crate) fn form(s: &AppState, t: Colors) -> Vec<El> {
    let address = RoomAddress::parse(&s.join.address.text);
    let mut out = vec![
        search_field(
            field(
                &s.join.address,
                "join-input",
                "Room address or search",
                "#room:server or search".into(),
                t,
            )
            .on_edit(|s: &mut AppState| &mut s.join.address)
            .on_submit(|s: &mut AppState, _| s.join_typed())
            .on_escape(|s: &mut AppState, _: &mut Tx| s.close_new()),
            t,
        )
        .w_full(),
    ];
    if let Some(error) = s.join_error() {
        out.push(text(error.to_owned()).key("join-error").font(t.label()).color(t.danger).wrap().w_full());
    }
    if let Some(a) = address {
        out.push(primary_row(
            button("join-address", "Join", Look::Primary, t)
                .on_press(move |s: &mut AppState| s.join_room(a.clone())),
        ));
    }
    out.push(
        row()
            .w_full()
            .gap(GAP)
            .center_y()
            .child(text("Public rooms").font(t.label()).color(t.text_secondary).grow(1.0).shrink().truncate())
            .child(
                field(&s.join.server, "join-server", "Server", "your server".into(), t)
                    .w(110.0)
                    .shrink()
                    .on_edit(|s: &mut AppState| &mut s.join.server)
                    .on_escape(|s: &mut AppState, _: &mut Tx| s.close_new()),
            ),
    );
    out.push(directory(s, t));
    out
}

fn directory(s: &AppState, t: Colors) -> El {
    let found = s.backend.public_rooms(&s.join.query);
    let mut list = col().key("join-directory").w_full();
    let note = |words: String| text(words).font(t.label()).color(t.text_secondary).py(4.0);
    if let Some(error) = &found.error {
        return list.child(note(error.clone()).key("directory-error"));
    }
    if found.rooms.is_empty() {
        let words = if found.loading { "Loading…" } else { "No public rooms match" };
        return list.child(note(words.into()));
    }
    for room in &found.rooms {
        list = list.child(public_room(s, room, t));
    }
    if found.loading {
        list = list.child(note("Loading…".into()));
    } else if found.more {
        list = list.child(
            button("directory-more", "More", Look::Default, t)
                .w_full()
                .on_press(|s: &mut AppState| s.join.query.pages = s.join.query.pages.max(1) + 1),
        );
    }
    list
}

fn public_room(s: &AppState, room: &PublicRoom, t: Colors) -> El {
    let joined = s.snap.rooms.iter().any(|r| r.id == room.id);
    let id = room.id.clone();
    let address =
        RoomAddress { room: room.alias.clone().unwrap_or_else(|| room.id.clone()), via: Vec::new() };
    let action = if joined {
        button(&format!("open-{}", room.id), "Open", Look::Default, t).on_press(move |s: &mut AppState| {
            s.dispatch(Action::SelectSpace(None));
            s.open_room(id.clone());
        })
    } else {
        button(&format!("join-{}", room.id), "Join", Look::Default, t)
            .on_press(move |s: &mut AppState| s.join_room(address.clone()))
    };
    let about =
        if room.topic.is_empty() { room.alias.clone().unwrap_or_default() } else { room.topic.clone() };
    let detail = format!("{} · {about}", members(room.members));
    row()
        .key(format!("public-{}", room.id))
        .w_full()
        .gap(8.0)
        .center_y()
        .py(t.room_py())
        .child(avatar::avatar(s, &room.id, &room.name, room.avatar_url.as_deref(), 28.0, Shape::Room, t))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(text(room.name.clone()).font(t.body()).color(t.text).truncate())
                .child(
                    text(detail)
                        .font(t.label())
                        .color(t.text_secondary)
                        .truncate()
                        .help_when_truncated(about),
                ),
        )
        .child(action)
}

/// "12", "6.2k", "1.4M".
fn members(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => compact(n as f64 / 1e3, "k"),
        _ => compact(n as f64 / 1e6, "M"),
    }
}

fn compact(x: f64, unit: &str) -> String {
    if x < 10.0 { format!("{:.1}{unit}", x).replace(".0", "") } else { format!("{x:.0}{unit}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    fn error_line(rt: &rune::Runtime<AppState>) -> Option<String> {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some("join-error")).and_then(|e| e.text)
    }

    fn open(rt: &mut rune::Runtime<AppState>) {
        rt.click("new-toggle");
        rt.click("new-join");
        assert!(rt.find("join-directory").is_some());
    }

    #[test]
    fn member_counts_read_short() {
        assert_eq!(members(12), "12");
        assert_eq!(members(1_000), "1k");
        assert_eq!(members(6_210), "6.2k");
        assert_eq!(members(12_480), "12k");
        assert_eq!(members(1_400_000), "1.4M");
    }

    #[test]
    fn join_by_alias_opens_the_room() {
        let mut rt = app_rt();
        open(&mut rt);
        assert_eq!(rt.presented_focus_key(), Some("join-input"));
        type_text(&mut rt, "#rust:matrix.org");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("!rust:matrix.org"));
        assert!(rt.find("join-input").is_none(), "the room takes over");
        assert!(rt.find("room-!rust:matrix.org").is_some());
    }

    #[test]
    fn join_by_link_honours_via() {
        let mut rt = app_rt();
        open(&mut rt);
        rt.paste("https://matrix.to/#/!gtk:gnome.org?via=gnome.org");
        rt.frame(1.0 / 60.0);
        rt.click("join-address");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("!gtk:gnome.org"));
    }

    #[test]
    fn the_directory_filters_pages_and_joins() {
        let mut rt = app_rt();
        open(&mut rt);
        assert!(rt.find("public-!hq:matrix.org").is_some());
        assert!(rt.find("public-!offtopic:matrix.org").is_none(), "second page");
        rt.click("directory-more");
        assert!(rt.find("public-!offtopic:matrix.org").is_some());
        assert!(rt.find("open-r-design").is_some(), "already in it");

        rt.click("join-input");
        type_text(&mut rt, "sync");
        assert!(rt.find("public-!hq:matrix.org").is_none());
        rt.click("join-!sliding:matrix.org");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("!sliding:matrix.org"));

        open(&mut rt);
        rt.click("join-server");
        type_text(&mut rt, "gnome.org");
        assert!(rt.find("public-!gnome:gnome.org").is_some());
        type_text(&mut rt, "x");
        assert!(rt.find("directory-error").is_some());
    }

    #[test]
    fn a_refusal_shows_at_the_field_and_in_the_error_bar() {
        let mut rt = app_rt();
        open(&mut rt);
        type_text(&mut rt, "#nowhere:matrix.org");
        press(&mut rt, Key::Enter, Mods::NONE);
        let shown = error_line(&rt);
        assert_eq!(shown.as_deref(), Some("No room found at #nowhere:matrix.org"));
        assert_eq!(rt.state.snap.last_error.as_deref(), shown.as_deref());
        type_text(&mut rt, "x");
        assert!(rt.find("join-error").is_none(), "typing again clears it");
        rt.state.join.address.replace_text("");
        rt.click("join-input");
        type_text(&mut rt, "#inner-circle:matrix.org");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(error_line(&rt).is_some_and(|t| t.contains("knock")));
    }

    #[test]
    fn sign_out_forgets_the_join_column() {
        let mut rt = app_rt();
        open(&mut rt);
        type_text(&mut rt, "rust");
        sign_out(&mut rt);
        assert!(!rt.state.creating && rt.state.join.address.text.is_empty());
    }
}
