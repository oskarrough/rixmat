//! `@` in a composer: a popover above it lists the open room's members, best match first,
//! and puts the chosen one in the field as a pill that goes out as a Matrix mention. The same
//! popover lists emoji for `:code` and commands for a leading `/` (see `shortcodes`).

use crate::avatar::{self, Shape};
use crate::gif_picker::Composer;
use crate::shortcodes;
use crate::state::AppState;
use crate::theme::{BASE_TEXT_SIZE, Colors};
use rixmat_sdk::mentions;
use rune::tok::radius;
use rune::{Align, Color, Cursor, El, Key, KeyEvent, Mark, MarkRange, Side, TextEdit, Tx, col, row, text};

/// Most people the popover lists.
const LIMIT: usize = 8;
const WIDTH: f32 = 300.0;
/// The pill id `@room` gets; no user ID starts with it and has no server.
const ROOM: &str = "@room";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Main,
    Thread,
    /// A popout window's composer, by window key.
    Popout(String),
}

impl Field {
    fn input_key(&self) -> &'static str {
        match self {
            Self::Main => "draft-input",
            Self::Thread => "thread-input",
            Self::Popout(_) => "popout-input",
        }
    }

    fn composer(&self) -> Option<Composer> {
        match self {
            Self::Main => Some(Composer::Main),
            Self::Thread => Some(Composer::Thread),
            Self::Popout(_) => None,
        }
    }

    fn frame_key(&self) -> &'static str {
        match self {
            Self::Main => "composer-frame",
            Self::Thread => "thread-composer-frame",
            Self::Popout(_) => "popout-composer-frame",
        }
    }

    fn window(&self) -> Option<&str> {
        match self {
            Self::Popout(key) => Some(key),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Completer {
    open: Option<Open>,
    /// The field and draft Escape closed the popover on; it stays shut until that draft changes.
    dismissed: Option<(Field, String)>,
    /// A line above a field's composer, as when a slash command isn't one.
    pub hint: Option<(Field, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trigger {
    Mention,
    Emoji,
    Command,
}

struct Open {
    field: Field,
    trigger: Trigger,
    /// The `@`, `:` or `/` and what follows it up to the caret.
    range: std::ops::Range<usize>,
    query: String,
    selected: usize,
}

/// Someone the popover offers or the whole room, an emoji, or a command.
struct Candidate {
    /// The user ID, the emoji, or the command as it goes in the field.
    id: String,
    name: String,
    avatar_url: Option<String>,
}

impl Completer {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

/// The `@query`, `:code` or leading `/command` the caret is at the end of, unless it sits in
/// a pill or the text is selected. A draft can hold both an `@` and a `:` token.
fn tokens(edit: &TextEdit) -> Vec<(Trigger, std::ops::Range<usize>, &str)> {
    let mut found = Vec::new();
    let (a, caret) = edit.range();
    if a != caret {
        return found;
    }
    let before = &edit.text[..caret];
    if let Some(query) = before.strip_prefix('/')
        && !query.contains(|c: char| c.is_whitespace() || c == '/')
    {
        found.push((Trigger::Command, 0..caret, query));
    }
    let starts_word = |at: usize| {
        let in_pill = edit.pills().any(|(r, _)| r.start <= at && at < r.end);
        !in_pill && before[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '(')
    };
    if let Some(at) = before.rfind('@') {
        let query = &before[at + 1..];
        if starts_word(at) && !query.is_empty() && query.len() <= 40 && !query.contains(['\n', '@']) {
            found.push((Trigger::Mention, at..caret, query));
        }
    }
    if let Some(at) = before.rfind(':') {
        let query = &before[at + 1..];
        let code = query.chars().count() >= 2 && query.chars().all(shortcodes::is_code_char);
        if code && starts_word(at) && !shortcodes::in_code(&edit.text, at) {
            found.push((Trigger::Emoji, at..caret, query));
        }
    }
    found
}

/// How well `name` (or `user_id`) answers `query`: lower is better, `None` not at all.
#[cfg(test)]
fn rank(query: &str, name: &str, user_id: &str) -> Option<u8> {
    rank_lower(&query.to_lowercase(), &name.to_lowercase(), user_id)
}

fn rank_lower(q: &str, name_lower: &str, user_id: &str) -> Option<u8> {
    if name_lower.starts_with(q) {
        Some(0)
    } else if name_lower.split_whitespace().any(|w| w.starts_with(q)) {
        Some(1)
    } else {
        let local = avatar::localpart(user_id).to_lowercase();
        if local.starts_with(q) {
            Some(2)
        } else if name_lower.contains(q) || local.contains(q) {
            Some(3)
        } else {
            None
        }
    }
}

impl AppState {
    pub(crate) fn field_edit(&mut self, field: &Field) -> Option<&mut TextEdit> {
        match field {
            Field::Main => Some(&mut self.draft),
            Field::Thread => Some(&mut self.thread_draft),
            Field::Popout(key) => self.popouts.iter_mut().find(|p| &p.key == key).map(|p| &mut p.draft),
        }
    }

    fn candidates(&self, trigger: Trigger, query: &str) -> Vec<Candidate> {
        match trigger {
            Trigger::Mention => self.people(query),
            Trigger::Emoji => shortcodes::search(query, LIMIT)
                .into_iter()
                .map(|(code, emoji)| Candidate {
                    id: emoji.into(),
                    name: format!(":{code}:"),
                    avatar_url: None,
                })
                .collect(),
            Trigger::Command => shortcodes::commands(query)
                .map(|c| Candidate {
                    id: format!("/{} ", c.name),
                    name: format!("/{}", c.name),
                    avatar_url: None,
                })
                .collect(),
        }
    }

    /// The open room's members matching `query`, best first; `@room` too for those allowed.
    fn people(&self, query: &str) -> Vec<Candidate> {
        let me = self.snap.user_id.as_str();
        let q = query.to_lowercase();
        let mut ranked: Vec<(u8, String, Option<&rixmat_sdk::Member>)> = self
            .snap
            .details
            .members
            .iter()
            .filter(|m| m.user_id != me && !m.invited)
            .filter_map(|m| {
                let name_lower = m.name.to_lowercase();
                let rank = rank_lower(&q, &name_lower, &m.user_id)?;
                let sort_key = if name_lower.is_empty() {
                    avatar::localpart(&m.user_id).to_lowercase()
                } else {
                    name_lower
                };
                Some((rank, sort_key, Some(m)))
            })
            .collect();
        if self.snap.details.can_mention_room && "room".starts_with(&q) {
            ranked.push((2, "room".into(), None));
        }
        ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        ranked
            .into_iter()
            .take(LIMIT)
            .map(|(_, _, m)| match m {
                Some(m) => {
                    let name = if m.name.is_empty() { avatar::localpart(&m.user_id) } else { &m.name };
                    Candidate {
                        id: m.user_id.clone(),
                        name: name.to_owned(),
                        avatar_url: m.avatar_url.clone(),
                    }
                }
                None => Candidate { id: ROOM.into(), name: "room".into(), avatar_url: None },
            })
            .collect()
    }

    /// Opens, narrows or closes the popover to follow what `field` now says.
    pub fn mention_draft_changed(&mut self, field: Field) {
        if self.mentions.hint.as_ref().is_some_and(|(f, _)| *f == field) {
            self.mentions.hint = None;
        }
        self.shortcode_typed(&field);
        let Some(edit) = self.field_edit(&field) else {
            return;
        };
        let text = edit.text.clone();
        let found: Vec<_> = tokens(edit)
            .into_iter()
            .map(|(trigger, range, query)| (trigger, range, query.to_owned()))
            .collect();
        let mine = self.mentions.open.as_ref().is_some_and(|o| o.field == field);
        if self.mentions.dismissed.as_ref().is_some_and(|(f, t)| *f == field && *t == text) {
            return;
        }
        if self.mentions.dismissed.as_ref().is_some_and(|(f, _)| *f == field) {
            self.mentions.dismissed = None;
        }
        let Some((trigger, range, query)) =
            found.into_iter().find(|(trigger, _, q)| !self.candidates(*trigger, q).is_empty())
        else {
            if mine {
                self.mentions.open = None;
            }
            return;
        };
        let selected = match &self.mentions.open {
            Some(o) if o.field == field && o.trigger == trigger && o.query == query => o.selected,
            _ => 0,
        };
        self.mentions.open = Some(Open { field, trigger, range, query, selected });
    }

    /// Up/Down and Tab choose, Enter inserts and Escape closes while the popover is open over
    /// `field`; Left and Right stay with the text field.
    pub fn mention_key(&mut self, field: Field, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(open) = self.mentions.open.as_ref().filter(|o| o.field == field) else {
            return false;
        };
        if ev.mods.cmd || ev.mods.ctrl {
            return false;
        }
        let n = self.candidates(open.trigger, &open.query).len();
        let step: isize = match ev.key {
            Key::Escape => {
                let text = self.field_edit(&field).map(|e| e.text.clone()).unwrap_or_default();
                self.mentions.open = None;
                self.mentions.dismissed = Some((field, text));
                return true;
            }
            Key::Enter if !ev.mods.shift => {
                let selected = open.selected;
                self.insert_mention(selected);
                return true;
            }
            Key::Tab if ev.mods.shift => -1,
            Key::Tab | Key::Down => 1,
            Key::Up => -1,
            _ => return false,
        };
        let next = (open.selected as isize + step).rem_euclid(n.max(1) as isize) as usize;
        if let Some(open) = &mut self.mentions.open {
            open.selected = next;
        }
        tx.scroll_into_view(format!("mention-{next}"));
        true
    }

    /// Replaces the token with the `index`th candidate: a person as a pill and a space after
    /// it, an emoji as itself, a command as its name and a space.
    fn insert_mention(&mut self, index: usize) {
        let Some(open) = self.mentions.open.take() else {
            return;
        };
        let Some(pick) = self.candidates(open.trigger, &open.query).into_iter().nth(index) else {
            return;
        };
        let Some(edit) = self.field_edit(&open.field) else {
            return;
        };
        if open.trigger == Trigger::Mention {
            edit.replace_with_pill(open.range, pick.id, &format!("@{}", pick.name));
            edit.insert(" ");
            return;
        }
        edit.set_selection(open.range.start, open.range.end);
        edit.insert(&pick.id);
        if let Some(composer) = open.field.composer() {
            self.gif_draft_changed(composer);
        }
    }
}

/// A draft as it goes out: each pill a Markdown mention link, `@room` as itself.
pub(crate) fn outgoing(edit: &TextEdit) -> String {
    let mut out = String::with_capacity(edit.text.len());
    let mut last = 0;
    let mut pills: Vec<_> = edit.pills().collect();
    pills.sort_by_key(|(r, _)| r.start);
    for (range, id) in pills {
        out.push_str(&edit.text[last..range.start]);
        let label = &edit.text[range.clone()];
        if id == ROOM {
            out.push_str(ROOM);
        } else {
            out.push_str(&mentions::link(label, id));
        }
        last = range.end;
    }
    out.push_str(&edit.text[last..]);
    out
}

/// A body's text in a field, each mention link a pill again, as editing a message needs.
pub(crate) fn editable(body: &str) -> TextEdit {
    let mut text = String::with_capacity(body.len());
    let mut pills = Vec::new();
    let mut last = 0;
    for link in mentions::links(body) {
        text.push_str(&body[last..link.range.start]);
        pills.push(MarkRange::new(text.len()..text.len() + link.label.len(), Mark::Pill(link.user_id)));
        text.push_str(&link.label);
        last = link.range.end;
    }
    text.push_str(&body[last..]);
    TextEdit::from_parts(text, pills, Vec::new())
}

fn shows_in(s: &AppState, field: &Field, window: Option<&str>) -> bool {
    field.window() == window && (*field != Field::Thread || s.snap.active_thread.is_some())
}

/// The popover above its composer in `window` (`None`: the main window), its hint, or nothing.
pub fn popover(s: &AppState, window: Option<&str>, t: Colors) -> Option<El> {
    let Some(open) = s.mentions.open.as_ref().filter(|o| shows_in(s, &o.field, window)) else {
        let (field, hint) = s.mentions.hint.as_ref().filter(|(f, _)| shows_in(s, f, window))?;
        return Some(
            text(hint.clone())
                .key("command-hint")
                .font(t.label())
                .color(t.text_secondary)
                .px(10.0)
                .py(4.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .anchored_fit(field.frame_key(), Side::Top, Align::Start, 6.0),
        );
    };
    let scale = f32::from(t.text_size) / f32::from(BASE_TEXT_SIZE);
    let mut list = col()
        .key("mentions")
        .role("listbox")
        .label(match open.trigger {
            Trigger::Mention => "People",
            Trigger::Emoji => "Emoji",
            Trigger::Command => "Commands",
        })
        .w(WIDTH)
        .padding(4.0)
        .gap(2.0)
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(8.0, 24.0, Color::BLACK.alpha(if t.dark { 0.4 } else { 0.15 }))
        .anchored_fit(open.field.frame_key(), Side::Top, Align::Start, 8.0);
    for (i, c) in s.candidates(open.trigger, &open.query).into_iter().enumerate() {
        let selected = i == open.selected;
        let input = open.field.input_key();
        let (face, detail) = if open.trigger == Trigger::Emoji {
            (Some(text(c.id.clone()).font(t.body()).w(22.0 * scale).align(Align::Center)), String::new())
        } else if open.trigger == Trigger::Command {
            let about = shortcodes::COMMANDS.iter().find(|cmd| c.name[1..] == *cmd.name);
            let detail = about.map(|cmd| format!("{} · {}", cmd.args, cmd.about)).unwrap_or_default();
            (None, detail)
        } else if c.id == ROOM {
            (
                Some(avatar::avatar(s, ROOM, "Room", None, 22.0 * scale, Shape::Room, t)),
                "Notify everyone in this room".to_owned(),
            )
        } else {
            (
                Some(avatar::avatar(
                    s,
                    &c.id,
                    &c.name,
                    c.avatar_url.as_deref(),
                    22.0 * scale,
                    Shape::Person,
                    t,
                )),
                c.id.clone(),
            )
        };
        list = list.child(
            row()
                .key(format!("mention-{i}"))
                .role("option")
                .label(c.name.clone())
                .a11y_selected(selected)
                .cursor(Cursor::Pointer)
                .w_full()
                .px(8.0)
                .py(t.room_py())
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .fill(if selected { t.selected() } else { Color::TRANSPARENT })
                .hover_fill(if selected { t.selected() } else { t.step(2.0) })
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    s.insert_mention(i);
                    tx.focus(input, false);
                })
                .children(face)
                .child(text(c.name).font(t.body()).color(t.text).shrink().truncate())
                .child(text(detail).font(t.label()).color(t.text_secondary).grow(1.0).shrink().truncate()),
        );
    }
    Some(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn names_rank_before_word_and_id_matches() {
        assert_eq!(rank("al", "Alex Rivera", "@alex:x"), Some(0));
        assert_eq!(rank("riv", "Alex Rivera", "@alex:x"), Some(1));
        assert_eq!(rank("ku", "K. N.", "@kumbel:x"), Some(2));
        assert_eq!(rank("ver", "Alex Rivera", "@alex:x"), Some(3));
        assert_eq!(rank("zed", "Alex Rivera", "@alex:x"), None);
    }

    /// The names the popover lists, each drawn.
    fn shown(rt: &Runtime<AppState>) -> Vec<String> {
        let Some(open) = rt.state.mentions.open.as_ref() else { return Vec::new() };
        let names: Vec<String> =
            rt.state.candidates(open.trigger, &open.query).into_iter().map(|c| c.name).collect();
        for i in 0..names.len() {
            assert!(rt.find(&format!("mention-{i}")).is_some());
        }
        names
    }

    #[test]
    fn at_and_letters_list_members_and_enter_inserts_a_mention_that_sends() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "hey @");
        assert!(rt.find("mentions").is_none(), "waits for a letter");
        type_text(&mut rt, "a");
        assert!(rt.find("mentions").is_some() && rt.find("mention-1").is_some());
        assert_eq!(shown(&rt), ["Alex Rivera", "Maya"], "a name's start first, then inside one");
        press(&mut rt, Key::Down, Mods::NONE);
        press(&mut rt, Key::Tab, Mods::NONE);
        press(&mut rt, Key::Up, Mods::NONE);
        assert_eq!(rt.state.mentions.open.as_ref().map(|o| o.selected), Some(1), "wraps and steps back");
        press(&mut rt, Key::Left, Mods::NONE);
        press(&mut rt, Key::Right, Mods::NONE);
        assert_eq!(rt.presented_focus_key(), Some("draft-input"));
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("mentions").is_none());
        assert_eq!(rt.state.draft.text, "hey @Maya ");
        type_text(&mut rt, "look");
        assert!(rt.find("mentions").is_none(), "a pill doesn't reopen it");

        let before = rt.state.snap.messages.len();
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.messages.len(), before + 1);
        let sent = rt.state.snap.messages.last().unwrap().body.clone();
        assert_eq!(sent, "hey [@Maya](https://matrix.to/#/@maya:matrix.org) look");
        assert_eq!(mentions::outgoing(&sent).user_ids, ["@maya:matrix.org"]);
    }

    #[test]
    fn an_edited_mention_stays_a_mention() {
        let body = format!("ask {} first", mentions::link("@Maya", "@maya:matrix.org"));
        let edit = editable(&body);
        assert_eq!(edit.text, "ask @Maya first");
        assert_eq!(
            edit.pills().map(|(r, id)| (r, id.to_owned())).collect::<Vec<_>>(),
            [(4..9, "@maya:matrix.org".to_owned())]
        );
        assert_eq!(outgoing(&edit), body);
    }

    #[test]
    fn clicking_a_member_in_the_thread_composer_inserts_them() {
        let mut rt = app_rt();
        rt.click("thread-input");
        type_text(&mut rt, "@kumb");
        rt.click("mention-0");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.thread_draft.text, "@Kumbel Nilsen ");
        assert_eq!(rt.presented_focus_key(), Some("thread-input"));
        assert!(rt.find("mentions").is_none());
    }

    #[test]
    fn escape_closes_until_the_query_changes_and_room_is_offered() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "@ro");
        assert_eq!(shown(&rt), ["room"]);
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("mentions").is_none() && rt.state.draft.text == "@ro");
        type_text(&mut rt, "o");
        assert!(rt.find("mentions").is_some());
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.draft.text, "@room ");
        assert_eq!(outgoing(&rt.state.draft), "@room ");

        rt.state.snap.details.can_mention_room = false;
        rt.state.draft.replace_text("");
        type_text(&mut rt, "@roo");
        assert!(rt.find("mentions").is_none(), "nobody matches, and @room isn't theirs");
        rt.state.draft.replace_text("");
        type_text(&mut rt, "mail@al");
        assert!(rt.find("mentions").is_none(), "only at the start of a word");
    }

    #[test]
    fn a_draft_keeps_its_pill_per_room_and_sign_out_forgets_the_popover() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "@may");
        press(&mut rt, Key::Enter, Mods::NONE);
        rt.click("room-r-notes");
        rt.click("room-r-general");
        assert_eq!(outgoing(&rt.state.draft), "[@Maya](https://matrix.to/#/@maya:matrix.org) ");
        rt.click("draft-input");
        type_text(&mut rt, "@ku");
        assert!(rt.state.mentions.is_open());
        sign_out(&mut rt);
        assert!(!rt.state.mentions.is_open());
    }
}
