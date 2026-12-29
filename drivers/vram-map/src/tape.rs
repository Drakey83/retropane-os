//! What a pool was asked for, kept for the log (R1185, ADR-0011's amendment
//! of 2026-12-26). Kit 20's history had to be inferred from nine readings;
//! with this the next one is read: every take, give and refusal, in order,
//! with its address and bytes, so a placing can be judged on a real evening.
//!
//! A ring of the last [`EVENTS`], written by the pool's one owner (two
//! stores a piece, no lock) and emptied into the log at rest.

use core::fmt;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Events kept between two emptyings: a list opened over the pages is about
/// ten, the ring made again in the other look forty.
pub const EVENTS: usize = 256;

/// The low bits of an address (every piece starts on 16 bytes or more).
const GIVE: u32 = 1;
const REFUSED: u32 = 2;

/// See the module. 2,064 bytes, all zeros at the start: a static of it lies
/// in `.bss` and takes no ROM.
#[derive(Debug)]
pub struct Tape {
    /// The address and what happened; for a refusal, the largest piece.
    what: [AtomicU32; EVENTS],
    bytes: [AtomicU32; EVENTS],
    /// Events written and events read since the start.
    written: AtomicU32,
    read: AtomicU32,
    refused: AtomicU32,
    /// The smallest the largest piece has been, its bits turned over (so 0
    /// is "none yet", and the larger the lower).
    low: AtomicU32,
}

impl Tape {
    /// An empty one.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            what: [const { AtomicU32::new(0) }; EVENTS],
            bytes: [const { AtomicU32::new(0) }; EVENTS],
            written: AtomicU32::new(0),
            read: AtomicU32::new(0),
            refused: AtomicU32::new(0),
            low: AtomicU32::new(0),
        }
    }

    fn put(&self, what: u32, bytes: u32) {
        let n = self.written.load(Relaxed);
        let k = n as usize % EVENTS;
        self.what[k].store(what, Relaxed);
        self.bytes[k].store(bytes, Relaxed);
        self.written.store(n.wrapping_add(1), Relaxed);
    }

    pub(crate) fn took(&self, at: u32, bytes: u32, largest: u32) {
        self.put(at, bytes);
        if !largest > self.low.load(Relaxed) {
            self.low.store(!largest, Relaxed);
        }
    }

    pub(crate) fn gave(&self, at: u32, bytes: u32) {
        self.put(at | GIVE, bytes);
    }

    pub(crate) fn refused(&self, bytes: u32, largest: u32) {
        self.put(largest & !3 | REFUSED, bytes);
        self.refused
            .store(self.refused.load(Relaxed).wrapping_add(1), Relaxed);
    }

    /// Events not read yet.
    #[must_use]
    pub fn waiting(&self) -> u32 {
        self.written
            .load(Relaxed)
            .wrapping_sub(self.read.load(Relaxed))
    }

    /// Takes refused since the start, and the smallest the largest piece
    /// has been after a take.
    #[must_use]
    pub fn worst(&self) -> (u32, u32) {
        (self.refused.load(Relaxed), !self.low.load(Relaxed))
    }

    /// The next events for one line of the log, taken off the tape: up to
    /// `most`. `None`: nothing waits.
    pub fn line(&self, most: u32) -> Option<Line<'_>> {
        let end = self.written.load(Relaxed);
        let from = self.read.load(Relaxed);
        let waiting = end.wrapping_sub(from);
        if waiting == 0 {
            return None;
        }
        // written over before they were read
        let lost = waiting.saturating_sub(EVENTS as u32);
        let first = from.wrapping_add(lost);
        let n = (waiting - lost).min(most);
        self.read.store(first.wrapping_add(n), Relaxed);
        Some(Line {
            tape: self,
            first,
            n,
            lost,
        })
    }
}

impl Default for Tape {
    fn default() -> Self {
        Self::new()
    }
}

/// Some events of a [`Tape`] as the log says them: `17: +840000,48000
/// -888000,24000 !a0c80,100000`, the first one's number, then taken, given
/// (address, bytes) and refused (the largest piece then, the bytes asked
/// for), in hex. Written before the pool is used again.
#[derive(Debug)]
pub struct Line<'a> {
    tape: &'a Tape,
    first: u32,
    n: u32,
    lost: u32,
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.lost > 0 {
            write!(f, "({} lost) ", self.lost)?;
        }
        write!(f, "{}:", self.first)?;
        for i in 0..self.n {
            let k = self.first.wrapping_add(i) as usize % EVENTS;
            let what = self.tape.what[k].load(Relaxed);
            let sign = match what & 3 {
                GIVE => '-',
                REFUSED => '!',
                _ => '+',
            };
            let bytes = self.tape.bytes[k].load(Relaxed);
            write!(f, " {sign}{:x},{bytes:x}", what & !3)?;
        }
        Ok(())
    }
}
