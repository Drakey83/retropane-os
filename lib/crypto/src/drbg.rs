//! ADR-0029's random number generator: a pool that condenses measured
//! noise with SHA-256 under SP 800-90B's two health tests, and a ChaCha20
//! generator with fast key erasure that it seeds.
//!
//! Rule 0 (vendor way; ours; why it wins): Windows Mobile's `CeGenRandom`
//! and the 2005 drivers seeded from the tick count and process state, with
//! no measurement of what they held and no check that a source still
//! worked. Ours counts only noise measured on the X51v (source A, the
//! 32 kHz crystal's interrupts timed by the core clock: 0.0629 bit a
//! sample by NIST's `ea_non_iid`, docs/hw/entropy.md), credits half of it,
//! refuses a seed until 256 bits are credited (ADR-0029 rule 4), stops at
//! once on a stuck or biased source (the repetition count and adaptive
//! proportion tests, cut-offs from the measured entropy), and the
//! generator throws its key away after every request, so a later memory
//! leak can't reveal an earlier output (Bernstein's fast key erasure, the
//! design OpenBSD's and Linux's `getrandom` use today).

use crate::Sha256;
use crate::chacha::ChaCha20;

/// Source A's measured min-entropy, in millibits a sample (0.0629 bit,
/// SP 800-90B `ea_non_iid` on the X51v, entropy.md).
pub const SOURCE_A_MILLIBITS: u32 = 63;
/// The repetition count test's cut-off for source A: `1 + ceil(20 / H)`
/// identical samples in a row (SP 800-90B §4.4.1, a false alarm once in
/// 2^20).
pub const RCT_CUTOFF: u32 = 319;
/// The adaptive proportion test's window (§4.4.2, non-binary samples).
pub const APT_WINDOW: u32 = 512;
/// Its cut-off for source A: the window's first value seen this many
/// times fails (the binomial at `2^-H`, a false alarm once in 2^20).
pub const APT_CUTOFF: u32 = 509;
/// Bits credited before a seed is given (ADR-0029 rule 4).
pub const SEED_BITS: u32 = 256;

/// Why the pool gives no seed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotReady {
    /// Fewer than [`SEED_BITS`] credited: this many so far.
    Short(u32),
    /// A health test failed: the source is stuck or biased.
    Unhealthy,
}

/// The pool: every sample hashed in, credit counted at half the measured
/// rate, both health tests on every sample.
#[derive(Clone)]
pub struct Pool {
    hash: Sha256,
    samples: u32,
    millibits: u32,
    last: u16,
    run: u32,
    apt_first: u16,
    apt_seen: u32,
    apt_at: u32,
    failed: bool,
}

impl Pool {
    /// An empty pool for a source of `millibits` a sample (measured).
    #[must_use]
    pub const fn new(millibits: u32) -> Self {
        Self {
            hash: Sha256::new(),
            samples: 0,
            millibits,
            last: 0,
            run: 0,
            apt_first: 0,
            apt_seen: 0,
            apt_at: 0,
            failed: false,
        }
    }

    /// One raw sample, hashed in and tested.
    pub fn add(&mut self, s: u16) {
        self.hash.update(&s.to_le_bytes());
        // the repetition count test
        if self.samples > 0 && s == self.last {
            self.run += 1;
            if self.run >= RCT_CUTOFF {
                self.failed = true;
            }
        } else {
            self.run = 1;
        }
        self.last = s;
        // the adaptive proportion test
        if self.apt_at == 0 {
            self.apt_first = s;
            self.apt_seen = 1;
        } else if s == self.apt_first {
            self.apt_seen += 1;
            if self.apt_seen >= APT_CUTOFF {
                self.failed = true;
            }
        }
        self.apt_at = (self.apt_at + 1) % APT_WINDOW;
        self.samples = self.samples.saturating_add(1);
    }

    /// Anything else mixed in, credited nothing (ADR-0029 R1).
    pub fn mix(&mut self, data: &[u8]) {
        self.hash.update(data);
    }

    /// Bits credited so far: half the measured rate.
    #[must_use]
    pub fn credited(&self) -> u32 {
        let milli = u64::from(self.samples) * u64::from(self.millibits) / 2;
        u32::try_from(milli / 1000).unwrap_or(u32::MAX)
    }

    /// Samples taken.
    #[must_use]
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// The seed, once [`SEED_BITS`] are credited and no test failed.
    pub fn seed(self) -> Result<[u8; 32], NotReady> {
        if self.failed {
            return Err(NotReady::Unhealthy);
        }
        let c = self.credited();
        if c < SEED_BITS {
            return Err(NotReady::Short(c));
        }
        Ok(self.hash.finish())
    }
}

