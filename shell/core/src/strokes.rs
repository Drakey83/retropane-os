//! One stroke the panel broke, one stroke again (R1239), for every page and
//! app: joined where all touches come in, before anyone acts on them.
//!
//! The panel loses a stylus still on it for 3 to 84 ms (docs/hw/touch.md),
//! and each part came as a touch of its own: a part that hardly moved was a
//! tap, and opened or ticked the row under a list being dragged.
//!
//! Rule 0. The resistive drivers of the day hold every lift back (TI's 100
//! ms), so every tap is that much later. Measured on the recorded strokes:
//! no tap of 234 was shorter than 22 ms, and the parts of broken swipes
//! that look like taps are 8 to 30 ms and come right after another part. So
//! only two things wait: the lift of a touch shorter than any tap, and one
//! that came straight after another touch. Of the 17 parts a page took for
//! taps 2 are left, and none of the 280 real taps waits.

/// Back on the glass this soon after it left, it never left (the quickest
/// second tap on purpose came after 95 ms).
pub(crate) const JOIN_MS: u32 = 90;
/// Every recorded tap was at least this long.
const TAP_MS: u32 = 22;

/// What to hand on in place of an event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Give {
    /// It, as it came.
    Same,
    /// Nothing (now).
    Nothing,
    /// The stroke goes on: a move there.
    Move(u16, u16),
    /// The lift held back, then it.
    LiftFirst(u16, u16, u32),
    /// The landing held back, then it.
    LandFirst(u16, u16, u32),
}

#[derive(Clone, Copy)]
struct Down {
    x: u16,
    y: u16,
    at: u32,
    /// It landed within [`JOIN_MS`] of a lift, or went on after one.
    again: bool,
    /// The page knows of it.
    told: bool,
    far: bool,
}

/// The strokes as they come.
#[derive(Default)]
pub(crate) struct Strokes {
    down: Option<Down>,
    /// When the last touch lifted.
    left: Option<u32>,
    /// A lift held back: where, when, and the ticks since.
    held: Option<(u16, u16, u32, u8)>,
}

const SLOP: u16 = rp_app::scroll::DRAG_PX;

impl Strokes {
    /// Whether a lift is held back (the tick has to come: [`Self::due`]).
    pub(crate) const fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// Nothing is joined any more: the lift still owed, if any.
    pub(crate) fn drop_all(&mut self) -> Option<(u16, u16, u32)> {
        let held = self.held.take().map(|(x, y, t, _)| (x, y, t));
        *self = Self::default();
        held
    }

    /// The stylus landed at `(x, y)`, the sample taken at `at`.
    pub(crate) fn down(&mut self, x: u16, y: u16, at: u32) -> Give {
        let soon = |t: u32| at.wrapping_sub(t) < JOIN_MS;
        let held = self.held.take();
        if let (Some((_, _, t, _)), Some(d)) = (held, self.down.as_mut())
            && soon(t)
        {
            d.again = true;
            d.far |= x.abs_diff(d.x).max(y.abs_diff(d.y)) > SLOP;
            return Give::Move(x, y);
        }
        // (after a stroke already ended: its page hears of it again only
        // once it is going somewhere, so its end is never a tap)
        let again = held.is_none() && self.left.is_some_and(soon);
        self.down = Some(Down {
            x,
            y,
            at,
            again,
            told: !again,
            far: false,
        });
        match held {
            Some((x, y, t, _)) => Give::LiftFirst(x, y, t),
            None if again => Give::Nothing,
            None => Give::Same,
        }
    }

    /// It moved.
    pub(crate) fn moved(&mut self, x: u16, y: u16) -> Give {
        let Some(d) = self.down.as_mut() else {
            return Give::Same;
        };
        d.far |= x.abs_diff(d.x).max(y.abs_diff(d.y)) > SLOP;
        if d.told {
            return Give::Same;
        }
        if !d.far {
            return Give::Nothing;
        }
        d.told = true;
        Give::LandFirst(d.x, d.y, d.at)
    }

    /// It lifted.
    pub(crate) fn up(&mut self, x: u16, y: u16, at: u32) -> Give {
        let Some(d) = self.down else {
            return Give::Same;
        };
        self.left = Some(at);
        if d.told && !d.far && (d.again || at.wrapping_sub(d.at) < TAP_MS) {
            self.held = Some((x, y, at, 0));
            return Give::Nothing;
        }
        self.down = None;
        if d.told { Give::Same } else { Give::Nothing }
    }

