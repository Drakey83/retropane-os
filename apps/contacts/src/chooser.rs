//! A person's picture chosen from a grid of thumbnails, each tried in the
//! person's own disc before it is kept (R397, design A grid, the pick
//! 2026-11-24; run today-0014).
//!
//! Iterate, don't imitate (rule 0):
//! - **Windows Mobile 5**: Contacts' Picture opens the Pictures picker, a
//!   grid of My Pictures; a tap takes the picture at once, unseen in the
//!   contact. **iOS / Android**: a grid, then a separate move-and-scale
//!   screen with the round crop over it. **The build before this**: file
//!   names only, nothing seen before it was taken.
//! - Ours: the card's and the PC's together (badged) in **one grid that
//!   scrolls** (R478, the pick B, 2026-12-25; twelve and MORE before), and
//!   a tap **tries** the picture in the header's disc exactly as the card
//!   will show it (the kept format's disc and edge); USE keeps it. No crop
//!   screen, no second step, and **no second fetch**: a thumbnail *is* the
//!   picture kept (the 96 px square the store packs), so USE packs it from
//!   the grid with no wait. The card's come from the camera's own Exif
//!   thumbnail where there is one (rp_pim:jpeg: a 4 MB photo read as its
//!   first piece), the PC's as the relay's 96 px square.
//! - Read ahead, and once: the rows shown first, then two below and one
//!   above, never while the grid flies (its frames are the glide's); what
//!   was read stays until thirty are held, then the farthest goes.
//! - Memory: no new picture memory. Each thumbnail is a 16-bit picture in
//!   a slot made for just that (`kit::PHOTO`, sixteen, and the taller ones
//!   Music's albums use while it is not shown), so nothing is copied or
//!   renewed as one lands, and a cell cut by the window is one command
//!   (twelve in one atlas needed a clip each, and the map's slot). The
//!   header's disc takes the card's 96 px initials disc's slot while it
//!   shows a picture; the card's decoder the other 96 px slot. All are
//!   given back on leaving.

use rp_app::did;
use rp_app::kit::{self, DIM, KeyState, TEXT, tint};
use rp_app::{Cmd, Ctx, Frame, Key, Pics, Rect, Text};
use rp_pim::store::{Kind, tag};

use super::{Contacts, View, Want, photo};

/// Pictures the grid lists at most: the card's, then the PC's (which
/// lists no more than 250).
pub const MOST: usize = 240;
/// The thumbnails' side: the kept picture's.
const SIDE: usize = photo::SIDE;
/// A thumbnail's words a row (two pixels a word).
const ROW_WORDS: usize = SIDE / 2;
/// Thumbnails held at most.
const HELD: usize = 30;
/// Rows read ahead below those shown, and above.
const AHEAD: usize = 2;
const BEHIND: usize = 1;
/// The keys past the cells: the picture taken away, the picture tried
/// kept.
pub(crate) const REMOVE: u8 = 251;
pub(crate) const USE: u8 = 252;
/// The keys under the grid (as design A drew them).
pub(crate) const REMOVE_KEY: Rect = Rect::new(152, 518, 160, 40);
pub(crate) const USE_KEY: Rect = Rect::new(328, 518, 136, 40);
/// The header's disc.
const DISC: (u16, u16) = (24, 52);
/// The grid's window: three rows whole, or four cut; the bar beside it.
pub(crate) const GRID: Rect = Rect::new(0, 172, 467, 336);
/// A cell's side, and from one to the next.
const CELL: u16 = 108;
const STEP: u16 = 114;
/// The scroll bar: where it runs, across, and its light.
const BAR: Rect = Rect::new(468, GRID.y + 2, 5, GRID.h - 4);
const BAR_INK: rp_app::Argb = 0xFF96_A5AC;
/// Rows the window shows at once, at most.
const ROWS: usize = 4;

// The rows shown and read ahead, and the one tried, always held.
const _: () = assert!(4 * (ROWS + AHEAD + BEHIND) < HELD && MOST < REMOVE as usize);

/// Cell `k`'s key on the screen with the grid at its top.
#[must_use]
pub const fn cell_rect(k: usize) -> Rect {
    Rect::new(
        16 + (k % 4) as u16 * STEP,
        GRID.y + (k / 4) as u16 * STEP,
        CELL,
        CELL,
    )
}

/// Where a picture is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    /// The device's own card.
    Card,
    /// The PC on the dock (its Pictures folder).
    Pc,
}

/// A cell's thumbnail.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Thumb {
    /// Not asked yet.
    Waiting,
    /// Being read (the card) or asked (the PC).
    Asked,
    /// Held.
    Shown,
    /// Not a picture this can read; its name shows instead.
    Failed,
}

/// The PC's list, its next names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    /// To be asked.
    Wanted,
    /// Asked.
    Asked,
    /// Come (or refused).
    Got,
}

/// What the header's disc shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Head {
    /// The person's initials (`Contacts::big`), or not painted yet.
    Initials,
    /// The picture kept now.
    Kept,
    /// The picture tried.
    Tried,
}

