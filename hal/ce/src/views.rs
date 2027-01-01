//! Long files opened as memory, a piece at a time (ADR-0043 rule 8): what a
//! program touches is brought in, and what it hasn't used for longest goes
//! back to its file when memory runs short. So a program may open more than
//! the Axim has, as its author counted on Windows Mobile doing for it.
//!
//! Rule 0. Windows Mobile brings a view in 4 KiB at a time, each a fault, a
//! trip to the file system's process and a read of its own, and one entry of
//! the processor's 32 for every 4 KiB after. Here a piece is 64 KiB: one
//! read, one entry. A part of the file nothing was ever written to is known
//! to be zeros and not read at all, and is given with the right to write, so
//! it costs one fault where a careful system takes two. The processor can't
//! say what was used lately, so the oldest pieces are set aside first, still
//! whole: one touched there comes back for a fault alone, and only one that
//! wasn't is given up, those that needn't be written before those that must.

use alloc::vec::Vec;

/// A piece.
pub const STEP: u32 = 64 << 10;
/// None.
const NONE: u16 = u16::MAX;

/// A view, as the caller knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// Its file.
    pub file: u32,
    /// Where in the file it starts.
    pub from: u32,
    /// How long it is.
    pub len: u32,
    /// The program may write it.
    pub write: bool,
}

/// What the pieces are kept with: the kernel's calls, the files and the heap
/// on the device.
pub trait Store {
    /// Memory for one more piece, on a [`STEP`]; `must`: even the last there
    /// is.
    fn more(&mut self, must: bool) -> Option<u32>;
    /// `n` bytes of `file` from `from` into the piece at `memory`, zeros
    /// after them; `Some(false)`: the file has nothing there, all zeros.
    fn read(&mut self, file: u32, from: u32, memory: u32, n: u32) -> Option<bool>;
    /// Whether the piece at `memory` is all zeros and so is its part of
    /// `file`, never written: there is nothing to keep.
    fn nothing(&mut self, file: u32, from: u32, memory: u32, n: u32) -> bool;
    /// The other way.
    fn write(&mut self, file: u32, from: u32, memory: u32, n: u32) -> bool;
    /// The piece at `memory` is at `at` for the program, to write or not.
    fn put(&mut self, at: u32, memory: u32, write: bool) -> bool;
    /// It is there no more.
    fn take(&mut self, at: u32);
}

/// What became of a touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    /// It is there now: again.
    Again,
    /// A file is being read into it: again, a little later.
    Later,
    /// No view's, or not the program's to do.
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    /// Nobody's.
    Free,
    /// Where the program reaches it.
    In,
    /// Whole, but not reached: the next to go.
    Aside,
    /// A file is being read into it, or it is written to one.
    Held,
}

#[derive(Clone, Copy, Debug)]
struct Piece {
    memory: u32,
    /// Where the program has it.
    at: u32,
    is: Is,
    /// The program wrote it since its file had it.
    owed: bool,
    /// When it came to be what it is.
    since: u32,
}

struct View {
    at: u32,
    span: Span,
    /// Its pieces' places in the pool.
    pieces: Vec<u16>,
    /// Something of it came from the file, or went there.
    kept: bool,
}

/// Every view and the memory they share.
pub struct Views {
    window: (u32, u32),
    views: Vec<View>,
    pool: Vec<Piece>,
    now: u32,
    /// A file took no more: what is owed stays in memory.
    full: bool,
    /// Pieces brought in, and pieces put out.
    pub moved: (u32, u32),
}

impl Views {
    /// None, in the window from `.0` to `.1`.
    #[must_use]
    pub const fn new(window: (u32, u32)) -> Self {
        Self {
            window,
            views: Vec::new(),
            pool: Vec::new(),
            now: 0,
            full: false,
            moved: (0, 0),
        }
    }

