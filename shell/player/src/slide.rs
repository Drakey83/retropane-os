//! The full screen's bar on its way in or out (ADR-0042 decision 23).
//!
//! Kit 21 moved it a fixed step whenever the loop came by between two
//! refreshes: twelve steps, each a refresh late or more while a film was
//! decoded, so the way took as long as the misses made it (the user on
//! the X51v). Here its place follows the time: however many refreshes
//! are missed it is there in [`TAKES`].

/// The way in or out (us): twelve refreshes, as it was drawn to be.
pub const TAKES: i64 = 200_000;

/// A way of `far` pixels, gone in whole steps of `step`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slide {
    from: usize,
    goal: usize,
    since: i64,
    out: usize,
    /// Places it stood at on this way.
    pub steps: u32,
    /// The longest wait between two of them (us).
    pub gap: i64,
    last: i64,
}

impl Slide {
    /// Standing at `out`.
    #[must_use]
    pub const fn at(out: usize) -> Self {
        Self {
            from: out,
            goal: out,
            since: 0,
            out,
            steps: 0,
            gap: 0,
            last: 0,
        }
    }

    /// Where it stands.
    #[must_use]
    pub const fn out(&self) -> usize {
        self.out
    }

    /// Where it goes.
    #[must_use]
    pub const fn goal(&self) -> usize {
        self.goal
    }

    /// Whether it is on its way.
    #[must_use]
    pub const fn moves(&self) -> bool {
        self.out != self.goal
    }

    /// How long it has been on its way (us), at `now`.
    #[must_use]
    pub const fn took(&self, now: i64) -> i64 {
        now - self.since
    }

    /// To `goal` from where it stands, from `now` on. Whether that is news.
    pub fn to(&mut self, goal: usize, now: i64) -> bool {
        if goal == self.goal {
            return false;
        }
        *self = Self {
            from: self.out,
            goal,
            since: now,
            last: now,
            ..Self::at(self.out)
        };
        true
    }

    /// A refresh at `now` may show another place: the new one, if it is.
    /// `far` pixels take [`TAKES`]; places are whole steps of `step`.
    pub fn go(&mut self, now: i64, far: usize, step: usize) -> Option<usize> {
        if !self.moves() {
            return None;
        }
        let gone = (now - self.since).clamp(0, TAKES) as usize * far / TAKES as usize;
        // (the first refresh moves it, or the touch seems not to be felt)
        let gone = (gone / step * step).max(step);
        let left = self.from.abs_diff(self.goal);
        let gone = gone.min(left);
        let out = if self.goal > self.from {
            self.from + gone
        } else {
            self.from - gone
        };
        if out == self.out {
            return None;
        }
        self.out = out;
        self.steps += 1;
        self.gap = self.gap.max(now - self.last);
        self.last = now;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFRESH: i64 = 16_667;

    /// From `out` to `goal` with a refresh taken each `every`: how long it
    /// took, and its places.
    fn way(s: &mut Slide, goal: usize, every: i64) -> (i64, std::vec::Vec<usize>) {
        let mut now = 5_000_000;
        assert!(s.to(goal, now));
        let mut met = std::vec![];
        while s.moves() {
            now += every;
            met.extend(s.go(now, 96, 8));
        }
        (s.took(now), met)
    }

    #[test]
    fn it_takes_its_time_whatever_refreshes_are_missed() {
        for missed in 1..=4 {
            let mut s = Slide::at(0);
            let every = missed * REFRESH;
            let (took, met) = way(&mut s, 96, every);
            assert!(took < TAKES + every, "{took} at {every}");
            assert!(met.windows(2).all(|w| w[0] < w[1]) && met.last() == Some(&96));
            assert!(met.iter().all(|p| p % 8 == 0));
            assert_eq!((s.steps as usize, s.gap), (met.len(), every));
            let (took, met) = way(&mut s, 0, every);
            assert!(took < TAKES + every && met.last() == Some(&0));
        }
        // Every refresh: twelve or thirteen places, as it was drawn.
        let (_, met) = way(&mut Slide::at(0), 96, REFRESH);
        assert!((11..=13).contains(&met.len()), "{met:?}");
    }

    #[test]
    fn turned_back_on_its_way_it_goes_from_where_it_is() {
        let mut s = Slide::at(0);
        let mut now = 0;
        assert!(s.to(96, now) && !s.to(96, 9));
        while s.out() < 48 {
            now += REFRESH;
            s.go(now, 96, 8);
        }
        assert!(s.to(0, now));
        let from = now;
        assert_eq!(s.go(now + 1_000, 96, 8), Some(40), "at once, one step");
        while s.moves() {
            now += REFRESH;
            s.go(now, 96, 8);
        }
        assert!(now - from < TAKES / 2 + 2 * REFRESH, "half the way");
        assert_eq!(s.go(now + REFRESH, 96, 8), None);
    }
}
