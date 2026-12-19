//! One stream across the account. Only a press requests the full attachment.
use crate::{
    attachments::size_label,
    link_preview::PLAY,
    state::AppState,
    theme::Colors,
    view::controls::{Look, button},
};
use rixmat_sdk::{Clip, Media, Message, MessageKind};
use rune::{
    Cursor, El, Icon, MediaStream, Player, PlayerState, SurfaceFit, Tx, WakeKey, col, el, icon, row, text,
    tok::radius,
};
use rune_kit::{ControlSize, Kit, PaletteSeed, Slider};
use std::time::Duration;

static PAUSE: Icon =
    Icon { name: "pause", view: 20.0, body: r#"<path d="M5 4h3v12H5zM12 4h3v12h-3z" fill="currentColor"/>"# };

pub(crate) struct Playback {
    id: String,
    window: String,
    player: Option<Player>,
    next_tick: f64,
}

impl Drop for Playback {
    fn drop(&mut self) {
        if let Some(player) = &self.player {
            player.pause();
        }
    }
}

impl AppState {
    fn toggle_clip(&mut self, id: &str, tx: &Tx) {
        if let Some(playback) = self.playback.as_ref().filter(|p| p.id == id) {
            match &playback.player {
                None => self.playback = None,
                Some(player) if player.is_playing() => player.pause(),
                Some(player) => player.play(),
            }
        } else {
            self.playback = Some(Playback {
                id: id.into(),
                window: tx.window_key().unwrap_or("main").into(),
                player: None,
                next_tick: 0.0,
            });
            self.refresh_playback();
        }
    }

    pub(crate) fn refresh_playback(&mut self) {
        let Some(p) = &self.playback else { return };
        let message = if p.window == "main" {
            self.snap.messages.iter().find(|m| {
                m.id == p.id
                    && Some(&m.room_id) == self.snap.active_room.as_ref()
                    && (m.thread_root.is_none() || m.thread_root == self.snap.active_thread)
            })
        } else {
            self.popout_messages(&p.window).0.into_iter().find(|m| m.id == p.id)
        };
        let (clip, video) = match message.map(|m| &m.kind) {
            Some(MessageKind::Video { clip, .. }) => (clip, true),
            Some(MessageKind::Audio(clip)) => (clip, false),
            _ => {
                self.playback = None;
                return;
            }
        };
        if p.player.is_some() {
            return;
        }
        match self.backend.media(&clip.mxc_url) {
            Media::Loading => (),
            Media::Failed(e) => {
                self.error = Some(e);
                self.playback = None;
            }
            Media::Ready(bytes) => {
                let guess = mime_guess::from_path(&clip.filename);
                let mime =
                    clip.mime.as_deref().or_else(|| guess.first_raw()).unwrap_or("application/octet-stream");
                let ext = mime_guess::get_mime_extensions_str(mime)
                    .and_then(|e| e.first())
                    .copied()
                    .unwrap_or_default();
                let stream = MediaStream::from_bytes(bytes, mime, ext);
                let player = if video { Player::stream(stream) } else { Player::audio_stream(stream) };
                player.set_muted(false);
                player.play();
                if let Some(p) = &mut self.playback {
                    p.player = Some(player);
                }
            }
        }
    }
}

pub(crate) fn poll(s: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    let Some(p) = &mut s.playback else { return false };
    let Some(player) = &p.player else { return false };
    if clock < p.next_tick {
        return false;
    }
    match player.state() {
        PlayerState::Failed(e) => {
            s.error = Some(failure(&e).into());
            s.playback = None;
        }
        PlayerState::Playing | PlayerState::Loading => {
            p.next_tick = clock + 0.15;
            tx.wake_after_key(WakeKey::new(0x706c), Duration::from_millis(160));
        }
        _ if p.next_tick == 0.0 => return false,
        _ => p.next_tick = 0.0,
    }
    true
}

/// Rune's player fails with text only; a missing GStreamer library or decoder names itself there.
fn failure(error: &str) -> &'static str {
    let e = error.to_ascii_lowercase();
    let missing = ["missing gstreamer codec plugin", "is not installed", "is unavailable", "missing a plug-in", "no decoder"];
    if missing.iter().any(|m| e.contains(m)) {
        "This computer is missing the codecs to play this file. Save still works."
    } else {
        "Cannot play this file. Save it to open it in another player."
    }
}

