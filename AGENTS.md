# RIXMAT

- Design compass: Zed-neat, Slack-friendly, fast; small composable primitives, no fluff. Settings is the one full overlay; everything else stays inline.
- Rune at the pinned rev: `on_submit` handlers take `(&mut S, &mut Tx)`, cross-axis centring is `items_center()`, and headless tests should drive the UI with `Runtime::click(key)`, since mutating `rt.state` directly doesn't rerun the view; look methods up in Rune's `docs/api-index.md` before guessing.
- Keep the Matrix actor spawn non-generic inside rixmat-sdk (recursion_limit 256): a generic spawn compiled in tests but overflowed Rust’s default query depth when a separate binary called MatrixBackend::new.
- `rune::is_headless()` and `rune::extra_args()` work before `run`; the app uses them to force `FakeBackend` for `--snap`/`--scene` and to read `--fake`, and bridges `MatrixBackend` through `App::new(spec).handle()` + `.init(..)`.
- `scripts/dev-server.sh` runs a local Tuwunel with login rate limits off; `tests/live_dev_server.rs` in rixmat-sdk holds ignored end-to-end checks against it (sign-in/restore/sign-out, and alice+bob in an encrypted room), needing users alice and bob with password `secret123`. `MatrixBackend::with_data_dir` runs two accounts in one process. Run `scripts/dev-server.sh reset` afterwards.
- Feature flags flip in one place, `Snapshot::toggle_feature`; the live `Views::toggled` only follows up with side effects. Failed live actions land in `Snapshot::last_error`, never only in logs.
- `SyncService::stop` can sit in a 30 s long-poll; it is bounded to 3 s, and live views must be dropped before it.
- Colours come from `theme::resolve` once at the view root as `theme::Colors` (derefs to Rune's `tok::Theme`); views take `t: Colors` and use `t.accent`/`t.on_accent`/`t.danger`, never `tok::accent` or `Color::WHITE` on accent fills.
- `AppSpec::on_key` only runs in `App::new(spec()).headless_runtime(..)`, not `Runtime::new`; key tests (Cmd-K) need the former. `Runtime::paste` into a single-line field drops newlines, so pasted-text parsers must not rely on lines.
- Prefs persist only when `AppState::prefs_path` is set (live `main`); change features through `AppState::toggle` and themes through `set_theme` so they save.
- Popouts are shared windows keyed `popout:<room>` / `popout-thread:<root>`; each dispatches `Action::Pin` so the live backend keeps that timeline loaded after the main window moves on, and unpins on close. Image bytes come from `Backend::media(mxc)`, which starts the download (decrypting via the source noted at projection) and wakes the UI when it lands.
- Don't share one `CARGO_TARGET_DIR` between jj workspaces of this repo: Cargo hashes workspace members by relative path, so another checkout's build makes yours look `Fresh` with stale code.
- Run `./scripts/check.sh` (fmt, clippy `-D warnings` with `[workspace.lints]`, tests) before committing; `unwrap`/`expect`/`dbg!` are denied outside tests.
- Live views publish through `Feed`s (a `watch` value per task plus one shared `Notify`), never a queue of full snapshots; build every timeline through `Views::live`. Local echoes carry `Message::pending`/`failed`; check `Message::acknowledged()` before anything needs a real event ID (threads, reactions).
- Anything account-local in `AppState` (drafts, inputs, errors, decoded images, popouts) must be reset in `AppState::forget_account`, which runs on sign-out or account change. Background work that finishes later (GIF downloads, searches) captures its target and request ID up front and drops a stale answer.
- Markdown styles come from `Kit::from_palette` on the resolved theme in `media::markdown`, so they follow theme changes.
- In headless Rune tests, assert focus with `Runtime::presented_focus_key()` after a frame; `focused_key()` is only available to Rune’s own test harness.
- `rixmat-obs` keeps only structured tracing events (`cat`/`op`/`msg` literal labels, `error` redacted); free-form messages and Debug fields are discarded.
