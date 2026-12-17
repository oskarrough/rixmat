//! A single picker belongs to the window and button that opened it. The same
//! Matrix event may be on screen in two panes and several windows at once.

use super::emoji::{EMOJI, Emoji};
use crate::state::AppState;
use crate::theme::Colors;
use crate::view::widgets::field;
use rune::tok::{radius, type_};
use rune::{Align, Cursor, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, el, row, text};

const COLS: usize = 8;
const CELL: f32 = 34.0;
const PAD: f32 = 8.0;

pub struct Picker {
    event_id: String,
    window: Option<String>,
    anchor: String,
    search: TextEdit,
    selected: usize,
}

impl Picker {
    pub fn new(event_id: &str, window: Option<&str>, anchor: &str) -> Self {
        Self {
            event_id: event_id.into(),
            window: window.map(str::to_owned),
            anchor: anchor.into(),
            search: TextEdit::default(),
            selected: 0,
        }
    }

    pub fn in_window(&self, window: Option<&str>) -> bool {
        self.window.as_deref() == window
    }

    pub fn anchored_to(&self, window: Option<&str>, key: &str) -> bool {
        self.in_window(window) && self.anchor == key
    }

    fn results(&self) -> impl Iterator<Item = Emoji> {
        let query = self.search.text.trim().trim_matches(':').to_ascii_lowercase().replace('_', " ");
        EMOJI.iter().copied().filter(move |(emoji, name)| name.contains(&query) || emoji.contains(&query))
    }
}

fn pick(s: &mut AppState, emoji: &str) {
    if let Some(p) = s.emoji.take() {
        s.react(p.event_id, emoji);
    }
}

fn navigate(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(p) = &mut s.emoji else { return false };
    if ev.mods != rune::Mods::NONE {
        return false;
    }
    let step = match ev.key {
        Key::Left => -1,
        Key::Right => 1,
        Key::Up => -(COLS as isize),
        Key::Down => COLS as isize,
        _ => return false,
    };
    let n = p.results().count();
    if n > 0 {
        p.selected = p.selected.saturating_add_signed(step).min(n - 1);
        tx.scroll_into_view(format!("emoji-{}", p.selected));
    }
    true
}

pub fn popover(s: &AppState, window: Option<&str>, t: Colors) -> Option<El> {
    let p = s.emoji.as_ref().filter(|p| p.in_window(window))?;
    let results: Vec<_> = p.results().collect();
    let mut search = field(&p.search, "emoji-search", "Search emoji", "Search emoji".into(), t)
        .w_full()
        .autofocus()
        .controls("emoji-list")
        .on_edit_opt(|s: &mut AppState| s.emoji.as_mut().map(|p| &mut p.search))
        .on_input_change(|s: &mut AppState, tx: &mut Tx| {
            if let Some(p) = &mut s.emoji {
                p.selected = 0;
                tx.scroll_to_instant("emoji-list", 0.0, 0.0);
            }
        })
        .on_input_key(navigate)
        .on_submit(|s: &mut AppState, _| {
            if let Some((emoji, _)) = s.emoji.as_ref().and_then(|p| p.results().nth(p.selected)) {
                pick(s, emoji);
            }
        });
    if !results.is_empty() {
        search = search.active_descendant(format!("emoji-{}", p.selected));
    }
    let mut grid = col()
        .key("emoji-list")
        .role("listbox")
        .label("Reactions")
        .w_full()
        .max_h(CELL * 6.0)
        .min_h(0.0)
        .shrink()
        .scroll(ScrollSpec { stick_bottom: false });
    if results.is_empty() {
        grid = grid.child(
            el().w_full()
                .h(CELL * 2.0)
                .center()
                .child(text("No matching emoji").font(type_::BODY).color(t.text_secondary)),
        );
    }
    for (r, line) in results.chunks(COLS).enumerate() {
        grid = grid.child(row().children(line.iter().enumerate().map(|(c, &(emoji, name))| {
            let index = r * COLS + c;
            let selected = p.selected == index;
            let tile = el()
                .key(format!("emoji-{index}"))
                .role("option")
                .label(name)
                .help(name)
                .a11y_selected(selected)
                .cursor(Cursor::Pointer)
                .size(CELL, CELL)
                .center()
                .radius(radius::SM)
                .hover(t.control_track)
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut AppState| pick(s, emoji))
                .child(text(emoji).font(TextStyle::new(21.0, 400.0)).color(t.text));
            if selected { tile.fill(t.accent.alpha(0.18)).border(1.0, t.accent) } else { tile }
        })));
    }
    Some(
        col()
            .key("emoji-picker")
            .role("dialog")
            .label("Add reaction")
            .w(CELL * COLS as f32 + 2.0 * PAD)
            .min_h(0.0)
            .padding(PAD)
            .gap(PAD)
            .radius(radius::MD)
            .fill(t.card)
            .border(1.0, t.card_border)
            .shadow(6.0, 20.0, t.scrim())
            .anchored_fit(p.anchor.clone(), Side::Bottom, Align::End, 6.0)
            .modal(true, |s: &mut AppState| s.emoji = None)
            .focus_return(p.anchor.clone())
            .child(search)
            .child(grid),
    )
}
