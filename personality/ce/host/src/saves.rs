//! What an old program writes (ADR-0043 rule 8): files made of pages in the
//! space set aside, over the ones on the card, which stay as they were until
//! the shell puts the new ones in place (`rp_kernel_gamemode::space`).
//!
//! A file counts once it is closed or flushed: then the table naming its
//! pages is written, whole, beside the one before. A page that a table names
//! is never written over: a change goes to a fresh unit, and the old one is
//! free again only when the next table is on the card. So whatever moment
//! the battery goes, each file is as it last was when closed.
//!
//! Only the thinking is here; the bytes go through `rp-hal-ce`.

use alloc::string::String;
use alloc::vec::Vec;

use rp_kernel_gamemode::space::{Run, TABLE_WORDS, TABLES, UNIT, What, Writer, good_name};

/// Windows' numbers for what goes wrong.
pub mod error {
    #![allow(missing_docs, reason = "each is named as Windows names it")]
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const PATH_NOT_FOUND: u32 = 3;
    pub const ACCESS_DENIED: u32 = 5;
    pub const NOT_ENOUGH_MEMORY: u32 = 8;
    pub const WRITE_FAULT: u32 = 29;
    pub const SHARING_VIOLATION: u32 = 32;
    pub const FILE_EXISTS: u32 = 80;
    pub const DISK_FULL: u32 = 112;
    pub const INVALID_NAME: u32 = 123;
    pub const ALREADY_EXISTS: u32 = 183;
}
use error::*;

/// A file's bytes: its runs' pages, else the first `kept` of the file on the
/// card, else zeros.
#[derive(Default, Debug)]
struct Body {
    size: u32,
    kept: u32,
    runs: Vec<Run>,
}

impl Body {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn copy(&self) -> Result<Self, u32> {
        let mut runs = Vec::new();
        room(&mut runs, self.runs.len())?;
        runs.extend_from_slice(&self.runs);
        Ok(Self { runs, ..*self })
    }

    /// The run `page` is in, from there on.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn at(&self, page: u32) -> Option<Run> {
        let r = self
            .runs
            .iter()
            .find(|r| r.page <= page && page < r.page + r.n)?;
        let into = page - r.page;
        Some(Run {
            page,
            unit: r.unit + into,
            n: r.n - into,
        })
    }

    /// Pages `new.page` on are in `new`'s units from now on.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn put(&mut self, new: Run) -> Result<(), u32> {
        let mut runs: Vec<Run> = Vec::new();
        room(&mut runs, self.runs.len() + 2)?;
        let end = new.page + new.n;
        let mut add = |r: Run| {
            match runs.last_mut() {
                _ if r.n == 0 => {}
                Some(l) if l.page + l.n == r.page && l.unit + l.n == r.unit => l.n += r.n,
                _ => runs.push(r),
            };
        };
        let mut owed = true;
        for &r in &self.runs {
            // what is before the new pages, those, what is after
            add(Run {
                n: r.n.min(new.page.saturating_sub(r.page)),
                ..r
            });
            if owed && r.page + r.n > new.page {
                add(new);
                owed = false;
            }
            let into = end.saturating_sub(r.page).min(r.n);
            add(Run {
                page: r.page + into,
                unit: r.unit + into,
                n: r.n - into,
            });
        }
        if owed {
            add(new);
        }
        self.runs = runs;
        Ok(())
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn resize(&mut self, size: u32) {
        self.size = size;
        self.kept = self.kept.min(size);
        let pages = size.div_ceil(UNIT);
        self.runs.retain_mut(|r| {
            r.n = r.n.min(pages.saturating_sub(r.page));
            r.n > 0
        });
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn room<T>(v: &mut Vec<T>, more: usize) -> Result<(), u32> {
    v.try_reserve(more).map_err(|_| NOT_ENOUGH_MEMORY)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn copied(name: &str) -> Result<String, u32> {
    let mut s = String::new();
    s.try_reserve_exact(name.len())
        .map_err(|_| NOT_ENOUGH_MEMORY)?;
    s.push_str(name);
    Ok(s)
}

enum Kind {
    File(Body),
    Folder,
    Gone,
}

struct Entry {
    name: String,
    kind: Kind,
    /// The card has a file of the name.
    there: bool,
}

/// An open file: what it is made of since it was opened.
struct Working {
    name: String,
    body: Body,
    write: bool,
    /// Something the table doesn't say yet.
    owed: bool,
    there: bool,
}

/// What a name is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Is {
    /// A file of that many bytes.
    File(u32),
    /// A folder.
    Folder,
    /// Nothing: it was taken away.
    Gone,
}

/// How a file is opened.
#[derive(Clone, Copy, Debug)]
pub struct How {
    /// To be written.
    pub write: bool,
    /// Made if it isn't there.
    pub make: bool,
    /// Refused if it is.
    pub only_new: bool,
    /// Emptied.
    pub empty: bool,
}

/// Where a file's page is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Where {
    /// In the space from this unit on, so many units.
    Space(u32, u32),
    /// In the file on the card as it was, so many bytes from the page on
    /// (less than a page: zeros after them).
    Card(u32),
    /// Nowhere: zeros.
    Zeros,
}

