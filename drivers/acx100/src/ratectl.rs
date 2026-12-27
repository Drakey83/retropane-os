//! Picking each data frame's rate (R655 (2); acx100.md "Rate control").
//!
//! Rule 0. Windows Mobile's driver (`FUN_024f6cb8`) steps one rate at a
//! time, at most once a second and only after 30 frames, from the share of
//! "bad" frames: a link that falls from 11 to 2 Mbit/s takes seconds to
//! follow, one that improves climbs a step a second, and a quiet link (a
//! few frames a second, a handheld's usual) never decides at all. Linux's
//! Minstrel keeps a success average per rate and samples others a tenth of
//! the time, deciding every 100 ms. Ours is Minstrel's idea fitted to this
//! radio's four rates and a handheld's traffic:
//! - **Every attempt counts at once**: the chip reports each frame's ACK
//!   failures (`TxDone` result byte 1), so one frame sent with three tries
//!   is three samples, folded in as it finishes, never held for a window.
//! - **The choice is the least air per frame delivered**: each rate's
//!   exact 802.11b airtime for this frame's length (DIFS, the mean backoff,
//!   the preamble long or short, the payload, SIFS and the ACK) over its
//!   success chance, in integers (the PXA270 has no FPU), so a short frame
//!   and a long one can rightly pick different rates.
//! - **Sampling only where it could win**: a rate is tried (one frame in
//!   [`SAMPLE_EVERY`]) only if, sent perfectly, it would beat the best
//!   rate's expected airtime: a good 11 Mbit/s link never wastes a frame on
//!   1 Mbit/s, and a failing one finds its way back up within a few frames.
//! - **The firmware's own fallback is read, not fought**: the rate a frame
//!   actually went at (`TxDone::rate`) is credited with its delivery, the
//!   asked rate with its failures.

/// The radio's rates in 100 kbit/s, slowest first (the descriptor's code),
/// beside their element bits ([`crate::frame::rate`]).
pub const CODES: [u8; 4] = [10, 20, 55, 110];
const BITS: [u8; 4] = [
    crate::frame::rate::R1,
    crate::frame::rate::R2,
    crate::frame::rate::R5_5,
    crate::frame::rate::R11,
];
/// One frame in this many tries a rate that could beat the best.
pub const SAMPLE_EVERY: u16 = 16;
/// Success chances are fractions of this.
pub const ONE: u32 = 1 << 16;
/// An untried rate's chance: optimistic, so the first frame goes at the
/// fastest rate both sides have, and three failures bring it down.
const PRIOR: u32 = ONE * 3 / 4;
/// Each attempt moves the average an eighth of the way.
const WEIGHT: u32 = 8;

/// One frame's attempt on the air, in microseconds: DIFS (50), the mean
/// backoff (CWmin 31 slots of 20 us, half on average: 310), the preamble
/// and header (192 long, 96 short; 1 Mbit/s is always long), the frame and
/// its FCS, SIFS (10) and the ACK (14 bytes at the basic rate below).
#[must_use]
pub const fn airtime_us(code: u8, len: usize, short: bool) -> u32 {
    let pre = if short && code != 10 { 96 } else { 192 };
    let data = ((len as u32 + 4) * 8 * 10).div_ceil(code as u32);
    let ack_code = if code >= 20 { 20 } else { 10 };
    let ack = pre + (14 * 8 * 10) / ack_code;
    50 + 310 + pre + data + 10 + ack
}

/// The rate chooser for one association.
#[derive(Clone, Copy, Debug)]
pub struct RateCtl {
    allowed: u8,
    short: bool,
    /// Each rate's chance an attempt is acknowledged, of [`ONE`].
    p: [u32; 4],
    /// Attempts counted per rate (saturating; for the log).
    tries: [u32; 4],
    /// Frames delivered per rate (for the log).
    sent: [u32; 4],
    since_sample: u16,
    seed: u32,
    /// The rate the last [`Self::pick`] sampled, if it sampled.
    sampling: Option<usize>,
}

impl RateCtl {
    /// For a network whose rates both sides have are `allowed` (element
    /// bits) and whose short preamble is `short`; `seed` varies the
    /// sampling order (any value; ADR-0029's generator gives one).
    #[must_use]
    pub fn new(allowed: u8, short: bool, seed: u32) -> Self {
        let allowed = if allowed & 0x0F == 0 {
            BITS[0]
        } else {
            allowed & 0x0F
        };
        Self {
            allowed,
            short,
            p: [PRIOR; 4],
            tries: [0; 4],
            sent: [0; 4],
            since_sample: 0,
            seed: seed | 1,
            sampling: None,
        }
    }

