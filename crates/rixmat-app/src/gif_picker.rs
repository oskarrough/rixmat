//! `/gif <query>` in the composer: search off the UI thread, show a short pick
//! strip above the composer, send the chosen GIF as an attachment.

use crate::theme::Colors;
use crate::{AppState, pill_btn};
use rixmat_sdk::gif::{self, GifClient, GifResult};
use rixmat_sdk::{Action, AuthState};
use rune::tok::type_;
use rune::{El, row, spacer, text};
use std::sync::atomic::{AtomicU64, Ordering};

const PICKS: usize = 4;

/// The smallest valid GIF: one transparent pixel, sent for fake picks.
const PIXEL_GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

#[derive(Default)]
pub enum GifPicker {
    #[default]
    Closed,
    /// `id` tells this search's answer from a late one for an earlier search.
    Searching {
        id: u64,
        query: String,
    },
    Results(String, Vec<GifResult>),
}

/// Where a picked GIF goes, fixed at the pick: the download can land after the
/// person has moved to another room or signed in as someone else.
struct Target {
    user_id: String,
    room_id: String,
    thread_root: Option<String>,
}

impl AppState {
    /// Starts a search; without a live app handle (fake or headless) it answers with pretend GIFs.
    pub fn search_gifs(&mut self, query: &str) {
        let Some(handle) = self.handle.clone() else {
            self.gifs = GifPicker::Results(query.to_owned(), fake_results(query));
            return;
        };
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        self.gifs = GifPicker::Searching { id, query: query.to_owned() };
        let q = query.to_owned();
        gif::in_background(
            async move {
                let start = std::time::Instant::now();
                let result = GifClient::from_env().search(&q, PICKS, 0).await;
                rixmat_obs::record("gif_search", start.elapsed(), result.is_err());
                result.map(|r| (q, r))
            },
            move |result| handle.update(move |s: &mut AppState, _| s.gifs_found(id, result)),
        );
    }

    /// The answer to search `id`. Ignored, good or bad, once the picker closed
    /// or a newer search took over, so a late failure can't clear newer results.
    fn gifs_found(&mut self, id: u64, result: Result<(String, Vec<GifResult>), String>) {
        if !matches!(&self.gifs, GifPicker::Searching { id: open, .. } if *open == id) {
            return;
        }
        match result {
            Ok((q, results)) if results.is_empty() => {
                self.gifs = GifPicker::Closed;
                self.error = Some(format!("No GIFs found for “{q}”"));
            }
            Ok((q, results)) => self.gifs = GifPicker::Results(q, results),
            Err(e) => {
                self.gifs = GifPicker::Closed;
                self.error = Some(e);
            }
        }
    }

    fn pick_gif(&mut self, index: usize) {
        let GifPicker::Results(_, results) = std::mem::take(&mut self.gifs) else {
            return;
        };
        let (Some(gif), Some(room_id)) = (results.into_iter().nth(index), self.snap.active_room.clone())
        else {
            return;
        };
        let target = Target { user_id: self.snap.user_id.clone(), room_id, thread_root: None };
        let Some(handle) = self.handle.clone() else {
            return self.send_gif(target, gif, PIXEL_GIF.to_vec());
        };
        let url = gif.original_url.clone();
        gif::in_background(async move { GifClient::from_env().fetch_bytes(&url).await }, move |bytes| {
            handle.update(move |s: &mut AppState, _| match bytes {
                Ok(bytes) => s.send_gif(target, gif, bytes),
                Err(e) => s.error = Some(e),
            })
        });
    }

    /// Sends to the picked room and thread, unless the account that picked it is gone.
    fn send_gif(&mut self, target: Target, gif: GifResult, bytes: Vec<u8>) {
        if self.snap.auth != AuthState::SignedIn || self.snap.user_id != target.user_id {
            return;
        }
        let body = if gif.alt_text.is_empty() { gif.title.clone() } else { gif.alt_text.clone() };
        self.dispatch(Action::SendAttachment {
            room_id: target.room_id,
            filename: format!("{}.gif", gif.id),
            mime: "image/gif".into(),
            bytes,
            width: gif.width,
            height: gif.height,
            body,
            thread_root: target.thread_root,
        });
    }
}

