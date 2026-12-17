//! Small animated GIFs made in code, so `--fake` and headless renders show a
//! believable GIF picker without a network or an API key.

/// The animation for sample `n`: its own hue, shape and motion, eight frames looping.
pub fn sample(n: usize, w: u16, h: u16) -> Vec<u8> {
    let hue = (n as f32 * 137.5) % 360.0;
    let palette = [
        hsl(hue, 0.55, 0.42),
        hsl(hue, 0.55, 0.36),
        hsl((hue + 40.0) % 360.0, 0.9, 0.82),
        hsl(hue, 0.5, 0.24),
    ];
    let frames: Vec<Vec<u8>> = (0..FRAMES).map(|f| frame(n % 3, f, w, h)).collect();
    encode(w, h, &palette, &frames)
}

const FRAMES: usize = 8;

/// One frame's palette indices: drifting stripes (0, 1) and a light shape (2)
/// with a shadow (3) sliding back and forth.
fn frame(shape: usize, f: usize, w: u16, h: u16) -> Vec<u8> {
    let (w, h) = (i32::from(w), i32::from(h));
    let t = f as f32 / FRAMES as f32 * std::f32::consts::TAU;
    let r = h / 4;
    let cx = w / 2 + ((w / 2 - r - 4) as f32 * t.sin()) as i32;
    let cy = h / 2 + ((h / 6) as f32 * (2.0 * t).cos()) as i32;
    let shift = (f as i32) * 4;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let inside = |dx: i32, dy: i32| {
                let (x, y) = (x - cx - dx, y - cy - dy);
                match shape {
                    0 => x * x + y * y <= r * r,
                    1 => x.abs() <= r && y.abs() <= r,
                    _ => (x * x + y * y <= r * r) && (x * x + y * y >= (r / 2) * (r / 2)),
                }
            };
            px.push(if inside(0, 0) {
                2
            } else if inside(3, 3) {
                3
            } else {
                (((x + y + shift) / 8) % 2) as u8
            });
        }
    }
    px
}

/// HSL in degrees and fractions to sRGB bytes.
fn hsl(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// A looping GIF89a of `frames`, each `w * h` palette indices under 128.
///
/// The LZW data is stored rather than compressed: with a 7-bit minimum code
/// size every code is one byte, and a clear code every 126 pixels keeps the
/// decoder's table from growing past 8 bits.
fn encode(w: u16, h: u16, palette: &[[u8; 3]], frames: &[Vec<u8>]) -> Vec<u8> {
    const CLEAR: u8 = 128;
    const END: u8 = 129;
    let mut out = b"GIF89a".to_vec();
    out.extend(w.to_le_bytes());
    out.extend(h.to_le_bytes());
    out.extend([0xF6, 0, 0]); // global table of 128 colours
    for i in 0..128 {
        out.extend(palette.get(i).copied().unwrap_or_default());
    }
    out.extend(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x00\x00\x00");
    for px in frames {
        out.extend([0x21, 0xF9, 4, 0, 9, 0, 0, 0]); // 90 ms a frame
        out.push(0x2C);
        out.extend([0, 0, 0, 0]);
        out.extend(w.to_le_bytes());
        out.extend(h.to_le_bytes());
        out.extend([0, 7]);
        let mut codes = Vec::with_capacity(px.len() + px.len() / 126 + 2);
        for chunk in px.chunks(126) {
            codes.push(CLEAR);
            codes.extend(chunk.iter().map(|p| p & 0x7F));
        }
        codes.push(END);
        for block in codes.chunks(255) {
            out.push(block.len() as u8);
            out.extend(block);
        }
        out.push(0);
    }
    out.push(0x3B);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_well_formed_and_distinct() {
        let a = sample(0, 96, 64);
        let b = sample(1, 96, 64);
        assert!(a.starts_with(b"GIF89a") && a.ends_with(&[0x3B]));
        assert_eq!(&a[6..10], &[96, 0, 64, 0]);
        assert_ne!(a, b);
        assert_eq!(a.windows(3).filter(|w| *w == [0x21, 0xF9, 4]).count(), FRAMES);
    }

    #[test]
    fn hues_land_where_expected() {
        assert_eq!(hsl(0.0, 1.0, 0.5), [255, 0, 0]);
        assert_eq!(hsl(120.0, 1.0, 0.5), [0, 255, 0]);
        assert_eq!(hsl(240.0, 1.0, 0.5), [0, 0, 255]);
    }
}
