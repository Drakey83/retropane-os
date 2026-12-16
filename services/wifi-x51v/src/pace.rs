//! How far apart the generator's samples are taken (ADR-0029's source A,
//! [`crate::Seeding`]): every tick of the 32 kHz crystal while the core can
//! take them, further apart while it can't, and back again once it can.
//!
//! Iterate: a sampler that only ever backs off (ours, until kit os-0038)
//! pays for one busy moment for the rest of its run: four ticks missed
//! early on the X51v left every later sample 16 ticks apart, so a pass
//! meant to take 3 ms took 47 (96 samples x 16 / 32,768 Hz), and the 2 s
//! of sampling took 24.5 s of a busy loop while the owner used Music. A
//! network sender halves at a loss and climbs back (Linux's congestion
//! control): the same here, and a pass is bounded by time, so no spacing
//! can lengthen it.

/// The furthest apart samples are taken, in ticks.
pub const MAX: u32 = 16;
/// Samples taken in a row, none missed, before they come closer again.
pub const CALM: u32 = 64;

/// The spacing between samples, in ticks of the crystal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    step: u32,
    good: u32,
}

impl Default for Pace {
    fn default() -> Self {
        Self::new()
    }
}

impl Pace {
    /// Every tick.
    #[must_use]
    pub const fn new() -> Self {
        Self { step: 1, good: 0 }
    }

    /// Ticks to the next sample.
    #[must_use]
    pub const fn step(self) -> u32 {
        self.step
    }

    /// A sample taken in time.
    pub fn took(&mut self) {
        self.good += 1;
        if self.good >= CALM {
            self.good = 0;
            self.step = (self.step / 2).max(1);
        }
    }

    /// A tick missed: the core was busy.
    pub fn missed(&mut self) {
        self.good = 0;
        self.step = (self.step * 2).min(MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_busy_moment_doesnt_slow_the_rest() {
        let mut p = Pace::new();
        for _ in 0..9 {
            p.missed();
        }
        assert_eq!(p.step(), MAX, "backed off, no further");
        // kit os-0038: here it stayed for 65,000 samples
        for _ in 0..4 * CALM {
            p.took();
        }
        assert_eq!(p.step(), 1, "every tick again");
    }

    #[test]
    fn a_core_that_keeps_missing_stays_backed_off() {
        let mut p = Pace::new();
        for _ in 0..100 {
            p.missed();
            p.missed();
            for _ in 0..CALM - 1 {
                p.took();
            }
        }
        assert_eq!(p.step(), MAX);
    }

    /// The whole seed's time with four misses at its start, as os-0038 had:
    /// near the 2 s its samples last, not 24 (or 32).
    #[test]
    fn a_seed_with_early_misses_still_takes_about_two_seconds() {
        let mut p = Pace::new();
        let mut ticks = 0u64;
        for _ in 0..4 {
            p.missed();
        }
        for _ in 0..65_536 {
            ticks += u64::from(p.step());
            p.took();
        }
        assert!(ticks < 68_000, "{ticks} ticks of 32,768 a second");
    }
}