/// The chooser's state.
pub struct Chooser {
    /// The card's list has come (or the card said none).
    pub(crate) card_listed: bool,
    /// Every picture listed so far, its number where it is and its name:
    /// the card's `n_card`, then the PC's, `n` in all; the PC has more.
    pub(crate) listed: [(u8, Text<28>); MOST],
    pub(crate) n: usize,
    pub(crate) n_card: usize,
    pub(crate) list: List,
    pub(crate) more: bool,
    /// Each picture's thumbnail, and those held (whose, the picture).
    pub(crate) thumbs: [Thumb; MOST],
    pub(crate) held: [(u8, Option<rp_app::Pic>); HELD],
    /// A cell tapped before its thumbnail came: read first, tried as it
    /// comes.
    pub(crate) wanted: Option<u8>,
    /// The cell tried and its name.
    pub(crate) tried: Option<u8>,
    pub(crate) tried_name: Text<28>,
    /// The header's disc picture.
    pub(crate) head: Option<rp_app::Pic>,
    pub(crate) shows: Head,
    /// Whether the header needs its disc painted again (opened).
    pub(crate) repaint: bool,
    /// The grid's scroll.
    pub(crate) scroll: rp_app::scroll::List,
    /// The keys on the screen and what each does (a cell's number, or
    /// [`REMOVE`], [`USE`]).
    pub(crate) keys: [(Rect, u8); 4 * ROWS + 2],
    pub(crate) n_keys: usize,
}

/// No cell's.
const NONE: u8 = u8::MAX;

impl Chooser {
    /// Closed.
    #[must_use]
    pub const fn new() -> Self {
        let mut scroll = rp_app::scroll::List::new();
        // (the bar says there is more: no key for it)
        scroll.fades = true;
        Self {
            card_listed: false,
            listed: [(0, Text::EMPTY); MOST],
            n: 0,
            n_card: 0,
            list: List::Wanted,
            more: false,
            thumbs: [Thumb::Waiting; MOST],
            held: [(NONE, None); HELD],
            wanted: None,
            tried: None,
            tried_name: Text::EMPTY,
            head: None,
            shows: Head::Initials,
            repaint: true,
            scroll,
            keys: [(Rect::new(0, 0, 0, 0), 0); 4 * ROWS + 2],
            n_keys: 0,
        }
    }

    /// From its start, in place: nothing listed or tried. Pictures still
    /// held are no cell's any more, their slots the next ones'.
    fn open(&mut self) {
        self.card_listed = false;
        self.n = 0;
        self.n_card = 0;
        self.list = List::Wanted;
        self.more = false;
        self.thumbs.fill(Thumb::Waiting);
        for h in &mut self.held {
            h.0 = NONE;
        }
        self.wanted = None;
        self.tried = None;
        self.tried_name = Text::EMPTY;
        self.repaint = true;
        self.scroll.top();
        self.n_keys = 0;
    }

    /// One more picture listed; false when the list is full.
    fn add(&mut self, number: u8, name: &[u8]) -> bool {
        let Some(at) = self.listed.get_mut(self.n) else {
            return false;
        };
        *at = (number, Text::of(name));
        self.n += 1;
        true
    }

    /// The rows the window shows, any part of them: from, to (past it).
    fn rows(&self) -> (usize, usize) {
        let off = self.scroll.offset().max(0) as usize;
        let step = usize::from(STEP);
        let from = (off + step - usize::from(CELL)) / step;
        let all = self.n.div_ceil(4);
        let to = (off + usize::from(GRID.h)).div_ceil(step);
        (from.min(all), to.min(from + ROWS).min(all))
    }

    /// The cells whose thumbnails are to be held now, in the order they
    /// are wanted: those shown, the rows below, the row above.
    fn near(&self) -> impl Iterator<Item = usize> + use<> {
        let (from, to) = self.rows();
        let n = self.n;
        (from * 4..(to + AHEAD) * 4)
            .chain(from.saturating_sub(BEHIND) * 4..from * 4)
            .filter(move |&k| k < n)
    }

    /// Cell `k`'s picture, while held.
    fn pic(&self, k: usize) -> Option<rp_app::Pic> {
        self.held.iter().find(|h| usize::from(h.0) == k)?.1
    }

    /// Cell `k`'s key where it is now.
    pub(crate) fn cell_at(&self, k: usize) -> Rect {
        let r = cell_rect(k);
        let y = i32::from(r.y) - self.scroll.offset();
        Rect::new(r.x, y.clamp(0, i32::from(u16::MAX)) as u16, r.w, r.h)
    }

    /// Cell `k`'s thumbnail made from its square (`get`: its pixel at x, y
    /// as RGB565) in a slot of its own: whether there was one.
    fn make(&mut self, pics: &Pics, k: usize, get: &dyn Fn(usize, usize) -> u16) -> bool {
        let Some((at, pic)) = self.room(pics) else {
            return false;
        };
        self.held[at] = (k as u8, Some(pic));
        pics.write(pic, |words| {
            for (y, row) in words.as_chunks_mut::<ROW_WORDS>().0.iter_mut().enumerate() {
                // (a taller slot's last row: the one above it again)
                let y = y.min(SIDE - 1);
                for (x, w) in row.iter_mut().enumerate() {
                    *w = u32::from(get(2 * x, y)) | u32::from(get(2 * x + 1, y)) << 16;
                }
            }
        })
    }

