//! A list of messages as the timeline, thread and popouts show it: a day line where the date
//! changes, a "New" line above the first unread message, and a sender's run of messages
//! within a few minutes drawn under one avatar and name.

use super::timeline::{message_row, sender_name};
use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::Message;
use rune::{El, GrowthSpec, LocalTime, SelectedText, TextSelection, TextStyle, col, edge, el, row, text};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

/// How far apart two messages from one sender can be and still share a header.
const RUN_MS: u64 = 5 * 60_000;

const INSTANT_GROWTH: GrowthSpec = GrowthSpec { spring: rune::GROWTH, edge: edge::NO_MASK };

enum FeedItem {
    Day { day: i64, key: String },
    New,
    Msg { id: String, key: String, grouped: bool },
}

impl FeedItem {
    fn key(&self) -> &str {
        match self {
            Self::Day { key, .. } | Self::Msg { key, .. } => key,
            Self::New => "new-line",
        }
    }
}

/// `messages` in order, with `new_before` the first unread one when the line should show.
pub(crate) fn feed(
    _s: &AppState,
    messages: &[&Message],
    in_thread: bool,
    window: Option<&str>,
    new_before: Option<&str>,
    t: Colors,
) -> El {
    let today = now_ms().map(local_day);
    let names = messages.iter().map(|m| (m.id.clone(), sender_name(m).to_owned())).collect();
    let mut items = Vec::with_capacity(messages.len() + 4);
    let mut prev: Option<(&Message, Option<i64>)> = None;
    let mut last_day = None;
    for &m in messages {
        let day = m.timestamp_ms.map(local_day);
        if let Some(day) = day.filter(|d| last_day != Some(*d)) {
            items.push(FeedItem::Day { day, key: format!("day-{day}") });
            last_day = Some(day);
        }
        let new = new_before == Some(m.id.as_str());
        if new {
            items.push(FeedItem::New);
        }
        let grouped = !new && prev.is_some_and(|(p, pday)| continues(p, pday, m, day));
        items.push(FeedItem::Msg { key: format!("msg-{}", m.id), id: m.id.clone(), grouped });
        prev = Some((m, day));
    }
    let count = items.len();
    let items = Rc::new(items);
    let key_items = Rc::clone(&items);
    let window = window.map(str::to_owned);
    let est = if t.compact() { 40.0 } else { 52.0 };
    col()
        .key(if in_thread { "thread-rows" } else { "feed-rows" })
        .w_full()
        .growth(INSTANT_GROWTH)
        .selection_group(true)
        .selection_copy(transcript(names))
        .virtual_selection_skip_eager(true)
        .virtual_overscan(0.5, 0.25)
        .virtual_rows_key_with(
            count,
            est,
            move |_s: &AppState, i, emit| emit(key_items[i].key()),
            move |s: &AppState, i| match &items[i] {
                FeedItem::Day { day, .. } => day_line(*day, today, t),
                FeedItem::New => new_line(t),
                FeedItem::Msg { id, grouped, .. } => match s.snap.messages.iter().find(|m| m.id == *id) {
                    Some(m) => message_row(s, m, *grouped, in_thread, window.as_deref(), t),
                    None => el().key(format!("msg-{id}")),
                },
            },
        )
}

/// `m` belongs under `prev`'s header: same sender, same day, a few minutes on.
fn continues(prev: &Message, prev_day: Option<i64>, m: &Message, day: Option<i64>) -> bool {
    match (prev.timestamp_ms, m.timestamp_ms, prev_day, day) {
        (Some(a), Some(b), Some(da), Some(db)) => {
            prev.sender == m.sender && b >= a && b - a <= RUN_MS && da == db
        }
        _ => false,
    }
}

fn now_ms() -> Option<u64> {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok())
}

/// Days since 1970-01-01 on this machine's calendar.
fn local_day(ms: u64) -> i64 {
    let ms = i64::try_from(ms).unwrap_or(i64::MAX);
    (ms.div_euclid(1000) + i64::from(LocalTime::at(ms).offset)).div_euclid(86_400)
}

