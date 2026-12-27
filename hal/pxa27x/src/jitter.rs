//! ADR-0029's source A taken by the timer's own interrupt: the 32 kHz
//! crystal's ticks timed by the core clock as the interrupt is entered,
//! kept in a ring for whoever hashes them. The loop only empties the ring.
//!
//! Rule 0. Linux stirs interrupt times into its pool as they happen to
//! come and never waits for one kind; the textbook collector (ours, until
//! 2026-12-25) spins on the ticks: 4.4 s of the OS's loop in slices of 3 to
//! 10 ms a pass, so a start's first join or station either waited or made
//! the screen late (R888, R1099, quality audit C113). Here the crystal's
//! own interrupt re-arms itself for the next tick: the whole seed takes
//! 2 s beside the screen for a few microseconds a tick, and none of the
//! loop's time but the hashing.
//!
//! A sample's jitter is as measured (0.0629 bit, `rp-noise` run 4, the same
//! two crystals at the same place). An interrupt taken late (the core busy,
//! interrupts masked) adds its own delay to the crystals' jitter, and a sum
//! with something independent is never easier to guess than one part.

use crate::soc::OstChannels;
use rp_hal_api::RegisterBus;

/// The timer channel sampled (counting the 32 kHz clock only with OMCR bit
/// 6, docs/hw/entropy.md: `0xC1`).
pub const CHANNEL: u8 = 5;
const MODE: u32 = 0xC1;
/// The furthest apart samples are taken, in ticks.
pub const FURTHEST: u32 = 16;
/// Samples in a row, none missed, before they come closer again.
pub const CALM: u32 = 64;
/// Undrained this many ticks (2 s): nobody is reading, so it stops.
pub const LEFT: u32 = 65_536;

/// The sampler, its ring lent by the program.
pub struct Jitter<'r> {
    ring: &'r mut [u16],
    /// Samples put in and taken out, counted on (their difference: held).
    put: u32,
    got: u32,
    /// The match armed, and the cycle count at the tick before.
    at: u32,
    prev: Option<u32>,
    step: u32,
    good: u32,
    /// The count at the last drain.
    drained: u32,
    /// Ticks missed and synced past, and samples the full ring had no room
    /// for (never counted as taken).
    pub missed: u32,
    /// See [`Self::missed`].
    pub lost: u32,
    /// Still sampling.
    on: bool,
}

impl<'r> Jitter<'r> {
    /// The channel started and its first match armed. Call with IRQs
    /// masked (as every method that takes the channels).
    pub fn start<B: RegisterBus>(ring: &'r mut [u16], ost: &mut OstChannels<B>) -> Self {
        ost.set_mode(CHANNEL, 0);
        ost.set_mode(CHANNEL, MODE);
        ost.set_count(CHANNEL, 0);
        let mut j = Self {
            ring,
            put: 0,
            got: 0,
            at: 0,
            prev: None,
            step: 1,
            good: 0,
            drained: 0,
            missed: 0,
            lost: 0,
            on: true,
        };
        j.sync(ost);
        j
    }

