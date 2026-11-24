//! A game's profile (G7a-2, `SYS_PROFILE`): where the kernel's samples of
//! the game's PC go in the game's own buffer.
//!
//! The kernel samples into a page of its own (the sampler runs in interrupt
//! mode, where the game's memory may not be mapped); the game drains that
//! page into its buffer with one call (a frame, say). [`Sink`] keeps the
//! buffer's place: each drain's samples go after the last, whole samples
//! only, and what no longer fits is counted, never written past the end.

/// Bytes a sample takes: the PC, then the caller (the HAL's
/// `rt::SAMPLE_BYTES`; the kernel checks they agree).
pub const SAMPLE_BYTES: u32 = 8;

/// The slowest and fastest timer rates a game may ask for (Hz): one sample
/// a frame at worst, and 10 kHz at most (a sample is ~1 us of interrupt; at
/// 10 kHz that is 1% of the core).
pub const HZ_RANGE: core::ops::RangeInclusive<u32> = 10..=10_000;
/// The fewest events between event samples (the HAL's own floor).
pub const EVERY_LEAST: u32 = 1_000;

/// The game's buffer and the place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sink {
    /// Its address in the game.
    pub va: u32,
    /// Its length (whole samples).
    pub len: u32,
    /// Bytes written so far.
    pub at: u32,
    /// Samples that didn't fit.
    pub dropped: u32,
}

impl Sink {
    /// A buffer at `va`, `len` bytes: word aligned, at least one sample,
    /// not wrapping the address space; its length rounded down to whole
    /// samples. `None` otherwise.
    #[must_use]
    pub const fn new(va: u32, len: u32) -> Option<Self> {
        let len = len - len % SAMPLE_BYTES;
        if !va.is_multiple_of(4) || len == 0 || va.checked_add(len).is_none() {
            return None;
        }
        Some(Self {
            va,
            len,
            at: 0,
            dropped: 0,
        })
    }

    /// `bytes` of new samples (whole samples) arrive: where the part that
    /// fits goes (the address and its length, possibly 0), the rest
    /// counted as dropped.
    pub const fn place(&mut self, bytes: u32) -> (u32, u32) {
        let bytes = bytes - bytes % SAMPLE_BYTES;
        let room = self.len - self.at;
        let n = if bytes < room { bytes } else { room };
        let to = self.va + self.at;
        self.at += n;
        self.dropped += (bytes - n) / SAMPLE_BYTES;
        (to, n)
    }

    /// Samples in the buffer.
    #[must_use]
    pub const fn samples(&self) -> u32 {
        self.at / SAMPLE_BYTES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_is_whole_samples_in_the_address_space() {
        assert_eq!(Sink::new(0x7800_0000, 4096).map(|s| s.len), Some(4096));
        assert_eq!(Sink::new(0x7800_0000, 4100).map(|s| s.len), Some(4096));
        assert_eq!(Sink::new(0x7800_0000, 8).map(|s| s.len), Some(8));
        assert_eq!(Sink::new(0x7800_0000, 7), None, "less than a sample");
        assert_eq!(Sink::new(0x7800_0002, 64), None, "unaligned");
        assert_eq!(Sink::new(0xFFFF_FFF0, 8).map(|s| s.len), Some(8));
        assert_eq!(Sink::new(0xFFFF_FFF8, 8), None, "ends past the last byte");
    }

    #[test]
    fn drains_follow_each_other_and_the_rest_is_counted() {
        let mut s = Sink::new(0x7800_1000, 40).unwrap();
        assert_eq!(s.place(16), (0x7800_1000, 16));
        assert_eq!(s.place(0), (0x7800_1010, 0));
        // 24 left: 32 arrive, 24 fit, one sample dropped.
        assert_eq!(s.place(32), (0x7800_1010, 24));
        assert_eq!((s.at, s.dropped, s.samples()), (40, 1, 5));
        // Full: everything dropped, nothing written.
        assert_eq!(s.place(16), (0x7800_1028, 0));
        assert_eq!((s.at, s.dropped), (40, 3));
        // A part sample is never counted or written.
        let mut t = Sink::new(0x7800_0000, 16).unwrap();
        assert_eq!(t.place(12), (0x7800_0000, 8));
        assert_eq!((t.at, t.dropped), (8, 0));
    }
}
