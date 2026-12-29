//! The bars' own marks (the softkey bar's keyboard, the title bar's X and
//! Bluetooth's rune), each one glyph of a small font worked out by the
//! compiler from the same strokes.
//!
//! Iterate: Windows Mobile keeps such marks as bitmaps in one color each
//! (or, as here until R1128, they are drawn stroke by stroke: 26 commands
//! for the keyboard, 12 for the X, 47 for a linked rune, a third of a frame
//! on every page, and a form with the keyboard up ran out of them). A glyph
//! is one command in any color, and no picture is drawn by hand twice.

use rp_draw::{Argb, Font, Frame, Glyph, HALF};

/// The keyboard with its chevron down (it is up: a tap puts it away).
pub(crate) const KEYS_UP: u8 = Font::SHAPES;
/// The keyboard with its chevron up (it is away).
pub(crate) const KEYS_AWAY: u8 = KEYS_UP + 1;
/// The title bar's X.
pub(crate) const CLOSE: u8 = KEYS_UP + 2;
/// Bluetooth on.
pub(crate) const RUNE: u8 = CLOSE + 1;
/// Bluetooth with a device: a dot each side.
pub(crate) const RUNE_LINKED: u8 = CLOSE + 2;

/// The radar's play triangle (20 across, 28 down).
pub(crate) const PLAY: u8 = CLOSE + 3;

/// A mark as it is drawn: `B` bytes of two pixels, `w` across.
struct Ink<const B: usize> {
    w: i32,
    px: [u8; B],
}

impl<const B: usize> Ink<B> {
    const fn new(w: i32) -> Self {
        Self { w, px: [0; B] }
    }

    const fn fill(mut self, x: i32, y: i32, w: i32, h: i32) -> Self {
        let mut i = 0;
        while i < w * h {
            let at = (y + i / w) * self.w + x + i % w;
            self.px[(at / 2) as usize] |= if at % 2 == 0 { 0xF0 } else { 0x0F };
            i += 1;
        }
        self
    }

    /// 2 px ink along a line.
    const fn line(mut self, (x0, y0): (i32, i32), (x1, y1): (i32, i32)) -> Self {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let (ax, ay) = (dx.abs(), dy.abs());
        let n = if ax > ay { ax } else { ay };
        let mut k = 0;
        while k <= n {
            let x = x0 + dx * k / n;
            self = self.fill(if x < 11 { x } else { 11 }, y0 + dy * k / n, 2, 2);
            k += 1;
        }
        self
    }
}

const fn keys(away: bool) -> [u8; 405] {
    let mut m = Ink::<405>::new(30)
        .fill(0, 0, 30, 1)
        .fill(0, 17, 30, 1)
        .fill(0, 0, 1, 18)
        .fill(29, 0, 1, 18)
        .fill(8, 12, 14, 2);
    let mut k = 0;
    while k < 12 {
        // (the last of a row ends at the frame: drawn as strokes it stuck
        // out one pixel past it)
        let w = if k % 6 == 5 { 2 } else { 3 };
        m = m.fill(3 + 5 * (k % 6), 3 + 4 * (k / 6), w, 2);
        k += 1;
    }
    // the chevron, 9 wide, under the keyboard
    let mut i = 0;
    while i < 5 {
        let y = 22 + if away { 4 - i } else { i };
        m = m.fill(11 + i, y, 1, 1).fill(19 - i, y, 1, 1);
        i += 1;
    }
    m.px
}

const fn close() -> [u8; 85] {
    let mut m = Ink::<85>::new(13);
    let mut i = 0;
    while i < 6 {
        m = m.fill(2 * i, 2 * i, 3, 3).fill(10 - 2 * i, 2 * i, 3, 3);
        i += 1;
    }
    m.px
}

/// The upright and its two crossed arrowheads.
const fn rune(linked: bool) -> [u8; RUNE_BYTES] {
    let mut m = Ink::<RUNE_BYTES>::new(RUNE_W as i32)
        .fill(7, 0, 2, 19)
        .line((8, 0), (12, 4))
        .line((12, 4), (4, 13))
        .line((8, 18), (12, 14))
        .line((12, 14), (4, 5));
    if linked {
        m = m.fill(0, 8, 2, 2).fill(RUNE_W as i32 - 2, 8, 2, 2);
    }
    m.px
}