    /// A picture's slot for one more thumbnail, and its place among those
    /// held: a slot made for one, else a taller one of an album's; with
    /// neither, or thirty held, the farthest from those wanted now is given
    /// up for it (never the one tried or tapped).
    fn room(&mut self, pics: &Pics) -> Option<(usize, rp_app::Pic)> {
        let (w, h) = (ROW_WORDS as u16, SIDE as u16);
        loop {
            if let Some(at) = self.held.iter().position(|t| t.1.is_none())
                // (a row taller than the 96 px slots, which are the
                // header's disc's and the decoder's)
                && let Some(p) = pics.alloc_exact(w, h).or_else(|| pics.alloc(w, h + 1))
            {
                return Some((at, p));
            }
            let (from, to) = self.rows();
            let far = |g: u8| {
                let row = usize::from(g) / 4;
                from.saturating_sub(row).max((row + 1).saturating_sub(to))
            };
            let kept = [self.tried, self.wanted];
            let (at, g) = self
                .held
                .iter()
                .enumerate()
                .filter(|(_, t)| t.1.is_some())
                .map(|(at, t)| (at, t.0))
                .filter(|&(_, g)| g == NONE || !kept.contains(&Some(g)) && far(g) > 0)
                .max_by_key(|&(_, g)| if g == NONE { usize::MAX } else { far(g) })?;
            if let Some(p) = self.held[at].1.take() {
                pics.free(p);
            }
            self.held[at].0 = NONE;
            if let Some(t) = self.thumbs.get_mut(usize::from(g)) {
                *t = Thumb::Waiting;
            }
        }
    }
}

impl Chooser {
    /// The scroll bar's light: how much of the grid is shown, and where.
    pub(crate) fn bar(&self) -> Option<Rect> {
        let max = self.scroll.scroll.max();
        if max <= 0 {
            return None;
        }
        let (run, win) = (i32::from(BAR.h), i32::from(GRID.h));
        let h = (run * win / (win + max)).max(24);
        let y = (run - h) * self.scroll.offset().clamp(0, max) / max;
        Some(Rect::new(BAR.x, BAR.y + y as u16, BAR.w, h as u16))
    }
}

/// The PC's names an answer holds when more follow.
const PC_PAGE: usize = 13;

/// A list's pictures, "number|name" a line.
fn listed(body: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    body.split(|&c| c == b'\n').filter_map(|line| {
        let bar = line.iter().position(|&c| c == b'|')?;
        let number = line[..bar].iter().try_fold(0u8, |v, &c| {
            c.is_ascii_digit()
                .then(|| v.checked_mul(10)?.checked_add(c - b'0'))
                .flatten()
        })?;
        Some((number, &line[bar + 1..]))
    })
}

impl Default for Chooser {
    fn default() -> Self {
        Self::new()
    }
}

/// RGB565 with a 2 x 2 ordered dither (the screen's own depth): what the
/// grid keeps of a decoded pixel.
fn to565(r: u8, g: u8, b: u8, x: usize, y: usize) -> u16 {
    let d = [[0u16, 2], [3, 1]][y & 1][x & 1];
    let c5 = |v: u8| ((u16::from(v) + d * 2).min(255) >> 3) & 31;
    let c6 = |v: u8| ((u16::from(v) + d).min(255) >> 2) & 63;
    c5(r) << 11 | c6(g) << 5 | c5(b)
}

/// A 565 pixel as 8-bit red, green, blue.
const fn rgb_of(v: u16) -> (u8, u8, u8) {
    let (r, g, b) = ((v >> 11) & 31, (v >> 5) & 63, v & 31);
    (
        (r << 3 | r >> 2) as u8,
        (g << 2 | g >> 4) as u8,
        (b << 3 | b >> 2) as u8,
    )
}

/// Pixel x, y of a thumbnail's words.
fn px_of(words: &[u32], x: usize, y: usize) -> u16 {
    let w = words.get(y * ROW_WORDS + x / 2).copied().unwrap_or(0);
    (w >> (16 * (x & 1))) as u16
}

/// The disc of a kept picture drawn from a square's pixels, as
/// `photo::decode` draws a kept one: clear outside the disc, the edge's
/// ring at 0x90, five bits a channel.
fn paint_disc(px: &mut [u32], get: &dyn Fn(usize, usize) -> u16) {
    let s = SIDE as i32;
    let edge = (s - 2) * (s - 2);
    px.fill(0);
    for y in 0..SIDE {
        let (x0, x1) = photo::span(y);
        for x in x0..x1 {
            let (r, g, b) = rgb_of(get(x, y));
            let five = |v: u8| {
                let v = u32::from(v) >> 3;
                v << 3 | v >> 2
            };
            let (dx, dy) = (2 * x as i32 - (s - 1), 2 * y as i32 - (s - 1));
            let alpha: u32 = if dx * dx + dy * dy > edge { 0x90 } else { 0xFF };
            px[y * SIDE + x] = alpha << 24 | five(r) << 16 | five(g) << 8 | five(b);
        }
    }
}

