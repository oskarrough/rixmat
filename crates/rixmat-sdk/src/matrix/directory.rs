//! Public room directories, kept per server and search for the session, page by page.

use crate::{Directory, DirectoryQuery, PublicRoom};
use matrix_sdk::{
    Client,
    ruma::{
        ServerName, UInt,
        api::client::directory::get_public_rooms_filtered,
        directory::{Filter, PublicRoomsChunk},
    },
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::mpsc;

const PAGE: u32 = 20;

/// One server's search: what landed, and where its next page starts.
#[derive(Default)]
struct Entry {
    shown: Directory,
    next: Option<String>,
    pages: usize,
}

type Key = (String, String);

pub(super) enum Request {
    Fetch {
        key: Key,
        since: Option<String>,
    },
    /// A page arrived; republish so the UI looks again.
    Landed,
}

pub(super) struct DirectoryStore {
    found: Mutex<HashMap<Key, Entry>>,
    requests: mpsc::UnboundedSender<Request>,
}

impl DirectoryStore {
    pub(super) fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<Request>) {
        let (requests, rx) = mpsc::unbounded_channel();
        (Arc::new(Self { found: Mutex::default(), requests }), rx)
    }

    /// The rooms so far, asking for the first page, or the next while fewer pages than wanted are in.
    pub(super) fn get(&self, query: &DirectoryQuery) -> Directory {
        let key = (query.server.trim().to_owned(), query.filter.trim().to_owned());
        let mut found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let fresh = !found.contains_key(&key);
        let entry = found.entry(key.clone()).or_default();
        let short = entry.pages < query.pages.max(1);
        let wants_more = !fresh && short && entry.next.is_some() && !entry.shown.loading;
        if (fresh || wants_more) && entry.shown.error.is_none() {
            entry.shown.loading = true;
            let _ = self.requests.send(Request::Fetch { key, since: entry.next.clone() });
        }
        entry.shown.clone()
    }

    pub(super) fn fetch(self: &Arc<Self>, client: &Client, key: Key, since: Option<String>) {
        let (store, client) = (self.clone(), client.clone());
        tokio::spawn(async move {
            let page = page(&client, &key, since).await;
            store.land(key, page);
        });
    }

    fn land(&self, key: Key, page: Result<(Vec<PublicRoom>, Option<String>), String>) {
        let mut found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = found.entry(key).or_default();
        entry.shown.loading = false;
        match page {
            Ok((rooms, next)) => {
                entry.shown.rooms.extend(rooms);
                entry.pages += 1;
                entry.shown.more = next.is_some();
                entry.next = next;
            }
            Err(e) => entry.shown.error = Some(e),
        }
        drop(found);
        let _ = self.requests.send(Request::Landed);
    }

    pub(super) fn clear(&self) {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

async fn page(
    client: &Client,
    (server, filter): &Key,
    since: Option<String>,
) -> Result<(Vec<PublicRoom>, Option<String>), String> {
    let mut request = get_public_rooms_filtered::v3::Request::new();
    if !server.is_empty() {
        request.server =
            Some(ServerName::parse(server).map_err(|_| format!("{server} isn't a server name"))?);
    }
    request.limit = Some(UInt::from(PAGE));
    request.since = since;
    let mut search = Filter::new();
    search.generic_search_term = (!filter.is_empty()).then(|| filter.clone());
    request.filter = search;
    let start = std::time::Instant::now();
    let result = client.public_rooms_filtered(request).await;
    rixmat_obs::record("public_rooms", start.elapsed(), result.is_err());
    let response = result.map_err(|_| {
        tracing::debug!(cat = "matrix", op = "public_rooms", msg = "directory failed");
        if server.is_empty() {
            "Cannot load the room directory".to_owned()
        } else {
            format!("Cannot load {server}'s room directory")
        }
    })?;
    Ok((response.chunk.into_iter().map(room).collect(), response.next_batch))
}

fn room(chunk: PublicRoomsChunk) -> PublicRoom {
    let alias = chunk.canonical_alias.map(|a| a.to_string());
    let name = chunk.name.or_else(|| alias.clone()).unwrap_or_else(|| chunk.room_id.to_string());
    PublicRoom {
        id: chunk.room_id.to_string(),
        name,
        alias,
        topic: chunk.topic.unwrap_or_default(),
        members: chunk.num_joined_members.into(),
        avatar_url: chunk.avatar_url.map(|u| u.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_per_page_and_serves_what_landed() {
        let (store, mut rx) = DirectoryStore::new();
        let query = DirectoryQuery { server: String::new(), filter: "rust".into(), pages: 1 };
        assert!(store.get(&query).loading);
        assert!(store.get(&query).loading);
        assert!(matches!(rx.try_recv(), Ok(Request::Fetch { since: None, .. })));
        assert!(rx.try_recv().is_err());
        let one = PublicRoom { id: "!a:x".into(), ..Default::default() };
        store.land((String::new(), "rust".into()), Ok((vec![one], Some("t1".into()))));
        assert!(matches!(rx.try_recv(), Ok(Request::Landed)));
        let shown = store.get(&query);
        assert!(!shown.loading && shown.more && shown.rooms.len() == 1);
        assert!(rx.try_recv().is_err(), "one page is all that was asked for");
        store.get(&DirectoryQuery { pages: 2, ..query });
        assert!(matches!(rx.try_recv(), Ok(Request::Fetch { since: Some(t), .. }) if t == "t1"));
    }
}
