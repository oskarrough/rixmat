//! What the app remembers between runs: the active theme and which panels are on. Lives in
//! `$XDG_DATA_HOME/rixmat/prefs.json` beside the session, and only for a live app: fake and
//! headless runs never get a path, so they never read or write it.

use crate::theme::{self, ThemeDoc};
use rixmat_sdk::Features;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// A preset's name, or the custom theme's.
    #[serde(default)]
    pub theme_name: Option<String>,
    /// The full theme, so imported ones survive a restart.
    #[serde(default)]
    pub theme: Option<ThemeDoc>,
    #[serde(default)]
    pub features: Option<Flags>,
}

/// [`Features`] as saved; missing keys keep their defaults.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flags {
    pub spaces: bool,
    pub invites: bool,
    pub threads: bool,
    pub verify_banner: bool,
    pub debug_inspector: bool,
}

impl Default for Flags {
    fn default() -> Self {
        (&Features::default()).into()
    }
}

impl From<&Features> for Flags {
    fn from(f: &Features) -> Self {
        Self {
            spaces: f.spaces,
            invites: f.invites,
            threads: f.threads,
            verify_banner: f.verify_banner,
            debug_inspector: f.debug_inspector,
        }
    }
}

impl From<&Flags> for Features {
    fn from(f: &Flags) -> Self {
        Self {
            spaces: f.spaces,
            invites: f.invites,
            threads: f.threads,
            verify_banner: f.verify_banner,
            debug_inspector: f.debug_inspector,
        }
    }
}

impl Prefs {
    pub fn new(theme: &ThemeDoc, features: &Features) -> Self {
        Self {
            theme_name: Some(theme.name.clone()),
            theme: Some(theme.clone()),
            features: Some(features.into()),
        }
    }

    /// The saved theme: a preset by name (so preset fixes reach old prefs), else the saved
    /// document if it still validates, else the default.
    pub fn theme(&self) -> ThemeDoc {
        if let Some(t) = self.theme_name.as_deref().and_then(theme::preset) {
            return t;
        }
        self.theme.clone().filter(|t| t.validate().is_ok()).unwrap_or_default()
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
    fn saves_and_loads_theme_and_features() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rixmat/prefs.json");
        assert_eq!(load(&path).unwrap(), Prefs::default());

        let custom =
            theme::import("background = '#101010'\nforeground = '#eeeeee'\naccent = '#ff8800'").unwrap();
        let features = Features { debug_inspector: true, spaces: false, ..Features::default() };
        save(&path, &Prefs::new(&custom, &features)).unwrap();

        let back = load(&path).unwrap();
        assert_eq!(back.theme(), custom);
        assert_eq!(Features::from(back.features.as_ref().unwrap()), features);
    }

    #[test]
    fn presets_load_by_name_and_junk_falls_back() {
        let by_name = Prefs { theme_name: Some("Dusk".into()), ..Prefs::default() };
        assert_eq!(by_name.theme().name, "Dusk");
        let partial: Prefs = serde_json::from_str(r#"{"features":{"debug_inspector":true}}"#).unwrap();
        let f = partial.features.unwrap();
        assert!(f.debug_inspector && f.spaces);
        assert_eq!(partial.theme_name, None);
        assert_eq!(Prefs::default().theme().name, theme::DEFAULT);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(load(&path).is_err());
    }
}