/// A where badge on a thumbnail.
fn badge(f: &mut Frame, cx: &Ctx, x: u16, y: u16, card: bool) {
    let word: &[u8] = if card { b"CARD" } else { b"PC" };
    let w = cx.fonts.label.width(word) + 10;
    f.push(Cmd::Tint {
        r: Rect::new(x, y, w, 18),
        color: kit::alpha(0xFF00_0000, 0x90),
    });
    kit::text(f, x + 5, y + 14, cx.fonts.label, 0xFFE8_ECF0, word);
}

impl Contacts {
    /// The chooser of person `i`'s picture: the card asked for its
    /// pictures first (no dock needed), then the PC.
    pub(crate) fn open_photo(&mut self, i: u16) {
        self.go(View::Photo(i));
        self.pick.open();
        self.photo_note = b"Looking on the card and your PC...";
        self.ask_card_pics();
    }

    /// Cell `k`'s picture: where it is, its number there, its name.
    #[must_use]
    pub fn pick_cell(&self, k: usize) -> Option<(Src, u8, Text<28>)> {
        let (n, name) = *self.pick.listed[..self.pick.n].get(k)?;
        let src = if k < self.pick.n_card {
            Src::Card
        } else {
            Src::Pc
        };
        Some((src, n, name))
    }

    /// The cell holding picture `n` of `src`.
    fn cell_of(&self, src: Src, n: u8) -> Option<usize> {
        let (from, to) = match src {
            Src::Card => (0, self.pick.n_card),
            Src::Pc => (self.pick.n_card, self.pick.n),
        };
        (from..to).find(|&k| self.pick.listed[k].0 == n)
    }

    /// The next cell of `src` to read: the one tapped, else the first
    /// waiting of those shown, then of those about to be. None while the
    /// grid flies: its frames are the glide's.
    fn next_cell(&self, src: Src) -> Option<usize> {
        let waiting = |k: &usize| {
            self.pick.thumbs[*k] == Thumb::Waiting && (*k < self.pick.n_card) == (src == Src::Card)
        };
        if self.pick.scroll.moving() {
            return None;
        }
        self.pick
            .wanted
            .map(usize::from)
            .filter(|k| waiting(k))
            .or_else(|| self.pick.near().find(|k| waiting(k)))
    }

    /// Every 96 px face kept for drawing given back (the chooser takes
    /// both 96 px slots: the header's disc and the card's decoder).
    pub(crate) fn drop_big_faces(&mut self, cx: &Ctx) {
        for face in &mut self.faces {
            if face.1 == 96
                && let (Some(pic), Some(pics)) = (face.2.take(), cx.pics)
            {
                pics.free(pic);
                *face = (0, 0, None);
            }
        }
    }

    /// The header's disc picture made anew (a picture once drawn is final):
    /// in the initials disc's slot.
    fn head_slot(&mut self, cx: &Ctx) -> Option<rp_app::Pic> {
        let pics = cx.pics?;
        if let Some(old) = self.pick.head.take() {
            pics.free(old);
        }
        if let Some(big) = self.big.take() {
            pics.free(big);
        }
        if let Some(p) = pics.alloc(SIDE as u16, SIDE as u16) {
            return Some(p);
        }
        self.drop_big_faces(cx);
        pics.alloc(SIDE as u16, SIDE as u16)
    }

    /// The initials disc back in its slot (the header's picture given up).
    fn head_back(&mut self, cx: &Ctx) {
        let Some(pics) = cx.pics else { return };
        if let Some(old) = self.pick.head.take() {
            pics.free(old);
        }
        self.pick.shows = Head::Initials;
        if self.big.is_none() && self.painted.is_some() {
            self.big = kit::disc(pics, 96, kit::person_disc(cx, tint::CONTACTS), None);
        }
    }

    /// The chooser's pictures given back (drawn outside it): the
    /// thumbnails, the header's disc; the initials disc made again.
    pub(crate) fn pick_release(&mut self, cx: &Ctx) {
        if self.pick.head.is_none() && self.pick.held.iter().all(|h| h.1.is_none()) {
            return;
        }
        for h in &mut self.pick.held {
            if let (Some(p), Some(pics)) = (h.1.take(), cx.pics) {
                pics.free(p);
            }
            h.0 = NONE;
        }
        self.head_back(cx);
    }

    /// Before the chooser draws: the header's disc painted, the card's next
    /// thumbnail started.
    pub(crate) fn pick_ready(&mut self, cx: &Ctx, i: u16) {
        if self.pick.repaint {
            self.pick.repaint = false;
            self.pick.tried = None;
            self.paint_kept(cx, i);
        }
        self.pick_pump();
    }

