//! The picture tile (R1139, the picks of 2026-12-25: Artists C, Genres A,
//! Spotify B; the mock `xtask/src/music_mockups/pages.rs`): a cover's own
//! light under glass, up to three covers standing in it, their words in
//! the dark at its foot.
//!
//! Iterate: a phone composes each tile as a picture of its own (83 KB at 16
//! bits here, six on a scrolled page: past the 2700G's 384 KiB for pictures)
//! and blurs the cover for its back on the GPU. Ours keeps what every tile
//! has in common once, as 4-bit coverage the 2D engine colors as it draws:
//! the light's second color coming in down the tile, the dark at its foot,
//! the shine with its rim (21 KB each, whatever the number of tiles), and a
//! shadow a size of cover. A cover's light is three colors read off its own
//! small picture, so a tile is its covers and a few commands.

use super::cloud::{LISTS, List, Load};
use super::flow::ONE;
use super::library::LX;
use super::music_app::{Host, Library, Target, View};
use crate::dial_art::{dithered, inside};
use crate::{Cmd, Ctx, FILES, Frame, Got, KeyState, Pic, Rect, Text, Thumb, kit};
use rp_app::Argb;

/// A tile's shape: its size, the height its foot's dark is measured by, and
/// the covers standing on it (their left, top and side, the front first).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    pub w: u16,
    pub h: u16,
    pub foot: u16,
    pub covers: &'static [(u16, u16, u16)],
}

/// A genre's.
pub const GENRE: Shape = Shape {
    w: 230,
    h: 180,
    foot: 84,
    covers: &[(16, 22, 92), (78, 29, 78), (140, 35, 66)],
};

/// The artist facing's, across the page.
pub const LARGE: Shape = Shape {
    w: 464,
    // (with the row under it, the list's window whole)
    h: 250,
    foot: 96,
    covers: &[(24, 20, 120), (128, 30, 100), (214, 40, 80)],
};

/// One of the row under it, and how far apart they stand.
pub const ONE_OF: Shape = Shape {
    w: 88,
    h: 96,
    foot: 40,
    covers: &[(13, 8, 62)],
};
const APART: i32 = 94;

/// What Spotify played last, across its page, and its three lists.
pub const LATEST: Shape = Shape {
    w: 464,
    h: 186,
    foot: 74,
    covers: &[(18, 14, 84), (92, 20, 72), (156, 26, 60)],
};
pub const LIST: Shape = Shape {
    w: 152,
    h: 110,
    foot: 44,
    covers: &[(26, 10, 60), (76, 15, 50)],
};
/// A row of Spotify's page as an album's number (past every one of the
/// card's: `FILES` of them), and how many have one.
pub const ROW0: u8 = FILES as u8;
const ROWS: u8 = u8::MAX - ROW0;

/// A tile's corners.
const ROUND: u16 = 8;
/// The most rows a mask of the tile's lower part has, and the shine's of a
/// tile taller than [`TALL`] (a slot of the dial's, [`kit::PIC_CLASSES`]).
const PART: u16 = 150;
const TALL: u16 = 180;
/// A shadow reaches this far past its cover (6 left, 5 up).
const SHADE: u16 = 16;

/// The dark's color and the light's.
const DARK: Argb = 0xFF05_080D;
const LIGHT: Argb = 0xFFF4_F9FF;
/// Its words' and its note's.
const WHITE: Argb = 0xFFF6_F8FB;
const PALE: Argb = 0xFFD4_DCE6;

/// The covers kept at a tile's sizes: six tiles of three (a page part way
/// scrolled).
const KEPT: usize = 18;
/// The sizes of cover a page has at most.
const SIZES: usize = 4;

/// An album's cover made small, and its light: the color of its top at the
/// left and the right, and of its foot.
#[derive(Clone, Copy)]
struct Small {
    al: u8,
    side: u16,
    pic: Pic,
    light: [Argb; 3],
}

/// A shape's three masks: the light's second color, the foot, the shine.
#[derive(Clone, Copy)]
struct Glass {
    of: (u16, u16),
    pics: [Pic; 3],
}

/// The tiles' pictures.
pub struct Tiles {
    /// The page they are of.
    pub on: Option<super::Tab>,
    kept: [Option<Small>; KEPT],
    /// Which of them this frame drew, and the one before it.
    used: u32,
    last: u32,
    glass: [Option<Glass>; 2],
    shades: [Option<(u16, Pic)>; SIZES],
    /// A cover made small this frame, so the next waits for another.
    made: bool,
    /// More to make: another frame wanted.
    pub more: bool,
    /// The store had no room: flat glass until the page is left.
    roomless: bool,
}

impl Tiles {
    pub const NEW: Self = Self {
        on: None,
        kept: [None; KEPT],
        used: 0,
        last: 0,
        glass: [None; 2],
        shades: [None; SIZES],
        made: false,
        more: false,
        roomless: false,
    };

