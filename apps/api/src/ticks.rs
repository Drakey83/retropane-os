//! A dial's scale as a line of words: a short tick and a tall one, each two
//! pixels wide and a step on, standing on the tall one's foot, and four short
//! ones as one letter (a drag's frame has some 30 letters to blend, not 73:
//! a millisecond of the 2700G's, by its model). A whole scale is one command of a frame's 256, wherever it stands.
//!
//! Iterate (rule 0): a skin's dial is one long bitmap of its scale (a
//! radio's 500 stations: 3,000 pixels, 600 KB). Radio's was a rectangle a
//! tick (72 commands), then a picture of ten ticks laid along it (R1068),
//! which fell back to the rectangles with the pictures' store full, and with
//! the keyboard up those overran the frame and marks went missing. Letters
//! need no store: 700 bytes in the image, kept on the 2700G as every word's
//! are and blended as exactly. Lent to every app by number as the fonts are
//! ([`crate::sheet`]).

use rp_draw::{Font, Glyph};

/// From one tick to the next, in pixels.
pub const STEP: u16 = 6;
/// A tall tick's height.
pub const TALL_H: u16 = 51;
/// A short tick's height.
pub const SHORT_H: u16 = 27;
/// How far below a tall tick's top a short one begins.
pub const SHORT_AT: u16 = 12;
/// The short tick's letter.
pub const SHORT: u8 = b'0';
/// The tall tick's letter.
pub const TALL: u8 = b'1';
/// The letter of four short ticks.
pub const FOUR: u8 = b'2';

/// The marks of a scale written as letters into `out`: `tall` says which of
/// the `n` are, four short ones together one letter. The letters used.
pub fn line(out: &mut [u8], n: usize, tall: impl Fn(usize) -> bool) -> usize {
    let (mut k, mut at) = (0, 0);
    while at < n && k < out.len() {
        let (c, on) = if tall(at) {
            (TALL, 1)
        } else if at + 4 <= n && !(at + 1..at + 4).any(&tall) {
            (FOUR, 4)
        } else {
            (SHORT, 1)
        };
        out[k] = c;
        (k, at) = (k + 1, at + on);
    }
    k
}

/// The ticks: text drawn with them stands on the tall one's foot.
pub static TICKS: Font = Font {
    line: TALL_H as u8,
    ascent: TALL_H as u8,
    first: SHORT,
    glyphs: &[
        ticks(SHORT_AT, 1, &[255; 2 * SHORT_H as usize]),
        ticks(0, 1, &[255; 2 * TALL_H as usize]),
        ticks(SHORT_AT, 4, &FOUR_SHORT),
    ],
    glow: None,
    glows: false,
    more: None,
};

/// Four short ticks' width, and their coverage.
const FOUR_W: usize = 3 * STEP as usize + 2;
static FOUR_SHORT: [u8; FOUR_W * SHORT_H as usize] = {
    let mut c = [0; FOUR_W * SHORT_H as usize];
    let mut i = 0;
    while i < c.len() {
        if i % FOUR_W % (STEP as usize) < 2 {
            c[i] = 255;
        }
        i += 1;
    }
    c
};

/// `n` ticks as one letter, their top `at` below the tall one's.
const fn ticks(at: u16, n: u16, cover: &'static [u8]) -> Glyph {
    let w = (n - 1) * STEP + 2;
    Glyph {
        w: w as u8,
        h: (cover.len() / w as usize) as u8,
        left: 0,
        top: (TALL_H - at) as i8,
        advance: (n * STEP) as u8,
        cover,
        sub: 0,
    }
}

#[cfg(test)]
#[test]
fn a_scales_line_holds_every_mark_once() {
    for n in 0..90 {
        for every in [1, 3, 5, 10, 100] {
            for from in 0..every.min(12) {
                let tall = |k: usize| (k + from).is_multiple_of(every);
                let mut b = [0; 90];
                let k = line(&mut b, n, tall);
                assert_eq!(usize::from(TICKS.width(&b[..k])), n * usize::from(STEP));
                let mut at = 0;
                for &c in &b[..k] {
                    let on = if c == FOUR { 4 } else { 1 };
                    assert!((at..at + on).all(|m| tall(m) == (c == TALL)));
                    at += on;
                }
                assert_eq!(at, n);
            }
        }
    }
}
