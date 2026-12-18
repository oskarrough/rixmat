//! Avatar primitive: a round image for people, a rounded square for rooms,
//! falling back to initials on a colour keyed by the Matrix ID.

use crate::state::AppState;
use crate::theme::{self, Colors};
use rune::{Color, El, SurfaceFit, TextStyle, el, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Person,
    Room,
}

/// The part of a Matrix ID before the server, as a name to fall back on.
pub fn localpart(id: &str) -> &str {
    let stripped = id.trim().trim_start_matches(['@', '#', '!']);
    stripped.split(':').next().unwrap_or(stripped)
}

/// One or two initials from a name or ID.
pub fn initials(name: &str) -> String {
    let trimmed = name.trim().trim_start_matches(['@', '#', '!']);
    let local = if trimmed.contains(':') && !trimmed.contains(char::is_whitespace) {
        trimmed.split(':').next().unwrap_or(trimmed)
    } else {
        trimmed
    };
    let words: Vec<&str> = local
        .split(|c: char| c.is_whitespace() || matches!(c, '_' | '-' | '.'))
        .filter(|word| !word.is_empty())
        .collect();
    let first_char =
        |word: &str| word.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    match words.as_slice() {
        [] => String::new(),
        [one] => first_char(one),
        [first, .., last] => format!("{}{}", first_char(first), first_char(last)),
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Stable initials background and readable text colour for `id` in either theme.
pub fn colors(id: &str, t: Colors) -> (Color, Color) {
    let hue = (fnv1a(id.as_bytes()) % 360) as f32;
    let fg = t.text;
    let mut l = if t.dark { 0.36 } else { 0.82 };
    let step = if t.dark { -0.03 } else { 0.03 };
    let mut bg = rune::oklch(l, 0.11, hue);
    while theme::contrast(fg, bg) < 4.5 && (0.15..=0.95).contains(&(l + step)) {
        l += step;
        bg = rune::oklch(l, 0.11, hue);
    }
    (bg, fg)
}

/// `id` is the Matrix ID the colour is keyed on; `name` gives the initials and label.
pub fn avatar(
    s: &AppState,
    id: &str,
    name: &str,
    mxc: Option<&str>,
    size: f32,
    shape: Shape,
    t: Colors,
) -> El {
    let (bg, fg) = colors(id, t);
    let radius = match shape {
        Shape::Person => size / 2.0,
        Shape::Room => (size * 0.28).max(4.0),
    };
    let base = el()
        .key(format!("avatar-{id}"))
        .role("img")
        .label(format!("{name} avatar"))
        .size(size, size)
        .radius(radius)
        .fill(bg);
    let image = mxc.and_then(|url| s.images.avatar(s.backend.as_ref(), url).ok().flatten());
    match image {
        Some(image) if image.error().is_none() => base.pixels_fit(image.pixels(), SurfaceFit::Fill),
        _ => base
            .center()
            .child(text(initials(name)).font(TextStyle::new((size * 0.4).max(10.0), 600.0)).color(fg)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_from_names_and_ids() {
        assert_eq!(initials("Maya Lindholm"), "ML");
        assert_eq!(initials("Kumbel"), "K");
        assert_eq!(initials("@kumbel:matrix.org"), "K");
        assert_eq!(initials("#design"), "D");
        assert_eq!(initials("  "), "");
    }

    #[test]
    fn colours_are_stable_and_readable_in_both_themes() {
        let dark = theme::resolve(&theme::preset(theme::DEFAULT).unwrap(), true);
        let light = theme::resolve(&theme::preset("Paper Light").unwrap(), true);
        for t in [dark, light] {
            let a = colors("@kumbel:matrix.org", t);
            let b = colors("@kumbel:matrix.org", t);
            assert_eq!((a.0.hex(), a.1.hex()), (b.0.hex(), b.1.hex()));
            assert!(theme::contrast(a.0, a.1) >= 4.5);
            let c = colors("@maya:matrix.org", t);
            assert_ne!(a.0.hex(), c.0.hex());
        }
    }
}
