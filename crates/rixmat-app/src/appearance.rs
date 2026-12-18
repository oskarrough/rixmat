//! Settings > Appearance: the theme list and custom-theme editor, text size and density.
//! Everything here saves through `AppState`'s prefs path; the view paints with what `Colors`
//! carries, so the look applies the moment a choice changes.

use crate::state::AppState;
use crate::theme::{self, Colors, Density, Slot, ThemeDoc};
use crate::view::controls::{Look, button, field, row_btn, segment, segmented};
use rune::{El, TextEdit, Tx, col, el, row, text};

/// What the selected custom theme's editor currently holds, and what it was loaded from.
pub(crate) struct Form {
    pub import: TextEdit,
    pub import_error: Option<String>,
    pub rename: TextEdit,
    pub hex: [TextEdit; 7],
    /// Appearance the editor fields were loaded for (dark or light variant).
    dark: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            import: TextEdit::default(),
            import_error: None,
            rename: TextEdit::default(),
            hex: std::array::from_fn(|_| TextEdit::default()),
            dark: true,
        }
    }
}

impl AppState {
    pub(crate) fn select_theme(&mut self, doc: ThemeDoc, dark: bool) {
        self.set_theme(doc);
        self.sync_appearance(dark);
    }

    /// Loads the editor for the active custom theme in this appearance.
    pub(crate) fn sync_appearance(&mut self, dark: bool) {
        self.appearance.dark = dark;
        if theme::preset(&self.theme.name).is_some() {
            return;
        }
        let doc = self.theme.clone();
        if !self.custom_themes.iter().any(|t| t.name == doc.name) {
            self.custom_themes.push(doc.clone());
        }
        self.load_editor(&doc, dark);
    }

    fn load_editor(&mut self, doc: &ThemeDoc, dark: bool) {
        self.appearance.dark = dark;
        self.appearance.rename.replace_text(&doc.name);
        let variant = doc.pick(dark);
        for slot in theme::SLOTS {
            let value = variant.and_then(|v| slot.get(v)).unwrap_or("");
            self.appearance.hex[slot.index()].replace_text(value);
        }
    }

    fn store_custom(&mut self) {
        let doc = self.theme.clone();
        match self.custom_themes.iter_mut().find(|t| t.name == doc.name) {
            Some(entry) => *entry = doc,
            None => self.custom_themes.push(doc),
        }
        self.save_prefs();
    }

    /// Applies the hex field for `slot` to the active custom theme when it is a colour; an
    /// invalid value leaves the theme as it was. An empty optional field falls back to derived.
    pub(crate) fn apply_hex(&mut self, slot: Slot) {
        if theme::preset(&self.theme.name).is_some() {
            return;
        }
        let text = self.appearance.hex[slot.index()].text.trim().to_owned();
        let dark = self.appearance.dark;
        let Some(variant) = self.theme.pick_mut(dark) else {
            return;
        };
        if text.is_empty() {
            if slot.required() || slot.get(variant).is_none() {
                return;
            }
            slot.clear(variant);
        } else {
            let Some(hex) = theme::normalize(&text) else {
                return;
            };
            if slot.get(variant) == Some(hex.as_str()) {
                return;
            }
            slot.set(variant, hex);
        }
        self.store_custom();
    }

    pub(crate) fn rename_selected(&mut self) {
        if theme::preset(&self.theme.name).is_some() {
            return;
        }
        let new = self.appearance.rename.text.trim().to_owned();
        let old = self.theme.name.clone();
        if new.is_empty() || new == old {
            return;
        }
        let taken = theme::preset(&new).is_some()
            || self.custom_themes.iter().any(|t| t.name.eq_ignore_ascii_case(&new) && t.name != old);
        if taken {
            return;
        }
        self.theme.name = new.clone();
        if let Some(entry) = self.custom_themes.iter_mut().find(|t| t.name == old) {
            entry.name = new.clone();
        }
        self.save_prefs();
    }