/// The most files open here at once; a place is made when first needed.
pub const OPENS: usize = 256;

/// All a program saved.
pub struct Saves {
    entries: Vec<Entry>,
    open: Vec<Option<Working>>,
    /// A bit a unit.
    used: Vec<u32>,
    units: u32,
    turn: u32,
}

impl Saves {
    /// Of a space of `units`, its first table the shell's empty one.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn new(units: u32) -> Option<Self> {
        // (first: the tables' own units are marked in it below)
        if units <= TABLES {
            return None;
        }
        let mut s = Self {
            entries: Vec::new(),
            open: Vec::new(),
            used: Vec::new(),
            units,
            turn: 1,
        };
        room(&mut s.used, units.div_ceil(32) as usize).ok()?;
        s.used.resize(units.div_ceil(32) as usize, 0);
        s.count();
        Some(s)
    }

    /// The units in use, counted again.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn count(&mut self) {
        let Self {
            entries,
            open,
            used,
            ..
        } = self;
        used.fill(0);
        let mut mark = |r: &Run| {
            for u in r.unit..r.unit + r.n {
                used[u as usize / 32] |= 1 << (u % 32);
            }
        };
        mark(&Run {
            page: 0,
            unit: 0,
            n: TABLES,
        });
        for e in entries {
            if let Kind::File(b) = &e.kind {
                b.runs.iter().for_each(&mut mark);
            }
        }
        for w in open.iter().flatten() {
            w.body.runs.iter().for_each(&mut mark);
        }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn entry(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.name.eq_ignore_ascii_case(name))
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn opened(&self, name: &str) -> impl Iterator<Item = &Working> {
        let same = move |w: &&Working| w.name.eq_ignore_ascii_case(name);
        self.open.iter().flatten().filter(same)
    }

    /// What `name` is now, if anything here says so.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn is(&self, name: &str) -> Option<Is> {
        if let Some(w) = self.opened(name).find(|w| w.write) {
            return Some(Is::File(w.body.size));
        }
        Some(match &self.entries[self.entry(name)?].kind {
            Kind::File(b) => Is::File(b.size),
            Kind::Folder => Is::Folder,
            Kind::Gone => Is::Gone,
        })
    }

    /// Name `i` of those the card doesn't have: below [`OPENS`] an open
    /// file's, then the entries', each at its place for good (a program that
    /// deletes what a search finds, as it finds it, skips none). `None`:
    /// past the last; `Some(None)`: none there.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn new_name(&self, i: usize) -> Option<Option<&str>> {
        if i < OPENS {
            let w = self.open.get(i).and_then(Option::as_ref);
            let w = w.filter(|w| w.write && !w.there);
            let w = w.filter(|w| self.entry(&w.name).is_none());
            return Some(w.map(|w| w.name.as_str()));
        }
        let e = self.entries.get(i - OPENS)?;
        let is = !e.there && !matches!(e.kind, Kind::Gone);
        Some(is.then_some(e.name.as_str()))
    }

    /// Opens `name`, which the card has as `card`: its place here, and its
    /// size. (An untouched file only read needs no place: the caller's.)
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn open(&mut self, name: &str, card: Option<Is>, how: How) -> Result<(usize, u32), u32> {
        let is = self.is(name).or(card).filter(|&is| is != Is::Gone);
        let is = match is {
            Some(Is::Folder) => return Err(ACCESS_DENIED),
            Some(_) if how.only_new => return Err(FILE_EXISTS),
            None if !how.make => return Err(FILE_NOT_FOUND),
            _ if !how.write && (is.is_none() || how.empty) => return Err(ACCESS_DENIED),
            is => is,
        };
        // (names a card can have, so the shell can put it there)
        if how.write && !(good_name(name) && name.is_ascii()) {
            return Err(INVALID_NAME);
        }
        if self.opened(name).any(|w| w.write || how.write) {
            return Err(SHARING_VIOLATION);
        }
        let k = self.open.iter().position(Option::is_none);
        let k = k.unwrap_or(self.open.len());
        if k >= OPENS {
            return Err(NOT_ENOUGH_MEMORY);
        }
        if k == self.open.len() {
            room(&mut self.open, 1)?;
            self.open.push(None);
        }
        let body = match (self.entry(name).map(|i| &self.entries[i].kind), card) {
            _ if how.empty || is.is_none() => Body::default(),
            (Some(Kind::File(b)), _) => b.copy()?,
            (_, Some(Is::File(size))) => Body {
                size,
                kept: size,
                runs: Vec::new(),
            },
            _ => Body::default(),
        };
        let size = body.size;
        // (as it was first spelled)
        let spelled = self.entry(name).map_or(name, |i| &self.entries[i].name);
        self.open[k] = Some(Working {
            name: copied(spelled)?,
            body,
            write: how.write,
            owed: how.write && (how.empty || is.is_none()),
            there: matches!(card, Some(Is::File(_))),
        });
        Ok((k, size))
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn working(&self, k: usize) -> Option<&Working> {
        self.open.get(k)?.as_ref()
    }

    /// Where page `page` of the open file `k` is.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn page(&self, k: usize, page: u32) -> Where {
        let Some(w) = self.working(k) else {
            return Where::Zeros;
        };
        match w.body.at(page) {
            Some(r) => Where::Space(r.unit, r.n),
            None => {
                // (up to the next page that is in the space)
                let next = w.body.runs.iter().find(|r| r.page > page);
                let end = next.map_or(u32::MAX, |r| r.page * UNIT);
                match w.body.kept.min(end).checked_sub(page.saturating_mul(UNIT)) {
                    Some(n @ 1..) => Where::Card(n),
                    _ => Where::Zeros,
                }
            }
        }
    }

    /// Whether a table on the card may name unit `u` for this file.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn named(&self, name: &str, u: u32) -> bool {
        self.entry(name)
            .is_some_and(|i| match &self.entries[i].kind {
                Kind::File(b) => b.runs.iter().any(|r| r.unit <= u && u < r.unit + r.n),
                _ => false,
            })
    }

    /// Units that pages `page` on, `n` of them at most, may be written to
    /// now, whole: the first, and how many of the pages. The file is
    /// `size` long after, if they reach that far.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn write(&mut self, k: usize, page: u32, n: u32, size: u32) -> Result<(u32, u32), u32> {
        let w = self.working(k).filter(|w| w.write).ok_or(ACCESS_DENIED)?;
        let own = w.body.at(page).filter(|r| !self.named(&w.name, r.unit));
        let (unit, n) = match own {
            // (its own since the last table: written over)
            // (up to where the run goes on in units a table names)
            Some(r) => {
                let end = r.unit + r.n.min(n);
                let end = (r.unit..end)
                    .find(|&u| self.named(&w.name, u))
                    .unwrap_or(end);
                (r.unit, end - r.unit)
            }
            None => {
                let free = |u: u32| self.used[u as usize / 32] & 1 << (u % 32) == 0;
                let first = (TABLES..self.units).find(|&u| free(u)).ok_or(DISK_FULL)?;
                let end = (first..self.units.min(first + n)).find(|&u| !free(u));
                (first, end.unwrap_or(self.units.min(first + n)) - first)
            }
        };
        let w = self.open[k].as_mut().ok_or(ACCESS_DENIED)?;
        if own.is_none() {
            w.body.put(Run { page, unit, n })?;
        }
        w.body.size = w.body.size.max(size.min((page + n).saturating_mul(UNIT)));
        w.owed = true;
        for u in unit..unit + n {
            self.used[u as usize / 32] |= 1 << (u % 32);
        }
        Ok((unit, n))
    }

    /// The open file `k` is `size` bytes long from now on.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn resize(&mut self, k: usize, size: u32) -> Result<(), u32> {
        let w = self.open.get_mut(k).and_then(Option::as_mut);
        let w = w.filter(|w| w.write).ok_or(ACCESS_DENIED)?;
        if size != w.body.size {
            w.body.resize(size);
            w.owed = true;
        }
        Ok(())
    }

    /// What the open file `k` is made of now is what it is: on the card
    /// when this returns. `table` writes words at a unit of the space.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn keep(&mut self, k: usize, table: &mut Put<'_>) -> Result<(), u32> {
        let Some(w) = self.working(k).filter(|w| w.owed) else {
            return Ok(());
        };
        let new = Entry {
            name: copied(&w.name)?,
            kind: Kind::File(w.body.copy()?),
            there: w.there,
        };
        self.change(&mut [Some(new)], table)?;
        if let Some(w) = &mut self.open[k] {
            w.owed = false;
        }
        Ok(())
    }

    /// Closes the open file `k`; what wasn't kept is lost.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn close(&mut self, k: usize) {
        if let Some(w) = self.open.get_mut(k) {
            *w = None;
            self.count();
        }
    }

    /// `new`'s entries in place of those of their names, all or none.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn change(&mut self, new: &mut [Option<Entry>], table: &mut Put<'_>) -> Result<(), u32> {
        room(&mut self.entries, new.len())?;
        // Each new one in, the old one kept in its place.
        for e in new.iter_mut() {
            let at = e.as_ref().and_then(|e| self.entry(&e.name));
            match (at, e.take()) {
                (Some(i), Some(n)) => *e = Some(core::mem::replace(&mut self.entries[i], n)),
                (None, Some(n)) => self.entries.push(n),
                _ => {}
            }
        }
        let olds = new.iter().filter(|e| e.is_some()).count();
        let r = self.write_table(table);
        if r.is_err() {
            // (back out: those pushed are the last)
            let pushed = new.len() - olds;
            self.entries.truncate(self.entries.len() - pushed);
            for e in new.iter_mut().rev() {
                if let Some(old) = e.take()
                    && let Some(i) = self.entry(&old.name)
                {
                    self.entries[i] = old;
                }
            }
        }
        self.count();
        r
    }

    /// The table, in the half the one before isn't in.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn write_table(&mut self, table: &mut Put<'_>) -> Result<(), u32> {
        let mut words = Vec::new();
        room(&mut words, TABLE_WORDS)?;
        words.resize(TABLE_WORDS, 0);
        let mut t = Writer::new(&mut words).ok_or(DISK_FULL)?;
        for e in &self.entries {
            let (what, runs): (_, &[Run]) = match &e.kind {
                Kind::File(b) => (
                    What::File {
                        size: b.size,
                        kept: b.kept,
                    },
                    &b.runs,
                ),
                Kind::Folder => (What::Folder, &[]),
                Kind::Gone if !e.there => continue,
                Kind::Gone => (What::Gone, &[]),
            };
            if !t.add(&e.name, what, runs.iter().copied()) {
                return Err(DISK_FULL);
            }
        }
        let turn = self.turn.wrapping_add(1);
        let n = t.done(turn).next_multiple_of(128);
        let unit = if turn % 2 == 1 { 0 } else { TABLES / 2 };
        table(unit, &words[..n])?;
        self.turn = turn;
        Ok(())
    }

    /// Takes the file `name` away.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn delete(&mut self, name: &str, card: Option<Is>, table: &mut Put<'_>) -> Result<(), u32> {
        match self.is(name).or(card) {
            None | Some(Is::Gone) => return Err(FILE_NOT_FOUND),
            Some(Is::Folder) => return Err(ACCESS_DENIED),
            Some(Is::File(_)) => {}
        }
        if self.opened(name).next().is_some() {
            return Err(SHARING_VIOLATION);
        }
        let gone = Entry {
            name: copied(name)?,
            kind: Kind::Gone,
            there: matches!(card, Some(Is::File(_))),
        };
        self.change(&mut [Some(gone)], table)
    }

    /// The file `from` is `to` from now on; `from_card` and `to_card`: what
    /// the card has there. False: nothing is changed, as some of it is on the
    /// card alone; its pages to be written first (so that the shell can put
    /// it in place twice: never one file made from another).
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn rename(
        &mut self,
        (from, from_card): (&str, Option<Is>),
        (to, to_card): (&str, Option<Is>),
        table: &mut Put<'_>,
    ) -> Result<bool, u32> {
        if !(good_name(to) && to.is_ascii()) {
            return Err(INVALID_NAME);
        }
        if self.opened(from).chain(self.opened(to)).next().is_some() {
            return Err(SHARING_VIOLATION);
        }
        if !from.eq_ignore_ascii_case(to)
            && !matches!(self.is(to).or(to_card), None | Some(Is::Gone))
        {
            return Err(ALREADY_EXISTS);
        }
        match self.is(from).or(from_card) {
            None | Some(Is::Gone) => return Err(FILE_NOT_FOUND),
            Some(Is::Folder) => return Err(ACCESS_DENIED),
            Some(Is::File(_)) => {}
        }
        let mut body = match self.entry(from).map(|i| &self.entries[i].kind) {
            Some(Kind::File(b)) => b.copy()?,
            _ => return Ok(false),
        };
        let mut pages = 0..body.kept.div_ceil(UNIT);
        if pages.any(|p| body.at(p).is_none()) {
            return Ok(false);
        }
        body.kept = 0;
        let there = |c| matches!(c, Some(Is::File(_)));
        let new = Entry {
            name: copied(to)?,
            kind: Kind::File(body),
            there: there(to_card),
        };
        if from.eq_ignore_ascii_case(to) {
            return self.change(&mut [Some(new)], table).map(|()| true);
        }
        let gone = Entry {
            name: copied(from)?,
            kind: Kind::Gone,
            there: there(from_card),
        };
        self.change(&mut [Some(gone), Some(new)], table)
            .map(|()| true)
    }

    /// Makes the folder `name`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn folder(&mut self, name: &str, card: Option<Is>, table: &mut Put<'_>) -> Result<(), u32> {
        if !matches!(self.is(name).or(card), None | Some(Is::Gone)) {
            return Err(ALREADY_EXISTS);
        }
        // (a file of the name on the card, though deleted here)
        if card.is_some() {
            return Err(ACCESS_DENIED);
        }
        if !(good_name(name) && name.is_ascii()) {
            return Err(INVALID_NAME);
        }
        let new = Entry {
            name: copied(name)?,
            kind: Kind::Folder,
            there: false,
        };
        self.change(&mut [Some(new)], table)
    }
}

