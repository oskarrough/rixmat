//! Portable themes: `{"version":1,"name":"Dusk","dark":{"bg","fg","accent"}}`, an optional
//! `"light"` sibling and optional surface/muted/border/danger overrides. Anything absent is
//! derived from the three required colours and checked for contrast, then handed to the view
//! root as one resolved [`Colors`] carrying text size and density too.

use rune::tok::{self, TextStyle, Theme, type_};
use rune::{Color, hex};
use serde::{Deserialize, Serialize};

/// The base text size, in points; the other choices scale from it.
pub const BASE_TEXT_SIZE: u8 = 13;

/// The text sizes the appearance settings offer, in points.
pub const TEXT_SIZES: [u8; 4] = [13, 14, 15, 16];

/// How tightly message rows and the room list sit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// One appearance's hex colours. Background, text and accent are required; the rest, when
/// absent, are derived from them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub bg: String,
    pub fg: String,
    pub accent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<String>,
}

/// One editable colour slot of a [`Variant`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Bg,
    Surface,
    Text,
    Muted,
    Border,
    Accent,
    Danger,
}

pub const SLOTS: [Slot; 7] =
    [Slot::Bg, Slot::Surface, Slot::Text, Slot::Muted, Slot::Border, Slot::Accent, Slot::Danger];

impl Slot {
    pub fn index(self) -> usize {
        match self {
            Self::Bg => 0,
            Self::Surface => 1,
            Self::Text => 2,
            Self::Muted => 3,
            Self::Border => 4,
            Self::Accent => 5,
            Self::Danger => 6,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Bg => "bg",
            Self::Surface => "surface",
            Self::Text => "text",
            Self::Muted => "muted",
            Self::Border => "border",
            Self::Accent => "accent",
            Self::Danger => "danger",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bg => "Background",
            Self::Surface => "Panels",
            Self::Text => "Text",
            Self::Muted => "Muted text",
            Self::Border => "Borders",
            Self::Accent => "Accent",
            Self::Danger => "Errors",
        }
    }

    pub fn required(self) -> bool {
        matches!(self, Self::Bg | Self::Text | Self::Accent)
    }

    pub fn get(self, v: &Variant) -> Option<&str> {
        match self {
            Self::Bg => Some(&v.bg),
            Self::Surface => v.surface.as_deref(),
            Self::Text => Some(&v.fg),
            Self::Muted => v.muted.as_deref(),
            Self::Border => v.border.as_deref(),
            Self::Accent => Some(&v.accent),
            Self::Danger => v.danger.as_deref(),
        }
    }

    pub fn set(self, v: &mut Variant, value: String) {
        match self {
            Self::Bg => v.bg = value,
            Self::Surface => v.surface = Some(value),
            Self::Text => v.fg = value,
            Self::Muted => v.muted = Some(value),
            Self::Border => v.border = Some(value),
            Self::Accent => v.accent = value,
            Self::Danger => v.danger = Some(value),
        }
    }

    pub fn clear(self, v: &mut Variant) {
        match self {
            Self::Bg | Self::Text | Self::Accent => {}
            Self::Surface => v.surface = None,
            Self::Muted => v.muted = None,
            Self::Border => v.border = None,
            Self::Danger => v.danger = None,
        }
    }
}

/// A theme as people share it: a name and at least one of a dark and a light variant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDoc {
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Variant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Variant>,
}

fn variant(bg: &str, fg: &str, accent: &str) -> Option<Variant> {
    Some(Variant { bg: bg.into(), fg: fg.into(), accent: accent.into(), ..Variant::default() })
}

fn doc(name: &str, dark: Option<Variant>, light: Option<Variant>) -> ThemeDoc {
    ThemeDoc { version: 1, name: name.into(), dark, light }
}

pub const DEFAULT: &str = "Slate";

/// The built-in themes, the default first.
pub fn presets() -> Vec<ThemeDoc> {
    vec![
        doc(DEFAULT, variant("#282c33", "#dce0e5", "#74ade8"), variant("#fafafa", "#242529", "#5c78e2")),
        doc("Dusk", variant("#1e1e2e", "#cdd6f4", "#89b4fa"), None),
        doc("Warm", variant("#1a1d21", "#d1d2d3", "#e8912d"), variant("#f8f6f2", "#1d1c1d", "#611f69")),
        doc("Paper Light", None, variant("#f6f1e7", "#2b2a27", "#b5542b")),
    ]
}

