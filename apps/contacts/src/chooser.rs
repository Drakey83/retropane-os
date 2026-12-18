//! A person's picture chosen from a grid of thumbnails, each tried in the
//! person's own disc before it is kept (R397, design A "grid", the owner's
//! pick 2026-11-24; run today-0014: "there needs to be a way for the user
//! to see what the picture looks like before you select it").
//!
//! Iterate, don't imitate (rule 0):
//! - **Windows Mobile 5**: Contacts' Picture opens the Pictures picker, a
//!   grid of My Pictures; a tap takes the picture at once, unseen in the
//!   contact. **iOS / Android**: a grid, then a separate move-and-scale
//!   screen with the round crop over it. **The build before this**: file
//!   names only, nothing seen before it was taken.
//! - Ours: twelve thumbnails a page, the card's and the PC's together
//!   (badged), and a tap **tries** the picture in the header's disc exactly
//!   as the card will show it (the kept format's disc and edge); USE keeps
//!   it. No crop screen, no second step, and **no second fetch**: a
//!   thumbnail *is* the picture kept (the 96 px square the store packs),
//!   so USE packs it from the grid with no wait. The card's come from the
//!   camera's own Exif thumbnail where there is one (rp_pim::jpeg: a 4 MB
//!   photo read as its first piece), the PC's as the relay's 96 px square.
//! - Memory: no new picture memory. The twelve thumbnails are one 16-bit
//!   atlas in the program's map slot (`kit::MAP_PIC`, free while the
//!   chooser is up: the map's lent picture is given back first), each
//!   drawn through a clip, renewed (`Pics::renew`) as each one lands so it
//!   fills in while shown without a second slot. The header's disc takes
//!   the card's 96 px initials disc's slot while it shows a picture; the
//!   card's decoder the other 96 px slot. Both are given back on leaving.

use rp_app::kit::{self, DIM, KeyState, TEXT, tint};
use rp_app::{Cmd, Ctx, Frame, Rect, Text};
use rp_pim::store::{Kind, tag};

use super::{Contacts, View, Want, photo};

/// Thumbnails a page.
pub const CELLS: usize = 12;
/// The thumbnails' side: the kept picture's.
const SIDE: usize = photo::SIDE;
/// The atlas's words a row (two pixels a word).
const ROW_WORDS: usize = kit::MAP_PIC.0 as usize / 2;
/// The keys past the cells: the next page, the picture taken away, the
/// picture tried kept.
pub(crate) const MORE: u8 = 100;
pub(crate) const REMOVE: u8 = 101;
pub(crate) const USE: u8 = 102;
/// The keys under the grid (as design A drew them).
pub(crate) const MORE_KEY: Rect = Rect::new(16, 518, 120, 40);
pub(crate) const REMOVE_KEY: Rect = Rect::new(152, 518, 160, 40);
pub(crate) const USE_KEY: Rect = Rect::new(328, 518, 136, 40);
/// The header's disc.
const DISC: (u16, u16) = (24, 52);

const _: () = assert!(4 * SIDE <= kit::MAP_PIC.0 as usize && 3 * SIDE <= kit::MAP_PIC.1 as usize);

