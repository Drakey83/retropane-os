//! The one typing field: every place words are typed draws it (R1140, the
//! owner's pick C, 2026-12-25: "near impossible to see what im typing in the
//! bar", "the text and the bar colors clash").
//!
//! Iterate, don't imitate (rule 0). Vista's search box puts white paper on
//! its glass and Material fills the field; ours lit the whole field as a
//! pressed key, blue behind small words, a thin underscore for a cursor.
//! Now nothing lies behind the words but the page's own glass: they stand in
//! the 30 px letters (the only thing that size on the page), white on dark
//! and near black on light, over a thin blue line, a solid cursor after them.
//! Words past the room keep their end, where the typing is, the first letters
//! left fading in. No picture is kept and none is made: eight tints, the
//! words and the cursor, a dozen commands.

use rp_draw::char_at;

use crate::kit::{DIM, keep};
use crate::words::back;
use crate::{Argb, Font, Fonts, Frame, Rect};

/// The cursor's width.
pub const CURSOR_W: u16 = 3;
const CURSOR_H: u16 = 28;
/// The words' first letters where some are left out: how much of them shows.
const FADE_IN: [u32; 4] = [0x30, 0x60, 0xA0, 0xD0];

/// A field: where, and what is in it.
#[derive(Clone, Copy)]
pub struct Typed<'a> {
    /// Where, its line along the foot.
    pub r: Rect,
    /// What has been typed.
    pub words: &'a [u8],
    /// Said while nothing is.
    pub hint: &'a [u8],
    /// It is typed in now: the line and the cursor.
    pub on: bool,
    /// It lies on glass that is dark in both looks (Music's), or on a page
    /// of the look's own.
    pub black: bool,
    /// A color of its own for the word that starts at this letter.
    pub word: Option<&'a dyn Fn(usize) -> Option<Argb>>,
}

/// The blue of the line and the cursor, on dark or on light.
#[must_use]
pub const fn blue(light: bool) -> Argb {
    keep(if light { 0xFF0A_66CC } else { 0xFF5C_C4FF })
}

/// The solid cursor, `h` tall, from (`x`, `y`): a field's, and a note's
/// among its lines.
pub fn cursor(f: &mut Frame, x: u16, y: u16, h: u16, light: bool) {
    // (a tint: a fill here would show the wallpaper through the glass, R487)
    f.tint(Rect::new(x, y, CURSOR_W, h), blue(light));
}

/// How many of `words`' first bytes are left out for its end to fit in
/// `room`: whole letters, an accented one never cut in two (R1128).
#[must_use]
pub fn left_out(font: &Font, words: &[u8], room: u16) -> usize {
    let (mut w, mut end) = (0u16, words.len());
    while end > 0 {
        let at = back(words, end);
        w = w.saturating_add(font.width(&words[at..end]));
        if w > room {
            return end;
        }
        end = at;
    }
    0
}

/// Whether `font` has every letter of `words`: a letter or sign of ours
/// (the small letters keep what else there is, a key's dots among it).
fn has_all(font: &Font, mut words: &[u8]) -> bool {
    while !words.is_empty() {
        let (c, n) = char_at(words);
        let (one, rest) = words.split_at(n);
        if !(0x20..0x7F).contains(&c) && (c <= 0x80 || font.width(one) == 0) {
            return false;
        }
        words = rest;
    }
    true
}

impl Typed<'_> {
    /// Draws it, in a look light or not.
    // (a dozen commands, built small: the pixels are rp-draw's)
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn draw(&self, f: &mut Frame, fonts: &Fonts, light: bool) {
        let (r, light) = (self.r, light && !self.black);
        if self.on {
            Self::line(f, r, light);
        }
        let x = r.x + 6;
        let room = r.w.saturating_sub(12 + CURSOR_W + 2);
        let base = |font: &Font| r.y + (r.h + u16::from(font.ascent) * 7 / 10) / 2 - 2;
        let top = r.y + r.h.saturating_sub(CURSOR_H) / 2 - 2;
        if self.words.is_empty() {
            let (at, c) = if self.on {
                cursor(f, x, top, CURSOR_H, light);
                let c = if light { 0xFF50_5B68 } else { 0xFFA9_B4C0 };
                (x + CURSOR_W + 5, keep(c))
            } else if self.black {
                (x, keep(0xFFCC_D3DA))
            } else {
                (x, DIM)
            };
            let max = r.right().saturating_sub(at + 6);
            crate::kit::fitted(f, at, base(fonts.ui), fonts.ui, c, self.hint, max);
            return;
        }
        let font = if has_all(fonts.title, self.words) {
            fonts.title
        } else {
            fonts.ui
        };
        let ink = keep(if light { 0xFF0B_1119 } else { 0xFFFF_FFFF });
        let cut = left_out(font, self.words, room);
        let (mut x, y) = (x, base(font));
        let mut put = |i: usize, s: &[u8], c: Argb| {
            f.text(x, y, font, c, s);
            x += font.width(s);
            i + s.len()
        };
        let mut i = cut;
        let mut c = self.color_at(cut, ink);
        if cut > 0 {
            for a in FADE_IN {
                let n = char_at(&self.words[i..]).1;
                if n == 0 {
                    break;
                }
                let one = &self.words[i..i + n];
                c = self.color_at(i, ink);
                i = put(i, one, keep(c & 0x00FF_FFFF | a << 24));
            }
        }
        // a run to each word whose color is not the last one's
        while i < self.words.len() {
            let mut end = i;
            if self.word.is_some() {
                c = self.color_at(i, ink);
                while end < self.words.len() && self.color_at(end, ink) == c {
                    end += 1;
                }
            } else {
                end = self.words.len();
            }
            i = put(i, &self.words[i..end], c);
        }
        if self.on {
            cursor(f, x + 2, top, CURSOR_H, light);
        }
    }

    /// The color of the letter at `i`: its word's own, or `ink`.
    fn color_at(&self, i: usize, ink: Argb) -> Argb {
        let Some(own) = self.word else { return ink };
        let start = self.words[..=i.min(self.words.len() - 1)]
            .iter()
            .rposition(|&c| c == b' ')
            .map_or(0, |k| k + 1);
        own(start).unwrap_or(ink)
    }

    /// The thin blue line, its ends fading out.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn line(f: &mut Frame, r: Rect, light: bool) {
        let c = blue(light) & 0x00FF_FFFF;
        let y = r.bottom() - 4;
        if r.w < 64 {
            f.tint(Rect::new(r.x, y + 1, r.w, 2), keep(c | 0xFF00_0000));
            return;
        }
        f.tint(Rect::new(r.x + 12, y, r.w - 24, 4), keep(c | 0x4000_0000));
        for (k, a) in [0x40u32, 0x80, 0xC0].into_iter().enumerate() {
            let d = k as u16 * 8;
            for x in [r.x + d, r.right() - 8 - d] {
                f.tint(Rect::new(x, y + 1, 8, 2), keep(c | a << 24));
            }
        }
        f.tint(
            Rect::new(r.x + 24, y + 1, r.w - 48, 2),
            keep(c | 0xFF00_0000),
        );
    }
}
