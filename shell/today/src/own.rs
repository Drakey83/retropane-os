//! What a page moves by itself, graded like any other movement (R1111).
//!
//! The run log knew a finger, an opening, the shell's own animations and
//! the living sky; an app's page moving by itself was none of them and was
//! counted among "repaints, nothing moving", so a slow one went unsaid.
//! Iterate (rule 0): the usual way guesses from the frames (so many, so
//! close together), and takes a film, a radar loop or a list filling for a
//! movement. Here the page says it: [`rp_app::Program::quick`], what moves
//! by the clock and is stepped as often as the screen shows. What has a
//! pace of its own never says so, and nothing is guessed.

/// Movements of pages under their target given lines of their own in a run:
/// the log's room is for the whole run's, the rest are counted.
pub const LINES: u32 = 12;

/// A movement's numbers: when (ms), its frames, the time between two and
/// from queue to flip (us, median and worst).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers {
    /// Its first frame.
    pub at: u32,
    /// Its frames.
    pub n: u32,
    /// Between two frames.
    pub period: [u32; 2],
    /// The 2D engine's, queue to flip.
    pub engine: [u32; 2],
}

/// The movements pages make by themselves, this one and the run's.
#[derive(Clone, Copy, Debug)]
pub struct Own {
    /// This movement's frames a page moved in, and which page.
    frames: u32,
    page: &'static str,
    /// Given lines so far.
    lines: u32,
    /// Under their target past those, and the slowest one's period (us).
    pub more: (u32, u32),
    /// The slowest at its target: the page and its numbers.
    pub met: Option<(&'static str, Numbers)>,
}

impl Own {
    /// None yet.
    pub const EMPTY: Self = Self {
        frames: 0,
        page: "",
        lines: 0,
        more: (0, 0),
        met: None,
    };

    /// A movement begins.
    pub fn begin(&mut self) {
        self.frames = 0;
    }

    /// A frame of it, `page` the one that says it moves.
    pub fn frame(&mut self, page: Option<&'static str>) {
        if let Some(p) = page {
            self.frames += 1;
            self.page = p;
        }
    }

    /// The page this movement of `n` frames was the own one of: it moved in
    /// most of them.
    #[must_use]
    pub fn of(&self, n: u32) -> Option<&'static str> {
        (self.frames * 2 > n).then_some(self.page)
    }

    /// A page's movement is over, under its target or not (`slow`): whether
    /// it gets its lines in the log.
    pub fn over(&mut self, slow: bool, m: Numbers) -> bool {
        if !slow {
            if m.n > 4 && self.met.is_none_or(|(_, o)| m.period[0] > o.period[0]) {
                self.met = Some((self.page, m));
            }
            return false;
        }
        if self.lines == LINES {
            self.more = (self.more.0 + 1, self.more.1.max(m.period[0]));
            return false;
        }
        self.lines += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(at: u32, us: u32) -> Numbers {
        Numbers {
            at,
            n: 16,
            period: [us, us + 9],
            engine: [20_000, 29_000],
        }
    }

    #[test]
    fn a_movement_is_the_page_s_when_it_moved_in_most_of_its_frames() {
        let mut o = Own::EMPTY;
        o.begin();
        for k in 0..16 {
            o.frame((k >= 7).then_some("Videos"));
        }
        assert_eq!(o.of(16), Some("Videos"));
        assert_eq!(o.of(18), None);
        // Nothing of it is left in the next one.
        o.begin();
        o.frame(None);
        assert_eq!(o.of(1), None);
    }

    #[test]
    fn past_twelve_slow_ones_the_log_is_spared_and_they_are_counted() {
        let mut o = Own::EMPTY;
        let said = (0..40).filter(|&k| o.over(true, of(k, 40_000 + k))).count();
        assert_eq!(said, 12);
        assert_eq!(o.more, (28, 40_039));
    }

    #[test]
    fn of_those_at_their_target_the_slowest_is_kept() {
        let mut o = Own::EMPTY;
        o.begin();
        o.frame(Some("Videos"));
        for (at, us) in [(1, 16_600), (2, 33_100), (3, 16_700)] {
            assert!(!o.over(false, of(at, us)));
        }
        assert_eq!(o.met, Some(("Videos", of(2, 33_100))));
        assert_eq!(o.more.0, 0);
    }
}