/// Writes words from a unit of the space on: an error's number if it can't.
pub type Put<'a> = dyn FnMut(u32, &[u32]) -> Result<(), u32> + 'a;

#[cfg(test)]
mod tests {
    use super::*;
    use rp_kernel_gamemode::space::Table;
    use std::collections::BTreeMap;

    const UNITS: u32 = TABLES + 24;
    const OLD: How = How {
        write: true,
        make: false,
        only_new: false,
        empty: false,
    };
    const READ: How = How {
        write: false,
        ..OLD
    };
    const MAKE: How = How {
        make: true,
        empty: true,
        ..OLD
    };

    /// The space, and the files as the last table whole says they are.
    struct Space(Vec<u32>, Vec<u8>);

    impl Space {
        fn new() -> Self {
            let mut w = vec![0; 2 * TABLE_WORDS];
            let _ = Writer::new(&mut w[..TABLE_WORDS]).unwrap().done(1);
            Self(w, vec![0; UNITS as usize])
        }
        fn put(&mut self) -> impl FnMut(u32, &[u32]) -> Result<(), u32> + '_ {
            |unit, w| {
                let at = unit as usize * 1024;
                self.0[at..at + w.len()].copy_from_slice(w);
                Ok(())
            }
        }
        /// Each name's pages by the tag last written there (`-` the card's).
        fn files(&self) -> BTreeMap<String, String> {
            let (a, b) = self.0.split_at(TABLE_WORDS);
            let t = Table::latest(a, b, UNITS).unwrap();
            t.entries()
                .map(|e| {
                    let s = match e.what {
                        What::File { size, kept } => {
                            let mut s = vec![b'0'; size.div_ceil(UNIT) as usize];
                            s[..kept.div_ceil(UNIT) as usize].fill(b'-');
                            for r in e.runs() {
                                for i in 0..r.n {
                                    s[(r.page + i) as usize] = self.1[(r.unit + i) as usize];
                                }
                            }
                            String::from_utf8(s).unwrap()
                        }
                        What::Folder => "folder".into(),
                        What::Gone => "gone".into(),
                    };
                    (e.name().into(), s)
                })
                .collect()
        }
    }

    fn write(
        s: &mut Saves,
        d: &mut Space,
        k: usize,
        mut page: u32,
        tags: &[u8],
    ) -> Result<(), u32> {
        let mut left = tags;
        while !left.is_empty() {
            let end = (page + left.len() as u32) * UNIT;
            let (u, n) = s.write(k, page, left.len() as u32, end)?;
            let (now, rest) = left.split_at(n as usize);
            d.1[u as usize..(u + n) as usize].copy_from_slice(now);
            (page, left) = (page + n, rest);
        }
        Ok(())
    }

    fn names_new(s: &Saves) -> Vec<&str> {
        (0..).map_while(|i| s.new_name(i)).flatten().collect()
    }

    fn says(d: &Space, want: &[(&str, &str)]) {
        let want = want.iter().map(|&(a, b)| (a.into(), b.into())).collect();
        assert_eq!(d.files(), want);
    }

    #[test]
    fn a_change_shows_only_once_kept_and_never_harms_the_old() {
        let (mut s, mut d) = (Saves::new(UNITS).unwrap(), Space::new());
        let card = Some(Is::File(3 * UNIT - 5));
        let (k, size) = s.open("Slot.sav", card, OLD).unwrap();
        assert_eq!(size, 3 * UNIT - 5);
        assert_eq!(s.page(k, 2), Where::Card(UNIT - 5));
        assert_eq!(s.page(k, 3), Where::Zeros);
        write(&mut s, &mut d, k, 1, b"a").unwrap();
        says(&d, &[]);
        s.keep(k, &mut d.put()).unwrap();
        says(&d, &[("Slot.sav", "-a-")]);
        // changed twice more: the kept one stays whole until the next
        write(&mut s, &mut d, k, 0, b"bc").unwrap();
        write(&mut s, &mut d, k, 1, b"d").unwrap();
        says(&d, &[("Slot.sav", "-a-")]);
        s.close(k);
        says(&d, &[("Slot.sav", "-a-")]);
        // (closed without keeping: lost, and its units free again)
        let (k, _) = s.open("SLOT.SAV", card, OLD).unwrap();
        write(&mut s, &mut d, k, 0, b"xyz4").unwrap();
        s.keep(k, &mut d.put()).unwrap();
        s.close(k);
        says(&d, &[("Slot.sav", "xyz4")]);
        assert_eq!(s.is("slot.sav"), Some(Is::File(4 * UNIT)));
    }

    #[test]
    fn a_game_that_saves_for_ever_never_runs_out() {
        let (mut s, mut d) = (Saves::new(UNITS).unwrap(), Space::new());
        for turn in 0..300u32 {
            let tag = [b'a' + (turn % 26) as u8; 10];
            let (k, _) = s.open("auto.sav", None, MAKE).unwrap();
            write(&mut s, &mut d, k, 0, &tag).unwrap();
            s.keep(k, &mut d.put()).unwrap();
            s.close(k);
            says(&d, &[("auto.sav", str::from_utf8(&tag).unwrap())]);
        }
        // Full: said so, and what was kept is as it was.
        let (k, _) = s.open("big", None, MAKE).unwrap();
        assert_eq!(write(&mut s, &mut d, k, 0, &[b'!'; 15]), Err(DISK_FULL));
        s.close(k);
        assert_eq!(d.files().len(), 1);
        let (k, _) = s.open("big", None, MAKE).unwrap();
        write(&mut s, &mut d, k, 0, &[b'!'; 14]).unwrap();
        s.close(k);
    }

    #[test]
    fn written_aside_then_renamed_over() {
        let (mut s, mut d) = (Saves::new(UNITS).unwrap(), Space::new());
        let card = Some(Is::File(9));
        let (k, _) = s.open("save.tmp", None, MAKE).unwrap();
        write(&mut s, &mut d, k, 0, b"ab").unwrap();
        s.keep(k, &mut d.put()).unwrap();
        let names = (("save.tmp", None), ("save", card));
        assert_eq!(
            s.rename(names.0, names.1, &mut d.put()),
            Err(SHARING_VIOLATION)
        );
        s.close(k);
        assert_eq!(
            s.rename(names.0, names.1, &mut d.put()),
            Err(ALREADY_EXISTS)
        );
        s.delete("save", card, &mut d.put()).unwrap();
        assert_eq!(s.is("SAVE"), Some(Is::Gone));
        assert_eq!(s.open("save", card, OLD).unwrap_err(), FILE_NOT_FOUND);
        assert_eq!(s.rename(names.0, names.1, &mut d.put()), Ok(true));
        says(&d, &[("save", "ab")]);
        assert_eq!(s.is("save.tmp"), Some(Is::Gone));
        assert_eq!(names_new(&s), [""; 0], "the card has a `save`");
        // A file partly on the card alone: only once all is in the space.
        let (k, _) = s.open("old", card, OLD).unwrap();
        write(&mut s, &mut d, k, 1, b"z").unwrap();
        s.keep(k, &mut d.put()).unwrap();
        s.close(k);
        let r = s.rename(("old", card), ("new", None), &mut d.put());
        assert_eq!(r, Ok(false));
        let (k, _) = s.open("old", card, OLD).unwrap();
        write(&mut s, &mut d, k, 0, b"y").unwrap();
        s.keep(k, &mut d.put()).unwrap();
        s.close(k);
        let r = s.rename(("old", card), ("new", None), &mut d.put());
        assert_eq!(r, Ok(true));
        says(&d, &[("save", "ab"), ("old", "gone"), ("new", "yz")]);
        let r = s.rename(("untouched", card), ("n2", None), &mut d.put());
        assert_eq!(r, Ok(false));
    }

    #[test]
    fn a_table_that_can_not_be_written_changes_nothing() {
        let (mut s, mut d) = (Saves::new(UNITS).unwrap(), Space::new());
        let (k, _) = s.open("a", None, MAKE).unwrap();
        write(&mut s, &mut d, k, 0, b"1").unwrap();
        s.keep(k, &mut d.put()).unwrap();
        s.close(k);
        let fail: &mut Put<'_> = &mut |_, _| Err(30);
        assert_eq!(s.delete("a", None, fail), Err(30));
        assert_eq!(s.rename(("a", None), ("b", None), fail), Err(30));
        assert_eq!(s.folder("f", None, fail), Err(30));
        assert_eq!(s.is("a"), Some(Is::File(UNIT)));
        assert_eq!((s.is("b"), s.is("f")), (None, None));
        s.folder("f", None, &mut d.put()).unwrap();
        says(&d, &[("a", "1"), ("f", "folder")]);
        assert_eq!(names_new(&s), ["a", "f"]);
    }

    #[test]
    fn who_may_open_what() {
        let mut s = Saves::new(UNITS).unwrap();
        let card = Some(Is::File(9));
        assert_eq!(s.open("no", None, READ).unwrap_err(), FILE_NOT_FOUND);
        assert_eq!(s.open("no", None, OLD).unwrap_err(), FILE_NOT_FOUND);
        assert_eq!(
            s.open("d", Some(Is::Folder), OLD).unwrap_err(),
            ACCESS_DENIED
        );
        assert_eq!(s.open("../x", None, MAKE).unwrap_err(), INVALID_NAME);
        let new = How {
            only_new: true,
            ..MAKE
        };
        assert_eq!(s.open("a", card, new).unwrap_err(), FILE_EXISTS);
        let (r, _) = s.open("a", card, READ).unwrap();
        assert!(s.open("A", card, READ).is_ok());
        assert_eq!(s.open("A", card, OLD).unwrap_err(), SHARING_VIOLATION);
        assert_eq!(s.write(r, 0, 1, 1).unwrap_err(), ACCESS_DENIED);
        assert_eq!(s.resize(r, 1).unwrap_err(), ACCESS_DENIED);
        let (w, _) = s.open("b", card, OLD).unwrap();
        assert_eq!(s.open("b", card, READ).unwrap_err(), SHARING_VIOLATION);
        s.resize(w, 4).unwrap();
        s.resize(w, 9).unwrap();
        assert_eq!(s.page(w, 0), Where::Card(4), "cut, then zeros");
    }

    /// Any writes at all: until it is kept, the card says what it said, and
    /// then what was written.
    #[test]
    fn what_a_table_names_is_never_written_over() {
        let mut seed = 3u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for _ in 0..40 {
            let (mut s, mut d) = (Saves::new(UNITS).unwrap(), Space::new());
            let (k, _) = s.open("f", None, MAKE).unwrap();
            s.keep(k, &mut d.put()).unwrap();
            let (mut kept, mut now) = (String::new(), vec![]);
            for i in 0..60u8 {
                let (page, n) = (next(6) as usize, 1 + next(4) as usize);
                let tag = b'a' + i % 26;
                write(&mut s, &mut d, k, page as u32, &vec![tag; n]).unwrap();
                now.resize(now.len().max(page + n), b'0');
                now[page..page + n].fill(tag);
                says(&d, &[("f", &kept)]);
                if next(3) == 0 {
                    s.keep(k, &mut d.put()).unwrap();
                    kept = String::from_utf8(now.clone()).unwrap();
                    says(&d, &[("f", &kept)]);
                }
            }
        }
    }

    /// Runs against the plain way: one unit a page.
    #[test]
    fn runs_are_the_pages_they_stand_for() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for _ in 0..200 {
            let (mut b, mut plain) = (Body::default(), BTreeMap::new());
            for _ in 0..30 {
                let (page, unit, n) = (next(20), next(500), 1 + next(6));
                b.put(Run { page, unit, n }).unwrap();
                for i in 0..n {
                    plain.insert(page + i, unit + i);
                }
                if next(5) == 0 {
                    let pages = next(26);
                    b.resize(pages * UNIT);
                    plain.retain(|&p, _| p < pages);
                }
                for p in 0..30 {
                    assert_eq!(b.at(p).map(|r| r.unit), plain.get(&p).copied());
                }
                assert!(b.runs.is_sorted_by(|a, b| a.page + a.n <= b.page));
            }
        }
    }
}
