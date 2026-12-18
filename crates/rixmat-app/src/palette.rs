//! Cmd-K / Ctrl-K: one box that jumps to a room, a space or a person, or runs an action.
//! `#` narrows to rooms and spaces, `@` to people, `!` to actions; bare text searches all of
//! them, grouped. Pasting a theme (JSON or an Omarchy `colors.toml`) offers to use it.

use crate::state::AppState;
use crate::theme::{self, Colors, ThemeDoc};
use crate::view::controls::{field, search_field};
use rixmat_sdk::{Action, RoomAddress, Snapshot};
use rune::tok::radius;
use rune::{
    Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, hairline, row, spacer, text,
};

const PER_GROUP: usize = 5;
const SCOPED: usize = 30;

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: TextEdit,
    pub selected: usize,
}

/// Display order of result groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Rooms,
    Spaces,
    People,
    Actions,
}

impl Group {
    fn title(self) -> &'static str {
        match self {
            Self::Rooms => "Rooms",
            Self::Spaces => "Spaces",
            Self::People => "People",
            Self::Actions => "Actions",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Room(String),
    Space(String),
    ToggleDebug,
    Theme(String),
    UseTheme(Box<ThemeDoc>),
    CopyTheme,
    Settings,
    SignOut,
    NewRoom,
    Join(RoomAddress),
    /// Alt-Up/Down: by how many rooms, and whether only to unread ones.
    StepRoom(isize, bool),
    MarkRead,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub group: Group,
    pub label: String,
    pub hint: String,
    pub cmd: Cmd,
}

fn item(group: Group, label: impl Into<String>, hint: impl Into<String>, cmd: Cmd) -> Item {
    Item { group, label: label.into(), hint: hint.into(), cmd }
}

/// What a query's first character narrows it to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Rooms,
    People,
    Actions,
}

impl Scope {
    fn admits(self, g: Group) -> bool {
        match self {
            Self::All => true,
            Self::Rooms => matches!(g, Group::Rooms | Group::Spaces),
            Self::People => g == Group::People,
            Self::Actions => g == Group::Actions,
        }
    }
}

/// The scope and the text left to match.
pub fn split_scope(query: &str) -> (Scope, &str) {
    let q = query.trim_start();
    let scope = match q.chars().next() {
        Some('#') => Scope::Rooms,
        Some('@') => Scope::People,
        Some('!') => Scope::Actions,
        _ => return (Scope::All, q.trim()),
    };
    (scope, q[1..].trim())
}

/// How well `needle` matches `label`, higher is better; `None` when it doesn't. Case is ignored,
/// and so is a leading `#` or `@` on the label. Whole match beats prefix beats a word start beats
/// anywhere inside beats the letters in order.
#[cfg(test)]
pub fn score(needle: &str, label: &str) -> Option<i32> {
    score_lower(&needle.to_lowercase(), label)
}

fn score_lower(needle: &str, label: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    let hay = label.trim_start_matches(['#', '@']).to_lowercase();
    let shorter = -(hay.chars().count() as i32);
    if hay == needle {
        return Some(1000);
    }
    if hay.starts_with(needle) {
        return Some(800 + shorter);
    }
    if let Some(at) = hay.find(needle) {
        let word_start = hay[..at].ends_with([' ', ':', '-', '_', '.', '#', '@']);
        return Some(if word_start { 600 } else { 400 } + shorter);
    }
    // Letters in order: fewer gaps rank higher.
    let mut gaps = 0;
    let mut chars = hay.chars();
    for want in needle.chars() {
        loop {
            match chars.next() {
                Some(c) if c == want => break,
                Some(_) => gaps += 1,
                None => return None,
            }
        }
    }
    Some(200 - gaps.min(150) + shorter / 4)
}

fn room_item(snap: &Snapshot, room: &rixmat_sdk::Room) -> Item {
    let (group, hint) = if room.is_dm {
        (Group::People, "Direct message".to_owned())
    } else {
        let mut hint = String::new();
        for id in &room.space_ids {
            if let Some(space) = snap.spaces.iter().find(|s| &s.id == id) {
                if !hint.is_empty() {
                    hint.push_str(", ");
                }
                hint.push_str(&space.name);
            }
        }
        (Group::Rooms, hint)
    };
    let hint = if room.unread > 0 {
        if hint.is_empty() {
            format!("{} new", room.unread)
        } else {
            format!("{hint}  ·  {} new", room.unread)
        }
    } else {
        hint
    };
    item(group, room.name.clone(), hint, Cmd::Room(room.id.clone()))
}

