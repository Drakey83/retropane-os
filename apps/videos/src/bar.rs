//! The glass bar under a film, on the page and over the full screen (the
//! owner's picks B and 1 of 2026-12-25), painted a row at a time from
//! pieces baked on the PC by the mock-up's own painters ([`ART`], xtask's
//! `music_mockups::film::bar_art`).
//!
//! Iterate, don't imitate (rule 0): a skin is one bitmap a state, and
//! VLC's controls are drawn over the film by the CPU at every picture. Ours
//! is one picture that changes only where the seek bar and the times are,
//! laid over the film by the display itself; the slab's middle is one
//! column kept once, so both bars' glass is 8 KB, not 334.

use rp_app::{Argb, Fonts, Rect};

/// The baked pieces, ARGB words little-endian, one after another as
/// [`PIECES`] lists them.
static ART: &[u8] = include_bytes!("../data/art.bin");

/// A piece: its size in pixels.
pub type Size = (u16, u16);

/// The glass slab's kept columns: its left end, and the last the middle's.
pub const END: u16 = 12;
/// The pieces in the file, in order.
pub const PIECES: [Size; 11] = [
    (END + 1, PAGE.size.1),
    (END + 1, FULL.size.1),
    // the seek bar's groove: unplayed, played; and its bead
    (1, SEEK_H),
    (1, SEEK_H),
    (SEEK_H, SEEK_H),
    // the orbs: Back, Next, Play, Pause
    (40, 40),
    (40, 40),
    (50, 50),
    (50, 50),
    // the signs: the sound, the whole screen
    (28, 28),
    (28, 28),
];
const GROOVE: usize = 2;
const PLAYED: usize = 3;
const BEAD: usize = 4;
const BACK: usize = 5;
const NEXT: usize = 6;
const PLAY: usize = 7;
const PAUSE: usize = 8;
const SOUND: usize = 9;
const WHOLE: usize = 10;

/// The seek bar's height.
pub const SEEK_H: u16 = 18;

/// The words' colors on the glass.
const PALE: Argb = 0xFFF0_F2F4;
const PALE_DIM: Argb = 0xFFB4_BCC8;

/// Where everything is on a bar.
pub struct Lay {
    /// The bar's size.
    pub size: Size,
    slab: usize,
    /// The seek bar's corner and width.
    pub seek: (u16, u16, u16),
    /// Back, Play or Pause, Next, the sound, the whole screen: corners.
    keys: [(u16, u16); 5],
    /// The two times (left edge, baseline), and the name's place and room.
    times: [(u16, u16); 2],
    name: Option<(u16, u16, u16)>,
}

/// The page's bar.
pub const PAGE: Lay = Lay {
    size: (464, 74),
    slab: 0,
    seek: (8, 1, 448),
    keys: [(148, 26), (207, 21), (276, 26), (372, 32), (418, 32)],
    times: [(16, 51), (76, 51)],
    name: None,
};

/// The full screen's, as the X51v is held then.
pub const FULL: Lay = Lay {
    size: (616, 80),
    slab: 1,
    seek: (72, 4, 472),
    keys: [(236, 31), (285, 26), (344, 31), (522, 37), (572, 37)],
    times: [(16, 19), (554, 19)],
    name: Some((16, 58, 212)),
};

/// A key on the bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// The seek bar.
    Seek,
    /// To the start, or the film before.
    Back,
    /// Play or Pause.
    Go,
    /// The next film.
    Next,
    /// The sound.
    Sound,
    /// The whole screen, or out of it.
    Whole,
}

/// The keys but the seek bar, left to right.
pub const KEYS: [Key; 5] = [Key::Back, Key::Go, Key::Next, Key::Sound, Key::Whole];

impl Lay {
    /// Where `key` is on the bar, as it looks.
    #[must_use]
    pub fn rect(&self, key: Key) -> Rect {
        if key == Key::Seek {
            let (x, y, w) = self.seek;
            return Rect::new(x, y, w, SEEK_H);
        }
        let k = KEYS.iter().position(|&o| o == key).unwrap_or(0);
        let (w, h) = PIECES[[BACK, PLAY, NEXT, SOUND, WHOLE][k]];
        Rect::new(self.keys[k].0, self.keys[k].1, w, h)
    }

