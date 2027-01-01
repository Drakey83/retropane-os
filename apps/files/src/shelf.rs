//! The folders looked at, kept while the app is open: their rows as the card
//! gave them and the order they are shown in.
//!
//! Iterate, don't imitate (rule 0). Windows Mobile's File Explorer read the
//! folder again at every step in and out of it, and showed nothing until all
//! of it was read and sorted. Ours takes each row in its place as it comes
//! (the first rows of a folder of 2,000 show at once), keeps every folder
//! already read until the card says something changed or the room is needed
//! for others, and sorts another way without asking the card. One block of
//! bytes and one of numbers hold them all, folder after folder: no room is
//! set aside for a longest name or a fullest folder.

use core::cmp::Ordering;

use rp_app::door::{HEAD, Row, Rows, Ticket};
use rp_app::words;

/// The rows' bytes: about 5,000 things' at the names people give.
pub const ROOM: usize = 300 * 1024;
/// The things kept at most, all folders together.
pub const MOST: usize = 6144;
/// The folders kept at most.
const KEPT: usize = 32;

/// [`Row::attrs`]' bit no card and no answer uses: it is picked.
const PICKED: u8 = 0x80;
const ATTRS: usize = HEAD - 3;
const SIZE: usize = rp_app::door::TICKET;

/// What a folder is sorted by.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum By {
    /// Its name, numbers in it as numbers.
    #[default]
    Name,
    /// Its size.
    Size,
    /// When it was changed.
    Date,
    /// Its kind: the letters after its last dot.
    Kind,
}

/// A way to show a folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Sort {
    /// By what.
    pub by: By,
    /// The other way round (Z first, smallest first, oldest first).
    pub back: bool,
    /// Hidden things shown.
    pub hidden: bool,
}

/// How much of a folder is here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// More is coming.
    Coming,
    /// All of it.
    Whole,
    /// The card couldn't be read to its end.
    Broken,
    /// More than there is room for.
    Cut,
}

#[derive(Clone, Copy)]
struct Folder {
    ticket: Ticket,
    /// The card's change it was read at.
    change: u32,
    at: u32,
    end: u32,
    first: u32,
    n: u32,
    /// Of them hidden: last in the order, whatever it is.
    hid: u32,
    state: State,
    sort: Sort,
    used: u32,
}

const NONE: Folder = Folder {
    ticket: Ticket([0; rp_app::door::TICKET]),
    change: 0,
    at: 0,
    end: 0,
    first: 0,
    n: 0,
    hid: 0,
    state: State::Whole,
    sort: Sort {
        by: By::Name,
        back: false,
        hidden: false,
    },
    used: 0,
};

/// The folders kept.
pub struct Shelf {
    bytes: [u8; ROOM],
    /// Where each row starts, from its folder's own first byte.
    order: [u32; MOST],
    folders: [Folder; KEPT],
    n: usize,
    clock: u32,
}

/// `name`'s kind: the letters after its last dot.
#[must_use]
pub fn kind(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&c| c == b'.') {
        Some(at) if at > 0 => &name[at + 1..],
        _ => b"",
    }
}

/// `a` and `b` as people file them: capitals and accents alike, and "9"
/// before "10".
#[must_use]
pub fn natural(mut a: &[u8], mut b: &[u8]) -> Ordering {
    let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
    let words = |s: &[u8]| s.iter().take_while(|c| !c.is_ascii_digit()).count();
    loop {
        if a.is_empty() || b.is_empty() {
            return a.len().cmp(&b.len());
        }
        let (na, nb) = (digits(a), digits(b));
        let o = if na > 0 && nb > 0 {
            let bare = |s: &[u8], n: usize| s[..n].iter().take_while(|&&c| c == b'0').count();
            let (x, y) = (&a[bare(a, na)..na], &b[bare(b, nb)..nb]);
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            (a, b) = (&a[na..], &b[nb..]);
            o
        } else {
            let (wa, wb) = (words(a), words(b));
            if wa == 0 || wb == 0 {
                return words::order(a, b);
            }
            let (x, y) = (&a[..wa], &b[..wb]);
            let o = words::order(x, y);
            // (one is the other's start: a number follows here, letters
            // there, and the letters decide)
            if o != Ordering::Equal
                && (words::starts(x, y).is_some() || words::starts(y, x).is_some())
            {
                return words::order(a, b);
            }
            (a, b) = (&a[wa..], &b[wb..]);
            o
        };
        if o != Ordering::Equal {
            return o;
        }
    }
}

