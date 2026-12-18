RIXMAT is a desktop chat client app for Matrix, written in Rust. It aims to be as neat, friendly and quick.

It is very much vibe coded with good intentions. There are no published releases to download yet. To try it today, you'll have to install rust.

I'm not quite sure where this is going, if anywhere, but I just got so frustrated with the other clients available. This one is not any better either yet, and not contributing to existing failures could also be seen as a failure. In any case, here we are.

## Sign in with a real account

```sh
cargo run
```

Leave the homeserver as `matrix.org` and click "Sign in in browser". 

## Try it with pretend data

```sh
cargo run -- --fake
```

The first build takes a while because the dependencies are built optimised; after that it's fast.

You get a few made-up rooms and messages. Everything works, nothing leaves your computer and nothing is saved.

## Contributing

A local test server, live tests, logs, screenshots without a window and where things are saved: [docs/development.md](docs/development.md).