    /// The key for a touch at (`x`, `y`) on the bar: the whole glass is
    /// taken, the seek bar's strip above, the nearest key below.
    #[must_use]
    pub fn at(&self, x: u16, y: u16) -> Option<Key> {
        if x >= self.size.0 || y >= self.size.1 {
            return None;
        }
        let (sx, sy, sw) = self.seek;
        if y < sy + SEEK_H + 3 {
            return (x + 12 >= sx && x < sx + sw + 12).then_some(Key::Seek);
        }
        KEYS.into_iter().find(|&k| {
            let r = self.rect(k);
            let near = if r.w < 40 { 9 } else { 7 };
            x + near >= r.x && x < r.right() + near
        })
    }

    /// How far along the seek bar `x` is, in thousandths.
    #[must_use]
    pub fn part(&self, x: u16) -> u16 {
        let (sx, _, sw) = self.seek;
        let (from, long) = (u32::from(sx) + 9, u32::from(sw) - 18);
        (u32::from(x).saturating_sub(from).min(long) * 1000 / long) as u16
    }

    /// The rows a new time changes.
    #[must_use]
    pub const fn strip(&self) -> core::ops::Range<u16> {
        let seek = self.seek.1;
        let (top, foot) = (self.times[0].1 - 14, self.times[0].1 + 5);
        let a = if seek < top { seek } else { top };
        let b = if seek + SEEK_H > foot {
            seek + SEEK_H
        } else {
            foot
        };
        a..b
    }
}

fn piece(k: usize) -> &'static [u8] {
    let bytes = |s: &Size| usize::from(s.0) * usize::from(s.1) * 4;
    let from: usize = PIECES[..k].iter().map(bytes).sum();
    ART.get(from..from + bytes(&PIECES[k])).unwrap_or(&[])
}

