//! A game's last frame made its picture for the ring's Games card (R682,
//! the owner's pick A, "where you left off"): the frame it was left at,
//! small enough for the card to read in a moment, in the two sizes the page
//! shows.
//!
//! Iterate, don't imitate (rule 0). A console keeps a screenshot by
//! copying the whole screen while the game runs, or has the game's engine
//! write one (a stutter, or a picture of its quit menu). Ours costs the
//! game nothing: the frame is still in the 2700G's memory after the game
//! has let go of the chip, so it is made then, straight from there, one row
//! of the screen at a time (no copy of the frame in RAM), each pixel the
//! mean of the ones it stands for, seen through the game's own brightness.
//!
//! One way for every game: a port's runner makes it from its own screen, the
//! shell from the plane an old Windows Mobile program left on the chip.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The game's own screen.
pub const SCREEN: (usize, usize) = (640, 480);
/// The sizes made, one after the other in the file: the page's large
/// picture and a game's among all of them (`rp_app_home`'s).
pub const SIZES: [(usize, usize); 2] = [(448, 280), (144, 84)];
/// A picture file's bytes, 16 bits a pixel.
pub const BYTES: usize = 2 * (SIZES[0].0 * SIZES[0].1 + SIZES[1].0 * SIZES[1].1);

/// The pixels of the wider picture's row.
pub const WIDEST: usize = SIZES[0].0;

/// The pictures of a game that fills [`SCREEN`], as [`pictures_of`].
pub fn pictures(px: impl Fn(usize, usize) -> u16, lane: impl Fn(u8) -> u8, out: &mut [u8]) -> bool {
    pictures_of(SCREEN, px, lane, out, &mut [[0; 3]; WIDEST])
}