    pub(crate) fn import_theme(&mut self) {
        let text = self.appearance.import.text.clone();
        match theme::import(&text) {
            Ok(mut doc) => {
                if theme::preset(&doc.name).is_some() {
                    doc.name = self.fresh_name(&doc.name);
                }
                match self.custom_themes.iter_mut().find(|t| t.name == doc.name) {
                    Some(entry) => *entry = doc.clone(),
                    None => self.custom_themes.push(doc.clone()),
                }
                self.theme = doc.clone();
                self.appearance.import.replace_text("");
                self.appearance.import_error = None;
                let dark = self.appearance.dark;
                self.load_editor(&doc, dark);
                self.save_prefs();
            }
            Err(e) => self.appearance.import_error = Some(e),
        }
    }

    /// Copies the theme on screen into a new custom theme and selects it, ready to rename.
    pub(crate) fn new_theme(&mut self) {
        let mut doc = self.theme.clone();
        doc.name = self.fresh_name(&format!("{} Copy", doc.name));
        self.custom_themes.push(doc.clone());
        self.theme = doc.clone();
        let dark = self.appearance.dark;
        self.load_editor(&doc, dark);
        self.save_prefs();
    }

    pub(crate) fn delete_selected_theme(&mut self) {
        if theme::preset(&self.theme.name).is_some() {
            return;
        }
        let name = self.theme.name.clone();
        self.custom_themes.retain(|t| t.name != name);
        self.theme = ThemeDoc::default();
        self.save_prefs();
    }

    fn fresh_name(&self, base: &str) -> String {
        let taken = |name: &str| {
            theme::preset(name).is_some()
                || self.custom_themes.iter().any(|t| t.name.eq_ignore_ascii_case(name))
        };
        if !taken(base) {
            return base.to_owned();
        }
        (2..).map(|n| format!("{base} {n}")).find(|name| !taken(name)).unwrap_or_else(|| base.to_owned())
    }

    pub(crate) fn set_text_size(&mut self, size: u8) {
        if !theme::TEXT_SIZES.contains(&size) {
            return;
        }
        self.text_size = size;
        self.save_prefs();
    }

    pub(crate) fn set_density(&mut self, density: Density) {
        self.density = density;
        self.save_prefs();
    }
}

fn swatch(c: Colors, t: Colors) -> El {
    row().gap(2.0).children(
        [c.bg, c.card, c.text, c.accent]
            .map(|colour| el().size(12.0, 12.0).radius(3.0).fill(colour).border(1.0, t.card_border)),
    )
}

fn group(title: &str, body: El, t: Colors) -> El {
    col().w_full().gap(8.0).child(text(title).font(t.section()).color(t.text_secondary)).child(body)
}

/// The colour the UI paints for `slot` now: what was typed, or derived when left on Auto.
fn painted(slot: Slot, t: Colors) -> rune::Color {
    match slot {
        Slot::Bg => t.bg,
        Slot::Surface => t.card,
        Slot::Text => t.text,
        Slot::Muted => t.text_secondary,
        Slot::Border => t.card_border,
        Slot::Accent => t.accent,
        Slot::Danger => t.danger,
    }
}

fn hex_field(s: &AppState, slot: Slot, t: Colors) -> El {
    let idx = slot.index();
    let placeholder = if slot.required() { "#rrggbb" } else { "Auto" };
    let chip = el()
        .key(format!("theme-chip-{}", slot.key()))
        .size(18.0, 18.0)
        .radius(4.0)
        .fill(painted(slot, t))
        .border(1.0, t.step(4.0));
    col().w(136.0).gap(3.0).child(text(slot.label()).font(t.label()).color(t.text_secondary)).child(
        row().w_full().gap(6.0).items_center().child(chip).child(
            field(
                &s.appearance.hex[idx],
                &format!("theme-hex-{}", slot.key()),
                slot.label(),
                placeholder.into(),
                t,
            )
            .grow(1.0)
            .on_edit(move |s: &mut AppState| &mut s.appearance.hex[idx])
            .on_input_change(move |s: &mut AppState, _: &mut Tx| s.apply_hex(slot)),
        ),
    )
}