/// Cell `k`'s key on the screen: four across, three down.
#[must_use]
pub const fn cell_rect(k: usize) -> Rect {
    Rect::new(
        16 + (k % 4) as u16 * 114,
        172 + (k / 4) as u16 * 114,
        108,
        108,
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
    /// In the atlas.
    Shown,
    /// Not a picture this can read; its name shows instead.
    Failed,
}

/// The PC's list for the page.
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
    /// The page shown (twelve pictures a page, the card's first).
    pub(crate) page: u8,
    /// The card's list has come (or the card said none).
    pub(crate) card_listed: bool,
    /// The PC's pictures on the page: their numbers and names; one more
    /// was listed (more follow).
    pub(crate) pc: [(u8, Text<28>); CELLS],
    pub(crate) n_pc: usize,
    pub(crate) list: List,
    pub(crate) more: bool,
    /// Each cell's thumbnail.
    pub(crate) thumbs: [Thumb; CELLS],
    /// A cell tapped before its thumbnail came: read first, tried as it
    /// comes.
    pub(crate) wanted: Option<u8>,
    /// The picture tried (where, its number) and its name.
    pub(crate) tried: Option<(Src, u8)>,
    pub(crate) tried_name: Text<28>,
    /// The atlas (the map slot) and the header's disc picture.
    pub(crate) atlas: Option<rp_app::Pic>,
    pub(crate) head: Option<rp_app::Pic>,
    pub(crate) shows: Head,
    /// Whether the header needs its disc painted again (opened, a page
    /// turned).
    pub(crate) repaint: bool,
    /// The keys on the screen and what each does (a cell's number, or
    /// [`MORE`], [`REMOVE`], [`USE`]).
    pub(crate) keys: [(Rect, u8); CELLS + 3],
    pub(crate) n_keys: usize,
}

impl Chooser {
    /// Closed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            page: 0,
            card_listed: false,
            pc: [(0, Text::EMPTY); CELLS],
            n_pc: 0,
            list: List::Wanted,
            more: false,
            thumbs: [Thumb::Waiting; CELLS],
            wanted: None,
            tried: None,
            tried_name: Text::EMPTY,
            atlas: None,
            head: None,
            shows: Head::Initials,
            repaint: true,
            keys: [(Rect::new(0, 0, 0, 0), 0); CELLS + 3],
            n_keys: 0,
        }
    }

    /// A page from its start: nothing listed from the PC, no thumbnail,
    /// nothing tried (the pictures it held are the atlas's no longer).
    fn turn(&mut self, page: u8) {
        self.page = page;
        self.pc = [(0, Text::EMPTY); CELLS];
        self.n_pc = 0;
        self.list = List::Wanted;
        self.more = false;
        self.thumbs = [Thumb::Waiting; CELLS];
        self.wanted = None;
        self.tried = None;
        self.tried_name = Text::EMPTY;
        self.repaint = true;
    }
}

impl Default for Chooser {
    fn default() -> Self {
        Self::new()
    }
}

/// RGB565 with a 2 x 2 ordered dither (the screen's own depth): what the
/// atlas keeps of a decoded pixel.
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

