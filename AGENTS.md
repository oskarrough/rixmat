# RIXMAX

- Rune at the pinned rev: `on_submit` handlers take `(&mut S, &mut Tx)`, cross-axis centring is `items_center()`, and headless tests should drive the UI with `Runtime::click(key)`, since mutating `rt.state` directly doesn't rerun the view; look methods up in Rune's `docs/api-index.md` before guessing.
- Keep the Matrix actor spawn non-generic inside rixmax-sdk (recursion_limit 256): a generic spawn compiled in tests but overflowed Rust’s default query depth when a separate binary called MatrixBackend::new.