fn timestamp(seconds: f64) -> String {
    let secs = seconds as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn toggle(base: El, id: &str, label: &str) -> El {
    let id = id.to_owned();
    base.role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState, tx: &mut Tx| s.toggle_clip(&id, tx))
}

fn metadata(clip: &Clip, t: Colors) -> El {
    let mut meta = Vec::new();
    meta.extend(clip.duration.map(|d| timestamp(d.as_secs_f64())));
    meta.extend(clip.size.map(size_label));
    col()
        .grow(1.0)
        .min_w(0.0)
        .shrink()
        .child(text(clip.filename.clone()).font(t.body()).color(t.text).truncate_middle())
        .children(
            (!meta.is_empty())
                .then(|| text(meta.join(" · ")).font(t.label()).color(t.text_secondary).truncate()),
        )
}

fn controls(active: Option<&Playback>, m: &Message, clip: &Clip, key: &str, t: Colors) -> El {
    let player = active.and_then(|p| p.player.as_ref());
    let playing = player.is_some_and(Player::is_playing);
    let loading = active.is_some() && player.is_none();
    let mut bar = row().center_y().gap(t.feed_gap()).w_full();
    let d = t.body().size * 2.1;
    let play = el()
        .key(format!("play-{key}"))
        .size(d, d)
        .radius(d / 2.0)
        .center()
        .fill(t.accent)
        .child(icon(if playing || loading { &PAUSE } else { &PLAY }, d * 0.65).color(t.on_accent));
    let label = if loading {
        "Cancel"
    } else if playing {
        "Pause"
    } else {
        "Play"
    };
    bar = bar.child(if m.acknowledged() { toggle(play, &m.id, label) } else { play });
    if let Some(p) = player {
        let elapsed = p.time();
        let mut time = timestamp(elapsed);
        let duration = p.duration().or_else(|| clip.duration.map(|d| d.as_secs_f64()));
        if let Some(end) = duration.filter(|d| *d > 0.0) {
            let p = p.clone();
            let kit = Kit::from_palette(PaletteSeed { bg: t.bg, fg: t.text, accent: t.accent });
            bar = bar.child(
                Slider::new(format!("seek-{key}"), elapsed as f32)
                    .range(0.0..=end as f32)
                    .label("Seek")
                    .hide_label()
                    .control_size(ControlSize::Mini)
                    .fill()
                    .on_change(
                        move |_: &mut AppState, seconds, done| {
                            if done { p.seek(seconds.into()) } else { p.seek_fast(seconds.into()) }
                        },
                    )
                    .build(&kit)
                    .grow(1.0)
                    .min_w(0.0),
            );
            time = format!("{time} / {}", timestamp(end));
        }
        bar = bar.child(text(time).font(t.label()).color(t.text_secondary));
        if !p.is_audio() {
            let p = p.clone();
            bar = bar.child(
                button(&format!("mute-{key}"), if p.muted() { "Unmute" } else { "Mute" }, Look::Default, t)
                    .on_press(move |_: &mut AppState, _: &mut Tx| p.set_muted(!p.muted())),
            );
        }
    } else if loading {
        bar = bar.child(text("Loading…").font(t.label()).color(t.text_secondary).grow(1.0));
    } else {
        bar = bar.child(metadata(clip, t));
    }
    bar
}

