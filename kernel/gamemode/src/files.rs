//! The files a frozen session's program may read (ADR-0043 rule 8): a list
//! the shell makes before the freeze, each file's name and the card's blocks
//! it is in, which the kernel keeps and reads by.
//!
//! Rule 0. Windows Mobile keeps the whole file system up beside a game, and
//! a sandbox of today asks a broker process each time a file is opened. Here
//! nothing but the kernel runs beside the game, and it holds no file system:
//! the shell's has already found every block, so a read is a search of a few
//! words and one card command, and a file not on the list doesn't exist.
//!
//! The list is words, so it can lie in frames anywhere: the head, a record of
//! fixed length a file, then names and runs in the back. A file is asked for
//! by its record's number; nothing in the back (a name is the card's, any
//! bytes at all) is ever taken for a record.

/// Words of the head: the magic, the files, the words in all, what is
/// wanted of the run.
const HEAD: usize = 4;
/// Words of a record: size, time, name (bytes, and a folder's mark), where
/// the name is, where the runs are, how many, the blocks, the name's mark
/// ([`mark_of`]).
const RECORD: usize = 8;
const MAGIC: u32 = 0x5250_464C;
const FOLDER: u32 = 1 << 31;
/// A name's bytes at most.
pub const NAME_MOST: usize = 260;
const BLOCK: u32 = 512;

/// A name in one word, the case of A to Z left out, never 0: only names with
/// the same are worth reading to compare. Warcraft II asks for hundreds of
/// files that aren't there, each among 1,814: with every name read for each
/// it took 10 ms to say no on the X51v (2026-12-30).
#[must_use]
pub fn mark_of(name: &[u8]) -> u32 {
    let step = |h: u32, b: &u8| (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0193);
    name.iter().fold(0x811c_9dc5, step).max(1)
}

/// Gives a file's runs of blocks, first block and how many, in order; the
/// same each time it is asked.
pub type Runs<'a> = &'a mut dyn FnMut(&mut dyn FnMut(u32, u32));

/// Why a list couldn't be made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListError {
    /// Its memory is used up.
    Full,
    /// A name is empty or too long.
    Name,
    /// A file's runs don't hold its size, or a run is empty or past the end
    /// of any card.
    Runs,
}

/// A list being made, in the caller's words. The back fills from the end
/// down, and is counted from there, so closing the gap moves no number.
pub struct Maker<'a> {
    words: &'a mut [u32],
    files: usize,
    back: usize,
    /// What is wanted of the run ([`SHOW_FPS`]).
    pub wants: u32,
}

/// Wanted of a run: its frames a second on its picture.
pub const SHOW_FPS: u32 = 1;
/// With [`SHOW_FPS`]: at the picture's top left, not its top right.
pub const FPS_AT_LEFT: u32 = 2;
/// Which of the list's words says what is wanted.
pub const WANTS_AT: usize = 3;

impl<'a> Maker<'a> {
    /// An empty one.
    pub fn new(words: &'a mut [u32]) -> Result<Self, ListError> {
        if words.len() < HEAD {
            return Err(ListError::Full);
        }
        Ok(Self {
            words,
            files: 0,
            back: 0,
            wants: 0,
        })
    }

    fn room(&mut self, front: usize, n: usize) -> Result<usize, ListError> {
        let back = self.back + n;
        if front + back > self.words.len() {
            return Err(ListError::Full);
        }
        self.back = back;
        Ok(self.words.len() - back)
    }

    /// A folder.
    pub fn folder(&mut self, name: &str, time: u32) -> Result<(), ListError> {
        self.add(name, 0, time, FOLDER, &mut |_| {})
    }

    /// A file of `size` bytes, its blocks what `runs` gives in order (each a
    /// first block and how many). A file that can't be added leaves the
    /// list as it was.
    pub fn file(
        &mut self,
        name: &str,
        size: u32,
        time: u32,
        runs: Runs<'_>,
    ) -> Result<(), ListError> {
        self.add(name, size, time, 0, runs)
    }

    fn add(
        &mut self,
        name: &str,
        size: u32,
        time: u32,
        mark: u32,
        runs: Runs<'_>,
    ) -> Result<(), ListError> {
        let was = self.back;
        let r = self.try_add(name, size, time, mark, runs);
        if r.is_err() {
            self.back = was;
        }
        r
    }