    fn ok(&self, i: usize) -> bool {
        self.allowed & BITS[i] != 0
    }

    /// Expected air per delivered frame, compared without division:
    /// `a` better than `b` when `p_a / t_a > p_b / t_b`.
    fn better(&self, a: usize, b: usize, len: usize) -> bool {
        let ta = u64::from(airtime_us(CODES[a], len, self.short));
        let tb = u64::from(airtime_us(CODES[b], len, self.short));
        u64::from(self.p[a]) * tb > u64::from(self.p[b]) * ta
    }

    /// The rate the best average says, for a frame of `len` bytes.
    #[must_use]
    pub fn best(&self, len: usize) -> u8 {
        CODES[self.best_index(len)]
    }

    fn best_index(&self, len: usize) -> usize {
        let mut best = None;
        for i in 0..4 {
            if !self.ok(i) {
                continue;
            }
            best = match best {
                Some(b) if !self.better(i, b, len) => Some(b),
                _ => Some(i),
            };
        }
        best.unwrap_or(0)
    }

    /// The rate for the next data frame of `len` bytes (in 100 kbit/s, the
    /// descriptor's code): the best, or one frame in [`SAMPLE_EVERY`] a
    /// rate that could beat it.
    pub fn pick(&mut self, len: usize) -> u8 {
        let b = self.best_index(len);
        self.sampling = None;
        self.since_sample += 1;
        if self.since_sample >= SAMPLE_EVERY {
            self.since_sample = 0;
            let tb = u64::from(airtime_us(CODES[b], len, self.short));
            // a rate sent perfectly beats the best's expected air
            let mut could = [0usize; 4];
            let mut n = 0;
            for (i, &code) in CODES.iter().enumerate() {
                let ti = u64::from(airtime_us(code, len, self.short));
                if i != b && self.ok(i) && u64::from(ONE) * tb > u64::from(self.p[b]) * ti {
                    could[n] = i;
                    n += 1;
                }
            }
            if n > 0 {
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 17;
                self.seed ^= self.seed << 5;
                let i = could[self.seed as usize % n];
                self.sampling = Some(i);
                return CODES[i];
            }
        }
        CODES[b]
    }

    /// A data frame's result: `asked` the rate given (a code), `acked`
    /// whether it was delivered, `ack_failures` the chip's count (result
    /// byte 1), `went` the rate it finally went at.
    pub fn report(&mut self, asked: u8, acked: bool, ack_failures: u8, went: u8) {
        let Some(a) = CODES.iter().position(|&c| c == asked) else {
            return;
        };
        let w = CODES.iter().position(|&c| c == went).unwrap_or(a);
        let fails = u32::from(ack_failures).min(15);
        if w == a {
            // every attempt at the asked rate: the failed ones (at least
            // one when it wasn't delivered), then the delivered one
            for _ in 0..fails.max(u32::from(!acked)) {
                self.fold(a, false);
            }
            if acked {
                self.fold(a, true);
            }
        } else {
            // the firmware fell back: the asked rate failed at least once,
            // the rate it went at delivered (or not)
            self.fold(a, false);
            self.fold(w, acked);
        }
        if acked {
            self.sent[w] = self.sent[w].saturating_add(1);
        }
    }

    fn fold(&mut self, i: usize, ok: bool) {
        let target = if ok { ONE } else { 0 };
        let p = self.p[i];
        self.p[i] = if target > p {
            p + (target - p) / WEIGHT
        } else {
            p - (p - target) / WEIGHT
        };
        self.tries[i] = self.tries[i].saturating_add(1);
    }

    /// Per rate (slowest first): the success chance in percent, attempts
    /// and frames delivered, for the log.
    #[must_use]
    pub fn table(&self) -> [(u8, u32, u32); 4] {
        let mut t = [(0, 0, 0); 4];
        for i in 0..4 {
            t[i] = ((self.p[i] * 100 / ONE) as u8, self.tries[i], self.sent[i]);
        }
        t
    }

    /// Whether frames go with the short preamble (the network offers it).
    #[must_use]
    pub fn short(&self) -> bool {
        self.short
    }

