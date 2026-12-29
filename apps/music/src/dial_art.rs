//! The tuner's dial as the F3 mock-up paints it (R1023; the mock
//! `xtask/src/music_mockups/radio.rs` `dial`): black glass 464 x 150 with
//! 12 px corners, the amber lamp glowing behind the scale (brightest at
//! 62% down), a glass pane over the top third, a 1.2 px rim.
//!
//! Iterate: the mock paints one 32-bit picture (278 KB) and the first build
//! stood five flat tints in for it. Then the three colors it mixes were
//! three coverage layers, each blended over the whole dial: 209,000 pixels
//! a frame, 13 ms of the 2D engine at the X51v's ~16 a microsecond, for
//! 70,000 on the screen, and the dial turned at 12 to 15 fps (today-0275).
//! The dial is the same all the way across but for its corners and rim, so
//! here the colors are mixed once, at 8 bits, into three pieces 58 px wide:
//! its two ends and the one between, laid six times. One blend a pixel, in
//! the layers' own room (35 KB a piece).

/// The dial, in pixels.
pub const DIAL_W: u16 = 464;
pub const DIAL_H: u16 = 150;
/// A piece's width: the dial is eight of them.
pub const PIECE: u16 = DIAL_W / 8;

/// A tall tick's place down the dial and its height, and a short one's.
pub const TALL: (u16, u16) = (66, 51);
pub const SHORT: (u16, u16) = (78, 27);
/// The scale's amber: the mock's (`0xF2FF_BD52`) as it falls on the glass
/// under it, solid, so the 2D engine blends its
/// letters exactly.
pub const SCALE_INK: u32 = rp_app::kit::keep(0xFFF4_B54F);

// the scale's marks are where the dial's mock has them
const _: () = {
    use rp_app::ticks::{SHORT_AT, SHORT_H, STEP, TALL_H};
    assert!(STEP == crate::tuner::TICK && TALL.1 == TALL_H);
    assert!(SHORT.0 == TALL.0 + SHORT_AT && SHORT.1 == SHORT_H);
};

/// Where pixel `i` of a word's eight lies: the first in the high half of
/// the first byte.
const fn nibble(i: u16) -> u32 {
    8 * (i as u32 / 2) + if i.is_multiple_of(2) { 4 } else { 0 }
}

/// The layers' colours, in their order: the glass, the lamp, the pane and
/// its rim.
/// (The glass the mock's at mid height, its red 20 at the top to 13 at the
/// foot; the rim's blue-gray, the pane's white at the same green.)
const DIAL_INKS: [u32; 3] = [0xFF12_0D0F, 0xFFF2_8C1F, 0xFFB3_BDCC];

/// The ordered dither's thresholds (Bayer's 4 x 4), sixteenths.
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// The integer square root of `v`.
const fn isqrt(v: u32) -> u32 {
    if v < 2 {
        return v;
    }
    let mut x = v;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}

/// How far (`px`, `py`, in sixteenths of a pixel) lies inside a rounded box (its width, height and
/// corners' radius), in sixteenths of a pixel (negative: outside).
pub fn inside((w, h, r): (u16, u16, u16), (px, py): (i32, i32)) -> i32 {
    let (w, h, r) = (i32::from(w) * 16, i32::from(h) * 16, i32::from(r) * 16);
    let qx = (r - px).max(px - (w - r));
    let qy = (r - py).max(py - (h - r));
    if qx > 0 && qy > 0 {
        r - isqrt((qx * qx + qy * qy).cast_unsigned()).cast_signed()
    } else {
        px.min(w - px).min(py).min(h - py)
    }
}

/// Color `k`'s coverage at (`x`, `y`), 0-255: the mock's formula.
#[must_use]
fn coverage(k: usize, x: u16, y: u16) -> u32 {
    // (at the pixel's corner, as the mock measures)
    let at = (i32::from(x) * 16, i32::from(y) * 16);
    let d = inside((DIAL_W, DIAL_H, 12), at);
    if d < 0 {
        return 0;
    }
    // (the rim: its 1.2 px, the mock's light gray at 0.8, nothing under)
    let rim = d < 19;
    // t, down the dial, in thousandths
    let t = (u32::from(y) * 1000 + 500) / u32::from(DIAL_H);
    match k {
        // the black glass at 0.96
        0 if !rim => 245,
        // the lamp: 0.22 at 62% down, nothing 30% either side
        1 if !rim => {
            let off = t.abs_diff(620);
            if off >= 300 {
                0
            } else {
                56 * (300 - off) / 300
            }
        }
        // the rim (the mock's blue-gray at 0.8), then the pane over the top
        // third (its white's 0.10 down to 0.08, as the ink's green gives it:
        // 255 / 189)
        2 if rim => 204,
        2 if t < 320 => (255 * (100 - 60 * t / 1000)) / 741,
        _ => 0,
    }
}

/// The dial at (`x`, `y`): its colors laid one over the other.
fn color(x: u16, y: u16) -> u32 {
    let (mut a, mut c) = (0, [0u32; 3]);
    for (k, ink) in DIAL_INKS.into_iter().enumerate() {
        let on = coverage(k, x, y);
        // (shares of 255 x 255)
        let under = a * (255 - on);
        let all = on * 255 + under;
        if all == 0 {
            continue;
        }
        for (c, shift) in c.iter_mut().zip([16, 8, 0]) {
            *c = ((ink >> shift & 0xFF) * on * 255 + *c * under + all / 2) / all;
        }
        a = (all + 127) / 255;
    }
    a << 24 | c[0] << 16 | c[1] << 8 | c[2]
}

