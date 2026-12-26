//! The tuner's dial as the owner's F3 mock-up paints it (R1023; the mock
//! `xtask/src/music_mockups/radio.rs` `dial`): black glass 464 x 150 with
//! 12 px corners, the amber lamp glowing behind the scale (brightest at
//! 62% down), a glass pane over the top third, a 1.2 px rim.
//!
//! Iterate: the mock paints one 32-bit picture (278 KB) and the first build
//! stood five flat tints in for it (the owner: "the width and the fading
//! from light to black on the dial is different then the mockup"). Here
//! the same formula is split into the three colors it mixes, each a 4-bit
//! coverage layer (`Cmd::Cover`, 35 KB each, 104 KB for the three) the
//! 2D engine blends exactly (2700g.md B1), and each layer's fade is
//! ordered-dithered over a 4 x 4 Bayer matrix, so the lamp's faint glow
//! (22% at its brightest: only 3 of the 16 steps) falls smoothly rather
//! than in four bands: 256 levels out of 16 at the panel's pixel pitch.

/// The dial, in pixels.
pub const DIAL_W: u16 = 464;
pub const DIAL_H: u16 = 150;
/// A layer's row, in words (eight pixels a word).
pub const DIAL_WORDS: u16 = DIAL_W / 8;

/// Ten stations' ticks as one picture (R1068): how far it takes the dial,
/// the first a tall one ([`TALL`], every tenth station), nine [`SHORT`].
pub const TEN: u16 = 10 * crate::tuner::TICK;
/// Its words a row (eight pixels each: the last four pixels empty, under
/// the next ten's first tick), and its rows.
pub const TEN_WORDS: u16 = TEN.div_ceil(8);
pub const TEN_H: u16 = TALL.1;
/// A tall tick's place down the dial and its height, and a short one's.
pub const TALL: (u16, u16) = (66, 51);
pub const SHORT: (u16, u16) = (78, 27);
/// The scale's amber: the mock's (`0xF2FF_BD52`) as it falls on the glass
/// under it, solid, so a tick drawn alone and one of a picture of ten are
/// the one color on the 2D engine.
pub const SCALE_INK: u32 = rp_app::kit::keep(0xFFF4_B54F);

/// [`TEN_WORDS`] by [`TEN_H`]: the ten ticks, each two pixels wide, as
/// coverage at 4 bits (the layers' kind, [`paint`]).
///
/// Iterate: a skin's dial is one long bitmap of its scale (a radio's 500
/// stations: 3,000 pixels, 600 KB) or, ours until R1068, a rectangle a tick
/// (72 commands of a frame's 256). Ten ticks repeat for ever, laid along
/// the dial eight times, 60 commands fewer. As 32-bit pixels at first (17
/// KB, kit 14: the owner saw a second row of ticks blink at the dial's
/// left, R1096); as coverage they are under 2 KB, drawn by the one blend
/// measured exact on the X51v at every level, as the dial's glass is.
pub fn paint_ten(px: &mut [u32]) {
    let (from, to) = (SHORT.0 - TALL.0, SHORT.0 - TALL.0 + SHORT.1);
    for (at, word) in px.iter_mut().enumerate() {
        let (wx, y) = (at as u16 % TEN_WORDS, at as u16 / TEN_WORDS);
        *word = 0;
        for i in 0..8u16 {
            let x = wx * 8 + i;
            let there = x < TEN
                && x % crate::tuner::TICK < 2
                && ((x < 2 && y < TALL.1) || (from..to).contains(&y));
            if there {
                *word |= 15 << nibble(i);
            }
        }
    }
}

/// Where pixel `i` of a word's eight lies: the first in the high half of
/// the first byte.
const fn nibble(i: u16) -> u32 {
    8 * (i as u32 / 2) + if i.is_multiple_of(2) { 4 } else { 0 }
}

/// The layers' colours, in their order: the glass, the lamp, the pane and
/// its rim.
/// (The glass the mock's at mid height, its red 20 at the top to 13 at the
/// foot; the rim's blue-gray, the pane's white at the same green.)
pub const DIAL_INKS: [u32; 3] = [0xFF12_0D0F, 0xFFF2_8C1F, 0xFFB3_BDCC];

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

/// How far pixel (`x`, `y`) lies inside the dial's rounded box,
/// in sixteenths of a pixel (negative: outside).
fn inside(x: u16, y: u16) -> i32 {
    let (w, h, r) = (i32::from(DIAL_W) * 16, i32::from(DIAL_H) * 16, 12 * 16);
    // (at the pixel's corner, as the mock measures)
    let (px, py) = (i32::from(x) * 16, i32::from(y) * 16);
    let qx = (r - px).max(px - (w - r));
    let qy = (r - py).max(py - (h - r));
    if qx > 0 && qy > 0 {
        r - isqrt((qx * qx + qy * qy).cast_unsigned()).cast_signed()
    } else {
        px.min(w - px).min(py).min(h - py)
    }
}

