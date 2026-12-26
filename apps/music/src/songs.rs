//! Songs (R1103, R1104, the owner's pick D, "letters that grow",
//! 2026-12-25; docs/design/songs.md): every song in one list with its
//! sleeve and its stars, how it is sorted and what it is cut down to on
//! top, and the letters down the side, which grow round the finger.
//!
//! Iterate, don't imitate (rule 0): Windows Media Player Mobile sorted by
//! title only, its stars words in a list; the iPod's letters came up only
//! once a finger spun; Apple's strip is thinner than a fingertip and shows
//! letters nothing begins with; Poweramp drops its letters once the list is
//! sorted by anything but a name. Ours has only what is there (so each is
//! as tall as it can be), grows the five round the finger to a fingertip's
//! size with how many songs each has, follows the sort whatever it is (an
//! artist's letters, the stars, the months songs came), and its filters
//! stay on over every sort until tapped off. The order is made once and
//! kept until the card, a rating or a play changes it.

use super::library::{BAND_FOOT, LIST_VIEW, LW, LX};
use super::music_app::{Host, Library, Tab, Target, View, before, plural, sort};
use super::{clock_of, join, num};
use crate::{
    Argb, Cmd, Ctx, Event, FILES, Frame, Got, Key, KeyState, Pic, Rect, Reply, TEXT, W, kit,
};
use rp_app::kit::DIM;

/// The row of keys over the list, then the list's own window.
const HEAD: Rect = Rect::new(LX, BAND_FOOT, LW, 42);
pub const SONGS_VIEW: Rect = Rect::new(0, HEAD.y + 48, W, LIST_VIEW.h - 48);
/// The letters' strip, a fingertip wide.
const RAIL: Rect = Rect::new(W - 50, SONGS_VIEW.y, 42, SONGS_VIEW.h - 2);
/// A song's row, and the list's glass over its first.
pub const ROW: u16 = 52;
const PAD: u16 = 4;
/// The letters at most (`#` and the alphabet; the months of two years).
const MARKS: usize = 27;
/// A song is New while it came within this many days of the newest one on
/// the card: the last batch copied, whatever the clock says and however
/// long ago, so it is never empty.
const NEW_DAYS: u16 = 14;
/// The letters stay up this long after an arrow moved one.
const LINGER_MS: u32 = 900;
/// The keys' record: the sort, then the filters.
const KEPT: &[u8] = b"Music songs";
/// The songs played, kept by the OS's player (with this app closed too):
/// their files' keys, the latest first.
const PLAYED: &[u8] = b"Music played";

/// The sorts' words on the key and in its list.
const SORTS: [&[u8]; 4] = [b"By title", b"By artist", b"By stars", b"Newest"];
/// The filters' words and widths, a bit each.
const FILTERS: [(&[u8], u16); 3] = [(b"4 stars +", 110), (b"New", 84), (b"Unplayed", 132)];
const STARRED: u8 = 1;
const NEW: u8 = 2;
const UNPLAYED: u8 = 4;
const SORT_W: u16 = 126;
/// The sorts' list under its key.
const SHEET: Rect = Rect::new(LX, SONGS_VIEW.y - 4, 200, 4 * 48 + 8);

/// The stars' pictures: a star's side and the gap between two, in a row and
/// on the playing screen.
const SMALL: (u16, u16) = (13, 1);
const BIG: (u16, u16) = (22, 2);
const fn stars_wide(s: (u16, u16)) -> u16 {
    5 * s.0 + 4 * s.1
}
const _: () = assert!(stars_wide(SMALL) == kit::STARS.0 && SMALL.0 == kit::STARS.1);
const _: () = assert!(stars_wide(BIG) == kit::STARS_BIG.0 && BIG.0 == kit::STARS_BIG.1);

/// A letter (or a sort's own heading): its word, its first song's place in
/// the list and how many follow under it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mark {
    word: [u8; 3],
    pub first: u8,
    pub songs: u8,
}

impl Mark {
    const NONE: Self = Self {
        word: [0; 3],
        first: 0,
        songs: 0,
    };

    pub fn word(&self) -> &[u8] {
        let n = self.word.iter().position(|&c| c == 0).unwrap_or(3);
        &self.word[..n]
    }
}