/// Built-in themes' earlier names and what they are called now; a rename adds a row here.
const RENAMED: [(&str, &str); 2] = [("Zed Dark", DEFAULT), ("Slack Warm", "Warm")];

/// `name` with an earlier built-in name, alone or leading a copy's name ("Zed Dark Copy"),
/// swapped for the current one.
pub fn current_name(name: &str) -> String {
    for (old, new) in RENAMED {
        let Some(head) = name.get(..old.len()) else {
            continue;
        };
        let rest = &name[old.len()..];
        if head.eq_ignore_ascii_case(old) && (rest.is_empty() || rest.starts_with(' ')) {
            return format!("{new}{rest}");
        }
    }
    name.to_owned()
}

pub fn preset(name: &str) -> Option<ThemeDoc> {
    presets().into_iter().find(|t| t.name.eq_ignore_ascii_case(name))
}

impl Default for ThemeDoc {
    fn default() -> Self {
        presets().remove(0)
    }
}

impl ThemeDoc {
    /// The variant for the system appearance, or the only one there is.
    pub fn pick(&self, prefer_dark: bool) -> Option<&Variant> {
        let (first, second) = if prefer_dark { (&self.dark, &self.light) } else { (&self.light, &self.dark) };
        first.as_ref().or(second.as_ref())
    }

    /// The mutable variant [`Self::pick`] would show, for live edits.
    pub fn pick_mut(&mut self, prefer_dark: bool) -> Option<&mut Variant> {
        match (self.dark.as_mut(), self.light.as_mut()) {
            (Some(d), _) if prefer_dark => Some(d),
            (_, Some(l)) if !prefer_dark => Some(l),
            (_, Some(l)) => Some(l),
            (Some(d), None) => Some(d),
            (None, None) => None,
        }
    }

    /// Rejects what the UI couldn't paint: an unknown version, no variant, or a colour that
    /// isn't `#rgb`/`#rrggbb`.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("version {} is newer than this app knows", self.version));
        }
        if self.name.trim().is_empty() {
            return Err("it has no name".into());
        }
        if self.dark.is_none() && self.light.is_none() {
            return Err("it has no \"dark\" or \"light\" colours".into());
        }
        for v in [&self.dark, &self.light].into_iter().flatten() {
            let fields = [
                ("bg", Some(v.bg.as_str())),
                ("fg", Some(v.fg.as_str())),
                ("accent", Some(v.accent.as_str())),
                ("surface", v.surface.as_deref()),
                ("muted", v.muted.as_deref()),
                ("border", v.border.as_deref()),
                ("danger", v.danger.as_deref()),
            ];
            for (field, value) in fields {
                if let Some(value) = value
                    && parse_color(value).is_none()
                {
                    return Err(format!("“{value}” isn't a colour ({field})"));
                }
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa`, alpha dropped: theme colours are opaque.
fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim();
    let s = if s.starts_with('#') { s.to_owned() } else { format!("#{s}") };
    hex(&s).map(|c| c.alpha(1.0))
}

/// The opaque `#rrggbb` form of a colour string, if it is one.
pub fn normalize(s: &str) -> Option<String> {
    parse_color(s).map(|c| c.hex()[..7].to_owned())
}

/// Reads whatever was pasted: our portable JSON, a Zed theme file, or an Omarchy `colors.toml`.
/// The error names no other product, since people see it.
pub fn import(text: &str) -> Result<ThemeDoc, String> {
    read(text).map_err(|why| format!("This isn't a theme we can read: {why}"))
}

fn read(text: &str) -> Result<ThemeDoc, String> {
    let trimmed = text.trim();
    let doc = if trimmed.starts_with('{') {
        let value: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("the JSON is broken ({e})"))?;
        if value.get("version").is_some() {
            serde_json::from_value(value).map_err(|e| format!("{e}"))?
        } else {
            from_zed_value(&value)?
        }
    } else {
        from_omarchy(trimmed, "Omarchy")?
    };
    doc.validate()?;
    Ok(doc)
}

/// An Omarchy `colors.toml`: `background`, `foreground` and `accent` (falling back to `color4`,
/// blue in its ANSI palette). Light or dark is read off the background.
pub fn from_omarchy(toml: &str, name: &str) -> Result<ThemeDoc, String> {
    let get = |key: &str| toml_value(toml, key);
    let bg = get("background").ok_or("no background colour")?;
    let fg = get("foreground").ok_or("no foreground colour")?;
    let accent = get("accent").or_else(|| get("color4")).ok_or("no accent colour")?;
    three(name, &bg, &fg, &accent, None)
}

/// The value of `key = "value"` in flat TOML. Scans rather than splitting lines, because a
/// single-line field flattens a pasted file onto one line.
fn toml_value(toml: &str, key: &str) -> Option<String> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    for (at, _) in toml.match_indices(key) {
        let before = &toml[..at];
        let commented = before.trim_end().ends_with('#');
        if commented || before.chars().next_back().is_some_and(is_word) {
            continue;
        }
        let Some(rest) = toml[at + key.len()..].trim_start().strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let value = match rest.chars().next()? {
            q @ ('"' | '\'') => rest[1..].split(q).next()?,
            _ => rest.split_whitespace().next()?,
        };
        return Some(value.to_owned());
    }
    None
}

