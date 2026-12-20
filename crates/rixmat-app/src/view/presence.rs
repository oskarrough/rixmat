//! Presence next to messages: the quiet typing strip above a composer and the tiny
//! avatars of who has read a message.

use super::timeline::text_inset;
use crate::attachments::Draft;
use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::theme::{BASE_TEXT_SIZE, Colors};
use rixmat_sdk::{Message, Person};
use rune::{El, row, text};

/// Avatars shown under a message before a `+N` stands in for the rest.
const MAX_READERS: usize = 3;

fn person_name(person: &Person) -> &str {
    let name = person.name.trim();
    if name.is_empty() { avatar::localpart(&person.user_id) } else { name }
}

/// The slim line above a composer saying who is typing, empty when nobody is. It's always
/// laid out so the feed and composer never shift, and its text lines up with message text.
/// Matrix typing is per room, so a thread's strip stays empty.
pub(crate) fn typing_strip(s: &AppState, draft: Draft<'_>, t: Colors) -> El {
    let room_id = match draft {
        Draft::Room => s.snap.active_room.as_deref(),
        Draft::Thread => None,
        Draft::Popout(key) => {
            s.popout(key).filter(|p| p.target.thread_root().is_none()).map(|p| p.target.room_id())
        }
    };
    let people = room_id.and_then(|id| s.snap.typing.get(id)).map_or(&[][..], Vec::as_slice);
    let key = draft.row();
    let inset = (t.sp(4) + text_inset(t) - t.sp(5)).max(0.0);
    row().key(format!("{key}-typing")).w_full().h(t.label().line_px()).pl(inset).items_center().children(
        typing_label(people).map(|label| {
            text(label).key(format!("{key}-typing-text")).font(t.label()).color(t.text_secondary).truncate()
        }),
    )
}

pub(crate) fn typing_label(people: &[Person]) -> Option<String> {
    match people {
        [] => None,
        [one] => Some(format!("{} is typing…", person_name(one))),
        [one, two] => Some(format!("{} and {} are typing…", person_name(one), person_name(two))),
        _ => Some("Several people are typing…".into()),
    }
}

