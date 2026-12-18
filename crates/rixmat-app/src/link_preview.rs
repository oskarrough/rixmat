//! A card under a message for its first web link, from the homeserver's preview; YouTube
//! links get a 16:9 thumbnail. Asking the homeserver tells it the link, so encrypted rooms
//! only get cards when the user says so.

use crate::state::AppState;
use crate::theme::{BASE_TEXT_SIZE, Colors};
use rixmat_sdk::{LinkPreview, Message, MessageKind, Preview};
use rune::tok::radius;
use rune::{Cursor, El, Icon, SurfaceFit, TextStyle, Tx, col, el, icon, row, text};
use rune_kit::glyphs;
use std::collections::HashSet;

pub(crate) static PLAY: Icon =
    Icon { name: "link-play", view: 20.0, body: r#"<path d="M7 4.5v11l9-5.5z" fill="currentColor"/>"# };

pub(crate) struct Links {
    pub(crate) on: bool,
    pub(crate) in_encrypted: bool,
    /// Messages whose card the user closed this session.
    pub(crate) hidden: HashSet<String>,
}

impl Default for Links {
    fn default() -> Self {
        Self { on: true, in_encrypted: false, hidden: HashSet::new() }
    }
}

impl AppState {
    pub(crate) fn toggle_link_previews(&mut self) {
        self.links.on = !self.links.on;
        self.save_prefs();
    }

    pub(crate) fn toggle_encrypted_previews(&mut self) {
        self.links.in_encrypted = !self.links.in_encrypted;
        self.save_prefs();
    }

    fn previews_allowed(&self, room_id: &str) -> bool {
        // A room we know nothing about counts as encrypted.
        let encrypted = self.snap.rooms.iter().find(|r| r.id == room_id).is_none_or(|r| r.encrypted);
        self.links.on && (!encrypted || self.links.in_encrypted)
    }
}

/// The card for `m`'s first previewable link, once the homeserver has described it.
pub(crate) fn card(s: &AppState, m: &Message, window: Option<&str>, t: Colors) -> Option<El> {
    if !matches!(m.kind, MessageKind::Text | MessageKind::Notice)
        || s.links.hidden.contains(&m.id)
        || !s.previews_allowed(&m.room_id)
    {
        return None;
    }
    let url = first_link(&m.body)?;
    let url = url.as_str();
    let Preview::Ready(preview) = s.backend.link_preview(url) else {
        return None;
    };
    let key = format!("link-{}{}", window.map(|w| format!("{w}-")).unwrap_or_default(), m.id);
    let scale = f32::from(t.text_size) / f32::from(BASE_TEXT_SIZE);
    let (content, width) = if is_youtube(url) {
        (video(s, &preview, scale, t), 360.0)
    } else {
        (article(s, &preview, scale, t), 440.0)
    };
    let id = m.id.clone();
    let close = row()
        .key(format!("{key}-hide"))
        .role("button")
        .label("Hide preview")
        .cursor(Cursor::Pointer)
        .w(20.0 * scale)
        .h(20.0 * scale)
        .center()
        .radius(radius::SM)
        .fill(t.card)
        .hover_fill(t.hover)
        .group_opacity(0.0, 1.0)
        .pin(None, Some(6.0), Some(6.0), None)
        .child(icon(&glyphs::CLOSE, 12.0 * scale).color(t.text_secondary))
        .on_press(move |s: &mut AppState| {
            s.links.hidden.insert(id.clone());
        });
    let url = url.to_owned();
    Some(
        content
            .key(key)
            .role("link")
            .label(preview.title.clone().unwrap_or_default())
            .help(url.clone())
            .cursor(Cursor::Pointer)
            .w_full()
            .max_w(width * scale)
            .mt(2.0)
            .radius(radius::MD)
            .fill(t.card)
            .border(1.0, t.card_border)
            .hover_fill(t.hover)
            .hover_group()
            .on_press(move |_: &mut AppState, tx: &mut Tx| {
                let _ = tx.open_url(&url);
            })
            .child(close),
    )
}

/// Site, title and description beside a small square picture.
fn article(s: &AppState, p: &LinkPreview, scale: f32, t: Colors) -> El {
    let thumb = 64.0 * scale;
    let pad = if t.compact() { 8.0 } else { 10.0 };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .pr(18.0 * scale)
        .children(p.site_name.clone().map(|site| small(site, t).truncate()))
        .children(p.title.clone().map(|title| heading(title, t)))
        .children(p.description.clone().map(|d| small(d, t).wrap().max_lines(2)));
    row()
        .padding(pad)
        .gap(pad + 2.0)
        .children(p.image.as_deref().and_then(|mxc| picture(s, mxc, t)).map(|pic| pic.w(thumb).h(thumb)))
        .child(words)
}

/// A wide thumbnail with a play mark, the title, and who posted it.
fn video(s: &AppState, p: &LinkPreview, scale: f32, t: Colors) -> El {
    let pad = if t.compact() { 8.0 } else { 10.0 };
    let play = row()
        .w(44.0 * scale)
        .h(44.0 * scale)
        .center()
        .radius(22.0 * scale)
        .fill(t.accent)
        .child(icon(&PLAY, 24.0 * scale).color(t.on_accent));
    let frame = p
        .image
        .as_deref()
        .and_then(|mxc| picture(s, mxc, t))
        .unwrap_or_else(|| el().fill(t.control_off))
        .w_full()
        .aspect_ratio(16.0 / 9.0)
        .center()
        .child(play);
    // Tuwunel passes YouTube's oEmbed author as the description; a real description runs longer.
    let channel = p.author.as_ref().or(p.description.as_ref().filter(|d| d.chars().count() <= 60));
    let byline = match channel {
        Some(author) => format!("{author} · YouTube"),
        None => "YouTube".to_owned(),
    };
    col().gap(6.0).pb(pad).child(frame).child(
        col()
            .w_full()
            .px(pad)
            .gap(2.0)
            .children(p.title.clone().map(|title| heading(title, t)))
            .child(small(byline, t).truncate()),
    )
}

/// The preview's picture once it's downloaded and decoded; a quiet box while it comes.
fn picture(s: &AppState, mxc: &str, t: Colors) -> Option<El> {
    let frame = el().radius(radius::SM).fill(t.control_off);
    match s.images.get(s.backend.as_ref(), mxc) {
        Ok(Some(image)) if image.error().is_none() => {
            Some(frame.pixels_fit(image.pixels(), SurfaceFit::Fill))
        }
        Ok(_) => Some(frame),
        Err(_) => None,
    }
}

fn heading(title: String, t: Colors) -> El {
    text(title).font(TextStyle { weight: 600.0, ..t.body() }).color(t.text).w_full().wrap().max_lines(2)
}

fn small(s: String, t: Colors) -> El {
    text(s).font(t.label()).color(t.text_secondary).w_full()
}

/// The first web link in a Markdown body that isn't code or a matrix.to link.
pub(crate) fn first_link(body: &str) -> Option<String> {
    let mut fenced = false;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        // Odd pieces between backticks are inline code.
        for part in line.split('`').step_by(2) {
            let part = without_link_labels(part);
            let mut rest = part.as_str();
            while let Some(at) = rest.find("https://") {
                let tail = &rest[at..];
                let end =
                    tail.find(|c: char| c.is_whitespace() || "()<>[]\"'".contains(c)).unwrap_or(tail.len());
                let url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
                if crate::media::is_safe_link(url) && host(url) != "matrix.to" {
                    return Some(url.to_owned());
                }
                rest = &tail[end..];
            }
        }
    }
    None
}