    /// Everything given back: no page of tiles is up.
    #[optimize(size)]
    #[inline(never)]
    pub fn end(&mut self, pics: Option<&rp_app::Pics<'static>>) {
        let free = |p: Pic| {
            if let Some(pics) = pics {
                pics.free(p);
            }
        };
        for s in &mut self.kept {
            if let Some(s) = s.take() {
                free(s.pic);
            }
        }
        for g in &mut self.glass {
            if let Some(g) = g.take() {
                g.pics.into_iter().for_each(free);
            }
        }
        for s in &mut self.shades {
            if let Some((_, p)) = s.take() {
                free(p);
            }
        }
        (self.used, self.last) = (0, 0);
        (self.made, self.more, self.roomless) = (false, false, false);
    }

    /// Covers kept small (tests).
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.kept.iter().flatten().count()
    }
}

/// How dark the shadow of a cover `n` a side is at (`x`, `y`) of it: the
/// mock's, 0.62 of the square of how far in, over 14 pixels.
fn shade(n: u16, x: u16, y: u16) -> u32 {
    let side = n + SHADE;
    let e = u32::from(x.min(y).min(side - x).min(side - y).min(14));
    158 * e * e / 196
}

/// Mask `k` of a tile `w` by `h` at (`x`, `y`): the second color (`y` from
/// [`PART`] rows up), the foot (the same), the shine.
fn coverage(k: usize, (w, h, foot): (u16, u16, u16), x: u16, y: u16) -> u32 {
    let y = if k < 2 { y + h - h.min(PART) } else { y };
    // (at the pixel's middle: its rim the same at both sides)
    let at = (i32::from(x) * 16 + 8, i32::from(y) * 16 + 8);
    let d = inside((w, h, ROUND), at);
    if d < 0 {
        return 0;
    }
    let (x, y, w, h) = (u32::from(x), u32::from(y), u32::from(w), u32::from(h));
    match k {
        0 => {
            let part = h.min(u32::from(PART));
            255 * (y + part - h) / part
        }
        1 => {
            // from one and a half of its height up, soft at both ends,
            // 0.80 at the bottom
            let foot = u32::from(foot);
            let from = h.saturating_sub(foot * 3 / 2);
            let t = (y.saturating_sub(from) * 1024 / (foot * 4 / 5)).min(1024);
            204 * ((t * t / 1024) * (3072 - 2 * t) / 1024) / 1024
        }
        _ => {
            // the shine, down to a line that falls to the right; the rim
            let line = h * (410 - 164 * x / w) / 1024;
            let shine = if y < line {
                13 + 33 * (line - y) / line
            } else {
                0
            };
            let rim = if d < 16 { 158 - 77 * y / h } else { 0 };
            255 - (255 - shine) * (255 - rim) / 255
        }
    }
}

/// How far row `y` of a tile `h` tall is cut in at each end by its corners.
fn cut_in(y: u16, h: u16) -> u16 {
    // (a circle of [`ROUND`], a pixel's middle at a time)
    const IN: [u16; ROUND as usize] = [5, 3, 2, 1, 1, 0, 0, 0];
    IN.get(usize::from(y.min(h - 1 - y))).copied().unwrap_or(0)
}

/// Where the rows cut in as row `y` is end.
fn run(y: u16, h: u16) -> u16 {
    let cut = cut_in(y, h);
    (y + 1..h).find(|&k| cut_in(k, h) != cut).unwrap_or(h)
}

/// A cover `side` a side (two pixels a word) given the light on its edge,
/// and its own light read off it.
fn lit(px: &mut [u32], side: u16) -> [Argb; 3] {
    let n = usize::from(side);
    let half = n / 2;
    let mut sums = [[0u32; 4]; 3];
    for y in 0..n {
        for x in 0..n {
            let (at, by) = (y * half + x / 2, 16 * (x & 1));
            let c = px[at] >> by & 0xFFFF;
            let rgb = rp_app::turn::rgb_of_565(c as u16);
            if x % 4 == 2 && y % 4 == 2 {
                let k = if y > half { 2 } else { usize::from(x > half) };
                for (s, by) in sums[k].iter_mut().zip([16, 8, 0]) {
                    *s += rgb >> by & 255;
                }
                sums[k][3] += 1;
            }
            // (its edge lit from the top left, a sheen across that corner)
            let (to, a) = if x == 0 || y == 0 {
                (0xFFFF, 14)
            } else if x == n - 1 || y == n - 1 {
                (0, 14)
            } else if x + y < n / 2 {
                (0xFFFF, 2)
            } else {
                continue;
            };
            let c = rp_app::sleeve::mix(c, to, a);
            px[at] = px[at] & !(0xFFFF << by) | c << by;
        }
    }
    sums.map(|[r, g, b, n]| {
        let n = n.max(1);
        0xFF00_0000 | ((r / n) << 16) | ((g / n) << 8) | (b / n)
    })
}