fn action_candidates(snap: &Snapshot, active_theme: &ThemeDoc, out: &mut Vec<Item>) {
    out.push(item(
        Group::Actions,
        "Settings",
        if cfg!(target_os = "macos") { "⌘," } else { "Ctrl ," },
        Cmd::Settings,
    ));
    out.push(item(
        Group::Actions,
        "Toggle Debug",
        if snap.debug_inspector { "On" } else { "Off" },
        Cmd::ToggleDebug,
    ));
    out.push(item(Group::Actions, "New room or space", "", Cmd::NewRoom));
    let alt = if cfg!(target_os = "macos") { "⌥" } else { "Alt " };
    for (label, keys, cmd) in [
        ("Previous room", "↑", Cmd::StepRoom(-1, false)),
        ("Next room", "↓", Cmd::StepRoom(1, false)),
        ("Previous unread room", "⇧↑", Cmd::StepRoom(-1, true)),
        ("Next unread room", "⇧↓", Cmd::StepRoom(1, true)),
    ] {
        out.push(item(Group::Actions, label, format!("{alt}{keys}"), cmd));
    }
    out.push(item(Group::Actions, "Mark room read", "Esc", Cmd::MarkRead));
    let mut themes = theme::presets();
    if !themes.iter().any(|t| t.name == active_theme.name) {
        themes.push(active_theme.clone());
    }
    for t in themes {
        let hint = if t.name == active_theme.name { "Active" } else { "" };
        out.push(item(Group::Actions, format!("Theme: {}", t.name), hint, Cmd::Theme(t.name.clone())));
    }
    out.push(item(Group::Actions, "Copy theme JSON", "Paste a theme here to import", Cmd::CopyTheme));
    out.push(item(Group::Actions, "Sign out", snap.user_id.clone(), Cmd::SignOut));
}

/// The rows to show for `query`, in order. A pasted theme comes first; bare text is grouped,
/// a scoped query is one list best-first.
pub fn results(snap: &Snapshot, active_theme: &ThemeDoc, query: &str) -> Vec<Item> {
    if let Some(doc) = pasted_theme(query) {
        let label = format!("Use theme “{}”", doc.name);
        return vec![item(Group::Actions, label, "Pasted", Cmd::UseTheme(Box::new(doc)))];
    }
    let join = RoomAddress::parse(query).filter(|a| !snap.rooms.iter().any(|r| r.id == a.room));
    let join = join.map(|a| item(Group::Rooms, format!("Join {}", a.room), "Join room", Cmd::Join(a)));
    let (scope, needle) = split_scope(query);
    let needle = needle.to_lowercase();

    enum Hit<'a> {
        Room(&'a rixmat_sdk::Room),
        Space(&'a rixmat_sdk::Space),
        Action(Item),
    }
    let mut scored: Vec<(i32, Group, Hit<'_>)> = Vec::new();
    if scope.admits(Group::Rooms) || scope.admits(Group::People) {
        for room in &snap.rooms {
            let group = if room.is_dm { Group::People } else { Group::Rooms };
            if scope.admits(group)
                && let Some(s) = score_lower(&needle, &room.name)
            {
                scored.push((s, group, Hit::Room(room)));
            }
        }
    }
    if scope.admits(Group::Spaces) {
        for space in &snap.spaces {
            if let Some(s) = score_lower(&needle, &space.name) {
                scored.push((s, Group::Spaces, Hit::Space(space)));
            }
        }
    }
    if scope.admits(Group::Actions) {
        let mut actions = Vec::with_capacity(16);
        action_candidates(snap, active_theme, &mut actions);
        for act in actions {
            if let Some(s) = score_lower(&needle, &act.label) {
                scored.push((s, Group::Actions, Hit::Action(act)));
            }
        }
    }

    let materialize = |hit: Hit<'_>| match hit {
        Hit::Room(room) => room_item(snap, room),
        Hit::Space(space) => item(Group::Spaces, space.name.clone(), "Space", Cmd::Space(space.id.clone())),
        Hit::Action(act) => act,
    };

    if scope == Scope::All {
        scored.sort_by_key(|(s, g, _)| (*g, -s));
        let mut counts = [0usize; 4];
        let mut out: Vec<Item> = join.into_iter().collect();
        for (_, g, hit) in scored {
            let slot = &mut counts[g as usize];
            if *slot < PER_GROUP {
                *slot += 1;
                out.push(materialize(hit));
            }
        }
        out
    } else {
        scored.sort_by_key(|(s, _, _)| -s);
        join.into_iter().chain(scored.into_iter().map(|(_, _, hit)| materialize(hit))).take(SCOPED).collect()
    }
}

/// A theme someone pasted into the box, if the text is one.
fn pasted_theme(query: &str) -> Option<ThemeDoc> {
    let q = query.trim();
    let looks_like = q.starts_with('{') || (q.contains('=') && q.contains("background"));
    looks_like.then(|| theme::import(q).ok()).flatten()
}

impl AppState {
    pub fn palette_results(&self) -> Vec<Item> {
        results(&self.snap, &self.theme, &self.palette.query.text)
    }

    pub fn open_palette(&mut self, tx: &mut Tx) {
        self.palette.open = true;
        self.palette.query.replace_text("");
        self.palette.selected = 0;
        tx.focus("palette-input", false);
    }

    pub fn close_palette(&mut self) {
        self.palette.open = false;
        self.palette.query.replace_text("");
        self.palette.selected = 0;
    }

    fn move_selection(&mut self, by: isize, tx: &mut Tx) {
        let n = self.palette_results().len();
        if n == 0 {
            return;
        }
        let next = (self.palette.selected as isize + by).rem_euclid(n as isize) as usize;
        self.palette.selected = next;
        tx.scroll_into_view(format!("pal-{next}"));
    }

    /// Runs the row at `index` and closes the palette.
    pub fn run_palette(&mut self, index: usize, tx: &mut Tx) {
        let Some(chosen) = self.palette_results().into_iter().nth(index) else {
            return;
        };
        self.close_palette();
        match chosen.cmd {
            Cmd::Room(id) => {
                let visible = self.snap.visible_rooms().iter().any(|r| r.id == id);
                if !visible {
                    self.dispatch(Action::SelectSpace(None));
                }
                self.open_room(id);
            }
            Cmd::Space(id) => self.dispatch(Action::SelectSpace(Some(id))),
            Cmd::ToggleDebug => self.toggle_debug(),
            Cmd::Theme(name) => {
                if let Some(t) = theme::preset(&name) {
                    self.set_theme(t);
                }
            }
            Cmd::UseTheme(doc) => self.set_theme(*doc),
            Cmd::CopyTheme => tx.copy(self.theme.to_json()),
            Cmd::Settings => self.open_settings(),
            Cmd::SignOut => self.dispatch(Action::SignOut),
            Cmd::StepRoom(by, unread) => self.step_room(by, unread),
            Cmd::MarkRead => self.mark_room_read(),
            Cmd::Join(address) => self.join_room(address),
            Cmd::NewRoom => self.open_new(crate::view::sidebar::NewKind::Room, tx),
        }
    }
}

/// The global shortcut: Cmd-K on macOS, Ctrl-K elsewhere, toggles the palette.
pub fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !ev.is_command('k') {
        return false;
    }
    if s.palette.open {
        s.close_palette();
    } else {
        s.open_palette(tx);
    }
    true
}

