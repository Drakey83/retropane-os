//! The film seen last as it was left, kept large for the ring's Videos card
//! (R1111, ADR-0042 decision 19).
//!
//! Rule 0. A phone keeps every film's picture at one middling size and
//! decodes one again for a larger place; a desktop player takes a picture
//! as it closes, and the window waits for it. Only one film is shown large
//! here, so only one is kept, at that place's very size: the frame on the
//! panel stays lent when the rest of the film's memory goes back, and is
//! written a strip at a time while nothing moves. Leaving a film costs no
//! more than before, and nothing is decoded again.
//!
//! The kept file is one run of blocks: a sector that says it is ours, one
//! that names the film, then the strips. The name is struck off before the
//! first strip and written after the last, so power lost in between leaves
//! none, never a mixed one.

use rp_hal_api::BlockDevice;
pub use rp_video::draw::Turn;

use crate::{
    coverart::{find_run, kept_run},
    film::to565,
};

/// Its size: the card's place for it.
pub const LARGE: (u16, u16) = (424, 238);
/// Rows of a strip, and how many there are.
pub const ROWS: u16 = 12;
/// See [`ROWS`].
pub const STRIPS: u16 = LARGE.1.div_ceil(ROWS);
/// A strip's bytes (the last one's too, its last rows black).
pub const STRIP_BYTES: usize = LARGE.0 as usize * ROWS as usize * 2;
const EACH: u32 = STRIP_BYTES.div_ceil(512) as u32;
const _: () = assert!(EACH as usize * 512 <= crate::films::ROOM);

const FILE: &str = "RPSYS/FILMBIG.RPC";
const MAGIC: [u8; 16] = *b"RetroPane large\x01";
const NAME: u32 = 1;
const BLOCKS: u32 = 2 + EACH * STRIPS as u32;

/// The widest film read ([`strip`]).
const WIDEST: usize = 768;

/// Which film's picture is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The film's key; 0: none.
    pub key: u64,
    /// Another number for another picture.
    pub count: u8,
    /// It is all there; false: on its way.
    pub whole: bool,
}

/// A frame of 2700G memory with a film's picture in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot {
    /// Its first byte.
    pub at: usize,
    /// Bytes a row, and rows before its chroma.
    pub stride: usize,
    /// See [`Self::stride`].
    pub rows: usize,
    /// The film's size, upright.
    pub size: (u16, u16),
    /// Which way up it lies.
    pub turn: Turn,
}

fn head() -> [u8; 512] {
    let mut h = [0; 512];
    h[..16].copy_from_slice(&MAGIC);
    h
}

fn name<D: BlockDevice>(card: &mut D, lba: u32, k: Kept) -> Result<(), &'static str> {
    let mut b = [0; 512];
    b[..8].copy_from_slice(&k.key.to_le_bytes());
    b[8] = k.count;
    card.write_blocks(lba + NAME, &b)
        .map_err(|_| "the card not writable")
}

/// What the install's card keeps.
pub fn recall<D: BlockDevice>(card: &mut D, start: u32) -> Kept {
    let mut b = [0; 512];
    let there = find_run(card, start, (FILE, BLOCKS), &head())
        .is_some_and(|lba| card.read_blocks(lba + NAME, &mut b).is_ok());
    let key = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
    if !there || key == 0 {
        return Kept::default();
    }
    Kept {
        key,
        count: b[8],
        whole: true,
    }
}

/// The file ready for another picture, the one in it struck off: where it
/// starts.
///
/// # Errors
/// The card not writable, or no room on it.
#[optimize(size)]
#[inline(never)]
pub fn begin<D: BlockDevice>(card: &mut D, start: u32) -> Result<u32, &'static str> {
    let lba = kept_run(card, start, (FILE, BLOCKS), &head(), NAME..NAME + 1)?;
    name(card, lba, Kept::default())?;
    Ok(lba)
}

/// Strip `n` written from `room` ([`strip`]'s).
///
/// # Errors
/// The card not writable.
pub fn write<D: BlockDevice>(
    card: &mut D,
    lba: u32,
    n: u16,
    room: &[u8],
) -> Result<(), &'static str> {
    let room = &room[..EACH as usize * 512];
    card.write_blocks(lba + 2 + EACH * u32::from(n), room)
        .map_err(|_| "the card not writable")
}

