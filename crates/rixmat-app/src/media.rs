//! What a message shows: Markdown text with safe links, inline images and
//! animated GIFs decoded off the UI thread, and its time on the local clock.

use crate::state::AppState;
use crate::theme::Colors;
use rixmat_sdk::{Backend, Media, Message, MessageKind, RoomAddress, mentions};
use rune::tok::radius;
use rune::{Color, El, Image, ImageCache, LocalTime, PillStyle, TextStyle, Waker, col, el, text};
use rune_kit::{Kit, Markdown, MarkdownStyle, PaletteSeed};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The largest an inline image draws, in points.
const MAX_W: f32 = 360.0;
const MAX_H: f32 = 260.0;
/// The box a loading image without known dimensions holds.
const PLACEHOLDER: (f32, f32) = (240.0, 135.0);

/// Device pixels an avatar decodes to: the profile card's 56 pt at 2× with room to spare,
/// and small enough that Rune keeps it on its lazy-mipmap path.
const AVATAR_PX: f32 = 192.0;

/// Decoded pixels kept for images not drawn lately; past this the least recently drawn go.
const DECODED_BUDGET: usize = 96 * 1024 * 1024;
/// An image asked for within this long counts as on screen and is never evicted.
const IN_USE: Duration = Duration::from_secs(5);

/// Decoded images by mxc URL (avatars under `avatar:`), so a frame doesn't rehash bytes it
/// already decoded, with the least recently drawn dropped once they pass `DECODED_BUDGET`.
pub struct Images {
    cache: ImageCache,
    decoded: RefCell<HashMap<String, (Image, Cell<Instant>)>>,
}

impl Default for Images {
    fn default() -> Self {
        Self::new(Arc::new(|| {}))
    }
}

impl Images {
    /// `waker` should be the app's, so a finished decode repaints.
    pub fn new(waker: Waker) -> Self {
        Self { cache: ImageCache::new(waker), decoded: RefCell::default() }
    }

    pub fn clear(&self) {
        self.decoded.borrow_mut().clear();
    }

    /// Starts decoding `bytes` off the UI thread; the image fills in when done.
    pub fn decode(&self, bytes: impl Into<Arc<[u8]>>) -> Image {
        self.cache.load(bytes)
    }

    /// The decoded image for `mxc_url`, starting the download or decode it still needs.
    pub(crate) fn get(&self, backend: &dyn Backend, mxc_url: &str) -> Result<Option<Image>, String> {
        self.get_as(backend, mxc_url, mxc_url, |bytes| self.cache.load(bytes))
    }

    /// `mxc_url` decoded to at most `AVATAR_PX` square. A full-size photo shown small blanks
    /// for a frame on the GPU when Rune swaps in its mipmaps, and holds megabytes for nothing.
    pub(crate) fn avatar(&self, backend: &dyn Backend, mxc_url: &str) -> Result<Option<Image>, String> {
        let key = format!("avatar:{mxc_url}");
        self.get_as(backend, mxc_url, &key, |bytes| self.cache.load_scaled(bytes, AVATAR_PX, 1.0))
    }

    fn get_as(
        &self,
        backend: &dyn Backend,
        mxc_url: &str,
        key: &str,
        load: impl FnOnce(Arc<[u8]>) -> Image,
    ) -> Result<Option<Image>, String> {
        let now = Instant::now();
        if let Some((image, used)) = self.decoded.borrow().get(key) {
            used.set(now);
            return Ok(Some(image.clone()));
        }
        match backend.media(mxc_url) {
            Media::Loading => Ok(None),
            Media::Failed(e) => Err(e),
            Media::Ready(bytes) => {
                let image = load(bytes);
                self.evict(now, DECODED_BUDGET);
                self.decoded.borrow_mut().insert(key.to_owned(), (image.clone(), Cell::new(now)));
                Ok(Some(image))
            }
        }
    }

    /// Drops the least recently drawn images until the rest fit `budget`, sparing any drawn
    /// within `IN_USE`.
    fn evict(&self, now: Instant, budget: usize) {
        let mut decoded = self.decoded.borrow_mut();
        let mut held: usize = decoded.values().map(|(image, _)| image.decoded_bytes()).sum();
        if held <= budget {
            return;
        }
        let mut idle: Vec<(Instant, String, usize)> = decoded
            .iter()
            .filter(|(_, (_, used))| now.duration_since(used.get()) > IN_USE)
            .map(|(key, (image, used))| (used.get(), key.clone(), image.decoded_bytes()))
            .collect();
        idle.sort_unstable();
        for (_, key, bytes) in idle {
            if held <= budget {
                break;
            }
            decoded.remove(&key);
            held -= bytes;
        }
    }
}

impl AppState {
    #[cfg(test)]
    pub fn images_decoded(&self, mxc_url: &str) -> bool {
        self.images.decoded.borrow().contains_key(mxc_url)
    }
}