/// A Zed theme file (`{"themes":[{"appearance","style":{…}}]}`) or one theme from it. A family
/// with a dark and a light theme becomes one theme with both variants.
fn from_zed_value(value: &serde_json::Value) -> Result<ThemeDoc, String> {
    let themes: Vec<&serde_json::Value> = match value.get("themes").and_then(|t| t.as_array()) {
        Some(list) => list.iter().collect(),
        None if value.get("style").is_some() => vec![value],
        None => return Err("no \"themes\" or \"style\" in it".into()),
    };
    let family = value.get("name").and_then(|n| n.as_str());
    let mut out: Option<ThemeDoc> = None;
    for theme in themes {
        let style = theme.get("style").ok_or("a theme in it has no \"style\"")?;
        let pick = |keys: &[&str]| keys.iter().find_map(|k| style.get(*k)?.as_str().map(str::to_owned));
        let bg = pick(&["background", "editor.background"]).ok_or("no background colour")?;
        let fg = pick(&["text", "editor.foreground"]).ok_or("no text colour")?;
        let accent = pick(&["text.accent", "icon.accent", "border.focused"])
            .or_else(|| style.get("players")?.get(0)?.get("cursor")?.as_str().map(str::to_owned))
            .ok_or("no accent colour")?;
        let extras = Extras {
            surface: pick(&["surface.background", "elevated_surface.background"]),
            muted: pick(&["text.muted"]),
            border: pick(&["border"]),
            danger: pick(&["error", "text.error"]),
        };
        let dark = match theme.get("appearance").and_then(|a| a.as_str()) {
            Some("light") => Some(false),
            Some("dark") => Some(true),
            _ => None,
        };
        let name = family.or_else(|| theme.get("name")?.as_str()).unwrap_or("Imported theme");
        let one = one_variant(name, &bg, &fg, &accent, extras, dark)?;
        match &mut out {
            None => out = Some(one),
            Some(doc) => {
                if doc.dark.is_none() {
                    doc.dark = one.dark;
                }
                if doc.light.is_none() {
                    doc.light = one.light;
                }
            }
        }
    }
    out.ok_or_else(|| "its \"themes\" list is empty".into())
}

#[derive(Default)]
struct Extras {
    surface: Option<String>,
    muted: Option<String>,
    border: Option<String>,
    danger: Option<String>,
}

#[derive(Default)]
struct Overrides {
    surface: Option<Color>,
    muted: Option<Color>,
    border: Option<Color>,
    danger: Option<Color>,
}

/// One variant from three colours, put in the dark or light slot (`None` reads it off `bg`).
fn three(name: &str, bg: &str, fg: &str, accent: &str, dark: Option<bool>) -> Result<ThemeDoc, String> {
    one_variant(name, bg, fg, accent, Extras::default(), dark)
}

fn one_variant(
    name: &str,
    bg: &str,
    fg: &str,
    accent: &str,
    extras: Extras,
    dark: Option<bool>,
) -> Result<ThemeDoc, String> {
    let colour = |s: &str| normalize(s).ok_or_else(|| format!("“{s}” isn't a colour"));
    let extra = |s: Option<String>| s.and_then(|s| normalize(&s));
    let v = Variant {
        bg: colour(bg)?,
        fg: colour(fg)?,
        accent: colour(accent)?,
        surface: extra(extras.surface),
        muted: extra(extras.muted),
        border: extra(extras.border),
        danger: extra(extras.danger),
    };
    let dark = dark.unwrap_or_else(|| is_dark(parse_color(&v.bg).unwrap_or(Color::BLACK)));
    Ok(if dark { doc(name, Some(v), None) } else { doc(name, None, Some(v)) })
}

