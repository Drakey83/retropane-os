//! Uploads staged in the CPU's internal SRAM and sent by DMA (the
//! performance gate's T2, backlog CPU T2; ADR-0006 amendment "the SRAM
//! layout").
//!
//! [`Staged`] stands in front of a [`LocalMem`] for one upload: each store
//! gathers into one half of a staging buffer (the SRAM layout's 64 KiB),
//! and a full half goes to 2700G memory by DMA while the CPU fills the
//! other. The upload code is unchanged (it stores, then syncs).
//!
//! Rule 0: Dell's driver writes textures with the CPU straight into the
//! 2700G's window, and the textbook way is a DMA from the picture in SDRAM.
//! Run E (X51v, 2026-10-22) timed both against ours: the CPU straight in
//! 34.8 ms a MiB, DMA from SDRAM 41.0 (the CPU's reorder and the DMA
//! fought over SDRAM), staged in SRAM 32.2 (the 2700G bus's 32 MB/s) with
//! the CPU free 7.4 ms of it. Staging as a stand-in [`LocalMem`] puts every
//! upload (16- and 32-bit, mipmapped, PVRTC) on it at once, without a
//! second copy of any reorder.

use crate::LocalMem;

/// The DMA side: one transfer at a time into 2700G memory.
pub trait Sender {
    /// Starts sending `words` to byte offset `at` of local memory; they
    /// stay untouched until [`wait`](Self:wait) returns. False if the
    /// engine refused: the caller stores them by the CPU.
    fn send(&mut self, words: &[u32], at: usize) -> bool;
    /// Waits for the last send to end: false if it failed.
    fn wait(&mut self) -> bool;
}

/// The DMA moves whole cache lines (the PXA27x's 32 bytes): a piece's
/// tail past its last whole line goes by the CPU.
pub const LINE_WORDS: usize = 8;

/// A half shorter than this goes by the CPU: arming a transfer costs more
/// than storing a few hundred words (a first value, Claude's call; the
/// device run's upload lines time it).
pub const SEND_MIN_WORDS: usize = 256;

/// Counters for the run log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StagedStats {
    /// Halves sent by DMA.
    pub sent: u32,
    /// Words sent by DMA.
    pub sent_words: u32,
    /// Words stored by the CPU (short pieces, refusals, failures).
    pub cpu_words: u32,
    /// Sends that failed, redone by the CPU.
    pub failed: u32,
}

/// Words written and the time they took (the clock's ticks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Writes {
    /// The words.
    pub words: u32,
    /// The ticks.
    pub ticks: u64,
}

impl Writes {
    fn add(&mut self, words: usize, ticks: u32) {
        self.words = self.words.wrapping_add(words as u32);
        self.ticks += u64::from(ticks);
    }
}

/// The timed writes (R1199): on the X51v they go at ~12 MB/s in the OS and
/// 33 in the test programs, and nothing said which of these it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteTimes {
    /// By DMA, the copy into the staging with them.
    pub dma: Writes,
    /// By the CPU.
    pub cpu: Writes,
    /// Of both: with a frame on its way through the 2700G's engines.
    pub in_frame: Writes,
    /// Of both: with the display reading a second plane.
    pub second_plane: Writes,
    /// Words in pieces too short to time.
    pub short_words: u32,
}

/// A piece the CPU stores is timed from this length on (a row of the screen
/// is 240): two reads of the clock are lost in it, not in a glyph's few.
pub const TIMED_MIN_WORDS: usize = 64;

/// One upload's staging in front of `mem` ([module docs](self)).
pub struct Staged<'a, M: LocalMem + ?Sized> {
    mem: &'a mut M,
    send: &'a mut dyn Sender,
    staging: &'a mut [u32],
    /// The half being filled (0 or 1), its destination and words.
    fill: usize,
    at: usize,
    n: usize,
    /// The other half's send in flight: its destination and words.
    flight: Option<(usize, usize)>,
    stats: StagedStats,
}

impl<'a, M: LocalMem + ?Sized> Staged<'a, M> {
    /// Staging through `staging` (split in two halves; at least
    /// 2 x [`SEND_MIN_WORDS`] words, on whole cache lines for the DMA)
    /// in front of `mem`.
    ///
    /// # Panics
    /// If `staging` holds fewer than 2 x [`SEND_MIN_WORDS`] words.
    pub fn new(mem: &'a mut M, send: &'a mut dyn Sender, staging: &'a mut [u32]) -> Self {
        assert!(staging.len() >= 2 * SEND_MIN_WORDS, "staging too small");
        Self {
            mem,
            send,
            staging,
            fill: 0,
            at: 0,
            n: 0,
            flight: None,
            stats: StagedStats::default(),
        }
    }

