//! Stores kept in the CPU's RAM while the 3D core reads 2700G memory (R824).
//!
//! [`Held`] stands in front of a [`LocalMem`]: between
//! [`hold`](LocalMem:hold) and [`unhold`](LocalMem:unhold) each store is
//! kept in RAM, in order, and the 2700G's memory isn't touched;
//! [`release`](LocalMem:release) stores them all. So the next frame's
//! objects, lists and region array are worked out while the core draws from
//! the last frame's. Between `unhold` and `release` stores go straight in
//! again (another client's picture, at places of its own).
//!
//! Rule 0: the textbook keeps two or three frames' lists in video memory
//! and takes turns (Direct3D's and Vulkan's frames in flight). Here a word
//! stored there during a render slows the render itself (19.5 ms to 41 on
//! the X51v, os-0037-paging-41), and a second copy costs video memory. Ours
//! keeps only the words that changed, in SDRAM the render doesn't use.

use crate::LocalMem;

/// Words of RAM for one frame's kept stores: a whole region array of the
/// widest target (2 x 2,400) and the lists it names, with room.
pub const HELD_WORDS: usize = 12 * 1024;

/// [`LocalMem`] whose stores can be put off ([module docs](self)).
pub struct Held<'s, M: LocalMem> {
    mem: M,
    /// Runs: where, how many words, the words.
    words: &'s mut [u32],
    n: usize,
    /// The last run's head, and where the next word after it would go.
    run: usize,
    next: usize,
    on: bool,
    over: bool,
}

impl<'s, M: LocalMem> Held<'s, M> {
    /// `mem` with `words` to keep stores in (none: never held).
    pub const fn new(mem: M, words: &'s mut [u32]) -> Self {
        Self {
            mem,
            words,
            n: 0,
            run: 0,
            next: 0,
            on: false,
            over: false,
        }
    }

    /// The memory behind it.
    pub const fn inner(&self) -> &M {
        &self.mem
    }

    #[inline(never)]
    fn keep(&mut self, at: usize, words: &[u32]) {
        let joins = self.n > 0 && at == self.next;
        let need = words.len() + if joins { 0 } else { 2 };
        if self.over || self.words.len() - self.n < need {
            self.over = true;
            return;
        }
        if !joins {
            self.run = self.n;
            self.words[self.n] = at as u32;
            self.words[self.n + 1] = 0;
            self.n += 2;
        }
        self.words[self.n..self.n + words.len()].copy_from_slice(words);
        self.words[self.run + 1] += words.len() as u32;
        self.n += words.len();
        self.next = at + 4 * words.len();
    }
}

impl<M: LocalMem> LocalMem for Held<'_, M> {
    fn store(&mut self, at: usize, words: &[u32]) {
        if self.on {
            self.keep(at, words);
        } else {
            self.mem.store(at, words);
        }
    }

    /// What the 2700G's memory has now: a word kept back isn't seen.
    fn load(&self, at: usize) -> Option<u32> {
        self.mem.load(at)
    }

    fn sync(&mut self) {
        if !self.on {
            self.mem.sync();
        }
    }

    fn hold(&mut self) -> bool {
        self.on |= !self.words.is_empty();
        self.on
    }

    fn unhold(&mut self) {
        self.on = false;
    }

    fn holding(&self) -> bool {
        self.on
    }

    fn working(&mut self, frame: bool, second_plane: bool) {
        self.mem.working(frame, second_plane);
    }

    #[inline(never)]
    fn release(&mut self) -> bool {
        self.on = false;
        if self.n == 0 && !self.over {
            return true;
        }
        let mut i = 0;
        while i < self.n {
            let (at, len) = (self.words[i] as usize, self.words[i + 1] as usize);
            self.mem.store(at, &self.words[i + 2..i + 2 + len]);
            i += 2 + len;
        }
        self.n = 0;
        self.mem.sync();
        !core::mem::take(&mut self.over)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    struct Mem(Vec<u32>);

    impl LocalMem for Mem {
        fn store(&mut self, at: usize, words: &[u32]) {
            self.0[at / 4..at / 4 + words.len()].copy_from_slice(words);
        }
        fn load(&self, at: usize) -> Option<u32> {
            self.0.get(at / 4).copied()
        }
        fn sync(&mut self) {}
    }

    #[test]
    fn stores_held_reach_the_memory_only_at_the_release_and_in_order() {
        let mut room = vec![0; 64];
        let mut m = Held::new(Mem(vec![0; 32]), &mut room);
        m.store(0, &[1]);
        assert_eq!(m.load(0), Some(1));
        assert!(m.hold() && m.holding());
        m.store(4, &[2, 3]);
        m.store(12, &[4]);
        m.store(64, &[9, 9]);
        m.store(4, &[7]);
        assert_eq!(m.inner().0[1..], vec![0; 31][..], "nothing stored yet");
        m.unhold();
        m.store(80, &[8]);
        assert_eq!(m.inner().0[1..20], vec![0; 19][..], "still kept");
        assert_eq!(m.load(80), Some(8), "another's goes straight in");
        assert!(m.release() && !m.holding());
        assert_eq!(m.inner().0[..4], [1, 7, 3, 4], "the later store wins");
        assert_eq!(m.inner().0[16..18], [9, 9]);
        m.store(0, &[5]);
        assert_eq!(m.load(0), Some(5));
        assert!(m.release(), "nothing held: nothing lost");
    }

    /// More than the room: told at the release, once, and the next hold
    /// starts clean.
    #[test]
    fn a_hold_past_its_room_says_so() {
        let mut room = vec![0; 8];
        let mut m = Held::new(Mem(vec![0; 32]), &mut room);
        assert!(m.hold());
        m.store(0, &[1, 2, 3, 4, 5, 6]);
        m.store(24, &[7]);
        m.store(28, &[8]);
        assert!(!m.release());
        assert!(m.hold());
        m.store(40, &[3]);
        assert!(m.release());
        assert_eq!(m.load(40), Some(3));
    }

    #[test]
    fn no_room_lent_never_holds() {
        let mut m = Held::new(Mem(vec![0; 4]), &mut []);
        assert!(!m.hold());
        m.store(0, &[6]);
        assert_eq!(m.load(0), Some(6));
    }
}