/// Who has read `m`, right-aligned under it: up to three avatars, then `+N`. A DM reads
/// as "Seen"; hovering lists everyone.
pub(crate) fn read_receipts(s: &AppState, m: &Message, t: Colors) -> Option<El> {
    let dm = s.snap.rooms.iter().any(|r| r.id == m.room_id && r.is_dm);
    let readers: Vec<&Person> =
        m.read_by.iter().filter(|p| p.user_id != s.snap.user_id && p.user_id != m.sender).collect();
    if readers.is_empty() {
        return None;
    }
    let names = readers.iter().map(|p| person_name(p)).collect::<Vec<_>>().join(", ");
    let help = if dm { format!("Seen by {names}") } else { format!("Read by {names}") };
    let scale = f32::from(t.text_size) / f32::from(BASE_TEXT_SIZE);
    let size = if t.compact() { 13.0 } else { 15.0 } * scale;
    let mut line = row()
        .key(format!("receipts-{}", m.id))
        .w_full()
        .justify_end()
        .items_center()
        .gap(3.0)
        .help(help.clone());
    if dm {
        line = line.child(
            text("Seen").key(format!("read-seen-{}", m.id)).font(t.label()).color(t.text_secondary).mr(2.0),
        );
    }
    for person in readers.iter().take(MAX_READERS) {
        let name = person_name(person);
        line = line.child(
            avatar::avatar(s, &person.user_id, name, person.avatar.as_deref(), size, Shape::Person, t)
                .help(help.clone()),
        );
    }
    let extra = readers.len().saturating_sub(MAX_READERS);
    if extra > 0 {
        line = line.child(
            text(format!("+{extra}"))
                .key(format!("read-more-{}", m.id))
                .font(t.label())
                .color(t.text_secondary)
                .help(help),
        );
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rune::{Env, Runtime};

    fn person(id: &str, name: &str) -> Person {
        Person { user_id: id.into(), name: name.into(), avatar: None }
    }

    #[test]
    fn typing_labels_one_two_or_many() {
        assert_eq!(typing_label(&[]), None);
        assert_eq!(typing_label(&[person("@maya:x", "Maya")]).as_deref(), Some("Maya is typing…"));
        assert_eq!(
            typing_label(&[person("@a:x", "Maya"), person("@b:x", "Alex")]).as_deref(),
            Some("Maya and Alex are typing…")
        );
        assert_eq!(
            typing_label(&[person("@a:x", "A"), person("@b:x", "B"), person("@c:x", "C")]).as_deref(),
            Some("Several people are typing…")
        );
    }

    #[test]
    fn typing_strip_is_always_reserved_and_never_covers_the_feed() {
        let mut state = AppState::default();
        state.dispatch(rixmat_sdk::Action::OpenThread(None));
        let mut quiet = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 2.0));
        quiet.frame(0.0);
        let composer = rect(&quiet, "composer-frame").unwrap();
        let feed = rect(&quiet, "feed-scroll").unwrap();
        let strip = rect(&quiet, "composer-typing").unwrap();
        assert!(quiet.find("composer-typing-text").is_none());

        let mut state = AppState::default();
        state.dispatch(rixmat_sdk::Action::OpenThread(None));
        state.snap.typing.insert(
            "r-general".into(),
            vec![person("@maya:matrix.org", "Maya"), person("@alex:matrix.org", "Alex")],
        );
        let mut talking = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 2.0));
        talking.frame(0.0);
        let line = rect(&talking, "composer-typing").unwrap();
        assert_eq!(line, strip, "the strip doesn't move");
        assert!(line[1] >= feed[1] + feed[3] - 0.5, "below the feed, not over it");
        assert!(line[1] + line[3] <= composer[1] + 0.5, "above the composer");
        assert_eq!(rect(&talking, "composer-frame").unwrap()[1], composer[1], "no space jump");
        assert_eq!(rect(&talking, "feed-scroll").unwrap()[3], feed[3]);
        let label = talking.elements().into_iter().find(|e| e.key.as_deref() == Some("composer-typing-text"));
        assert_eq!(label.unwrap().text.as_deref(), Some("Maya and Alex are typing…"));
    }

    #[test]
    fn receipts_show_three_avatars_then_a_count() {
        let mut state = AppState::default();
        state.dispatch(rixmat_sdk::Action::OpenThread(None));
        let readers = vec![
            person("@maya:matrix.org", "Maya"),
            person("@kumbel:matrix.org", "Kumbel"),
            person("@jo:matrix.org", "Jo"),
            person("@sam:matrix.org", "Sam"),
            person("@kim:matrix.org", "Kim"),
        ];
        let msg = state.snap.messages.iter_mut().find(|m| m.id == "m9").unwrap();
        msg.read_by = readers;
        let mut rt = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rect(&rt, "receipts-m9").is_some());
        let avatars = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.path.contains("receipts-m9") && e.key.as_deref().is_some_and(|k| k.starts_with("avatar-"))
            })
            .count();
        assert_eq!(avatars, MAX_READERS);
        let more = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("read-more-m9")).unwrap();
        assert_eq!(more.text.as_deref(), Some("+2"));
        let row = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("receipts-m9")).unwrap();
        let card = rect(&rt, "msg-m9").unwrap();
        assert!(row.rect[0] + row.rect[2] <= card[0] + card[2] + 0.5, "receipts stay inside the row");
    }

    #[test]
    fn a_dm_receipt_reads_seen_and_never_lists_yourself() {
        let mut state = AppState::default();
        state.dispatch(rixmat_sdk::Action::OpenThread(None));
        state.dispatch(rixmat_sdk::Action::SelectRoom("r-maya".into()));
        let after = state.snap.messages.iter().find(|m| m.id == "m4").unwrap().timestamp_ms.unwrap() + 60_000;
        state.snap.messages.push(Message {
            id: "m10".into(),
            room_id: "r-maya".into(),
            sender: "@oskar:matrix.org".into(),
            sender_name: "Oskar".into(),
            body: "see you at 6".into(),
            timestamp_ms: Some(after),
            read_by: vec![person("@maya:matrix.org", "Maya"), person("@oskar:matrix.org", "Oskar")],
            ..Default::default()
        });
        let mut rt = Runtime::new(state, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        let seen = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("read-seen-m10")).unwrap();
        assert_eq!(seen.text.as_deref(), Some("Seen"));
        let avatars: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.path.contains("receipts-m10") && e.key.as_deref().is_some_and(|k| k.starts_with("avatar-"))
            })
            .collect();
        assert_eq!(avatars.len(), 1);
        assert!(avatars[0].key.as_deref().unwrap().contains("@maya"));
    }
}