impl Library {
    /// The first albums (three at most) with a song that `has`, by name.
    #[optimize(size)]
    #[inline(never)]
    pub fn albums_with(&self, has: &dyn Fn(&super::music_app::LibSong) -> bool) -> [u8; 3] {
        let mut some = [0u32; FILES.div_ceil(32)];
        for s in &self.songs[..usize::from(self.n)] {
            if has(s) {
                some[usize::from(s.album / 32)] |= 1 << (s.album % 32);
            }
        }
        let mut out = [u8::MAX; 3];
        let theirs = self.album_order[..usize::from(self.na)]
            .iter()
            .filter(|&&al| some[usize::from(al / 32)] & 1 << (al % 32) != 0);
        for (o, &al) in out.iter_mut().zip(theirs) {
            *o = al;
        }
        out
    }
}

impl<H: Host> View<'_, H> {
    /// A frame of tiles begins.
    pub fn tiles_begin(&mut self) {
        let t = &mut self.m.tiles;
        t.last = core::mem::take(&mut t.used);
        (t.made, t.more) = (false, false);
    }

    /// It ends: the covers still to be read given room. (Those made small
    /// stay while there is room, so scrolling back reads none again.)
    #[optimize(size)]
    #[inline(never)]
    pub fn tiles_end(&mut self, cx: &Ctx) {
        // (one read is kept until every tile has made its small one of it)
        let need = if self.m.tiles.more {
            self.m.sleeve_of
        } else {
            [u8::MAX; super::music_app::SLEEVES]
        };
        self.sleeves_end(cx, &need);
    }

    /// Album `al`'s cover `side` a side, made from the one read; wanted
    /// while it isn't. One a frame is made, so a page fills as it comes and
    /// never stops for it.
    fn small(&mut self, cx: &Ctx, al: u8, side: u16) -> Option<Small> {
        let pics = cx.pics?;
        let t = &mut self.m.tiles;
        let found = (t.kept.iter())
            .position(|s| s.is_some_and(|s| (s.al, s.side) == (al, side) && pics.is_live(s.pic)));
        if let Some(k) = found {
            t.used |= 1 << k;
            return t.kept[k];
        }
        let Some(from) = self.sleeve_pic(al) else {
            // (Spotify's from the PC, unless it has none; the card's own)
            if al < ROW0 {
                self.sleeve_seen(al);
            } else if self.m.row_bare & 1 << (al % 64) == 0 {
                self.row_wanted(al);
            }
            return None;
        };
        let t = &mut self.m.tiles;
        if t.made {
            t.more |= t.made;
            return None;
        }
        let used = t.used;
        // (an empty place, else one neither this frame nor the last drew)
        let k = (0..KEPT)
            .filter(|k| used & 1 << k == 0)
            .min_by_key(|&k| (t.kept[k].is_some(), t.last >> k & 1))?;
        if let Some(old) = t.kept[k].take() {
            pics.free(old.pic);
        }
        let mut pic = pics.alloc(side / 2, side);
        if pic.is_none() {
            // (no slot of its size: those not on the page let go)
            for (k, s) in t.kept.iter_mut().enumerate() {
                if used & 1 << k == 0
                    && let Some(s) = s.take()
                {
                    pics.free(s.pic);
                }
            }
            pic = pics.alloc(side / 2, side);
        }
        let pic = pic?;
        let mut light = [0; 3];
        pics.read(from, |big: &[u32]| {
            pics.write(pic, |px| {
                super::library::shrink(big, from.h, px, side);
                light = lit(px, side);
            });
        });
        let s = Small {
            al,
            side,
            pic,
            light,
        };
        t.kept[k] = Some(s);
        (t.used, t.made) = (used | 1 << k, true);
        Some(s)
    }

    /// `shape`'s masks, painted once a page.
    #[optimize(size)]
    #[inline(never)]
    fn glass(&mut self, cx: &Ctx, s: Shape) -> Option<[Pic; 3]> {
        let pics = cx.pics?;
        let t = &mut self.m.tiles;
        let of = (s.w, s.h);
        let had = t.glass.iter().flatten().find(|g| g.of == of);
        if let Some(g) = had.filter(|g| g.pics.iter().all(|&p| pics.is_live(p))) {
            return Some(g.pics);
        }
        if t.roomless {
            return None;
        }
        // (its own place again, had the store let its pictures go)
        let k = t.glass.iter().position(|g| g.is_none_or(|g| g.of == of))?;
        let words = s.w.div_ceil(8);
        let shine = if s.h > TALL { PART } else { s.h };
        let tall = [s.h.min(PART), s.h.min(PART), shine];
        let got = tall.map(|h| pics.alloc(words, h));
        let [Some(a), Some(b), Some(c)] = got else {
            got.into_iter().flatten().for_each(|p| pics.free(p));
            t.roomless = true;
            return None;
        };
        for (k, (p, h)) in [a, b, c].into_iter().zip(tall).enumerate() {
            pics.write(p, |px| {
                // (its corners and its rim are in the first and the last
                // two words)
                dithered(px, words, h, 1..words - 2, &|x, y| {
                    if x < s.w {
                        coverage(k, (s.w, s.h, s.foot), x, y)
                    } else {
                        0
                    }
                });
            });
        }
        t.glass[k] = Some(Glass {
            of,
            pics: [a, b, c],
        });
        Some([a, b, c])
    }

    /// The shadow of a cover `n` a side.
    #[optimize(size)]
    #[inline(never)]
    fn shadow(&mut self, cx: &Ctx, n: u16) -> Option<Pic> {
        let pics = cx.pics?;
        let t = &mut self.m.tiles;
        let had = t.shades.iter().flatten().find(|s| s.0 == n);
        if let Some(&(_, p)) = had.filter(|s| pics.is_live(s.1)) {
            return Some(p);
        }
        let k = (t.shades.iter()).position(|s| s.is_none_or(|s| s.0 == n))?;
        let words = (n + SHADE).div_ceil(8);
        let p = pics.alloc(words, n + SHADE)?;
        pics.write(p, |px| {
            dithered(px, words, n + SHADE, 0..0, &|x, y| {
                if x < n + SHADE { shade(n, x, y) } else { 0 }
            });
        });
        t.shades[k] = Some((n, p));
        Some(p)
    }

    /// The made sleeve's colors, of an album or a row.
    fn made_of(&self, al: u8) -> (Argb, Argb) {
        if al < ROW0 {
            self.made(al)
        } else {
            (0xFF1B_3A6B, 0xFF1F_4F6B)
        }
    }

    /// A tile of `shape` with its top left at (`x`, `y`) of the page, its
    /// covers those of `albums`; `st`: its key's.
    #[optimize(size)]
    #[inline(never)]
    pub fn picture_tile(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        (x, y): (u16, u16),
        s: Shape,
        albums: [u8; 3],
        st: KeyState,
    ) {
        let r = Rect::new(x, y, s.w, s.h);
        let top = i32::from(self.s.view.y) - self.s.list.offset() + i32::from(y);
        let (Some(on), Ok(top)) = (self.s.screen(r), i16::try_from(top)) else {
            return;
        };
        if st != KeyState::Rest {
            let around = Rect::new(on.x - 3, on.y.saturating_sub(3), on.w + 6, on.h + 6);
            kit::key(f, cx, around, st);
        }
        let mut smalls = [None; 3];
        for ((small, al), &(.., side)) in smalls.iter_mut().zip(albums).zip(s.covers) {
            if al != u8::MAX {
                *small = self.small(cx, al, side);
            }
        }
        // its light: its front cover's, or the made sleeve's two colors
        // (not made at this size yet: the same cover's at another)
        let front = smalls[0].or_else(|| {
            let kept = self.m.tiles.kept.iter().flatten();
            kept.copied().find(|k| k.al == albums[0])
        });
        let [left, right, low] = match (front, albums[0]) {
            (Some(s), _) => s.light,
            (None, u8::MAX) => [0xFF20_2A38, 0xFF14_1C28, 0xFF0C_1018],
            (None, al) => {
                let (a, b) = self.made_of(al);
                [a, b, b]
            }
        };
        let mut from = 0;
        while from < s.h {
            let cut = cut_in(from, s.h);
            let to = run(from, s.h);
            let band = Rect::new(x + cut, y + from, s.w - 2 * cut, to - from);
            if let Some(r) = self.s.screen(band) {
                f.push(Cmd::HGradient { r, left, right });
            }
            from = to;
        }
        let glass = self.glass(cx, s);
        let mask = |f: &mut Frame, k: usize, color| {
            if let Some(g) = glass {
                let down = if k < 2 { s.h - s.h.min(PART) } else { 0 };
                f.push(Cmd::Cover {
                    x,
                    y: top + down as i16,
                    pic: g[k],
                    color: kit::keep(color),
                });
            }
        };
        mask(f, 0, low);
        mask(f, 1, DARK);
        mask(f, 2, LIGHT);
        if s.h > TALL {
            // (the rim under its shine's mask, a run of rows at a time)
            let mut from = PART;
            while from < s.h {
                let to = run(from, s.h);
                let cut = cut_in(from, s.h);
                let on = (cut_in(to.min(s.h - 1), s.h).saturating_sub(cut)).max(1);
                let on = if to == s.h { s.w - 2 * cut } else { on };
                for x in [x + cut, r.right() - cut - on] {
                    if let Some(r) = self.s.screen(Rect::new(x, y + from, on, to - from)) {
                        let color = kit::keep(0x5CF4_F9FF);
                        f.push(Cmd::Tint { r, color });
                    }
                    if to == s.h {
                        break;
                    }
                }
                from = to;
            }
        }
        if glass.is_none() {
            // (no room for them: its words still read)
            let foot = Rect::new(x, y + s.h - s.foot * 3 / 4, s.w, s.foot * 3 / 4);
            if let Some(r) = self.s.screen(foot) {
                f.push(Cmd::Tint {
                    r,
                    color: 0xA005_080D,
                });
            }
        }
        for (k, &(cx0, cy0, side)) in s.covers.iter().enumerate().rev() {
            if albums[k] == u8::MAX {
                continue;
            }
            if let Some(pic) = self.shadow(cx, side) {
                f.push(Cmd::Cover {
                    x: x + cx0 - 6,
                    y: top + cy0 as i16 - 5,
                    pic,
                    color: kit::keep(0xFF00_0000),
                });
            }
            let at = Rect::new(x + cx0, y + cy0, side, side);
            if let Some(small) = smalls[k] {
                f.push(Cmd::Pic16 {
                    x: at.x,
                    y: top + cy0 as i16,
                    pic: small.pic,
                });
            } else if let Some(r) = self.s.screen(at) {
                // its cover not in, or none: the made sleeve's colors
                let (left, right) = self.made_of(albums[k]);
                f.push(Cmd::HGradient { r, left, right });
                f.push(Cmd::Tint {
                    r: Rect::new(r.x, r.y, r.w, r.h.min(side / 2)),
                    color: kit::keep(0x1CFF_FFFF),
                });
                f.push(Cmd::Outline {
                    r,
                    color: kit::keep(0x66FF_FFFF),
                });
            }
        }
    }

    /// The Play on the large tile `r`, `h`'s.
    #[optimize(size)]
    #[inline(never)]
    fn play_orb(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, h: H) {
        let orb = Rect::new(r.right() - 72, r.bottom() - 72, 52, 52);
        // (added after the tile's: the later is the one a tap finds)
        self.s.spot_at(orb, h);
        let Some(o) = self.s.screen(orb).filter(|o| o.h == orb.h) else {
            return;
        };
        let st = self.s.state(h);
        if st != KeyState::Rest {
            kit::key(f, cx, Rect::new(o.x - 3, o.y - 3, o.w + 6, o.h + 6), st);
        }
        if let Thumb::Made(pic) = self.m.art[super::DOCK_GO] {
            let y = o.y as i16;
            f.push(Cmd::Pic { x: o.x, y, pic });
        } else {
            kit::centred(f, o, o.y + 32, cx.fonts.label, kit::keep(WHITE), b"PLAY");
        }
    }

    /// Spotify's page (R1139, the pick B): the search, what it played
    /// last large with its Play, its three lists; where what is under
    /// them begins.
    #[optimize(size)]
    #[inline(never)]
    pub fn spotify_home(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let Some(c) = self.cloud.take() else { return 0 };
        if c.epoch != self.m.row_epoch {
            self.m.row_epoch = c.epoch;
            self.rows_drop(cx);
            self.m.tiles.end(cx.pics);
        }
        // the last five played: the first is named, their covers shown
        let mut albums = [u8::MAX; 3];
        let (mut name, mut by) = (Text::<64>::EMPTY, Text::<64>::EMPTY);
        let ready = c.list == List::Recent && c.shown() && !c.page.is_empty();
        if ready {
            let mut seen = [""; 3];
            let mut n = 0;
            for i in 0..ROWS {
                let Some(e) = c.page.row(usize::from(i)) else {
                    break;
                };
                if i == 0 {
                    name = Text::of(cut(e.name));
                    by = Text::of(cut(e.by));
                }
                if n < 3 && !e.cover.is_empty() && !seen[..n].contains(&e.cover) {
                    (seen[n], albums[n]) = (e.cover, ROW0 + i);
                    n += 1;
                }
            }
        } else {
            let (a, b): (&[u8], &[u8]) = match c.load {
                Load::Failed => (c.why.get(), b"Tap to try again"),
                Load::Ready => (b"Nothing played lately", b""),
                _ => (b"Reading Spotify", b"through your PC"),
            };
            (name, by) = (Text::of(a), Text::of(b));
        }
        let failed = c.load == Load::Failed;
        self.cloud = Some(c);
        // the search
        let r = Rect::new(LX, 0, LATEST.w, 44);
        let h = H::of(Target::CloudFind);
        self.s.spot_at(r, h);
        if let Some(on) = self.s.screen(r).filter(|on| on.h == r.h) {
            kit::key(f, cx, on, self.s.state(h));
            kit::text(
                f,
                on.x + 16,
                on.y + 28,
                cx.fonts.ui,
                kit::TEXT,
                b"Search Spotify",
            );
            let what = b"songs, albums, playlists, artists";
            kit::right(
                f,
                on.right() - 14,
                on.y + 27,
                cx.fonts.label,
                kit::DIM,
                what,
            );
        }
        // the last played
        self.tiles_begin();
        let r = Rect::new(LX, r.bottom() + 6, LATEST.w, LATEST.h);
        let h = H::of(if failed {
            Target::CloudAgain
        } else {
            Target::CloudList(LATELY)
        });
        self.s.spot_at(r, h);
        self.picture_tile(f, cx, (r.x, r.y), LATEST, albums, self.s.state(h));
        let words = Rect::new(r.x + 2, r.y, r.w - 80, r.h - 4);
        self.tile_words(f, cx, words, name.get(), by.get());
        if let Some(on) = self.s.screen(r).filter(|on| on.h == r.h) {
            let say = b"RECENTLY PLAYED";
            kit::text(
                f,
                on.x + 18,
                on.y + 118,
                cx.fonts.label,
                kit::keep(PALE),
                say,
            );
        }
        if ready {
            self.play_orb(f, cx, r, H::of(Target::Cloud(0)));
        }
        // its lists (the pick 2): covers of the songs played last, a
        // different one in front on each
        for (k, (_, word)) in LISTS.iter().take(3).enumerate() {
            let at = Rect::new(LX + k as u16 * 156, r.bottom() + 6, LIST.w, LIST.h);
            let h = H::of(Target::CloudList(k as u8));
            self.s.spot_at(at, h);
            let st = self.s.state(h);
            self.picture_tile(f, cx, (at.x, at.y), LIST, two_from(albums, k), st);
            if let Some(on) = self.s.screen(at).filter(|on| on.h == at.h) {
                kit::centred(f, on, on.bottom() - 14, cx.fonts.ui, kit::keep(WHITE), word);
            }
        }
        self.tiles_end(cx);
        r.bottom() + 6 + LIST.h + 8
    }

    /// The artist facing, if the library has any.
    pub fn facing_artist(&self) -> Option<u8> {
        let last = usize::from(self.m.lib.nr).checked_sub(1)?;
        Some(self.m.lib.artist_order[self.m.who.facing().min(last)])
    }

    /// Artists (R1139, the pick C): the one facing large, the row of them
    /// under it, turned by a finger, the arrows or a tap.
    #[optimize(size)]
    #[inline(never)]
    pub fn artists_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        // it opens on the playing song's, unless turned by hand first
        if !self.m.who.seen {
            let lib = &self.m.lib;
            let now = self.m.playing.filter(|p| p.n < lib.n);
            let by = now.map(|p| lib.songs[usize::from(p.n)].artist);
            let order = &lib.artist_order[..usize::from(lib.nr)];
            if let Some(k) = by.and_then(|a| order.iter().position(|&x| x == a)) {
                self.m.who.show(k);
            }
        }
        let Some(a) = self.facing_artist().filter(|_| self.m.lib.got == Got::Yes) else {
            return self.reading(f, cx, top, 0);
        };
        self.tiles_begin();
        let r = Rect::new(LX, 0, LARGE.w, LARGE.h);
        let (h, play) = (H::of(Target::Artist(a)), H::of(Target::PlayAll));
        self.s.spot_at(r, h);
        let albums = self.m.lib.albums_with(&|s| s.artist == a);
        self.picture_tile(f, cx, (r.x, 0), LARGE, albums, self.s.state(h));
        let mut note = [0u8; 40];
        let ar = self.m.lib.artists[usize::from(a)];
        let k = ar.counted(b" album, ", b" albums, ", &mut note);
        let words = Rect::new(r.x + 2, 0, r.w - 80, r.h - 14);
        self.tile_words(f, cx, words, ar.name.get(), &note[..k]);
        self.play_orb(f, cx, r, play);
        let y = r.bottom() + 6;
        let (n, at) = (i32::from(self.m.lib.nr), self.m.who.at());
        let first = first_of(at, n);
        // the ends first: one coming or going is tucked under the next
        for j in [0, 1, 5, 4, 3, 2] {
            let k = first / ONE + j;
            if k < n && (j < 5 || first % ONE > 0) {
                self.one_of(f, cx, k as u8, stands(k * ONE - first), y);
            }
        }
        let on = stands(at.clamp(0, (n - 1) * ONE) - first);
        if let Some(r) = self.s.screen(Rect::new(on + 6, y + ONE_OF.h - 5, 76, 3)) {
            f.push(Cmd::Tint {
                r,
                color: kit::keep(0xFF5A_C8FF),
            });
        }
        self.tiles_end(cx);
        y + ONE_OF.h
    }
}