pub(crate) fn section(s: &AppState, t: Colors) -> El {
    let mut docs: Vec<ThemeDoc> = theme::presets();
    docs.extend(s.custom_themes.iter().cloned());
    if !docs.iter().any(|d| d.name == s.theme.name) {
        docs.push(s.theme.clone());
    }
    let mut list = col().w_full().gap(t.list_gap());
    for (i, doc) in docs.iter().enumerate() {
        let active = doc == &s.theme;
        let mut item = row_btn(&format!("theme-{i}"), &doc.name, active, t)
            .py(6.0)
            .child(swatch(theme::resolve(doc, t.prefer_dark), t))
            .child(text(doc.name.clone()).font(t.body()).color(t.text).grow(1.0).shrink().truncate());
        if active {
            item = item.child(text("Active").font(t.label()).color(t.text));
        }
        let picked = doc.clone();
        list =
            list.child(item.on_press(move |s: &mut AppState| s.select_theme(picked.clone(), t.prefer_dark)));
    }

    let custom = theme::preset(&s.theme.name).is_none();
    let mut actions = row().w_full().gap(8.0).items_center().child(
        button("theme-new", "New theme", Look::Default, t).on_press(|s: &mut AppState, tx: &mut Tx| {
            s.new_theme();
            tx.focus("theme-name", false);
        }),
    );
    if !custom {
        actions = actions.child(
            text("Built-in themes can't be edited. New theme makes a copy you can change.")
                .key("theme-built-in")
                .font(t.label())
                .color(t.text_secondary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        );
    } else {
        actions = actions
            .child(
                button("theme-copy-json", "Copy theme", Look::Default, t)
                    .on_press(|s: &mut AppState, tx: &mut Tx| tx.copy(s.theme.to_json())),
            )
            .child(
                button("theme-delete", "Delete", Look::Danger, t).on_press(AppState::delete_selected_theme),
            );
    }

    let mut theme_body = col().w_full().gap(10.0).child(list).child(actions);
    if custom {
        theme_body = theme_body.child(
            col()
                .key("theme-editor")
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(text("Name").font(t.label()).color(t.text_secondary))
                        .child(
                            field(&s.appearance.rename, "theme-name", "Theme name", "Name".into(), t)
                                .select_all_on_focus(true)
                                .grow(1.0)
                                .min_w(0.0)
                                .on_edit(|s: &mut AppState| &mut s.appearance.rename)
                                .on_input_change(|s: &mut AppState, _: &mut Tx| s.rename_selected()),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .children(theme::SLOTS.iter().map(|&slot| hex_field(s, slot, t))),
                ),
        );
    }

    let error = s.appearance.import_error.as_ref().map(|e| {
        text(e.clone())
            .key("theme-import-error")
            .font(t.label())
            .color(t.danger)
            .w_full()
            .truncate()
            .help(e.clone())
    });
    theme_body = theme_body.child(
        col()
            .w_full()
            .gap(6.0)
            .child(text("Import").font(t.label()).color(t.text_secondary))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        field(
                            &s.appearance.import,
                            "theme-import",
                            "Import theme",
                            "Paste a theme".into(),
                            t,
                        )
                        .grow(1.0)
                        .min_w(0.0)
                        .on_edit(|s: &mut AppState| &mut s.appearance.import)
                        .on_input_change(|s: &mut AppState, _: &mut Tx| s.appearance.import_error = None)
                        .on_submit(|s: &mut AppState, _| s.import_theme()),
                    )
                    .child(
                        button("theme-import-add", "Add", Look::Primary, t).on_press(AppState::import_theme),
                    ),
            )
            .children(error),
    );

    let sizes = segmented(
        theme::TEXT_SIZES.iter().map(|&size| {
            segment(&format!("text-size-{size}"), &size.to_string(), s.text_size == size, t)
                .on_press(move |s: &mut AppState| s.set_text_size(size))
        }),
        t,
    );

    let densities = segmented(
        [
            (Density::Comfortable, "Comfortable", "density-comfortable"),
            (Density::Compact, "Compact", "density-compact"),
        ]
        .into_iter()
        .map(|(density, label, key)| {
            segment(key, label, s.density == density, t)
                .on_press(move |s: &mut AppState| s.set_density(density))
        }),
        t,
    );

    col()
        .w_full()
        .gap(14.0)
        .child(group("Theme", theme_body, t))
        .child(group("Text", sizes, t))
        .child(group("Density", densities, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    fn appearance_rt() -> Runtime<AppState> {
        let mut rt = app_rt();
        open_settings(&mut rt);
        rt.click("settings-appearance");
        rt.frame(1.0 / 60.0);
        rt
    }

    fn select_all(rt: &mut Runtime<AppState>) {
        press(rt, Key::Command('a'), Mods::CMD);
    }

    #[test]
    fn themes_show_swatches_and_apply_on_click() {
        let mut rt = appearance_rt();
        assert!(rect(&rt, "theme-0").is_some());
        let swatches = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && (e.rect[2] - 12.0).abs() < 0.5 && (e.rect[3] - 12.0).abs() < 0.5)
            .count();
        assert!(swatches >= 16, "four preset rows of four swatches, got {swatches}");
        let dark = rt.state.colors(true);
        let slate = theme::resolve(&theme::preset(theme::DEFAULT).unwrap(), true);
        assert!(rt.elements().iter().any(|e| e.fill == slate.bg && (e.rect[2] - 12.0).abs() < 0.5));
        rt.click("theme-1");
        assert_eq!(rt.state.theme.name, "Dusk");
        assert_ne!(rt.state.colors(true).bg, dark.bg);
        assert!(rt.find("theme-editor").is_none(), "presets have no colour editor");
        assert!(rt.find("theme-built-in").is_some(), "and say how to get one");
    }

    #[test]
    fn pasting_a_theme_imports_it_and_bad_text_says_so_calmly() {
        let mut rt = appearance_rt();
        rt.click("theme-import");
        rt.paste("not a theme");
        rt.frame(1.0 / 60.0);
        rt.click("theme-import-add");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("theme-import-error").is_some());
        assert!(rt.state.custom_themes.is_empty());
        assert_eq!(rt.state.theme.name, theme::DEFAULT);

        let json = r##"{
  "name": "Neon",
  "themes": [
    {"name": "Neon Dark", "appearance": "dark",
     "style": {"background": "#101014", "text": "#e8e8ef", "text.accent": "#ff5c8a",
               "surface.background": "#18181f", "text.muted": "#9a9aa8",
               "border": "#33333d", "error": "#ff4444"}}
  ]
}"##;
        rt.click("theme-import");
        select_all(&mut rt);
        rt.paste(json);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("theme-import-error").is_none());
        rt.click("theme-import-add");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("theme-import-error").is_none());
        assert_eq!(rt.state.theme.name, "Neon");
        assert_eq!(rt.state.custom_themes.len(), 1);
        assert_eq!(rt.state.custom_themes[0].name, "Neon");
        let dark = rt.state.theme.dark.as_ref().unwrap();
        assert_eq!(dark.bg, "#101014");
        assert_eq!(dark.surface.as_deref(), Some("#18181f"));
        assert_eq!(dark.muted.as_deref(), Some("#9a9aa8"));
        assert_eq!(dark.border.as_deref(), Some("#33333d"));
        assert_eq!(dark.danger.as_deref(), Some("#ff4444"));
        assert!(rt.find("theme-editor").is_some());
        assert!(rt.find("theme-4").is_some(), "the custom theme joins the list");
    }

    #[test]
    fn new_theme_rename_edit_and_delete() {
        let mut rt = appearance_rt();
        rt.click("theme-new");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.theme.name, format!("{} Copy", theme::DEFAULT));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.presented_focus_key(), Some("theme-name"), "New theme puts you in its name");
        assert_eq!(rt.state.custom_themes.len(), 1);
        assert!(rt.find("theme-editor").is_some());
        assert_eq!(rt.state.custom_themes[0].dark.as_ref().unwrap().bg, "#282c33");

        rt.click("theme-name");
        select_all(&mut rt);
        type_text(&mut rt, "Harbour");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.theme.name, "Harbour");
        assert_eq!(rt.state.custom_themes[0].name, "Harbour");

        rt.click("theme-hex-bg");
        select_all(&mut rt);
        type_text(&mut rt, "#ff0000");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.theme.dark.as_ref().unwrap().bg, "#ff0000");
        assert_eq!(rt.state.custom_themes[0].dark.as_ref().unwrap().bg, "#ff0000");

        select_all(&mut rt);
        type_text(&mut rt, "zzz");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.theme.dark.as_ref().unwrap().bg, "#ff0000", "invalid hex doesn't apply");

        rt.click("theme-hex-muted");
        type_text(&mut rt, "#999999");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.theme.dark.as_ref().unwrap().muted.as_deref(), Some("#999999"));
        select_all(&mut rt);
        press(&mut rt, Key::Backspace, Mods::NONE);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.theme.dark.as_ref().unwrap().muted, None, "empty optional is derived again");

        rt.click("theme-delete");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.theme.name, theme::DEFAULT);
        assert!(rt.state.custom_themes.is_empty());
        assert!(rt.find("theme-editor").is_none());
    }

    #[test]
    fn copy_as_json_matches_what_import_accepts() {
        let mut rt = appearance_rt();
        rt.click("theme-1");
        rt.click("theme-new");
        rt.frame(1.0 / 60.0);
        rt.click("theme-copy-json");
        let copied = rt.take_copy_request().map(|c| c.to_string()).unwrap_or_default();
        let parsed = theme::import(&copied).unwrap();
        assert_eq!(parsed, rt.state.theme);
        assert_eq!(parsed.name, "Dusk Copy");
    }

    #[test]
    fn text_size_scales_body_and_ui_text() {
        let mut rt = appearance_rt();
        let title_size = |rt: &Runtime<AppState>| {
            rt.elements()
                .into_iter()
                .find(|e| e.text.as_deref() == Some("All rooms"))
                .and_then(|e| e.text_style)
                .map(|s| s.size)
        };
        assert_eq!(title_size(&rt), Some(13.0));
        rt.click("text-size-16");
        assert_eq!(rt.state.text_size, 16);
        rt.click("settings-close");
        rt.frame(1.0 / 60.0);
        assert_eq!(title_size(&rt), Some(16.0));
        let body = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Nice")))
            .and_then(|e| e.text_style)
            .map(|s| s.size);
        assert_eq!(body, Some(16.0), "message body text scales with it");
    }

    #[test]
    fn compact_tightens_message_rows_and_the_room_list() {
        let mut rt = app_rt();
        let message = rect(&rt, "msg-m1").unwrap()[3];
        let room = rect(&rt, "room-r-general").unwrap()[3];
        open_settings(&mut rt);
        rt.click("settings-appearance");
        rt.click("density-compact");
        rt.click("settings-close");
        rt.frame(1.0 / 60.0);
        assert!(rect(&rt, "msg-m1").unwrap()[3] < message, "message rows tighten");
        assert!(rect(&rt, "room-r-general").unwrap()[3] < room, "room list rows tighten");
    }

    #[test]
    fn prefs_naming_earlier_built_ins_load_the_renamed_themes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        std::fs::write(&path, r#"{"theme_name":"Slack Warm"}"#).unwrap();
        let s = AppState::default().with_prefs(path.clone());
        assert_eq!(s.theme, theme::preset("Warm").unwrap());
        assert!(s.error.is_none());

        std::fs::write(&path, r#"{"theme_name":"Zed Dark"}"#).unwrap();
        let s = AppState::default().with_prefs(path);
        assert_eq!(s.theme.name, theme::DEFAULT);
        assert_eq!(s.theme, ThemeDoc::default());
        assert!(s.error.is_none());
    }

    #[test]
    fn appearance_prefs_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rixmat/prefs.json");
        let live = AppState::default().with_prefs(path.clone());
        let mut rt = Runtime::new(live, view, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        open_settings(&mut rt);
        rt.click("settings-appearance");
        rt.click("theme-import");
        rt.paste("background = '#101418'\nforeground = '#e0e6f0'\naccent = '#ff9e64'");
        rt.frame(1.0 / 60.0);
        rt.click("theme-import-add");
        rt.frame(1.0 / 60.0);
        rt.click("theme-hex-accent");
        select_all(&mut rt);
        type_text(&mut rt, "#00ff00");
        rt.frame(1.0 / 60.0);
        rt.click("text-size-15");
        rt.click("density-compact");
        rt.frame(1.0 / 60.0);

        let again = AppState::default().with_prefs(path);
        assert_eq!(again.theme.name, "Omarchy");
        assert_eq!(again.theme.dark.as_ref().unwrap().accent, "#00ff00");
        assert_eq!(again.custom_themes.len(), 1);
        assert_eq!(again.text_size, 15);
        assert_eq!(again.density, Density::Compact);
        assert!(again.error.is_none());
    }
}
