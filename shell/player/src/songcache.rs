//! The song cache (R779 M1b, docs/design/multitasking.md): a song's file
//! read ahead into RAM in large pieces, so the player decodes from RAM and
//! never waits on storage.
//!
//! Kit os-0030 showed why: the loop read the card for the player inside
//! the speaker's refill, and anything long elsewhere (a song's details,
//! 748 ms; an app opening, 746 ms) starved the speaker's 743 ms ring. With
//! the cache, storage is read by its owner (the loop now, the storage
//! server at M2) ahead of need, and the sound thread (M1b-2) is served
//! only from RAM.
//!
//! A ring keyed by the file's place: the bytes held are the file's
//! `[tail, head)`, at `place % len` in the buffer. The player asks for a
//! place and room ([`crate::music::Player::wants`]); a place held is
//! served at once (bytes before it dropped: the player reads forward, its
//! own window keeps what it may look back at); a place not held (a seek,
//! an MP4 table at the file's end) is asked of the filler and the player
//! retries.
//!
//! One producer and one consumer, each owning its own end: the filler
//! moves `head`, the player `tail` (single-core, so whole-word fields and
//! the M1b-2 thread's preemption need no more than that split; the caller
//! puts the cache behind the threads' shared lock until then).

/// The cache over a buffer the caller gives (the shell's RAM pool).
pub struct SongCache<'a> {
    buf: &'a mut [u8],
    /// The file's size (0: no song).
    size: u64,
    /// The file's place of the first byte held, and of the byte after the
    /// last.
    tail: u64,
    head: u64,
    /// A place the player wanted that isn't held: the filler restarts
    /// there.
    jump: Option<u64>,
    /// Places served from RAM (a miss, below, is a wait on storage: the
    /// R777 lines report both).
    pub served: u32,
    /// Places asked for that weren't held (waits on storage).
    pub missed: u32,
}

