//! One page of the desktop as cells (R1146, docs/design/arrange-and-widgets.md
//! "Rule 0"): four across and six down, 120 x 94 px each, an icon one cell
//! and a widget whole cells, so whatever is put on a page is on the page.
//!
//! Iterate, don't imitate (rule 0): Android's launcher solves a drop by
//! searching every push of every neighbor, after waiting 650 ms for a
//! finger that hides what it covers; the iPhone only ever flows a list, so
//! nothing stays where it was put. Ours tries what a hand would do, in
//! order, and stops at the first that fits: icons shift along one place (C9
//! A, the pick); what a widget lands on slides to the place the widget
//! left; else each goes to the nearest free place; else the page is packed
//! again. Always worked out from the page as it was when the thing was
//! lifted, so carrying it back undoes everything it moved.

/// Cells across a page.
pub const COLS: u8 = 4;
/// Cells down a page.
pub const ROWS: u8 = 6;
/// A cell, in pixels.
pub const CW: u16 = 120;
pub const CH: u16 = 94;
/// Cells on a page, so the most things on one.
pub const CELLS: usize = COLS as usize * ROWS as usize;

/// How many cells a thing takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Size {
    /// 1 x 1: an icon, a small tile.
    One = 0,
    /// 4 x 1.
    Strip = 1,
    /// 2 x 2.
    Small = 2,
    /// 4 x 2.
    Wide = 3,
    /// 4 x 4.
    Large = 4,
}

impl Size {
    /// Cells across and down.
    #[must_use]
    pub const fn cells(self) -> (u8, u8) {
        match self {
            Self::One => (1, 1),
            Self::Strip => (4, 1),
            Self::Small => (2, 2),
            Self::Wide => (4, 2),
            Self::Large => (4, 4),
        }
    }

    /// The size kept as `n`.
    #[must_use]
    pub const fn of(n: u8) -> Option<Self> {
        Some(match n {
            0 => Self::One,
            1 => Self::Strip,
            2 => Self::Small,
            3 => Self::Wide,
            4 => Self::Large,
            _ => return None,
        })
    }

    /// The nearest cell to column `c`, row `r` (either may be off the
    /// page) where the whole of it is on the page.
    #[must_use]
    pub fn near(self, c: i32, r: i32) -> u8 {
        let (w, h) = self.cells();
        let c = c.clamp(0, i32::from(COLS - w)) as u8;
        let r = r.clamp(0, i32::from(ROWS - h)) as u8;
        r * COLS + c
    }

    /// Its cells as bits with its top left at `at`; `None` off the page.
    fn mask(self, at: u8) -> Option<u32> {
        let (w, h) = self.cells();
        let (c, r) = (at % COLS, at / COLS);
        if c + w > COLS || r + h > ROWS {
            return None;
        }
        let row = (1u32 << w) - 1;
        Some((0..h).fold(0, |m, k| m | row << (at + k * COLS)))
    }
}

/// An icon or a widget on a page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tile {
    /// What it is ([`WIDGET`] set: a widget's kind, else an item).
    pub id: u8,
    /// Its top left cell.
    pub at: u8,
    /// The cells it takes.
    pub size: Size,
    /// A widget's options.
    pub opt: u8,
    /// An icon let go off the grid (Windows' desktop with Align to grid
    /// off): its left and top on the page, in pixels, both even. It takes
    /// no cell then, moves for nothing and may lie over another; [`at`]
    /// is the cell nearest it. Kept by twos of pixels ([`free`]).
    ///
    /// [`at`]: Self::at
    /// [`free`]: Self::free
    pub(super) off: [u8; 2],
}

/// The bit of [`Tile::id`] that says widget.
pub const WIDGET: u8 = 0x40;

/// The bit of [`Tile::id`] that says a game or a program of the cards'.
pub const OWN: u8 = 0x80;