/// All of it is there: named `k`.
///
/// # Errors
/// The card not writable.
pub fn finish<D: BlockDevice>(card: &mut D, lba: u32, k: Kept) -> Result<(), &'static str> {
    name(card, lba, k)
}

/// Strip `n` of the kept picture into `out`, if it is still `k`'s.
///
/// # Errors
/// None kept, or the card not readable.
#[optimize(size)]
#[inline(never)]
pub fn read<D: BlockDevice>(
    card: &mut D,
    start: u32,
    k: Kept,
    n: u16,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    if !k.whole || n >= STRIPS {
        return Err("no such picture kept");
    }
    let lba = find_run(card, start, (FILE, BLOCKS), &head()).ok_or("no picture on this card")?;
    let out = out.get_mut(..EACH as usize * 512).ok_or("no room")?;
    card.read_blocks(lba + NAME, out.get_mut(..512).ok_or("no room")?)
        .map_err(|_| "the card not readable")?;
    if out[..8] != k.key.to_le_bytes() {
        return Err("another card");
    }
    card.read_blocks(lba + 2 + EACH * u32::from(n), out)
        .map_err(|_| "the card not readable")?;
    Ok(STRIP_BYTES)
}

/// Where the middle of `k` of `to` parts lies along `from` pixels, in
/// 256ths of a pixel from the first one's middle.
fn along(k: usize, to: usize, from: usize) -> usize {
    ((2 * k + 1) * from * 128 / to)
        .saturating_sub(128)
        .min((from - 1) * 256)
}

