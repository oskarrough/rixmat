//! Message actions live in the header on hover or keyboard focus. Only existing
//! reactions and conversations take up any space below the body.

mod emoji;
mod picker;

pub use picker::{Picker, popover};

use crate::{AppState, popout, theme::Colors};
use emoji::EMOJI;
use rixmat_sdk::{Action, Message, Reaction};
use rune::tok::{radius, type_};
use rune::{Cursor, El, HasPopup, Icon, TextStyle, Tx, el, icon, row, text};
use rune_kit::glyphs;

static ADD: Icon = Icon {
    name: "add-reaction",
    view: 20.0,
    body: r#"<path d="M10 2a8 8 0 1 0 8 8M6 12q4 5 8 0M7 8v.5M13 8v.5M16 1v6M13 4h6" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
static THREAD: Icon = Icon {
    name: "reply-in-thread",
    view: 20.0,
    body: r#"<path d="M3 17V5q0-2 2-2h10q2 0 2 2v7q0 2-2 2H7zM7 7h6M7 10h4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn button(key: String, label: &str, t: Colors) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, t.accent)
        .cursor(Cursor::Pointer)
        .size(27.0, 26.0)
        .center()
        .radius(radius::SM)
        .hover(t.control_track)
        .press(t.press)
}

fn add_button(m: &Message, window: Option<&str>, key: String, open: bool, t: Colors) -> El {
    let id = m.id.clone();
    let window = window.map(str::to_owned);
    button(key.clone(), "Add reaction", t)
        .help("Add reaction")
        .has_popup(HasPopup::Dialog)
        .expanded(open)
        .on_press(move |s: &mut AppState| {
            s.emoji = Some(Picker::new(&id, window.as_deref(), &key));
        })
}

fn chip(m: &Message, r: &Reaction, t: Colors) -> El {
    let (id, key) = (m.id.clone(), r.key.clone());
    let label = format!("{} · {}", key, r.count);
    let fg = if r.by_me { t.accent } else { t.text_secondary };
    button(format!("react-{id}-{key}"), &label, t)
        .a11y_selected(r.by_me)
        .help(if r.by_me { "Remove your reaction" } else { "Add your reaction" })
        .h(24.0)
        .w_fit()
        .px(8.0)
        .gap(5.0)
        .radius(12.0)
        .fill(if r.by_me { t.accent.alpha(0.13) } else { t.control_track })
        .border(1.0, if r.by_me { t.accent } else { t.card_border })
        .hover_border(t.accent)
        .on_press(move |s: &mut AppState| s.react(id.clone(), &key))
        .child(text(r.key.clone()).font(TextStyle::new(14.0, 400.0)).color(t.text).max_w(80.0).truncate())
        .child(text(r.count.to_string()).font(type_::LABEL).color(fg))
}

fn thread_button(m: &Message, popout: bool, replies: usize, t: Colors) -> El {
    let id = m.id.clone();
    let room_id = m.room_id.clone();
    let btn = if replies == 0 {
        button(format!("open-thread-{id}"), "Reply in thread", t)
            .help("Reply in thread")
            .child(icon(&THREAD, 17.0).color(t.text_secondary))
    } else {
        let label = if replies == 1 { "1 reply".to_owned() } else { format!("{replies} replies") };
        button(format!("replies-{id}"), &label, t)
            .h(24.0)
            .w_fit()
            .gap(4.0)
            .px(4.0)
            .child(icon(&THREAD, 15.0).color(t.accent))
            .child(text(label).font(type_::LABEL).color(t.accent))
    };
    btn.on_press(move |s: &mut AppState, tx: &mut Tx| reply_in_thread(s, &room_id, &id, popout, tx))
}

pub fn reply_in_thread(s: &mut AppState, room_id: &str, id: &str, popout: bool, tx: &mut Tx) {
    if popout {
        s.pop_out(popout::Target::Thread { room_id: room_id.to_owned(), root: id.to_owned() }, tx);
    } else {
        s.dispatch(Action::OpenThread(Some(id.to_owned())));
        tx.focus("thread-input", false);
    }
}

/// The bar's add-reaction button, which a picker opened from elsewhere anchors to.
/// The thread panel's copy of a thread root needs a key of its own.
pub fn add_key(m: &Message, in_thread: bool) -> String {
    if in_thread { format!("add-reaction-thread-{}", m.id) } else { format!("add-reaction-{}", m.id) }
}

pub fn attach(card: El, s: &AppState, m: &Message, in_thread: bool, window: Option<&str>, t: Colors) -> El {
    let threads = !in_thread;
    // Distinct anchors for the two copies of a thread root in the main window.
    let suffix = if in_thread { format!("thread-{}", m.id) } else { m.id.clone() };
    let open = |key: &str| s.emoji.as_ref().is_some_and(|p| p.anchored_to(window, key));
    let add = add_key(m, in_thread);
    let pinned = open(&add);
    let mut bar = row()
        .key(format!("actions-{suffix}"))
        .role("toolbar")
        .label("Message actions")
        .focus_group()
        .keeps_text_selection()
        .pin(None, Some(2.0), Some(4.0), None)
        .group_opacity(if pinned { 1.0 } else { 0.0 }, 1.0)
        .padding(2.0)
        .items_center()
        .fill(t.card)
        .radius(radius::MD)
        .border(1.0, t.card_border)
        .shadow(2.0, 6.0, t.scrim());
    let width = if in_thread { 24.0 } else { 27.0 };
    for &(emoji, name) in &EMOJI[..3] {
        let id = m.id.clone();
        let label = format!("React with {name}");
        bar = bar.child(
            button(format!("quick-{suffix}-{emoji}"), &label, t)
                .w(width)
                .help(label)
                .a11y_selected(m.reactions.iter().any(|r| r.key == emoji && r.by_me))
                .on_press(move |s: &mut AppState| s.react(id.clone(), emoji))
                .child(text(emoji).font(TextStyle::new(16.0, 400.0)).color(t.text)),
        );
    }
    if !in_thread {
        bar = bar.child(el().w(1.0).h(16.0).mx(3.0).fill(t.separator));
    }
    bar = bar.child(
        add_button(m, window, add, pinned, t).w(width).child(icon(&ADD, 17.0).color(t.text_secondary)),
    );
    if threads {
        bar = bar.child(thread_button(m, window.is_some(), 0, t));
    }
    let card = card.hover_group().child(bar);
    let replies = if threads { s.snap.thread_reply_count(&m.id) } else { 0 };
    if m.reactions.is_empty() && replies == 0 {
        return card;
    }
    let mut line = row().w_full().items_center().gap(4.0).flex_wrap();
    if !m.reactions.is_empty() {
        let more = format!("more-reactions-{suffix}");
        line = line.children(m.reactions.iter().map(|r| chip(m, r, t))).child(
            add_button(m, window, more.clone(), open(&more), t)
                .size(26.0, 24.0)
                .radius(12.0)
                .fill(t.control_track)
                .child(icon(&glyphs::PLUS, 14.0).color(t.text_secondary)),
        );
    }
    if replies > 0 {
        line = line.child(thread_button(m, window.is_some(), replies, t));
    }
    card.child(line)
}