fn fake_results(query: &str) -> Vec<GifResult> {
    ["dancing", "thumbs up", "mind blown", "high five"]
        .iter()
        .enumerate()
        .map(|(i, what)| GifResult {
            id: format!("fake{i}"),
            title: format!("{query} {what}"),
            alt_text: format!("{query} {what}"),
            preview_url: String::new(),
            original_url: String::new(),
            width: Some(480),
            height: Some(270),
            size: Some(PIXEL_GIF.len() as u64),
        })
        .collect()
}

/// The strip above the composer, or nothing while the picker is closed.
pub fn strip(s: &AppState, t: Colors) -> Option<El> {
    let bar = row().key("gif-strip").w_full().px(12.0).pt(10.0).gap(6.0).center_y();
    let close =
        pill_btn("gif-close", "Close", false, t).on_press(|s: &mut AppState| s.gifs = GifPicker::Closed);
    match &s.gifs {
        GifPicker::Closed => None,
        GifPicker::Searching { query: q, .. } => Some(
            bar.child(text(format!("Searching GIFs for “{q}”…")).font(type_::LABEL).color(t.text_secondary))
                .child(spacer())
                .child(close),
        ),
        GifPicker::Results(q, results) => {
            let mut bar = bar.child(text(format!("GIF · {q}")).font(type_::LABEL).color(t.text_secondary));
            for (i, gif) in results.iter().take(PICKS).enumerate() {
                bar = bar.child(
                    pill_btn(&format!("gif-pick-{i}"), &short(&gif.title), false, t)
                        .on_press(move |s: &mut AppState| s.pick_gif(i)),
                );
            }
            Some(bar.child(spacer()).child(close))
        }
    }
}

fn short(title: &str) -> String {
    const MAX: usize = 18;
    match title.char_indices().nth(MAX) {
        Some((cut, _)) => format!("{}…", title[..cut].trim_end()),
        None => title.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_answer_for_an_older_search_changes_nothing() {
        let mut s =
            AppState { gifs: GifPicker::Searching { id: 2, query: "dogs".into() }, ..AppState::default() };
        s.gifs_found(1, Err("GIF search failed: timed out".into()));
        assert!(matches!(&s.gifs, GifPicker::Searching { id: 2, .. }) && s.error.is_none());
        s.gifs_found(2, Ok(("dogs".into(), fake_results("dogs"))));
        s.gifs_found(1, Err("GIF search failed: timed out".into()));
        assert!(matches!(&s.gifs, GifPicker::Results(q, r) if q == "dogs" && r.len() == 4));
        assert!(s.error.is_none());
    }

    #[test]
    fn a_picked_gif_goes_where_it_was_picked_and_only_for_that_account() {
        let mut s = AppState::default();
        let gif = || fake_results("x").remove(0);
        let target = |user: &str| Target {
            user_id: user.into(),
            room_id: "r-maya".into(),
            thread_root: Some("m9".into()),
        };
        let before = s.snap.messages.len();
        s.send_gif(target("@someone-else:matrix.org"), gif(), PIXEL_GIF.to_vec());
        assert_eq!(s.snap.messages.len(), before, "another account's pick is dropped");

        let me = s.snap.user_id.clone();
        s.dispatch(Action::SelectRoom("r-general".into()));
        s.send_gif(target(&me), gif(), PIXEL_GIF.to_vec());
        let sent = s.snap.messages.last().map(|m| (m.room_id.as_str(), m.thread_root.as_deref()));
        assert_eq!(sent, Some(("r-maya", Some("m9"))));
    }
}