impl<'a> SongCache<'a> {
    /// A cache over `buf` (its whole length used).
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            size: 0,
            tail: 0,
            head: 0,
            jump: None,
            served: 0,
            missed: 0,
        }
    }

    /// A new song of `size` bytes: nothing held, read from its start.
    pub fn begin(&mut self, size: u64) {
        (self.size, self.tail, self.head, self.jump) = (size, 0, 0, None);
        (self.served, self.missed) = (0, 0);
    }

    /// The cache's length (the most it can hold).
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Bytes held ahead of the player.
    #[must_use]
    pub fn held(&self) -> usize {
        (self.head - self.tail) as usize
    }

    /// Whether the filler must read now rather than in storage's idle
    /// time (R779 M2): a jump the player waits on, or fewer than `low`
    /// bytes held before the file's end.
    #[must_use]
    pub fn urgent(&self, low: usize) -> bool {
        self.jump.is_some() || (self.held() < low && self.head < self.size)
    }

    /// Whether everything to the file's end is held.
    #[must_use]
    pub fn all_read(&self) -> bool {
        self.head >= self.size && self.jump.is_none()
    }

    /// The filler's turn: the file's place to read next and the room for
    /// it (one run of the ring, at most `most` bytes), or `None` when the
    /// cache is full or the file all read. A jump the player asked for is
    /// taken here: everything held dropped, reading from its place.
    pub fn room(&mut self, most: usize) -> Option<(u64, &mut [u8])> {
        if let Some(at) = self.jump.take() {
            let at = at.min(self.size);
            (self.tail, self.head) = (at, at);
        }
        let free = self.buf.len() - self.held();
        let left = self.size.saturating_sub(self.head);
        let n = (free as u64).min(left) as usize;
        if n == 0 || most == 0 {
            return None;
        }
        let i = (self.head % self.buf.len() as u64) as usize;
        let run = n.min(self.buf.len() - i).min(most);
        Some((self.head, &mut self.buf[i..i + run]))
    }

    /// The filler read `n` bytes into the last [`Self::room`] (fewer than
    /// asked: storage's short read; the next room starts after them).
    pub fn wrote(&mut self, n: usize) {
        self.head = (self.head + n as u64).min(self.size);
    }

    /// The song's size (0 before [`Self::begin`]).
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// The player's turn: up to `out.len()` bytes of the file from place
    /// `at`, from RAM only. 0 when `at` isn't held: the filler is asked
    /// to start there, and the player retries. Bytes before `at` are
    /// dropped (the player reads forward).
    pub fn serve(&mut self, at: u64, out: &mut [u8]) -> usize {
        if at >= self.size || out.is_empty() {
            return 0;
        }
        if at < self.tail || at >= self.head {
            // A place behind the cache, or ahead of what's read: storage
            // must start there (unless it's just the next byte, which the
            // filler reaches on its own).
            if at != self.head {
                self.jump = Some(at);
            }
            self.missed += 1;
            return 0;
        }
        self.tail = at;
        let len = self.buf.len() as u64;
        let i = (at % len) as usize;
        let n = out.len().min(self.held()).min(self.buf.len() - i);
        out[..n].copy_from_slice(&self.buf[i..i + n]);
        self.tail += n as u64;
        self.served += 1;
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    /// A file of `n` bytes whose every byte says its place.
    fn file(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    /// The filler run until it has nothing to do, as storage would.
    fn fill(c: &mut SongCache<'_>, f: &[u8], most: usize) {
        while let Some((at, room)) = c.room(most) {
            let at = at as usize;
            let n = room.len().min(f.len() - at);
            room[..n].copy_from_slice(&f[at..at + n]);
            c.wrote(n);
        }
    }

    #[test]
    fn a_song_read_ahead_plays_through_the_ring_from_ram() {
        let f = file(100_000);
        let mut buf = std::vec![0u8; 8192];
        let mut c = SongCache::new(&mut buf);
        c.begin(f.len() as u64);
        let mut got = Vec::new();
        let mut out = [0u8; 1000];
        while got.len() < f.len() {
            fill(&mut c, &f, 3000);
            let n = c.serve(got.len() as u64, &mut out);
            assert!(n > 0, "the next place is always held after a fill");
            got.extend_from_slice(&out[..n]);
        }
        assert_eq!(got, f, "every byte, in order, across the ring's wraps");
        assert_eq!(c.missed, 0);
        assert!(c.all_read());
    }

    #[test]
    fn the_filler_is_urgent_only_on_a_jump_or_a_low_cache_before_the_end() {
        // R779 M2: the loop reads for itself only then; else storage's
        // worker fills the cache in the loop's sleeps
        let f = file(50_000);
        let mut buf = std::vec![0u8; 8192];
        let mut c = SongCache::new(&mut buf);
        c.begin(f.len() as u64);
        assert!(c.urgent(2048), "nothing held yet");
        fill(&mut c, &f, 8192);
        assert!(!c.urgent(2048), "a full cache waits for idle time");
        let mut out = [0u8; 7000];
        assert_eq!(c.serve(0, &mut out), 7000);
        assert!(c.urgent(2048), "1,192 bytes held, under the mark");
        // a jump the player waits on is urgent however much is held
        fill(&mut c, &f, 8192);
        assert_eq!(c.serve(40_000, &mut out), 0);
        assert!(c.urgent(0));
        // near the end: what's left is all held, nothing to hurry
        fill(&mut c, &f, 8192);
        let mut at = 40_000;
        while at < 49_000 {
            at += c.serve(at as u64, &mut out[..1000]);
            fill(&mut c, &f, 8192);
        }
        assert!(c.all_read());
        assert!(!c.urgent(4096), "{} held, the file all read", c.held());
    }

    #[test]
    fn a_place_not_held_is_a_jump_and_never_wrong_bytes() {
        let f = file(50_000);
        let mut buf = std::vec![0u8; 4096];
        let mut c = SongCache::new(&mut buf);
        c.begin(f.len() as u64);
        fill(&mut c, &f, 4096);
        let mut out = [0u8; 256];
        // An MP4 table near the end: not held, so nothing served yet.
        assert_eq!(c.serve(45_000, &mut out), 0);
        assert_eq!(c.missed, 1);
        fill(&mut c, &f, 4096);
        let n = c.serve(45_000, &mut out);
        assert_eq!(&out[..n], &f[45_000..45_000 + n]);
        // Back to the start: a jump again, then the right bytes.
        assert_eq!(c.serve(10, &mut out), 0);
        fill(&mut c, &f, 4096);
        let n = c.serve(10, &mut out);
        assert!(n > 0);
        assert_eq!(&out[..n], &f[10..10 + n]);
    }

    #[test]
    fn the_filler_stops_at_full_and_at_the_end_and_short_reads_are_kept() {
        let f = file(10_000);
        let mut buf = std::vec![0u8; 4096];
        let mut c = SongCache::new(&mut buf);
        c.begin(f.len() as u64);
        // A short read: only 100 of the room's bytes came.
        let (at, room) = c.room(4096).unwrap();
        assert_eq!(at, 0);
        room[..100].copy_from_slice(&f[..100]);
        c.wrote(100);
        assert_eq!(c.held(), 100);
        fill(&mut c, &f, 4096);
        assert_eq!(c.held(), 4096, "full: no more room until the player reads");
        assert!(c.room(4096).is_none());
        let mut out = [0u8; 4096];
        let mut at = 0u64;
        while at < f.len() as u64 {
            fill(&mut c, &f, 4096);
            at += c.serve(at, &mut out) as u64;
        }
        assert!(c.room(4096).is_none(), "the file all read");
        assert_eq!(c.serve(at, &mut out), 0, "past the end: nothing, no jump");
        assert_eq!(c.missed, 0);
    }

    #[test]
    fn a_new_song_drops_the_last_one() {
        let f = file(3000);
        let mut buf = std::vec![0u8; 1024];
        let mut c = SongCache::new(&mut buf);
        c.begin(f.len() as u64);
        fill(&mut c, &f, 1024);
        c.begin(500);
        assert_eq!(c.held(), 0);
        let (at, room) = c.room(4096).unwrap();
        assert_eq!((at, room.len()), (0, 500));
    }
}
