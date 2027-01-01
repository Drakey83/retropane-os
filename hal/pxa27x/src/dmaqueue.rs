//! Pieces of rows sent one after another by one DMA channel that goes from
//! each to the next by itself, while the processor makes the ones behind.
//!
//! A piece's last descriptor stops the channel. The next piece is linked
//! there while the channel runs; whether it was linked in time shows when the
//! channel stops: at that piece's end it was not, and the channel is started
//! again at the one after. So no interrupt is taken, and no link is waited
//! for.

/// One piece: its chain's first and last descriptors (physical), and the
/// bytes it is read from, up to `end`. No piece's `end` may be another's
/// `start` (the channel's place tells them apart).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    /// Its first descriptor.
    pub first: u32,
    /// Its last, which stops the channel until the next piece is linked.
    pub last: u32,
    /// Its first byte.
    pub start: u32,
    /// Past its last byte.
    pub end: u32,
}

impl Piece {
    /// Whether the channel's source address `at` is in it, past its first
    /// byte.
    #[must_use]
    pub const fn reached(&self, at: u32) -> bool {
        at > self.start && at <= self.end
    }
}

/// Where the channel is: its source address, read after its state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// It runs.
    Runs(u32),
    /// It stopped at a last descriptor.
    Stopped(u32),
    /// The bus refused it.
    Failed,
}

/// The channel as the queue needs it.
pub trait Channel {
    /// Runs from `piece`'s first descriptor, and returns once that is loaded
    /// (until then the source address is an earlier piece's).
    fn run(&mut self, piece: &Piece);
    /// The descriptor at `last` goes on to the one at `first`.
    fn link(&mut self, last: u32, first: u32);
    /// Where it is.
    fn look(&mut self) -> Look;
}

/// Up to `N` pieces, the oldest first.
#[derive(Clone, Copy, Debug)]
pub struct Queue<const N: usize> {
    pieces: [Piece; N],
    head: usize,
    n: usize,
}

impl<const N: usize> Default for Queue<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Queue<N> {
    /// None on their way.
    #[must_use]
    pub const fn new() -> Self {
        const NONE: Piece = Piece {
            first: 0,
            last: 0,
            start: 0,
            end: 0,
        };
        Self {
            pieces: [NONE; N],
            head: 0,
            n: 0,
        }
    }

    /// The oldest one's place, 0 to `N - 1`.
    #[must_use]
    pub const fn oldest(&self) -> usize {
        self.head
    }

    /// How many are on their way.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// Whether none is.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The place the next one goes in; `None` while all are on their way.
    #[must_use]
    pub const fn free(&self) -> Option<usize> {
        if self.n < N {
            Some((self.head + self.n) % N)
        } else {
            None
        }
    }

    /// `piece`, whole in memory, is sent after the others. False when full.
    pub fn push(&mut self, channel: &mut impl Channel, piece: Piece) -> bool {
        let Some(at) = self.free() else {
            return false;
        };
        self.pieces[at] = piece;
        if self.n == 0 {
            channel.run(&piece);
        } else {
            channel.link(self.pieces[(at + N - 1) % N].last, piece.first);
        }
        self.n += 1;
        true
    }

    /// The oldest one, if it is over: `Some(true)` there, `Some(false)` when
    /// the channel failed (it is to be stopped, and every piece still here
    /// taken by [`Self::drop_oldest`] and sent another way). `None`: still on
    /// its way.
    pub fn over(&mut self, channel: &mut impl Channel) -> Option<bool> {
        if self.n == 0 {
            return None;
        }
        let (at, stopped) = match channel.look() {
            Look::Runs(at) => (at, false),
            Look::Stopped(at) => (at, true),
            Look::Failed => return Some(false),
        };
        let reached = (0..self.n).find(|k| self.pieces[(self.head + k) % N].reached(at));
        match (reached, stopped) {
            // In or at the end of the oldest: over only once stopped.
            (Some(0), false) | (None, false) => None,
            (Some(k), _) => {
                if k == 0 && self.n > 1 {
                    let next = self.pieces[(self.head + 1) % N];
                    channel.run(&next);
                }
                self.drop_oldest();
                Some(true)
            }
            // Stopped nowhere it was sent.
            (None, true) => Some(false),
        }
    }

