//! Portable three-colour themes: `{"version":1,"name":"Dusk","dark":{"bg","fg","accent"}}`, with
//! an optional `"light"` sibling. Everything else the UI paints is derived from those three and
//! checked for contrast, then handed to the view root as one resolved [`Colors`].

use rune::tok::{self, Theme};
use rune::{Color, hex};
use serde::{Deserialize, Serialize};

/// Three hex colours for one appearance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub bg: String,
    pub fg: String,
    pub accent: String,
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
    Some(Variant { bg: bg.into(), fg: fg.into(), accent: accent.into() })
}

fn doc(name: &str, dark: Option<Variant>, light: Option<Variant>) -> ThemeDoc {
    ThemeDoc { version: 1, name: name.into(), dark, light }
}

pub const DEFAULT: &str = "Zed Dark";

/// The built-in themes, the default first.
pub fn presets() -> Vec<ThemeDoc> {
    vec![
        doc(DEFAULT, variant("#282c33", "#dce0e5", "#74ade8"), variant("#fafafa", "#242529", "#5c78e2")),
        doc("Dusk", variant("#1e1e2e", "#cdd6f4", "#89b4fa"), None),
        doc("Slack Warm", variant("#1a1d21", "#d1d2d3", "#e8912d"), variant("#f8f6f2", "#1d1c1d", "#611f69")),
        doc("Paper Light", None, variant("#f6f1e7", "#2b2a27", "#b5542b")),
    ]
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

    /// Rejects what the UI couldn't paint: an unknown version, no variant, or a colour that
    /// isn't `#rgb`/`#rrggbb`.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("Unsupported theme version {}", self.version));
        }
        if self.name.trim().is_empty() {
            return Err("Theme needs a name".into());
        }
        if self.dark.is_none() && self.light.is_none() {
            return Err("Theme needs a \"dark\" or \"light\" variant".into());
        }
        for v in [&self.dark, &self.light].into_iter().flatten() {
            for (field, value) in [("bg", &v.bg), ("fg", &v.fg), ("accent", &v.accent)] {
                if parse_color(value).is_none() {
                    return Err(format!("“{value}” isn't a colour for {field}"));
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
fn normalize(s: &str) -> Option<String> {
    parse_color(s).map(|c| c.hex()[..7].to_owned())
}

// ── Importing ────────────────────────────────────────────────────────────────────────────────────

/// Reads whatever was pasted: our portable JSON, a Zed theme file, or an Omarchy `colors.toml`.
pub fn import(text: &str) -> Result<ThemeDoc, String> {
    let trimmed = text.trim();
    let doc = if trimmed.starts_with('{') {
        let value: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("Not valid JSON: {e}"))?;
        if value.get("version").is_some() {
            serde_json::from_value(value).map_err(|e| format!("Not a RIXMAT theme: {e}"))?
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
    let bg = get("background").ok_or("colors.toml has no background")?;
    let fg = get("foreground").ok_or("colors.toml has no foreground")?;
    let accent = get("accent").or_else(|| get("color4")).ok_or("colors.toml has no accent")?;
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
        None => return Err("Not a Zed theme: no \"themes\" or \"style\"".into()),
    };
    let family = value.get("name").and_then(|n| n.as_str());
    let mut out: Option<ThemeDoc> = None;
    for theme in themes {
        let style = theme.get("style").ok_or("Zed theme has no style")?;
        let pick = |keys: &[&str]| keys.iter().find_map(|k| style.get(*k)?.as_str().map(str::to_owned));
        let bg = pick(&["background", "editor.background"]).ok_or("Zed theme has no background")?;
        let fg = pick(&["text", "editor.foreground"]).ok_or("Zed theme has no text colour")?;
        let accent = pick(&["text.accent", "icon.accent", "border.focused"])
            .or_else(|| style.get("players")?.get(0)?.get("cursor")?.as_str().map(str::to_owned))
            .ok_or("Zed theme has no accent")?;
        let dark = match theme.get("appearance").and_then(|a| a.as_str()) {
            Some("light") => Some(false),
            Some("dark") => Some(true),
            _ => None,
        };
        let name = family.or_else(|| theme.get("name")?.as_str()).unwrap_or("Zed import");
        let one = three(name, &bg, &fg, &accent, dark)?;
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
    out.ok_or_else(|| "Zed theme file has no themes".into())
}

/// One variant from three colours, put in the dark or light slot (`None` reads it off `bg`).
fn three(name: &str, bg: &str, fg: &str, accent: &str, dark: Option<bool>) -> Result<ThemeDoc, String> {
    let colour = |s: &str| normalize(s).ok_or_else(|| format!("“{s}” isn't a colour"));
    let v = Variant { bg: colour(bg)?, fg: colour(fg)?, accent: colour(accent)? };
    let dark = dark.unwrap_or_else(|| is_dark(parse_color(&v.bg).unwrap_or(Color::BLACK)));
    Ok(if dark { doc(name, Some(v), None) } else { doc(name, None, Some(v)) })
}

// ── Resolving ────────────────────────────────────────────────────────────────────────────────────

/// Every colour the UI paints, derived from one variant. Derefs to Rune's semantic [`Theme`], so
/// `c.text`, `c.card` and the rest read as before.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub base: Theme,
    pub accent: Color,
    /// Text and icons on a solid accent fill.
    pub on_accent: Color,
    pub danger: Color,
    pub dark: bool,
}

impl Colors {
    pub fn scrim(self) -> Color {
        Color::BLACK.alpha(if self.dark { 0.45 } else { 0.2 })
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

/// The theme's colours for this appearance; Rune's stock theme when it has none to offer.
pub fn resolve(doc: &ThemeDoc, prefer_dark: bool) -> Colors {
    let parsed = doc
        .pick(prefer_dark)
        .and_then(|v| Some((parse_color(&v.bg)?, parse_color(&v.fg)?, parse_color(&v.accent)?)));
    let Some((bg, fg, accent)) = parsed else {
        return Colors {
            base: tok::theme(prefer_dark),
            accent: tok::accent(0, prefer_dark),
            on_accent: Color::WHITE,
            danger: danger(prefer_dark),
            dark: prefer_dark,
        };
    };
    derive(bg, fg, accent)
}

fn danger(dark: bool) -> Color {
    if dark { rune::oklch(0.74, 0.14, 25.0) } else { rune::oklch(0.52, 0.18, 25.0) }
}

fn derive(bg: Color, fg: Color, accent: Color) -> Colors {
    let dark = is_dark(bg);
    let card = if dark {
        shift_l(bg, 0.035)
    } else if bg.to_oklab()[0] > 0.975 {
        shift_l(bg, -0.025)
    } else {
        shift_l(bg, 0.03)
    };
    // Text has to read on both the page and the cards on it.
    let text = readable(readable(fg, bg, 7.0), card, 4.5);
    let muted = readable(readable(mix_ok(text, bg, 0.38), bg, 4.5), card, 4.5);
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
            card_border: over(0.07, 0.12),
            text,
            text_secondary: muted,
            separator: over(0.07, 0.13),
            control_track: over(0.05, 0.13),
            control_off: over(0.085, 0.2),
            hover: over(0.03, 0.07),
            press: over(0.06, 0.12),
            ..stock
        },
        accent,
        on_accent,
        danger: readable(danger(dark), bg, 4.5),
        dark,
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
        let c = derive(Color::srgb(0x202020), Color::srgb(0x303030), Color::srgb(0x222222));
        assert!(c.dark);
        assert!(contrast(c.text, c.bg) >= 7.0);
        assert!(contrast(c.accent, c.bg) >= 3.0);
        let light = derive(Color::srgb(0xffffff), Color::srgb(0xeeeeee), Color::srgb(0xffff00));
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
        assert!(import(r#"{"name":"x"}"#).is_err());
    }
}