    /// What this upload did so far.
    #[must_use]
    pub fn stats(&self) -> StagedStats {
        self.stats
    }

    fn half_len(&self) -> usize {
        self.staging.len() / 2 / 8 * 8
    }

    fn half(&self, k: usize) -> &[u32] {
        let h = self.half_len();
        &self.staging[k * h..k * h + h]
    }

    /// Waits for the send in flight; one that failed is stored by the CPU
    /// from its half, still intact.
    fn land(&mut self) {
        let Some((at, n)) = self.flight.take() else {
            return;
        };
        if !self.send.wait() {
            self.stats.failed += 1;
            self.stats.cpu_words += n as u32;
            let h = self.half_len();
            let k = 1 - self.fill;
            self.mem.store(at, &self.staging[k * h..k * h + n]);
        }
    }

    /// Sends the half being filled (by the CPU when short or refused) and
    /// starts filling the other.
    fn flush(&mut self) {
        if self.n == 0 {
            return;
        }
        self.land();
        let (h, k, at, n) = (self.half_len(), self.fill, self.at, self.n);
        self.n = 0;
        let whole = n / LINE_WORDS * LINE_WORDS;
        let words = &self.staging[k * h..k * h + n];
        if whole >= SEND_MIN_WORDS && self.send.send(&words[..whole], at) {
            self.stats.sent += 1;
            self.stats.sent_words += whole as u32;
            self.stats.cpu_words += (n - whole) as u32;
            // The tail first, by the CPU, while the lines go.
            self.mem.store(at + 4 * whole, &words[whole..]);
            self.flight = Some((at, whole));
            self.fill = 1 - k;
        } else {
            self.stats.cpu_words += n as u32;
            self.mem.store(at, words);
        }
    }
}

impl<M: LocalMem + ?Sized> LocalMem for Staged<'_, M> {
    fn store(&mut self, mut at: usize, mut words: &[u32]) {
        let h = self.half_len();
        while !words.is_empty() {
            // Gathered only while contiguous.
            if self.n > 0 && at != self.at + 4 * self.n {
                self.flush();
            }
            if self.n == 0 {
                self.at = at;
            }
            let take = (h - self.n).min(words.len());
            let k = self.fill;
            self.staging[k * h + self.n..k * h + self.n + take].copy_from_slice(&words[..take]);
            self.n += take;
            at += 4 * take;
            words = &words[take..];
            if self.n == h {
                self.flush();
            }
        }
    }

    /// A word still in the staging reads from there; else from memory.
    fn load(&self, at: usize) -> Option<u32> {
        let inside = |start: usize, n: usize| {
            (at >= start && at < start + 4 * n && (at - start).is_multiple_of(4))
                .then(|| (at - start) / 4)
        };
        if let Some(i) = inside(self.at, self.n) {
            return Some(self.half(self.fill)[i]);
        }
        if let Some((start, n)) = self.flight
            && let Some(i) = inside(start, n)
        {
            return Some(self.half(1 - self.fill)[i]);
        }
        self.mem.load(at)
    }

    fn sync(&mut self) {
        self.flush();
        self.land();
        self.mem.sync();
    }
}

impl<M: LocalMem + ?Sized> Drop for Staged<'_, M> {
    /// Nothing is left in the staging: an upload that forgot to sync still
    /// lands.
    fn drop(&mut self) {
        self.sync();
    }
}

/// Local memory whose long stores go through [`Staged`] (the SRAM
/// staging and a DMA channel of their own) and whose short ones go
/// straight to `mem` by the CPU: a drop-in [`LocalMem`] for code that
/// stores, then syncs (the 2D picture cache, R465).
///
/// Rule 0: Dell's driver and the textbook copy a picture into the chip's
/// window with the CPU, or by one DMA from SDRAM. Run E on the X51v
/// (2026-12-02, card log gpubench-0096) timed a plain 1 MiB copy: the
/// CPU 40.5 ms, one DMA from SDRAM 34.1, staged 29.6. Ours stages, and
/// keeps the CPU for stores too short for a transfer to pay
/// ([`SEND_MIN_WORDS`]). Each long store lands before it returns, so the
/// order of stores and loads is the CPU's.
pub struct StagingMem<'s, M: LocalMem, S: Sender> {
    mem: M,
    stage: Option<(S, &'s mut [u32])>,
    stats: StagedStats,
    times: WriteTimes,
    clock: fn() -> u32,
    /// What else is at the memory now ([`LocalMem::working`]).
    frame: bool,
    second: bool,
}