    /// The oldest one is given up; its place.
    pub fn drop_oldest(&mut self) -> Option<usize> {
        let at = self.head;
        self.n = self.n.checked_sub(1)?;
        self.head = (self.head + 1) % N;
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    const N: usize = 5;
    const ROWS: u32 = 4;
    const ROW: u32 = 16;

    /// A descriptor, by its slot and row.
    type Desc = (usize, u32);

    /// Slots of memory with a chain each, and a channel that loads a
    /// descriptor well before it is done with it, as the real one does.
    struct Sim {
        /// What each descriptor goes on to, by (slot, row); None: it stops.
        next: [[Option<Desc>; ROWS as usize]; N],
        /// The descriptor in hand with the link it was loaded with.
        hand: Option<(Desc, Option<Desc>)>,
        source: u32,
        stopped: bool,
        /// What each slot holds, and what has arrived, in order.
        holds: [u32; N],
        came: Vec<(u32, u32)>,
        runs: u32,
    }

    fn piece(slot: usize) -> Piece {
        let base = slot as u32 * 0x1000;
        Piece {
            first: base + 0x800,
            last: base + 0x800 + 16 * (ROWS - 1),
            start: base,
            end: base + ROWS * ROW,
        }
    }

    fn desc(at: u32) -> (usize, u32) {
        ((at / 0x1000) as usize, (at % 0x1000 - 0x800) / 16)
    }

    impl Sim {
        fn new() -> Self {
            Self {
                next: [[None; ROWS as usize]; N],
                hand: None,
                source: 0,
                stopped: true,
                holds: [0; N],
                came: Vec::new(),
                runs: 0,
            }
        }
        fn load(&mut self, d: (usize, u32)) {
            self.hand = Some((d, self.next[d.0][d.1 as usize]));
            self.source = piece(d.0).start + d.1 * ROW;
        }
        /// A row more.
        fn step(&mut self) {
            let Some((d, next)) = self.hand else { return };
            self.came.push((self.holds[d.0], d.1));
            self.source += ROW;
            match next {
                Some(n) => self.load(n),
                None => (self.hand, self.stopped) = (None, true),
            }
        }
        fn fill(&mut self, slot: usize, with: u32) {
            for r in 0..ROWS {
                self.next[slot][r as usize] = (r + 1 < ROWS).then_some((slot, r + 1));
            }
            self.holds[slot] = with;
        }
    }

    impl Channel for Sim {
        fn run(&mut self, p: &Piece) {
            assert!(self.stopped, "started while it runs");
            self.stopped = false;
            self.runs += 1;
            self.load(desc(p.first));
        }
        fn link(&mut self, last: u32, first: u32) {
            let d = desc(last);
            assert_eq!(d.1, ROWS - 1);
            self.next[d.0][d.1 as usize] = Some(desc(first));
        }
        fn look(&mut self) -> Look {
            if self.stopped {
                Look::Stopped(self.source)
            } else {
                Look::Runs(self.source)
            }
        }
    }

    /// Whatever the two paces, every row of every piece arrives once, in
    /// order, from a place not yet written over, and nothing is left behind.
    #[test]
    fn every_piece_arrives_once_and_in_order() {
        for seed in 1..3000u32 {
            let mut dice = seed.wrapping_mul(0x9E37_79B9) | 1;
            let mut roll = |n: u32| {
                dice ^= dice << 13;
                dice ^= dice >> 17;
                dice ^= dice << 5;
                dice % n
            };
            let (mut sim, mut q) = (Sim::new(), Queue::<N>::new());
            let (pace, all) = (2 + roll(12), 40);
            let mut sent = 0;
            let mut turns = 0;
            while sent < all || !q.is_empty() {
                turns += 1;
                assert!(turns < 20_000, "seed {seed}: it stands");
                for _ in 0..roll(pace) {
                    sim.step();
                }
                if roll(3) == 0 {
                    while let Some(fine) = q.over(&mut sim) {
                        assert!(fine, "seed {seed}");
                        // (another place may be reached in between)
                        for _ in 0..roll(3) {
                            sim.step();
                        }
                    }
                }
                if sent < all
                    && let Some(slot) = q.free()
                {
                    sim.fill(slot, sent);
                    for _ in 0..roll(3) {
                        sim.step();
                    }
                    assert!(q.push(&mut sim, piece(slot)));
                    sent += 1;
                }
            }
            let want: Vec<_> = (0..all)
                .flat_map(|p| (0..ROWS).map(move |r| (p, r)))
                .collect();
            assert_eq!(sim.came, want, "seed {seed}");
        }
    }

    /// Pieces that come faster than they go need the channel started once.
    #[test]
    fn a_full_queue_is_never_started_again() {
        let (mut sim, mut q) = (Sim::new(), Queue::<N>::new());
        for k in 0..50 {
            while q.free().is_none() {
                sim.step();
                while q.over(&mut sim).is_some() {}
            }
            let slot = q.free().unwrap();
            sim.fill(slot, k);
            q.push(&mut sim, piece(slot));
        }
        assert_eq!(sim.runs, 1);
    }

    /// A failure is said, and the pieces are given back oldest first.
    #[test]
    fn a_failed_channel_gives_its_pieces_back() {
        struct Broken;
        impl Channel for Broken {
            fn run(&mut self, _: &Piece) {}
            fn link(&mut self, _: u32, _: u32) {}
            fn look(&mut self) -> Look {
                Look::Failed
            }
        }
        let mut q = Queue::<N>::new();
        for k in 0..3 {
            assert!(q.push(&mut Broken, piece(k)));
        }
        assert_eq!(q.over(&mut Broken), Some(false));
        let back: Vec<_> = core::iter::from_fn(|| q.drop_oldest()).collect();
        assert_eq!(back, [0, 1, 2]);
        assert!(q.is_empty());
    }
}