fn day_line(day: i64, today: Option<i64>, t: Colors) -> El {
    let rule = || el().h(1.0).grow(1.0).fill(t.separator);
    row()
        .key(format!("day-{day}"))
        .w_full()
        .py(if t.compact() { 4.0 } else { 8.0 })
        .gap(10.0)
        .items_center()
        .child(rule())
        .child(text(day_label(day, today)).font(t.label()).color(t.text_secondary))
        .child(rule())
}

fn new_line(t: Colors) -> El {
    row()
        .key("new-line")
        .w_full()
        .py(4.0)
        .gap(8.0)
        .items_center()
        .child(el().h(1.0).grow(1.0).fill(t.accent))
        .child(
            text("New")
                .font(TextStyle { size: t.label().size - 1.0, weight: 600.0, ..t.label() })
                .color(t.accent),
        )
}

/// "Today", "Yesterday", or "Monday 14 December", with the year when it isn't this one.
fn day_label(day: i64, today: Option<i64>) -> String {
    const WEEKDAYS: [&str; 7] =
        ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    match today.map(|today| today - day) {
        Some(0) => return "Today".into(),
        Some(1) => return "Yesterday".into(),
        _ => {}
    }
    let date = LocalTime::at_offset(day * 86_400_000, 0);
    let weekday = WEEKDAYS[usize::try_from((day + 3).rem_euclid(7)).unwrap_or(0)];
    let month = MONTHS.get(date.month as usize - 1).copied().unwrap_or_default();
    let this_year = today.map(|d| LocalTime::at_offset(d * 86_400_000, 0).year);
    if this_year == Some(date.year) {
        format!("{weekday} {} {month}", date.day)
    } else {
        format!("{weekday} {} {month} {}", date.day, date.year)
    }
}

