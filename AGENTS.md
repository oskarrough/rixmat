# RIXMAX

- Rune at the pinned rev: `on_submit` handlers take `(&mut S, &mut Tx)`, cross-axis centring is `items_center()`, and headless tests should drive the UI with `Runtime::click(key)`, since mutating `rt.state` directly doesn't rerun the view; look methods up in Rune's `docs/api-index.md` before guessing.
- Keep the Matrix actor spawn non-generic inside rixmax-sdk (recursion_limit 256): a generic spawn compiled in tests but overflowed Rust’s default query depth when a separate binary called MatrixBackend::new.
- `rune::is_headless()` and `rune::extra_args()` work before `run`; the app uses them to force `FakeBackend` for `--snap`/`--scene` and to read `--fake`, and bridges `MatrixBackend` through `App::new(spec).handle()` + `.init(..)`.
- `scripts/dev-server.sh` runs a local Tuwunel; `tests/live_dev_server.rs` in rixmax-sdk is an ignored end-to-end sign-in/restore/sign-out check against it (set `XDG_DATA_HOME` to a temp dir).