/// How `a` and `b` stand in a folder shown as `s`.
fn order(a: &Row<'_>, b: &Row<'_>, s: Sort) -> Ordering {
    let by = match s.by {
        By::Name => Ordering::Equal,
        // the largest and the newest first: what they are sorted for
        By::Size if a.folder() && b.folder() => Ordering::Equal,
        By::Size => b.size.cmp(&a.size),
        By::Date => b.when.cmp(&a.when),
        By::Kind => words::order(kind(a.name), kind(b.name)),
    };
    let same = || natural(a.name, b.name).then_with(|| a.name.cmp(b.name));
    let within = by.then_with(same);
    // (folders have no size: what they hold is counted later, and a row
    // never moves for it)
    let folders = s.by == By::Size && a.folder() && b.folder();
    let within = if s.back && !folders {
        within.reverse()
    } else {
        within
    };
    let hid = |r: &Row<'_>| !s.hidden && r.hidden();
    hid(a)
        .cmp(&hid(b))
        .then_with(|| b.folder().cmp(&a.folder()))
        .then(within)
}

fn row(bytes: &[u8], at: u32) -> Option<Row<'_>> {
    Row::of(bytes.get(at as usize..)?)
}

macro_rules! shelf_start {
    ($($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Shelf {
            bytes: @each 0,
            order: @each 0,
            folders: [NONE; KEPT],
            n: 0,
            clock: 0,
        })
    };
}

