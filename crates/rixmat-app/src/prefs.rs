//! What the app remembers between runs: themes, text size and density, the typing, receipt and
//! link-preview switches, and the Debug inspector. Lives in `$XDG_DATA_HOME/rixmat/prefs.json`
//! beside the session; fake and headless runs never get a path, so they never touch it.

use crate::theme::{self, Density, ThemeDoc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// A preset's name, or the active custom theme's.
    #[serde(default)]
    pub theme_name: Option<String>,
    /// The custom themes, in the order the appearance settings list them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<ThemeDoc>,
    /// The single custom theme older versions saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeDoc>,
    #[serde(default)]
    pub text_size: Option<u8>,
    #[serde(default)]
    pub density: Option<Density>,
    #[serde(default)]
    pub features: Option<Inspection>,
    #[serde(default)]
    pub typing_notices: Option<bool>,
    #[serde(default)]
    pub read_receipts: Option<bool>,
    #[serde(default)]
    pub link_previews: Option<bool>,
    #[serde(default)]
    pub link_previews_encrypted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_room: Option<String>,
}

/// Saved under its old key, `features`, so existing files still load; serde skips the retired
/// panel switches in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Inspection {
    pub debug_inspector: bool,
}

impl Prefs {
    pub fn new(
        theme: &ThemeDoc,
        custom: &[ThemeDoc],
        text_size: u8,
        density: Density,
        debug_inspector: bool,
        typing_notices: bool,
        read_receipts: bool,
    ) -> Self {
        Self {
            theme_name: Some(theme.name.clone()),
            themes: custom.to_vec(),
            theme: None,
            text_size: Some(text_size),
            density: Some(density),
            features: Some(Inspection { debug_inspector }),
            typing_notices: Some(typing_notices),
            read_receipts: Some(read_receipts),
            link_previews: None,
            link_previews_encrypted: None,
            last_room: None,
        }
    }

    /// The custom themes, including one saved by an older version under `theme`. Copies named
    /// after a renamed built-in ("Zed Dark Copy") take its new name when that is free.
    pub fn custom_themes(&self) -> Vec<ThemeDoc> {
        let mut list = self.themes.clone();
        for i in 0..list.len() {
            let name = theme::current_name(&list[i].name);
            if !list.iter().any(|t| t.name.eq_ignore_ascii_case(&name)) {
                list[i].name = name;
            }
        }
        if let Some(old) = &self.theme
            && old.validate().is_ok()
            && theme::preset(&old.name).is_none()
            && !list.iter().any(|t| t.name.eq_ignore_ascii_case(&old.name))
        {
            list.push(old.clone());
        }
        list
    }

    /// The saved theme: a preset by name (so preset fixes reach old prefs), else a saved custom
    /// theme, else the default.
    pub fn theme(&self) -> ThemeDoc {
        if let Some(saved) = self.theme_name.as_deref() {
            let name = theme::current_name(saved);
            if let Some(t) = theme::preset(&name) {
                return t;
            }
            let custom = self.custom_themes();
            if let Some(t) = [name.as_str(), saved]
                .into_iter()
                .find_map(|n| custom.iter().find(|t| t.name.eq_ignore_ascii_case(n)))
            {
                return t.clone();
            }
        }
        self.theme.clone().filter(|t| t.validate().is_ok()).unwrap_or_default()
    }

    pub fn text_size(&self) -> u8 {
        self.text_size.filter(|n| theme::TEXT_SIZES.contains(n)).unwrap_or(theme::BASE_TEXT_SIZE)
    }

    pub fn density(&self) -> Density {
        self.density.unwrap_or_default()
    }

    pub fn typing_notices(&self) -> bool {
        self.typing_notices.unwrap_or(true)
    }

    pub fn read_receipts(&self) -> bool {
        self.read_receipts.unwrap_or(true)
    }
}

/// `$XDG_DATA_HOME/rixmat/prefs.json`, or `~/.local/share/rixmat/prefs.json`.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("rixmat").join("prefs.json"))
}