    fn try_add(
        &mut self,
        name: &str,
        size: u32,
        time: u32,
        mark: u32,
        runs: Runs<'_>,
    ) -> Result<(), ListError> {
        if name.is_empty() || name.len() > NAME_MOST {
            return Err(ListError::Name);
        }
        let front = HEAD + (self.files + 1) * RECORD;
        let at = self.room(front, name.len().div_ceil(4))?;
        for (w, b) in self.words[at..].iter_mut().zip(name.as_bytes().chunks(4)) {
            let mut four = [0; 4];
            four[..b.len()].copy_from_slice(b);
            *w = u32::from_le_bytes(four);
        }
        let name_at = self.back;
        // The runs, the first the furthest back: each the file's block it
        // starts at and the card's.
        let first = self.back;
        let (mut blocks, mut next, mut bad) = (0u32, None, None);
        runs(&mut |lba, n| {
            if bad.is_some() {
                return;
            }
            let (Some(end), Some(all), true) = (lba.checked_add(n), blocks.checked_add(n), n > 0)
            else {
                bad = Some(ListError::Runs);
                return;
            };
            if next != Some(lba) {
                match self.room(front, 2) {
                    Ok(at) => (self.words[at], self.words[at + 1]) = (blocks, lba),
                    Err(e) => bad = Some(e),
                }
            }
            (blocks, next) = (all, Some(end));
        });
        if let Some(e) = bad {
            return Err(e);
        }
        if blocks < size.div_ceil(BLOCK) {
            return Err(ListError::Runs);
        }
        let record = [
            size,
            time,
            name.len() as u32 | mark,
            name_at as u32,
            first as u32,
            ((self.back - first) / 2) as u32,
            blocks,
            mark_of(name.as_bytes()),
        ];
        self.words[front - RECORD..front].copy_from_slice(&record);
        self.files += 1;
        Ok(())
    }

    /// The list closed up: its words, from the first.
    pub fn done(self) -> usize {
        let front = HEAD + self.files * RECORD;
        let n = front + self.back;
        let from = self.words.len() - self.back;
        self.words.copy_within(from.., front);
        self.words[..HEAD].copy_from_slice(&[MAGIC, self.files as u32, n as u32, self.wants]);
        n
    }
}

/// A file or folder of the list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct File {
    /// Its bytes; 0 for a folder.
    pub size: u32,
    /// As the card's directory has it: the date above, the time below.
    pub time: u32,
    /// A folder: it has a name and a time only.
    pub folder: bool,
    name: (usize, usize),
    runs: (usize, usize),
    blocks: u32,
}

/// A list made by [`Maker`], read a word at a time from wherever it lies.
pub struct List<F> {
    word: F,
    files: usize,
    all: usize,
}

impl<F: Fn(usize) -> Option<u32>> List<F> {
    /// The list `word` gives the words of; `None` if it isn't one.
    pub fn new(word: F) -> Option<Self> {
        let (files, all) = (word(1)? as usize, word(2)? as usize);
        let fits = files.checked_mul(RECORD)?.checked_add(HEAD)? <= all;
        (word(0)? == MAGIC && fits).then_some(Self { word, files, all })
    }

    /// How many files and folders.
    pub fn files(&self) -> usize {
        self.files
    }

    /// The `k`th.
    pub fn file(&self, k: usize) -> Option<File> {
        if k >= self.files {
            return None;
        }
        let at = HEAD + k * RECORD;
        let w = |i: usize| (self.word)(at + i);
        let name = w(2)?;
        Some(File {
            size: w(0)?,
            time: w(1)?,
            folder: name & FOLDER != 0,
            name: (w(3)? as usize, (name & !FOLDER) as usize),
            runs: (w(4)? as usize, w(5)? as usize),
            blocks: w(6)?,
        })
    }

    /// The first entry from `from` on that may have a name of this
    /// [`mark_of`] (an older list has none, and any may be it).
    pub fn marked(&self, mark: u32, from: usize) -> Option<usize> {
        (from..self.files).find(|k| {
            let is = (self.word)(HEAD + k * RECORD + 7);
            matches!(is, Some(m) if m == mark || m == 0)
        })
    }

