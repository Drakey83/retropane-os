//! What a recording of an old program does for every call of a game: the
//! bytes it read made short ([`Seen`]), packed ([`pack`]) and on their way to
//! the card ([`reel`]).
//!
//! Iterate: a recorder's hot loops are usually built as the program round
//! them is, and the runner is built for its size: 16-bit code, a call and
//! four checks for each word looked at. These loops alone are built for speed
//! in the CPU's 32-bit code, about 2 KB, and the rest stays small.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;

pub mod pack;
pub mod reel;

/// Reads from this many bytes on are looked for among those before.
pub const LONG: usize = 64;
/// Reads from this many bytes on are remembered apart from the others.
const LARGE: usize = 1 << 10;
/// How many of each are remembered.
///
/// Iterate: one table for all is what a packer has. Heretic reads its
/// menu's and its sky's few corners from its stack, 250 new stretches a
/// frame of 140 bytes: they pushed the poses of its monsters (22 KB each,
/// the same for the whole level) out of it within ten frames, and the same
/// poses went to the card over and over (rec-20261230-032209). Quake 3 draws
/// 500 pieces a frame, and 1,024 small ones were forgotten within three
/// frames: 4,096 take 17% off its tape, twice that only 6% more.
const SMALL_SEEN: usize = 1 << 12;
const LARGE_SEEN: usize = 1 << 12;

/// `n` onto `to`, seven bits a byte, the lowest first.
pub fn number(to: &mut Vec<u8>, mut n: u32) {
    while n > 127 {
        to.push(n as u8 | 128);
        n >>= 7;
    }
    to.push(n as u8);
}

/// Two sums of `b`, by words: they take both to agree.
fn sum(b: &[u8]) -> (u32, u32) {
    let (p, q) = sum_on((b.len() as u32, !(b.len() as u32)), b);
    (p ^ p >> 15, q ^ q >> 16)
}

/// The sums so far, `b` in them too.
#[must_use]
pub fn sum_on((mut p, mut q): (u32, u32), b: &[u8]) -> (u32, u32) {
    let mut on = |w: u32| {
        p = (p.rotate_left(5) ^ w).wrapping_mul(0x9E37_79B1);
        q = (q ^ w).wrapping_mul(0x85EB_CA6B).rotate_left(13);
    };
    let (four, rest) = b.as_chunks::<4>();
    // (a load each where they lie on words, as corners and texels do; four
    // where they don't)
    match rp_hal_mem::bytes_as_words(b) {
        Some(words) => words.iter().for_each(|&w| on(u32::from_le(w))),
        None => four.iter().for_each(|&w| on(u32::from_le_bytes(w))),
    }
    rest.iter().for_each(|&b| on(b.into()));
    (p, q)
}

/// Where one call read, the last few places: a model's corners, colors and
/// texture places mostly lie in one stretch, one after another for each
/// corner, and are asked for as three that begin a few bytes apart.
///
/// Iterate: a tracer (apitrace) writes each array a draw reads, whatever they
/// share. In Heretic's level (rec-20261230-050209, 8 s of it) 45% of what a
/// draw's arrays took was there twice in the same call. The call's program
/// stands still, so what was read once needs no second look.
#[derive(Default)]
pub struct Near {
    all: [(u32, u32); 4],
    next: usize,
}

impl Near {
    /// `len` bytes from `at` are read: the place that knows some of them,
    /// and where in them those begin and end; the place holds all of them
    /// from now on.
    pub fn read(&mut self, at: u32, len: usize) -> (usize, usize, usize) {
        let end = at.saturating_add(len as u32);
        for (k, had) in self.all.iter_mut().enumerate() {
            if at < had.1 && end > had.0 {
                let from = had.0.saturating_sub(at) as usize;
                let to = (end.min(had.1) - at) as usize;
                *had = (had.0.min(at), had.1.max(end));
                return (k, from, to);
            }
        }
        let k = self.next;
        self.all[k] = (at, end);
        self.next = (k + 1) % self.all.len();
        (k, len, len)
    }
}

/// The stretches kept already: the sums of each, and its number.
pub struct Seen {
    near: Near,
    all: Box<[(u32, u32, u32)]>,
    count: u32,
    /// What the call being answered read, on its way to the tape: the same
    /// memory for each. (Heretic asks 5,000 calls a frame, and with a new
    /// piece of the heap for each the X51v gave 2 frames a second for 15.)
    pub got: Vec<u8>,
}