impl Tile {
    const NONE: Self = Self {
        id: 0,
        at: 0,
        size: Size::One,
        opt: 0,
        off: Self::ON,
    };
    /// On the grid. A place's second is one more than its twos of pixels, so
    /// this is no place, and an empty page is all zeros: no copy of one is
    /// kept in the program (1.7 KB).
    const ON: [u8; 2] = [0; 2];

    /// Item `id`'s icon.
    #[must_use]
    pub const fn icon(id: u8) -> Self {
        Self { id, ..Self::NONE }
    }

    /// Whether it is a widget.
    #[must_use]
    pub const fn widget(&self) -> bool {
        self.id & WIDGET != 0
    }

    /// Its place off the grid, if it is.
    #[must_use]
    pub fn free(&self) -> Option<(u16, u16)> {
        let [x, y] = self.off;
        (y != 0).then(|| (u16::from(x) * 2, (u16::from(y) - 1) * 2))
    }

    /// Put off the grid with its left and top at `x`, `y`, or as near as
    /// keeps all of it on the page.
    pub fn let_go(&mut self, x: u16, y: u16) {
        let x = x.min(CW * (COLS as u16 - 1)) & !1;
        let y = y.min(CH * (ROWS as u16 - 1)) & !1;
        self.off = [(x / 2) as u8, (y / 2) as u8 + 1];
        self.at = ((y + CH / 2) / CH) as u8 * COLS + ((x + CW / 2) / CW) as u8;
    }

    /// The cells it takes on the grid.
    fn mask(&self) -> u32 {
        match self.free() {
            Some(_) => 0,
            None => self.size.mask(self.at).unwrap_or(0),
        }
    }

    /// The cells it covers any of.
    fn covers(&self) -> u32 {
        let Some((x, y)) = self.free() else {
            return self.mask();
        };
        let (c, r) = ((x / CW) as u8, (y / CH) as u8);
        let (c2, r2) = (x.div_ceil(CW) as u8, y.div_ceil(CH) as u8);
        [(c, r), (c2, r), (c, r2), (c2, r2)]
            .iter()
            .fold(0, |m, &(c, r)| {
                m | Size::One.mask(r * COLS + c).unwrap_or(0)
            })
    }
}

/// One page: its things, each keeping its number while others move.
#[derive(Clone, Copy, Debug)]
pub struct Desk {
    n: u8,
    t: [Tile; CELLS],
}

impl PartialEq for Desk {
    fn eq(&self, o: &Self) -> bool {
        self.tiles() == o.tiles()
    }
}

impl Desk {
    /// Nothing on it.
    pub const EMPTY: Self = Self {
        n: 0,
        t: [Tile::NONE; CELLS],
    };

    /// What is on it.
    #[must_use]
    pub fn tiles(&self) -> &[Tile] {
        &self.t[..usize::from(self.n)]
    }

    /// Thing `k`.
    #[must_use]
    pub fn get(&self, k: u8) -> Option<&Tile> {
        self.tiles().get(usize::from(k))
    }