    /// The name of `f` into `out`: how much of it.
    pub fn name<'b>(&self, f: &File, out: &'b mut [u8; NAME_MOST]) -> Option<&'b [u8]> {
        let (back, len) = f.name;
        let at = self.all.checked_sub(back)?;
        let to = out.get_mut(..len)?;
        for (i, four) in to.chunks_mut(4).enumerate() {
            let w = (self.word)(at + i)?.to_le_bytes();
            four.copy_from_slice(&w[..four.len()]);
        }
        Some(to)
    }

    /// Where block `block` of `f` is on the card, and how many from there
    /// follow one another; `None` past the file's end.
    pub fn place(&self, f: &File, block: u32) -> Option<(u32, u32)> {
        if block >= f.size.div_ceil(BLOCK) {
            return None;
        }
        let (first, n) = f.runs;
        let run = |k: usize| {
            let at = self.all.checked_sub(first + 2 * (k + 1))?;
            Some(((self.word)(at)?, (self.word)(at + 1)?))
        };
        // The last run that starts at or before it.
        let (mut lo, mut hi) = (0, n);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if run(mid)?.0 <= block {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (from, lba) = run(lo)?;
        let end = if lo + 1 < n { run(lo + 1)?.0 } else { f.blocks };
        let end = end.min(f.size.div_ceil(BLOCK));
        Some((
            lba.checked_add(block.checked_sub(from)?)?,
            end.checked_sub(block).filter(|&n| n > 0)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(words: &mut [u32], f: impl FnOnce(&mut Maker<'_>)) -> Vec<u32> {
        let mut m = Maker::new(words).unwrap();
        f(&mut m);
        let n = m.done();
        words[..n].to_vec()
    }

    #[test]
    fn a_file_is_found_block_by_block() {
        let mut room = [0; 200];
        let l = made(&mut room, |m| {
            m.folder("maps", 7).unwrap();
            m.file("maps/a b.bsp", 512 * 9 + 1, 8, &mut |r| {
                r(100, 4);
                r(104, 2); // follows on: one run
                r(50, 3);
                r(900, 8); // a cluster's slack past the end
            })
            .unwrap();
            m.file("empty", 0, 9, &mut |_| {}).unwrap();
        });
        let l = List::new(|i| l.get(i).copied()).unwrap();
        assert_eq!(l.files(), 3);
        let mut name = [0; NAME_MOST];
        let f = l.file(0).unwrap();
        assert!(f.folder && f.time == 7);
        assert_eq!(l.name(&f, &mut name).unwrap(), b"maps");
        assert_eq!(l.place(&f, 0), None);
        let f = l.file(1).unwrap();
        assert!(!f.folder && f.size == 512 * 9 + 1);
        assert_eq!(l.name(&f, &mut name).unwrap(), b"maps/a b.bsp");
        let want = [
            (100, 6),
            (101, 5),
            (102, 4),
            (103, 3),
            (104, 2),
            (105, 1),
            (50, 3),
            (51, 2),
            (52, 1),
            (900, 1),
        ];
        for (b, w) in want.iter().enumerate() {
            assert_eq!(l.place(&f, b as u32), Some(*w), "block {b}");
        }
        assert_eq!(l.place(&f, 10), None);
        assert_eq!(l.place(&l.file(2).unwrap(), 0), None);
        assert!(l.file(3).is_none());
    }

    #[test]
    fn what_does_not_fit_leaves_the_list_as_it_was() {
        let mut room = [0; HEAD + 2 * RECORD + 6];
        let l = made(&mut room, |m| {
            m.file("a", 512, 0, &mut |r| r(1, 1)).unwrap();
            let e = m.file("b", 2048, 0, &mut |r| {
                r(1, 1);
                r(9, 1);
                r(4, 2);
            });
            assert_eq!(e, Err(ListError::Full));
            // its runs don't hold it; an empty one; past any card
            assert_eq!(m.file("b", 513, 0, &mut |r| r(1, 1)), Err(ListError::Runs));
            assert_eq!(m.file("b", 0, 0, &mut |r| r(1, 0)), Err(ListError::Runs));
            assert_eq!(m.file("b", 0, 0, &mut |r| r(!0, 2)), Err(ListError::Runs));
            assert_eq!(m.folder("", 0), Err(ListError::Name));
            assert_eq!(m.folder(&"n".repeat(261), 0), Err(ListError::Name));
        });
        let l = List::new(|i| l.get(i).copied()).unwrap();
        assert_eq!(l.files(), 1);
        assert_eq!(l.place(&l.file(0).unwrap(), 0), Some((1, 1)));
    }

    #[test]
    fn what_is_no_list_is_refused_and_a_cut_one_never_panics() {
        assert!(List::new(|_| Some(0)).is_none());
        assert!(List::new(|_| None).is_none());
        let mut room = [0; 64];
        let l = made(&mut room, |m| {
            m.file("name", 5000, 0, &mut |r| {
                r(5, 5);
                r(50, 5);
            })
            .unwrap();
        });
        for cut in 0..l.len() {
            for wrong in [0, 1, !0, 1 << 31] {
                let mut bad = l.clone();
                bad[cut] = wrong;
                let Some(l) = List::new(|i| bad.get(i).copied()) else {
                    continue;
                };
                if let Some(f) = l.file(0) {
                    let _ = l.name(&f, &mut [0; NAME_MOST]);
                    let _ = l.place(&f, 6);
                }
            }
        }
    }
}