/// What Songs keeps.
pub struct Songs {
    pub sort: u8,
    /// The filters on.
    pub only: u8,
    read: bool,
    /// The sorts' list up, and the one lit in it.
    pub open: bool,
    pick: u8,
    /// The letter under the finger (or just moved to by an arrow), and when
    /// an arrow's goes away.
    pub held: Option<u8>,
    until: Option<u32>,
    /// The list as shown, its letters, and what they were made from.
    order: [u8; FILES],
    n: u8,
    marks: [Mark; MARKS],
    k: u8,
    made: Option<[u8; 5]>,
    /// The songs played, a bit each; the song playing and the library when
    /// they were read, and how many times they changed.
    played: [u32; FILES.div_ceil(32)],
    heard: Option<(u8, Option<u8>)>,
    turn: u8,
    /// Each rating's stars painted, and the playing screen's with theirs.
    stars: [Option<Pic>; 6],
    big: Option<(Pic, u8)>,
    /// The letters painted (coverage, [`kit::LETTERS`]), and when these
    /// pictures were last seen to be there still.
    pub(crate) letters: Option<Pic>,
    seen: u32,
}

impl Songs {
    pub const NEW: Self = Self {
        sort: 0,
        only: 0,
        read: false,
        open: false,
        pick: 0,
        held: None,
        until: None,
        order: [0; FILES],
        n: 0,
        marks: [Mark::NONE; MARKS],
        k: 0,
        made: None,
        played: [0; FILES.div_ceil(32)],
        heard: None,
        turn: 0,
        stars: [None; 6],
        big: None,
        letters: None,
        seen: 0,
    };

    /// The songs shown, in their order.
    pub fn shown(&self) -> &[u8] {
        &self.order[..usize::from(self.n)]
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks[..usize::from(self.k)]
    }

    fn was_played(&self, s: u8) -> bool {
        self.played[usize::from(s / 32)] & (1 << (s % 32)) != 0
    }

    /// The letters let go and the sorts' list put away.
    pub fn put_away(&mut self) {
        (self.open, self.held, self.until) = (false, None, None);
    }

    /// The font letter `m` stands on the strip in (many letters, or a
    /// month's three: the small one).
    fn font(&self, cx: &Ctx, m: &Mark) -> &'static rp_app::Font {
        if self.k > 22 || m.word().len() > 1 {
            cx.fonts.label
        } else {
            cx.fonts.ui
        }
    }

    /// Where letter `i` stands on the strip.
    fn mark_y(&self, i: usize) -> u16 {
        RAIL.y + 6 + (i * usize::from(RAIL.h - 12) / usize::from(self.k.max(1))) as u16
    }

    /// The letter at screen row `y`, the nearest end past the strip.
    fn mark_at(&self, y: u16) -> Option<u8> {
        let k = u32::from(self.k);
        let y = u32::from(y.saturating_sub(RAIL.y + 6));
        k.checked_sub(1)
            .map(|last| (y * k / u32::from(RAIL.h - 12)).min(last) as u8)
    }
}

/// A FAT date as days that only grow (a month as 31).
const fn days(d: u16) -> u16 {
    (d >> 9) * 372 + ((d >> 5) & 15) * 31 + (d & 31)
}

/// The month a song came, for the Newest strip.
fn month(d: u16) -> [u8; 3] {
    const M: &[u8; 36] = b"JanFebMarAprMayJunJulAugSepOctNovDec";
    let m = usize::from((d >> 5) & 15);
    match m.checked_sub(1).and_then(|m| M.get(m * 3..m * 3 + 3)) {
        Some(w) => [w[0], w[1], w[2]],
        None => [b'-', 0, 0],
    }
}