impl<'s, M: LocalMem, S: Sender> StagingMem<'s, M, S> {
    /// `mem`, staged through `stage` (a sender and its staging, at least
    /// 2 x [`SEND_MIN_WORDS`] words on whole cache lines) if given; with
    /// none, every store goes by the CPU.
    ///
    /// # Panics
    /// If the staging holds fewer than 2 x [`SEND_MIN_WORDS`] words.
    pub fn new(mem: M, stage: Option<(S, &'s mut [u32])>) -> Self {
        if let Some((_, st)) = &stage {
            assert!(st.len() >= 2 * SEND_MIN_WORDS, "staging too small");
        }
        Self {
            mem,
            stage,
            stats: StagedStats::default(),
            times: WriteTimes::default(),
            clock: || 0,
            frame: false,
            second: false,
        }
    }

    /// Its longer writes timed by `clock` (ticks): [`Self::times`].
    #[must_use]
    pub fn timed(mut self, clock: fn() -> u32) -> Self {
        self.clock = clock;
        self
    }

    /// The writes so far and the time they took.
    #[must_use]
    pub const fn times(&self) -> WriteTimes {
        self.times
    }

    /// Every staged store so far, summed.
    #[must_use]
    pub fn stats(&self) -> StagedStats {
        self.stats
    }

    /// Whether long stores are staged.
    #[must_use]
    pub fn staged(&self) -> bool {
        self.stage.is_some()
    }
}

impl<M: LocalMem, S: Sender> StagingMem<'_, M, S> {
    /// A long store, staged: out of line, so the renderer's many store
    /// sites stay one compare and a call (inlined, the staging grew
    /// rp-today ~20 KB).
    ///
    /// Timed (R1199): the clock read once either side, nothing in the loop.
    #[inline(never)]
    fn timed_store(&mut self, at: usize, words: &[u32]) {
        let sent = self.stats.sent;
        let t0 = (self.clock)();
        if words.len() >= SEND_MIN_WORDS && self.stage.is_some() {
            self.staged_store(at, words);
        } else {
            self.mem.store(at, words);
        }
        let took = (self.clock)().wrapping_sub(t0);
        let t = &mut self.times;
        let by = if self.stats.sent == sent {
            &mut t.cpu
        } else {
            &mut t.dma
        };
        by.add(words.len(), took);
        if self.frame {
            t.in_frame.add(words.len(), took);
        }
        if self.second {
            t.second_plane.add(words.len(), took);
        }
    }

    /// A long store through the staging, or by the CPU where it can't.
    fn staged_store(&mut self, at: usize, words: &[u32]) {
        let Some((send, staging)) = self.stage.as_mut() else {
            self.mem.store(at, words);
            return;
        };
        let s = {
            let mut st = Staged::new(&mut self.mem, send, staging);
            st.store(at, words);
            st.sync();
            st.stats()
        };
        self.stats.sent += s.sent;
        self.stats.sent_words += s.sent_words;
        self.stats.cpu_words += s.cpu_words;
        self.stats.failed += s.failed;
    }
}

