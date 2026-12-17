//! Link previews from the homeserver's `preview_url`, kept per URL for the session.

use crate::{LinkPreview, Preview};
use matrix_sdk::Client;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::mpsc;

pub(super) enum Request {
    Fetch(String),
    /// A preview arrived; republish so the UI looks again.
    Landed,
}

pub(super) struct PreviewStore {
    found: Mutex<HashMap<String, Preview>>,
    requests: mpsc::UnboundedSender<Request>,
}

impl PreviewStore {
    pub(super) fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<Request>) {
        let (requests, rx) = mpsc::unbounded_channel();
        (Arc::new(Self { found: Mutex::default(), requests }), rx)
    }

    /// The preview so far, asking the actor to fetch it the first time.
    pub(super) fn get(&self, url: &str) -> Preview {
        let mut found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(preview) = found.get(url) {
            return preview.clone();
        }
        found.insert(url.to_owned(), Preview::Loading);
        let _ = self.requests.send(Request::Fetch(url.to_owned()));
        Preview::Loading
    }

    pub(super) fn fetch(self: &Arc<Self>, client: &Client, url: String) {
        let (store, client) = (self.clone(), client.clone());
        tokio::spawn(async move {
            let preview = match client.media().get_media_preview(&url, None).await {
                Ok(Some(raw)) => serde_json::from_str(raw.get())
                    .ok()
                    .and_then(|data| LinkPreview::from_open_graph(&data))
                    .map_or(Preview::Unavailable, Preview::Ready),
                Ok(None) => Preview::Unavailable,
                Err(_) => {
                    tracing::debug!(cat = "matrix", op = "preview_url", msg = "no preview");
                    Preview::Unavailable
                }
            };
            store.land(url, preview);
        });
    }

    fn land(&self, url: String, preview: Preview) {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).insert(url, preview);
        let _ = self.requests.send(Request::Landed);
    }

    /// Forgets everything, as on sign-out.
    pub(super) fn clear(&self) {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_and_serves_what_landed() {
        let (store, mut rx) = PreviewStore::new();
        assert_eq!(store.get("https://a.org"), Preview::Loading);
        assert_eq!(store.get("https://a.org"), Preview::Loading);
        assert!(matches!(rx.try_recv(), Ok(Request::Fetch(u)) if u == "https://a.org"));
        assert!(rx.try_recv().is_err());
        store.land("https://a.org".into(), Preview::Unavailable);
        assert!(matches!(rx.try_recv(), Ok(Request::Landed)));
        assert_eq!(store.get("https://a.org"), Preview::Unavailable);
        store.clear();
        assert_eq!(store.get("https://a.org"), Preview::Loading);
    }
}