    /// A place for `span`, nothing of it in memory yet. A piece is left
    /// empty after each, so a program that runs over its view's end is
    /// caught as on Windows Mobile.
    pub fn open(&mut self, span: Span) -> Option<u32> {
        let n = span.len.div_ceil(STEP);
        let long = n.checked_add(1)?.checked_mul(STEP)?;
        let mut at = self.window.0;
        while let Some(v) = self
            .views
            .iter()
            .find(|v| at < v.end() + STEP && v.at < at.saturating_add(long))
        {
            at = v.end() + STEP;
        }
        if n == 0 || at.checked_add(long)? > self.window.1 {
            return None;
        }
        let mut pieces = Vec::new();
        pieces.try_reserve_exact(n as usize).ok()?;
        pieces.resize(n as usize, NONE);
        self.views.try_reserve(1).ok()?;
        self.views.push(View {
            at,
            span,
            pieces,
            kept: false,
        });
        Some(at)
    }

    /// The view `at` is in, and which of its pieces.
    fn find(&self, at: u32) -> Option<(usize, usize)> {
        let k = self
            .views
            .iter()
            .position(|v| at >= v.at && at - v.at < v.span.len)?;
        Some((k, ((at - self.views[k].at) / STEP) as usize))
    }

    /// Whether `at` is in one.
    #[must_use]
    pub fn has(&self, at: u32) -> bool {
        self.find(at).is_some()
    }

    fn at(&self, at: u32) -> Option<(usize, usize, Option<usize>)> {
        let (v, k) = self.find(at)?;
        let p = self.views[v].pieces[k];
        Some((v, k, (p != NONE).then_some(usize::from(p))))
    }

    fn set(&mut self, p: usize, is: Is) {
        self.now = self.now.wrapping_add(1);
        self.pool[p].is = is;
        self.pool[p].since = self.now;
    }

    /// The oldest of those `f` says, by when they came to be so.
    fn oldest(&self, f: impl Fn(&Piece) -> bool) -> Option<usize> {
        let age = |p: &Piece| core::cmp::Reverse(self.now.wrapping_sub(p.since));
        let all = self.pool.iter().enumerate();
        all.filter(|(_, p)| f(p))
            .min_by_key(|(_, p)| age(p))
            .map(|(k, _)| k)
    }

    /// Whether what piece `p` owes its file is there now.
    fn pay(&mut self, s: &mut impl Store, p: usize) -> bool {
        let Piece {
            memory, at, owed, ..
        } = self.pool[p];
        if !owed {
            return true;
        }
        let Some((v, k)) = self.find(at) else {
            return false;
        };
        let (span, off) = (self.views[v].span, k as u32 * STEP);
        let n = STEP.min(span.len - off);
        // (Quake 3 clears its 80 MB as it starts: none of that is written)
        if s.nothing(span.file, span.from + off, memory, n) {
            self.pool[p].owed = false;
            return true;
        }
        let done = s.write(span.file, span.from + off, memory, n);
        if done {
            self.pool[p].owed = false;
            self.views[v].kept = true;
            self.moved.1 += 1;
        }
        done
    }

    /// A piece of memory with nothing in it.
    fn room(&mut self, s: &mut impl Store) -> Option<usize> {
        if let Some(p) = self.pool.iter().position(|p| p.is == Is::Free) {
            return Some(p);
        }
        if let Some(p) = self.grow(s, false) {
            return Some(p);
        }
        // An eighth of what is in is set aside, so what is used comes back
        // from there before its turn.
        let aside = |v: &Self| v.pool.iter().filter(|p| p.is == Is::Aside).count();
        for _ in aside(self)..(self.pool.len() / 8).max(1) {
            let Some(p) = self.oldest(|p| p.is == Is::In) else {
                break;
            };
            s.take(self.pool[p].at);
            self.set(p, Is::Aside);
        }
        let mut gone = self.oldest(|p| p.is == Is::Aside && !p.owed);
        if gone.is_none() && !self.full {
            gone = self.oldest(|p| p.is == Is::Aside);
            if let Some(p) = gone
                && !self.pay(s, p)
            {
                self.full = true;
                gone = None;
            }
        }
        if gone.is_none() && self.full {
            // Nothing can be written: whatever needn't be, wherever it is.
            gone = self.oldest(|p| p.is == Is::In && !p.owed);
            if let Some(p) = gone {
                s.take(self.pool[p].at);
            }
        }
        let Some(p) = gone else {
            return self.grow(s, true);
        };
        self.forget(p);
        Some(p)
    }

