//! A window's image viewer borrows the same full-resolution pixels as the feed.

use crate::media;
use crate::state::AppState;
use crate::theme::Colors;
use crate::view::{
    controls::{Look, button},
    timeline::sender_name,
    widgets::error_bar,
};
use rixmat_sdk::{Message, MessageKind, Snapshot};
use rune::{Cursor, Cx, El, Key, KeyEvent, SurfaceFit, Tx, col, el, row, text};
use rune_kit::{ImageZoom, image_zoom};

pub(crate) struct Viewer {
    id: String,
    zoom: ImageZoom,
}

impl AppState {
    pub fn open_image(&mut self, window: Option<&str>, id: &str) {
        let viewer = Viewer { id: id.into(), zoom: ImageZoom::new() };
        self.viewers.insert(window.unwrap_or("main").to_owned(), viewer);
    }

    fn image_zoom(&mut self, tx: &Tx) -> Option<&mut ImageZoom> {
        self.viewers.get_mut(tx.window_key().unwrap_or("main")).map(|v| &mut v.zoom)
    }
}

impl Viewer {
    pub fn message<'a>(&self, snap: &'a Snapshot) -> Option<&'a Message> {
        snap.messages.iter().find(|m| {
            m.id == self.id && matches!(m.kind, MessageKind::Image { .. } | MessageKind::Video { .. })
        })
    }

    fn step(&mut self, snap: &Snapshot, by: isize) {
        let Some(current) = self.message(snap) else { return };
        // Room and thread feeds arrive separately, so merge in timestamp order.
        let mut images: Vec<_> = snap
            .messages
            .iter()
            .filter(|m| {
                m.room_id == current.room_id
                    && matches!(m.kind, MessageKind::Image { .. } | MessageKind::Video { .. })
            })
            .collect();
        images.sort_by_key(|m| m.timestamp_ms);
        if let Some(i) = images.iter().position(|m| m.id == self.id)
            && let Some(next) = i.checked_add_signed(by).and_then(|i| images.get(i))
        {
            self.id = next.id.clone();
            self.zoom.reset();
        }
    }
}

fn close(s: &mut AppState, tx: &mut Tx) {
    s.viewers.remove(tx.window_key().unwrap_or("main"));
    tx.instant();
}

fn key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(v) = s.viewers.get_mut(tx.window_key().unwrap_or("main")) else { return false };
    match &ev.key {
        Key::Left => v.step(&s.snap, -1),
        Key::Right => v.step(&s.snap, 1),
        Key::Text(k) if k == "+" || k == "=" => v.zoom.zoom_in(tx),
        Key::Text(k) if k == "-" => v.zoom.zoom_out(tx),
        Key::Escape => close(s, tx),
        _ => return v.zoom.pane_key(ev, tx),
    }
    true
}

fn source<'a>(s: &'a AppState, id: &str) -> Option<(&'a str, &'a str)> {
    match &s.snap.messages.iter().find(|m| m.id == id)?.kind {
        MessageKind::Image { mxc_url, filename, .. } => Some((mxc_url, filename)),
        MessageKind::Video { clip, .. } => Some((&clip.mxc_url, &clip.filename)),
        _ => None,
    }
}

pub fn save(s: &AppState, id: &str, tx: &mut Tx) {
    if let Some((url, name)) = source(s, id) {
        s.save_file(url, name, tx);
    }
}

pub fn copy(s: &mut AppState, id: &str, tx: &mut Tx) {
    let Some((mxc_url, _)) = source(s, id) else { return };
    match s.images.get(s.backend.as_ref(), mxc_url) {
        Ok(Some(image)) => {
            let session = s.files.session;
            tx.copy_image_then(&image, move |s: &mut AppState, result, _| {
                if s.files.session == session
                    && let Err(e) = result
                {
                    s.error = Some(format!("Cannot copy image: {e}"));
                }
            });
        }
        Ok(None) => s.error = Some("Image still loading. Copy again when ready.".into()),
        Err(e) => s.error = Some(e),
    }
}

fn stage(zoom: &ImageZoom, pane: [f32; 2], (iw, ih): (f32, f32), picture: El) -> El {
    zoom.set_reduced_motion(true);
    let (body, fitted) = zoom.measure_in(pane, [0.0; 4], [iw, ih]);
    let [x, y, w, h] = zoom.image_base_rect(body, fitted);
    let picture = picture.absolute(x, y).size(w, h).live_offset(zoom.pan_live());
    el().clip_soft(0.0)
        .cursor(if zoom.zoomed() { Cursor::Grab } else { Cursor::Default })
        .on_drag(|s: &mut AppState, drag, tx| {
            if let Some(z) = s.image_zoom(tx)
                && z.press(drag, true, tx)
            {
                close(s, tx);
            }
        })
        .on_wheel(|s: &mut AppState, e, tx| {
            if let Some(z) = s.image_zoom(tx) {
                let factor = image_zoom::math::wheel_zoom_factor(-e.dy);
                z.zoom_at(z.scale() * factor, [e.x, e.y], tx);
            }
            true
        })
        .on_magnify(|s: &mut AppState, e, tx| s.image_zoom(tx).is_some_and(|z| z.magnify(e, tx)))
        .child(picture)
}