/// Every colour the UI paints, derived from one variant. Derefs to Rune's [`Theme`] for
/// `c.text`, `c.card` and the rest.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub base: Theme,
    pub accent: Color,
    /// Text and icons on a solid accent fill.
    pub on_accent: Color,
    pub danger: Color,
    pub dark: bool,
    /// The system appearance asked for, which picks between a theme's two variants.
    pub prefer_dark: bool,
    pub text_size: u8,
    pub density: Density,
}

impl Colors {
    pub fn scrim(self) -> Color {
        Color::BLACK.alpha(if self.dark { 0.45 } else { 0.2 })
    }

    pub fn compact(self) -> bool {
        self.density == Density::Compact
    }

    pub fn body(self) -> TextStyle {
        self.scaled(type_::BODY)
    }

    pub fn label(self) -> TextStyle {
        self.scaled(type_::LABEL)
    }

    pub fn section(self) -> TextStyle {
        self.scaled(type_::SECTION)
    }

    pub fn title(self) -> TextStyle {
        self.scaled(type_::TITLE)
    }

    /// Buttons' and fields' height: one per density, taller only when the text needs it.
    pub fn control_h(self) -> f32 {
        let base: f32 = if self.compact() { 24.0 } else { 28.0 };
        base.max(self.body().line_px() + 8.0)
    }

    /// A button's label.
    pub fn control_font(self) -> TextStyle {
        TextStyle { weight: 500.0, ..self.body() }
    }

    /// `n` steps of the text colour laid over what's below: controls' fills, hover and press.
    pub fn step(self, n: f32) -> Color {
        self.text.alpha(n * if self.dark { 0.04 } else { 0.06 })
    }

    /// The tint of a selected row or a control that is on.
    pub fn selected(self) -> Color {
        self.accent.alpha(if self.dark { 0.22 } else { 0.16 })
    }

    fn scaled(self, style: TextStyle) -> TextStyle {
        let k = self.text_size as f32 / BASE_TEXT_SIZE as f32;
        TextStyle { size: style.size * k, ..style }
    }

    /// The one spacing scale, steps 1–6: 2, 4, 6, 8, 12, 16 pt, a step tighter in Compact,
    /// growing with the text size.
    pub fn sp(self, step: usize) -> f32 {
        const COMFORTABLE: [f32; 7] = [0.0, 2.0, 4.0, 6.0, 8.0, 12.0, 16.0];
        const COMPACT: [f32; 7] = [0.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0];
        let scale = if self.compact() { COMPACT } else { COMFORTABLE };
        scale.get(step).or(scale.last()).copied().unwrap_or(0.0) * self.text_size as f32
            / BASE_TEXT_SIZE as f32
    }

    pub fn message_py(self) -> f32 {
        self.sp(2)
    }

    pub fn message_gap(self) -> f32 {
        self.sp(2)
    }

    pub fn feed_gap(self) -> f32 {
        self.sp(4)
    }

    pub fn room_py(self) -> f32 {
        self.sp(4)
    }

    pub fn list_gap(self) -> f32 {
        self.sp(2)
    }

    pub fn sidebar_pad(self) -> f32 {
        self.sp(5)
    }
}

impl std::ops::Deref for Colors {
    type Target = Theme;
    fn deref(&self) -> &Theme {
        &self.base
    }
}

/// WCAG contrast ratio of two opaque colours (1 to 21).
pub fn contrast(a: Color, b: Color) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn is_dark(bg: Color) -> bool {
    bg.to_oklab()[0] < 0.6
}

/// `fg` pushed toward black or white, whichever `bg` contrasts with more, until it reaches `min`.
fn readable(fg: Color, bg: Color, min: f32) -> Color {
    if contrast(fg, bg) >= min {
        return fg;
    }
    let target =
        if contrast(Color::WHITE, bg) >= contrast(Color::BLACK, bg) { Color::WHITE } else { Color::BLACK };
    (1..=20).map(|i| mix_ok(fg, target, i as f32 / 20.0)).find(|c| contrast(*c, bg) >= min).unwrap_or(target)
}

/// `t` of the way from `a` to `b` in OKLab, so the steps look even.
fn mix_ok(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_oklab(), b.to_oklab());
    let m = |i: usize| a[i] + (b[i] - a[i]) * t;
    Color::from_oklab_mapped([m(0), m(1), m(2), 1.0])
}