    fn grow(&mut self, s: &mut impl Store, must: bool) -> Option<usize> {
        let p = self.pool.len();
        if p >= usize::from(NONE) {
            return None;
        }
        self.pool.try_reserve(1).ok()?;
        self.pool.push(Piece {
            memory: s.more(must)?,
            at: 0,
            is: Is::Free,
            owed: false,
            since: 0,
        });
        Some(p)
    }

    /// Piece `p` is nobody's, and its view knows.
    fn forget(&mut self, p: usize) {
        if let Some((v, k)) = self.find(self.pool[p].at) {
            self.views[v].pieces[k] = NONE;
        }
        self.pool[p].is = Is::Free;
        self.pool[p].owed = false;
    }

    /// Piece `k` of view `v` in memory, not reached yet; which.
    fn bring(&mut self, s: &mut impl Store, v: usize, k: usize) -> Option<usize> {
        let p = self.room(s)?;
        let off = k as u32 * STEP;
        let (span, at) = (self.views[v].span, self.views[v].at + off);
        let n = STEP.min(span.len - off);
        let had = s.read(span.file, span.from + off, self.pool[p].memory, n)?;
        self.moved.0 += 1;
        self.views[v].kept |= had;
        self.views[v].pieces[k] = p as u16;
        self.pool[p].at = at;
        // (zeros the program may write are taken as written: what else are
        // they for)
        self.pool[p].owed = !had && span.write;
        self.set(p, Is::Aside);
        Some(p)
    }

    /// The program touched `at`; `refused`: something is there, and it may
    /// not write it.
    pub fn touch(&mut self, s: &mut impl Store, at: u32, refused: bool) -> Touch {
        let Some((v, k, p)) = self.at(at) else {
            return Touch::No;
        };
        let write = self.views[v].span.write;
        if refused && !write {
            return Touch::No;
        }
        let p = match p {
            Some(p) => match self.pool[p].is {
                Is::Held => return Touch::Later,
                // (another thread's touch brought it)
                Is::In if !refused => return Touch::Again,
                _ => p,
            },
            None => match self.bring(s, v, k) {
                Some(p) => p,
                None => return Touch::No,
            },
        };
        self.pool[p].owed |= refused;
        let Piece {
            memory, at, owed, ..
        } = self.pool[p];
        if !s.put(at, memory, owed) {
            return Touch::No;
        }
        self.set(p, Is::In);
        Touch::Again
    }

    /// The memory itself behind `at`, and how much of it follows, for the
    /// kernel to read a file into (`into`) or write one from: no program
    /// reaches it until [`Self::done`]. `Err`: how the touch ended.
    ///
    /// # Errors
    /// [`Touch::No`], [`Touch::Later`].
    pub fn hold(&mut self, s: &mut impl Store, at: u32, into: bool) -> Result<(u32, u32), Touch> {
        let (v, k, p) = self.at(at).ok_or(Touch::No)?;
        let span = self.views[v].span;
        if into && !span.write {
            return Err(Touch::No);
        }
        let p = match p {
            Some(p) if self.pool[p].is == Is::Held => return Err(Touch::Later),
            Some(p) => p,
            None => self.bring(s, v, k).ok_or(Touch::No)?,
        };
        if self.pool[p].is == Is::In {
            s.take(self.pool[p].at);
        }
        self.pool[p].owed |= into;
        self.set(p, Is::Held);
        let off = (at - self.views[v].at) % STEP;
        let end = STEP.min(span.len - k as u32 * STEP);
        Ok((self.pool[p].memory + off, end - off))
    }