pub(crate) fn card(s: &AppState, m: &Message, clip: &Clip, t: Colors) -> El {
    let mut card =
        col().w_full().max_w(t.body().size * 23.0).fill(t.control_off).radius(radius::MD).clip_soft(0.0);
    let active = s.playback.as_ref().filter(|p| p.id == m.id);
    let mut bar;
    if let MessageKind::Video { thumbnail, .. } = &m.kind {
        let id = m.id.clone();
        card = card.child(
            picture(s, m, thumbnail.as_deref(), &format!("video-{id}"), t).w_full().aspect_ratio(16.0 / 9.0),
        );
        if active.is_some() {
            card = card.child(controls(active, m, clip, &id, t).px(8.0).pt(t.message_py() + 2.0));
        }
        bar = row().center_y().gap(t.feed_gap()).w_full().child(metadata(clip, t));
        if m.acknowledged() {
            bar = bar.child(
                button(&format!("expand-{id}"), "Expand", Look::Default, t)
                    .on_press(move |s: &mut AppState, tx: &mut Tx| s.open_image(tx.window_key(), &id)),
            );
        }
    } else {
        bar = controls(active, m, clip, &m.id, t);
    }
    if m.acknowledged() {
        let url = clip.mxc_url.clone();
        let name = clip.filename.clone();
        bar = bar.child(
            button(&format!("save-{}", m.id), "Save", Look::Default, t)
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.save_file(&url, &name, tx)),
        );
    }
    col().w_full().gap(t.message_gap()).child(card.child(bar.px(8.0).py(t.message_py() + 2.0))).children(
        (m.body != clip.filename)
            .then(|| text(m.body.clone()).font(t.body()).color(t.text).wrap().w_full().selectable(true)),
    )
}

fn picture(s: &AppState, m: &Message, thumbnail: Option<&str>, key: &str, t: Colors) -> El {
    let id = &m.id;
    let mut frame = el().key(key.to_owned()).center().fill(t.scrim());
    if let Some(player) = s.playback.as_ref().filter(|p| &p.id == id).and_then(|p| p.player.as_ref()) {
        frame = frame.video(player, SurfaceFit::Fit);
    } else {
        if let Some(image) = thumbnail.and_then(|url| s.images.get(s.backend.as_ref(), url).ok().flatten()) {
            frame = frame.pixels_fit(image.pixels(), SurfaceFit::Fit);
        }
        let d = t.body().size * 3.0;
        frame = frame.child(
            el().size(d, d)
                .radius(d / 2.0)
                .center()
                .fill(t.accent)
                .child(icon(&PLAY, d * 0.6).color(t.on_accent)),
        );
    }
    if m.acknowledged() { toggle(frame, id, "Play or pause video") } else { frame }
}

pub(crate) fn stage(s: &AppState, m: &Message, clip: &Clip, thumbnail: Option<&str>, t: Colors) -> El {
    let active = s.playback.as_ref().filter(|p| p.id == m.id);
    col().child(picture(s, m, thumbnail, "viewer-video", t).grow(1.0).min_h(0.0).w_full()).children(
        active.map(|p| {
            controls(Some(p), m, clip, "viewer", t).fill(t.card).px(t.sidebar_pad()).py(t.room_py())
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn video_and_viewer_share_one_player() {
        let mut rt = rt();
        rt.click("room-r-design");
        assert!(rt.state.images_decoded("mxc://fake/poster"));
        assert!(rt.state.playback.is_none());
        assert!(rt.find("save-d3").is_some());
        rt.click("video-d2");
        let player = rt.state.playback.as_ref().unwrap().player.clone().unwrap();
        assert!(!player.is_audio());
        rt.click("mute-d2");
        assert!(player.muted());
        rt.click("expand-d2");
        assert!(rt.find("viewer-video").is_some());
        assert!(rt.find("viewer-copy").is_none());
        rt.click("mute-viewer");
        assert!(!player.muted());
        rt.click("viewer-close");
        rt.click("play-d3");
        assert!(rt.state.playback.as_ref().unwrap().player.as_ref().unwrap().is_audio());
        assert!(!player.is_playing());
        rt.click("room-r-general");
        assert!(rt.state.playback.is_none());
    }

    #[test]
    fn send_media_by_filename() {
        let mut rt = rt();
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("test.mp4");
        let audio = dir.path().join("note.ogg");
        std::fs::write(&video, [1]).unwrap();
        std::fs::write(&audio, [2]).unwrap();
        rt.click("composer-attach");
        rt.resolve_file_dialog_files(Some(vec![video, audio])).unwrap();
        rt.frame(0.1);
        rt.click("send-main");
        let messages = &rt.state.snap.messages;
        assert!(matches!(messages[messages.len() - 2].kind, MessageKind::Video { .. }));
        assert!(matches!(messages.last().unwrap().kind, MessageKind::Audio(_)));
    }
}
