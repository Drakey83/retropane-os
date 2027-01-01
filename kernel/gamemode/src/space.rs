//! What a frozen session's program saves (ADR-0043 rule 8, the pick of
//! 2026-12-25): it writes only in a space set aside on the card, and the
//! table here says what is there. The shell puts the files in place once the
//! program has ended, or at the next start.
//!
//! Rule 0. A file system of today keeps a journal and still replays it into
//! place; Windows Mobile writes over the old file and loses it with the
//! battery. Here the space is the journal: a page changed goes to a fresh
//! unit, and only then does the other of two tables name it, whole or not at
//! all. So the program's old saves stay as they are until its new ones are
//! complete, and the kernel needs to know nothing but the space's two ends.
//!
//! The program writes the space as it likes, so the table is **hostile**:
//! [`Table::read`] takes nothing from it that isn't inside the space, and no
//! name that leads out of the program's folder.
//!
//! The space is in units of [`UNIT`] bytes. The first [`TABLES`] units are
//! the two tables, [`TABLE_WORDS`] words each; the rest is files.

use core::str;

/// A unit, and a file's page.
pub const UNIT: u32 = 4096;
/// Words of one table at most.
pub const TABLE_WORDS: usize = 4096;
/// Units the two tables take.
pub const TABLES: u32 = 2 * (TABLE_WORDS as u32 * 4 / UNIT);
/// The space's most units: a run's place is 12 bits.
pub const UNITS_MOST: u32 = 4096;
/// A name's bytes at most.
pub const NAME_MOST: usize = 260;

const MAGIC: u32 = 0x5250_5356;
/// The head: magic, turn, words in all, entries, check.
const HEAD: usize = 5;
const CHECK: usize = 4;
/// An entry's own words before its name and runs: what and the name's
/// length, size, kept, runs.
const ENTRY: usize = 4;

/// What becomes of a name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// A file, of `size` bytes: its runs' pages, else the first `kept` bytes
    /// of the file there as it was, else zeros. (Never of another file: so
    /// putting it in place a second time, after a first cut short, gives the
    /// same file.)
    File {
        /// Its bytes.
        size: u32,
        /// See above.
        kept: u32,
    },
    /// A folder is made.
    Folder,
    /// The file there goes.
    Gone,
}

/// Pages from `page` on, in the space from `unit` on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Run {
    /// The file's page.
    pub page: u32,
    /// Where it is in the space.
    pub unit: u32,
    /// How many follow one another.
    pub n: u32,
}

/// The check over a table: FNV-1a a word at a time, its check word left out.
/// (Against a write cut short, not against the program.)
fn check(words: &[u32]) -> u32 {
    let mut h = 0x811C_9DC5_u32;
    for (i, &w) in words.iter().enumerate() {
        if i != CHECK {
            h = (h ^ w).wrapping_mul(0x0100_0193);
            h ^= h >> 15;
        }
    }
    h
}

/// Whether `name` stays in the folder it is taken from, and is one a card
/// can have: parts between single `/`s, none of them `.` or `..`.
#[must_use]
pub fn good_name(name: &str) -> bool {
    // (bytes, not letters: a third of the code in a program that has little
    // room; U+0080 to U+009F are control characters too)
    let name = name.as_bytes();
    !name.is_empty()
        && name.len() <= NAME_MOST
        && !name.windows(2).any(|w| w[0] == 0xC2 && w[1] < 0xA0)
        && name.split(|&b| b == b'/').all(|part| {
            !matches!(part.last(), None | Some(b'.' | b' '))
                && !part
                    .iter()
                    .any(|&b| b < 0x20 || b == 0x7F || b"\\:*?\"<>|".contains(&b))
        })
}

/// A table being written, in the caller's words.
pub struct Writer<'a> {
    words: &'a mut [u32],
    at: usize,
    entries: u32,
}

impl<'a> Writer<'a> {
    /// An empty one; `None`: no room for its head.
    pub fn new(words: &'a mut [u32]) -> Option<Self> {
        let most = words.len().min(TABLE_WORDS);
        let words = &mut words[..most];
        (most >= HEAD).then_some(Self {
            words,
            at: HEAD,
            entries: 0,
        })
    }