fn shift_l(c: Color, dl: f32) -> Color {
    let [l, a, b, alpha] = c.to_oklab();
    Color::from_oklab_mapped([(l + dl).clamp(0.0, 1.0), a, b, alpha])
}

/// The theme's colours for this appearance at the default text size and density.
pub fn resolve(doc: &ThemeDoc, prefer_dark: bool) -> Colors {
    resolve_with(doc, prefer_dark, BASE_TEXT_SIZE, Density::Comfortable)
}

/// The theme's colours plus the text size and density to paint with; Rune's stock theme when
/// the document has none to offer.
pub fn resolve_with(doc: &ThemeDoc, prefer_dark: bool, text_size: u8, density: Density) -> Colors {
    let text_size = if TEXT_SIZES.contains(&text_size) { text_size } else { BASE_TEXT_SIZE };
    let parsed = doc.pick(prefer_dark).and_then(|v| {
        let extras = Overrides {
            surface: v.surface.as_deref().and_then(parse_color),
            muted: v.muted.as_deref().and_then(parse_color),
            border: v.border.as_deref().and_then(parse_color),
            danger: v.danger.as_deref().and_then(parse_color),
        };
        Some((parse_color(&v.bg)?, parse_color(&v.fg)?, parse_color(&v.accent)?, extras))
    });
    let Some((bg, fg, accent, extras)) = parsed else {
        return Colors {
            base: tok::theme(prefer_dark),
            accent: tok::accent(0, prefer_dark),
            on_accent: Color::WHITE,
            danger: danger(prefer_dark),
            dark: prefer_dark,
            prefer_dark,
            text_size,
            density,
        };
    };
    let mut colors = derive(bg, fg, accent, extras, text_size, density);
    colors.prefer_dark = prefer_dark;
    colors
}

fn danger(dark: bool) -> Color {
    if dark { rune::oklch(0.74, 0.14, 25.0) } else { rune::oklch(0.52, 0.18, 25.0) }
}