impl Shelf {
    /// Empty, made in `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        shelf_start!(slot,)
    }

    fn find(&self, t: &Ticket) -> Option<usize> {
        self.folders[..self.n].iter().position(|f| f.ticket == *t)
    }

    /// Whether the folder `t` opens is here as it was at `change`; the
    /// moment it was last looked at kept.
    pub fn has(&mut self, t: &Ticket, change: u32) -> bool {
        let Some(k) = self.find(t) else { return false };
        if self.folders[k].change != change {
            self.drop_at(k);
            return false;
        }
        self.clock += 1;
        self.folders[k].used = self.clock;
        true
    }

    /// How the folder stands.
    #[must_use]
    pub fn state(&self, t: &Ticket) -> Option<State> {
        self.find(t).map(|k| self.folders[k].state)
    }

    fn drop_at(&mut self, k: usize) {
        let f = self.folders[k];
        let last = self.folders[self.n - 1];
        let (len, n) = (f.end - f.at, f.n);
        self.bytes
            .copy_within(f.end as usize..last.end as usize, f.at as usize);
        self.order.copy_within(
            (f.first + n) as usize..(last.first + last.n) as usize,
            f.first as usize,
        );
        self.folders.copy_within(k + 1..self.n, k);
        self.n -= 1;
        for g in &mut self.folders[k..self.n] {
            g.at -= len;
            g.end -= len;
            g.first -= n;
        }
    }

    /// Everything of the folder `t` opens forgotten.
    pub fn forget(&mut self, t: &Ticket) {
        if let Some(k) = self.find(t) {
            self.drop_at(k);
        }
    }

    /// The folder longest not looked at let go, the last and `held` kept.
    fn make_room(&mut self, held: &[Ticket]) -> bool {
        let k = (0..self.n.saturating_sub(1))
            .filter(|&k| !held.contains(&self.folders[k].ticket))
            .min_by_key(|&k| self.folders[k].used);
        k.map(|k| self.drop_at(k)).is_some()
    }

    /// A folder begun: its rows come by [`Self::take`]. One still coming is
    /// let go (it was left before its end).
    pub fn begin(&mut self, t: Ticket, change: u32, sort: Sort, held: &[Ticket]) {
        self.forget(&t);
        if let Some(k) = (0..self.n).find(|&k| self.folders[k].state == State::Coming) {
            self.drop_at(k);
        }
        if self.n == KEPT && !self.make_room(held) {
            self.drop_at(0);
        }
        let last = self.n.checked_sub(1).map_or(NONE, |k| self.folders[k]);
        self.clock += 1;
        self.folders[self.n] = Folder {
            ticket: t,
            change,
            at: last.end,
            end: last.end,
            first: last.first + last.n,
            state: State::Coming,
            sort,
            used: self.clock,
            ..NONE
        };
        self.n += 1;
    }

    /// The rows of an answer put in their places in the folder that is
    /// coming; whether there is more to ask for.
    pub fn take(&mut self, rows: Rows<'_>, held: &[Ticket]) -> bool {
        let (more, broken) = (rows.more, rows.broken);
        for r in rows {
            if !self.put(&r, held) {
                return false;
            }
        }
        let Some(f) = self.coming() else { return false };
        if broken {
            f.state = State::Broken;
        } else if !more {
            f.state = State::Whole;
        }
        more && !broken
    }

    fn coming(&mut self) -> Option<&mut Folder> {
        let k = self.n.checked_sub(1)?;
        Some(&mut self.folders[k]).filter(|f| f.state == State::Coming)
    }

    fn put(&mut self, r: &Row<'_>, held: &[Ticket]) -> bool {
        let f = loop {
            let Some(f) = self.coming().copied() else {
                return false;
            };
            if f.end as usize + r.bytes() <= ROOM && ((f.first + f.n) as usize) < MOST {
                break f;
            }
            if !self.make_room(held) {
                if let Some(f) = self.coming() {
                    f.state = State::Cut;
                }
                return false;
            }
        };
        let Some(n) = r.put(&mut self.bytes[f.end as usize..]) else {
            return false;
        };
        let rows = &self.bytes[f.at as usize..f.end as usize + n];
        let kept = &mut self.order[f.first as usize..=(f.first + f.n) as usize];
        let len = kept.len() - 1;
        // (a card often lists in order already: the end tried first)
        let after =
            |at: u32| row(rows, at).is_some_and(|o| order(&o, r, f.sort) != Ordering::Greater);
        let k = if len == 0 || after(kept[len - 1]) {
            len
        } else {
            kept[..len].partition_point(|&at| after(at))
        };
        kept.copy_within(k..len, k + 1);
        kept[k] = f.end - f.at;
        let hid = u32::from(r.hidden());
        if let Some(f) = self.coming() {
            f.end += n as u32;
            f.n += 1;
            f.hid += hid;
        }
        true
    }

    /// The folder `t` opens shown as `s`.
    pub fn sort(&mut self, t: &Ticket, s: Sort) {
        let Some(k) = self.find(t) else { return };
        let f = &mut self.folders[k];
        if f.sort == s {
            return;
        }
        f.sort = s;
        let rows = &self.bytes[f.at as usize..f.end as usize];
        self.order[f.first as usize..(f.first + f.n) as usize].sort_unstable_by(|&a, &b| {
            match (row(rows, a), row(rows, b)) {
                (Some(a), Some(b)) => order(&a, &b, s),
                _ => Ordering::Equal,
            }
        });
    }

    /// How many of its things are shown.
    #[must_use]
    pub fn len(&self, t: &Ticket) -> usize {
        self.find(t).map_or(0, |k| {
            let f = &self.folders[k];
            (f.n - if f.sort.hidden { 0 } else { f.hid }) as usize
        })
    }

    fn place(&self, t: &Ticket, i: usize) -> Option<usize> {
        if i >= self.len(t) {
            return None;
        }
        let f = &self.folders[self.find(t)?];
        Some((f.at + self.order[f.first as usize + i]) as usize)
    }

    /// Thing `i` of the folder `t` opens, as shown, and whether it is
    /// picked.
    #[must_use]
    pub fn row(&self, t: &Ticket, i: usize) -> Option<(Row<'_>, bool)> {
        let mut r = Row::of(&self.bytes[self.place(t, i)?..])?;
        let on = r.attrs & PICKED != 0;
        r.attrs &= !PICKED;
        Some((r, on))
    }

    /// Thing `i` picked, or not.
    pub fn pick(&mut self, t: &Ticket, i: usize, on: bool) {
        if let Some(at) = self.place(t, i) {
            let a = &mut self.bytes[at + ATTRS];
            *a = *a & !PICKED | if on { PICKED } else { 0 };
        }
    }

    /// Everything shown picked, or nothing at all.
    pub fn pick_all(&mut self, t: &Ticket, on: bool) {
        let Some(k) = self.find(t) else { return };
        let f = self.folders[k];
        // (what is hidden from view is never picked unseen)
        for i in 0..f.n as usize {
            let at = (f.at + self.order[f.first as usize + i]) as usize;
            let on = on && i < self.len(t);
            let a = &mut self.bytes[at + ATTRS];
            *a = *a & !PICKED | if on { PICKED } else { 0 };
        }
    }

    /// How many are picked, and the bytes of the files among them.
    #[must_use]
    pub fn picked(&self, t: &Ticket) -> (usize, u64) {
        let on = (0..self.len(t)).filter_map(|i| self.row(t, i).filter(|r| r.1));
        on.fold((0, 0), |(n, b), (r, _)| {
            (n + 1, b + if r.folder() { 0 } else { r.size })
        })
    }

    /// How many things the folder in row `i` holds, once counted.
    #[must_use]
    pub fn count(&self, t: &Ticket, i: usize) -> Option<u32> {
        let (r, _) = self.row(t, i)?;
        (r.folder() && r.size > 0).then(|| (r.size - 1) as u32)
    }

    /// The folder with ticket `of`, a row of `t`'s, holds `n` things.
    pub fn counted(&mut self, t: &Ticket, of: &Ticket, n: u32) {
        let mut all = 0..self.len(t);
        if let Some(i) = all.find(|&i| self.row(t, i).is_some_and(|r| r.0.ticket == *of))
            && let Some(at) = self.place(t, i)
        {
            let n = u64::from(n) + 1;
            self.bytes[at + SIZE..at + SIZE + 8].copy_from_slice(&n.to_le_bytes());
        }
    }
}
