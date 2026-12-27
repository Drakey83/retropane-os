//! The wallpaper's rows: the picture's YUV 4:2:0 to the screen's colours,
//! through the picture's curve ([`crate::look`]), dithered to RGB565, its
//! 8 x 8 blocks summed for the frost ([`crate::frost`]).
//!
//! Iterate, don't imitate (rule 0): the textbook converts every pixel by
//! its matrix and carries Floyd-Steinberg's error in an array a channel;
//! ours did too, 218 ms a load on the X51v (run today-0270). A picture
//! repeats itself, so ours remembers colours: a small table from a pixel's
//! (Y, U, V) to its finished colour, one compare a pixel, which already
//! holds 69% of the pixels over the kit's 18 wallpapers (counted offline
//! from the files: 98% of the sunset's, 20% of the grainiest photo's); and the three channels' errors travel in one
//! word, added and multiplied together, so the dither loads and stores one
//! word a pixel where it moved six halfwords. Every sum is the plain
//! loop's: the same picture to the bit (`rp-today`'s
//! `the_carried_dither_is_the_dither_in_rows_exactly`).

use crate::frost::{CELL, FW, W};
use crate::look;

/// Colours the memo holds.
const MEMO: usize = 1024;
/// The bit that marks a memo entry used (the key is 24 bits).
const USED: u32 = 1 << 24;
/// Added to a word of three signed errors so each is positive in its ten
/// bits: 512 in each.
const BIAS: i32 = 512 * (1 + (1 << 10) + (1 << 20));
/// Added to a level with its error so it indexes from 0 (the error of a
/// level is at most half a step, 5 of 255, and so is what reaches a pixel:
/// the weights sum to one).
const BELOW: i32 = 16;

/// One pixel pair's chroma terms (4:2:0 shares them) and its memo key.
#[derive(Clone, Copy)]
struct Chroma {
    r: i32,
    g: i32,
    b: i32,
    key: u32,
    at: usize,
}

/// What a wallpaper load keeps from row to row besides its rows: the
/// colours already made and the dither's rounding, made for one picture
/// setting. About 10 KB, in the caller's scratch memory.
pub struct Colours {
    memo: [(u32, u32); MEMO],
    /// Per level (from [`BELOW`] under 0): the level shown in the low
    /// byte, the error left in the high one (signed). Red's and blue's 5
    /// bits, green's 6.
    five: [u16; 512],
    six: [u16; 512],
    curve: [u8; 256],
    original: bool,
}

impl Default for Colours {
    fn default() -> Self {
        Self::new()
    }
}

/// `v` (with error) to `bits`, then widened back to 8 bits by repeating
/// its top bits: the level shown and the error left, as [`Colours`] keeps
/// them.
fn level(v: i32, bits: u32) -> u16 {
    let v = v.clamp(0, 255);
    let max = (1 << bits) - 1;
    let q = (v * max + 127) / 255;
    let shown = q << (8 - bits) | q >> (2 * bits - 8);
    shown as u16 | ((v - shown) as i8 as u8 as u16) << 8
}