    /// Whether it still samples.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.on
    }

    /// The match's interrupt, entered at `cycles`: the sample kept, the
    /// next tick armed.
    pub fn tick<B: RegisterBus>(&mut self, ost: &mut OstChannels<B>, cycles: u32) {
        if !self.on {
            ost.disarm_match(CHANNEL);
            return;
        }
        if let Some(p) = self.prev.replace(cycles) {
            let held = self.put.wrapping_sub(self.got) as usize;
            if held < self.ring.len() {
                let i = self.put as usize % self.ring.len();
                self.ring[i] = cycles.wrapping_sub(p) as u16;
                self.put = self.put.wrapping_add(1);
            } else {
                self.lost = self.lost.wrapping_add(1);
            }
        }
        if self.at.wrapping_sub(self.drained) > LEFT {
            self.stop(ost);
            return;
        }
        self.good += 1;
        if self.good >= CALM {
            self.good = 0;
            self.step = (self.step / 2).max(1);
        }
        self.at = self.at.wrapping_add(self.step);
        if !ost.arm_match_ahead(CHANNEL, self.at) {
            // that tick is gone already: further apart, and the time
            // across the gap is no sample
            self.missed = self.missed.wrapping_add(1);
            self.good = 0;
            self.step = (self.step * 2).min(FURTHEST);
            self.sync(ost);
        }
    }

    /// A match armed ahead of the count, whatever it is now.
    fn sync<B: RegisterBus>(&mut self, ost: &mut OstChannels<B>) {
        self.prev = None;
        let mut margin = 2;
        while margin <= 4096 {
            self.at = ost.count(CHANNEL).wrapping_add(margin);
            if ost.arm_match_ahead(CHANNEL, self.at) {
                return;
            }
            margin *= 2;
        }
        // the crystal's count can't be met: the source is refused
        self.stop(ost);
    }

    /// The oldest samples held, `out` full at most: how many. The reader
    /// is still there.
    pub fn drain(&mut self, out: &mut [u16]) -> usize {
        let n = (self.put.wrapping_sub(self.got) as usize).min(out.len());
        for o in &mut out[..n] {
            *o = self.ring[self.got as usize % self.ring.len()];
            self.got = self.got.wrapping_add(1);
        }
        self.drained = self.at;
        n
    }

    /// Stopped, the channel off; what the ring holds stays to be drained.
    pub fn stop<B: RegisterBus>(&mut self, ost: &mut OstChannels<B>) {
        self.on = false;
        ost.disarm_match(CHANNEL);
        ost.set_mode(CHANNEL, 0);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::soc::ost_reg;
    use std::vec::Vec;

    /// The OS timer as `OstChannels` uses it, its count moved by the test
    /// and by `slip` at every read (a slow bus).
    #[derive(Default)]
    struct Timer {
        count: u32,
        at: u32,
        status: u32,
        enable: u32,
        mode: u32,
        slip: u32,
    }

    impl RegisterBus for Timer {
        fn read32(&mut self, off: usize) -> u32 {
            match off {
                ost_reg::OSSR => self.status,
                ost_reg::OIER => self.enable,
                o if o == ost_reg::OSCR4 + 4 => {
                    self.count += self.slip;
                    self.count
                }
                _ => 0,
            }
        }
        fn write32(&mut self, off: usize, v: u32) {
            match off {
                ost_reg::OSSR => self.status &= !v,
                ost_reg::OIER => self.enable = v,
                o if o == ost_reg::OSCR4 + 4 => self.count = v,
                o if o == ost_reg::OSMR4 + 4 => self.at = v,
                0xC4 => self.mode = v,
                _ => {}
            }
        }
    }

    impl Timer {
        /// The crystal on by one tick: whether the match fired.
        fn step(&mut self) -> bool {
            self.count += 1;
            if self.count == self.at && self.enable & 1 << CHANNEL != 0 {
                self.status |= 1 << CHANNEL;
                return true;
            }
            false
        }
    }

    #[test]
    fn every_tick_is_a_sample_in_order_and_none_of_the_loop_s_time() {
        let mut ring = [0u16; 256];
        let mut ost = OstChannels(Timer::default());
        let mut j = Jitter::start(&mut ring, &mut ost);
        assert_eq!(ost.0.mode, MODE);
        let (mut all, mut c) = (Vec::new(), 0u32);
        for k in 0..1000u32 {
            // each tick 19,000 cycles and a little
            c = c.wrapping_add(19_000 + k % 7);
            if ost.0.step() {
                j.tick(&mut ost, c);
            }
            if k % 100 == 99 {
                let mut out = [0u16; 256];
                let n = j.drain(&mut out);
                all.extend_from_slice(&out[..n]);
            }
        }
        assert!(all.len() > 990, "{}", all.len());
        assert!(all.iter().all(|s| (19_000..19_007).contains(s)));
        assert_eq!((j.missed, j.lost), (0, 0));
    }

    #[test]
    fn a_full_ring_loses_new_samples_and_a_reader_gone_stops_it() {
        let mut ring = [0u16; 8];
        let mut ost = OstChannels(Timer::default());
        let mut j = Jitter::start(&mut ring, &mut ost);
        let mut ticks = 0u32;
        while j.on() {
            ticks += 1;
            assert!(ticks < LEFT + 10, "it never stops");
            if ost.0.step() {
                j.tick(&mut ost, ticks * 100);
            }
        }
        assert!(ticks > LEFT);
        assert!(j.lost > 60_000);
        assert_eq!((ost.0.enable, ost.0.mode), (0, 0), "the channel left off");
        let mut out = [0u16; 16];
        assert_eq!(j.drain(&mut out), 8, "what it held is still there");
        assert_eq!(j.drain(&mut out), 0);
    }

    #[test]
    fn a_core_too_slow_for_every_tick_samples_further_apart_then_closer() {
        let mut ring = [0u16; 4096];
        let mut ost = OstChannels(Timer::default());
        let mut j = Jitter::start(&mut ring, &mut ost);
        // each look at the count costs three ticks
        ost.0.slip = 3;
        for t in 0..2000u32 {
            if ost.0.step() {
                j.tick(&mut ost, t);
            }
        }
        assert!(j.on() && j.missed > 0 && j.step > 3, "{}", j.step);
        let held = j.put;
        ost.0.slip = 0;
        for t in 2000..6000u32 {
            if ost.0.step() {
                j.tick(&mut ost, t);
            }
        }
        assert_eq!(j.step, 1, "every tick again");
        // (from 16 apart it takes 1,920 ticks to come back to every one)
        assert!(j.put > held + 1900, "{}", j.put - held);
    }

    #[test]
    fn a_count_that_can_t_be_met_is_refused_not_waited_for() {
        let mut ring = [0u16; 8];
        let mut ost = OstChannels(Timer {
            slip: 10_000,
            ..Timer::default()
        });
        let j = Jitter::start(&mut ring, &mut ost);
        assert!(!j.on());
    }
}