/// Five stars, `lit` of them lit, painted `size` (16 samples a pixel): gold
/// with a brighter upper half, the rest dark glass.
#[optimize(size)]
#[inline(never)]
fn paint(px: &mut [Argb], (side, gap): (u16, u16), lit: u8) {
    // a star's ten corners round a circle of 1000
    const P: [(i32, i32); 10] = [
        (0, -1000),
        (235, -324),
        (951, -309),
        (380, 124),
        (588, 809),
        (0, 400),
        (-588, 809),
        (-380, 124),
        (-951, -309),
        (-235, -324),
    ];
    let wide = usize::from(stars_wide((side, gap)));
    let (s, step) = (i32::from(side), usize::from(side + gap));
    px.fill(0);
    for i in 0..usize::from(side) * usize::from(side) {
        let (col, row) = (i % usize::from(side), i / usize::from(side));
        let mut n = 0u32;
        for k in 0..16 {
            let u = (col as i32 * 8 + 1 + 2 * (k % 4)) * 250 / s - 1000;
            let v = (row as i32 * 8 + 1 + 2 * (k / 4)) * 250 / s - 950;
            let mut inside = false;
            for e in 0..10 {
                let (a, b) = (P[e], P[(e + 1) % 10]);
                if (a.1 > v) != (b.1 > v) && u < (b.0 - a.0) * (v - a.1) / (b.1 - a.1) + a.0 {
                    inside = !inside;
                }
            }
            n += u32::from(inside);
        }
        if n == 0 {
            continue;
        }
        let gold = if row < usize::from(side) / 2 {
            0x00FF_D978
        } else {
            0x00F2_A93A
        };
        for j in 0..5 {
            let c = if j < usize::from(lit) {
                gold
            } else {
                0x0070_7A84
            };
            if let Some(p) = px.get_mut(row * wide + j * step + col) {
                *p = (n * 16).min(255) << 24 | c;
            }
        }
    }
}