/// The pictures of a game's screen of `w` by `h` pixels (wider than the
/// pictures; the middle of one that is taller than wide), `px` a pixel of it upright, into
/// `out`, each filled whole and cut alike above and below, each lane (8
/// bits) through `lane`, the game's own brightness. `false`, and nothing
/// written, if `out` is short. `sum` is worked in: a row's sums, 5 KB, lent
/// by a caller whose stack can't hold them.
pub fn pictures_of(
    (w, h): (usize, usize),
    px: impl Fn(usize, usize) -> u16,
    lane: impl Fn(u8) -> u8,
    out: &mut [u8],
    sum: &mut [[u32; 3]; WIDEST],
) -> bool {
    let Some(mut out) = out.get_mut(..BYTES) else {
        return false;
    };
    for (tw, th) in SIZES {
        // In parts of a pixel: one of the game's is `tw` of them each way,
        // one of the picture's `w`, so every share is a whole number.
        let top = (h * tw - th * w) / 2;
        for ty in 0..th {
            sum.fill([0; 3]);
            let (from, to) = (top + ty * w, top + (ty + 1) * w);
            for y in from / tw..to.div_ceil(tw) {
                let tall = to.min((y + 1) * tw) - from.max(y * tw);
                // (`first` stepped, never divided: the X51v has no divide)
                let mut first = 0;
                for x in 0..w {
                    let p = px(x, y);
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
            for (o, s) in row.as_chunks_mut::<2>().0.iter_mut().zip(&*sum) {
                let all = (w * w) as u32;
                let one = |k: usize, top: u32| {
                    // (to 8 bits, through the table, and back)
                    // (divided first: the whole sum times 255 is past 32
                    // bits, and lost here is under a 400,000th)
                    let v = ((s[k] / top * 255 + all / 2) / all).min(255) as u8;
                    ((u32::from(lane(v)) * top + 127) / 255) as u16
                };
                *o = (one(0, 31) << 11 | one(1, 63) << 5 | one(2, 31)).to_le_bytes();
            }
            out = rest;
        }
    }
    true
}

/// The glass, as it is held.
pub const GLASS: (usize, usize) = (480, 640);

/// Where in the 2700G's memory an old program's pictures are put aside while
/// it runs, whole glasses, one after the other: what is on the glass as it
/// ends is most often its own quit menu. Neither the 3D core nor the shell
/// uses them then.
///
/// Rule 0. A console keeps the frame its quit menu is drawn over because its
/// games tell it; these can't. The chip copies one in 5 ms of its own time,
/// every ten seconds.
pub const ASIDE: [usize; 2] = [0x0013_0000, 0x0070_0000];
/// Four words after the first: [`ASIDE_MARK`], when each was made (the OS
/// timer's ticks), and which there are (a bit each).
pub const ASIDE_SAYS: usize = ASIDE[0] + GLASS.0 * GLASS.1 * 2;
/// The words are an old program's.
pub const ASIDE_MARK: u32 = 0x4544_4953;
/// One is made so often, and one that is to be shown is so old, ms.
pub const ASIDE_EVERY: u32 = 10_000;
/// (a quit menu is up a few seconds)
pub const ASIDE_OLD: u32 = 6_000;

/// Which picture put aside is to be shown of a program that ended at `now`
/// (ticks, `per_ms` of them a millisecond): the newest that is old enough.
#[must_use]
pub fn aside(says: [u32; 4], now: u32, per_ms: u32) -> Option<usize> {
    if says[0] != ASIDE_MARK {
        return None;
    }
    (0..2)
        .filter(|&k| says[3] & 1 << k != 0)
        .map(|k| (now.wrapping_sub(says[1 + k]) / per_ms, k))
        .filter(|&(ms, _)| ms >= ASIDE_OLD)
        .min()
        .map(|(_, k)| k)
}

/// What [`lies`] works in: a sum for each row of the glass and each column.
pub type Lines = [u32; GLASS.0 + GLASS.1];

/// Whether the picture on the glass lies on its side, told by the picture:
/// `None` if it can't be.
///
/// Iterate: a program that writes the glass's own pixels never says which way
/// up they are. Windows Mobile didn't need to know, and which buttons it asks
/// for is a poor witness (Pocket Wolf3D and Pocket SOD ask for an upright
/// program's and draw sideways, Pocket Heretic the other way round). But a
/// picture has a floor and a sky, bars across it and lines of words: from one
/// row to the next it changes more than from one column to the next. Both the
/// steps between neighbours and the whole spread have to say so, and clearly.
/// Over the emulator's pictures of 9 such programs none was told wrong.
pub fn lies(px: impl Fn(usize, usize) -> u16, lines: &mut Lines) -> Option<bool> {
    lines.fill(0);
    let (cols, rows) = lines.split_at_mut(GLASS.0);
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, col) in cols.iter_mut().enumerate() {
            let p = u32::from(px(x, y));
            let light = (p >> 11) * 2 + (p >> 5 & 0x3F) + (p & 0x1F) * 2;
            *row += light;
            *col += light;
        }
    }
    // Sixteenths of a light, the mean of a line; the steps and the spread.
    let told = |all: &mut [u32], across: u32| {
        let n = all.len() as u32;
        all.iter_mut().for_each(|v| *v = *v * 16 / across);
        let mean = all.iter().sum::<u32>() / n;
        let steps: u32 = all.windows(2).map(|w| w[0].abs_diff(w[1])).sum();
        let far = |v: &u32| (v.abs_diff(mean) * v.abs_diff(mean)) >> 4;
        (
            u64::from(steps * 16 / n),
            u64::from(all.iter().map(far).sum::<u32>() / n),
        )
    };
    let (down, wide) = (told(rows, GLASS.0 as u32), told(cols, GLASS.1 as u32));
    // (nearly one color has no way up)
    if down.1 + wide.1 < 64 {
        return None;
    }
    let clearly = |a: (u64, u64), b: (u64, u64)| {
        a.0 > b.0 && a.1 > b.1 && a.0 * a.0 * a.1 > 5 * b.0 * b.0 * b.1
    };
    match (clearly(wide, down), clearly(down, wide)) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_shown_is_from_before_the_quit_menu() {
        let at = |ms: u32| ms.wrapping_mul(3250);
        let says = [ASIDE_MARK, at(20_000), at(30_000), 3];
        // (the newest, or the one before it when that is the menu's)
        assert_eq!(aside(says, at(37_000), 3250), Some(1));
        assert_eq!(aside(says, at(33_000), 3250), Some(0));
        // none made, or not old enough, or another's words there
        assert_eq!(aside([says[0], 0, says[2], 2], at(33_000), 3250), None);
        assert_eq!(aside([0, says[1], says[2], 3], at(37_000), 3250), None);
        // (the timer goes round)
        let late = [ASIDE_MARK, at(8_000).wrapping_neg(), 0, 1];
        assert_eq!(aside(late, at(1_000), 3250), Some(0));
    }

    #[test]
    fn a_picture_on_its_side_is_told_and_one_of_nothing_is_not() {
        // a sky, a floor, a wall between them and a bar with numbers in it
        let scene = |x: usize, y: usize| match y {
            0..200 => 0x5D7F,
            200..380 => [0x8410, 0x7BCF][x / 60 % 2],
            380..540 => 0x3140,
            _ => [0x0000, 0xFFFF][usize::from(y % 10 < 5 && x % 7 < 6)],
        };
        let mut lines = [0; GLASS.0 + GLASS.1];
        assert_eq!(lies(scene, &mut lines), Some(false));
        let turned = |x: usize, y: usize| scene(639 - y, x * 639 / 479);
        assert_eq!(lies(turned, &mut lines), Some(true));
        assert_eq!(lies(|_, _| 0x1234, &mut lines), None);
        assert_eq!(lies(|_, _| 0xFFFF, &mut lines), None);
    }

    /// The pictures of real programs (`RP_WAYS`: files of the glass as .ppm,
    /// `:` between them), said one by one.
    #[test]
    #[ignore = "reads pictures from the PC"]
    fn real_pictures() {
        let mut lines = [0; GLASS.0 + GLASS.1];
        for f in std::env::var("RP_WAYS").unwrap().split(';') {
            let b = std::fs::read(f).unwrap();
            let px = &b[b.len() - 480 * 640 * 3..];
            let at = |x: usize, y: usize| {
                let p = &px[(y * 480 + x) * 3..];
                u16::from(p[0] >> 3) << 11 | u16::from(p[1] >> 2) << 5 | u16::from(p[2] >> 3)
            };
            std::println!("{:?} {f}", lies(at, &mut lines));
        }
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
        let f = |x: usize, y: usize| match (x < 320, y < 40) {
            (_, true) => 0x001F,
            (true, _) => 0xF800,
            _ => 0x07E0,
        };
        let mut out = vec![0; BYTES];
        assert!(pictures(f, |v| v, &mut out));
        for (k, (w, h)) in SIZES.into_iter().enumerate() {
            for y in [0, h / 2, h - 1] {
                assert_eq!(get(&out, k, 0, y), 0xF800);
                assert_eq!(get(&out, k, w / 2 - 1, y), 0xF800, "{k} {y}");
                assert_eq!(get(&out, k, w / 2, y), 0x07E0);
                assert_eq!(get(&out, k, w - 1, y), 0x07E0);
            }
        }
    }

    /// A program held upright (480 x 640): its middle, no wider than it is.
    #[test]
    fn an_upright_screen_gives_its_middle() {
        let f = |x: usize, y: usize| match (x < 240, (171..469).contains(&y)) {
            (_, false) => 0x001F,
            (true, _) => 0xF800,
            _ => 0x07E0,
        };
        let mut out = vec![0; BYTES];
        assert!(pictures_of(
            (480, 640),
            f,
            |v| v,
            &mut out,
            &mut [[9; 3]; WIDEST]
        ));
        for (k, (w, h)) in SIZES.into_iter().enumerate() {
            for y in [2, h / 2, h - 3] {
                assert_eq!(get(&out, k, 0, y), 0xF800, "{k} {y}");
                assert_eq!(get(&out, k, w - 1, y), 0x07E0, "{k} {y}");
            }
        }
    }

    #[test]
    fn a_short_room_writes_nothing() {
        let mut out = vec![7; BYTES];
        assert!(!pictures(|_, _| 0xFFFF, |v| v, &mut out[1..]));
        assert!(out.iter().all(|&b| b == 7));
    }
}