    /// The header's disc as the person's picture kept now (or their
    /// initials).
    fn paint_kept(&mut self, cx: &Ctx, i: u16) {
        let id = self.people[..self.n_people]
            .get(usize::from(i))
            .filter(|p| p.photo)
            .map(|p| p.id);
        let Some(id) = id else {
            self.head_back(cx);
            return;
        };
        let Some(pic) = self.head_slot(cx) else {
            self.head_back(cx);
            return;
        };
        let drawn = (|| {
            let pics = cx.pics?;
            let guard = cx.pim?.try_borrow().ok()?;
            let store = guard.as_ref()?;
            let (ids, n) = Self::photo_pages(store, id);
            let mut pages: [&[u8]; super::PHOTO_PAGES] = [&[]; super::PHOTO_PAGES];
            for (page, &id) in pages.iter_mut().zip(&ids[..n]) {
                *page = store.get(id)?.text(tag::INK);
            }
            let mut ok = false;
            pics.write(pic, |px| ok = photo::decode(&pages[..n], SIDE, px));
            Some(ok)
        })();
        self.pick.head = Some(pic);
        if drawn == Some(true) {
            self.pick.shows = Head::Kept;
        } else {
            self.head_back(cx);
        }
    }

    /// The card's next thumbnail started (one at a time, while nothing
    /// else asks the card).
    pub(crate) fn pick_pump(&mut self) {
        if !matches!(self.view, View::Photo(_)) || !self.card_idle() {
            return;
        }
        let Some(k) = self.next_cell(Src::Card) else {
            return;
        };
        let Some((_, n, _)) = self.pick_cell(k) else {
            return;
        };
        self.pick.thumbs[k] = Thumb::Asked;
        self.ask_kept_thumb(n);
    }

    /// Card picture `n`'s thumbnail as the card keeps it, into its cell:
    /// whether `body` was one.
    pub(crate) fn card_thumb_kept(&mut self, cx: &Ctx, n: u8, body: &[u8]) -> bool {
        let words = body.as_chunks::<2>().0;
        if words.len() != SIDE * SIDE {
            return false;
        }
        if let (Some(k), Some(pics)) = (self.cell_of(Src::Card, n), cx.pics) {
            let at = |x: usize, y: usize| u16::from_le_bytes(words[y * SIDE + x]);
            let made = self.pick.make(pics, k, &at);
            self.landed(cx, k, made);
        }
        true
    }

    /// Cell `k`'s thumbnail from byte `at` as the card is to keep it: how
    /// many bytes (0: it is given up already, and none is kept).
    pub(crate) fn pick_body(&self, cx: &Ctx, k: usize, at: usize, out: &mut [u8]) -> usize {
        let (Some(pics), Some(pic)) = (cx.pics, self.pick.pic(k)) else {
            return 0;
        };
        pics.read(pic, |words| {
            let n = (ROW_WORDS * SIDE * 4).saturating_sub(at).min(out.len());
            for (i, o) in out[..n].iter_mut().enumerate() {
                *o = (words[(at + i) / 4] >> (8 * ((at + i) % 4))) as u8;
            }
            n
        })
        .unwrap_or(0)
    }

    /// Cell `k`'s thumbnail came (`made`: it is held): tried at once if it
    /// was tapped.
    fn landed(&mut self, cx: &Ctx, k: usize, made: bool) {
        self.pick.thumbs[k] = if made { Thumb::Shown } else { Thumb::Failed };
        if self.pick.wanted == Some(k as u8) {
            self.pick.wanted = None;
            if made {
                self.try_cell(cx, k);
            }
        }
    }

    /// Card picture `n`'s square decoded (in the decoder's slot `job`):
    /// into its cell, which one if it is held.
    pub(crate) fn card_thumb_done(&mut self, cx: &Ctx, n: u8, job: rp_app::Pic) -> Option<usize> {
        let (k, pics) = (self.cell_of(Src::Card, n)?, cx.pics?);
        // The decoder's sums read out of its slot (never drawn, so still
        // open: `write` is how its words are reached).
        let dec = self.dec.pixels();
        let mut made = false;
        pics.write(job, |acc| {
            let acc = &*acc;
            made = self.pick.make(pics, k, &|x, y| {
                let (r, g, b) = dec.rgb(acc, x, y);
                to565(r, g, b, x, y)
            });
        });
        self.landed(cx, k, made);
        made.then_some(k)
    }

    /// Card picture `n` couldn't be read.
    pub(crate) fn card_thumb_failed(&mut self, n: u8, why: &'static [u8]) {
        if let Some(k) = self.cell_of(Src::Card, n) {
            self.pick.thumbs[k] = Thumb::Failed;
            if self.pick.wanted == Some(k as u8) {
                self.pick.wanted = None;
                self.photo_note = why;
            }
        }
    }

    /// The card's list ("number|name" a line; none when it has none).
    pub(crate) fn card_listed(&mut self, body: &[u8]) {
        if self.pick.card_listed {
            return;
        }
        for (number, name) in listed(body) {
            if !self.pick.add(number, name) {
                break;
            }
        }
        self.pick.n_card = self.pick.n;
        self.pick.card_listed = true;
    }