impl<M: LocalMem, S: Sender> LocalMem for StagingMem<'_, M, S> {
    fn store(&mut self, at: usize, words: &[u32]) {
        if words.len() >= TIMED_MIN_WORDS {
            self.timed_store(at, words);
        } else {
            self.times.short_words = self.times.short_words.wrapping_add(words.len() as u32);
            self.mem.store(at, words);
        }
    }

    fn load(&self, at: usize) -> Option<u32> {
        self.mem.load(at)
    }

    fn sync(&mut self) {
        self.mem.sync();
    }

    fn working(&mut self, frame: bool, second: bool) {
        (self.frame, self.second) = (frame, second);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use core::cell::RefCell;
    use std::rc::Rc;
    use std::vec;
    use std::vec::Vec;

    /// Local memory as words.
    struct Mem(Rc<RefCell<Vec<u32>>>, u32);

    impl LocalMem for Mem {
        fn store(&mut self, at: usize, words: &[u32]) {
            self.0.borrow_mut()[at / 4..at / 4 + words.len()].copy_from_slice(words);
        }
        fn load(&self, at: usize) -> Option<u32> {
            self.0.borrow().get(at / 4).copied()
        }
        fn sync(&mut self) {
            self.1 += 1;
        }
    }

    /// A DMA engine whose transfer lands only when waited for; it may
    /// refuse every `refuse`th send or fail every `fail`th.
    struct Dma {
        mem: Rc<RefCell<Vec<u32>>>,
        pending: Option<(usize, Vec<u32>)>,
        sends: u32,
        refuse: u32,
        fail: u32,
    }

    impl Sender for Dma {
        fn send(&mut self, words: &[u32], at: usize) -> bool {
            assert!(self.pending.is_none(), "one transfer at a time");
            assert_eq!(at % 4, 0);
            assert_eq!(words.len() % LINE_WORDS, 0, "whole cache lines only");
            self.sends += 1;
            if self.refuse > 0 && self.sends.is_multiple_of(self.refuse) {
                return false;
            }
            self.pending = Some((at, words.to_vec()));
            true
        }
        fn wait(&mut self) -> bool {
            let Some((at, words)) = self.pending.take() else {
                return true;
            };
            if self.fail > 0 && self.sends.is_multiple_of(self.fail) {
                return false;
            }
            self.mem.borrow_mut()[at / 4..at / 4 + words.len()].copy_from_slice(&words);
            true
        }
    }

    const WORDS: usize = 64 * 1024;

    fn word(i: usize) -> u32 {
        (i as u32).wrapping_mul(0x9E37_79B1) ^ 0x5A5A
    }

    /// Stores `pieces` (offset in words, length) through staging; every
    /// load before the sync and the memory after it match plain stores.
    fn check(pieces: &[(usize, usize)], staging: usize, refuse: u32, fail: u32) -> StagedStats {
        let mem = Rc::new(RefCell::new(vec![0u32; WORDS]));
        let mut want = vec![0u32; WORDS];
        let mut m = Mem(mem.clone(), 0);
        let mut dma = Dma {
            mem: mem.clone(),
            pending: None,
            sends: 0,
            refuse,
            fail,
        };
        let mut buf = vec![0u32; staging];
        let stats;
        {
            let mut s = Staged::new(&mut m, &mut dma, &mut buf);
            for &(at, n) in pieces {
                let words: Vec<u32> = (at..at + n).map(word).collect();
                // In uneven chunks, as the uploads store (32 words, a tail).
                for (k, c) in words.chunks(37).enumerate() {
                    s.store(4 * (at + 37 * k), c);
                }
                want[at..at + n].copy_from_slice(&words);
                // Every word reads right while parts are still staged or
                // in flight.
                for i in (0..WORDS).step_by(97).chain([at, at + n - 1]) {
                    assert_eq!(s.load(4 * i), Some(want[i]), "word {i} after {at}+{n}");
                }
            }
            s.sync();
            stats = s.stats();
        }
        assert!(dma.pending.is_none(), "every send waited for");
        assert_eq!(*mem.borrow(), want);
        assert!(m.1 >= 1, "the memory synced");
        stats
    }

    #[test]
    fn a_long_upload_goes_by_dma_in_halves_and_lands_whole() {
        let s = check(&[(0, 40_000)], 16 * 1024, 0, 0);
        assert!(s.sent >= 4, "{s:?}");
        assert_eq!(s.sent_words + s.cpu_words, 40_000);
        assert_eq!(s.failed, 0);
    }

    #[test]
    fn pieces_apart_flush_and_short_ones_go_by_the_cpu() {
        let pieces = [
            (100, 3_000),
            (8_000, 50),
            (8_050, 9_000),
            (30_000, 10),
            (20_000, 255),
        ];
        let s = check(&pieces, 2 * 1024, 0, 0);
        assert!(s.sent > 0 && s.cpu_words >= 10 + 50, "{s:?}");
        assert_eq!(s.sent_words + s.cpu_words, 3_000 + 50 + 9_000 + 10 + 255);
    }

    #[test]
    fn a_refused_or_failed_send_is_stored_by_the_cpu() {
        for (refuse, fail) in [(2, 0), (0, 3), (1, 0), (0, 1), (3, 2)] {
            // `check` proves every word landed; here, that the CPU took
            // over where it had to.
            let s = check(&[(0, 30_000), (40_000, 5_000)], 4 * 1024, refuse, fail);
            assert!(
                s.sent_words + s.cpu_words >= 35_000,
                "{refuse} {fail} {s:?}"
            );
            if fail > 0 {
                assert!(s.failed > 0, "{refuse} {fail} {s:?}");
            }
            if refuse > 0 || fail > 0 {
                assert!(s.cpu_words > 0, "{refuse} {fail} {s:?}");
            }
        }
    }

    #[test]
    fn dropping_it_unsynced_still_lands_everything() {
        let mem = Rc::new(RefCell::new(vec![0u32; WORDS]));
        let mut m = Mem(mem.clone(), 0);
        let mut dma = Dma {
            mem: mem.clone(),
            pending: None,
            sends: 0,
            refuse: 0,
            fail: 0,
        };
        let mut buf = vec![0u32; 4 * 1024];
        let words: Vec<u32> = (0..10_000).map(word).collect();
        {
            let mut s = Staged::new(&mut m, &mut dma, &mut buf);
            s.store(0, &words);
        }
        assert_eq!(&mem.borrow()[..10_000], &words[..]);
    }

    #[test]
    fn staging_mem_stages_long_stores_and_leaves_short_ones_to_the_cpu() {
        for (refuse, fail) in [(0, 0), (2, 0), (0, 2), (1, 0)] {
            let mem = Rc::new(RefCell::new(vec![0u32; WORDS]));
            let dma = Dma {
                mem: mem.clone(),
                pending: None,
                sends: 0,
                refuse,
                fail,
            };
            let mut buf = vec![0u32; 4 * 1024];
            let mut want = vec![0u32; WORDS];
            let mut m = StagingMem::new(Mem(mem.clone(), 0), Some((dma, &mut buf[..])));
            assert!(m.staged());
            // A picture, a row (short), another picture right after it,
            // one word short of staging, and the shortest staged store.
            for (at, n) in [
                (0, 20_000),
                (30_000, 64),
                (20_000, 9_000),
                (40_000, SEND_MIN_WORDS - 1),
                (50_000, SEND_MIN_WORDS),
            ] {
                let words: Vec<u32> = (at..at + n).map(|i| word(i) ^ refuse ^ fail).collect();
                m.store(4 * at, &words);
                want[at..at + n].copy_from_slice(&words);
                // Landed before the store returned: loads read memory.
                assert_eq!(m.load(4 * (at + n - 1)), Some(want[at + n - 1]));
            }
            m.sync();
            assert_eq!(*mem.borrow(), want, "{refuse} {fail}");
            let s = m.stats();
            let staged = (20_000 + 9_000 + SEND_MIN_WORDS) as u32;
            // A failed send's words count twice: sent, then redone by the CPU.
            let moved = s.sent_words + s.cpu_words;
            if fail > 0 {
                assert!(moved > staged, "{refuse} {fail} {s:?}");
            } else {
                assert_eq!(moved, staged, "{refuse} {fail} {s:?}");
            }
            if refuse == 1 {
                assert_eq!(s.sent, 0, "{s:?}");
            } else {
                assert!(s.sent > 0, "{refuse} {fail} {s:?}");
            }
            assert_eq!(s.failed > 0, fail > 0, "{s:?}");
        }
    }

    /// R1199: each longer piece timed once, by what wrote it and by what
    /// else was at the memory; short ones only counted.
    #[test]
    fn writes_are_timed_a_piece_by_what_wrote_them_and_what_else_was_on() {
        use core::sync::atomic::{AtomicU32, Ordering};
        static NOW: AtomicU32 = AtomicU32::new(u32::MAX - 20);
        // (five ticks a look, over the clock's wrap)
        let clock = || NOW.fetch_add(5, Ordering::Relaxed);
        let mem = Rc::new(RefCell::new(vec![0u32; WORDS]));
        let dma = Dma {
            mem: mem.clone(),
            pending: None,
            sends: 0,
            refuse: 0,
            fail: 0,
        };
        let mut buf = vec![0u32; 4 * 1024];
        let mut m = StagingMem::new(Mem(mem.clone(), 0), Some((dma, &mut buf[..]))).timed(clock);
        let row = vec![7u32; 20_000];
        m.store(0, &row[..TIMED_MIN_WORDS - 1]);
        m.store(0, &row[..240]);
        m.working(true, false);
        m.store(0, &row[..240]);
        m.store(0, &row);
        m.working(false, true);
        m.store(0, &row);
        let w = |words, ticks| Writes { words, ticks };
        assert_eq!(
            m.times(),
            WriteTimes {
                dma: w(40_000, 10),
                cpu: w(480, 10),
                in_frame: w(20_240, 10),
                second_plane: w(20_000, 5),
                short_words: TIMED_MIN_WORDS as u32 - 1,
            }
        );
        assert_eq!(&mem.borrow()[..20_000], &row[..]);
    }

    #[test]
    fn staging_mem_without_a_stage_is_the_cpu_alone() {
        let mem = Rc::new(RefCell::new(vec![0u32; WORDS]));
        let mut m: StagingMem<'_, Mem, Dma> = StagingMem::new(Mem(mem.clone(), 0), None);
        assert!(!m.staged());
        let words: Vec<u32> = (0..10_000).map(word).collect();
        m.store(0, &words);
        m.sync();
        assert_eq!(&mem.borrow()[..10_000], &words[..]);
        assert_eq!(m.stats(), StagedStats::default());
    }
}