/// `part` without the text of its Markdown links, which can be a mention's display name.
fn without_link_labels(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    let mut chars = part.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                out.extend(chars.next().map(|(_, n)| n));
            }
            '[' => {
                let mut depth = 1;
                let mut end = None;
                let mut it = part[i + 1..].char_indices();
                while let Some((j, d)) = it.next() {
                    match d {
                        '\\' => {
                            it.next();
                        }
                        '[' => depth += 1,
                        ']' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(i + 1 + j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                match end.filter(|&e| part[e + 1..].starts_with('(')) {
                    Some(e) => {
                        while chars.peek().is_some_and(|&(k, _)| k <= e) {
                            chars.next();
                        }
                    }
                    None => out.push(c),
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('@').map_or(host, |(_, h)| h)
}

fn is_youtube(url: &str) -> bool {
    let host = host(url).to_ascii_lowercase();
    let host = host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).unwrap_or(&host);
    let path = url.split_once("://").and_then(|(_, r)| r.find('/').map(|i| &r[i..])).unwrap_or("");
    match host {
        "youtube.com" => path.starts_with("/watch?") || path.starts_with("/shorts/"),
        "music.youtube.com" => path.starts_with("/watch?"),
        "youtu.be" => path.len() > 1,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rixmat_sdk::{FAKE_ARTICLE_LINK, FAKE_VIDEO_LINK};

    #[test]
    fn finds_the_first_web_link_outside_code() {
        assert_eq!(
            first_link("see [the spec](https://spec.matrix.org).").as_deref(),
            Some("https://spec.matrix.org")
        );
        assert_eq!(first_link("a https://a.org/x, then https://b.org").as_deref(), Some("https://a.org/x"));
        assert_eq!(first_link("`https://code.org` and <https://b.org/>").as_deref(), Some("https://b.org/"));
        assert_eq!(
            first_link("```\nhttps://fenced.org\n```\nhttps://after.org").as_deref(),
            Some("https://after.org")
        );
        assert_eq!(
            first_link("https://matrix.to/#/@a:b.org then https://c.org").as_deref(),
            Some("https://c.org")
        );
        assert_eq!(first_link("http://plain.org and javascript:x").as_deref(), None);
        let mention = rixmat_sdk::mentions::link("@Bo (https://x.org) [b]", "@bob:x.org");
        assert_eq!(first_link(&format!("{mention} look")).as_deref(), None, "a mention is no preview");
        assert_eq!(first_link(&format!("{mention} see https://y.org")).as_deref(), Some("https://y.org"));
    }

    #[test]
    fn knows_youtube_links() {
        for url in [
            "https://www.youtube.com/watch?v=abc",
            "https://youtu.be/abc",
            "https://youtube.com/shorts/abc",
            "https://music.youtube.com/watch?v=abc",
            "https://m.youtube.com/watch?v=abc",
        ] {
            assert!(is_youtube(url), "{url}");
        }
        for url in ["https://www.youtube.com/", "https://youtube.com.evil.org/watch?v=a", "https://youtu.be/"]
        {
            assert!(!is_youtube(url), "{url}");
        }
    }

    fn scratch() -> Runtime<AppState> {
        let mut rt = sized_rt(1100.0, 720.0);
        rt.click("room-r-notes");
        rt.frame(1.0 / 60.0);
        rt
    }

    #[test]
    fn links_get_cards_that_open_and_hide() {
        let mut rt = scratch();
        assert!(rt.find("link-n1").is_some() && rt.find("link-n2").is_some());
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(texts.iter().any(|t| t == "Rixmat Dev Diaries · YouTube"), "{texts:?}");
        assert!(rt.state.images_decoded("mxc://fake/ship-it"), "the thumbnail loads through Images");

        rt.click("link-n2");
        assert_eq!(rt.take_url_requests(), [FAKE_ARTICLE_LINK]);
        rt.click("link-n1");
        assert_eq!(rt.take_url_requests(), [FAKE_VIDEO_LINK]);

        rt.click("link-n1-hide");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("link-n1").is_none() && rt.find("link-n2").is_some());
        assert!(rt.take_url_requests().is_empty(), "hiding doesn't open the link");
        sign_out(&mut rt);
        assert!(rt.state.links.hidden.is_empty());
    }

    fn advanced(rt: &mut Runtime<AppState>, switch: &str) {
        open_settings(rt);
        rt.click("settings-advanced");
        rt.click(switch);
        rt.click("settings-close");
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn encrypted_rooms_wait_for_permission() {
        let mut rt = sized_rt(1100.0, 720.0);
        rt.click("draft-input");
        rt.paste(FAKE_ARTICLE_LINK);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter, Mods::NONE);
        let id = format!("link-{}", rt.state.snap.messages.last().unwrap().id);
        assert!(rt.find(&id).is_none(), "#general is encrypted");
        advanced(&mut rt, "link-previews-encrypted");
        assert!(rt.find(&id).is_some());
        advanced(&mut rt, "link-previews");
        assert!(rt.find(&id).is_none(), "all off");
        rt.click("room-r-notes");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("link-n1").is_none());
    }

    #[test]
    fn cards_fit_a_small_window_and_follow_text_size() {
        let mut rt = sized_rt(480.0, 480.0);
        rt.click("nav-toggle");
        rt.click("room-r-notes");
        rt.frame(1.0 / 60.0);
        let feed = rect(&rt, "feed-scroll").unwrap();
        let card = rect(&rt, "link-n2").unwrap();
        assert!(card[0] >= feed[0] && card[0] + card[2] <= feed[0] + feed[2], "{card:?} in {feed:?}");
        let small = rect(&rt, "link-n1").unwrap();
        rt.click("nav-toggle");
        open_settings(&mut rt);
        rt.click("settings-appearance");
        rt.click("text-size-16");
        rt.click("settings-close");
        rt.click("room-r-notes");
        rt.frame(1.0 / 60.0);
        let big = rect(&rt, "link-n1").unwrap();
        assert!(big[3] > small[3], "{big:?} vs {small:?}");
    }

    #[test]
    fn the_switches_are_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let mut rt = Runtime::new(
            AppState::default().with_prefs(path.clone()),
            view,
            (1100.0, 720.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.state.links.on && !rt.state.links.in_encrypted);
        advanced(&mut rt, "link-previews-encrypted");
        let again = AppState::default().with_prefs(path.clone());
        assert!(again.links.on && again.links.in_encrypted);
        advanced(&mut rt, "link-previews");
        assert!(!AppState::default().with_prefs(path).links.on);
    }
}