    /// The things in reading order: `(row, column)` of their top left.
    pub fn in_order(&self) -> impl Iterator<Item = u8> + '_ {
        (0..CELLS as u8)
            .flat_map(move |c| (0..self.n).filter(move |&k| self.t[usize::from(k)].at == c))
    }

    /// The items whose icons are on it, in reading order.
    pub fn icons(&self) -> impl Iterator<Item = u8> + '_ {
        self.in_order()
            .map(|k| self.t[usize::from(k)])
            .filter(|t| !t.widget())
            .map(|t| t.id)
    }

    /// The first thing that is `id`.
    #[must_use]
    pub fn find(&self, id: u8) -> Option<u8> {
        self.tiles()
            .iter()
            .position(|t| t.id == id)
            .map(|k| k as u8)
    }

    /// The thing on cell `c`.
    #[must_use]
    pub fn on(&self, c: u8) -> Option<u8> {
        let bit = 1u32 << c;
        let k = self.tiles().iter().position(|t| t.mask() & bit != 0)?;
        Some(k as u8)
    }

    /// The cells taken.
    #[must_use]
    pub fn taken(&self) -> u32 {
        self.tiles().iter().fold(0, |m, t| m | t.mask())
    }

    /// Whether every icon off the grid has a cell to go to, so Align to
    /// grid never has one too many.
    fn holds(&self) -> bool {
        let free = self.tiles().iter().filter(|t| t.free().is_some()).count();
        self.taken().count_ones() as usize + free <= CELLS
    }

    /// Every icon off the grid put on the free cell nearest it (Align to
    /// grid).
    pub fn align(&mut self) {
        for j in 0..usize::from(self.n) {
            if self.t[j].free().is_some()
                && let Some(at) = Self::nearest(Size::One, self.t[j].at, self.taken())
            {
                (self.t[j].at, self.t[j].off) = (at, Tile::ON);
            }
        }
    }

    /// The free place for `size` nearest cell `to` (equally near: the
    /// first), with the cells of `taken` in use.
    fn nearest(size: Size, to: u8, taken: u32) -> Option<u8> {
        let far = |c: u8| {
            let (dc, dr) = (
                i32::from(c % COLS) - i32::from(to % COLS),
                i32::from(c / COLS) - i32::from(to / COLS),
            );
            dc * dc + dr * dr
        };
        (0..CELLS as u8)
            .filter(|&c| size.mask(c).is_some_and(|m| m & taken == 0))
            .min_by_key(|&c| far(c))
    }

    /// The first free place for `size`, in reading order.
    fn first(size: Size, taken: u32) -> Option<u8> {
        (0..CELLS as u8).find(|&c| size.mask(c).is_some_and(|m| m & taken == 0))
    }

    /// `t` put in the first free place it fits; its number, or `None` with
    /// no room (the page as it was).
    pub fn add(&mut self, mut t: Tile) -> Option<u8> {
        // (beside the icons off the grid while there is room beside them)
        let covered = self.tiles().iter().fold(0, |m, t| m | t.covers());
        t.at = Self::first(t.size, covered).or_else(|| Self::first(t.size, self.taken()))?;
        t.off = Tile::ON;
        if usize::from(self.n) == CELLS {
            return None;
        }
        let k = self.n;
        self.t[usize::from(k)] = t;
        self.n += 1;
        if !self.holds() {
            self.n -= 1;
            return None;
        }
        Some(k)
    }

    /// Thing `k`'s options changed to `opt`.
    pub fn set_opt(&mut self, k: u8, opt: u8) {
        if k < self.n {
            self.t[usize::from(k)].opt = opt;
        }
    }

    /// The icon of `from` made `to`'s, where it stands, if `to` isn't here.
    pub fn stand_in(&mut self, from: u8, to: u8) {
        if self.find(to).is_none()
            && let Some(k) = self.find(from)
        {
            self.t[usize::from(k)].id = to;
        }
    }

    /// Thing `k` taken off: those after it move down one number.
    pub fn remove(&mut self, k: u8) -> Option<Tile> {
        let t = *self.get(k)?;
        self.t
            .copy_within(usize::from(k) + 1..usize::from(self.n), usize::from(k));
        self.n -= 1;
        Some(t)
    }

    /// The page with thing `k` at cell `at` and the others out of its way,
    /// each keeping its number; `None` where there is no room for that.
    #[must_use]
    pub fn moved(&self, k: u8, at: u8) -> Option<Self> {
        let t = *self.get(k)?;
        let mut d = *self;
        d.t[usize::from(k)].at = at;
        let (dc, dr) = (
            i32::from(at % COLS) - i32::from(t.at % COLS),
            i32::from(at / COLS) - i32::from(t.at / COLS),
        );
        d.room(k, Some((t.at, dc, dr)))
    }

    /// The page with icon `k` let go where `t` is, off the grid: nothing
    /// else moves.
    #[must_use]
    pub fn let_go(&self, k: u8, t: Tile) -> Self {
        let mut d = *self;
        if k < d.n {
            d.t[usize::from(k)] = t;
        }
        d
    }

    /// The page with `t` from elsewhere at its cell, and its number there.
    #[must_use]
    pub fn entered(&self, t: Tile) -> Option<(Self, u8)> {
        if usize::from(self.n) == CELLS {
            return None;
        }
        let mut d = *self;
        let k = d.n;
        d.t[usize::from(k)] = t;
        d.n += 1;
        Some((d.room(k, None)?, k))
    }

    /// The page with thing `k` made `size`, at its place or the nearest
    /// that keeps it on the page.
    #[must_use]
    pub fn sized(&self, k: u8, size: Size) -> Option<Self> {
        let t = *self.get(k)?;
        let mut d = *self;
        d.t[usize::from(k)] = Tile {
            size,
            at: size.near(i32::from(t.at % COLS), i32::from(t.at / COLS)),
            ..t
        };
        d.room(k, None)
    }

    /// Everything thing `k` lies on moved off it. `from`: the cell it left
    /// on this page, and how far it went.
    fn room(self, k: u8, from: Option<(u8, i32, i32)>) -> Option<Self> {
        let n = usize::from(self.n);
        let me = self.t[usize::from(k)];
        if !self.holds() {
            return None;
        }
        if me.free().is_some() {
            return Some(self);
        }
        let mine = me.size.mask(me.at)?;
        let mut under = 0u32;
        let mut small = true;
        for (j, t) in self.tiles().iter().enumerate() {
            if j != usize::from(k) && t.mask() & mine != 0 {
                under |= 1 << j;
                small &= t.size == Size::One;
            }
        }
        if under == 0 {
            return Some(self);
        }
        if me.size == Size::One && small {
            return self.shifted(k, from.map(|f| f.0));
        }
        let hit = |j: usize| under & 1 << j != 0;
        let still = (0..n)
            .filter(|&j| !hit(j))
            .fold(0, |m, j| m | self.t[j].mask());
        if let Some((_, dc, dr)) = from
            && (dc == 0) != (dr == 0)
        {
            // Straight across or down: what it lands on goes to where it
            // came from, past its own length.
            let (w, h) = me.size.cells();
            let (sc, sr) = (-dc.signum() * i32::from(w), -dr.signum() * i32::from(h));
            let mut d = self;
            let mut taken = still;
            let fits = (0..n).filter(|&j| hit(j)).all(|j| {
                let t = &mut d.t[j];
                let c = i32::from(t.at % COLS) + sc;
                let r = i32::from(t.at / COLS) + sr;
                let to = t.size.near(c, r);
                let m = t.size.mask(to).unwrap_or(u32::MAX);
                let ok = i32::from(to % COLS) == c && i32::from(to / COLS) == r && m & taken == 0;
                t.at = to;
                taken |= m;
                ok
            });
            if fits {
                return Some(d);
            }
        }
        // The largest first, each to the nearest place free.
        let big = |t: &Tile| t.mask().count_ones();
        let settle = |mut d: Self, which: u32, mut taken: u32, near: bool| {
            let mut left = which;
            while left != 0 {
                let j = (0..n)
                    .filter(|&j| left & 1 << j != 0)
                    .max_by_key(|&j| (big(&self.t[j]), u8::MAX - self.t[j].at))?;
                let t = &mut d.t[j];
                t.at = if near {
                    Self::nearest(t.size, t.at, taken)?
                } else {
                    Self::first(t.size, taken)?
                };
                taken |= t.mask();
                left &= !(1 << j);
            }
            Some(d)
        };
        settle(self, under, still, true).or_else(|| {
            let on = |&j: &usize| j != usize::from(k) && self.t[j].free().is_none();
            let all = (0..n).filter(on).fold(0, |m, j| m | 1 << j);
            settle(self, all, mine, false)
        })
    }

    /// Icon `k` on another icon's cell: the icons from there shift along
    /// one place toward where it came `from` (to the next free cell from
    /// another page), over any widget between.
    fn shifted(self, k: u8, from: Option<u8>) -> Option<Self> {
        let at = self.t[usize::from(k)].at;
        let run = |back: bool| -> Option<Self> {
            let mut d = self;
            let mut c = at;
            let mut hand =
                (0..self.n).find(|&j| j != k && self.t[usize::from(j)].mask() & 1 << at != 0)?;
            loop {
                c = if back { c.checked_sub(1)? } else { c + 1 };
                if usize::from(c) >= CELLS {
                    return None;
                }
                let on =
                    (0..self.n).find(|&j| j != k && self.t[usize::from(j)].mask() & 1 << c != 0);
                match on {
                    Some(j) if self.t[usize::from(j)].size != Size::One => {}
                    on => {
                        d.t[usize::from(hand)].at = c;
                        match on {
                            Some(j) => hand = j,
                            None => return Some(d),
                        }
                    }
                }
            }
        };
        let back = from.is_some_and(|f| f < at);
        run(back).or_else(|| run(!back))
    }

    /// The icons put in `order`, on the cells the widgets leave, first to
    /// last.
    pub fn sort(&mut self, order: impl Fn(u8, u8) -> core::cmp::Ordering) {
        let widgets = self
            .tiles()
            .iter()
            .filter(|t| t.widget())
            .fold(0, |m, t| m | t.mask());
        let mut done = 0u32;
        for c in (0..CELLS as u8).filter(|&c| widgets & 1 << c == 0) {
            let next = (0..usize::from(self.n))
                .filter(|&j| done & 1 << j == 0 && !self.t[j].widget())
                .min_by(|&a, &b| order(self.t[a].id, self.t[b].id));
            let Some(j) = next else { return };
            (self.t[j].at, self.t[j].off) = (c, Tile::ON);
            done |= 1 << j;
        }
    }

    // ---- kept ----

    /// The most bytes a page is kept in.
    pub const KEPT: usize = 1 + 4 * CELLS;
    /// The size's place in a kept icon that is off the grid.
    const OFF: u8 = 5;

    /// The page as kept, into `out`: how many things, then an icon's item
    /// and cell (one off the grid: its place by twos of pixels too), or a
    /// widget's kind, cell and size, and options. Its bytes. `free` not:
    /// each at the cell nearest its place; `own` not: without the cards'.
    pub fn write(&self, out: &mut [u8; Self::KEPT], free: bool, own: bool) -> usize {
        let mut d = *self;
        if !own {
            while let Some(k) = d.tiles().iter().position(|t| t.id & OWN != 0) {
                d.remove(k as u8);
            }
        }
        if !free {
            d.align();
        }
        out[0] = d.n;
        let mut k = 1;
        for t in d.tiles() {
            out[k] = t.id;
            out[k + 1] = t.at | (t.size as u8) << 5;
            k += 2;
            if let Some((x, y)) = t.free() {
                out[k - 1] = t.at | Self::OFF << 5;
                out[k..k + 2].copy_from_slice(&[(x / 2) as u8, (y / 2) as u8]);
                k += 2;
            }
            if t.widget() {
                out[k] = t.opt;
                k += 1;
            }
        }
        k
    }

    /// A page as [`Self::write`] kept it, and the bytes after it; `None`
    /// unless every thing is one `known` says there is, whole on the page
    /// and on no other. A widget it doesn't know (one a newer system put
    /// there) is left out and the rest kept: the pages aren't lost for it.
    pub fn read(b: &[u8], known: impl Fn(u8, Size) -> bool) -> Option<(Self, &[u8])> {
        let (&n, mut b) = b.split_first()?;
        if usize::from(n) > CELLS {
            return None;
        }
        let mut d = Self::EMPTY;
        let mut taken = 0;
        for _ in 0..n {
            let (&[id, at], rest) = b.split_first_chunk::<2>()?;
            b = rest;
            let off = at >> 5 == Self::OFF;
            let mut t = Tile {
                id,
                at: at & 31,
                size: if off { Size::One } else { Size::of(at >> 5)? },
                ..Tile::NONE
            };
            if off {
                let (&[x, y], rest) = b.split_first_chunk::<2>()?;
                b = rest;
                if t.widget() {
                    return None;
                }
                t.let_go(u16::from(x) * 2, u16::from(y) * 2);
            }
            if t.widget() {
                let (&opt, rest) = b.split_first()?;
                (t.opt, b) = (opt, rest);
            }
            t.size.mask(t.at)?;
            let m = t.mask();
            let twice = !t.widget() && d.find(id).is_some();
            if m & taken != 0 || twice {
                return None;
            }
            taken |= m;
            if !known(id, t.size) {
                if t.widget() {
                    continue;
                }
                return None;
            }
            d.t[usize::from(d.n)] = t;
            d.n += 1;
        }
        d.holds().then_some((d, b))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn page(all: &[(u8, Size)]) -> Desk {
        let mut d = Desk::EMPTY;
        for &(id, size) in all {
            d.add(Tile {
                id,
                size,
                ..Tile::NONE
            })
            .unwrap();
        }
        d
    }

    const W: u8 = WIDGET;

    /// Nothing over another, nothing off the page.
    fn whole(d: &Desk) {
        let mut taken = 0;
        for t in d.tiles() {
            let m = t.size.mask(t.at).expect("on the page");
            assert_eq!(m & taken, 0, "{:?}", d.tiles());
            taken |= m;
        }
    }

    fn icons(d: &Desk) -> Vec<u8> {
        d.icons().collect()
    }

    #[test]
    fn an_icon_shifts_the_others_along() {
        let d = page(&[
            (0, Size::One),
            (1, Size::One),
            (2, Size::One),
            (3, Size::One),
        ]);
        let e = d.moved(0, 2).unwrap();
        whole(&e);
        assert_eq!(icons(&e), [1, 2, 0, 3]);
        assert_eq!(icons(&e.moved(0, 0).unwrap()), [0, 1, 2, 3]);
        // Over a widget between, and to an empty cell nothing else moves.
        let mut d = page(&[(0, Size::One), (W, Size::Strip), (1, Size::One)]);
        assert_eq!(d.tiles()[1].at, 4);
        d = d.moved(2, 8).unwrap();
        let e = d.moved(0, 8).unwrap();
        whole(&e);
        assert_eq!((e.t[0].at, e.t[2].at, e.t[1].at), (8, 3, 4));
        let e = d.moved(0, 20).unwrap();
        assert_eq!((e.t[0].at, e.t[2].at), (20, 8));
    }

    #[test]
    fn a_widget_changes_places_with_what_it_lands_on() {
        // The animation the user liked: the clock carried over the
        // calendar, which goes to where the clock was.
        let d = page(&[(W, Size::Small), (W + 1, Size::Small), (W + 2, Size::Wide)]);
        let e = d.moved(0, 2).unwrap();
        assert_eq!((e.t[0].at, e.t[1].at, e.t[2].at), (2, 0, 8));
        // Down over two rows of icons: they come up in their order.
        let mut d = page(&[(W, Size::Wide)]);
        for id in 0..8 {
            d.add(Tile::icon(id)).unwrap();
        }
        let e = d.moved(0, 8).unwrap();
        whole(&e);
        assert_eq!(icons(&e), [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(e.t[0].at, 8);
        // Half way: only the row it lands on comes up.
        let e = d.moved(0, 4).unwrap();
        whole(&e);
        assert_eq!(e.on(0), Some(1));
        assert_eq!(e.on(12), Some(5));
    }

    #[test]
    fn a_full_page_refuses_and_keeps_what_it_has() {
        let mut d = Desk::EMPTY;
        for id in 0..CELLS as u8 {
            d.add(Tile::icon(id)).unwrap();
        }
        assert!(d.add(Tile::icon(30)).is_none());
        assert!(d.entered(Tile::icon(30)).is_none());
        // Its own icons still move.
        let e = d.moved(0, 23).unwrap();
        whole(&e);
        assert_eq!(icons(&e)[23], 0);
        // One off: a stranger fits, a widget doesn't.
        d.remove(5);
        let t = Tile {
            at: 0,
            ..Tile::icon(30)
        };
        let (e, k) = d.entered(t).unwrap();
        whole(&e);
        assert_eq!((e.tiles().len(), e.t[usize::from(k)].at), (24, 0));
        assert!(d.sized(0, Size::Small).is_none());
    }

    /// Every thing carried to every cell of many pages: whole each time,
    /// nothing lost, what isn't touched isn't moved, and back is back.
    #[test]
    fn every_move_keeps_the_page_whole() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        let mut made = 0;
        for _ in 0..200 {
            let mut d = Desk::EMPTY;
            for id in 0..next(20) as u8 {
                let size = Size::of(next(5) as u8).unwrap();
                let id = if size == Size::One { id } else { id | W };
                let Some(k) = d.add(Tile {
                    id,
                    size,
                    ..Tile::NONE
                }) else {
                    continue;
                };
                // and somewhere of its own
                if let Some(e) = d.moved(k, size.near(next(4) as i32, next(6) as i32)) {
                    d = e;
                }
            }
            whole(&d);
            for k in 0..d.n {
                let t = d.t[usize::from(k)];
                assert_eq!(d.moved(k, t.at), Some(d), "where it is: nothing moves");
                for c in 0..CELLS as u8 {
                    let at = t.size.near(i32::from(c % COLS), i32::from(c / COLS));
                    let Some(e) = d.moved(k, at) else { continue };
                    made += 1;
                    whole(&e);
                    assert_eq!(e.t[usize::from(k)].at, at);
                    assert_eq!(e.n, d.n);
                    for (a, b) in d.tiles().iter().zip(e.tiles()) {
                        assert_eq!((a.id, a.size), (b.id, b.size));
                    }
                }
                for s in 0..5 {
                    if let Some(e) = d.sized(k, Size::of(s).unwrap()) {
                        whole(&e);
                    }
                }
            }
            // Kept and read back the same.
            let mut b = [0u8; Desk::KEPT];
            let n = d.write(&mut b, true, true);
            let (e, rest) = Desk::read(&b[..n], |_, _| true).unwrap();
            assert_eq!(e, d);
            assert!(rest.is_empty());
        }
        assert!(made > 10_000, "{made}");
    }

    #[test]
    fn a_damaged_page_is_refused() {
        let any = |_, _| true;
        assert!(Desk::read(&[], any).is_none());
        assert!(Desk::read(&[1, 3], any).is_none(), "cut short");
        assert!(
            Desk::read(&[2, 3, 0, 4, 0], any).is_none(),
            "one over another"
        );
        assert!(Desk::read(&[2, 3, 0, 3, 1], any).is_none(), "an icon twice");
        assert!(
            Desk::read(&[1, W, 23 | 2 << 5, 0], any).is_none(),
            "off the page"
        );
        assert!(
            Desk::read(&[1, 3, 0], |_, _| false).is_none(),
            "nothing known"
        );
        assert!(Desk::read(&[1, 3, 0], any).is_some());
        // a widget not known is left out, what is beside it kept; still
        // damage where another thing is under it
        let icons = |id: u8, _: Size| id < W;
        let (d, rest) = Desk::read(&[3, 3, 0, W | 60, 1, 9, 4, 2, 7], icons).unwrap();
        assert_eq!((d.tiles().len(), rest), (2, &[7u8][..]));
        assert!(d.find(3).is_some() && d.find(4).is_some());
        assert!(Desk::read(&[2, W | 60, 1, 9, 4, 1], icons).is_none());
    }

    #[test]
    fn sorted_icons_fill_the_cells_the_widgets_leave() {
        let mut d = page(&[(W, Size::Small)]);
        for id in [5, 2, 9, 1] {
            d.add(Tile::icon(id)).unwrap();
        }
        d.sort(|a, b| a.cmp(&b));
        whole(&d);
        assert_eq!(icons(&d), [1, 2, 5, 9]);
        assert_eq!(d.t[0].at, 0, "the widget stays");
    }
}
