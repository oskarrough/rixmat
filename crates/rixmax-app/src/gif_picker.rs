//! `/gif <query>` in the composer: search off the UI thread, show a short pick
//! strip above the composer, send the chosen GIF as an attachment.

use crate::{AppState, pill_btn};
use rixmax_sdk::Action;
use rixmax_sdk::gif::{self, GifClient, GifResult};
use rune::tok::{Theme, type_};
use rune::{El, row, spacer, text};

const PICKS: usize = 4;

/// The smallest valid GIF: one transparent pixel, sent for fake picks.
const PIXEL_GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

#[derive(Default)]
pub enum GifPicker {
    #[default]
    Closed,
    Searching(String),
    Results(String, Vec<GifResult>),
}

impl AppState {
    /// Starts a search; without a live app handle (fake or headless) it answers with pretend GIFs.
    pub fn search_gifs(&mut self, query: &str) {
        let Some(handle) = self.handle.clone() else {
            self.gifs = GifPicker::Results(query.to_owned(), fake_results(query));
            return;
        };
        self.gifs = GifPicker::Searching(query.to_owned());
        let q = query.to_owned();
        gif::in_background(
            async move { GifClient::from_env().search(&q, PICKS, 0).await.map(|r| (q, r)) },
            move |result| {
                handle.update(move |s: &mut AppState, _| match result {
                    Ok((q, results)) if matches!(&s.gifs, GifPicker::Searching(open) if *open == q) => {
                        if results.is_empty() {
                            s.gifs = GifPicker::Closed;
                            s.error = Some(format!("No GIFs found for “{q}”"));
                        } else {
                            s.gifs = GifPicker::Results(q, results);
                        }
                    }
                    Ok(_) => (),
                    Err(e) => {
                        s.gifs = GifPicker::Closed;
                        s.error = Some(e);
                    }
                })
            },
        );
    }

    fn pick_gif(&mut self, index: usize) {
        let GifPicker::Results(_, results) = std::mem::take(&mut self.gifs) else {
            return;
        };
        let Some(gif) = results.into_iter().nth(index) else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return self.send_gif(gif, PIXEL_GIF.to_vec());
        };
        let url = gif.original_url.clone();
        gif::in_background(async move { GifClient::from_env().fetch_bytes(&url).await }, move |bytes| {
            handle.update(move |s: &mut AppState, _| match bytes {
                Ok(bytes) => s.send_gif(gif, bytes),
                Err(e) => s.error = Some(e),
            })
        });
    }

    fn send_gif(&mut self, gif: GifResult, bytes: Vec<u8>) {
        let Some(room_id) = self.snap.active_room.clone() else {
            return;
        };
        let body = if gif.alt_text.is_empty() { gif.title.clone() } else { gif.alt_text.clone() };
        self.dispatch(Action::SendAttachment {
            room_id,
            filename: format!("{}.gif", gif.id),
            mime: "image/gif".into(),
            bytes,
            width: gif.width,
            height: gif.height,
            body,
            thread_root: None,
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
pub fn strip(s: &AppState, t: Theme, dark: bool) -> Option<El> {
    let bar = row().key("gif-strip").w_full().px(12.0).pt(10.0).gap(6.0).center_y();
    let close = pill_btn("gif-close", "Close", false, t, dark)
        .on_press(|s: &mut AppState| s.gifs = GifPicker::Closed);
    match &s.gifs {
        GifPicker::Closed => None,
        GifPicker::Searching(q) => Some(
            bar.child(text(format!("Searching GIFs for “{q}”…")).font(type_::LABEL).color(t.text_secondary))
                .child(spacer())
                .child(close),
        ),
        GifPicker::Results(q, results) => {
            let mut bar = bar.child(text(format!("GIF · {q}")).font(type_::LABEL).color(t.text_secondary));
            for (i, gif) in results.iter().take(PICKS).enumerate() {
                bar = bar.child(
                    pill_btn(&format!("gif-pick-{i}"), &short(&gif.title), false, t, dark)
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