/// The rune's room across, its dots included.
pub(crate) const RUNE_W: u16 = 16;
/// (20 rows: the arrowhead's foot is one under the upright's)
const RUNE_BYTES: usize = RUNE_W as usize * 20 / 2;

/// The triangle, right-pointing, its edges in 16 steps from 4 x 4 samples
/// a pixel.
const fn play() -> [u8; 280] {
    let (w, h) = (20i32, 28i32);
    let mut px = [0u8; 280];
    let mut at = 0;
    while at < w * h {
        let (x, y) = (at % w, at / w);
        let mut hits = 0;
        let mut k = 0;
        while k < 16 {
            let dy = (8 * y + 2 * (k / 4) + 1 - 4 * h).abs();
            if dy * w <= 4 * h * w - (h / 2) * (8 * x + 2 * (k % 4) + 1) {
                hits += 1;
            }
            k += 1;
        }
        let v = if hits > 15 { 15 } else { hits as u8 };
        px[(at / 2) as usize] |= if at % 2 == 0 { v << 4 } else { v };
        at += 1;
    }
    px
}

const fn glyph(w: u8, h: u8, cover: &'static [u8]) -> Glyph {
    Glyph {
        w,
        h,
        left: 0,
        top: h as i8,
        advance: w,
        cover,
        sub: HALF,
    }
}

static GLYPHS: [Glyph; 6] = [
    glyph(30, 27, &const { keys(false) }),
    glyph(30, 27, &const { keys(true) }),
    glyph(13, 13, &const { close() }),
    glyph(RUNE_W as u8, 20, &const { rune(false) }),
    glyph(RUNE_W as u8, 20, &const { rune(true) }),
    glyph(20, 28, &const { play() }),
];

/// The shade of the bars' other shapes (minimize, the speaker, the battery)
/// in either look, as in every kit since they were picked: [`Font::SHAPES`].
static MARKS: Font = Font {
    line: 28,
    ascent: 27,
    first: Font::SHAPES,
    glyphs: &GLYPHS,
    glow: None,
    glows: false,
    more: None,
};

/// `mark` with its top left at `x`, `y`.
pub(crate) fn mark(f: &mut Frame, x: u16, y: u16, color: Argb, mark: u8) {
    let h = MARKS.glyph(mark).map_or(0, |g| g.h);
    f.text(x, y + u16::from(h), &MARKS, color, &[mark]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(m: u8) -> std::string::String {
        let g = MARKS.glyph(m).unwrap();
        assert!(g.whole());
        let w = usize::from(g.w);
        let mut out = std::string::String::new();
        for i in 0..w * usize::from(g.h) {
            let b = g.cover[i / 2] >> if i % 2 == 0 { 4 } else { 0 } & 15;
            out.push(if b == 15 { '#' } else { '.' });
            if i % w == w - 1 {
                out.push('\n');
            }
        }
        out
    }

    #[test]
    fn the_play_mark_is_a_smooth_triangle() {
        // R161: the stepped one looked broken. Solid at its left middle,
        // clear at its right corners, its edges in shades between.
        let g = MARKS.glyph(PLAY).unwrap();
        assert_eq!((g.w, g.h), (20, 28));
        let a = |x: usize, y: usize| {
            let i = y * 20 + x;
            g.cover[i / 2] >> (4 * (1 - i % 2)) & 15
        };
        assert_eq!((a(1, 14), a(19, 0), a(19, 27)), (15, 0, 0));
        assert!((0..560).any(|i| (1..15).contains(&a(i % 20, i / 20))));
    }

    #[test]
    fn the_marks_are_their_strokes() {
        assert_eq!(
            picture(CLOSE),
            "###.......###\n\
             ###.......###\n\
             #####...#####\n\
             ..###...###..\n\
             ..#########..\n\
             ....#####....\n\
             ....#####....\n\
             ....#####....\n\
             ..#########..\n\
             ..###...###..\n\
             #####...#####\n\
             ###.......###\n\
             ###.......###\n"
        );
        let ink = |m| picture(m).matches('#').count();
        // the frame, 10 keys and the 2 at its edge, the space bar and the
        // chevron
        assert_eq!(ink(KEYS_UP), 60 + 32 + 60 + 4 + 28 + 9);
        assert_eq!(ink(KEYS_AWAY), ink(KEYS_UP));
        assert_ne!(picture(KEYS_AWAY), picture(KEYS_UP));
        assert_eq!(ink(RUNE_LINKED), ink(RUNE) + 8);
    }
}
