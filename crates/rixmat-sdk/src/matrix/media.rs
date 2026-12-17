//! Timeline attachments. Projection notes each file's source
//! (keys included, for encrypted rooms); the UI asks by mxc URL and gets the
//! decrypted bytes once a background download lands. Bytes stay in memory
//! for the session.

use crate::Media;
use matrix_sdk::{
    Client,
    media::{MediaFormat, MediaRequestParameters},
    ruma::{OwnedMxcUri, events::room::MediaSource},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::mpsc;

/// Stop keeping new files once this much is cached; they download again on the next ask.
const CACHE_BYTES: usize = 256 * 1024 * 1024;

pub(super) enum Request {
    Fetch(String),
    /// A download finished; republish so the UI looks again.
    Landed,
}

pub(super) struct MediaStore {
    sources: Mutex<HashMap<String, MediaSource>>,
    files: Mutex<HashMap<String, Media>>,
    requests: mpsc::UnboundedSender<Request>,
}

impl MediaStore {
    pub(super) fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<Request>) {
        let (requests, rx) = mpsc::unbounded_channel();
        let store = Self { sources: Mutex::default(), files: Mutex::default(), requests };
        (Arc::new(store), rx)
    }

    /// Remembers how to download a file and returns its mxc URL.
    pub(super) fn note(&self, source: &MediaSource) -> String {
        let mxc_url = match source {
            MediaSource::Plain(uri) => uri.to_string(),
            MediaSource::Encrypted(file) => file.url.to_string(),
        };
        let mut sources = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        sources.entry(mxc_url.clone()).or_insert_with(|| source.clone());
        mxc_url
    }

    /// The file so far, asking the actor to download it the first time.
    pub(super) fn get(&self, mxc_url: &str) -> Media {
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(media) = files.get(mxc_url) {
            return media.clone();
        }
        files.insert(mxc_url.to_owned(), Media::Loading);
        let _ = self.requests.send(Request::Fetch(mxc_url.to_owned()));
        Media::Loading
    }

    /// Downloads and decrypts `mxc_url` off the actor loop.
    pub(super) fn fetch(self: &Arc<Self>, client: &Client, mxc_url: String) {
        let source = self
            .sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&mxc_url)
            .cloned()
            .unwrap_or_else(|| MediaSource::Plain(OwnedMxcUri::from(mxc_url.as_str())));
        let (store, client) = (self.clone(), client.clone());
        tokio::spawn(async move {
            let request = MediaRequestParameters { source, format: MediaFormat::File };
            let media = match client.media().get_media_content(&request, true).await {
                Ok(bytes) => Media::Ready(bytes.into()),
                Err(e) => {
                    tracing::warn!("Cannot download media: {e}");
                    Media::Failed("Cannot download file".into())
                }
            };
            store.land(mxc_url, media);
        });
    }

    fn land(&self, mxc_url: String, media: Media) {
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        let held: usize = files.values().map(size).sum();
        if held + size(&media) > CACHE_BYTES {
            files.retain(|_, m| !matches!(m, Media::Ready(_)));
        }
        files.insert(mxc_url, media);
        drop(files);
        let _ = self.requests.send(Request::Landed);
    }

    /// Forgets everything, as on sign-out.
    pub(super) fn clear(&self) {
        self.sources.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.files.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

fn size(media: &Media) -> usize {
    match media {
        Media::Ready(bytes) => bytes.len(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_and_serves_what_landed() {
        let (store, mut rx) = MediaStore::new();
        assert_eq!(store.get("mxc://a/b"), Media::Loading);
        assert_eq!(store.get("mxc://a/b"), Media::Loading);
        assert!(matches!(rx.try_recv(), Ok(Request::Fetch(u)) if u == "mxc://a/b"));
        assert!(rx.try_recv().is_err());
        store.land("mxc://a/b".into(), Media::Ready(Arc::from(&b"gif"[..])));
        assert!(matches!(rx.try_recv(), Ok(Request::Landed)));
        assert_eq!(store.get("mxc://a/b"), Media::Ready(Arc::from(&b"gif"[..])));
        store.clear();
        assert_eq!(store.get("mxc://a/b"), Media::Loading);
    }
}