/// Copying within one message takes its text. Across messages, each comes as a transcript:
/// the sender's name, a line break, the text, and a blank line before the next, also for a
/// message drawn under an earlier one's header.
fn transcript(names: HashMap<String, String>) -> impl Fn(&TextSelection) -> Option<String> {
    move |sel| {
        let mut parts: Vec<(Option<&str>, Vec<&SelectedText>)> = Vec::new();
        for t in sel.texts().iter().filter(|t| !t.text().is_empty()) {
            let id = t.path().split('/').find_map(|seg| seg.strip_prefix("msg-"));
            match parts.last_mut() {
                Some((last, texts)) if id.is_some() && *last == id => texts.push(t),
                _ => parts.push((id, vec![t])),
            }
        }
        let join = |texts: &[&SelectedText]| texts.iter().map(|t| t.text()).collect::<Vec<_>>().join("\n");
        if parts.len() == 1 {
            return Some(join(&parts[0].1));
        }
        let blocks: Vec<String> = parts
            .iter()
            .map(|(id, texts)| {
                let body: Vec<&SelectedText> = texts
                    .iter()
                    .copied()
                    .filter(|t| !t.key().is_some_and(|k| k.starts_with("sender-") || k.starts_with("read-")))
                    .collect();
                match id.and_then(|id| names.get(id)) {
                    Some(name) => format!("{name}\n{}", join(&body)),
                    None => join(texts),
                }
            })
            .collect();
        Some(blocks.join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    fn msg(sender: &str, minute: u64) -> Message {
        Message {
            sender: sender.into(),
            timestamp_ms: Some(1_800_000_000_000 + minute * 60_000),
            ..Default::default()
        }
    }

    #[test]
    fn a_run_is_one_sender_within_five_minutes() {
        let same = |a: &Message, b: &Message| {
            continues(a, a.timestamp_ms.map(local_day), b, b.timestamp_ms.map(local_day))
        };
        assert!(same(&msg("@a", 0), &msg("@a", 5)));
        assert!(!same(&msg("@a", 0), &msg("@a", 6)));
        assert!(!same(&msg("@a", 0), &msg("@b", 1)));
        assert!(!same(&Message { sender: "@a".into(), ..Default::default() }, &msg("@a", 0)));
    }

    #[test]
    fn days_read_as_today_yesterday_or_a_date() {
        let monday = 20_801;
        assert_eq!(day_label(monday, Some(monday)), "Today");
        assert_eq!(day_label(monday, Some(monday + 1)), "Yesterday");
        assert_eq!(day_label(monday, Some(monday + 3)), "Monday 14 December");
        assert_eq!(day_label(monday, Some(monday + 30)), "Monday 14 December 2026");
    }

    fn y(rt: &Runtime<AppState>, key: &str) -> f32 {
        rect(rt, key).unwrap()[1]
    }

    #[test]
    fn runs_share_a_header_and_days_and_unread_get_a_line() {
        let mut rt = sized_rt(1100.0, 720.0);
        let days =
            rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("day-")));
        assert_eq!(days.count(), 2, "yesterday and today");
        assert!(rt.find("sender-m5").is_some() && rt.find("msg-m5/avatar-@kumbel:matrix.org").is_some());
        for id in ["m6", "m7", "m9"] {
            assert!(rt.find(&format!("sender-{id}")).is_none(), "{id} continues the run above it");
        }
        assert!(rt.find("msg-m6/avatar-@kumbel:matrix.org").is_none());
        assert!(y(&rt, "msg-m7") < y(&rt, "new-line") && y(&rt, "new-line") < y(&rt, "msg-m8"));
        assert!(rt.find("sender-m8").is_some(), "the first unread message opens a header");

        rt.click("room-r-maya");
        rt.frame(1.0 / 60.0);
        assert!(y(&rt, "new-line") < y(&rt, "msg-m4"));
        rt.click("room-r-general");
        rt.frame(1.0 / 60.0);
        assert!(rect(&rt, "new-line").is_none(), "read now");
    }

    #[test]
    fn copying_across_a_run_names_the_sender_of_each_message() {
        let mut rt = sized_rt(1100.0, 720.0);
        let from = text_at(&rt, "Tagged the");
        let to = text_at(&rt, "Popouts and reactions");
        rt.pointer_down(from[0] + 1.0, from[1] + 4.0);
        rt.pointer_move(to[0] + to[2] - 1.0, to[1] + 4.0);
        rt.pointer_up(to[0] + to[2] - 1.0, to[1] + 4.0);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Command('c'), Mods::CMD);
        let copied = rt.take_copy_request().map(|c| c.to_string()).unwrap_or_default();
        assert_eq!(
            copied,
            "Kumbel Nilsen\nTagged the release, notes are up.\n\nKumbel Nilsen\nPopouts and reactions made it in."
        );
    }

    #[test]
    fn a_one_line_messages_bar_stays_clear_of_the_row_below() {
        let mut rt = sized_rt(1100.0, 720.0);
        let row = rect(&rt, "msg-m7").unwrap();
        rt.pointer_move(row[0] + 4.0, row[1] + row[3] / 2.0);
        rt.frame(1.0 / 60.0);
        let bar = rect(&rt, "actions-m7").unwrap();
        assert!(bar[1] + bar[3] <= row[1] + row[3] + 0.5, "{bar:?} in {row:?}");
    }

    #[test]
    fn the_thread_header_has_no_avatar() {
        let rt = rt();
        let pane = rect(&rt, "thread-pane").unwrap();
        let header = rt.elements().into_iter().filter(|e| {
            e.key.as_deref().is_some_and(|k| k.starts_with("avatar-"))
                && e.rect[0] >= pane[0]
                && e.rect[1] < pane[1] + 42.0
        });
        assert_eq!(header.count(), 0);
        assert!(rect(&rt, "new-line").is_some_and(|r| r[0] < pane[0]), "only the room marks unread");
    }

    #[test]
    fn rows_fit_a_small_window() {
        let rt = sized_rt(480.0, 400.0);
        let feed = rect(&rt, "feed-scroll").unwrap();
        for e in rt.elements() {
            if e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("msg-") || k.starts_with("day-") || k == "new-line")
            {
                assert!(e.rect[0] >= feed[0] && e.rect[0] + e.rect[2] <= feed[0] + feed[2], "{:?}", e.key);
            }
        }
    }
}
