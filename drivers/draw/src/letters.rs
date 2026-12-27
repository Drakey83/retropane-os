//! Letters past ASCII (docs/design/accents.md): text is UTF-8, and a font
//! with [`More`] draws every letter of Europe's Latin alphabets.
//!
//! Rule 0. FreeType's and Windows' fonts draw an accented letter from
//! outlines at run time; a bitmap font keeps a picture of each (64,290
//! bytes for our 249 at three sizes). Ours keeps **what differs**: the
//! build draws the letter and its plain letter with the same font, and
//! stores only the pixels that are not the plain one's. The two put
//! together (the darker of each pixel) are the font's own picture to the
//! last dot, checked at the build; the few that aren't keep a whole one.

use super::{Font, GLOW_MAX_W, GLOW_PAD, GLOW_RING, GLOW_STROKE, Glyph, HALF};

/// The letters a font has past its plain table.
#[derive(Debug)]
pub struct More {
    /// Their code points, sorted (one table for every size).
    pub codes: &'static [u16],
    /// Each one's picture, in the same order.
    pub extras: &'static [Extra],
    /// The pictures, as [`HALF`] has them, end to end.
    pub cover: &'static [u8],
}

/// One letter's own part.
#[derive(Clone, Copy, Debug)]
pub struct Extra {
    /// Its first byte in [`More::cover`].
    pub at: u16,
    /// Its part's box, as [`Glyph`]'s.
    pub w: u8,
    /// See `w`.
    pub h: u8,
    /// See `w`.
    pub left: i8,
    /// See `w`.
    pub top: i8,
    /// How far the pen moves after the letter.
    pub advance: u8,
    /// The plain letter it goes on: 0 none (the part is the whole letter),
    /// [`DOTLESS`] the dotless i, else an ASCII letter.
    pub base: u8,
}

/// [`Extra::base`]: the dotless i (U+0131).
pub const DOTLESS: u8 = 1;
/// A letter's key in its font: under this the plain table's index, from it
/// on [`More`]'s.
pub const MORE: u16 = 0x100;

/// The character `t` starts with and its bytes: its code point, or 0 for
/// what isn't one (a byte cut from its letter, a control's place). The one
/// byte past ASCII our own words use alone, 0x80 (the fonts' middle dot),
/// is itself.
#[must_use]
pub fn char_at(t: &[u8]) -> (u32, usize) {
    let Some(&a) = t.first() else {
        return (0, 0);
    };
    let (n, low, first) = match a {
        0..=0x80 => return (u32::from(a), 1),
        0xC2..=0xDF => (2, 0x80, a & 0x1F),
        0xE0..=0xEF => (3, 0x800, a & 0x0F),
        0xF0..=0xF4 => (4, 0x1_0000, a & 0x07),
        _ => return (0, 1),
    };
    let mut c = u32::from(first);
    for k in 1..n {
        match t.get(k) {
            Some(&b) if b & 0xC0 == 0x80 => c = c << 6 | u32::from(b & 0x3F),
            _ => return (0, k),
        }
    }
    (if c < low { 0 } else { c }, n)
}

/// A letter as it is drawn: a glyph, or a plain one with its accent.
#[derive(Clone, Copy, Debug)]
pub struct Letter {
    /// Its mask's width.
    pub w: u8,
    /// Its mask's height.
    pub h: u8,
    /// Its mask's left edge from the pen.
    pub left: i8,
    /// Its mask's top edge from the baseline (positive: above it).
    pub top: i8,
    /// How far the pen moves after it.
    pub advance: u8,
    own: Glyph,
    under: Option<Glyph>,
}

impl Letter {
    /// A glyph by itself.
    #[must_use]
    pub const fn of(g: Glyph) -> Self {
        Self {
            w: g.w,
            h: g.h,
            left: g.left,
            top: g.top,
            advance: g.advance,
            own: g,
            under: None,
        }
    }

