//! What the pen's thread queues of a touch (R779 M4a), decided apart from
//! the thread so the PC tests it against the loop's own filter.
//!
//! emu-happy found it (2026-12-14, `emu-happy-m9`): the thread queued a
//! touch's press, its moves and the *one* empty sample that ended it, then
//! stopped looking; the filter ([`rp_touch_cal::Filter`]) takes a single
//! empty sample for a dropout mid-stroke and lifts only after
//! [`rp_touch_cal::LIFT_SAMPLES`] in a row, so every tap that lifted on one
//! sample never lifted at all: held past the hold time, it opened the
//! carousel instead of the icon tapped. The class: a producer that decides
//! a touch is over by a different rule from its consumer's. The fix: the
//! thread keeps sampling until the filter's own count of empty samples in
//! a row, and queues each one, so the two can't disagree.

/// Whether a look at the pen's line due at `look` would cut short the
/// loop's sleep until `until` (OS-timer values, wrapping): the look is then
/// called off, the pen's own interrupt ending the sleep instead.
#[must_use]
pub const fn cuts_short(look: u32, until: u32) -> bool {
    (until.wrapping_sub(look) as i32) > 0
}

/// What the thread does with one sample.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Step {
    /// Whether the sample goes in the loop's queue.
    pub queue: bool,
    /// Whether the touch goes on (the thread samples again at the touch's
    /// rate rather than waiting for the pen line).
    pub touching: bool,
}

/// A touch being followed: how many empty samples in a row since the pen
/// last read down (`None`: no touch).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Track {
    gap: Option<u8>,
}

impl Track {
    /// No touch.
    #[must_use]
    pub const fn new() -> Self {
        Self { gap: None }
    }

    /// Whether a touch is being followed.
    #[must_use]
    pub const fn touching(&self) -> bool {
        self.gap.is_some()
    }

    /// One sample: `down` whether the pen read down. A press and every move
    /// are queued; once touching, every empty sample too, until the
    /// filter's [`rp_touch_cal::LIFT_SAMPLES`] in a row have been (a dropout
    /// mid-stroke is one empty sample among touches: queued, and the touch
    /// goes on).
    pub fn step(&mut self, down: bool) -> Step {
        match (down, self.gap) {
            (true, _) => {
                self.gap = Some(0);
                Step {
                    queue: true,
                    touching: true,
                }
            }
            (false, None) => Step {
                queue: false,
                touching: false,
            },
            (false, Some(g)) => {
                let g = g + 1;
                let over = g >= rp_touch_cal::LIFT_SAMPLES;
                self.gap = if over { None } else { Some(g) };
                Step {
                    queue: true,
                    touching: !over,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_touch_cal::{Filter, Pen, Sample};

    /// A touch as the thread would see it, sample by sample (`true` the pen
    /// down), fed to the loop's filter through the tracker: what the filter
    /// says of it.
    fn through(touch: &[bool]) -> std::vec::Vec<Pen> {
        let mut track = Track::new();
        let mut filter = Filter::new();
        let mut said = std::vec::Vec::new();
        let mut t = 0u32;
        // after the touch, the pen stays up: the thread keeps going only
        // while it says it is touching
        let tail = core::iter::repeat_n(false, 8);
        for down in touch.iter().copied().chain(tail) {
            let step = track.step(down);
            if step.queue {
                let raw = down.then_some(Sample {
                    x: 2410,
                    y: 880,
                    z1: 600,
                });
                said.push(filter.sample(raw, t));
            }
            t += 5;
        }
        said
    }

    extern crate std;

    #[test]
    fn every_tap_the_thread_follows_lifts_in_the_filter() {
        // emu-happy-m9's tap: 18 samples down, then the pen up
        for n in 1..40 {
            let touch = std::vec![true; n];
            let said = through(&touch);
            let downs = said.iter().filter(|p| matches!(p, Pen::Down(..))).count();
            let ups = said.iter().filter(|p| matches!(p, Pen::Up(..))).count();
            assert_eq!(ups, downs, "{n} samples down: {said:?}");
        }
    }

    #[test]
    fn a_dropout_mid_stroke_is_queued_and_the_touch_goes_on() {
        let mut track = Track::new();
        assert!(track.step(true).touching);
        let d = track.step(false);
        assert!(d.queue && d.touching, "one empty sample: {d:?}");
        assert!(track.step(true).touching);
        // the filter's count of empty samples ends it
        let mut last = Step {
            queue: false,
            touching: true,
        };
        for _ in 0..rp_touch_cal::LIFT_SAMPLES {
            last = track.step(false);
            assert!(last.queue);
        }
        assert!(!last.touching && !track.touching());
        // the pen up and no touch: nothing queued
        assert_eq!(
            track.step(false),
            Step {
                queue: false,
                touching: false
            }
        );
    }

    #[test]
    fn only_a_look_inside_the_sleep_is_called_off() {
        assert!(super::cuts_short(1_000, 50_000));
        assert!(!super::cuts_short(50_000, 1_000));
        assert!(!super::cuts_short(1_000, 1_000));
        // over the counter's wrap
        assert!(super::cuts_short(u32::MAX - 5, 10));
        assert!(!super::cuts_short(10, u32::MAX - 5));
    }
}