    /// The kernel is done with what [`Self::hold`] gave for `at`.
    pub fn done(&mut self, at: u32) {
        if let Some((_, _, Some(p))) = self.at(at) {
            self.set(p, Is::Aside);
        }
    }

    /// What the program wrote in the view at `at` is in its file; whether
    /// all of it is.
    pub fn flush(&mut self, s: &mut impl Store, at: u32) -> bool {
        let Some((v, _)) = self.find(at) else {
            return false;
        };
        let mut all = true;
        for k in 0..self.views[v].pieces.len() {
            let p = usize::from(self.views[v].pieces[k]);
            if p == usize::from(NONE) || !self.pool[p].owed {
                continue;
            }
            if self.pool[p].is == Is::In {
                s.take(self.pool[p].at);
                self.set(p, Is::Aside);
            }
            all &= self.pay(s, p);
        }
        all
    }

    /// How much of the view at `at` its file hasn't, and whether the file
    /// ever had anything of it.
    #[must_use]
    pub fn owes(&self, at: u32) -> (u32, bool) {
        let Some((v, _)) = self.find(at) else {
            return (0, true);
        };
        let v = &self.views[v];
        let owed = |&&p: &&u16| p != NONE && self.pool[usize::from(p)].owed;
        (v.pieces.iter().filter(owed).count() as u32 * STEP, v.kept)
    }

    /// The view at `at` ends, and what its file hasn't is lost. Whether it
    /// was the last: the memory is nobody's then.
    pub fn close(&mut self, s: &mut impl Store, at: u32) -> bool {
        if let Some((v, _)) = self.find(at) {
            for k in 0..self.views[v].pieces.len() {
                let p = usize::from(self.views[v].pieces[k]);
                if p != usize::from(NONE) {
                    if self.pool[p].is == Is::In {
                        s.take(self.pool[p].at);
                    }
                    self.forget(p);
                }
            }
            self.views.swap_remove(v);
            self.full = false;
        }
        if self.views.is_empty() {
            self.pool = Vec::new();
        }
        self.views.is_empty()
    }
}

