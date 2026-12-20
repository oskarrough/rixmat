pub(crate) use crate::state::AppState;
pub(crate) use crate::view::view;
pub(crate) use crate::{app, spec};
use rixmat_sdk::{Action, Backend, FakeBackend, Media, Snapshot};
use rune::App;
pub(crate) use rune::{Env, Key, KeyEvent, Mods, Runtime};
use std::sync::{Arc, Mutex};

pub(crate) fn rt() -> Runtime<AppState> {
    let mut rt = Runtime::new(AppState::default(), view, (1100.0, 720.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt
}

/// A runtime with the app's own key hook, as the real window has.
pub(crate) fn app_rt() -> Runtime<AppState> {
    let mut rt = app().headless_runtime((1100.0, 720.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt
}

pub(crate) fn press(rt: &mut Runtime<AppState>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

pub(crate) fn type_text(rt: &mut Runtime<AppState>, t: &str) {
    press(rt, Key::Text(t.into()), Mods::NONE);
}

/// Settings, through the space switcher's menu.
pub(crate) fn open_settings(rt: &mut Runtime<AppState>) {
    rt.click("space-switcher");
    rt.click("settings-open");
}

/// A space (`None` for all rooms), through the space switcher's menu.
pub(crate) fn pick_space(rt: &mut Runtime<AppState>, id: Option<&str>) {
    rt.click("space-switcher");
    rt.click(&id.map_or_else(|| "space-all".to_owned(), |id| format!("space-{id}")));
}

pub(crate) fn sign_out(rt: &mut Runtime<AppState>) {
    open_settings(rt);
    rt.click("settings-account");
    rt.click("sign-out");
    assert!(rt.state.settings.is_none());
}

pub(crate) fn rect(rt: &Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).map(|e| e.rect)
}

/// The app at `w`×`h` with the fake account's open thread closed.
pub(crate) fn sized_rt(w: f32, h: f32) -> Runtime<AppState> {
    let mut rt = App::new(spec()).headless_runtime((w, h), Env::new(true, 2.0));
    rt.frame(0.0);
    rt.click("close-thread");
    assert!(rect(&rt, "thread-pane").is_none());
    rt
}

pub(crate) fn rect_where(rt: &Runtime<AppState>, pick: impl Fn(&rune::ElementInfo) -> bool) -> [f32; 4] {
    rt.elements().into_iter().find(|e| pick(e)).map(|e| e.rect).unwrap()
}

/// Right-clicks the row clear of its text and of the floating bar; the last row with
/// that key, so the thread panel's copy of a root once the thread is open.
pub(crate) fn right_click_row(rt: &mut Runtime<AppState>, key: &str) {
    let [x, y, w, h] = rt.elements().into_iter().rev().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
    right_click(rt, (x + w - 4.0, y + h - 4.0));
}

pub(crate) fn text_at(rt: &Runtime<AppState>, starts: &str) -> [f32; 4] {
    rect_where(rt, |e| e.text.as_deref().is_some_and(|t| t.starts_with(starts)))
}

pub(crate) fn right_click(rt: &mut Runtime<AppState>, (x, y): (f32, f32)) {
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
}

pub(crate) fn menu_ids(rt: &Runtime<AppState>) -> Vec<String> {
    let (_, req) = rt.state.menu.as_ref().unwrap();
    req.menu()
        .entries()
        .iter()
        .filter_map(|e| match e {
            rune::PopupEntry::Item(i) => Some(i.id().to_owned()),
            _ => None,
        })
        .collect()
}

pub(crate) fn pick(rt: &mut Runtime<AppState>, id: &str) {
    rt.click(&format!("context-menu-item-{id}"));
    rt.frame(1.0 / 60.0);
}

/// A fake backend that records every action it is sent, so tests can see what the UI asked for.
pub(crate) struct Recording {
    inner: FakeBackend,
    pub(crate) actions: Arc<Mutex<Vec<Action>>>,
}

impl Backend for Recording {
    fn snapshot(&self) -> Snapshot {
        self.inner.snapshot()
    }
    fn dispatch(&mut self, action: Action) {
        self.actions.lock().map(|mut log| log.push(action.clone())).ok();
        self.inner.dispatch(action);
    }
    fn catch_up(&mut self) {
        self.inner.catch_up();
    }
    fn can_dispatch(&self, count: usize) -> bool {
        self.inner.can_dispatch(count)
    }
    fn media(&self, mxc_url: &str) -> Media {
        self.inner.media(mxc_url)
    }
}

/// The app's own runtime (with its poll hook) over a recording fake backend.
pub(crate) fn recording_rt() -> (Runtime<AppState>, Arc<Mutex<Vec<Action>>>) {
    let actions = Arc::new(Mutex::new(Vec::new()));
    let state = AppState::new(Box::new(Recording { inner: FakeBackend::new(), actions: actions.clone() }));
    let mut rt = App::new(spec()).with_state(state).headless_runtime((1100.0, 720.0), Env::new(true, 2.0));
    rt.frame(0.0);
    (rt, actions)
}