/// Layer `k`'s coverage at (`x`, `y`), 0-255: the mock's formula.
#[must_use]
pub fn coverage(k: usize, x: u16, y: u16) -> u32 {
    let d = inside(x, y);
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

/// Layer `k` written into `px` (its picture: [`DIAL_WORDS`] words a row,
/// [`DIAL_H`] rows), dithered to 4 bits.
pub fn paint(k: usize, px: &mut [u32]) {
    for y in 0..DIAL_H {
        for wx in 0..DIAL_WORDS {
            let mut word = 0u32;
            for i in 0..8u16 {
                let x = wx * 8 + i;
                let a = coverage(k, x, y);
                let th = u32::from(BAYER[usize::from(y & 3)][usize::from(x & 3)]) * 16 + 8;
                let level = ((a * 15 + th) / 255).min(15);
                word |= level << nibble(i);
            }
            if let Some(w) = px.get_mut(usize::from(y) * usize::from(DIAL_WORDS) + usize::from(wx))
            {
                *w = word;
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

    #[test]
    fn the_dither_keeps_the_lamps_glow_smooth() {
        // the mean of a row's levels follows the formula to within half a
        // step, where rounding alone would hold 4 bands
        let mut px = std::vec![0u32; usize::from(DIAL_WORDS) * usize::from(DIAL_H)];
        paint(1, &mut px);
        let mean = |y: u16| {
            let row = &px[usize::from(y) * usize::from(DIAL_WORDS)..][..usize::from(DIAL_WORDS)];
            let sum: u32 = row
                .iter()
                .map(|w| (0..8).map(|i| (w >> (4 * i)) & 0xF).sum::<u32>())
                .sum();
            f64::from(sum) / f64::from(DIAL_W)
        };
        let mut levels = std::collections::BTreeSet::new();
        for y in 50..140 {
            let want = f64::from(coverage(1, DIAL_W / 2, y)) * 15.0 / 255.0;
            assert!(
                (mean(y) - want).abs() < 0.5,
                "row {y}: {} for {want}",
                mean(y)
            );
            levels.insert((mean(y) * 8.0) as u32);
        }
        assert!(levels.len() > 12, "smooth: {} distinct", levels.len());
    }

    #[test]
    fn the_layers_compose_to_the_mocks_colors() {
        // the mock's own formula over black (xtask's `radio::dial`, its
        // ticks and needle aside: the page draws those), row by row at the
        // middle, against the three dithered layers blended in order as the
        // 2D engine blends a coverage picture through its color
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
            if y < 2 {
                return [0.70 * 0.8, 0.74 * 0.8, 0.80 * 0.8];
            }
            let mut c = [0.05 + 0.03 * (1.0 - t), 0.05, 0.06, 0.96];
            let glow = (1.0 - ((t - 0.62).abs() / 0.30)).max(0.0);
            c = over(c, [0.95, 0.55, 0.12, 0.22 * glow]);
            if t < 0.32 {
                c = over(c, [1.0, 1.0, 1.0, 0.10 - 0.06 * t]);
            }
            [c[0] * c[3], c[1] * c[3], c[2] * c[3]]
        };
        let mut layers = std::vec::Vec::new();
        for k in 0..3 {
            let mut px = std::vec![0u32; usize::from(DIAL_WORDS) * usize::from(DIAL_H)];
            paint(k, &mut px);
            layers.push(px);
        }
        // each block of 4 rows (the dither's period, which the eye mixes)
        let mut worst = 0.0f32;
        for y0 in (4..DIAL_H - 2).step_by(4) {
            let mut sum = [0.0f32; 3];
            let mut want = [0.0f32; 3];
            let xs = 40..DIAL_W - 40;
            for y in y0..(y0 + 4).min(DIAL_H - 2) {
                for x in xs.clone() {
                    let mut d = [0.0f32; 3];
                    for (k, ink) in DIAL_INKS.iter().enumerate() {
                        let w = layers[k]
                            [usize::from(y) * usize::from(DIAL_WORDS) + usize::from(x / 8)];
                        let i = u32::from(x % 8);
                        let shift = 8 * (i / 2) + if i % 2 == 0 { 4 } else { 0 };
                        let a = ((w >> shift) & 0xF) as f32 / 15.0;
                        for (j, s) in [16u32, 8, 0].into_iter().enumerate() {
                            let c = ((ink >> s) & 0xFF) as f32 / 255.0;
                            d[j] = d[j] * (1.0 - a) + c * a;
                        }
                    }
                    for j in 0..3 {
                        sum[j] += d[j];
                        want[j] += mock(y)[j];
                    }
                }
            }
            let n = (xs.len() * 4) as f32;
            for j in 0..3 {
                let e = (sum[j] / n - want[j] / n).abs() * 255.0;
                worst = worst.max(e);
            }
        }
        assert!(
            worst < 6.0,
            "a 4-row block's mean off the mock's by {worst:.1} of 255"
        );
    }
}