impl Colours {
    /// Zeroed: [`Self::set`] before its first row.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            memo: [(0, 0); MEMO],
            five: [0; 512],
            six: [0; 512],
            curve: [0; 256],
            original: false,
        }
    }

    /// [`Self::new`] made in its slot, a part at a time (10 KB, never on
    /// the stack).
    pub fn place(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Self {
            memo: @each (0, 0),
            five: @each 0,
            six: @each 0,
            curve: @each 0,
            original: false,
        })
    }

    /// Ready for a load through the dial's `step` (or the `original`
    /// picture): the curve and the rounding made, the memo forgotten.
    pub fn set(&mut self, step: u8, original: bool) {
        self.memo.fill((0, 0));
        for (i, (five, six)) in self.five.iter_mut().zip(&mut self.six).enumerate() {
            let v = i as i32 - BELOW;
            (*five, *six) = (level(v, 5), level(v, 6));
        }
        self.curve = look::curve(step, original);
        self.original = original;
    }

    /// The pixel pair's chroma terms (BT.601:
    /// `rp_drv_mbx_display::scanout::yuv_to_rgb`'s sums).
    #[inline(always)]
    fn chroma(u: u8, v: u8) -> Chroma {
        let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
        let uv = u32::from(u) | u32::from(v) << 8;
        Chroma {
            r: 409 * e + 128,
            g: -100 * d - 208 * e + 128,
            b: 516 * d + 128,
            key: uv << 8 | USED,
            // the best of five spreads tried on the kit's 18 wallpapers
            at: ((uv * 0x2D) ^ (uv >> 5)) as usize,
        }
    }

    /// The colour of luma `y` with chroma `c`, `0x00RRGGBB`.
    #[inline(always)]
    fn of(&mut self, y: u8, c: &Chroma) -> u32 {
        let key = c.key | u32::from(y);
        let at = (usize::from(y) ^ c.at) % MEMO;
        let (k, px) = self.memo[at];
        if k == key {
            return px;
        }
        let l = 298 * (i32::from(y) - 16);
        let to8 = |v: i32| (v >> 8).clamp(0, 255) as u8;
        let (r, g, b) = look::apply_with(
            &self.curve,
            self.original,
            to8(l + c.r),
            to8(l + c.g),
            to8(l + c.b),
        );
        let px = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        self.memo[at] = (key, px);
        px
    }

    /// One row: `y`, `u` and `v` its planes, `cur` and `next` the
    /// Floyd-Steinberg errors of this row and the next (a word a pixel,
    /// red in bits 0-9, green 10-19, blue 20-29, signed sums; a column of
    /// margin each side), `out` its pixels as `0xFFRRGGBB`, and `acc` the
    /// frost's block sums (red, green, blue), added to. `dither` false: 8
    /// bits a channel, the errors untouched.
    #[inline(never)]
    pub fn row(
        &mut self,
        (y, u, v): (&[u8; W], &[u8; W / 2], &[u8; W / 2]),
        (cur, next): (&[i32; W + 2], &mut [i32; W + 2]),
        dither: bool,
        out: &mut [u32; W],
        acc: &mut [[u32; 3]; FW],
    ) {
        let (ys, _) = y.as_chunks::<2>();
        let (outs, _) = out.as_chunks_mut::<2>();
        let (curs, _) = cur[1..].as_chunks::<2>();
        let (nexts, _) = next.as_chunks_mut::<2>();
        // Floyd-Steinberg with its errors carried (R616): `right` the 7/16
        // for the next pixel, `q0` and `q1` the row below's sums still
        // open; each of the row below's words written once, final.
        let (mut right, mut q0, mut q1) = (0i32, 0i32, 0i32);
        // The block's sums, two channels in a word (8 x 255 a row of one).
        let (mut rb, mut gg) = (0u32, 0u32);
        let mut acc = acc.iter_mut();
        let pairs = ys.iter().zip(u.iter().zip(v)).zip(outs);
        for (i, (((ys, (&u, &v)), outs), (curs, nexts))) in
            pairs.zip(curs.iter().zip(nexts)).enumerate()
        {
            let c = Self::chroma(u, v);
            for ((&y, o), (&above, below)) in ys.iter().zip(outs).zip(curs.iter().zip(nexts)) {
                let px = self.of(y, &c);
                rb += px & 0x00FF_00FF;
                gg += px >> 8 & 0xFF;
                if !dither {
                    *o = 0xFF00_0000 | px;
                    continue;
                }
                let e = (above + right + BIAS) as u32;
                // The channel's level with its share of the error (a
                // sixteenth, toward zero as `/ 16` rounds).
                let with = |v: u32, field: u32| {
                    let e = (field & 0x3FF) as i32 - 512;
                    ((v & 0xFF) as i32 + ((e + (e >> 31 & 15)) >> 4) + BELOW) as usize % 512
                };
                let r = self.five[with(px >> 16, e)];
                let g = self.six[with(px >> 8, e >> 10)];
                let b = self.five[with(px, e >> 20)];
                *o = 0xFF00_0000
                    | u32::from(r & 0xFF) << 16
                    | u32::from(g & 0xFF) << 8
                    | u32::from(b & 0xFF);
                let left = |v: u16| i32::from(v as i16 >> 8);
                let e = left(r) + (left(g) << 10) + (left(b) << 20);
                // 7 right, 3 below left, 5 below, 1 below right.
                right = e * 7;
                *below = q0 + e * 3;
                q0 = q1 + e * 5;
                q1 = e;
            }
            if i % (CELL / 2) == CELL / 2 - 1 {
                if let Some(a) = acc.next() {
                    a[0] += rb >> 16;
                    a[1] += gg;
                    a[2] += rb & 0xFFFF;
                }
                (rb, gg) = (0, 0);
            }
        }
        if dither {
            // The row below's last two: the last pixel's and the margin's.
            (next[W], next[W + 1]) = (q0, q1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every rounding the row looks up is the plain sum's, and the error
    /// that can reach a level stays inside the table.
    #[test]
    fn the_levels_reach_what_the_errors_can() {
        let mut worst = 0;
        for bits in [5, 6] {
            for v in -BELOW..512 - BELOW {
                let t = level(v, bits);
                let (shown, e) = (i32::from(t & 0xFF), i32::from(t as i16 >> 8));
                assert_eq!(shown + e, v.clamp(0, 255));
                worst = worst.max(e.abs());
            }
        }
        // Seven, five, three and one sixteenths of it, all the same way.
        assert!(worst < BELOW, "{worst}");
        assert!(16 * worst < 512, "a channel's sum leaves its ten bits");
    }

    /// The memo gives the colour the sums give, for every (Y, U, V) on a
    /// grid, asked twice, at two picture settings.
    #[test]
    fn a_remembered_colour_is_the_one_made() {
        let mut c = Colours::new();
        for (step, original) in [(look::DEFAULT_STEP, false), (7, false), (0, true)] {
            c.set(step, original);
            let curve = look::curve(step, original);
            for u in (0..=255u8).step_by(5) {
                for v in (0..=255u8).step_by(3) {
                    let ch = Colours::chroma(u, v);
                    for y in (0..=255u8).step_by(15) {
                        let l = 298 * (i32::from(y) - 16);
                        let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
                        let to8 = |v: i32| ((v + 128) >> 8).clamp(0, 255) as u8;
                        let (r, g, b) = look::apply_with(
                            &curve,
                            original,
                            to8(l + 409 * e),
                            to8(l - 100 * d - 208 * e),
                            to8(l + 516 * d),
                        );
                        let want = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
                        assert_eq!(c.of(y, &ch), want);
                        assert_eq!(c.of(y, &ch), want);
                    }
                }
            }
        }
    }
}
