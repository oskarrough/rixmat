# RIXMAT

A desktop chat app for Matrix.

You need Rust installed. Every command below runs from this folder.

## 1. Try it with pretend data

No account and no internet needed. Nothing is saved.

```sh
cargo run -- --fake
```

You get a few made-up rooms and messages. Everything you click works, but nothing leaves your computer.

## 2. Use a test server on your own computer

Good for trying real sign-in without touching a real account. You need `podman` or `docker`.

Start the test server and make an account on it:

```sh
scripts/dev-server.sh start
scripts/dev-server.sh user alice secret123
```

Make a second one, say `bob`, to invite and chat with yourself.

Start RIXMAT:

```sh
cargo run
```

On the sign-in screen:

1. Type `http://127.0.0.1:6167` in the Homeserver box.
2. Click "Use password (local dev)".
3. Enter `alice` and `secret123`, then click "Sign in".

When you're done:

```sh
scripts/dev-server.sh stop     # stop the server, keep its accounts
scripts/dev-server.sh reset    # stop it and delete everything on it
```

## 3. Use your matrix.org account

```sh
cargo run
```

Leave the Homeserver box as `matrix.org` and click "Sign in in browser". Your browser opens matrix.org's sign-in page. Sign in there, then come back to RIXMAT.

RIXMAT remembers you next time. Click "Sign out" at the top right to forget you.

Your sign-in is kept in Keychain on a Mac or the system keyring on Linux. On WSL, Windows encrypts it with your Windows account (DPAPI). This needs Windows PowerShell under `/mnt/c` and WSL interoperability, but no Linux keyring. Messages live in `~/.local/share/rixmat`. Sign out and delete that folder to start fresh. On a computer without a password store, start RIXMAT with `RIXMAT_INSECURE_SESSION_FILE=1` to keep the sign-in in that folder as plain text.

## Using it

- The buttons at the top turn Spaces, Invites, Threads, the Verify banner and Debug on and off.
- The `+` next to "Rooms" makes a room (encrypted unless you untick it) or a space.
- Type a Matrix ID like `@bob:localhost` in the Invite box at the top of a room and press Enter.
- Messages show **bold**, *italic*, lists and links. Links open in your browser, and only `https://` ones.
- Pictures and GIFs show right in the conversation, and GIFs move. Times are in your own time zone.
- Click `+👍` under a message to react, or a reaction to add or take back yours.
- Your own message says "Sending…" until the server has it, and "Not sent" in red if it never got there. You can't react to it or reply in a thread until it's sent.
- "Pop out" at the top of a room or a thread opens it in its own window. It keeps showing that room while you move around in the main window, and has its own message box.
- When a direct message or a mention arrives in a room you're not looking at, your computer shows a notification. Click it to open that room.
- Type `/gif cats` and press Enter to pick a GIF. Set `GIPHY_API_KEY` to search Giphy directly.
- With Debug on, click a message to see the raw event.
- Press Ctrl-K (⌘K on a Mac), or click "Search" at the top, to jump to a room, space or person, or run an action. Start with `#` for rooms and spaces, `@` for people, `!` for actions. Arrow keys pick, Enter runs, Escape closes.
- Type `!theme` in it to switch themes. To import one, paste a theme into the box: RIXMAT's own JSON, a Zed theme file, or an Omarchy `colors.toml`. "Copy theme JSON" copies the current one to share.

A theme is three colours per appearance; RIXMAT works out the rest and keeps text readable:

```json
{"version":1,"name":"Dusk","dark":{"bg":"#1e1e2e","fg":"#cdd6f4","accent":"#89b4fa"}}
```

Add a `"light"` variant beside `"dark"` to follow the system appearance. Your theme and which panels are on are saved in `~/.local/share/rixmat/prefs.json`; `--fake` never saves.

## Checking a change

```sh
./scripts/check.sh
```

This checks the formatting, runs the linter (`unwrap`, `expect` and `dbg!` aren't allowed outside tests) and runs every test. It has to pass before a change goes in.

## Checking it against the test server

With the server running and both `alice` and `bob` made (password `secret123`):

```sh
cargo test -p rixmat-sdk --test live_dev_server -- --ignored --test-threads 1
scripts/dev-server.sh reset
```

## Local logs

In the live app, turn on Debug to see memory use, threads and frame times above the conversation. Logs and crash reports stay on your computer.

Run `./scripts/logs.sh errors` to see failures or `./scripts/logs.sh slow 50` to find work that took over 50 milliseconds. Use `crashes` for crash reports, `summary` for minute-by-minute timings or `tail` to watch new entries. These commands need `jq`.

## Screenshots without a window

Run `./scripts/snap.sh` to save all nine screenshots in `snaps/`, or pick one:

```sh
cargo run -- --snap snaps/default.png
cargo run -- --snap snaps/signin.png --scene signin
```

Other scenes: `palette`, `paper`, `debug`, `sas`, `minimal`, `signin-password`, `signin-keyring`, `signing-in`. These always use pretend data.