impl<H: Host> View<'_, H> {
    /// Whether Songs is up with its keys and its letters (a search's
    /// matches have neither).
    pub fn by_letter(&self) -> bool {
        self.m.app() == Some(Tab::Songs)
            && self.m.detail.is_none()
            && self.m.lib.got == Got::Yes
            && self.m.query_n == 0
    }

    /// Songs' order brought up to date: its keys read once, the songs
    /// played read as another begins, the list made again only when one of
    /// them, the card or a rating changed.
    #[optimize(size)]
    #[inline(never)]
    pub fn songs_ready(&mut self, cx: &Ctx) {
        self.read_ratings(cx);
        let m = &mut *self.m;
        if !m.sl.read {
            m.sl.read = true;
            let mut b = [0u8; 2];
            if rp_app::menu::load(cx, KEPT, &mut b) {
                (m.sl.sort, m.sl.only) = (b[0].min(3), b[1] & 7);
            }
        }
        let heard = Some((m.lib.turn, m.playing.map(|p| p.n)));
        if m.sl.heard != heard {
            m.sl.heard = heard;
            let mut b = [0u8; FILES * 4];
            if rp_app::menu::load(cx, PLAYED, &mut b) {
                let mut now = [0u32; FILES.div_ceil(32)];
                for (s, x) in m.lib.songs[..usize::from(m.lib.n)].iter().enumerate() {
                    let key = x.key.to_le_bytes();
                    if x.key != 0 && b.as_chunks::<4>().0.contains(&key) {
                        now[s / 32] |= 1 << (s % 32);
                    }
                }
                if now != m.sl.played {
                    m.sl.played = now;
                    m.sl.turn = m.sl.turn.wrapping_add(1);
                }
            }
        }
        let made = [m.lib.turn, m.sl.sort, m.sl.only, m.rated, m.sl.turn];
        if m.sl.made != Some(made) {
            m.sl.made = Some(made);
            self.songs_make();
            self.letters_paint(cx);
        }
        // (R923's class: a picture taken back while Music was away is
        // painted again, not drawn as nothing)
        if cx.ms.wrapping_sub(self.m.sl.seen) >= 1000
            && let Some(pics) = cx.pics
        {
            let sl = &mut self.m.sl;
            sl.seen = cx.ms;
            for p in &mut sl.stars {
                *p = p.filter(|&p| pics.is_live(p));
            }
            if sl.letters.is_none_or(|p| !pics.is_live(p)) {
                sl.letters = None;
                self.letters_paint(cx);
            }
        }
    }

    /// The letters down the side painted into their picture.
    #[optimize(size)]
    #[inline(never)]
    fn letters_paint(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        let (w, h) = kit::LETTERS;
        let had = self.m.sl.letters;
        self.m.sl.letters = had.or_else(|| pics.alloc_exact(w, h));
        let sl = &self.m.sl;
        let Some(pic) = sl.letters else { return };
        pics.write(pic, |px| {
            px.fill(0);
            for (i, m) in sl.marks().iter().enumerate() {
                let font = sl.font(cx, m);
                let mut x = i32::from(RAIL.w.saturating_sub(font.width(m.word())) / 2);
                let foot = i32::from(sl.mark_y(i) + 14 - RAIL.y);
                for g in m.word().iter().filter_map(|&c| font.glyph(c)) {
                    // (a letter of the strip is under 32 across)
                    let mut row = [0u8; 32];
                    let wide = usize::from(g.w).clamp(1, row.len());
                    for k in 0..wide * usize::from(g.h) {
                        if k % wide == 0 && !g.row_into(k / wide, &mut row) {
                            break;
                        }
                        let c = row[k % wide];
                        let gx = x + i32::from(g.left) + (k % wide) as i32;
                        let gy = foot - i32::from(g.top) + (k / wide) as i32;
                        if gx < 0 || gx >= i32::from(w) * 8 || gy < 0 || gy >= i32::from(h) {
                            continue;
                        }
                        let (gx, gy) = (gx as usize, gy as usize);
                        // eight pixels a word, the first in its first
                        // byte's high half
                        let shift = gx % 8 / 2 * 8 + 4 * (1 - gx % 2);
                        px[gy * usize::from(w) + gx / 8] |= u32::from(c >> 4) << shift;
                    }
                    x += i32::from(g.advance);
                }
            }
        });
    }

    /// The list and its letters made.
    #[optimize(size)]
    #[inline(never)]
    fn songs_make(&mut self) {
        let lib = &self.m.lib;
        let count = usize::from(lib.n);
        let of = |s: u8| &lib.songs[usize::from(s)];
        let mut stars = [0u8; FILES];
        for (s, r) in stars.iter_mut().enumerate().take(count) {
            *r = self.rating(s as u8);
        }
        let newest = lib.songs[..count].iter().map(|x| days(x.day)).max();
        let since = newest.unwrap_or(0).saturating_sub(NEW_DAYS);
        let (sl, sorted) = (&self.m.sl, self.m.sl.sort);
        let shown = |s: &u8| {
            (sl.only & STARRED == 0 || stars[usize::from(*s)] >= 4)
                && (sl.only & NEW == 0 || (of(*s).day != 0 && days(of(*s).day) >= since))
                && (sl.only & UNPLAYED == 0 || !sl.was_played(*s))
        };
        let mut order = [0u8; FILES];
        let mut n = 0;
        for &s in lib.by_title[..count].iter().filter(|s| shown(s)) {
            order[n] = s;
            n += 1;
        }
        // (the sort is stable: ties stay by title)
        let list = &mut order[..n];
        match sorted {
            1 => sort(list, |a, b| {
                let (a, b) = (of(a), of(b));
                if a.artist != b.artist {
                    let who = |x: u8| lib.artists[usize::from(x)].name;
                    return before(who(a.artist).get(), who(b.artist).get());
                }
                if a.album != b.album {
                    let what = |x: u8| lib.albums[usize::from(x)].name;
                    return before(what(a.album).get(), what(b.album).get());
                }
                // (a song with no number after the numbered ones)
                a.track.wrapping_sub(1) < b.track.wrapping_sub(1)
            }),
            2 => sort(list, |a, b| stars[usize::from(a)] > stars[usize::from(b)]),
            3 => sort(list, |a, b| of(a).day > of(b).day),
            _ => {}
        }
        let mut marks = [Mark::NONE; MARKS];
        let mut k = 0;
        for (i, &s) in order[..n].iter().enumerate() {
            let x = of(s);
            let word = match sorted {
                1 => [
                    Library::letter(lib.artists[usize::from(x.artist)].name.get()),
                    0,
                    0,
                ],
                2 => match stars[usize::from(s)] {
                    0 => [b'-', 0, 0],
                    r => [b'0' + r, 0, 0],
                },
                3 => month(x.day),
                _ => [Library::letter(x.title.get()), 0, 0],
            };
            // (past the strip's room, the rest under its last)
            if k > 0 && (marks[k - 1].word == word || k == MARKS) {
                marks[k - 1].songs += 1;
            } else {
                marks[k] = Mark {
                    word,
                    first: i as u8,
                    songs: 1,
                };
                k += 1;
            }
        }
        let sl = &mut self.m.sl;
        (sl.order, sl.n, sl.marks, sl.k) = (order, n as u8, marks, k as u8);
    }

    /// The keys over the list: how it is sorted, and what it is cut down
    /// to, lit while on.
    pub fn songs_head(&mut self, f: &mut Frame, cx: &Ctx) {
        let r = Rect::new(HEAD.x, HEAD.y, SORT_W, HEAD.h);
        let h = H::of(Target::SongSort);
        self.s.dots.add(r, h);
        let st = match self.s.state(h) {
            KeyState::Rest if self.m.sl.open => KeyState::On,
            st => st,
        };
        kit::key(f, cx, r, st);
        let word = SORTS[usize::from(self.m.sl.sort)];
        kit::text(f, r.x + 12, r.y + 27, cx.fonts.ui, TEXT, word);
        kit::arrow(f, r.right() - 20, r.y + 18, !self.m.sl.open, TEXT);
        let mut x = r.right() + 4;
        for (k, (word, wide)) in FILTERS.into_iter().enumerate() {
            let r = Rect::new(x, HEAD.y, wide.min(HEAD.right() - x), HEAD.h);
            x += wide + 4;
            let h = H::of(Target::SongOnly(1 << k));
            self.s.dots.add(r, h);
            let st = match self.s.state(h) {
                KeyState::Rest if self.m.sl.only & (1 << k) != 0 => KeyState::On,
                st => st,
            };
            kit::key(f, cx, r, st);
            kit::centred(f, r, r.y + 26, cx.fonts.label, TEXT, word);
        }
    }

    /// The songs, each with its sleeve, its artist, its time and its stars;
    /// only those near the window laid.
    pub fn songs_list(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let n = usize::from(self.m.sl.n);
        let g = Rect::new(LX, 0, LW - 46, (n as u16 * ROW).max(ROW) + 2 * PAD);
        self.s.panel(f, cx, g);
        if n == 0 {
            let words = b"No songs here: tap a lit key off";
            crate::shared::text(f, top, g.x + 14, 36, cx.fonts.ui, DIM, words);
            return g.bottom();
        }
        let from = self.s.list.offset().max(0) as usize / usize::from(ROW);
        let till = from + usize::from(self.s.view.h / ROW) + 3;
        let (mut drawn, mut nd) = ([u8::MAX; 12], 0);
        for i in from.saturating_sub(1)..till.min(n) {
            let s = self.m.sl.order[i];
            let row = Rect::new(g.x, g.y + PAD + i as u16 * ROW, g.w, ROW);
            self.star_row(f, cx, top, row, s);
            let al = self.m.lib.songs[usize::from(s)].album;
            if nd < drawn.len() && !drawn.contains(&al) {
                drawn[nd] = al;
                nd += 1;
            }
        }
        self.sleeves_end(cx, &drawn[..nd]);
        g.bottom()
    }

    fn star_row(&mut self, f: &mut Frame, cx: &Ctx, top: i32, row: Rect, s: u8) {
        let h = H::of(Target::Song(s));
        self.s.spot_at(row, h);
        let Some(r) = self.s.screen(row) else { return };
        let st = match self.s.state(h) {
            KeyState::Rest if self.m.playing.is_some_and(|p| p.n == s) => KeyState::On,
            st => st,
        };
        if st != KeyState::Rest {
            kit::row_key(f, cx, r, st);
        }
        let x = self.m.lib.songs[usize::from(s)];
        let side = kit::MUSIC_SONG;
        let art = Rect::new(row.x + 6, row.y + (ROW - side) / 2, side, side);
        self.sleeve(f, cx, art, x.album, KeyState::Rest);
        if r.h != row.h {
            return;
        }
        let (lead, room) = (56, row.w - 156);
        let title = match x.title.get() {
            b"" => self.files[0].name(usize::from(s)),
            t => t,
        };
        kit::fitted(f, r.x + lead, r.y + 23, cx.fonts.ui, TEXT, title, room);
        let who = self.m.lib.artists[usize::from(x.artist)].name;
        kit::fitted(
            f,
            r.x + lead,
            r.y + 43,
            cx.fonts.label,
            DIM,
            who.get(),
            room,
        );
        let mut b = [0u8; 12];
        let tn = match x.secs {
            0 => 0,
            secs => clock_of(u32::from(secs), &mut b),
        };
        kit::right(f, r.right() - 12, r.y + 23, cx.fonts.label, DIM, &b[..tn]);
        let lit = self.rating(s).min(5);
        if self.m.sl.stars[usize::from(lit)].is_none()
            && let Some(pics) = cx.pics
        {
            let (w, h) = kit::STARS;
            self.m.sl.stars[usize::from(lit)] = pics.alloc_exact(w, h).inspect(|&p| {
                pics.write(p, |px| paint(px, SMALL, lit));
            });
        }
        if let (Some(pic), Ok(y)) = (
            self.m.sl.stars[usize::from(lit)],
            i16::try_from(top + i32::from(row.y) + 30),
        ) {
            let x = row.right() - 12 - kit::STARS.0;
            f.push(Cmd::Pic { x, y, pic });
        }
    }

    /// The letters down the side, and the five round the finger grown; the
    /// sorts' list when it is up. Over the list, standing still.
    #[optimize(size)]
    #[inline(never)]
    pub fn songs_over(&mut self, f: &mut Frame, cx: &Ctx) {
        kit::panel(f, cx, RAIL);
        let sl = &self.m.sl;
        let one = |f: &mut Frame, i: usize, m: &Mark, ink| {
            kit::centred(f, RAIL, sl.mark_y(i) + 14, sl.font(cx, m), ink, m.word());
        };
        // (one picture: a command a letter took the frame's last ones, and
        // two of the three dots went missing)
        let color = if sl.held.is_none() { TEXT } else { DIM };
        if let Some(pic) = sl.letters {
            let (x, y) = (RAIL.x, RAIL.y as i16);
            f.push(Cmd::Cover { x, y, pic, color });
        } else {
            for (i, m) in sl.marks().iter().enumerate() {
                one(f, i, m, color);
            }
        }
        if let Some(i) = sl.held.map(usize::from)
            && let Some(m) = sl.marks().get(i)
        {
            one(f, i, m, TEXT);
        }
        if let Some(at) = sl.held.map(usize::from) {
            // the middle one largest, with how many songs it has
            const TALL: [u16; 5] = [40, 48, 68, 48, 40];
            const ALL: u16 = 40 + 48 + 68 + 48 + 40 + 16;
            let mut y = (sl.mark_y(at) + 8)
                .saturating_sub(ALL / 2)
                .clamp(RAIL.y, RAIL.bottom() - ALL);
            for (j, h) in TALL.into_iter().enumerate() {
                let r = Rect::new(0, y, if j == 2 { 184 } else { h + 12 }, h);
                let r = Rect::new(RAIL.x - 8 - r.w, r.y, r.w, r.h);
                y += h + 4;
                let m = (at + j).checked_sub(2).and_then(|i| sl.marks().get(i));
                let Some(m) = m else { continue };
                let st = if j == 2 { KeyState::On } else { KeyState::Rest };
                kit::key(f, cx, r, st);
                let w = h + 12;
                let t = Rect::new(r.right() - w, r.y, w, h);
                let font = if m.word().len() > 1 {
                    cx.fonts.ui
                } else {
                    cx.fonts.title
                };
                kit::centred(f, t, r.y + h / 2 + 10, font, TEXT, m.word());
                if j == 2 {
                    let (mut d, mut b) = ([0u8; 4], [0u8; 16]);
                    let songs = plural(m.songs, b" song", b" songs");
                    let n = join(&mut b, &[num(usize::from(m.songs), &mut d), songs]);
                    kit::text(f, r.x + 14, r.y + h / 2 + 6, cx.fonts.label, TEXT, &b[..n]);
                }
            }
        }
        if self.m.sl.open {
            kit::panel(f, cx, SHEET);
            for (k, word) in SORTS.into_iter().enumerate() {
                let r = sheet_row(k);
                if usize::from(self.m.sl.pick) == k {
                    kit::key(f, cx, r, KeyState::On);
                }
                kit::text(f, r.x + 14, r.y + 28, cx.fonts.ui, TEXT, word);
            }
        }
    }

    /// The list moved so song `i` of it is at the top.
    fn songs_to(&mut self, i: u8) {
        let y = match i {
            0 => 0,
            i => i32::from(PAD) + i32::from(i) * i32::from(ROW),
        };
        let h = i32::from(self.s.view.h);
        self.s.list.show(y, h, h);
    }

    /// A letter on or back by the D-pad, from the song in focus (else the
    /// one at the list's top): its first song in focus, so the letters past
    /// where the list ends are reached too. False: no letter that way.
    #[optimize(size)]
    #[inline(never)]
    pub fn letter_turn(&mut self, after: bool, ms: u32) -> bool {
        let sl = &self.m.sl;
        let at = match self.s.fsel.and_then(H::music) {
            Some(Target::Song(s)) => sl.shown().iter().position(|&x| x == s),
            _ => None,
        };
        let on = at.is_some();
        let at = at.unwrap_or(self.s.list.offset().max(0) as usize / usize::from(ROW)) as u8;
        let here = sl.marks().iter().rposition(|m| m.first <= at);
        let to = match (here, after) {
            (Some(i), true) => i + 1,
            // (from inside a letter, first back to its own beginning)
            (Some(i), false) if on && sl.marks[i].first < at => i,
            (Some(i), false) if i > 0 => i - 1,
            _ => return false,
        };
        let Some(m) = sl.marks().get(to).copied() else {
            return false;
        };
        let s = sl.order[usize::from(m.first)];
        (self.m.sl.held, self.m.sl.until) = (Some(to as u8), Some(ms.wrapping_add(LINGER_MS)));
        self.songs_to(m.first);
        self.s.fsel = Some(H::of(Target::Song(s)));
        true
    }

    /// Whether the letters an arrow brought up are still to go away.
    pub fn letters_linger(&self) -> bool {
        self.m.sl.until.is_some()
    }

    /// The pen and the ticks Songs takes before the list: the sorts' list
    /// while it is up, a finger on the letters, the letters going away.
    #[optimize(size)]
    pub fn songs_pen(&mut self, e: Event, ms: u32) -> Option<Reply> {
        if !self.by_letter() {
            self.m.sl.put_away();
            return None;
        }
        if self.m.sl.open {
            let row = |x, y| (0..SORTS.len()).find(|&k| sheet_row(k).contains_point(x, y));
            return match e {
                Event::PenDown { x, y } | Event::PenMove { x, y } => {
                    if let Some(k) = row(x, y) {
                        self.m.sl.pick = k as u8;
                    }
                    Some(Reply::Redraw)
                }
                Event::PenUp { x, y } => {
                    match row(x, y) {
                        Some(k) => self.songs_by(k as u8, self.m.sl.only),
                        None if !SHEET.contains_point(x, y) => self.m.sl.open = false,
                        None => {}
                    }
                    Some(Reply::Redraw)
                }
                _ => None,
            };
        }
        let on = |x: u16, y: u16| x + 4 >= RAIL.x && y >= RAIL.y && y < RAIL.bottom();
        let finger = self.m.sl.held.is_some() && self.m.sl.until.is_none();
        match e {
            Event::PenDown { x, y } if on(x, y) => self.letter_held(y),
            Event::PenDown { .. } => {
                self.m.sl.put_away();
                None
            }
            Event::PenMove { y, .. } if finger => self.letter_held(y),
            Event::PenUp { .. } if finger => {
                self.m.sl.put_away();
                Some(Reply::Redraw)
            }
            Event::Tick if let Some(t) = self.m.sl.until => {
                if ms.wrapping_sub(t) < u32::MAX / 2 {
                    self.m.sl.put_away();
                    return Some(Reply::Redraw);
                }
                None
            }
            _ => None,
        }
    }

    /// The finger on the strip at row `y`.
    fn letter_held(&mut self, y: u16) -> Option<Reply> {
        let to = self.m.sl.mark_at(y)?;
        let was = self.m.sl.held.replace(to);
        self.m.sl.until = None;
        if was == Some(to) {
            return Some(Reply::Nothing);
        }
        self.s.fsel = None;
        self.songs_to(self.m.sl.marks[usize::from(to)].first);
        Some(Reply::Redraw)
    }

    /// The D-pad in the sorts' list; `None`: it isn't up.
    #[optimize(size)]
    pub fn sorts_key(&mut self, k: Key) -> Option<Reply> {
        if !self.m.sl.open || !self.by_letter() {
            return None;
        }
        let (sl, last) = (&mut self.m.sl, SORTS.len() as u8 - 1);
        match k {
            Key::Up => sl.pick = sl.pick.checked_sub(1).unwrap_or(last),
            Key::Down => sl.pick = if sl.pick >= last { 0 } else { sl.pick + 1 },
            Key::Enter => {
                let (pick, only) = (sl.pick, sl.only);
                self.songs_by(pick, only);
                self.s.fsel = Some(H::of(Target::SongSort));
            }
            Key::App => return None,
            _ => sl.open = false,
        }
        Some(Reply::Redraw)
    }

    /// Songs' key acted on: the sorts' list up, or a filter on or off.
    #[optimize(size)]
    #[inline(never)]
    pub fn songs_act(&mut self, only: Option<u8>) {
        match only {
            Some(bit) => self.songs_by(self.m.sl.sort, self.m.sl.only ^ bit),
            None => (self.m.sl.open, self.m.sl.pick) = (true, self.m.sl.sort),
        }
    }

    /// Songs sorted and cut down so from here on, kept for next time.
    #[optimize(size)]
    #[inline(never)]
    fn songs_by(&mut self, sort: u8, only: u8) {
        self.m.sl.put_away();
        if (sort, only) != (self.m.sl.sort, self.m.sl.only) {
            (self.m.sl.sort, self.m.sl.only) = (sort, only);
            self.m.sl_save = true;
            self.s.list.top();
        }
    }

    /// What a tap changed, put in the store (an event has no way to it).
    #[optimize(size)]
    #[inline(never)]
    pub fn songs_keep(&mut self, cx: &Ctx) {
        if core::mem::take(&mut self.m.sl_save) {
            let _ = rp_app::menu::save(cx, KEPT, &[self.m.sl.sort, self.m.sl.only]);
        }
        if let Some((s, stars)) = self.m.rate_to.take() {
            self.read_ratings(cx);
            // (the star it already has, tapped again: not rated)
            let stars = if self.rating(s) == stars { 0 } else { stars };
            self.rate(s, stars, cx);
        }
    }

    /// The playing song's five stars on the deck, each a tap (R1104:
    /// Windows Media Player 10 Mobile's, and by the D-pad too).
    pub fn deck_stars(&mut self, f: &mut Frame, cx: &Ctx, top: i32, right: u16, s: u8) {
        self.read_ratings(cx);
        let lit = self.rating(s).min(5);
        let ((w, h), step) = (kit::STARS_BIG, BIG.0 + BIG.1);
        let (x, y) = (right - w, 200);
        for k in 0..5u8 {
            let r = Rect::new(x + u16::from(k) * step - 1, y - 6, step, h + 12);
            self.s.spot_at(r, H::of(Target::Star(k + 1)));
        }
        let Some(pics) = cx.pics else { return };
        if self.m.sl.big.is_none_or(|(_, n)| n != lit) {
            if let Some((old, _)) = self.m.sl.big.take() {
                pics.free(old);
            }
            self.m.sl.big = pics.alloc_exact(w, h).map(|p| {
                pics.write(p, |px| paint(px, BIG, lit));
                (p, lit)
            });
        }
        if let (Some((pic, _)), Ok(y)) = (self.m.sl.big, i16::try_from(top + i32::from(y))) {
            f.push(Cmd::Pic { x, y, pic });
        }
    }
}

/// Row `k` of the sorts' list.
const fn sheet_row(k: usize) -> Rect {
    Rect::new(SHEET.x + 6, SHEET.y + 4 + k as u16 * 48, SHEET.w - 12, 46)
}