pub fn overlay(s: &AppState, cx: &Cx<AppState>, t: Colors) -> Option<El> {
    let v = s.viewers.get(cx.window_key().unwrap_or("main"))?;
    let m = v.message(&s.snap)?;
    let (mxc_url, filename) = source(s, &m.id)?;
    let (w, h) = cx.window_size();
    let bar_h = 26.0 + 2.0 * t.room_py();
    let pane = [w, (h - bar_h).max(1.0)];
    let body = match &m.kind {
        MessageKind::Video { clip, thumbnail } => crate::playback::stage(s, m, clip, thumbnail.as_deref(), t),
        MessageKind::Image { width, height, .. } => match s.images.get(s.backend.as_ref(), mxc_url) {
            Ok(Some(image)) if image.error().is_none() => {
                let natural =
                    media::dimensions(Some(&image), (*width, *height)).unwrap_or((pane[0], pane[1]));
                let picture = el()
                    .key("viewer-image")
                    .role("img")
                    .label(m.body.clone())
                    .pixels_fit(image.pixels(), SurfaceFit::Fit);
                stage(&v.zoom, pane, natural, picture)
            }
            other => {
                let status = match other {
                    Ok(None) => "Loading image…".into(),
                    Ok(Some(_)) => "Cannot decode image".into(),
                    Err(e) => e,
                };
                el().center().on_press(close).child(text(status).font(t.body()).color(t.text).fill(t.card))
            }
        },
        _ => return None,
    };
    let save_id = m.id.clone();
    let copy_id = m.id.clone();
    let metadata = format!("{}  ·  {}  ·  {filename}", sender_name(m), media::clock(m));
    let bar = row()
        .w_full()
        .h(bar_h)
        .center_y()
        .px(t.sidebar_pad())
        .gap(t.message_gap())
        .fill(t.card)
        .child(text(metadata).font(t.label()).color(t.text).grow(1.0).min_w(0.0).shrink().truncate_middle())
        .child(
            button("viewer-save", "Save", Look::Default, t)
                .on_press(move |s: &mut AppState, tx: &mut Tx| save(s, &save_id, tx)),
        )
        .children(matches!(m.kind, MessageKind::Image { .. }).then(|| {
            button("viewer-copy", "Copy image", Look::Default, t)
                .on_press(move |s: &mut AppState, tx: &mut Tx| copy(s, &copy_id, tx))
        }))
        .child(button("viewer-close", "Close", Look::Ghost, t).on_press(close));
    Some(
        col()
            .key(image_zoom::KEY)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .instant_changes()
            .fill(t.scrim().alpha(0.82))
            .focusable(true)
            .no_focus_ring()
            .autofocus()
            .modal_tx(false, close)
            .on_key(key)
            .child(body.size(pane[0], pane[1]))
            .child(bar)
            .children(error_bar(s, t).map(|bar| bar.absolute(0.0, 0.0).fill(t.card))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rune::{ClipboardContent, ClipboardImage};

    fn gif() -> Runtime<AppState> {
        let rt = app_rt();
        let image = rt.state.images.get(rt.state.backend.as_ref(), "mxc://fake/ship-it").unwrap().unwrap();
        image.wait().unwrap();
        assert!(image.frame_ends().is_some());
        rt
    }

    #[test]
    fn fit_zoom_pan_and_dismiss() {
        let mut rt = gif();
        rt.click("img-m5");
        let [_, _, w, h] = rect(&rt, "viewer-image").unwrap();
        assert_eq!((w, h), (240.0, 135.0));
        press(&mut rt, Key::Command('k'), Mods::CMD);
        assert!(!rt.state.palette.open);
        type_text(&mut rt, "+");
        assert!(rect(&rt, "viewer-image").unwrap()[2] > w);
        type_text(&mut rt, "-");
        assert_eq!(rect(&rt, "viewer-image").unwrap()[2], w);
        rt.set_viewport((192.0, 400.0), 2.0);
        rt.frame(0.1);
        let [_, _, fit_w, fit_h] = rect(&rt, "viewer-image").unwrap();
        assert_eq!((fit_w, fit_h), (192.0, 108.0));
        rt.wheel_event(rune::WheelEvent::new(0.0, 30.0).at(96.0, 180.0));
        rt.frame(0.1);
        assert!(rect(&rt, "viewer-image").unwrap()[2] > fit_w);
        rt.pointer_down(96.0, 180.0);
        rt.pointer_move(116.0, 180.0);
        rt.pointer_up(116.0, 180.0);
        rt.frame(0.1);
        assert!(rt.state.viewers["main"].zoom.offset()[0] > 0.0);
        rt.set_viewport((1100.0, 720.0), 2.0);
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("viewer-image").is_none());
        rt.click("img-m5");
        rt.pointer_down(20.0, 6.0);
        rt.pointer_up(20.0, 6.0);
        rt.frame(0.1);
        assert!(rt.state.viewers.is_empty());
        rt.click("img-m5");
        rt.click("viewer-close");
        assert!(rt.state.viewers.is_empty());
    }

    fn assert_bitmap(rt: &mut Runtime<AppState>) {
        let mut request = rt.take_copy_request().unwrap();
        request.encode_image().unwrap();
        assert_eq!(request.content().image().unwrap().size(), (240, 135));
    }

    #[test]
    fn viewer_and_menu_copy_a_bitmap_but_save_the_original_gif() {
        let mut rt = gif();
        let dir = tempfile::tempdir().unwrap();
        rt.click("img-m5");
        rt.click("viewer-copy");
        assert_bitmap(&mut rt);
        rt.click("viewer-save");
        assert_eq!(rt.file_dialog().unwrap().1.file_name.as_deref(), Some("ship-it.gif"));
        let path = dir.path().join("image.gif");
        rt.resolve_file_dialog(Some(path.clone())).unwrap();
        rt.frame(0.1);
        assert_eq!(std::fs::read(path).unwrap(), rixmat_sdk::FAKE_GIF);
        rt.click("viewer-close");
        let at = rt.find("img-m5").unwrap();
        right_click(&mut rt, at);
        pick(&mut rt, "copy-image");
        assert_bitmap(&mut rt);
        right_click(&mut rt, at);
        pick(&mut rt, "save-image");
        assert_eq!(rt.file_dialog().unwrap().1.file_name.as_deref(), Some("ship-it.gif"));
    }

    #[test]
    fn arrows_include_the_thread_but_not_other_rooms() {
        let mut rt = gif();
        let png = include_bytes!("../../rixmat-sdk/assets/avatar-design.png");
        let clipboard =
            ClipboardContent::new("").with_image(ClipboardImage::from_png(png.as_slice()).unwrap());
        rt.click("room-r-design");
        rt.click("draft-input");
        rt.paste_content(clipboard.clone());
        rt.frame(0.1);
        rt.click("send-main");
        rt.click("room-r-general");
        rt.click("open-thread-m2");
        rt.click("thread-input");
        rt.paste_content(clipboard);
        rt.frame(0.1);
        rt.paste("A caption");
        rt.frame(0.1);
        rt.click("send-thread");
        let id = rt.state.snap.messages.last().unwrap().id.clone();
        rt.click(&format!("img-{id}"));
        assert_eq!(rt.state.viewers["main"].id, id);
        rt.click("viewer-save");
        assert_eq!(rt.file_dialog().unwrap().1.file_name.as_deref(), Some("pasted-image.png"));
        rt.resolve_file_dialog(None).unwrap();
        rt.frame(0.1);
        // The fake GIF is stamped 09:12 UTC today, which may be before or after this send.
        press(&mut rt, Key::Left, Mods::NONE);
        let left = rt.state.viewers["main"].id.clone();
        press(&mut rt, Key::Right, Mods::NONE);
        let right = &rt.state.viewers["main"].id;
        assert!((left == "m5" && right == &id) || (left == id && right == "m5"));
    }

    #[test]
    fn a_thread_popout_owns_its_viewer_until_sign_out() {
        fn either(s: &AppState, cx: &mut Cx<AppState>) -> El {
            match cx.window_key() {
                Some("popout-thread:m5") => crate::popout::view(s, cx),
                _ => view(s, cx),
            }
        }
        let mut rt = Runtime::new(AppState::default(), either, (1100.0, 720.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("open-thread-m5");
        rt.click("popout-thread");
        rt.set_window_key(Some("popout-thread:m5"));
        rt.set_viewport((320.0, 400.0), 2.0);
        rt.frame(0.1);
        rt.click("img-m5");
        assert!(rt.state.viewers.contains_key("popout-thread:m5"));
        assert_eq!(rect(&rt, image_zoom::KEY).unwrap(), [0.0, 0.0, 320.0, 400.0]);
        rt.set_window_key(Some("main"));
        rt.set_viewport((1100.0, 720.0), 2.0);
        rt.frame(0.1);
        assert!(rt.find("viewer-image").is_none());
        sign_out(&mut rt);
        assert!(rt.state.viewers.is_empty());
    }
}