    /// Adds `name`. Whether it fitted.
    #[must_use]
    pub fn add(
        &mut self,
        name: &str,
        what: What,
        runs: impl ExactSizeIterator<Item = Run>,
    ) -> bool {
        let (kind, size, kept) = match what {
            What::File { size, kept } => (0, size, kept),
            What::Folder => (1, 0, 0),
            What::Gone => (2, 0, 0),
        };
        if name.len() > NAME_MOST {
            return false;
        }
        let n = runs.len();
        let all = ENTRY + name.len().div_ceil(4) + 2 * n;
        let Some(to) = self.words.get_mut(self.at..self.at + all) else {
            return false;
        };
        to[..ENTRY].copy_from_slice(&[kind << 30 | name.len() as u32, size, kept, n as u32]);
        let mut at = ENTRY;
        for four in name.as_bytes().chunks(4) {
            let mut w = [0; 4];
            w[..four.len()].copy_from_slice(four);
            to[at] = u32::from_le_bytes(w);
            at += 1;
        }
        for r in runs {
            (to[at], to[at + 1]) = (r.page, r.n << 16 | r.unit);
            at += 2;
        }
        self.at += all;
        self.entries += 1;
        true
    }

    /// The table finished as the `turn`th: its words.
    pub fn done(self, turn: u32) -> usize {
        self.words[..HEAD].copy_from_slice(&[MAGIC, turn, self.at as u32, self.entries, 0]);
        self.words[CHECK] = check(&self.words[..self.at]);
        self.at
    }
}

/// An entry read back.
#[derive(Clone, Copy)]
pub struct Entry<'a> {
    /// What becomes of it.
    pub what: What,
    name: ([u8; NAME_MOST], usize),
    runs: &'a [u32],
}

impl Entry<'_> {
    /// Its name, from the program's folder.
    #[must_use]
    pub fn name(&self) -> &str {
        str::from_utf8(&self.name.0[..self.name.1]).unwrap_or("")
    }

    /// Its runs, in the order of its pages.
    pub fn runs(&self) -> impl Iterator<Item = Run> {
        self.runs.as_chunks::<2>().0.iter().map(|&[page, w]| Run {
            page,
            unit: w & 0xFFFF,
            n: w >> 16,
        })
    }
}

/// A table read, every entry of it good.
#[derive(Clone, Copy, Debug)]
pub struct Table<'a> {
    words: &'a [u32],
    entries: u32,
    /// Which came later.
    pub turn: u32,
}

impl<'a> Table<'a> {
    /// The table in `words`, of a space of `units`; `None` if it isn't one,
    /// was cut short, or says anything that can't be so.
    #[must_use]
    pub fn read(words: &'a [u32], units: u32) -> Option<Self> {
        let &[MAGIC, turn, all, entries, sum] = words.first_chunk::<HEAD>()? else {
            return None;
        };
        let words = words.get(..all as usize).filter(|w| w.len() >= HEAD)?;
        if check(words) != sum {
            return None;
        }
        let t = Self {
            words,
            entries,
            turn,
        };
        let mut at = HEAD;
        for _ in 0..entries {
            let (e, next) = entry(words, at)?;
            if !fits(&e, units) {
                return None;
            }
            at = next;
        }
        (at == words.len()).then_some(t)
    }

    /// The later of two that is whole.
    #[must_use]
    pub fn latest(a: &'a [u32], b: &'a [u32], units: u32) -> Option<Self> {
        match (Self::read(a, units), Self::read(b, units)) {
            // (by the difference: the turn may come round)
            (Some(a), Some(b)) => Some(if a.turn.wrapping_sub(b.turn) as i32 > 0 {
                a
            } else {
                b
            }),
            (a, b) => a.or(b),
        }
    }

    /// Its entries.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'a>> {
        let (words, mut at) = (self.words, HEAD);
        (0..self.entries).map_while(move |_| {
            let (e, next) = entry(words, at)?;
            at = next;
            Some(e)
        })
    }
}

/// The entry at word `at`, and where the next is.
fn entry(words: &[u32], at: usize) -> Option<(Entry<'_>, usize)> {
    let head: &[u32; ENTRY] = words.get(at..)?.first_chunk()?;
    let &[w, size, kept, runs] = head;
    let what = match w >> 30 {
        0 => What::File { size, kept },
        1 => What::Folder,
        2 => What::Gone,
        _ => return None,
    };
    let mut at = at + ENTRY;
    let len = (w & !(3 << 30)) as usize;
    let mut name = ([0; NAME_MOST], len);
    let to = name.0.get_mut(..len)?;
    let from = words.get(at..at + len.div_ceil(4))?;
    for (four, w) in to.chunks_mut(4).zip(from) {
        four.copy_from_slice(&w.to_le_bytes()[..four.len()]);
    }
    at += from.len();
    let end = (runs as usize).checked_mul(2)?.checked_add(at)?;
    let runs = words.get(at..end)?;
    Some((Entry { what, name, runs }, end))
}