/// A message's content: Markdown for text, the picture itself for images.
pub fn body(s: &AppState, m: &Message, t: Colors) -> El {
    match &m.kind {
        MessageKind::Image { mxc_url, width, height, .. } => {
            inline_image(s, m, mxc_url, (*width, *height), t)
        }
        MessageKind::File { mxc_url, filename, size } => {
            crate::attachments::file_row(s, m, mxc_url, filename, *size, t)
        }
        MessageKind::Video { clip, .. } | MessageKind::Audio(clip) => crate::playback::card(s, m, clip, t),
        MessageKind::Emote => emote(m, t),
        _ => markdown(&m.body, &s.snap.user_id, t),
    }
}

/// `/me waves` as received: "* Name waves", muted and slanted.
fn emote(m: &Message, t: Colors) -> El {
    let action = mentions::outgoing(&m.body).body;
    text(format!("* {} {action}", crate::view::timeline::sender_name(m)))
        .key(format!("emote-{}", m.id))
        .selectable(true)
        .selection_color(t.accent.alpha(0.3))
        .font(TextStyle { line_height: t.body().line_px() + 2.0, ..t.body().italic() })
        .color(t.text_secondary)
}

fn inline_image(
    s: &AppState,
    m: &Message,
    mxc_url: &str,
    declared: (Option<u32>, Option<u32>),
    t: Colors,
) -> El {
    let image = s.images.get(s.backend.as_ref(), mxc_url);
    let decoded = image.as_ref().ok().and_then(Option::as_ref);
    let (w, h) = dimensions(decoded, declared).map_or(PLACEHOLDER, fit);
    let id = m.id.clone();
    let frame = el()
        .key(format!("img-{}", m.id))
        .role("button")
        .focusable(true)
        .press_on_return()
        .cursor(rune::Cursor::Pointer)
        .on_press(move |s: &mut AppState, tx: &mut rune::Tx| {
            tx.instant();
            s.open_image(tx.window_key(), &id);
        })
        .label(m.body.clone())
        .w(w)
        .h(h)
        .radius(radius::MD)
        .fill(t.control_off)
        .border(1.0, t.card_border);
    // The pixels fill in, and GIFs animate, as the decoder delivers frames;
    // the alt text shows until then and whenever the image can't load.
    let picture = match (decoded, &image) {
        (Some(image), _) if image.error().is_none() => frame.pixels(image.pixels()),
        (_, Err(e)) => frame.center().child(alt(&format!("{} · {e}", m.body), t)),
        _ => frame.center().child(alt(&m.body, t)),
    };
    let caption = text(m.body.clone()).font(t.label()).color(t.text_secondary).truncate().max_w(w);
    col().gap(4.0).child(picture).child(caption)
}

fn alt(label: &str, t: Colors) -> El {
    text(label.to_owned()).font(t.label()).color(t.text_secondary).truncate().px(10.0)
}

pub(crate) fn dimensions(
    decoded: Option<&Image>,
    declared: (Option<u32>, Option<u32>),
) -> Option<(f32, f32)> {
    decoded.and_then(Image::size).map(|[w, h]| (w as f32, h as f32)).or(match declared {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w as f32, h as f32)),
        _ => None,
    })
}

/// Scales `(w, h)` down to fit the inline box, never up.
fn fit((w, h): (f32, f32)) -> (f32, f32) {
    let k = (MAX_W / w).min(MAX_H / h).min(1.0);
    ((w * k).round().max(1.0), (h * k).round().max(1.0))
}

type StyleKey = ([Color; 3], u8);

/// Markdown styled from the theme's own colours, cached for the last colours seen. Mention links
/// draw as pills, accent-tinted when they mention `me`.
fn markdown(src: &str, me: &str, t: Colors) -> El {
    thread_local! {
        static STYLE: RefCell<Option<(StyleKey, Rc<MarkdownStyle>)>> = const { RefCell::new(None) };
    }
    let key: StyleKey = ([t.bg, t.text, t.accent], t.text_size);
    let style = STYLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        match &*cell {
            Some((k, style)) if *k == key => style.clone(),
            _ => {
                let kit = Kit::from_palette(PaletteSeed { bg: t.bg, fg: t.text, accent: t.accent });
                let style = Rc::new(
                    MarkdownStyle::from_kit(&kit)
                        .body_font(TextStyle { line_height: t.body().line_px() + 2.0, ..t.body() })
                        .text(t.text)
                        .link(t.accent)
                        .paragraph_margin(0.0, 6.0),
                );
                *cell = Some((key, style.clone()));
                style
            }
        }
    });
    // Selectable, but not a selection of its own: the timeline is the one group.
    // A typed line break is a line break, not CommonMark's space.
    let (me, mine, theirs) = (me.to_owned(), t.accent.alpha(0.22), t.text.alpha(0.09));
    let pill_key = (me.clone(), mine, theirs);
    Markdown::new(src)
        .selectable(true)
        .hard_breaks(true)
        .link_pill(move |url| {
            let user = mentions::linked_user(url)?;
            Some((PillStyle::new().bg(if user == me { mine } else { theirs }).radius(radius::SM), None))
        })
        .link_pill_key(pill_key)
        .on_link_tx(|s: &mut AppState, url: &str, tx: &mut rune::Tx| {
            let room = url.starts_with("https://matrix.to/").then(|| RoomAddress::parse(url)).flatten();
            if let Some(room) = room {
                s.follow_room_link(room, url, tx);
            } else if is_safe_link(url) && mentions::linked_user(url).is_none() {
                let _ = tx.open_url(url);
            }
        })
        .render(&style)
        .selection_group(false)
}