    /// `own` on the plain letter `base`: the box that holds both.
    fn on(own: Glyph, base: Glyph) -> Self {
        let i = i16::from;
        let left = own.left.min(base.left);
        let top = own.top.max(base.top);
        let right = (i(own.left) + i16::from(own.w)).max(i(base.left) + i16::from(base.w));
        let foot = (i(own.top) - i16::from(own.h)).min(i(base.top) - i16::from(base.h));
        Self {
            w: (right - i(left)) as u8,
            h: (i(top) - foot) as u8,
            left,
            top,
            advance: own.advance,
            own,
            under: Some(base),
        }
    }

    /// Whether its coverage holds its whole mask.
    #[must_use]
    pub fn whole(&self) -> bool {
        self.own.whole() && self.under.is_none_or(|b| b.whole())
    }

    /// Row `y` of its mask, `w` bytes, into `out`. `false` if `out` is
    /// short or the coverage doesn't hold the row.
    pub fn row_into(&self, y: usize, out: &mut [u8]) -> bool {
        let Some(base) = &self.under else {
            return self.own.row_into(y, out);
        };
        let Some(out) = out.get_mut(..usize::from(self.w)) else {
            return false;
        };
        if y >= usize::from(self.h) {
            return false;
        }
        out.fill(0);
        for g in [base, &self.own] {
            let down = usize::from(self.top.abs_diff(g.top));
            let across = usize::from(self.left.abs_diff(g.left));
            let Some(row) = y.checked_sub(down).filter(|&r| r < usize::from(g.h)) else {
                continue;
            };
            if !matches!(g.sub, 0 | HALF) || !g.whole() {
                return false;
            }
            for (x, o) in out[across..].iter_mut().take(usize::from(g.w)).enumerate() {
                let i = row * usize::from(g.w) + x;
                // (a recording's plain letters come back a byte a pixel)
                *o = (*o).max(if g.sub == HALF {
                    g.half_at(i)
                } else {
                    g.cover[i]
                });
            }
        }
        true
    }

    /// Row `y` of its glow mask ([`super::glow_ring`]): a box
    /// [`GLOW_PAD`] pixels larger on every side, each pixel the alpha the
    /// ring's strokes at [`GLOW_STROKE`] give together (`1 - (1 - a)...`,
    /// once, not twelve blends, so the CPU and the 2700G draw the same
    /// picture and the engine blends once), in 16 steps. `false` past its
    /// last row or with `out` short (the glow's width is
    /// `w + 2 * GLOW_PAD`).
    pub fn glow_row(&self, y: usize, out: &mut [u8]) -> bool {
        let (w, h) = (usize::from(self.w), usize::from(self.h));
        let pad = usize::from(GLOW_PAD);
        let gw = w + 2 * pad;
        if out.len() < gw || y >= h + 2 * pad || w > GLOW_MAX_W {
            return false;
        }
        // the source rows the ring reaches from this one (seven rows of
        // the widest glowing glyph: 448 B on the caller's stack, which on
        // the CPU path is the OS's main loop, CI's stack rule)
        let mut rows = [[0u8; GLOW_MAX_W]; 2 * GLOW_PAD as usize + 1];
        let mut have = [false; 2 * GLOW_PAD as usize + 1];
        for (k, r) in rows.iter_mut().enumerate() {
            // glow row y sits on glyph row y - pad; offsets -pad..=pad
            if let Some(sy) = (y + k).checked_sub(2 * pad) {
                have[k] = sy < h && self.row_into(sy, r);
            }
        }
        for (x, o) in out[..gw].iter_mut().enumerate() {
            // the share of the light left through each stroke, 16-bit
            let mut t: u32 = 0xFFFF;
            for &(dx, dy, wt) in &GLOW_RING {
                // the stroke at (dx, dy) covers glow pixel (x, y) with the
                // glyph's pixel at (x - pad - dx, y - pad - dy)
                let k = (pad as i32 - i32::from(dy)) as usize;
                let Some(sx) = (x as i32 - pad as i32 - i32::from(dx))
                    .try_into()
                    .ok()
                    .filter(|&sx: &usize| sx < w)
                else {
                    continue;
                };
                if !have[k] {
                    continue;
                }
                let c = u32::from(rows[k][sx]);
                if c != 0 {
                    let a = GLOW_STROKE * u32::from(wt) * c / 255;
                    t = t * (255 * 255 - a) / (255 * 255);
                }
            }
            // in 16 steps: the 2700G keeps a glow as 4 bpp coverage, and
            // the CPU draws the same steps (the same picture on both)
            // (to the nearest step: the faint edge of the fade kept)
            let a = 255 - (t * 255 + 0x7FFF) / 0xFFFF;
            *o = ((a + 8) / 17).min(15) as u8 * 17;
        }
        true
    }
}

