//! Search: every folder of every card walked, a listing at a time, by the
//! program itself; the card is asked nothing a page of folders isn't
//! (ADR-0045 rule 6).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's Search was a program of
//! its own with a list of fixed places to look, and showed what it found at
//! the end. Ours shows each as it is found, and a word typed further goes on
//! from what is found already instead of starting over.

use rp_app::door::{HEAD, Row, Rows, Ticket};
use rp_app::{Text, words};

use crate::kinds::{self, Kind};

/// The bytes of the folders still to walk and of what is found.
pub const ROOM: usize = 160 * 1024;
/// The most found and shown.
pub const MOST: usize = 512;
/// Before each row: where the row of the folder it lies in starts.
const LEAD: usize = 4;
/// No folder above: a card's root.
const TOP: u32 = u32::MAX;

/// Which kinds are looked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Only {
    /// Everything, folders too.
    #[default]
    All,
    /// Music.
    Music,
    /// Pictures.
    Pictures,
    /// Text, documents, contacts, calendars.
    Docs,
}

impl Only {
    /// Each, in the chips' order.
    pub const ALL: [Self; 4] = [Self::All, Self::Music, Self::Pictures, Self::Docs];

    fn takes(self, r: &Row<'_>) -> bool {
        let k = kinds::of(r.name, r.folder());
        match self {
            Self::All => true,
            Self::Music => k == Kind::Music,
            Self::Pictures => k == Kind::Picture,
            Self::Docs => matches!(
                k,
                Kind::Text
                    | Kind::Document
                    | Kind::Sheet
                    | Kind::Pdf
                    | Kind::Contact
                    | Kind::Calendar
            ),
        }
    }
}

/// A search.
pub struct Hunt {
    bytes: [u8; ROOM],
    end: usize,
    /// The next folder to walk, from here on in `bytes`.
    next: usize,
    /// The folder being walked.
    dir: Option<u32>,
    found: [u32; MOST],
    n: usize,
    words: Text<32>,
    only: Only,
    hidden: bool,
    /// Folders the card couldn't give whole.
    pub broken: u16,
    /// There was no room for more.
    pub cut: bool,
}

macro_rules! hunt_start {
    ($($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Hunt {
            bytes: @each 0,
            end: 0,
            next: 0,
            dir: None,
            found: @each 0,
            n: 0,
            words: Text::EMPTY,
            only: Only::All,
            hidden: false,
            broken: 0,
            cut: false,
        })
    };
}

impl Hunt {
    /// Nothing looked for, made in `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        hunt_start!(slot,)
    }

    /// Everything let go.
    pub fn stop(&mut self) {
        (self.end, self.next, self.n, self.dir) = (0, 0, 0, None);
        (self.broken, self.cut) = (0, false);
        self.words = Text::EMPTY;
    }

    /// `words` looked for in the folders `roots` open (the cards), from
    /// their start; or (true) gone on with, what is found already kept.
    pub fn look(
        &mut self,
        words: &[u8],
        only: Only,
        hidden: bool,
        roots: &[(Ticket, &[u8])],
    ) -> bool {
        let was = self.words;
        // (what holds the longer word is among what held the shorter one)
        let on = !was.is_empty()
            && !self.cut
            && only == self.only
            && hidden == self.hidden
            && words::find(words, was.get()).is_some();
        if on {
            self.words = Text::of(words);
            let mut n = 0;
            for i in 0..self.n {
                let at = self.found[i];
                if self
                    .at(at)
                    .is_some_and(|r| words::find(r.name, self.words.get()).is_some())
                {
                    self.found[n] = at;
                    n += 1;
                }
            }
            self.n = n;
            return true;
        }
        self.stop();
        (self.words, self.only, self.hidden) = (Text::of(words), only, hidden);
        if words.is_empty() {
            return false;
        }
        for (ticket, name) in roots {
            let r = Row {
                ticket: *ticket,
                size: 0,
                when: rp_app::door::When(0),
                attrs: rp_app::door::FOLDER,
                name,
            };
            self.keep(&r, TOP);
        }
        false
    }

    fn at(&self, at: u32) -> Option<Row<'_>> {
        Row::of(self.bytes.get(at as usize + LEAD..self.end)?)
    }

    fn keep(&mut self, r: &Row<'_>, dir: u32) -> Option<u32> {
        let at = self.end;
        let Some(n) = self.bytes.get_mut(at + LEAD..).and_then(|b| r.put(b)) else {
            self.cut = true;
            return None;
        };
        self.bytes[at..at + LEAD].copy_from_slice(&dir.to_le_bytes());
        self.end += LEAD + n;
        Some(at as u32)
    }

    /// The next folder to list, if one waits; its rows come by
    /// [`Self::take`].
    pub fn dir(&mut self) -> Option<Ticket> {
        while self.next < self.end {
            let at = self.next as u32;
            let r = self.at(at)?;
            let (n, folder, ticket) = (r.bytes(), r.folder(), r.ticket);
            self.next += LEAD + n;
            if folder {
                self.dir = Some(at);
                return Some(ticket);
            }
        }
        self.dir = None;
        None
    }

    /// Rows of the folder [`Self::dir`] gave: the folders kept to walk, what
    /// is looked for kept as found; whether that folder has more to ask for.
    pub fn take(&mut self, rows: Rows<'_>) -> bool {
        let Some(dir) = self.dir else { return false };
        let (more, broken) = (rows.more, rows.broken);
        self.broken += u16::from(broken);
        for r in rows {
            if r.hidden() && !self.hidden {
                continue;
            }
            let hit = self.only.takes(&r) && words::find(r.name, self.words.get()).is_some();
            if self.cut || !(hit || r.folder()) {
                continue;
            }
            if hit && self.n == MOST {
                self.cut = true;
                continue;
            }
            if let Some(at) = self.keep(&r, dir)
                && hit
            {
                self.found[self.n] = at;
                self.n += 1;
            }
        }
        if self.cut {
            self.next = self.end;
            return false;
        }
        more && !broken
    }

    /// The folder being walked couldn't be opened: on to the next.
    pub fn missed(&mut self) {
        self.broken += 1;
    }

    /// Whether it still walks.
    #[must_use]
    pub fn going(&self) -> bool {
        self.dir.is_some() || self.next < self.end
    }

    /// How many are found so far.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// Whether nothing is.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Found thing `i`.
    #[must_use]
    pub fn row(&self, i: usize) -> Option<Row<'_>> {
        self.at(*self.found[..self.n].get(i)?)
    }

    /// The folders found thing `i` lies in, the nearest first and its card
    /// last: each one's ticket and name.
    pub fn above(&self, i: usize) -> impl Iterator<Item = (Ticket, &[u8])> + '_ {
        let mut at = self.found[..self.n].get(i).copied().unwrap_or(TOP);
        core::iter::from_fn(move || {
            let lead = self.bytes.get(at as usize..at as usize + LEAD)?;
            at = u32::from_le_bytes(lead.try_into().ok()?);
            let r = self.at(at)?;
            Some((r.ticket, r.name))
        })
    }
}

const _: () = assert!(HEAD + LEAD < 64);
