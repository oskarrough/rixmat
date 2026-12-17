# RIXMAT

RIXMAT is a desktop chat app for Matrix, written in Rust. It aims to be as neat as Zed, as friendly as Slack, and quick to respond.

You need Rust. The first build takes a while because the dependencies are built optimised; after that it's fast.

## Try it with pretend data

```sh
cargo run -- --fake
```

You get a few made-up rooms and messages. Everything works, nothing leaves your computer and nothing is saved.

## Sign in with a real account

```sh
cargo run
```

Leave the homeserver as `matrix.org` and click "Sign in in browser". RIXMAT remembers you until you click "Sign out". Press Ctrl-K (⌘K on a Mac) to jump to a room or run an action.

## Check a change

```sh
./scripts/check.sh
```

Formatting, lints and every test. It has to pass before a change goes in.

## More

A local test server, live tests, logs, screenshots without a window and where things are saved: [docs/development.md](docs/development.md).
