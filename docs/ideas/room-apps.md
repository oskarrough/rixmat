# Room apps (rough idea, parked)

Malleable software: let people build small apps on the data in a room. The example that started it: pull every YouTube link out of a room and make a player from them.

Nothing here is designed or decided. It waits until the chat basics are done.

## What we'd expose, in order

1. **Room as data.** A small read API over one room: messages, links, media, reactions, members, live as they arrive. It runs inside the client, because in an encrypted room only the client can read the messages. A bot or a server can't.
2. **Lenses.** Saved views over that data with built-in renderers: list, gallery, table, player. The YouTube example is a lens: filter links to YouTube, render as a queue. No code. We'd build the first few ourselves on the same API to prove it.
3. **Scripts.** When a lens isn't enough: a sandboxed script that reads the room data and returns a declarative view. One permission prompt per capability (read this room, send as me, reach the network). This is also what an LLM would write for you from a sentence.
4. **Sharing.** The app's definition lives in the room, so everyone there gets it, or in your account if it's private.

## Matrix widgets

The existing standard, but a widget is a web page in an iframe. Treat them as a compatibility layer later, not the foundation: they need an embedded browser and can't use our native UI.

## Open questions

- Playing YouTube needs an embedded web view. Rune can host a platform view (`El::native_view`) and has `El::video` behind its `media` feature; nobody has checked what either takes on Linux.
- A lens over "every link in the room" needs the whole history, so back-pagination and a local index come first. Message search needs the same index.
- Which script runtime (JS, Lua, WASM), and how a script describes a view.
- Where an app shows up: a tab in the room, a side panel, a popout.