/// Pixel (`x`, `y`) of piece `k`.
fn pixel(k: usize, x: u16, y: u16) -> Argb {
    let at = (usize::from(y) * usize::from(PIECES[k].0) + usize::from(x)) * 4;
    piece(k)
        .get(at..at + 4)
        .map_or(0, |b| Argb::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// `top` over `under`, neither with its alpha multiplied in.
fn over(under: Argb, top: Argb) -> Argb {
    let a = top >> 24;
    match a {
        0 => return under,
        255 => return top,
        _ => {}
    }
    let b = (under >> 24) * (255 - a) / 255;
    let all = a + b;
    if all == 0 {
        return 0;
    }
    let ch = |s: u32| (((top >> s & 255) * a + (under >> s & 255) * b + all / 2) / all) << s;
    all << 24 | ch(16) | ch(8) | ch(0)
}

/// What the bar says now.
pub struct Bar<'a> {
    /// Whose: [`PAGE`] or [`FULL`].
    pub lay: &'static Lay,
    /// The fonts.
    pub fonts: &'a Fonts,
    /// How far along, in thousandths.
    pub part: u16,
    /// It plays: the middle orb pauses it.
    pub playing: bool,
    /// The two times, or what stands for them.
    pub words: [&'a [u8]; 2],
    /// The film's name (the full screen's).
    pub name: &'a [u8],
    /// The key the D-pad is on: ringed. The page draws its own.
    pub ring: Option<Key>,
}

impl Bar<'_> {
    /// Row `y` of the bar into `out` (its width).
    pub fn row(&self, y: u16, out: &mut [Argb]) {
        let (w, h) = self.lay.size;
        if y >= h || out.len() < usize::from(w) {
            return;
        }
        let out = &mut out[..usize::from(w)];
        let slab = self.lay.slab;
        out.fill(pixel(slab, END, y));
        for x in 0..END {
            let p = pixel(slab, x, y);
            out[usize::from(x)] = p;
            out[usize::from(w - 1 - x)] = p;
        }
        self.seek(y, out);
        let signs = [
            BACK,
            if self.playing { PAUSE } else { PLAY },
            NEXT,
            SOUND,
            WHOLE,
        ];
        for (k, (x, top)) in signs.into_iter().zip(self.lay.keys) {
            lay_piece(out, k, x, y.wrapping_sub(top));
        }
        let font = self.fonts.label;
        // The full screen's times are in the larger letters while they fit
        // beside the seek bar ("1:02:10" is the longest that must).
        let (font, color) = if self.lay.name.is_some() {
            let fits = self.words.iter().all(|t| self.fonts.ui.width(t) <= 54);
            (if fits { self.fonts.ui } else { font }, PALE)
        } else {
            (font, PALE_DIM)
        };
        for (t, (x, base)) in self.words.into_iter().zip(self.lay.times) {
            lay_words(out, y, font, color, (x, base, 80), t);
        }
        if let Some(at) = self.lay.name {
            lay_words(out, y, self.fonts.ui, PALE, at, self.name);
        }
        if let Some(k) = self.ring {
            let r = self.lay.rect(k);
            let (l, t) = (r.x.saturating_sub(3), r.y.saturating_sub(3));
            let (e, b) = ((r.right() + 3).min(w), (r.bottom() + 3).min(h));
            if (t..b).contains(&y) {
                let whole = y < t + 2 || y >= b - 2;
                for x in l..e {
                    if whole || x < l + 2 || x >= e - 2 {
                        out[usize::from(x)] = rp_app::kit::FOCUS | 0xFF00_0000;
                    }
                }
            }
        }
    }

    fn seek(&self, y: u16, out: &mut [Argb]) {
        let (sx, sy, sw) = self.lay.seek;
        let Some(row) = y.checked_sub(sy).filter(|r| *r < SEEK_H) else {
            return;
        };
        let at = 9 + (u32::from(sw - 18) * u32::from(self.part.min(1000)) / 1000) as u16;
        let (rest, played) = (pixel(GROOVE, 0, row), pixel(PLAYED, 0, row));
        for x in 6..sw - 6 {
            let p = if x < at { played } else { rest };
            let o = &mut out[usize::from(sx + x)];
            *o = over(*o, p);
        }
        lay_piece(out, BEAD, sx + at - 9, row);
    }
}

/// Row `row` of piece `k` laid over `out` at `x`.
fn lay_piece(out: &mut [Argb], k: usize, x: u16, row: u16) {
    let (w, h) = PIECES[k];
    if row >= h {
        return;
    }
    for i in 0..w {
        if let Some(o) = out.get_mut(usize::from(x + i)) {
            *o = over(*o, pixel(k, i, row));
        }
    }
}

/// Row `y` of `words` on the bar, cut with ".." at `room` pixels.
fn lay_words(
    out: &mut [Argb],
    y: u16,
    font: &rp_app::Font,
    color: Argb,
    (x, base, room): (u16, u16, u16),
    words: &[u8],
) {
    let mut n = words.len();
    let whole = font.width(words) <= room;
    while !whole && n > 0 && font.width(&words[..n]) + font.width(b"..") > room {
        n -= 1;
    }
    let dots: &[u8] = if whole { b"" } else { b".." };
    let mut pen = i32::from(x);
    let mut cover = [0u8; 64];
    for g in words[..n].iter().chain(dots).filter_map(|&c| font.glyph(c)) {
        let row = i32::from(y) - (i32::from(base) - i32::from(g.top));
        if (0..i32::from(g.h)).contains(&row) && g.row_into(row as usize, &mut cover) {
            for (i, &c) in cover[..usize::from(g.w)].iter().enumerate() {
                let at = usize::try_from(pen + i32::from(g.left) + i as i32);
                if let Some(o) = at.ok().and_then(|at| out.get_mut(at)) {
                    *o = over(*o, color & 0x00FF_FFFF | u32::from(c) << 24);
                }
            }
        }
        pen += i32::from(g.advance);
    }
}

/// An ARGB pixel at 16 bits, four a part, for the display's second plane:
/// dithered over a 4 x 4 pattern, so the glass's fades don't step.
#[must_use]
pub fn sixteen(p: Argb, x: u16, y: u16) -> u16 {
    const PATTERN: [u32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let a = p >> 24;
    if a == 0 {
        return 0;
    }
    let d = PATTERN[usize::from(y & 3) * 4 + usize::from(x & 3)];
    let four = |v: u32| (v * 15 * 32 + (2 * d + 1) * 255) / (255 * 32);
    // Nothing solid is let through to the film by the pattern.
    let a = if a == 255 { 15 } else { four(a) };
    (a << 12 | four(p >> 16 & 255) << 8 | four(p >> 8 & 255) << 4 | four(p & 255)) as u16
}