/// Whether all an entry says can be so.
fn fits(e: &Entry<'_>, units: u32) -> bool {
    let named = good_name(e.name());
    let What::File { size, kept } = e.what else {
        return named && e.runs.is_empty();
    };
    let mut next = 0;
    named
        && kept <= size
        && e.runs().all(|r| {
            let inside = r.n > 0
                && r.unit >= TABLES
                && r.unit + r.n <= units
                && r.page >= next
                && r.page
                    .checked_add(r.n)
                    .is_some_and(|end| end <= size.div_ceil(UNIT));
            next = r.page.wrapping_add(r.n);
            inside
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNS: [Run; 2] = [
        Run {
            page: 0,
            unit: TABLES,
            n: 2,
        },
        Run {
            page: 5,
            unit: 20,
            n: 1,
        },
    ];

    fn made(turn: u32) -> Vec<u32> {
        let mut w = vec![0; TABLE_WORDS];
        let mut t = Writer::new(&mut w).unwrap();
        let file = What::File {
            size: 6 * UNIT - 7,
            kept: 100 + turn % 50,
        };
        assert!(t.add("saves/game 1.sav", file, RUNS.into_iter()));
        assert!(t.add("new", file, [].into_iter()));
        assert!(t.add("saves/é", What::Folder, [].into_iter()));
        assert!(t.add("old", What::Gone, [].into_iter()));
        let n = t.done(turn);
        w.truncate(n);
        w
    }

    #[test]
    fn a_table_comes_back_as_it_was() {
        let w = made(3);
        let t = Table::read(&w, 21).unwrap();
        assert_eq!(t.turn, 3);
        let e: Vec<_> = t.entries().collect();
        assert_eq!(e.len(), 4);
        assert_eq!((e[0].name(), e[1].name()), ("saves/game 1.sav", "new"));
        assert_eq!(e[0].runs().collect::<Vec<_>>(), RUNS);
        assert_eq!((e[2].name(), e[2].what), ("saves/é", What::Folder));
        assert_eq!(e[3].what, What::Gone);
        assert!(Table::read(&w, 20).is_none(), "a run past the space");
    }

    #[test]
    fn a_write_cut_short_leaves_the_other() {
        let (a, b) = (made(8), made(9));
        assert_eq!(Table::latest(&a, &b, 21).unwrap().turn, 9);
        // (past the last word that differs, it is whole)
        let last = (0..b.len()).rfind(|&i| a[i] != b[i]).unwrap();
        assert!(last > HEAD);
        for cut in 0..=last {
            let mut torn = a.clone();
            torn[..cut].copy_from_slice(&b[..cut]);
            // (the slot it was written over held a still older one)
            let t = Table::latest(&a, &torn, 21).unwrap();
            assert!(t.turn == 8, "cut at {cut}");
        }
        let (a, b) = (made(u32::MAX), made(0));
        assert_eq!(Table::latest(&a, &b, 21).unwrap().turn, 0);
        assert!(Table::latest(&[], &[0; 9], 21).is_none());
    }

    #[test]
    fn no_name_leads_out_of_the_folder() {
        for good in ["a", "a/b c.d", "..a", ".cfg", "é/ü"] {
            assert!(good_name(good), "{good}");
        }
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            ".",
            "..",
            "a/../b",
            "../RPSYS/x",
            "a\\b",
            "c:x",
            "a*",
            "a\0",
            "a.",
            "a ",
            "a\n",
        ] {
            assert!(!good_name(bad), "{bad:?}");
            // and a table that has one is none, its check right
            let mut w = vec![0; 200];
            let mut t = Writer::new(&mut w).unwrap();
            assert!(t.add(bad, What::Folder, [].into_iter()));
            let n = t.done(1);
            assert!(Table::read(&w[..n], 99).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn nothing_a_hostile_table_says_panics_or_leads_outside() {
        let good = made(1);
        for at in 0..good.len() {
            for v in [
                0,
                1,
                0xFFF,
                0xFFFF,
                1 << 31,
                0xC000_0001,
                u32::MAX,
                good[at] + 1,
            ] {
                let mut w = good.clone();
                w[at] = v;
                // (as the program can: the check made right again)
                let all = (w[2] as usize).min(w.len());
                if all > CHECK {
                    w[CHECK] = check(&w[..all]);
                }
                let Some(t) = Table::read(&w, 21) else {
                    continue;
                };
                for e in t.entries() {
                    assert!(good_name(e.name()));
                    assert!(e.runs().all(|r| r.unit >= TABLES && r.unit + r.n <= 21));
                }
            }
        }
    }

    #[test]
    fn a_full_table_says_so() {
        let mut w = [0; HEAD + ENTRY + 1];
        let mut t = Writer::new(&mut w).unwrap();
        assert!(!t.add("longer", What::Gone, [].into_iter()));
        assert!(t.add("a", What::Gone, [].into_iter()));
        assert!(!t.add("b", What::Gone, [].into_iter()));
        let n = t.done(1);
        assert_eq!(Table::read(&w[..n], 99).unwrap().entries().count(), 1);
    }
}