/// A 4-bit picture `words` a row by `h` of what `coverage` says (0-255) of
/// each pixel, ordered-dithered; in the words `even` of a row, asked once a
/// word, at its middle (a value takes divides, which the X51v hasn't).
#[inline(never)]
pub fn dithered(
    px: &mut [u32],
    words: u16,
    h: u16,
    even: core::ops::Range<u16>,
    coverage: &dyn Fn(u16, u16) -> u32,
) {
    for y in 0..h {
        for wx in 0..words {
            let mut word = 0u32;
            let one = even.contains(&wx).then(|| coverage(wx * 8 + 4, y));
            for i in 0..8u16 {
                let x = wx * 8 + i;
                let a = one.unwrap_or_else(|| coverage(x, y));
                let th = u32::from(BAYER[usize::from(y & 3)][usize::from(x & 3)]) * 16 + 8;
                let level = ((a * 15 + th) / 255).min(15);
                word |= level << nibble(i);
            }
            if let Some(w) = px.get_mut(usize::from(y) * usize::from(words) + usize::from(wx)) {
                *w = word;
            }
        }
    }
}

/// Piece `k` of the dial written into `px` ([`PIECE`] by [`DIAL_H`]): its
/// left end, what lies between (the same in every column), its right end.
pub fn paint(k: usize, px: &mut [u32]) {
    let from = [0, DIAL_W / 2, DIAL_W - PIECE][k.min(2)];
    for (y, row) in (0..).zip(px.chunks_exact_mut(usize::from(PIECE))) {
        if k == 1 {
            row.fill(color(from, y));
        } else {
            for (x, p) in (from..).zip(row) {
                *p = color(x, y);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    #[test]
    fn the_dial_is_the_mocks_shape_and_fade() {
        // corners cut, the middle black glass
        assert_eq!(coverage(0, 0, 0), 0);
        assert_eq!(coverage(0, DIAL_W - 1, DIAL_H - 1), 0);
        assert_eq!(coverage(0, DIAL_W / 2, DIAL_H / 2), 245);
        // the rim round it, the glass not under it
        assert!(coverage(2, DIAL_W / 2, 0) > 100);
        assert_eq!(coverage(0, DIAL_W / 2, 0), 0);
        // the lamp brightest at 62% down, gone 30% either side
        let at = |t: u16| coverage(1, DIAL_W / 2, t * DIAL_H / 100);
        assert!(at(62) >= 54 && at(62) > at(50) && at(50) > at(40));
        assert_eq!(at(95), 0);
        assert_eq!(at(25), 0);
        // the pane over the top third only, fading down
        assert!(coverage(2, DIAL_W / 2, 10) > coverage(2, DIAL_W / 2, 40));
        assert_eq!(coverage(2, DIAL_W / 2, DIAL_H / 2), 0);
    }

    /// The pieces laid side by side are the dial, every pixel.
    #[test]
    fn the_pieces_make_the_whole_dial() {
        let size = usize::from(PIECE) * usize::from(DIAL_H);
        let pieces = [0, 1, 2].map(|k| {
            let mut px = std::vec![0u32; size];
            paint(k, &mut px);
            px
        });
        for x in 0..DIAL_W {
            let k = match x / PIECE {
                0 => 0,
                7 => 2,
                _ => 1,
            };
            for y in 0..DIAL_H {
                let at = usize::from(y) * usize::from(PIECE) + usize::from(x % PIECE);
                assert_eq!(pieces[k][at], color(x, y), "{x}, {y}");
            }
        }
    }

    #[test]
    fn the_colors_are_the_mocks() {
        // the mock's own formula over black (xtask's `radio::dial`, its
        // ticks and needle aside: the page draws those), row by row at the
        // middle, against the piece blended as the 2D engine blends it
        let over = |c: [f32; 4], o: [f32; 4]| {
            let a = o[3] + c[3] * (1.0 - o[3]);
            let ch = |i: usize| {
                if a > 0.0 {
                    (o[i] * o[3] + c[i] * c[3] * (1.0 - o[3])) / a
                } else {
                    0.0
                }
            };
            [ch(0), ch(1), ch(2), a]
        };
        let mock = |y: u16| {
            let t = f32::from(y) / f32::from(DIAL_H);
            let mut c = [0.05 + 0.03 * (1.0 - t), 0.05, 0.06, 0.96];
            let glow = (1.0 - ((t - 0.62).abs() / 0.30)).max(0.0);
            c = over(c, [0.95, 0.55, 0.12, 0.22 * glow]);
            if t < 0.32 {
                c = over(c, [1.0, 1.0, 1.0, 0.10 - 0.06 * t]);
            }
            [c[0] * c[3], c[1] * c[3], c[2] * c[3]]
        };
        let mut worst = 0.0f32;
        for y in 4..DIAL_H - 2 {
            let c = color(DIAL_W / 2, y);
            for (want, s) in mock(y).into_iter().zip([16u32, 8, 0]) {
                let got = (c >> s & 0xFF) as f32 * (c >> 24) as f32 / 255.0;
                worst = worst.max((got - want * 255.0).abs());
            }
        }
        // (its red the one at mid height all the way down: 4 of 255 apart
        // at either end, as the layers had it)
        assert!(worst < 6.0, "a row off the mock's by {worst:.1} of 255");
        // the rim, the mock's light blue-gray at 0.8
        assert_eq!(color(DIAL_W / 2, 0), 0xCCB3_BDCC);
        assert_eq!(color(0, 0) >> 24, 0);
    }
}