    /// Cell `k` tried: its picture in the header's disc as it will show.
    fn try_cell(&mut self, cx: &Ctx, k: usize) {
        let (Some(pics), Some(pic), Some((_, _, name))) =
            (cx.pics, self.pick.pic(k), self.pick_cell(k))
        else {
            return;
        };
        let Some(head) = self.head_slot(cx) else {
            self.photo_note = b"No room to show the picture";
            return;
        };
        let mut ok = false;
        pics.read(pic, |words| {
            ok = pics.write(head, |px| paint_disc(px, &|x, y| px_of(words, x, y)));
        });
        self.pick.head = Some(head);
        if ok {
            self.pick.tried = Some(k as u8);
            self.pick.tried_name = name;
            self.pick.shows = Head::Tried;
        } else {
            self.head_back(cx);
        }
    }

    /// The PC's network question for the chooser: its list (once the card's
    /// has come, so every cell's place is known), its next names once the
    /// rows wanted reach the end of those had, then each thumbnail not yet
    /// had, the one tapped first.
    pub(crate) fn pick_net_ask(&mut self) -> Option<rp_app::NetAsk> {
        if !self.pick.card_listed {
            return None;
        }
        if self.pick.list == List::Got
            && self.pick.more
            && (self.pick.rows().1 + AHEAD) * 4 >= self.pick.n
        {
            self.pick.list = List::Wanted;
        }
        let (what, n): (&'static [u8], u8) = match self.pick.list {
            List::Wanted => {
                let from = self.pc_from();
                self.pick.list = List::Asked;
                self.asked_for = Want::List(from);
                (b"PHOTOS", from)
            }
            List::Asked => return None,
            List::Got => {
                let k = self.next_cell(Src::Pc)?;
                let (_, n, _) = self.pick_cell(k)?;
                self.pick.thumbs[k] = Thumb::Asked;
                self.asked_for = Want::Photo(n);
                (b"PHOTO", n)
            }
        };
        let d = [b'0' + n / 100, b'0' + n / 10 % 10, b'0' + n % 10];
        let from = d.iter().position(|&c| c != b'0').unwrap_or(2);
        Some(rp_app::NetAsk {
            what,
            arg: Text::of(&d[from..]),
        })
    }

    /// The number the PC's next names start at.
    fn pc_from(&self) -> u8 {
        self.pick.listed[self.pick.n_card..self.pick.n]
            .last()
            .map_or(0, |t| t.0.saturating_add(1))
    }

    /// The PC's names from `from` ("number|name" a line).
    pub(crate) fn pick_list_answer(&mut self, ok: bool, body: &[u8], from: u8) {
        if !matches!(self.view, View::Photo(_))
            || self.pick.list != List::Asked
            || self.pc_from() != from
        {
            return;
        }
        if !ok {
            // No link: asked again once there is one (the shell holds
            // the question till then); a refusal is final.
            self.pick.list = if body == rp_app::NO_LINK {
                List::Wanted
            } else {
                self.pick.more = false;
                List::Got
            };
            self.photo_note = b"No connection (the dock carries it)";
            return;
        }
        self.set_pictures(body);
    }

    /// The PC's next names put on the grid's end (the previews call it
    /// too): thirteen came, so there may be more.
    pub fn set_pictures(&mut self, body: &[u8]) {
        let mut n = 0;
        self.pick.more = true;
        for (number, name) in listed(body) {
            if !self.pick.add(number, name) {
                self.pick.more = false;
                break;
            }
            n += 1;
        }
        self.pick.more &= n >= PC_PAGE;
        self.pick.list = List::Got;
        self.pick.card_listed = true;
        self.photo_note = if self.pick.n == 0 {
            b"No pictures on the card or in Pictures on your PC"
        } else {
            b"Choose a picture"
        };
    }

    /// The PC's thumbnail of its picture `n`: the 96 px square in RGB565,
    /// into its cell.
    pub(crate) fn pick_photo_answer(&mut self, ok: bool, body: &[u8], n: u8, cx: &Ctx) {
        let Some(k) = self.cell_of(Src::Pc, n) else {
            return;
        };
        if ok && body.len() == photo::RAW {
            let get = |x: usize, y: usize| {
                let at = (y * SIDE + x) * 2;
                u16::from(body[at]) | u16::from(body[at + 1]) << 8
            };
            let made = cx.pics.is_some_and(|pics| self.pick.make(pics, k, &get));
            self.landed(cx, k, made);
            return;
        }
        if !ok && body == rp_app::NO_LINK {
            self.pick.thumbs[k] = Thumb::Waiting;
            self.photo_note = b"No connection (the dock carries it)";
            return;
        }
        self.pick.thumbs[k] = Thumb::Failed;
        if self.pick.wanted == Some(k as u8) {
            self.pick.wanted = None;
            self.photo_note = b"The PC sent no picture";
        }
    }