/// `text`'s letters in a font, in turn ([`Font::letters`]).
#[derive(Clone, Debug)]
pub struct Letters<'f, 't> {
    font: &'f Font,
    text: &'t [u8],
}

impl Iterator for Letters<'_, '_> {
    /// The letter's key ([`Font::letter`]) and the letter.
    type Item = (u16, Letter);

    fn next(&mut self) -> Option<Self::Item> {
        while !self.text.is_empty() {
            let (key, n) = self.font.key_at(self.text);
            self.text = &self.text[n..];
            if let Some(l) = key.and_then(|k| Some((k, self.font.letter(k)?))) {
                return Some(l);
            }
        }
        None
    }
}

impl Font {
    /// The key of the letter `t` (not empty) starts with, if the font has
    /// it, and its bytes. A font of plain glyphs only (the sky's, a test's)
    /// takes a byte a glyph.
    fn key_at(&self, t: &[u8]) -> (Option<u16>, usize) {
        let plain = |c: u8| {
            let i = c.checked_sub(self.first)?;
            (usize::from(i) < self.glyphs.len()).then_some(u16::from(i))
        };
        let Some(m) = self.more else {
            return (plain(t[0]), 1);
        };
        let (c, n) = char_at(t);
        let key = match c {
            0 => None,
            1..=0x80 => plain(c as u8),
            _ => u16::try_from(c)
                .ok()
                .and_then(|c| m.codes.binary_search(&c).ok())
                .map(|i| MORE + i as u16),
        };
        (key, n)
    }

    /// The letter with `key`.
    #[must_use]
    pub fn letter(&self, key: u16) -> Option<Letter> {
        let Some(i) = key.checked_sub(MORE) else {
            return self.glyphs.get(usize::from(key)).map(|g| Letter::of(*g));
        };
        let own = self.part(i)?;
        let base = match self.more?.extras.get(usize::from(i))?.base {
            0 => return Some(Letter::of(own)),
            DOTLESS => self.part(self.more?.codes.binary_search(&0x131).ok()? as u16)?,
            c => *self.glyph(c)?,
        };
        Some(Letter::on(own, base))
    }

    /// Letter `i` of [`More`]: its own part.
    fn part(&self, i: u16) -> Option<Glyph> {
        let m = self.more?;
        let e = m.extras.get(usize::from(i))?;
        let n = (usize::from(e.w) * usize::from(e.h)).div_ceil(2);
        Some(Glyph {
            w: e.w,
            h: e.h,
            left: e.left,
            top: e.top,
            advance: e.advance,
            cover: m.cover.get(usize::from(e.at)..usize::from(e.at) + n)?,
            sub: HALF,
        })
    }

    /// `text`'s letters in turn (what the font lacks is passed over).
    #[must_use]
    pub const fn letters<'t>(&self, text: &'t [u8]) -> Letters<'_, 't> {
        Letters { font: self, text }
    }

    /// The width `text` takes (characters it lacks take nothing).
    #[must_use]
    pub fn width(&self, mut text: &[u8]) -> u16 {
        let mut w = 0u16;
        while !text.is_empty() {
            let (key, n) = self.key_at(text);
            text = &text[n..];
            let a = key.and_then(|k| match k.checked_sub(MORE) {
                None => self.glyphs.get(usize::from(k)).map(|g| g.advance),
                Some(i) => self.more?.extras.get(usize::from(i)).map(|e| e.advance),
            });
            w = w.saturating_add(u16::from(a.unwrap_or(0)));
        }
        w
    }
}
