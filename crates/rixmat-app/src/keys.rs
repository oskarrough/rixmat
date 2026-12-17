use crate::palette;
use crate::state::AppState;
use rixmat_sdk::AuthState;
use rune::{KeyEvent, Tx};

pub(crate) fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.snap.auth != AuthState::SignedIn
        || s.settings.is_some()
        || ev.mods.shift
        || s.viewers.contains_key(tx.window_key().unwrap_or("main"))
    {
        return false;
    }
    if ev.is_command(',') {
        s.open_settings();
        return true;
    }
    palette::on_key(s, ev, tx)
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use rune::{Key, Mods};

    #[test]
    fn settings_shortcut_and_palette() {
        let mut rt = app_rt();
        press(&mut rt, Key::Command(','), Mods::CMD);
        assert_eq!(rt.presented_focus_key(), Some("settings-account"));
        rt.click("settings-appearance");
        rt.click("theme-1");
        assert_eq!(rt.state.theme.name, "Dusk");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("settings").is_none());
        assert_eq!(rt.presented_focus_key(), Some("settings-open"));

        press(&mut rt, Key::Command('k'), Mods::CMD);
        type_text(&mut rt, "!settings");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("palette").is_none());
        assert!(rt.find("settings").is_some());
        rt.set_viewport((600.0, 420.0), 2.0);
        rt.frame(0.0);
        assert_eq!(rt.find("settings"), Some((300.0, 210.0)));
        rt.pointer_down(5.0, 5.0);
        rt.pointer_up(5.0, 5.0);
        rt.frame(0.0);
        assert!(rt.find("settings").is_none());
    }
}