    /// A tap on cell `k`: tried, or read first and tried as it comes.
    fn pick_tap(&mut self, cx: &Ctx, k: usize) {
        if self.pick_cell(k).is_none() {
            return;
        }
        match self.pick.thumbs[k] {
            Thumb::Shown => self.try_cell(cx, k),
            Thumb::Failed => self.photo_note = b"That picture can't be read (JPEG only)",
            Thumb::Waiting | Thumb::Asked => {
                self.pick.wanted = Some(k as u8);
                self.photo_note = b"Getting the picture...";
            }
        }
    }

    /// The picture tried kept as person `i`'s (in place of any before):
    /// packed from its thumbnail, nothing fetched again.
    fn pick_use(&mut self, cx: &Ctx, i: u16) {
        let Some(k) = self.pick.tried else {
            self.photo_note = b"Tap a picture first";
            return;
        };
        let (Some(pics), Some(pic), Some(p)) =
            (cx.pics, self.pick.pic(usize::from(k)), self.person(cx, i))
        else {
            return;
        };
        Self::photo_drop(cx, p.id);
        let kept = (|| {
            let mut guard = cx.pim.and_then(|c| c.try_borrow_mut().ok())?;
            let store = guard.as_mut()?;
            pics.read(pic, |words| {
                let get = |x: usize, y: usize| {
                    let (r, g, b) = rgb_of(px_of(words, x, y));
                    (i32::from(r), i32::from(g), i32::from(b))
                };
                photo::encode_with(&get, |page| {
                    store
                        .put(
                            Kind::Ink,
                            None,
                            &[(tag::PARENT, &p.id.to_le_bytes()), (tag::INK, page)],
                        )
                        .is_ok()
                })
            })
        })();
        self.seen = None;
        if kept == Some(true) {
            did::stored(did::w(7));
            did::stored(did::b(if usize::from(k) < self.pick.n_card {
                5
            } else {
                4
            }));
            self.go(View::Card(i));
        } else {
            // Never half a picture.
            Self::photo_drop(cx, p.id);
            self.photo_note = b"No room left to keep it";
        }
    }

    /// A tap in the chooser: a cell (inside the grid's window), REMOVE, USE
    /// PICTURE.
    pub(crate) fn pick_press(&mut self, cx: &Ctx, i: u16, x: u16, y: u16) -> bool {
        let hit = self.pick.keys[..self.pick.n_keys]
            .iter()
            .find(|(r, k)| r.contains_point(x, y) && (*k >= REMOVE || GRID.contains_point(x, y)))
            .map(|t| t.1);
        match hit {
            Some(REMOVE) => {
                if let Some(p) = self.person(cx, i) {
                    Self::photo_drop(cx, p.id);
                    self.seen = None;
                }
                self.go(View::Card(i));
            }
            Some(USE) => self.pick_use(cx, i),
            Some(k) => self.pick_tap(cx, usize::from(k)),
            None => return false,
        }
        true
    }

