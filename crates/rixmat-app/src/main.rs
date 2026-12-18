#![forbid(unsafe_code)]

mod appearance;
mod attachments;
mod avatar;
mod fake_gif;
mod file_browser;
mod gif_picker;
mod join;
mod keys;
mod link_preview;
mod media;
#[cfg(test)]
mod memory;
mod mentions;
mod menus;
mod notify;
mod palette;
mod playback;
mod popout;
mod prefs;
mod presence;
mod profile;
mod reactions;
mod reply_edit;
mod room_prefs;
mod scenes;
mod settings;
mod shortcodes;
mod signin;
mod state;
#[cfg(test)]
mod test_support;
mod theme;
mod view;
mod viewer;

use keys::on_app_key;
use rixmat_sdk::{AuthState, FakeBackend, MatrixBackend};
use rune::{App, AppSpec};
use state::AppState;
use view::view;

fn spec() -> AppSpec<AppState> {
    AppSpec {
        scenes: scenes::SCENES,
        on_key: Some(on_app_key),
        poll: Some(|s, clock, tx| presence::poll(s, clock, tx) | playback::poll(s, clock, tx)),
        setup: Some(|s, waker| s.images = media::Images::new(waker)),
        min_size: Some((480.0, 400.0)),
        ..AppSpec::new("RIXMAT", (1100.0, 720.0), AppState::default, view)
    }
}

/// Fake data with `--fake`, and always for headless renders so they never touch the network
/// or the session on disk.
fn app() -> App<AppState> {
    // Rune rubber-bands trackpad scrolls on Linux; scroll flush to the ends instead.
    App::new(spec()).on_popup_menu(menus::on_popup_menu).trackpad_momentum(false)
}

fn use_fake() -> bool {
    rune::is_headless() || rune::extra_args().iter().any(|a| a == "--fake")
}

fn main() {
    let app = app().on_focus(|s, focused, _| s.focused = focused);
    if use_fake() {
        return app.run();
    }
    if let Some(path) = prefs::default_path()
        && let Some(dir) = path.parent()
    {
        let version = env!("CARGO_PKG_VERSION");
        if let Err(e) = rixmat_obs::init(dir, version) {
            eprintln!("Cannot start local logs: {e}");
        }
        if let Err(e) = rixmat_obs::install_panic_hook(dir, version) {
            eprintln!("Cannot save crash reports: {e}");
        }
    }
    let app = app.on_frame_encoded(|frame| {
        if let Some(start) = frame.started() {
            rixmat_obs::record("frame", frame.at().saturating_duration_since(start), false);
        }
    });
    let handle = app.handle();
    notify::on_click(handle.clone());
    app.init(move || {
        let ui = handle.clone();
        let state = match MatrixBackend::new(move || ui.update(|s: &mut AppState, _| s.refresh())) {
            Ok(backend) => AppState { handle: Some(handle), ..AppState::new(Box::new(backend)) },
            Err(e) => {
                let mut state = AppState::new(Box::new(FakeBackend::new()));
                state.snap.auth = AuthState::Failed(format!("Cannot start the Matrix backend: {e}"));
                return state;
            }
        };
        match prefs::default_path() {
            Some(path) => state.with_prefs(path),
            None => state,
        }
    })
    .run();
}