impl View {
    /// The first piece's place past it.
    fn end(&self) -> u32 {
        self.at + self.pieces.len() as u32 * STEP
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const LO: u32 = 0x4400_0000;
    const HI: u32 = 0x5400_0000;

    /// A machine with `most` pieces of memory: a word stands for a piece.
    #[derive(Default)]
    struct Fake {
        most: usize,
        spare: usize,
        memory: Vec<u32>,
        files: HashMap<(u32, u32), u32>,
        seen: HashMap<u32, (usize, bool)>,
        read_only: bool,
        writes: usize,
        reads: usize,
    }

    impl Store for Fake {
        fn more(&mut self, must: bool) -> Option<u32> {
            let most = self.most + if must { self.spare } else { 0 };
            if self.memory.len() >= most {
                return None;
            }
            self.memory.push(0xDEAD);
            Some((self.memory.len() as u32 - 1) * STEP)
        }
        fn read(&mut self, file: u32, from: u32, memory: u32, _: u32) -> Option<bool> {
            let had = self.files.get(&(file, from)).copied();
            self.memory[(memory / STEP) as usize] = had.unwrap_or(0);
            self.reads += usize::from(had.is_some());
            Some(had.is_some())
        }
        fn nothing(&mut self, file: u32, from: u32, memory: u32, _: u32) -> bool {
            self.memory[(memory / STEP) as usize] == 0 && !self.files.contains_key(&(file, from))
        }
        fn write(&mut self, file: u32, from: u32, memory: u32, _: u32) -> bool {
            assert!(
                !self.seen.values().any(|s| s.0 == (memory / STEP) as usize),
                "written while the program reaches it"
            );
            if self.read_only {
                return false;
            }
            self.writes += 1;
            self.files
                .insert((file, from), self.memory[(memory / STEP) as usize]);
            true
        }
        fn put(&mut self, at: u32, memory: u32, write: bool) -> bool {
            let m = (memory / STEP) as usize;
            assert!(self.seen.iter().all(|(&a, s)| a == at || s.0 != m));
            self.seen.insert(at, (m, write));
            true
        }
        fn take(&mut self, at: u32) {
            assert!(self.seen.remove(&at).is_some(), "taken twice");
        }
    }

    /// The program's load or store at `at`, as the processor would have it.
    fn access(v: &mut Views, f: &mut Fake, at: u32, put: Option<u32>) -> Option<u32> {
        for _ in 0..3 {
            let refused = match f.seen.get(&(at - at % STEP)) {
                Some(&(m, write)) if put.is_none() || write => {
                    if let Some(x) = put {
                        f.memory[m] = x;
                    }
                    return Some(f.memory[m]);
                }
                Some(_) => true,
                None => false,
            };
            if v.touch(f, at, refused) != Touch::Again {
                return None;
            }
        }
        panic!("the same touch faults for ever");
    }

    #[test]
    fn cleared_memory_costs_the_card_nothing() {
        let mut v = Views::new((LO, HI));
        let mut f = Fake {
            most: 8,
            ..Fake::default()
        };
        // (no card at all to write to)
        f.read_only = true;
        let at = v.open(span(1, 100, true)).unwrap();
        for k in 0..100 {
            assert!(access(&mut v, &mut f, at + k * STEP, Some(0)).is_some());
        }
        assert_eq!(f.writes, 0);
        f.read_only = false;
        // what is something still goes, and comes back
        access(&mut v, &mut f, at, Some(7)).unwrap();
        for k in 1..100 {
            access(&mut v, &mut f, at + k * STEP, Some(0)).unwrap();
        }
        assert_eq!(f.writes, 1);
        assert_eq!(access(&mut v, &mut f, at, None), Some(7));
    }

    fn span(file: u32, pieces: u32, write: bool) -> Span {
        Span {
            file,
            from: 0,
            len: pieces * STEP,
            write,
        }
    }

    #[test]
    fn more_than_there_is_memory_for_keeps_every_word() {
        let mut f = Fake {
            most: 40,
            ..Fake::default()
        };
        let mut v = Views::new((LO, HI));
        let a = v.open(span(1, 640, true)).unwrap();
        let b = v.open(span(2, 640, true)).unwrap();
        assert!(b >= a + 641 * STEP, "a piece between them");
        let mut model = HashMap::new();
        let mut x = 12345u32;
        for n in 0..60_000u32 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let r = x >> 8;
            // (most of it near one place that moves, as programs do)
            let near = (n / 200 * 7 + r % 24) % 640;
            let k = if r & 0x700 == 0 { r % 640 } else { near };
            let at = if r & 0x1000 == 0 { a } else { b } + k * STEP + r % STEP;
            let at = at - at % 4;
            let place = at - at % STEP;
            if r & 0x6000 == 0 {
                assert_eq!(access(&mut v, &mut f, at, Some(n)), Some(n));
                model.insert(place, n);
            } else {
                let want = model.get(&place).copied().unwrap_or(0);
                assert_eq!(access(&mut v, &mut f, at, None), Some(want));
            }
        }
        assert!(f.memory.len() <= 40 && f.writes > 0 && f.reads > 0);
        // Its end: the file has all of it.
        assert!(v.flush(&mut f, a) && v.flush(&mut f, b));
        assert_eq!(v.owes(a), (0, true));
        for (&at, &n) in &model {
            let (file, base) = if at >= b { (2, b) } else { (1, a) };
            assert_eq!(f.files.get(&(file, at - base)), Some(&n));
        }
        assert!(!v.close(&mut f, a) && v.close(&mut f, b));
        assert!(f.seen.is_empty());
    }