    /// The right soft key's word in the chooser.
    #[must_use]
    pub(crate) fn pick_soft(&self) -> &'static str {
        if self.pick.tried.is_some() { "Use" } else { "" }
    }

    /// The grid moved: drawn, and its frames kept coming while it flies.
    pub(crate) fn pick_moved(&self) -> rp_app::Reply {
        if self.pick.scroll.moving() {
            rp_app::Reply::Animate
        } else {
            rp_app::Reply::Redraw
        }
    }

    /// An arrow in the chooser: from cell to cell, the grid scrolled to
    /// keep the focus whole in its window, and from its last row on to the
    /// keys under it.
    pub(crate) fn pick_arrow(&mut self, k: Key) -> bool {
        let on = self.focus.rect().and_then(|r| {
            let at = self.pick.keys[..self.pick.n_keys]
                .iter()
                .find(|t| t.0 == r)?;
            (at.1 < REMOVE).then_some(usize::from(at.1))
        });
        let n = self.pick.n;
        let to = match (k, on) {
            (Key::Left, Some(g)) if g % 4 > 0 => Some(g - 1),
            (Key::Right, Some(g)) if g % 4 < 3 && g + 1 < n => Some(g + 1),
            (Key::Up, Some(g)) if g >= 4 => Some(g - 4),
            (Key::Down, Some(g)) if g / 4 < (n - 1) / 4 => Some((g + 4).min(n - 1)),
            (Key::Down, Some(_)) | (_, None) => {
                let mut focus = self.focus;
                let keys = &self.pick.keys[..self.pick.n_keys];
                let from = if on.is_some() { REMOVE } else { 0 };
                if !focus.step(k, keys.iter().filter(|t| t.1 >= from).map(|t| t.0)) {
                    return false;
                }
                self.focus = focus;
                keys.iter()
                    .find(|t| Some(t.0) == focus.rect() && t.1 < REMOVE)
                    .map(|t| usize::from(t.1))
            }
            _ => return false,
        };
        if let Some(g) = to {
            self.pick.scroll.show(
                (g / 4) as i32 * i32::from(STEP),
                i32::from(CELL),
                i32::from(GRID.h),
            );
            self.focus.set(self.pick.cell_at(g));
        }
        true
    }

    /// The right soft key: USE PICTURE.
    pub(crate) fn pick_soft_use(&mut self, cx: &Ctx, i: u16) {
        self.pick_use(cx, i);
    }

    /// Person `i`'s picture chosen (design A): the header with the disc
    /// as the picture tried would show, the grid that scrolls, and
    /// REMOVE and USE PICTURE under it.
    pub(crate) fn chooser(&mut self, f: &mut Frame, cx: &Ctx, i: u16) {
        self.pick.n_keys = 0;
        let Some(p) = self.person(cx, i) else {
            return;
        };
        self.pick_ready(cx, i);
        let mut nm = [0u8; 64];
        let nn = super::name(&p, &mut nm);
        kit::panel(f, cx, Rect::new(8, 40, 464, 120));
        match (self.pick.head, self.pick.shows) {
            (Some(pic), Head::Kept | Head::Tried) => f.push(Cmd::Pic {
                x: DISC.0,
                y: DISC.1 as i16,
                pic,
            }),
            _ => kit::avatar(
                f,
                cx,
                self.big,
                DISC.0,
                DISC.1,
                96,
                cx.fonts.title,
                &nm[..nn],
            ),
        }
        kit::text(f, 136, 70, cx.fonts.label, tint::CONTACTS, b"PICTURE");
        kit::fitted(f, 136, 102, cx.fonts.title, TEXT, &nm[..nn], 320);
        let line: &[u8] = if self.pick.tried.is_some() {
            self.pick.tried_name.get()
        } else {
            self.photo_note
        };
        kit::fitted(f, 136, 128, cx.fonts.ui, DIM, line, 320);
        kit::fitted(
            f,
            136,
            150,
            cx.fonts.label,
            DIM,
            b"TAP A PICTURE TO TRY IT, THEN USE",
            320,
        );
        let add = |this: &mut Self, r: Rect, kind: u8| {
            this.pick.keys[this.pick.n_keys] = (r, kind);
            this.pick.n_keys += 1;
        };
        // The grid (its end under the last row's cells).
        let rows = self.pick.n.div_ceil(4) as u16;
        self.pick
            .scroll
            .fit((rows * STEP).saturating_sub(STEP - CELL), GRID.h);
        let outer = self.pick.scroll.window(f, GRID);
        let (from, to) = self.pick.rows();
        for k in from * 4..to * 4 {
            let Some((src, _, name)) = self.pick_cell(k) else {
                break;
            };
            let r = self.pick.cell_at(k);
            let on = self.pick.tried == Some(k as u8);
            kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
            if let Some(pic) = self.pick.pic(k) {
                f.push(Cmd::Pic16 {
                    x: r.x + 6,
                    y: r.y as i16 + 6,
                    pic,
                });
            } else {
                // Drawn plainly, never left out: its name, and why
                // there is no picture yet.
                kit::fitted(f, r.x + 8, r.y + 40, cx.fonts.ui, TEXT, name.get(), 92);
                let why: &[u8] = if self.pick.thumbs[k] == Thumb::Failed {
                    b"CAN'T READ"
                } else {
                    b"LOADING"
                };
                kit::text(f, r.x + 8, r.y + 62, cx.fonts.label, DIM, why);
            }
            badge(f, cx, r.x + 8, r.y + 82, src == Src::Card);
            add(self, r, k as u8);
        }
        let mut scroll = self.pick.scroll;
        scroll.close(f, cx, GRID, outer);
        self.pick.scroll = scroll;
        // Where it stands: a light bar beside it, while there is more.
        if let Some(b) = self.pick.bar() {
            f.push(Cmd::Fill {
                r: b,
                color: BAR_INK,
            });
        }
        if self.people[usize::from(i)].photo {
            kit::gel(f, cx, REMOVE_KEY, b"REMOVE", false);
            add(self, REMOVE_KEY, REMOVE);
        }
        kit::gel(f, cx, USE_KEY, b"USE PICTURE", self.pick.tried.is_some());
        add(self, USE_KEY, USE);
    }
}

impl Contacts {
    /// The previews: the card's pictures listed as if the card said so
    /// (number|name a line).
    pub fn preview_cards(&mut self, body: &[u8]) {
        self.card_listed(body);
    }

    /// The previews: the grid scrolled to `px`.
    pub fn preview_scroll(&mut self, px: i32) {
        self.pick.scroll.scroll.set(px);
    }

    /// The previews: cell `k`'s thumbnail (the 96 px square in RGB565, as
    /// the relay sends it) as if it came, and tried when `try_it`.
    pub fn preview_thumb(&mut self, cx: &Ctx, k: usize, raw: &[u8], try_it: bool) {
        let View::Photo(i) = self.view else { return };
        self.pick_ready(cx, i);
        if raw.len() != photo::RAW || self.pick_cell(k).is_none() {
            return;
        }
        let get = |x: usize, y: usize| {
            let at = (y * SIDE + x) * 2;
            u16::from(raw[at]) | u16::from(raw[at + 1]) << 8
        };
        let made = cx.pics.is_some_and(|pics| self.pick.make(pics, k, &get));
        self.landed(cx, k, made);
        if made && try_it {
            self.try_cell(cx, k);
        }
    }
}