/// Strip `n` of `shot`'s picture made in `out`: [`LARGE`] filled edge to
/// edge as the small picture is, each pixel between its four neighbors in
/// the film. `read` gives 2700G memory. A film on its side is stood up.
#[inline(never)]
pub fn strip(read: &mut dyn FnMut(usize, &mut [u8]), shot: &Shot, n: u16, out: &mut [u8]) {
    let (pw, ph) = (usize::from(LARGE.0), usize::from(LARGE.1));
    let (w, h) = (usize::from(shot.size.0), usize::from(shot.size.1));
    out.fill(0);
    if w < 16 || h < 16 || w > WIDEST || h > WIDEST {
        return;
    }
    let (cw, ch) = if w * ph > h * pw {
        (h * pw / ph, h)
    } else {
        (w, w * ph / pw)
    };
    let (left, top) = ((w - cw) / 2, (h - ch) / 2);
    let first = usize::from(n * ROWS);
    let many = usize::from(ROWS).min(ph.saturating_sub(first));
    // Ours at (x, y) lies at `fx`, `fy` of the film. A line is what one row
    // of the frame gives: a row of ours, or with the film on its side a
    // column, the first the frame's last.
    let fx = |x: usize| left * 256 + along(x, pw, cw);
    let fy = |y: usize| top * 256 + along(y + first, ph, ch);
    let side = shot.turn != Turn::Upright;
    let (lines, points) = if side { (pw, many) } else { (many, pw) };
    let line_at = |k: usize| match shot.turn {
        Turn::Upright => fy(k),
        Turn::Left => (w - 1) * 256 - fx(k),
        Turn::Right => fx(k),
    };
    let point_at = |k: usize| match shot.turn {
        Turn::Upright => fx(k),
        Turn::Left => fy(k),
        Turn::Right => (h - 1) * 256 - fy(k),
    };
    let across = if side { h } else { w };
    let down = if side { w } else { h };
    let (a, b) = (point_at(0), point_at(points.max(1) - 1));
    let (from, to) = (a.min(b) / 256, (a.max(b) / 256 + 2).min(across));
    let mut planes = [[0u8; WIDEST]; 3];
    let mut next = [0u8; WIDEST];
    for k in 0..lines {
        let at = line_at(k);
        for (c, plane) in planes.iter_mut().enumerate() {
            // (chroma: half as many each way, its samples between two)
            let half = usize::from(c > 0);
            let base = match c {
                0 => shot.at,
                _ => shot.at + shot.rows * shot.stride + (c - 1) * shot.stride / 2,
            };
            let (l, last) = (at >> half, (down >> half) - 1);
            let (row, mix) = ((l >> 8).min(last), l & 255);
            let (from, to) = (from >> half, to.div_ceil(1 + half).min(across >> half));
            let len = to - from;
            read(base + row * shot.stride + from, &mut plane[..len]);
            if mix > 0 && row < last {
                read(base + (row + 1) * shot.stride + from, &mut next[..len]);
                for (p, q) in plane[..len].iter_mut().zip(&next) {
                    *p = ((usize::from(*p) * (256 - mix) + usize::from(*q) * mix) >> 8) as u8;
                }
            }
        }
        for j in 0..points {
            let at = point_at(j);
            // 16ths of a step
            let one = |c: usize| {
                let half = usize::from(c > 0);
                let (from, to) = (from >> half, to.div_ceil(1 + half).min(across >> half));
                let l = at >> half;
                let i = ((l >> 8) - from).min(to - from - 1);
                let mix = l & 255;
                let (p, q) = (planes[c][i], planes[c][(i + 1).min(to - from - 1)]);
                ((usize::from(p) * (256 - mix) + usize::from(q) * mix) >> 4) as i32
            };
            let (x, y) = if side { (k, j) } else { (j, k) };
            let p = to565([one(0), one(1), one(2)], (x, y + first));
            let i = 2 * (y * pw + x);
            if let Some(b) = out.get_mut(i..i + 2) {
                b.copy_from_slice(&p.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    /// A film of `size` whose luma climbs to the right and chroma down it,
    /// lying `turn` in its frame.
    fn shot(size: (u16, u16), turn: Turn) -> (Shot, Vec<u8>) {
        let (w, h) = (usize::from(size.0), usize::from(size.1));
        let (fw, fh) = if turn == Turn::Upright {
            (w, h)
        } else {
            (h, w)
        };
        let (stride, rows) = (fw.next_multiple_of(128), fh.next_multiple_of(16));
        let mut m = vec![0u8; stride * rows * 3 / 2];
        for y in 0..h {
            for x in 0..w {
                let (px, py) = match turn {
                    Turn::Upright => (x, y),
                    Turn::Left => (y, w - 1 - x),
                    Turn::Right => (h - 1 - y, x),
                };
                m[py * stride + px] = (40 + x * 160 / w) as u8;
                let c = rows * stride + py / 2 * stride + px / 2;
                m[c] = (90 + y * 76 / h) as u8;
                m[c + stride / 2] = 128;
            }
        }
        let shot = Shot {
            at: 0,
            stride,
            rows,
            size,
            turn,
        };
        (shot, m)
    }

    fn whole((shot, m): &(Shot, Vec<u8>)) -> Vec<u16> {
        let mut out = Vec::new();
        for n in 0..STRIPS {
            let mut b = vec![0; STRIP_BYTES];
            strip(
                &mut |at, to| to.copy_from_slice(&m[at..at + to.len()]),
                shot,
                n,
                &mut b,
            );
            out.extend(b.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)));
        }
        out.truncate(usize::from(LARGE.0) * usize::from(LARGE.1));
        out
    }

    #[test]
    fn a_film_on_its_side_is_kept_as_an_upright_one() {
        for size in [(320, 240), (480, 272), (640, 360), (720, 304), (176, 144)] {
            let up = whole(&shot(size, Turn::Upright));
            for turn in [Turn::Left, Turn::Right] {
                let on = whole(&shot(size, turn));
                let far = up.iter().zip(&on).filter(|(a, b)| {
                    let of = |p: u16| [p >> 11, p >> 6 & 31, p & 31].map(i32::from);
                    of(**a).iter().zip(of(**b)).any(|(a, b)| (a - b).abs() > 1)
                });
                assert_eq!(far.count(), 0, "{size:?} {turn:?}");
            }
        }
    }

    #[test]
    fn it_has_no_steps_and_no_seams() {
        // Light climbs left to right through the whole width, by at most a
        // step of the 16-bit color and its dither from one to the next.
        for size in [(320, 240), (480, 272), (720, 304)] {
            let p = whole(&shot(size, Turn::Upright));
            let w = usize::from(LARGE.0);
            for y in [0, 11, 12, 119, 237] {
                let green = |x: usize| i32::from(p[y * w + x] >> 5 & 63);
                assert!(green(w - 4) - green(3) > 30, "{size:?}");
                for x in 1..w {
                    assert!((green(x) - green(x - 1)).abs() <= 2, "{size:?} at {x}, {y}");
                }
            }
        }
    }
}
