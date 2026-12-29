//! The stopwatch's time (look B, R1146): the gauge goes round once a
//! minute, the time in its middle, Stop and Lap under it.
//!
//! Iterate, don't imitate (rule 0): a phone's stopwatch counts its ticks up
//! and draws at every one. Ours is two moments taken from each other, so
//! nothing has to run for it to be right: it asks to be woken once a second,
//! only while it is on the page shown and the shell shows that page lit and
//! uncovered (`Shell::desk_due_in`), and
//! the ring, the figures and the lap all come from the one time.

/// The stopwatch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Watch {
    /// When it was last started, while it runs.
    from: Option<u32>,
    /// What it had counted before that, ms.
    had: u32,
    /// Its time as the lap now run began, and how long the last one was.
    lap_from: u32,
    lap: Option<u32>,
    /// The second shown.
    shown: u32,
}

impl Watch {
    pub const NEW: Self = Self {
        from: None,
        had: 0,
        lap_from: 0,
        lap: None,
        shown: 0,
    };

    /// What it has counted at `ms`.
    #[must_use]
    pub const fn time(&self, ms: u32) -> u32 {
        match self.from {
            Some(t) => self.had.wrapping_add(ms.wrapping_sub(t)),
            None => self.had,
        }
    }

    /// The second shown.
    #[must_use]
    pub const fn second(&self) -> u32 {
        self.shown
    }

    /// The last lap, in seconds.
    #[must_use]
    pub fn lap(&self) -> Option<u32> {
        self.lap.map(|l| l / 1000)
    }

    /// Its two keys' words.
    #[must_use]
    pub const fn words(&self) -> [&'static [u8]; 2] {
        match self.from {
            Some(_) => [b"Stop", b"Lap"],
            None if self.had > 0 => [b"Start", b"Reset"],
            None => [b"Start", b""],
        }
    }

    /// Key `n` pressed at `ms`: the left one starts and stops it, the right
    /// one takes a lap as it runs and clears it as it stands.
    pub fn press(&mut self, n: u8, ms: u32) {
        let t = self.time(ms);
        match (n, self.from) {
            (0, None) => self.from = Some(ms),
            (0, Some(_)) => (self.had, self.from) = (t, None),
            (_, Some(_)) => {
                self.lap = Some(t.wrapping_sub(self.lap_from));
                self.lap_from = t;
            }
            _ => *self = Self::NEW,
        }
        self.passed(ms);
    }

    /// The second at `ms` taken as the one shown: whether it is another.
    pub fn passed(&mut self, ms: u32) -> bool {
        let now = self.time(ms) / 1000;
        core::mem::replace(&mut self.shown, now) != now
    }

    /// When its next second comes, by the shell's clock.
    #[must_use]
    pub fn next(&self) -> Option<u32> {
        let from = self.from?;
        let to = (self.shown + 1).wrapping_mul(1000);
        Some(from.wrapping_add(to.wrapping_sub(self.had)))
    }

    /// How far round the gauge is, of 100.
    #[must_use]
    pub const fn share(&self) -> u8 {
        (self.shown % 60 * 100 / 60) as u8
    }
}

/// `s` seconds as they are read: "2:41", past an hour "1:02:41".
pub fn figures(b: &mut [u8; 12], s: u32) -> &[u8] {
    use core::fmt::Write;
    let mut o = rp_app::Bytes::new(b);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let _ = if h > 0 {
        write!(o, "{h}:{m:02}:{s:02}")
    } else {
        write!(o, "{m}:{s:02}")
    };
    let n = o.len();
    &b[..n]
}