/// ChaCha20 with fast key erasure: each request's first block's first
/// 32 bytes become the next key, the rest is output, the old key is gone.
pub struct Generator {
    key: [u8; 32],
}

impl Generator {
    /// Seeded from a [`Pool::seed`].
    #[must_use]
    pub fn new(seed: [u8; 32]) -> Self {
        Self { key: seed }
    }

    /// `out` filled with random bytes; the key replaced before returning.
    pub fn fill(&mut self, out: &mut [u8]) {
        let mut c = ChaCha20::new(&self.key, &[0; 12]);
        let first = c.block(0);
        for (k, w) in self.key.as_chunks_mut::<4>().0.iter_mut().zip(&first[..8]) {
            k.copy_from_slice(&w.to_le_bytes());
        }
        let mut counter = 1u32;
        let mut words = first;
        let mut from = 8usize;
        for chunk in out.chunks_mut(4) {
            if from == 16 {
                words = c.block(counter);
                counter += 1;
                from = 0;
            }
            chunk.copy_from_slice(&words[from].to_le_bytes()[..chunk.len()]);
            from += 1;
        }
        c.wipe();
        words.fill(0);
    }

    /// 32 random bytes.
    pub fn bytes32(&mut self) -> [u8; 32] {
        let mut b = [0u8; 32];
        self.fill(&mut b);
        b
    }
}

impl Drop for Generator {
    fn drop(&mut self) {
        self.key.fill(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noisy(n: u32) -> Pool {
        let mut p = Pool::new(SOURCE_A_MILLIBITS);
        // five values 24 cycles apart, as source A reads on the X51v
        let mut x = 0x1234_5678u32;
        for _ in 0..n {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            p.add(18_984 + 24 * (x % 5) as u16);
        }
        p
    }

    #[test]
    fn no_seed_before_256_bits_are_credited() {
        // 8,140 samples at half of 0.063 bit: 256 bits
        assert_eq!(noisy(8_000).seed(), Err(NotReady::Short(252)));
        assert!(noisy(8_200).seed().is_ok());
    }

    #[test]
    fn a_stuck_source_fails_the_repetition_count_test() {
        let mut p = noisy(9_000);
        for _ in 0..RCT_CUTOFF {
            p.add(19_000);
        }
        assert_eq!(p.seed(), Err(NotReady::Unhealthy));
        let mut p = noisy(9_000);
        for _ in 0..RCT_CUTOFF - 2 {
            p.add(19_000);
        }
        p.add(19_024);
        assert!(p.seed().is_ok(), "a run one short of the cut-off passes");
    }

    #[test]
    fn a_biased_source_fails_the_adaptive_proportion_test() {
        // one value 255 times in 256: runs too short for the repetition
        // count (255 < 319), but 510 of a window of 512 (the cut-off 509;
        // one break in 64, 504 a window, passes, as it should)
        let mut p = Pool::new(SOURCE_A_MILLIBITS);
        for i in 0..APT_WINDOW * 20 {
            p.add(if i % 256 == 255 { 2 } else { 1 });
        }
        assert_eq!(p.seed(), Err(NotReady::Unhealthy));
    }

    #[test]
    fn the_generator_erases_its_key_and_never_repeats() {
        let seed = noisy(9_000).seed().unwrap();
        let mut g = Generator::new(seed);
        let k0 = g.key;
        let a = g.bytes32();
        assert_ne!(g.key, k0, "the key replaced");
        let b = g.bytes32();
        assert_ne!(a, b);
        // the first output is the first block's second half (RFC 8439)
        let block = ChaCha20::new(&seed, &[0; 12]).block(0);
        let mut want = [0u8; 32];
        for (w, x) in want.as_chunks_mut::<4>().0.iter_mut().zip(&block[8..]) {
            w.copy_from_slice(&x.to_le_bytes());
        }
        assert_eq!(a, want);
        // a long request runs on to the next blocks
        let mut long = [0u8; 100];
        g.fill(&mut long);
        assert!(long[64..].iter().any(|&b| b != 0));
    }

    #[test]
    fn mixed_bytes_change_the_seed_but_earn_nothing() {
        let a = noisy(9_000);
        let mut b = noisy(9_000);
        b.mix(b"uncounted");
        assert_eq!(a.credited(), b.credited());
        assert_ne!(a.seed().unwrap(), b.seed().unwrap());
    }
}