/// Only web links leave the app; `file:`, `javascript:` and app schemes stay put.
pub fn is_safe_link(url: &str) -> bool {
    url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://")) && url.len() > 8
}

/// The message's time as HH:MM on this machine's clock.
pub fn clock(m: &Message) -> String {
    match m.timestamp_ms.and_then(|ms| i64::try_from(ms).ok()) {
        Some(ms) => hh_mm(LocalTime::at(ms)),
        None => m.time.clone(),
    }
}

fn hh_mm(t: LocalTime) -> String {
    format!("{:02}:{:02}", t.hour, t.minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serves one large photo for every mxc URL.
    struct Photo(Arc<[u8]>);

    impl Backend for Photo {
        fn snapshot(&self) -> rixmat_sdk::Snapshot {
            rixmat_sdk::Snapshot::default()
        }
        fn dispatch(&mut self, _: rixmat_sdk::Action) {}
        fn can_dispatch(&self, _: usize) -> bool {
            true
        }
        fn media(&self, _: &str) -> Media {
            Media::Ready(self.0.clone())
        }
    }

    #[test]
    fn avatars_decode_small_so_the_gpu_never_swaps_their_mipmaps() {
        let photo = Photo(crate::fake_gif::sample(0, 800, 800).into());
        let images = Images::default();
        let avatar = images.avatar(&photo, "mxc://x/big").unwrap().unwrap();
        let [w, h] = avatar.wait().unwrap();
        assert!(w <= AVATAR_PX as u32 && h <= AVATAR_PX as u32, "decoded {w}x{h}");
        let full = images.get(&photo, "mxc://x/big").unwrap().unwrap();
        assert_eq!(full.wait(), Ok([800, 800]), "the viewer still gets the original");
        let again = images.avatar(&photo, "mxc://x/big").unwrap().unwrap();
        assert_eq!(again.id(), avatar.id(), "one decode per avatar, kept across frames");
    }

    #[test]
    fn only_https_links_open() {
        assert!(is_safe_link("https://spec.matrix.org"));
        assert!(is_safe_link("HTTPS://example.org/a"));
        for url in
            ["http://example.org", "javascript:alert(1)", "file:///etc/passwd", "https://", "mxc://a/b"]
        {
            assert!(!is_safe_link(url), "{url}");
        }
    }

    #[test]
    fn clock_uses_the_given_offset() {
        assert_eq!(hh_mm(LocalTime::at_offset(0, 0)), "00:00");
        assert_eq!(hh_mm(LocalTime::at_offset((13 * 60 + 7) * 60_000 + 59_999, 3600)), "14:07");
        let preformatted = Message { time: "15:40".into(), ..Default::default() };
        assert_eq!(clock(&preformatted), "15:40");
    }

    #[test]
    fn eviction_drops_images_not_drawn_lately() {
        let (images, backend) = (Images::default(), rixmat_sdk::FakeBackend::new());
        for url in ["mxc://fake/poster", "mxc://fake/avatar-maya"] {
            let image = images.get(&backend, url).unwrap().unwrap();
            assert!(image.wait().is_ok());
        }
        let now = Instant::now();
        let stale = now - IN_USE - Duration::from_secs(1);
        images.decoded.borrow()["mxc://fake/poster"].1.set(stale);
        images.evict(now, 0);
        let decoded = images.decoded.borrow();
        assert!(!decoded.contains_key("mxc://fake/poster"), "idle image goes");
        assert!(decoded.contains_key("mxc://fake/avatar-maya"), "one drawn just now stays");
    }

    #[test]
    fn images_shrink_to_fit_but_never_grow() {
        assert_eq!(fit((480.0, 270.0)), (360.0, 203.0));
        assert_eq!(fit((100.0, 1000.0)), (26.0, 260.0));
        assert_eq!(fit((40.0, 30.0)), (40.0, 30.0));
    }

    #[test]
    fn builtin_highlighter_colours_known_languages_only() {
        use rune_kit::syntax::{Highlighter, Paint, Syntax, known};

        assert!(known("rust"));
        assert!(known("ts"));
        assert!(!known("text"));
        let hl = Highlighter::builtin();
        let spans = hl.highlight(Some("rust"), "// hi\nfn main() { let x = 1; }");
        assert!(spans.iter().any(|(_, p)| *p == Paint::Kind(Syntax::Comment)));
        assert!(spans.iter().any(|(_, p)| *p == Paint::Kind(Syntax::Keyword)));
        assert!(spans.iter().any(|(_, p)| *p == Paint::Kind(Syntax::Number)));
        assert!(hl.highlight(None, "fn main() {}").is_empty());
        assert!(hl.highlight(Some("plain"), "fn main() {}").is_empty());
    }
}
