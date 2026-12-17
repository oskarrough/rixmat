# RIXMAX

- Design compass: Zed-neat, Slack-friendly, fast; small composable primitives, no fluff, no modals.
- Rune at the pinned rev: `on_submit` handlers take `(&mut S, &mut Tx)`, cross-axis centring is `items_center()`, and headless tests should drive the UI with `Runtime::click(key)`, since mutating `rt.state` directly doesn't rerun the view; look methods up in Rune's `docs/api-index.md` before guessing.
- Keep the Matrix actor spawn non-generic inside rixmax-sdk (recursion_limit 256): a generic spawn compiled in tests but overflowed Rust’s default query depth when a separate binary called MatrixBackend::new.
- `rune::is_headless()` and `rune::extra_args()` work before `run`; the app uses them to force `FakeBackend` for `--snap`/`--scene` and to read `--fake`, and bridges `MatrixBackend` through `App::new(spec).handle()` + `.init(..)`.
- `scripts/dev-server.sh` runs a local Tuwunel with login rate limits off; `tests/live_dev_server.rs` in rixmax-sdk holds ignored end-to-end checks against it (sign-in/restore/sign-out, and alice+bob in an encrypted room), needing users alice and bob with password `secret123`. `MatrixBackend::with_data_dir` runs two accounts in one process. Run `scripts/dev-server.sh reset` afterwards.
- Feature flags flip in one place, `Snapshot::toggle_feature`; the live `Views::toggled` only follows up with side effects. Failed live actions land in `Snapshot::last_error`, never only in logs.
- `SyncService::stop` can sit in a 30 s long-poll; it is bounded to 3 s, and live views must be dropped before it.
- Popouts are shared windows keyed `popout:<room>` / `popout-thread:<root>`; each dispatches `Action::Pin` so the live backend keeps that timeline loaded after the main window moves on, and unpins on close. Image bytes come from `Backend::media(mxc)`, which starts the download (decrypting via the source noted at projection) and wakes the UI when it lands.
- Don't share one `CARGO_TARGET_DIR` between jj workspaces of this repo: Cargo hashes workspace members by relative path, so another checkout's build makes yours look `Fresh` with stale code.
