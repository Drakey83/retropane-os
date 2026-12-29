//! Letters for old programs: one drawing of each, made any size.
//!
//! Rule 0. Windows Mobile runs a font engine on the device for each size a
//! program asks for. Here a letter drawn large on the PC is averaged down
//! by area, which is what a font engine's smoothing works out, and kept, so
//! each letter and size is worked out once.

use alloc::vec::Vec;

use super::letter_art::{COVER, LETTERS, SIZE, SPACE};

/// A letter at a size.
#[derive(Clone, Debug, Default)]
pub struct Letter {
    /// How wide its pixels are.
    pub w: i32,
    /// How high.
    pub h: i32,
    /// Right of the pen.
    pub left: i32,
    /// Below the line's top.
    pub top: i32,
    /// How far to the next.
    pub advance: i32,
    /// Its pixels, 0 to 255, row after row.
    pub cover: Vec<u8>,
}

/// A size's line, its height in pixels.
#[must_use]
pub const fn line(size: i32) -> i32 {
    (SIZE[2] * size + SIZE[0] / 2) / SIZE[0]
}

/// From a line's top to what the letters stand on.
#[must_use]
pub const fn ascent(size: i32) -> i32 {
    (SIZE[1] * size + SIZE[0] / 2) / SIZE[0]
}

/// The most letters kept; past it they are worked out again.
const KEPT: usize = 256;

/// Those worked out: by character, size and whether bold.
#[derive(Debug, Default)]
pub struct Letters {
    kept: Vec<((u16, i32, bool), Letter)>,
}

impl Letters {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { kept: Vec::new() }
    }

    /// `c` at `size`.
    pub fn get(&mut self, c: u16, size: i32, bold: bool) -> Letter {
        let key = (c, size, bold);
        match self.kept.binary_search_by_key(&key, |k| k.0) {
            Ok(at) => self.kept[at].1.clone(),
            Err(mut at) => {
                if self.kept.len() >= KEPT {
                    self.kept.clear();
                    at = 0;
                }
                let made = make(c, size, bold);
                self.kept.insert(at, (key, made.clone()));
                made
            }
        }
    }
}

/// Pixel `i` of the drawing, 0 to 15.
fn drawn(i: usize) -> u32 {
    let b = COVER.get(i / 2).copied().unwrap_or(0);
    u32::from(if i.is_multiple_of(2) { b >> 4 } else { b & 15 })
}

fn make(c: u16, size: i32, bold: bool) -> Letter {
    let near = |v: i32| (v * size + SIZE[0] / 2).div_euclid(SIZE[0]);
    let more = i32::from(bold) * (1 + size / 32);
    let at = match c {
        0x21..=0x7E => usize::from(c - 0x21),
        0xA1..=0xFF => usize::from(c - 0xA1) + 0x5E,
        0x20 | 0xA0 => {
            return Letter {
                advance: near(i32::from(SPACE)) + more,
                ..Letter::default()
            };
        }
        0..0x20 => return Letter::default(),
        // (Windows' dashes and quotes, as the plain ones)
        0x2013 | 0x2014 => 0x0C,
        0x2018 | 0x2019 => 0x06,
        0x201C | 0x201D => 0x01,
        _ => 0x1E,
    };
    let (from, w, h, left, top, advance) = LETTERS[at];
    let (w, h) = (i32::from(w), i32::from(h));
    let (left, top) = (i32::from(left), i32::from(top));
    let from = 2 * usize::from(from);
    // (in 1/`size`ths of a drawn pixel, a made one is `SIZE[0]` of them)
    let one = SIZE[0];
    let (l, t) = ((left * size).div_euclid(one), (top * size).div_euclid(one));
    let end = |v: i32| (v * size + one - 1).div_euclid(one);
    let (nw, nh) = (end(left + w) - l, end(top + h) - t);
    let share = |k: i32, d: i32| {
        // how much of made pixel `k` drawn pixel `d` covers
        let (a, b) = (k * one, (k + 1) * one);
        (b.min((d + 1) * size) - a.max(d * size)).max(0)
    };
    let wide = nw + more;
    let mut cover = alloc::vec![0u8; (wide * nh) as usize];
    let whole = (one * one * 15).cast_unsigned();
    for y in 0..nh {
        for x in 0..nw {
            let (px, py) = (l + x, t + y);
            let span = |p: i32, f: i32, n: i32| {
                let a = (p * one).div_euclid(size) - f;
                let b = ((p + 1) * one - 1).div_euclid(size) - f;
                a.max(0)..(b + 1).min(n)
            };
            let mut sum = 0;
            for dy in span(py, top, h) {
                let sy = share(py, dy + top).cast_unsigned();
                for dx in span(px, left, w) {
                    let sx = share(px, dx + left).cast_unsigned();
                    sum += sx * sy * drawn(from + (dy * w + dx) as usize);
                }
            }
            let v = ((sum * 255 + whole / 2) / whole).min(255) as u8;
            // (bold is the letter again beside itself)
            for b in 0..=more {
                let to = &mut cover[(y * wide + x + b) as usize];
                *to = (*to).max(v);
            }
        }
    }
    Letter {
        w: wide,
        h: nh,
        left: l,
        top: t,
        advance: near(i32::from(advance)) + more,
        cover,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_at_its_own_size_is_the_drawing() {
        let a = make(0x41, SIZE[0], false);
        let (from, w, h, ..) = LETTERS[0x20];
        assert_eq!((a.w, a.h), (i32::from(w), i32::from(h)));
        for (k, &c) in a.cover.iter().enumerate() {
            assert_eq!(u32::from(c), 17 * drawn(2 * usize::from(from) + k));
        }
    }

    #[test]
    fn a_letter_keeps_its_ink_at_every_size() {
        let ink = |size| {
            let g = make(0x4F, size, false);
            let sum: u32 = g.cover.iter().map(|&c| u32::from(c)).sum();
            f64::from(sum) / 255.0 / f64::from(size * size)
        };
        let own = ink(SIZE[0]);
        for size in [6, 9, 13, 19, 26, 40, 64] {
            assert!((ink(size) / own - 1.0).abs() < 0.03, "{size}");
        }
    }

    #[test]
    fn a_letter_is_worked_out_once() {
        let mut l = Letters::new();
        let a = l.get(0x61, 13, true);
        assert_eq!(a.cover, l.get(0x61, 13, true).cover);
        assert_eq!(l.kept.len(), 1);
        for c in 0..1000 {
            l.get(c, 13, false);
        }
        assert!(l.kept.len() <= KEPT);
    }
}
