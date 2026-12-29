//! The living sky's rest: after about a minute with no touch and no button
//! it slows softly to a stand, and starts again as softly at the next one.
//! At rest nothing is drawn, so the processor and the 2700G can sleep under
//! a lit Today (R659).
//!
//! Rule 0: the usual way stops the timer: rain hangs in one frame and jumps
//! to the time gone by when it starts again. Here the sky has a time of its
//! own that runs slower and slower, so every particle and cloud keeps its
//! path at its full 30 steps a second down to the stand, goes on from the
//! very place it stood at, and never stands lit by a flash.

/// No input this long (ms): the sky begins to slow. With [`SLOW_MS`] it
/// stands before the clock's own minute on the battery.
pub const REST_MS: u32 = 50_000;
/// From full speed to a stand (ms).
pub const SLOW_MS: u32 = 5_000;
/// From a stand to full speed (ms).
pub const START_MS: u32 = 1_200;
/// A storm's flash: its round and how long of it is lit (ms).
pub const FLASH: (u32, u32) = (5_200, 140);
/// Full speed, in [`Pace::level`]'s units.
const FULL: u32 = 1 << 16;
/// The longest gap between two looks taken as time gone by at the speed of
/// the first (ms).
const GAP_MS: u32 = 1_000;
/// The same as it starts from a stand: one step.
const LOOK_MS: u32 = 33;

/// The sky's own time and how fast it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// How far the shell's time is ahead of the sky's (ms, wrapping).
    lag: u32,
    /// The part of a millisecond of it, in 65,536ths.
    part: u32,
    /// Between a stand (0) and full speed ([`FULL`]); [`Self::speed`] is
    /// its soft curve.
    level: u32,
    /// The shell's time it was last moved on at.
    at: u32,
}

impl Pace {
    /// Full speed, on the shell's own time.
    pub const NEW: Self = Self {
        lag: 0,
        part: 0,
        level: FULL,
        at: 0,
    };

    /// The speed now, 0 to 65,536: a soft curve (3x^2 - 2x^3), so neither
    /// end of a start or a stop is a jolt.
    #[must_use]
    pub const fn speed(&self) -> u32 {
        let x = self.level as u64;
        ((3 * x * x * FULL as u64 - 2 * x * x * x) >> 32) as u32
    }

    /// Whether it stands.
    #[must_use]
    pub const fn stands(&self) -> bool {
        self.level == 0
    }

    /// The sky's time at the shell's `now`.
    #[must_use]
    pub const fn time(&self, now: u32) -> u32 {
        now.wrapping_sub(self.lag)
    }

    /// On to `now`, `idle` ms after the last input; `flashes`: the weather
    /// has lightning, which must be dark when the sky stands.
    pub const fn on_to(&mut self, now: u32, idle: u32, flashes: bool) {
        let gone = now.wrapping_sub(self.at);
        self.at = now;
        // (at a stand the time since the last look is no part of the start:
        // one a quarter second ago would begin it a fifth of the way up)
        let most = if self.stands() { LOOK_MS } else { GAP_MS };
        let dt = if gone < most { gone } else { most };
        let speed = self.speed();
        // what the sky's time falls behind by
        let behind = self.part as u64 + (FULL - speed) as u64 * dt as u64;
        self.lag = self
            .lag
            .wrapping_add((behind >> 16) as u32)
            // a longer gap (another screen, a held loop) at a stand is
            // stood through; at any speed it is time gone by, as before
            .wrapping_add(if self.stands() { gone - dt } else { 0 });
        self.part = (behind & 0xFFFF) as u32;
        if idle < REST_MS {
            let up = dt * FULL / START_MS;
            self.level = if self.level + up < FULL {
                self.level + up
            } else {
                FULL
            };
        } else if self.level > 0 {
            let down = dt * FULL / SLOW_MS;
            self.level = self.level.saturating_sub(down);
            if self.stands() {
                self.part = 0;
                let lit = self.time(now) % FLASH.0;
                if flashes && lit < FLASH.1 {
                    // the flash's end is a moment sooner
                    self.lag = self.lag.wrapping_sub(FLASH.1 - lit);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look every 33 ms from `from` until `until`, the last input at
    /// `input`: each look's sky time.
    fn run(p: &mut Pace, from: u32, until: u32, input: u32) -> Vec<u32> {
        (from..until)
            .step_by(33)
            .map(|t| {
                p.on_to(t, t - input, false);
                p.time(t)
            })
            .collect()
    }

    #[test]
    fn at_full_speed_it_is_the_shells_own_time() {
        let mut p = Pace::NEW;
        let seen = run(&mut p, 0, REST_MS, 0);
        assert!((0u32..).step_by(33).zip(&seen).all(|(t, &s)| s == t));
    }

    /// It slows and starts with no step longer than full speed's, none
    /// backwards, and none that differs from the one before by a jolt.
    #[test]
    fn it_slows_to_a_stand_and_starts_again_softly_where_it_stood() {
        let mut p = Pace::NEW;
        let mut seen = run(&mut p, 0, 90_000, 0);
        assert!(p.stands());
        let stood = *seen.last().unwrap();
        // about a minute, and never past the battery's own clock
        assert!((50_000..56_000).contains(&stood));
        // (nothing looked at it for a quarter of a second)
        let next = 90_250u32;
        seen.extend(run(&mut p, next, next + 5_000, next));
        assert!(!p.stands() && p.speed() == FULL);
        let steps: Vec<i32> = seen.windows(2).map(|w| w[1] as i32 - w[0] as i32).collect();
        assert!(steps.iter().all(|s| (0..=34).contains(s)), "{steps:?}");
        assert!(steps.windows(2).all(|w| (w[1] - w[0]).abs() <= 3), "a jolt");
        // it goes on from where it stood, not from the time gone by
        assert!(seen.last().unwrap() - stood < 5_000);
    }

    /// A stand through another screen for minutes is still the same place.
    #[test]
    fn a_long_gap_at_a_stand_is_stood_through() {
        let mut p = Pace::NEW;
        let _ = run(&mut p, 0, 60_000, 0);
        assert!(p.stands());
        let t = p.time(p.at);
        p.on_to(600_000, 550_000, false);
        assert_eq!(p.time(600_000), t);
    }

    /// Wherever the stand would fall in a flash's round, it stands dark.
    #[test]
    fn it_never_stands_lit_by_a_flash() {
        for start in (0..FLASH.0).step_by(7) {
            let mut p = Pace::NEW;
            let (mut t, input) = (start, start);
            p.at = start;
            while !p.stands() {
                t += 33;
                p.on_to(t, t - input, true);
            }
            assert!(p.time(t) % FLASH.0 >= FLASH.1, "from {start}");
        }
    }
}