fn input_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Down => s.move_selection(1, tx),
        Key::Up => s.move_selection(-1, tx),
        Key::Enter => {
            let i = s.palette.selected;
            s.run_palette(i, tx);
        }
        Key::Escape => s.close_palette(),
        _ => return false,
    }
    true
}

pub fn shortcut_label() -> &'static str {
    if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl K" }
}

/// The palette over everything, or nothing while it's closed.
pub fn overlay(s: &AppState, c: Colors) -> Option<El> {
    if !s.palette.open {
        return None;
    }
    let results = s.palette_results();
    let selected = s.palette.selected.min(results.len().saturating_sub(1));

    let mut list = col().w_full().padding(6.0).gap(2.0);
    let mut last_group = None;
    let grouped = split_scope(&s.palette.query.text).0 == Scope::All;
    for (i, it) in results.iter().enumerate() {
        if grouped && last_group != Some(it.group) {
            last_group = Some(it.group);
            list = list.child(
                text(it.group.title())
                    .font(c.section())
                    .color(c.text_secondary)
                    .px(10.0)
                    .pt(if i == 0 { 4.0 } else { 10.0 })
                    .pb(2.0),
            );
        }
        let on = i == selected;
        list = list.child(
            row()
                .key(format!("pal-{i}"))
                .role("option")
                .label(it.label.clone())
                .a11y_selected(on)
                .cursor(Cursor::Pointer)
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .center_y()
                .radius(radius::SM)
                .fill(if on { c.selected() } else { Color::TRANSPARENT })
                .hover_fill(if on { c.selected() } else { c.step(2.0) })
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.run_palette(i, tx))
                .child(text(it.label.clone()).font(c.body()).color(c.text).shrink().truncate())
                .child(spacer())
                .child(text(it.hint.clone()).font(c.label()).color(c.text_secondary).shrink().truncate()),
        );
    }
    if results.is_empty() {
        list = list.child(text("No matches").font(c.body()).color(c.text_secondary).px(10.0).py(8.0));
    }

    let input = field(
        &s.palette.query,
        "palette-input",
        "Command palette",
        "Jump to a room, person or action…".into(),
        c,
    )
    .autofocus()
    .on_edit(|s: &mut AppState| &mut s.palette.query)
    .on_input_change(|s: &mut AppState, _: &mut Tx| s.palette.selected = 0)
    .on_input_key(input_key);

    let footer = row().w_full().px(14.0).py(8.0).gap(14.0).children(
        ["# rooms", "@ people", "! actions", "↑↓ move", "↵ run", "esc close"]
            .map(|hint| text(hint).font(c.label()).color(c.text_secondary)),
    );

    let card = col()
        .key("palette")
        .role("dialog")
        .label("Command palette")
        .modal(true, |s: &mut AppState| s.close_palette())
        .w(560.0)
        .radius(radius::MD)
        .fill(c.card)
        .border(1.0, c.card_border)
        .clip_corners([radius::MD; 4])
        .child(el().w_full().padding(10.0).child(search_field(input, c).w_full()))
        .child(hairline(c.card_border))
        .child(
            col()
                .key("palette-results")
                .w_full()
                .max_h(380.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(list),
        )
        .child(hairline(c.card_border))
        .child(footer);

    Some(
        col()
            .key("palette-scrim")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(c.scrim())
            .items_center()
            .pt(72.0)
            .child(card),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rixmat_sdk::{Backend, FakeBackend};

    fn snap() -> Snapshot {
        FakeBackend::new().snapshot()
    }

    fn labels(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn scopes_by_prefix() {
        assert_eq!(split_scope("#gen"), (Scope::Rooms, "gen"));
        assert_eq!(split_scope(" @ maya"), (Scope::People, "maya"));
        assert_eq!(split_scope("!theme"), (Scope::Actions, "theme"));
        assert_eq!(split_scope("plain "), (Scope::All, "plain"));
        assert_eq!(split_scope(""), (Scope::All, ""));
    }

    #[test]
    fn ranking_prefers_exact_then_prefix_then_word_then_fuzzy() {
        let exact = score("general", "#general").unwrap();
        let prefix = score("gen", "#general").unwrap();
        let word = score("debug", "Toggle Debug").unwrap();
        let inside = score("era", "#general").unwrap();
        let fuzzy = score("gnrl", "#general").unwrap();
        assert!(exact > prefix && prefix > word && word > inside && inside > fuzzy);
        assert_eq!(score("xyz", "#general"), None);
        assert_eq!(score("GEN", "#general"), Some(prefix));
        assert_eq!(score("", "anything"), Some(0));
    }

    #[test]
    fn prefixes_filter_groups() {
        let (s, t) = (snap(), ThemeDoc::default());
        let rooms = results(&s, &t, "#");
        assert!(rooms.iter().all(|i| matches!(i.group, Group::Rooms | Group::Spaces)));
        assert!(labels(&rooms).contains(&"Home"));
        assert_eq!(labels(&results(&s, &t, "@")), ["Maya"]);
        let actions = results(&s, &t, "!dusk");
        assert_eq!(actions[0].cmd, Cmd::Theme("Dusk".into()));
        assert!(actions.iter().all(|i| i.group == Group::Actions));
        assert_eq!(results(&s, &t, "#des")[0].cmd, Cmd::Room("r-design".into()));
    }

    #[test]
    fn bare_text_is_grouped_and_capped() {
        let (s, t) = (snap(), ThemeDoc::default());
        let all = results(&s, &t, "");
        let groups: Vec<Group> = all.iter().map(|i| i.group).collect();
        let mut sorted = groups.clone();
        sorted.sort();
        assert_eq!(groups, sorted);
        assert!(groups.contains(&Group::People) && groups.contains(&Group::Spaces));
        assert_eq!(all.iter().filter(|i| i.group == Group::Actions).count(), PER_GROUP);

        let a = results(&s, &t, "a");
        assert!(a.iter().any(|i| i.label == "Maya") && a.iter().any(|i| i.label == "Arbe"));
    }

    #[test]
    fn pasted_theme_is_offered() {
        let (s, t) = (snap(), ThemeDoc::default());
        let json = r##"{"version":1,"name":"Mine","light":{"bg":"#fff","fg":"#111","accent":"#06c"}}"##;
        let r = results(&s, &t, json);
        assert_eq!(r.len(), 1);
        assert!(matches!(&r[0].cmd, Cmd::UseTheme(d) if d.name == "Mine"));
        assert!(results(&s, &t, "{broken").is_empty());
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
    fn an_address_you_are_not_in_offers_to_join_it() {
        assert!(
            labels(&results(&snap(), &ThemeDoc::default(), "#rust")).iter().all(|l| !l.starts_with("Join"))
        );
        let mut rt = app_rt();
        press(&mut rt, Key::Command('k'), Mods::CMD);
        rt.paste("https://matrix.to/#/%23rust%3Amatrix.org");
        rt.frame(1.0 / 60.0);
        assert_eq!(labels(&rt.state.palette_results())[0], "Join #rust:matrix.org");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("!rust:matrix.org"));
    }

    #[test]
    fn palette_arrows_actions_and_clicks() {
        let mut rt = app_rt();
        pick_space(&mut rt, Some("s-arbe"));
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
}