impl Default for Seen {
    fn default() -> Self {
        Self::new()
    }
}

impl Seen {
    /// None kept yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            near: Near::default(),
            all: alloc::vec![(0, 0, 0); SMALL_SEEN + LARGE_SEEN].into(),
            count: 0,
            got: Vec::with_capacity(1 << 10),
        }
    }

    /// A call begins: what it reads is all to be told.
    pub fn begin(&mut self) {
        self.near = Near::default();
    }

    /// What a call read at `at`: short as it is, of a long one what it
    /// didn't read before.
    pub fn told(&mut self, at: u32, b: &[u8]) {
        if b.len() < LONG {
            return self.got.extend_from_slice(b);
        }
        let (_, from, to) = self.near.read(at, b.len());
        for b in [&b[..from], &b[to..]] {
            if b.len() < LONG {
                self.got.extend_from_slice(b);
            } else {
                self.put(b);
            }
        }
    }

    /// `b` as its number, or as it is where it is new: 0, then its bytes,
    /// and it has the next number.
    fn put(&mut self, b: &[u8]) {
        let (p, q) = sum(b);
        let to = &mut self.got;
        let k = if b.len() < LARGE {
            p as usize % SMALL_SEEN
        } else {
            SMALL_SEEN + p as usize % LARGE_SEEN
        };
        let at = &mut self.all[k];
        if at.2 != 0 && (at.0, at.1) == (p, q) {
            return number(to, at.2);
        }
        self.count += 1;
        *at = (p, q, self.count);
        to.push(0);
        to.extend_from_slice(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sums_are_the_same_wherever_the_bytes_lie() {
        let all: Vec<u8> = (0..300u32).map(|n| ((n * n) >> 3) as u8).collect();
        for len in [0, 1, 64, 67, 255] {
            let want = sum(&all[..len]);
            for at in 0..4 {
                let mut moved = std::vec![0xAA; at];
                moved.extend_from_slice(&all[..len]);
                assert_eq!(sum(&moved[at..]), want, "{len} bytes at {at}");
            }
        }
    }

    #[test]
    fn a_long_stretch_read_again_is_its_number() {
        let mut s = Seen::new();
        let mut told = |at, b: &[u8]| {
            s.got.clear();
            s.begin();
            s.told(at, b);
            s.got.clone()
        };
        assert_eq!(told(0, &[7; 64]).len(), 65);
        assert_eq!(told(0, &[7; 64]), [1]);
        assert_eq!(told(900, &[7; 64]), [1], "wherever it is");
        assert_eq!(told(0, &[7; 63]), [7; 63]);
    }

    #[test]
    fn a_large_one_is_not_forgotten_for_small_ones() {
        let mut s = Seen::new();
        let pose: Vec<u8> = (0..22_884u32).map(|n| ((n * n) >> 5) as u8).collect();
        s.told(0, &pose);
        for n in 0..20_000u32 {
            s.begin();
            s.told(9, &[n; 35].map(u32::to_le_bytes).concat());
        }
        s.got.clear();
        s.begin();
        s.told(0, &pose);
        assert_eq!(s.got, [1]);
    }

    #[test]
    fn what_a_call_read_already_is_not_told_again() {
        let all: Vec<u8> = (0..2000u32).map(|n| ((n * n) >> 5) as u8).collect();
        let mut s = Seen::new();
        s.told(5000, &all[..1000]);
        s.got.clear();
        // (the same corners' colors: 12 bytes on)
        s.told(5012, &all[12..1012]);
        assert_eq!(s.got, all[1000..1012]);
        s.got.clear();
        s.told(5020, &all[20..1012]);
        assert_eq!(s.got, []);
        // the next call may find other bytes there
        s.begin();
        s.told(5020, &all[20..84]);
        assert_eq!(s.got.len(), 65);
    }

    #[test]
    fn a_few_places_are_known_and_the_oldest_goes() {
        let mut n = Near::default();
        for k in 0..4u32 {
            assert_eq!(n.read(1000 * k, 100), (k as usize, 100, 100));
        }
        // round it on both sides, then all of that
        assert_eq!(n.read(990, 120), (1, 10, 110));
        assert_eq!(n.read(990, 120), (1, 0, 120));
        assert_eq!(n.read(9000, 100), (0, 100, 100));
        assert_eq!(n.read(0, 100), (1, 100, 100));
    }
}
