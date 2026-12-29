//! A headset's cuts, counted by cause: the OS's music and Half-Life's
//! sound alike.
//!
//! Rule 0. Windows Mobile and Linux count a sender's dropped packets, which
//! says nothing of a gap with nothing dropped (today-0248's game: 5 packets
//! dropped, and 26 stretches of silence sent whole). Ours counts what is
//! heard: each stretch past what the headset itself holds, once, under what
//! the sender was short of.

/// What a stream ran short of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Short {
    /// The radio had no buffer free: the air.
    Air = 0,
    /// The song, station or game had no samples ready.
    Sound = 1,
    /// Neither: nobody sent (the loop, the sound thread, the game's pump
    /// all away).
    Away = 2,
}

/// A gap this long past what the headset holds is counted a cut (ms):
/// `rp_bt`'s `level::CALM_MS`, under which a stream counts as on time.
pub const CUT_MS: u32 = 40;

/// A play's cuts, by [`Short`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cuts {
    /// How many.
    pub n: [u16; 3],
    /// The longest of each (ms).
    pub longest_ms: [u16; 3],
    /// The wait before the first sound (ms): a station still filling, a
    /// stream's START unanswered. Nothing was playing to cut.
    pub start_ms: u32,
}

impl Cuts {
    /// None yet.
    pub const NONE: Self = Self {
        n: [0; 3],
        longest_ms: [0; 3],
        start_ms: 0,
    };
}

impl core::fmt::Display for Cuts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let ([a, s, w], [la, ls, lw]) = (self.n, self.longest_ms);
        write!(
            f,
            "{} (the air {a}, longest {la} ms; no sound ready {s}, longest {ls} ms; nobody sent {w}, longest {lw} ms); {} ms before the first sound",
            u32::from(a) + u32::from(s) + u32::from(w),
            self.start_ms
        )
    }
}

/// The gap being heard now, if one is.
#[derive(Clone, Copy, Debug)]
pub struct Gap {
    /// How long so far (ms past what the headset holds; 0 none).
    ms: u32,
    why: Short,
    /// What the last pass ran short of.
    short: Option<Short>,
}

impl Gap {
    /// None.
    pub const NONE: Self = Self {
        ms: 0,
        why: Short::Away,
        short: None,
    };

    /// `ms` more went by as silence: the gap's, under what the pass before
    /// it was short of when it began.
    pub fn past(&mut self, ms: u32, cuts: &mut Cuts) {
        if self.ms == 0 {
            self.why = self.short.unwrap_or(Short::Away);
        }
        let (was, k) = (self.ms, self.why as usize);
        self.ms = was.saturating_add(ms);
        if self.ms >= CUT_MS {
            cuts.n[k] = cuts.n[k].saturating_add(u16::from(was < CUT_MS));
            let long = self.ms.min(u32::from(u16::MAX)) as u16;
            cuts.longest_ms[k] = cuts.longest_ms[k].max(long);
        }
    }

    /// The headset has its store again.
    pub const fn over(&mut self) {
        self.ms = 0;
    }

    /// A pass ended, short of `short` with sound still due, if anything.
    pub const fn ended(&mut self, short: Option<Short>) {
        self.short = short;
    }

    /// How long so far (ms, 0 none), whatever its cause.
    #[must_use]
    pub const fn ms(&self) -> u32 {
        self.ms
    }

    /// How long so far if `why` caused it.
    #[must_use]
    pub fn of(&self, why: Short) -> u32 {
        if self.why == why { self.ms } else { 0 }
    }
}