/// The saved prefs; defaults when the file is missing, and an error when it can't be read.
pub fn load(path: &Path) -> Result<Prefs, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("Ignoring {}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Prefs::default()),
        Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
    }
}

/// Writes beside the target and renames, so a crash never leaves half a file.
pub fn save(path: &Path, prefs: &Prefs) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Cannot save preferences to {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let json = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_theme_and_inspector() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rixmat/prefs.json");
        assert_eq!(load(&path).unwrap(), Prefs::default());

        let custom =
            theme::import("background = '#101010'\nforeground = '#eeeeee'\naccent = '#ff8800'").unwrap();
        let other =
            theme::import("background = '#202020'\nforeground = '#eeeeee'\naccent = '#ff8800'").unwrap();
        let mut custom = custom;
        custom.name = "Mine".into();
        let prefs =
            Prefs::new(&custom, &[custom.clone(), other.clone()], 16, Density::Compact, true, false, false);
        save(&path, &prefs).unwrap();

        let back = load(&path).unwrap();
        assert_eq!(back.theme(), custom);
        assert_eq!(back.custom_themes(), vec![custom, other]);
        assert_eq!(back.text_size(), 16);
        assert_eq!(back.density(), Density::Compact);
        assert!(back.features.as_ref().unwrap().debug_inspector);
        assert!(!back.typing_notices());
        assert!(!back.read_receipts());
        assert!(Prefs::default().typing_notices() && Prefs::default().read_receipts());
    }

    #[test]
    fn one_saved_custom_theme_from_older_prefs_still_loads() {
        let old =
            theme::import("background = '#101010'\nforeground = '#eeeeee'\naccent = '#ff8800'").unwrap();
        let json = serde_json::to_string(&serde_json::json!({
            "theme_name": old.name,
            "theme": old,
        }))
        .unwrap();
        let prefs: Prefs = serde_json::from_str(&json).unwrap();
        assert_eq!(prefs.theme(), old);
        assert_eq!(prefs.custom_themes(), vec![old]);
        assert_eq!(prefs.text_size(), theme::BASE_TEXT_SIZE);
        assert_eq!(prefs.density(), Density::Comfortable);
    }

    #[test]
    fn earlier_built_in_names_load_as_the_renamed_themes() {
        let old: Prefs = serde_json::from_str(r#"{"theme_name":"Slack Warm"}"#).unwrap();
        assert_eq!(old.theme(), theme::preset("Warm").unwrap());

        let mut copy = theme::preset(theme::DEFAULT).unwrap();
        copy.name = "Zed Dark Copy".into();
        copy.dark.as_mut().unwrap().bg = "#123456".into();
        let json = serde_json::json!({"theme_name": "Zed Dark Copy", "themes": [copy]}).to_string();
        let prefs: Prefs = serde_json::from_str(&json).unwrap();
        let loaded = prefs.theme();
        assert_eq!(loaded.name, format!("{} Copy", theme::DEFAULT));
        assert_eq!(loaded.dark.as_ref().unwrap().bg, "#123456");
        assert_eq!(prefs.custom_themes(), vec![loaded]);

        let plain: Prefs = serde_json::from_str(r#"{"theme_name":"Zed Dark"}"#).unwrap();
        assert_eq!(plain.theme(), ThemeDoc::default());
    }

    #[test]
    fn presets_load_by_name_and_junk_falls_back() {
        let by_name = Prefs { theme_name: Some("Dusk".into()), ..Prefs::default() };
        assert_eq!(by_name.theme().name, "Dusk");
        let partial: Prefs = serde_json::from_str(r#"{"features":{"spaces":false,"threads":false,"invites":false,"verify_banner":false,"debug_inspector":true}}"#).unwrap();
        let f = partial.features.unwrap();
        assert!(f.debug_inspector);
        assert_eq!(partial.theme_name, None);
        assert_eq!(Prefs::default().theme().name, theme::DEFAULT);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(load(&path).is_err());
    }
}
