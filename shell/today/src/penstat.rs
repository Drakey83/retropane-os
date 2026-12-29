//! What the pen's positions were like, for the drivers' record
//! (docs/drivers/touch.toml, R1151): over each touch of [`LONG_MS`] or more,
//! how many positions a second reached the shell and, when it was held
//! still, how far they wandered. The two figures `rp-wmdrivers` takes from
//! Dell's driver under Windows Mobile (`touch_rate`, `touch_jitter`).
//!
//! Rule 0: a vendor tunes this on a bench with a robot's finger. Ours is
//! counted from every real touch in every run log, for a histogram of 16
//! steps and a few words of RAM: no test program, nothing kept or sent.

/// The shortest touch counted, the length `rp-wmdrivers` asks for less its
/// landing.
pub const LONG_MS: u32 = 2_500;
/// The landing, left out (as `rp-wmdrivers` does).
pub const LANDING_MS: u32 = 300;
/// How far (pixels) a held pen may wander and still be held still.
pub const STILL: i32 = 12;
const STEPS: usize = 16;

/// The last long touch of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Positions a second in the last long touch that moved.
    pub rate: Option<u32>,
    /// The 90th percentile step (pixels) of the last one held still, and
    /// how many steps it is of.
    pub jitter: Option<(u32, u32)>,
}

/// A touch being followed.
#[derive(Clone, Copy, Debug)]
pub struct PenStat {
    began: Option<(u32, (i32, i32))>,
    last: (u32, (i32, i32)),
    steps: [u16; STEPS],
    n: u32,
    still: bool,
    seen: Seen,
}

impl PenStat {
    /// Nothing seen.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            began: None,
            last: (0, (0, 0)),
            steps: [0; STEPS],
            n: 0,
            still: true,
            seen: Seen {
                rate: None,
                jitter: None,
            },
        }
    }

    /// The pen landed at `ms`.
    pub fn down(&mut self, ms: u32, at: (i32, i32)) {
        *self = Self {
            began: Some((ms, at)),
            last: (ms, at),
            seen: self.seen,
            ..Self::new()
        };
    }

    /// A position handed on at `ms`.
    pub fn moved(&mut self, ms: u32, at: (i32, i32)) {
        let Some((began, _)) = self.began else { return };
        if ms.wrapping_sub(began) < LANDING_MS {
            return;
        }
        if self.n == 0 {
            // the touch counts from here
            self.began = Some((ms.wrapping_sub(LANDING_MS), at));
            self.last = (ms, at);
            self.n = 1;
            return;
        }
        let (_, from) = self.began.unwrap_or_default();
        self.still &= far(from, at) <= STILL * STILL;
        let d = far(self.last.1, at).unsigned_abs().isqrt() as usize;
        let s = &mut self.steps[d.min(STEPS - 1)];
        *s = s.saturating_add(1);
        self.last = (ms, at);
        self.n += 1;
    }

    /// The pen lifted at `ms`: a long touch's figures are kept.
    pub fn up(&mut self, ms: u32) {
        let Some((began, _)) = self.began.take() else {
            return;
        };
        let long = ms.wrapping_sub(began);
        if long < LONG_MS + LANDING_MS || self.n < 2 {
            return;
        }
        let steps = self.n - 1;
        if self.still {
            let mut left = steps - steps / 10;
            for (d, &c) in (0u32..).zip(&self.steps) {
                left = left.saturating_sub(u32::from(c));
                if left == 0 {
                    self.seen.jitter = Some((d, steps));
                    break;
                }
            }
        } else {
            self.seen.rate = Some(steps * 1_000 / (long - LANDING_MS));
        }
    }

    /// The figures so far.
    #[must_use]
    pub const fn seen(&self) -> Seen {
        self.seen
    }
}

impl Default for PenStat {
    fn default() -> Self {
        Self::new()
    }
}

/// The distance between two places, squared.
fn far(a: (i32, i32), b: (i32, i32)) -> i32 {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    x * x + y * y
}

#[cfg(test)]
mod tests {
    use super::{LANDING_MS, PenStat, Seen};

    /// A touch of `ms` at a position every `every` ms, each where `at` says.
    fn touch(p: &mut PenStat, ms: u32, every: u32, at: impl Fn(u32) -> (i32, i32)) {
        p.down(1_000, at(0));
        for k in 1..=ms / every {
            p.moved(1_000 + k * every, at(k));
        }
        p.up(1_000 + ms);
    }

    #[test]
    fn a_drag_gives_its_rate_and_no_jitter() {
        let mut p = PenStat::new();
        touch(&mut p, 3_300, 10, |k| (100 + k as i32, 200));
        assert_eq!(p.seen().jitter, None);
        let rate = p.seen().rate.unwrap();
        assert!((99..=101).contains(&rate), "{rate}");
    }

    #[test]
    fn a_still_pen_gives_its_90th_percentile_step() {
        // one step in twenty is 5 pixels out and back, the rest one pixel
        let mut p = PenStat::new();
        touch(&mut p, 3_300, 10, |k| {
            (100 + (k % 2) as i32 + if k % 40 == 0 { 5 } else { 0 }, 200)
        });
        assert_eq!(p.seen().rate, None);
        let (d, n) = p.seen().jitter.unwrap();
        assert_eq!(d, 1);
        assert!(n > 290);
        // perfectly still: no step at all
        touch(&mut p, 3_300, 10, |_| (100, 200));
        assert_eq!(p.seen().jitter.unwrap().0, 0);
    }

    #[test]
    fn a_short_touch_and_the_landing_count_for_nothing() {
        let mut p = PenStat::new();
        touch(&mut p, 2_000, 10, |k| (k as i32, 0));
        assert_eq!(p.seen(), Seen::default());
        // the landing's slide of 200 pixels is no part of a still hold
        touch(&mut p, 3_300, 10, |k| {
            (
                if k * 10 < LANDING_MS {
                    300 - k as i32 * 7
                } else {
                    100
                },
                50,
            )
        });
        assert_eq!(p.seen().jitter.map(|j| j.0), Some(0));
    }

    #[test]
    fn a_long_touch_keeps_the_last_ones_other_figure() {
        let mut p = PenStat::new();
        touch(&mut p, 3_300, 10, |k| (k as i32, 0));
        touch(&mut p, 3_300, 10, |_| (9, 9));
        assert!(p.seen().rate.is_some() && p.seen().jitter.is_some());
    }

    #[test]
    fn the_clock_may_wrap_and_a_lift_alone_is_nothing() {
        let mut p = PenStat::new();
        p.up(5);
        let t = u32::MAX - 1_000;
        p.down(t, (0, 0));
        for k in 1..=330u32 {
            p.moved(t.wrapping_add(k * 10), (k as i32, 0));
        }
        p.up(t.wrapping_add(3_300));
        assert!(p.seen().rate.is_some());
    }
}
