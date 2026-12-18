use super::composer::{composer, composer_input};
use super::controls::{Look, button};
use super::feed::feed;
use super::room_header::room_header;
use super::widgets::{error_bar, verification_notice};
use crate::attachments::Draft;
use crate::avatar::{self, Shape};
use crate::gif_picker::Composer;
use crate::mentions::Field;
use crate::state::AppState;
use crate::theme::BASE_TEXT_SIZE;
use crate::{link_preview, media, menus, reactions, reply_edit, theme::Colors};
use rixmat_sdk::Message;
use rune::tok::radius;
use rune::{Align, Color, Cursor, El, KeyEvent, ScrollSpec, TextStyle, Tx, col, el, hairline, row, text};

pub(crate) fn sender_name(m: &Message) -> &str {
    if m.sender_name.is_empty() { avatar::localpart(&m.sender) } else { m.sender_name.as_str() }
}

/// One message: the sender's avatar in the gutter, name and time, body (or an image),
/// reactions, thread link, and the raw event when the debug inspector has it open. A
/// `grouped` message continues the one above: no avatar or name, its time in the gutter on hover.
pub(crate) fn message_row(
    s: &AppState,
    m: &Message,
    grouped: bool,
    in_thread: bool,
    window: Option<&str>,
    t: Colors,
) -> El {
    let debug = s.debug_inspector;
    let inspected = debug && s.inspected.as_deref() == Some(m.id.as_str());
    let sender_name = sender_name(m);
    let pinned = s.snap.is_pinned(&m.room_id, &m.id);
    let profile = crate::profile::Card::sender(m, in_thread, window);
    let mut header = row()
        .w_full()
        // Leave the name and time clear even while the bar floats over this row.
        .pr(if !m.acknowledged() {
            0.0
        } else if in_thread {
            152.0
        } else {
            204.0
        })
        .gap(8.0)
        .center_y()
        .child(
            profile.clone().trigger(
                text(sender_name.to_owned())
                    .selectable(true)
                    .selection_color(t.accent.alpha(0.3))
                    .font(TextStyle { weight: 650.0, ..t.body() })
                    .color(t.text)
                    .shrink()
                    .truncate()
                    .help(m.sender.clone()),
            ),
        );
    if m.sender_ambiguous {
        header =
            header.child(text(m.sender.clone()).font(t.label()).color(t.text_secondary).shrink().truncate());
    }
    header = header
        .child(
            text(media::clock(m))
                .font(TextStyle { size: t.label().size - 1.0, ..t.label() })
                .color(t.text_secondary),
        )
        .children((pinned && !grouped).then(|| super::pins::glyph(m, t)))
        .children(send_status(m, t));
    let menu = menus::MessageMenu::new(m, in_thread, window, reactions::add_key(m, in_thread));
    let scale = f32::from(t.text_size) / f32::from(BASE_TEXT_SIZE);
    let width = if t.compact() { 22.0 } else { 28.0 } * scale;
    let (top, bottom) =
        (if grouped { t.message_py() / 2.0 } else { t.feed_gap() / 2.0 }, t.message_py() / 2.0);
    let line = t.body().line_px() + 2.0;
    let gutter = if grouped {
        let time = TextStyle { size: t.label().size - 2.0, ..t.label() };
        text(media::clock(m))
            .font(time)
            .color(t.text_secondary)
            .group_opacity(0.0, 1.0)
            .pin(Some(6.0), Some(top + (line - time.line_px()) / 2.0), None, None)
            .w(width)
            .align(Align::Center)
    } else {
        let face =
            avatar::avatar(s, &m.sender, sender_name, m.sender_avatar.as_deref(), width, Shape::Person, t);
        profile.clickable(face).pin(Some(6.0), Some(top), None, None)
    };
    let mut card = col()
        .key(format!("msg-{}", m.id))
        .w_full()
        .gap(t.message_gap() / 2.0)
        .pt(top)
        .pb(bottom)
        .pl(6.0 + width + if t.compact() { 8.0 } else { 10.0 })
        .pr(6.0)
        .radius(radius::SM)
        .hover_fill(t.step(0.8))
        .hover_group()
        .child(gutter)
        .children((!grouped).then_some(header))
        .child(reply_edit::content(
            s,
            m,
            &reply_edit::surface(m, in_thread, window),
            menu.text(media::body(s, m, t)),
            t,
        ))
        .children(link_preview::card(s, m, window, t));
    if grouped {
        if pinned {
            card = card.child(super::pins::glyph(m, t).group_opacity(1.0, 0.0).pin(
                Some(6.0 + (width - t.label().size) / 2.0),
                Some(top + (line - t.label().size) / 2.0),
                None,
                None,
            ));
        }
        card = card.children(send_status(m, t));
    }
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

    if m.highlighted && !inspected {
        card = card.fill(t.accent.alpha(0.08)).child(
            el().key(format!("mention-edge-{}", m.id)).w(2.0).radius(1.0).fill(t.accent).pin(
                Some(0.0),
                Some(2.0),
                None,
                Some(2.0),
            ),
        );
    }

    // Until the server acknowledges it, there is no event to react to or reply under.
    if !m.acknowledged() {
        return card;
    }
    // The bar straddles the row's top edge, as Slack's does, so it covers no text.
    let bar_top = -reactions::BAR_H / 2.0 + 2.0;
    card = reactions::attach(card, s, m, in_thread, window, bar_top, t);
    if let Some(receipts) = super::presence::read_receipts(s, m, t) {
        card = card.child(receipts);
    }

    if inspected {
        let raw = m.raw_json.clone().unwrap_or_else(|| "No raw event for this message yet.".into());
        card = card.child(
            el().key(format!("raw-{}", m.id))
                .w_full()
                .padding(10.0)
                .radius(radius::SM)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .child(text(raw).font(t.label().mono()).color(t.text).wrap().w_full().selectable(true)),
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
    let mut status = text(label).font(t.label()).color(color).key(format!("status-{}", m.id));
    if let Some(why) = &m.failed {
        status = status.help(why.clone());
    }
    Some(status)
}

pub(super) fn timeline_pane(s: &AppState, compact: bool, lines: usize, t: Colors) -> El {
    let title = s.snap.active_room_info().map(|r| r.name.clone()).unwrap_or_else(|| "No room".into());

    let new_line = s.snap.first_unread.as_deref().filter(|id| s.new_line_seen.as_deref() != Some(id));
    let feed = feed(s, &s.snap.timeline_messages(), false, None, new_line, t)
        .px(t.feed_pad() - 6.0)
        .py(t.feed_pad() - 4.0);

    let input =
        composer_input(&s.draft, "draft-input", "Message", format!("Message {title}  ·  /gif to search"), t)
            .on_edit(|s: &mut AppState| &mut s.draft)
            .on_input_change(|s: &mut AppState, tx: &mut Tx| {
                s.gif_draft_changed(Composer::Main);
                s.mention_draft_changed(Field::Main);
                let room = s.snap.active_room.clone();
                s.typing_changed(room, !s.draft.text.trim().is_empty(), tx);
            })
            .on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.gif_key(Composer::Main, ev, tx))
            .chain_on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                s.mention_key(Field::Main, ev, tx)
            })
            .chain_on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                let surface = s.snap.active_room.as_deref().map(reply_edit::room_surface).unwrap_or_default();
                s.composer_key(&surface, ev, tx)
            })
            .chain_on_input_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.escape(ev, tx))
            .on_submit(|s: &mut AppState, _| s.send_main());
    let send = button("send-main", "Send", Look::Primary, t).on_press(|s: &mut AppState| s.send_main());
    let composer = composer(s, Draft::Room, input, lines, send, t);
    let surface = s.snap.active_room.as_deref().map(reply_edit::room_surface).unwrap_or_default();

    let mut pane = col()
        .key("timeline-pane")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .child(room_header(s, title, compact, t))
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
        pane = pane
            .child(text(label).key("perf-strip").font(t.label()).color(t.text_secondary).truncate().px(12.0));
    }
    for bar in [error_bar(s, t), verification_notice(s, t)].into_iter().flatten() {
        pane = pane.child(bar).child(hairline(t.card_border));
    }

    pane.child(
        col()
            .key("feed-wrap")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                col()
                    .key("feed-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec { stick_bottom: true })
                    .child(feed),
            )
            .children(super::presence::typing_line(s, s.snap.active_room.as_deref(), t)),
    )
    .child(hairline(t.card_border))
    .children(reply_edit::strip(s, &surface, "composer", t))
    .children(Draft::Room.hint(s, t))
    .child(composer)
}

#[cfg(test)]
mod tests {
    use crate::menus;
    use crate::state::AppState;
    use crate::test_support::*;
    use crate::view::view;
    use rixmat_sdk::Message;
    use rune::{Env, Key, Mods, Runtime};

    #[test]
    fn create_invite_react_and_inspect() {
        let mut rt = rt();
        rt.click("new-toggle");
        rt.click("new-room");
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

        open_settings(&mut rt);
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
    fn a_mention_of_you_marks_its_row_and_shows_a_name_not_a_link() {
        let rt = rt();
        assert!(rt.find("mention-edge-m8").is_some() && rt.find("mention-edge-m9").is_none());
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(texts.iter().any(|t| t.starts_with("Trying it") && t.contains("@Oskar")), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("matrix.to")), "{texts:?}");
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
}
