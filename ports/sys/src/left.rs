//! A game's last frame made its picture for the ring's Games card (R682,
//! the pick A): the frame it was left at, small enough for the card to read
//! in a moment, in the two sizes the page shows.
//!
//! Iterate, don't imitate (rule 0). A console keeps a screenshot by
//! copying the whole screen while the game runs, or has the game's engine
//! write one (a stutter, or a picture of its quit menu). Ours costs the
//! game nothing: the frame is still in the 2700G's memory after the game
//! has let go of the chip, so it is made then, straight from there, one row
//! of the screen at a time (no copy of the frame in RAM), each pixel the
//! mean of the ones it stands for, seen through the game's own brightness.

use crate::gfx::picture_lane;

/// The screen, upright, and a game's picture on it: turned a quarter, its
/// left edge at the screen's foot (`RP_TURN_RIGHT`).
const SCREEN: (usize, usize) = (480, 640);
/// The sizes made, one after the other in the file: the page's large
/// picture and a game's among all of them (`rp_app_home`'s).
pub const SIZES: [(usize, usize); 2] = [(448, 280), (144, 84)];
/// A picture file's bytes, 16 bits a pixel.
pub const BYTES: usize = 2 * (SIZES[0].0 * SIZES[0].1 + SIZES[1].0 * SIZES[1].1);

/// Pixel (`x`, `y`) of the game's 640 x 480 in the screen's memory.
fn at(frame: &[u8], x: usize, y: usize) -> u16 {
    let i = ((SCREEN.1 - 1 - x) * SCREEN.0 + y) * 2;
    frame
        .get(i..i + 2)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

/// The pictures of `frame` (the screen, 16 bits a pixel, rows with nothing
/// between them) into `out`, each filled whole and cut alike above and
/// below, through the game's tone table `tone` if it had one. `false`, and
/// nothing written, if either is short.
pub fn pictures(frame: &[u8], tone: Option<&[u8; 17]>, out: &mut [u8]) -> bool {
    let (w, h) = (SCREEN.1, SCREEN.0);
    if frame.len() < w * h * 2 {
        return false;
    }
    let Some(mut out) = out.get_mut(..BYTES) else {
        return false;
    };
    for (tw, th) in SIZES {
        // In parts of a pixel: one of the game's is `tw` of them each way,
        // one of the picture's `w`, so every share is a whole number.
        let top = (h * tw - th * w) / 2;
        for ty in 0..th {
            let mut sum = [[0u32; 3]; SIZES[0].0];
            let (from, to) = (top + ty * w, top + (ty + 1) * w);
            for y in from / tw..to.div_ceil(tw) {
                let tall = to.min((y + 1) * tw) - from.max(y * tw);
                // (`first` stepped, never divided: the X51v has no divide)
                let mut first = 0;
                for x in 0..w {
                    let p = at(frame, x, y);
                    let p = [p >> 11, p >> 5 & 0x3F, p & 0x1F].map(u32::from);
                    // it is in one of the picture's pixels, or in two
                    let (l, r) = (x * tw, (x + 1) * tw);
                    if l >= (first + 1) * w {
                        first += 1;
                    }
                    let cut = r.min((first + 1) * w);
                    for (tx, wide) in [(first, cut - l), (first + 1, r - cut)] {
                        if let Some(s) = sum.get_mut(tx).filter(|_| wide > 0) {
                            for (s, c) in s.iter_mut().zip(p) {
                                *s += c * (wide * tall) as u32;
                            }
                        }
                    }
                }
            }
            let (row, rest) = out.split_at_mut(tw * 2);
            for (o, s) in row.as_chunks_mut::<2>().0.iter_mut().zip(&sum) {
                let all = (w * w) as u32;
                let lane = |k: usize, top: u32| {
                    // (to 8 bits, through the table, and back)
                    // (divided first: the whole sum times 255 is past 32
                    // bits, and lost here is under a 400,000th)
                    let v = ((s[k] / top * 255 + all / 2) / all).min(255) as u8;
                    let v = tone.map_or(v, |t| picture_lane(t, v));
                    ((u32::from(v) * top + 127) / 255) as u16
                };
                *o = (lane(0, 31) << 11 | lane(1, 63) << 5 | lane(2, 31)).to_le_bytes();
            }
            out = rest;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// The screen's memory of a game's picture.
    fn screen(px: impl Fn(usize, usize) -> u16) -> Vec<u8> {
        let mut f = vec![0; 640 * 480 * 2];
        for y in 0..480 {
            for x in 0..640 {
                let i = ((639 - x) * 480 + y) * 2;
                f[i..i + 2].copy_from_slice(&px(x, y).to_le_bytes());
            }
        }
        f
    }

    fn get(out: &[u8], k: usize, x: usize, y: usize) -> u16 {
        let from = if k == 0 { 0 } else { 448 * 280 * 2 };
        let i = from + (y * SIZES[k].0 + x) * 2;
        u16::from_le_bytes([out[i], out[i + 1]])
    }

    #[test]
    fn a_game_s_last_frame_is_upright_whole_and_its_own_colors() {
        // red to the left of the middle, green to the right, a blue band
        // over the top 40 rows (cut from both sizes)
        let f = screen(|x, y| match (x < 320, y < 40) {
            (_, true) => 0x001F,
            (true, _) => 0xF800,
            _ => 0x07E0,
        });
        let mut out = vec![0; BYTES];
        assert!(pictures(&f, None, &mut out));
        for (k, (w, h)) in SIZES.into_iter().enumerate() {
            for y in [0, h / 2, h - 1] {
                assert_eq!(get(&out, k, 0, y), 0xF800);
                assert_eq!(get(&out, k, w / 2 - 1, y), 0xF800, "{k} {y}");
                assert_eq!(get(&out, k, w / 2, y), 0x07E0);
                assert_eq!(get(&out, k, w - 1, y), 0x07E0);
            }
        }
    }

    #[test]
    fn a_flat_color_stays_itself_and_the_game_s_brightness_is_in_it() {
        let f = screen(|_, _| 0x8410);
        let mut out = vec![0; BYTES];
        assert!(pictures(&f, None, &mut out));
        assert!(out.as_chunks::<2>().0.iter().all(|p| *p == [0x10, 0x84]));
        let day = crate::gfx::picture_table(crate::gfx::PICTURE_STEPS);
        assert!(pictures(&f, Some(&day), &mut out));
        let v = get(&out, 0, 100, 100) >> 5 & 0x3F;
        let want = u32::from(picture_lane(&day, 130)) * 63 / 255;
        assert!(u32::from(v).abs_diff(want) <= 1, "{v} for {want}");
    }

    #[test]
    fn a_short_frame_or_room_writes_nothing() {
        let f = screen(|_, _| 0xFFFF);
        let mut out = vec![7; BYTES];
        assert!(!pictures(&f[1..], None, &mut out));
        assert!(!pictures(&f, None, &mut out[1..]));
        assert!(out.iter().all(|&b| b == 7));
    }
}