    #[test]
    fn what_is_used_stays_and_a_long_walk_past_it_costs_it_no_reads() {
        let mut f = Fake {
            most: 32,
            ..Fake::default()
        };
        for k in 0..400 {
            f.files.insert((1, k * STEP), k + 1);
        }
        let mut v = Views::new((LO, HI));
        let a = v.open(span(1, 400, false)).unwrap();
        for k in 0..400 {
            assert_eq!(access(&mut v, &mut f, a + k * STEP, None), Some(k + 1));
            assert_eq!(access(&mut v, &mut f, a, None), Some(1));
        }
        // (once more, where the memory first ran out: none was aside yet)
        assert!(f.reads <= 401, "each once, the one in use too: {}", f.reads);
        assert_eq!(f.writes, 0);
        // Only to be read: a store is the program's own fault.
        assert_eq!(access(&mut v, &mut f, a, Some(9)), None);
        assert_eq!(access(&mut v, &mut f, a + 400 * STEP, None), None);
    }

    #[test]
    fn a_card_that_takes_nothing_loses_nothing() {
        let mut f = Fake {
            most: 8,
            spare: 4,
            read_only: true,
            ..Fake::default()
        };
        let mut v = Views::new((LO, HI));
        let a = v.open(span(1, 64, true)).unwrap();
        for k in 0..12 {
            assert_eq!(
                access(&mut v, &mut f, a + k * STEP, Some(k + 50)),
                Some(k + 50),
                "the spare too"
            );
        }
        assert_eq!(access(&mut v, &mut f, a + 12 * STEP, Some(1)), None);
        for k in 0..12 {
            assert_eq!(access(&mut v, &mut f, a + k * STEP, None), Some(k + 50));
        }
        assert_eq!(v.owes(a), (12 * STEP, false));
        assert!(!v.flush(&mut f, a), "said, not hidden");
    }

    #[test]
    fn a_file_is_read_straight_into_one() {
        let mut f = Fake {
            most: 8,
            ..Fake::default()
        };
        let mut v = Views::new((LO, HI));
        let s = Span {
            len: 2 * STEP + 100,
            ..span(1, 0, true)
        };
        let a = v.open(s).unwrap();
        assert_eq!(access(&mut v, &mut f, a, Some(7)), Some(7));
        let (m, n) = v.hold(&mut f, a + 16, true).unwrap();
        assert_eq!((m % STEP, n), (16, STEP - 16));
        assert_eq!(v.touch(&mut f, a, false), Touch::Later);
        assert_eq!(v.hold(&mut f, a, false), Err(Touch::Later));
        f.memory[(m / STEP) as usize] = 8;
        v.done(a + 16);
        assert_eq!(access(&mut v, &mut f, a, None), Some(8));
        // Its last piece is as long as the view is.
        assert_eq!(v.hold(&mut f, a + 2 * STEP + 40, false).unwrap().1, 60);
        assert_eq!(v.hold(&mut f, a + 2 * STEP + 100, false), Err(Touch::No));
    }

    #[test]
    fn places_are_given_again_and_the_window_ends() {
        let mut f = Fake::default();
        let mut v = Views::new((LO, LO + 10 * STEP));
        let a = v.open(span(1, 3, true)).unwrap();
        let b = v.open(span(1, 3, true)).unwrap();
        assert_eq!((a, b), (LO, LO + 4 * STEP));
        assert!(v.open(span(1, 2, true)).is_none());
        assert!(v.open(span(1, 0, true)).is_none());
        assert!(v.open(span(1, 0xFFFF, true)).is_none());
        let c = v.open(span(1, 1, true)).unwrap();
        assert_eq!(c, LO + 8 * STEP);
        assert!(!v.close(&mut f, a));
        assert_eq!(v.open(span(1, 2, true)), Some(LO));
    }
}