    /// The lift held back, once the stylus can't be the same stroke's any
    /// more. Not at the first tick: a slow frame's comes before the samples
    /// that waited behind it.
    pub(crate) fn due(&mut self, now: u32) -> Option<(u16, u16, u32)> {
        let (x, y, t, ticks) = self.held.as_mut()?;
        *ticks = ticks.saturating_add(1);
        if *ticks < 2 || now.wrapping_sub(*t) < JOIN_MS {
            return None;
        }
        let lift = (*x, *y, *t);
        (self.held, self.down) = (None, None);
        Some(lift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_is_never_later_and_a_part_of_a_swipe_never_one() {
        let mut s = Strokes::default();
        // the shortest tap: at once
        assert_eq!(s.down(100, 100, 1000), Give::Same);
        assert_eq!(s.up(101, 100, 1022), Give::Same);
        assert!(!s.holds());
        // a second, as quick as any came
        assert_eq!(s.down(100, 100, 1117), Give::Same);
        assert_eq!(s.up(100, 100, 1160), Give::Same);
        // a swipe broken as it lands: one stroke, its first part held back
        assert_eq!(s.down(100, 400, 2000), Give::Same);
        assert_eq!(s.up(100, 399, 2008), Give::Nothing);
        assert_eq!(s.due(2060), None);
        assert_eq!(s.down(100, 380, 2063), Give::Move(100, 380));
        assert_eq!(s.moved(100, 300), Give::Same);
        assert_eq!(s.up(100, 200, 2200), Give::Same, "a drag's end, at once");
        // broken again near its end: a part that goes nowhere is no tap ...
        assert_eq!(s.down(100, 180, 2215), Give::Nothing);
        assert_eq!(s.moved(100, 176), Give::Nothing);
        assert_eq!(s.up(100, 176, 2240), Give::Nothing);
        assert_eq!((s.holds(), s.due(2400)), (false, None));
        // ... and one that goes on is the page's from where it landed
        assert_eq!(s.down(100, 170, 2260), Give::Nothing);
        assert_eq!(s.moved(100, 130), Give::LandFirst(100, 170, 2260));
        assert_eq!(s.moved(100, 100), Give::Same);
        assert_eq!(s.up(100, 90, 2300), Give::Same);
    }

    #[test]
    fn a_lift_held_back_is_given_when_nothing_follows() {
        let mut s = Strokes::default();
        s.down(50, 60, 100);
        assert_eq!(s.up(50, 60, 110), Give::Nothing);
        // one slow frame: the samples behind it come first
        assert_eq!(s.due(500), None);
        assert_eq!(s.due(501), Some((50, 60, 110)));
        assert!(!s.holds());
        // or by the next touch, too late to be the same
        s.down(50, 60, 1000);
        s.up(50, 60, 1010);
        assert_eq!(s.down(70, 80, 1100), Give::LiftFirst(50, 60, 1010));
        assert_eq!(s.up(70, 80, 1160), Give::Same);
    }

    /// The recorded strokes: the taps a page would act on among the parts of
    /// the broken swipes, `[before, joined]`, then the real taps held back
    /// and how many those are.
    fn judged(files: &[&str]) -> ([usize; 2], usize, usize) {
        use crate::switcher::tests::{far, recorded};
        let (mut parts, mut held, mut taps) = ([0; 2], 0, 0);
        let broken =
            |a: Option<u32>, b: Option<u32>| a.zip(b).is_some_and(|(a, b)| b - a < JOIN_MS);
        for all in files.iter().map(|f| recorded(f)) {
            let mut s = Strokes::default();
            let mut last = None::<u32>;
            for (k, t) in all.iter().enumerate() {
                let (t0, x0, y0) = t[0];
                let (t1, x1, y1) = t[t.len() - 1];
                // (the ticks since the last one lifted)
                let _ = (s.due(t0), s.due(t0));
                let next = all.get(k + 1).map(|n| n[0].0);
                let part = broken(last, Some(t0)) || broken(Some(t1), next);
                s.down(x0, y0, t0);
                for &(_, x, y) in &t[1..t.len() - 1] {
                    s.moved(x, y);
                }
                // (joined to a part far off, it ends a drag)
                let drag = s.down.is_some_and(|d| d.far);
                let up = s.up(x1, y1, t1);
                if far(t) > SLOP {
                } else if part {
                    parts[0] += 1;
                    // (held back to the end, it would be a tap after all)
                    let ends = !broken(Some(t1), next) && s.holds();
                    parts[1] += usize::from(up == Give::Same && !drag || ends);
                } else {
                    taps += 1;
                    held += usize::from(s.holds());
                }
                last = Some(t1);
            }
        }
        (parts, held, taps)
    }

    #[test]
    fn the_recorded_swipes_are_whole_and_no_recorded_tap_waits() {
        macro_rules! data {
            ($($f:literal),*) => {
                [$(include_str!(concat!("../../../drivers/touch-cal/tests/data/", $f, ".txt"))),*]
            };
        }
        let swiping = data!("session-2026-10-30-drags", "session-2026-10-31-weather");
        let tapping = data!(
            "session-2026-10-13",
            "session-2026-10-13-free",
            "session-2026-10-13-session3",
            "session-2026-10-14-gpu2",
            "session-2026-10-14-gpu3",
            "session-2026-10-14-gpu4",
            "session-2026-10-14-merge",
            "session-2026-10-17-12k"
        );
        // The two left began with parts of 27 and 47 ms, as long as many a
        // tap: holding those back would make real taps later.
        assert_eq!(judged(&swiping), ([17, 2], 1, 24));
        assert_eq!(judged(&tapping), ([0, 0], 0, 280));
    }
}