fn derive(bg: Color, fg: Color, accent: Color, extras: Overrides, text_size: u8, density: Density) -> Colors {
    let dark = is_dark(bg);
    let card = extras.surface.unwrap_or_else(|| {
        if dark {
            shift_l(bg, 0.035)
        } else if bg.to_oklab()[0] > 0.975 {
            shift_l(bg, -0.025)
        } else {
            shift_l(bg, 0.03)
        }
    });
    // Text has to read on both the page and the cards on it.
    let text = readable(readable(fg, bg, 7.0), card, 4.5);
    let muted_input = extras.muted.unwrap_or_else(|| mix_ok(text, bg, 0.38));
    let muted = readable(readable(muted_input, bg, 4.5), card, 4.5);
    let accent = readable(accent, bg, 3.0);
    let on_accent = if contrast(Color::WHITE, accent) >= contrast(Color::BLACK, accent) {
        Color::WHITE
    } else {
        Color::BLACK
    };
    let stock = tok::theme(dark);
    let over = |a_dark: f32, a_light: f32| text.alpha(if dark { a_dark } else { a_light });
    Colors {
        base: Theme {
            bg,
            card,
            card_border: extras.border.map(|c| c.alpha(1.0)).unwrap_or_else(|| over(0.07, 0.12)),
            text,
            text_secondary: muted,
            separator: over(0.07, 0.13),
            control_track: over(0.05, 0.13),
            control_off: over(0.085, 0.2),
            // A row's or ghost control's hover and press: the same steps as `Colors::step`.
            hover: over(0.08, 0.12),
            press: over(0.12, 0.18),
            ..stock
        },
        accent,
        on_accent,
        danger: readable(extras.danger.unwrap_or_else(|| danger(dark)), bg, 4.5),
        dark,
        prefer_dark: dark,
        text_size,
        density,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_validate_and_resolve_readably() {
        for t in presets() {
            t.validate().unwrap();
            for dark in [true, false] {
                let c = resolve(&t, dark);
                assert!(contrast(c.text, c.bg) >= 7.0, "{} text", t.name);
                assert!(contrast(c.text_secondary, c.card) >= 4.5, "{} muted", t.name);
                assert!(contrast(c.accent, c.bg) >= 3.0, "{} accent", t.name);
                assert!(contrast(c.on_accent, c.accent) >= 3.0, "{} on accent", t.name);
            }
        }
        assert_eq!(ThemeDoc::default().name, DEFAULT);
    }

    #[test]
    fn unreadable_input_gets_fixed() {
        let c = derive(
            Color::srgb(0x202020),
            Color::srgb(0x303030),
            Color::srgb(0x222222),
            Overrides::default(),
            BASE_TEXT_SIZE,
            Density::Comfortable,
        );
        assert!(c.dark);
        assert!(contrast(c.text, c.bg) >= 7.0);
        assert!(contrast(c.accent, c.bg) >= 3.0);
        let light = derive(
            Color::srgb(0xffffff),
            Color::srgb(0xeeeeee),
            Color::srgb(0xffff00),
            Overrides::default(),
            BASE_TEXT_SIZE,
            Density::Comfortable,
        );
        assert!(!light.dark && contrast(light.text, light.bg) >= 7.0);
    }

    #[test]
    fn portable_json_round_trips() {
        let json =
            r##"{"version":1,"name":"Dusk","dark":{"bg":"#1e1e2e","fg":"#cdd6f4","accent":"#89b4fa"}}"##;
        let t = import(json).unwrap();
        assert_eq!(t, preset("dusk").unwrap());
        assert_eq!(import(&t.to_json()).unwrap(), t);
        assert!(
            import(r##"{"version":2,"name":"x","dark":{"bg":"#000","fg":"#fff","accent":"#f00"}}"##).is_err()
        );
        assert!(import(r#"{"version":1,"name":"x"}"#).is_err());
        assert!(
            import(r##"{"version":1,"name":"x","dark":{"bg":"nope","fg":"#fff","accent":"#f00"}}"##).is_err()
        );
        assert!(
            import(r##"{"version":1,"name":"x","dark":{"bg":"#000","fg":"#fff","accent":"#f00","muted":"nope"}}"##)
                .is_err()
        );
    }

    #[test]
    fn omarchy_colors_toml() {
        let toml = r##"
            # Tokyo Night
            accent = "#7aa2f7"
            cursor = "#c0caf5"
            foreground = "#a9b1d6"
            background = "#1a1b26"
            color4 = "#7aa2f7"
        "##;
        let t = import(toml).unwrap();
        assert_eq!(t.dark, variant("#1a1b26", "#a9b1d6", "#7aa2f7"));
        assert!(t.light.is_none());

        let light = from_omarchy("background = '#fdf6e3'\nforeground = '#586e75'\ncolor4 = '#268bd2'", "Sol")
            .unwrap();
        assert_eq!(light.name, "Sol");
        assert_eq!(light.light, variant("#fdf6e3", "#586e75", "#268bd2"));
        assert!(from_omarchy("foreground = '#fff'", "x").is_err());

        // Flattened by a single-line field, with a commented-out key and look-alike keys.
        let flat = r##"# accent = "#000000"selection_background = "#333333"background = "#101418"foreground = "#e0e6f0"accent = "#ff9e64""##;
        assert_eq!(import(flat).unwrap().dark, variant("#101418", "#e0e6f0", "#ff9e64"));
    }

    #[test]
    fn zed_theme_family() {
        let json = r##"{
            "name": "One",
            "themes": [
                {"name": "One Dark", "appearance": "dark",
                 "style": {"background": "#282c33ff", "text": "#dce0e5ff", "text.accent": "#74ade8ff"}},
                {"name": "One Light", "appearance": "light",
                 "style": {"background": "#fafafaff", "text": "#242529ff",
                           "players": [{"cursor": "#5c78e2ff"}]}}
            ]
        }"##;
        let t = import(json).unwrap();
        assert_eq!(t.name, "One");
        assert_eq!(t.dark, variant("#282c33", "#dce0e5", "#74ade8"));
        assert_eq!(t.light, variant("#fafafa", "#242529", "#5c78e2"));
        let err = import(r#"{"name":"x"}"#).unwrap_err();
        assert!(err.starts_with("This isn't a theme we can read: "), "{err}");
        assert!(!err.contains("Zed"), "{err}");
    }

    #[test]
    fn earlier_preset_names_map_to_current_ones() {
        assert_eq!(current_name("Zed Dark"), DEFAULT);
        assert_eq!(current_name("slack warm"), "Warm");
        assert_eq!(current_name("Zed Dark Copy 2"), format!("{DEFAULT} Copy 2"));
        assert_eq!(current_name("Zed Darker"), "Zed Darker");
        assert_eq!(current_name("Dusk"), "Dusk");
        for (_, new) in RENAMED {
            assert!(preset(new).is_some(), "{new}");
        }
    }
}