/// The two covers of `albums` on the `k`th of Spotify's lists, the front
/// first: the next one along on each, beginning again when fewer were
/// played, and never one behind itself.
fn two_from(albums: [u8; 3], k: usize) -> [u8; 3] {
    let n = albums.iter().take_while(|&&a| a != u8::MAX).count();
    match n {
        0 => [u8::MAX; 3],
        1 => [albums[0], u8::MAX, u8::MAX],
        _ => [albums[k % n], albums[(k + 1) % n], u8::MAX],
    }
}

/// Recently Played's place in [`LISTS`].
const LATELY: u8 = 3;

/// `s`'s first 64 bytes, cut where a letter begins.
fn cut(s: &str) -> &[u8] {
    &s.as_bytes()[..s.floor_char_boundary(64)]
}

/// The first of the five in the row when the one at `at` faces, of `n` (in
/// [`ONE`]ths): that one in the middle, but for the first two and the last.
fn first_of(at: i32, n: i32) -> i32 {
    (at - 2 * ONE).min((n - 5) * ONE).max(0)
}

/// The left edge of the one `off` places from the first: past an end it
/// stays there, tucked under the next.
fn stands(off: i32) -> u16 {
    LX + (off * APART / ONE).clamp(0, 4 * APART) as u16
}

impl<H: Host> View<'_, H> {
    /// The artist at place `k` of the row, small, at (`x`, `y`): the whole
    /// name if it fits, else its last word.
    #[optimize(size)]
    #[inline(never)]
    fn one_of(&mut self, f: &mut Frame, cx: &Ctx, k: u8, x: u16, y: u16) {
        let a = self.m.lib.artist_order[usize::from(k)];
        let albums = self.m.lib.albums_with(&|s| s.artist == a);
        let st = KeyState::Rest;
        self.picture_tile(f, cx, (x, y), ONE_OF, [albums[0], u8::MAX, u8::MAX], st);
        let Some(r) = self.s.screen(Rect::new(x, y, ONE_OF.w, ONE_OF.h)) else {
            return;
        };
        let (font, room) = (cx.fonts.label, r.w - 8);
        let mut name = self.m.lib.artists[usize::from(a)].name.get();
        if font.width(name) > room {
            name = name.rsplit(|&c| c == b' ').next().unwrap_or(name);
        }
        let in_ = r.w.saturating_sub(font.width(name).min(room)) / 2;
        kit::fitted(
            f,
            r.x + in_,
            r.bottom() - 10,
            font,
            kit::keep(WHITE),
            name,
            room,
        );
    }

    /// Up or down on a page with a large tile, from it or its Play: whether
    /// the focus moved. `None`: from neither.
    #[optimize(size)]
    #[inline(never)]
    pub fn who_key(&mut self, down: bool) -> Option<bool> {
        if !self.peopled() {
            // Spotify's page: what played last, and its Play
            let to = match (self.s.fsel?.music()?, down) {
                (Target::CloudList(LATELY), true) => Target::Cloud(0),
                (Target::Cloud(0), false) => Target::CloudList(LATELY),
                _ => return None,
            };
            self.s.fsel = Some(H::of(to));
            return Some(true);
        }
        let (who, play) = (Target::Artist(self.facing_artist()?), Target::PlayAll);
        let to = match (self.s.fsel.map(H::music), down) {
            (Some(Some(Target::Artist(_))), true) => play,
            (Some(Some(Target::PlayAll)), false) | (None, true) => who,
            (Some(Some(Target::PlayAll)), true) => return Some(self.focus_foot()),
            (Some(Some(Target::Artist(_))) | None, false) => return Some(self.focus_head()),
            _ => return None,
        };
        self.s.fsel = Some(H::of(to));
        Some(true)
    }

    /// A tap at (`x`, `y`) on the Artists page: what it acts on, or the one
    /// touched comes to face.
    #[optimize(size)]
    #[inline(never)]
    pub fn who_tap(&mut self, x: u16, y: u16, ms: u32) -> Option<H> {
        let row = self.s.view.y + LARGE.h + 6;
        if y < row {
            return self.hit(x, y);
        }
        let n = self.m.lib.nr;
        let first = first_of(self.m.who.at(), i32::from(n));
        let k = (first + ONE / 2) / ONE + i32::from(x.saturating_sub(LX)) / APART;
        if k == self.m.who.facing() as i32 {
            return self.facing_artist().map(|a| H::of(Target::Artist(a)));
        }
        if k < i32::from(n) {
            self.m.who.go(k, n, ms);
        }
        None
    }

    /// A tile's name and note, at the left of its foot.
    #[optimize(size)]
    #[inline(never)]
    pub fn tile_words(&self, f: &mut Frame, cx: &Ctx, r: Rect, name: &[u8], note: &[u8]) {
        let top = i32::from(self.s.view.y) - self.s.list.offset();
        for (up, font, ink, word) in [
            (34, cx.fonts.title, WHITE, name),
            (12, cx.fonts.label, PALE, note),
        ] {
            if let Ok(y) = u16::try_from(top + i32::from(r.bottom()) - up)
                && y > 20
            {
                kit::fitted(f, r.x + 16, y, font, kit::keep(ink), word, r.w - 32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    /// The mock's pane over color `c` at a pixel: its foot, its shine.
    fn mock(x: u16, y: u16, c: f64) -> f64 {
        let over = |c: f64, o: f64, a: f64| c * (1.0 - a) + o * a;
        let (fx, fy) = (f64::from(x), f64::from(y));
        let (w, h, foot) = (230.0, 180.0, 84.0);
        let t = ((fy - (h - foot * 1.5)) / (foot * 0.8)).clamp(0.0, 1.0);
        let c = over(c, 0.0, 0.80 * t * t * (3.0 - 2.0 * t));
        let line = h * (0.40 - 0.16 * fx / w);
        if fy < line {
            over(c, 1.0, 0.05 + 0.13 * (1.0 - fy / line))
        } else {
            c
        }
    }

    #[test]
    fn its_masks_come_out_as_the_mocks_pane() {
        let of = (GENRE.w, GENRE.h, GENRE.foot);
        // (inside the rim, which the mock measures between pixels)
        for y in 3..GENRE.h - 3 {
            for x in 10..GENRE.w - 10 {
                // (nor the row the shine ends in, by a part of a pixel)
                let line = 180.0 * (0.40 - 0.16 * f64::from(x) / 230.0);
                if (f64::from(y) - line).abs() < 1.0 {
                    continue;
                }
                let part = GENRE.h - PART;
                let dark = y.checked_sub(part).map_or(0, |y| coverage(1, of, x, y));
                let light = coverage(2, of, x, y);
                let [d, l] = [dark, light].map(|a| f64::from(a) / 255.0);
                let ours = 0.4 * (1.0 - d) * (1.0 - l) + l;
                let off = (ours - mock(x, y, 0.4)).abs();
                assert!(off < 0.02, "{x}, {y}: off the mock's by {off:.3}");
            }
        }
        // the foot begins inside its mask, and the corners are cut
        assert_eq!(coverage(1, of, 100, 0), 0);
        for k in 0..3 {
            assert_eq!(coverage(k, of, 0, [149, 149, 179][k]), 0);
        }
        for y in 0..GENRE.h {
            let cut = cut_in(y, GENRE.h);
            let [l, r] = [cut, GENRE.w - 1 - cut].map(|x| coverage(2, of, x, y));
            // (the shine falls a little to the right)
            assert!(
                l > 60 && l.abs_diff(r) < 24,
                "row {y}: the rim at both ends, {l} {r}"
            );
            assert!(cut == 0 || coverage(2, of, cut - 1, y) == 0, "row {y}");
        }
    }

    #[test]
    fn a_mask_asked_once_a_word_is_the_same_to_the_eye() {
        for s in [GENRE, LARGE, ONE_OF, LATEST, LIST] {
            let words = s.w.div_ceil(8);
            for k in 0..3 {
                let h = if k == 2 && s.h <= TALL {
                    s.h
                } else {
                    s.h.min(PART)
                };
                let paint = |even| {
                    let mut px = std::vec![0u32; usize::from(words * h)];
                    dithered(&mut px, words, h, even, &|x, y| {
                        if x < s.w {
                            coverage(k, (s.w, s.h, s.foot), x, y)
                        } else {
                            0
                        }
                    });
                    px
                };
                let (all, once) = (paint(0..0), paint(1..words - 2));
                let (mut off, mut most) = (0, 0);
                for (a, b) in all.iter().zip(&once) {
                    for i in 0..8 {
                        let d = (a >> (4 * i) & 15).abs_diff(b >> (4 * i) & 15);
                        (off, most) = (off + u32::from(d > 0), most.max(d));
                    }
                }
                let of = u32::from(s.w) * u32::from(h);
                assert!(
                    most <= 1 && off * 50 < of,
                    "{}: {k}: {off} of {of}, {most}",
                    s.w
                );
            }
        }
    }

    #[test]
    fn a_covers_light_is_its_own_and_its_edge_is_lit() {
        // red at the top left, blue at the top right, green under
        let n = 92u16;
        let mut px = std::vec![0u32; usize::from(n) * usize::from(n) / 2];
        for (i, w) in px.iter_mut().enumerate() {
            let (x, y) = (i % 46 * 2, i / 46);
            let c = match (y > 46, x > 46) {
                (true, _) => 0x07E0,
                (_, true) => 0x001F,
                _ => 0xF800,
            };
            *w = c | c << 16;
        }
        let light = lit(&mut px, n);
        assert_eq!(light, [0xFFFF_0000, 0xFF00_00FF, 0xFF00_FF00]);
        assert_ne!(px[0] & 0xFFFF, 0xF800, "lit");
        assert_eq!(px[60 * 46 + 30], 0x07E0_07E0, "the picture its own");
    }
}
