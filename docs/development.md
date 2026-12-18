# Development

## Local test server

A throwaway Matrix server (Tuwunel) on `http://127.0.0.1:6167`. Needs `podman` or `docker`.

```sh
scripts/dev-server.sh start
scripts/dev-server.sh user alice secret123
scripts/dev-server.sh user bob secret123
```

In RIXMAT, type `http://127.0.0.1:6167` as the homeserver, click "Use password (local dev)" and sign in as `alice` / `secret123`. Users are `@alice:localhost` and so on.

```sh
scripts/dev-server.sh stop     # stop, keep accounts
scripts/dev-server.sh reset    # stop and delete everything
scripts/dev-server.sh logs     # follow its output
```

## Live tests

With the server running and both `alice` and `bob` made:

```sh
XDG_DATA_HOME=$(mktemp -d) cargo test -p rixmat-sdk --test live_dev_server -- --ignored --test-threads 1
scripts/dev-server.sh reset
```

Without a system keyring, add `RIXMAT_INSECURE_SESSION_FILE=1`.

## Where things are saved

- Sign-in: Keychain on a Mac, the system keyring on Linux. On WSL, Windows encrypts it with DPAPI, which needs Windows PowerShell under `/mnt/c` and WSL interop.
- No password store at all: run with `RIXMAT_INSECURE_SESSION_FILE=1` to keep the sign-in as a plain file.
- Messages, prefs (theme and Debug inspector) and logs: `~/.local/share/rixmat`. Sign out and delete it to start fresh. `--fake` never saves.

## GIFs

`/gif cats` opens the picker. Without `GIPHY_API_KEY` it searches through Raycast's proxy; set it to search Giphy directly.

## Themes

In Ctrl-K, `!theme` switches themes. Paste RIXMAT theme JSON, a Zed theme file or an Omarchy `colors.toml` to import one; "Copy theme" copies the current one. In Settings > Appearance, New theme copies the theme you are on into one you can edit. A theme is three colours per appearance:

```json
{"version":1,"name":"Dusk","dark":{"bg":"#1e1e2e","fg":"#cdd6f4","accent":"#89b4fa"}}
```

Add `"light"` beside `"dark"` to follow the system appearance.

## Logs

Logs and crash reports stay on your computer. With the Debug inspector on in Settings → Advanced, the app shows memory, threads and frame times. Needs `jq`:

```sh
./scripts/logs.sh errors     # failures
./scripts/logs.sh slow 50    # work over 50 ms (default 100)
./scripts/logs.sh crashes
./scripts/logs.sh summary    # per-minute timings
./scripts/logs.sh tail
```

## Screenshots without a window

`./scripts/snap.sh` saves every scene to `snaps/`. One at a time:

```sh
cargo run -- --snap snaps/default.png
cargo run -- --snap snaps/signin.png --scene signin
```

Scenes: `settings`, `appearance`, `advanced`, `palette`, `paper`, `sas`, `gif`, `debug`, `signin`, `signin-password`, `signin-keyring`, `signing-in`. They always use pretend data.