/// Pixel x, y of cell `k` in the atlas's words.
fn atlas_px(words: &[u32], k: usize, x: usize, y: usize) -> u16 {
    let (ox, oy) = ((k % 4) * SIDE, (k / 4) * SIDE);
    let at = (oy + y) * ROW_WORDS + (ox + x) / 2;
    let w = words.get(at).copied().unwrap_or(0);
    (w >> (16 * ((ox + x) & 1))) as u16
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
    pub(crate) fn open_photo(&mut self, i: u8) {
        self.go(View::Photo(i));
        let (atlas, head) = (self.pick.atlas, self.pick.head);
        self.pick = Chooser::new();
        // Pictures held from before stay held (given back at the next
        // draw outside the chooser, or painted again here).
        self.pick.atlas = atlas;
        self.pick.head = head;
        self.photo_note = b"Looking on the card and your PC...";
        self.ask_card_pics();
    }

    /// The card's pictures counted on the pages (none until listed).
    fn n_card(&self) -> usize {
        if self.pick.card_listed {
            self.io.n_card_pics
        } else {
            0
        }
    }

    /// The page's first PC picture's number, and the cell it is in.
    pub(crate) fn pc_start(&self) -> (u8, usize) {
        let nc = self.n_card();
        let first = usize::from(self.pick.page) * CELLS;
        (
            first.saturating_sub(nc).min(255) as u8,
            nc.saturating_sub(first).min(CELLS),
        )
    }

    /// Cell `k`'s picture: where it is, its number there, its name.
    #[must_use]
    pub fn pick_cell(&self, k: usize) -> Option<(Src, u8, Text<28>)> {
        if k >= CELLS {
            return None;
        }
        let g = usize::from(self.pick.page) * CELLS + k;
        if g < self.n_card() {
            let (n, name) = self.io.card_pics[g];
            return Some((Src::Card, n, name));
        }
        let j = k.checked_sub(self.pc_start().1)?;
        (j < self.pick.n_pc).then(|| (Src::Pc, self.pick.pc[j].0, self.pick.pc[j].1))
    }

    /// The cell on the page holding picture `n` of `src`.
    fn cell_of(&self, src: Src, n: u8) -> Option<usize> {
        (0..CELLS).find(|&k| matches!(self.pick_cell(k), Some((s, m, _)) if s == src && m == n))
    }

    /// The next cell of `src` to read: the one tapped, else the first
    /// waiting.
    fn next_cell(&self, src: Src) -> Option<usize> {
        let waiting = |k: usize| {
            self.pick.thumbs[k] == Thumb::Waiting
                && matches!(self.pick_cell(k), Some((s, ..)) if s == src)
        };
        self.pick
            .wanted
            .map(usize::from)
            .filter(|&k| waiting(k))
            .or_else(|| (0..CELLS).find(|&k| waiting(k)))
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
        if self.big.is_none() && self.painted {
            self.big = kit::disc(pics, 96, tint::CONTACTS, None);
        }
    }

    /// The chooser's pictures given back (drawn outside it): the atlas, the
    /// header's disc; the initials disc made again.
    pub(crate) fn pick_release(&mut self, cx: &Ctx) {
        if self.pick.atlas.is_none() && self.pick.head.is_none() {
            return;
        }
        if let (Some(a), Some(pics)) = (self.pick.atlas.take(), cx.pics) {
            pics.free(a);
        }
        self.head_back(cx);
    }

    /// Before the chooser draws: its atlas had (the map's lent picture
    /// given back first), the header's disc painted, the card's next
    /// thumbnail started.
    pub(crate) fn pick_ready(&mut self, cx: &Ctx, i: u8) {
        let Some(pics) = cx.pics else { return };
        if self.pick.atlas.is_none() {
            if let Some(page) = self.map.as_mut()
                && let Some((m, _)) = page.pic.take()
            {
                // The shell makes it again when the map is next asked.
                pics.free(m);
                page.status = super::map::Status::Drawing;
            }
            let (w, h) = kit::MAP_PIC;
            self.pick.atlas = pics.alloc(w / 2, h);
            self.pick.thumbs = self.pick.thumbs.map(|t| match t {
                Thumb::Shown => Thumb::Waiting,
                t => t,
            });
        }
        if self.pick.repaint {
            self.pick.repaint = false;
            self.pick.tried = None;
            self.paint_kept(cx, i);
        }
        self.pick_pump(cx);
    }

    /// The header's disc as the person's picture kept now (or their
    /// initials).
    fn paint_kept(&mut self, cx: &Ctx, i: u8) {
        let id = self
            .people
            .get(usize::from(i))
            .copied()
            .flatten()
            .map(|p| p.id);
        let (Some(id), true) = (id, self.has_photo.get(usize::from(i)) == Some(&true)) else {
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
    pub(crate) fn pick_pump(&mut self, cx: &Ctx) {
        if !matches!(self.view, View::Photo(_)) || !self.card_idle() {
            return;
        }
        let Some(k) = self.next_cell(Src::Card) else {
            return;
        };
        let Some((_, n, _)) = self.pick_cell(k) else {
            return;
        };
        self.pick.thumbs[k] = if self.start_card_thumb(cx, n) {
            Thumb::Asked
        } else {
            Thumb::Failed
        };
    }

    /// Cell `k`'s square written into the atlas (`get`: its pixel at x, y
    /// as RGB565): renewed first, so a thumbnail lands while the grid is
    /// shown. Whether it went in.
    fn atlas_put(&mut self, cx: &Ctx, k: usize, get: &dyn Fn(usize, usize) -> u16) -> bool {
        let (Some(pics), Some(old)) = (cx.pics, self.pick.atlas) else {
            return false;
        };
        let Some(atlas) = pics.renew(old) else {
            self.pick.atlas = None;
            return false;
        };
        self.pick.atlas = Some(atlas);
        let (ox, oy) = ((k % 4) * SIDE, (k / 4) * SIDE);
        pics.write(atlas, |words| {
            for y in 0..SIDE {
                for x in 0..SIDE {
                    let at = (oy + y) * ROW_WORDS + (ox + x) / 2;
                    let shift = 16 * ((ox + x) & 1);
                    if let Some(w) = words.get_mut(at) {
                        *w = (*w & !(0xFFFF << shift)) | u32::from(get(x, y)) << shift;
                    }
                }
            }
        })
    }

    /// A thumbnail landed in cell `k`: tried at once if it was tapped.
    fn landed(&mut self, cx: &Ctx, k: usize) {
        self.pick.thumbs[k] = Thumb::Shown;
        if self.pick.wanted == Some(k as u8) {
            self.pick.wanted = None;
            self.try_cell(cx, k);
        }
    }

    /// Card picture `n`'s square decoded (in the decoder's slot `job`):
    /// into its cell, if it is still on the page.
    pub(crate) fn card_thumb_done(&mut self, cx: &Ctx, n: u8, job: rp_app::Pic) {
        let Some(k) = self.cell_of(Src::Card, n) else {
            return;
        };
        let (Some(pics), Some(old)) = (cx.pics, self.pick.atlas) else {
            self.pick.thumbs[k] = Thumb::Failed;
            return;
        };
        let Some(atlas) = pics.renew(old) else {
            self.pick.atlas = None;
            self.pick.thumbs[k] = Thumb::Failed;
            return;
        };
        self.pick.atlas = Some(atlas);
        // The decoder's sums read out of its slot (never drawn, so still
        // open: `write` is how its words are reached) into the atlas.
        let dec = self.dec.pixels();
        let (ox, oy) = ((k % 4) * SIDE, (k / 4) * SIDE);
        let mut ok = false;
        pics.write(job, |acc| {
            ok = pics.write(atlas, |words| {
                for y in 0..SIDE {
                    for x in 0..SIDE {
                        let (r, g, b) = dec.rgb(acc, x, y);
                        let at = (oy + y) * ROW_WORDS + (ox + x) / 2;
                        let shift = 16 * ((ox + x) & 1);
                        if let Some(w) = words.get_mut(at) {
                            *w = (*w & !(0xFFFF << shift))
                                | u32::from(to565(r, g, b, ox + x, oy + y)) << shift;
                        }
                    }
                }
            });
        });
        if ok {
            self.landed(cx, k);
        } else {
            self.pick.thumbs[k] = Thumb::Failed;
        }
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

    /// The card's list has come (`n_card_pics` set).
    pub(crate) fn card_listed(&mut self) {
        self.pick.card_listed = true;
    }

    /// Cell `k` tried: its picture in the header's disc as it will show.
    fn try_cell(&mut self, cx: &Ctx, k: usize) {
        let (Some(pics), Some(atlas), Some((src, n, name))) =
            (cx.pics, self.pick.atlas, self.pick_cell(k))
        else {
            return;
        };
        let Some(head) = self.head_slot(cx) else {
            self.photo_note = b"No room to show the picture";
            return;
        };
        let mut ok = false;
        pics.read(atlas, |words| {
            ok = pics.write(head, |px| paint_disc(px, &|x, y| atlas_px(words, k, x, y)));
        });
        self.pick.head = Some(head);
        if ok {
            self.pick.tried = Some((src, n));
            self.pick.tried_name = name;
            self.pick.shows = Head::Tried;
        } else {
            self.head_back(cx);
        }
    }

    /// The PC's network question for the chooser: its list for the page
    /// (once the card's has come, so the page's cells are known), then each
    /// thumbnail not yet had, the one tapped first.
    pub(crate) fn pick_net_ask(&mut self) -> Option<rp_app::NetAsk> {
        if !self.pick.card_listed {
            return None;
        }
        let (what, n): (&'static [u8], u8) = match self.pick.list {
            List::Wanted => {
                let (from, _) = self.pc_start();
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

    /// The PC's list for the page from `from` ("number|name" a line; one
    /// more than a page: more follow).
    pub(crate) fn pick_list_answer(&mut self, ok: bool, body: &[u8], from: u8) {
        if !matches!(self.view, View::Photo(_)) || self.pc_start().0 != from {
            return;
        }
        if !ok {
            // No link: asked again once there is one (the shell holds
            // the question till then); a refusal is final.
            self.pick.list = if body == rp_app::NO_LINK {
                List::Wanted
            } else {
                List::Got
            };
            self.photo_note = b"No connection (the dock carries it)";
            return;
        }
        self.set_pictures_from(body, from);
    }

    /// The chooser's page of the PC's pictures from its answer (`from`:
    /// the number its list starts at; the previews call it too).
    pub fn set_pictures_from(&mut self, body: &[u8], from: u8) {
        let room = CELLS - self.pc_start().1;
        let mut n = 0;
        self.pick.more = false;
        for line in body.split(|&c| c == b'\n') {
            let Some(bar) = line.iter().position(|&c| c == b'|') else {
                continue;
            };
            let number = line[..bar].iter().try_fold(0u8, |v, &c| {
                c.is_ascii_digit()
                    .then(|| v.checked_mul(10)?.checked_add(c - b'0'))
                    .flatten()
            });
            let Some(number) = number else { continue };
            if n == room {
                self.pick.more = true;
                break;
            }
            self.pick.pc[n] = (number, Text::of(&line[bar + 1..]));
            n += 1;
        }
        self.pick.n_pc = n;
        self.pick.list = List::Got;
        self.pick.card_listed = true;
        let any = (0..CELLS).any(|k| self.pick_cell(k).is_some());
        self.photo_note = match (any, from) {
            (false, 0) => b"No pictures on the card or in Pictures on your PC",
            (false, _) => b"No more pictures",
            _ => b"Choose a picture",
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
            if self.atlas_put(cx, k, &get) {
                self.landed(cx, k);
                return;
            }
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
    fn pick_use(&mut self, cx: &Ctx, i: u8) {
        let Some((src, n)) = self.pick.tried else {
            self.photo_note = b"Tap a picture first";
            return;
        };
        let (Some(pics), Some(atlas), Some(k), Some(p)) = (
            cx.pics,
            self.pick.atlas,
            self.cell_of(src, n),
            self.people.get(usize::from(i)).copied().flatten(),
        ) else {
            return;
        };
        Self::photo_drop(cx, p.id);
        let kept = (|| {
            let mut guard = cx.pim.and_then(|c| c.try_borrow_mut().ok())?;
            let store = guard.as_mut()?;
            pics.read(atlas, |words| {
                let get = |x: usize, y: usize| {
                    let (r, g, b) = rgb_of(atlas_px(words, k, x, y));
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
            self.go(View::Card(i));
        } else {
            // Never half a picture.
            Self::photo_drop(cx, p.id);
            self.photo_note = b"No room left to keep it";
        }
    }

    /// A tap in the chooser: a cell, MORE (the next page, or FIRST back
    /// from the last), REMOVE, USE PICTURE.
    pub(crate) fn pick_press(&mut self, cx: &Ctx, i: u8, x: u16, y: u16) -> bool {
        let hit = self.pick.keys[..self.pick.n_keys]
            .iter()
            .find(|(r, _)| r.contains_point(x, y))
            .map(|t| t.1);
        match hit {
            Some(MORE) => {
                let next = if self.pick.more {
                    self.pick.page.saturating_add(1)
                } else {
                    0
                };
                self.pick.turn(next);
                self.photo_note = b"Looking on the card and your PC...";
            }
            Some(REMOVE) => {
                if let Some(p) = self.people.get(usize::from(i)).copied().flatten() {
                    Self::photo_drop(cx, p.id);
                    self.seen = None;
                }
                self.go(View::Card(i));
            }
            Some(USE) => self.pick_use(cx, i),
            Some(k) if usize::from(k) < CELLS => self.pick_tap(cx, usize::from(k)),
            _ => return false,
        }
        true
    }

    /// The right soft key's word in the chooser.
    #[must_use]
    pub(crate) fn pick_soft(&self) -> &'static str {
        if self.pick.tried.is_some() {
            "Done"
        } else {
            ""
        }
    }

    /// The right soft key: USE PICTURE.
    pub(crate) fn pick_soft_use(&mut self, cx: &Ctx, i: u8) {
        self.pick_use(cx, i);
    }

    /// Person `i`'s picture chosen (design A): the header with the disc
    /// as the picture tried would show, the grid of twelve, and MORE,
    /// REMOVE and USE PICTURE under it.
    pub(crate) fn chooser(&mut self, f: &mut Frame, cx: &Ctx, i: u8) {
        self.pick.n_keys = 0;
        let Some(p) = self.people.get(usize::from(i)).copied().flatten() else {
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
            _ => kit::avatar(f, self.big, DISC.0, DISC.1, 96, cx.fonts.title, &nm[..nn]),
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
        for k in 0..CELLS {
            let Some((src, n, name)) = self.pick_cell(k) else {
                continue;
            };
            let r = cell_rect(k);
            let on = self.pick.tried == Some((src, n));
            kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
            match (self.pick.thumbs[k], self.pick.atlas) {
                (Thumb::Shown, Some(atlas)) => {
                    let (x, y) = (r.x + 6, r.y + 6);
                    let (ox, oy) = ((k % 4) * SIDE, (k / 4) * SIDE);
                    f.clip(Some(Rect::new(x, y, SIDE as u16, SIDE as u16)));
                    f.push(Cmd::Pic16 {
                        x: x - ox as u16,
                        y: y as i16 - oy as i16,
                        pic: atlas,
                    });
                    f.clip(None);
                }
                (t, _) => {
                    // Drawn plainly, never left out: its name, and why
                    // there is no picture yet.
                    kit::fitted(f, r.x + 8, r.y + 40, cx.fonts.ui, TEXT, name.get(), 92);
                    let why: &[u8] = if t == Thumb::Failed {
                        b"CAN'T READ"
                    } else {
                        b"LOADING"
                    };
                    kit::text(f, r.x + 8, r.y + 62, cx.fonts.label, DIM, why);
                }
            }
            badge(f, cx, r.x + 8, r.y + 82, src == Src::Card);
            add(self, r, k as u8);
        }
        if self.pick.more || self.pick.page > 0 {
            let word: &[u8] = if self.pick.more { b"MORE" } else { b"FIRST" };
            kit::gel(f, cx, MORE_KEY, word, false);
            add(self, MORE_KEY, MORE);
        }
        if self.has_photo[usize::from(i)] {
            kit::gel(f, cx, REMOVE_KEY, b"REMOVE", false);
            add(self, REMOVE_KEY, REMOVE);
        }
        kit::gel(f, cx, USE_KEY, b"USE PICTURE", self.pick.tried.is_some());
        add(self, USE_KEY, USE);
    }
}

impl Contacts {
    /// The previews: the card's pictures listed as if the card said so.
    pub fn preview_cards(&mut self, names: &[&[u8]]) {
        self.io.n_card_pics = 0;
        for (k, name) in names.iter().enumerate().take(self.io.card_pics.len()) {
            self.io.card_pics[k] = (k as u8, Text::of(name));
            self.io.n_card_pics += 1;
        }
        self.pick.card_listed = true;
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
        if self.atlas_put(cx, k, &get) {
            self.pick.thumbs[k] = Thumb::Shown;
            if try_it {
                self.try_cell(cx, k);
            }
        }
    }
}