    /// Whether the last pick sampled (for the log).
    #[must_use]
    pub fn sampled(&self) -> bool {
        self.sampling.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::rate::{R1, R2, R5_5, R11};

    const ALL: u8 = R1 | R2 | R5_5 | R11;

    #[test]
    fn airtime_is_802_11b_s_own() {
        // 1500 bytes and the FCS at 11 Mbit/s, long preamble: 1094 us of frame
        assert_eq!(airtime_us(110, 1500, false), 360 + 192 + 1094 + 10 + 248);
        // at 1 Mbit/s: 12032 us of frame, its ACK at 1 Mbit/s
        assert_eq!(
            airtime_us(10, 1500, false),
            360 + 192 + 12032 + 10 + 192 + 112
        );
        // short preamble saves 96 us twice, never at 1 Mbit/s
        assert_eq!(
            airtime_us(110, 100, false) - airtime_us(110, 100, true),
            192
        );
        assert_eq!(airtime_us(10, 100, false), airtime_us(10, 100, true));
    }

    #[test]
    fn a_clean_link_runs_at_11_and_never_samples_slower_rates() {
        let mut r = RateCtl::new(ALL, true, 7);
        for _ in 0..200 {
            let c = r.pick(1400);
            assert_eq!(c, 110, "nothing slower can beat a clean 11");
            r.report(c, true, 0, c);
        }
        assert!(r.table()[3].0 >= 99);
    }

    #[test]
    fn a_failing_11_falls_to_the_best_working_rate_within_a_few_frames() {
        let mut r = RateCtl::new(ALL, true, 7);
        let mut first_off = None;
        for n in 0..300 {
            let c = r.pick(1400);
            // 11 never gets through, 5.5 always does
            let ok = c != 110;
            r.report(c, ok, if ok { 0 } else { 7 }, c);
            if c != 110 && first_off.is_none() {
                first_off = Some(n);
            }
        }
        assert!(first_off.unwrap() <= 2, "{first_off:?}");
        assert_eq!(r.best(1400), 55);
        // 11 is still tried now and then (it could win), the rest at 5.5
        let t = r.table();
        assert!(t[2].2 > 250, "{t:?}");
    }

    #[test]
    fn a_recovered_11_is_found_again_by_sampling() {
        let mut r = RateCtl::new(ALL, true, 99);
        for _ in 0..100 {
            let c = r.pick(1400);
            r.report(c, c != 110, if c == 110 { 7 } else { 0 }, c);
        }
        assert_eq!(r.best(1400), 55);
        let mut back = None;
        for n in 0..400 {
            let c = r.pick(1400);
            r.report(c, true, 0, c);
            if r.best(1400) == 110 {
                back = Some(n);
                break;
            }
        }
        assert!(back.unwrap() < 200, "{back:?}");
    }

    #[test]
    fn only_rates_both_sides_have_are_picked() {
        let mut r = RateCtl::new(R1 | R2, false, 3);
        for _ in 0..100 {
            let c = r.pick(500);
            assert!(c == 10 || c == 20, "{c}");
            r.report(c, true, 0, c);
        }
        assert_eq!(r.best(500), 20);
        // a network with no rate of ours still gets 1 Mbit/s
        assert_eq!(RateCtl::new(0, false, 1).pick(10), 10);
    }

    #[test]
    fn the_firmware_s_fallback_credits_the_rate_it_went_at() {
        let mut r = RateCtl::new(ALL, true, 5);
        let before = r.table();
        r.report(110, true, 2, 55);
        let t = r.table();
        assert!(t[3].0 < before[3].0, "11 failed once");
        assert!(t[2].0 > before[2].0, "5.5 delivered");
        assert_eq!(t[2].2, 1);
        // an unknown code is ignored
        r.report(33, true, 0, 33);
        assert_eq!(r.table(), t);
    }

    #[test]
    fn retries_at_the_same_rate_each_count() {
        let mut a = RateCtl::new(ALL, true, 5);
        let mut b = a;
        a.report(110, true, 0, 110);
        b.report(110, true, 3, 110);
        assert_eq!(a.table()[3].1, 1);
        assert_eq!(
            b.table()[3].1,
            4,
            "three failed tries and the delivered one"
        );
        assert!(b.table()[3].0 < a.table()[3].0);
    }
}
