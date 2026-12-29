//! The pace of a song or a station sent to a headset, and its cuts
//! counted by cause.
//!
//! Rule 0. A sender that owes everything real time has passed (A2DP's
//! usual way, and ours till 2026-12-25) does two wrong things when the
//! sound itself is late: it reads the wait as the radio's fault (today-0248:
//! a station with nothing to play read 1,018 ms "behind", so the quality
//! fell to the floor, the headset's pairing learned that floor, and Wi-Fi's
//! wake setting was moved, with the radio idle), and it then sends the whole
//! wait's worth at once, up to a second into a headset that holds a fifth
//! of one. Ours: what the headset has already played as silence is gone,
//! not owed. After any gap only the headset's own store is filled again,
//! and the gap is counted once, under what caused it.

use rp_audio::cuts::Gap;
pub use rp_audio::cuts::{CUT_MS, Cuts, Short};

/// The pace of a stream sent ahead of real time: how many samples are
/// due by now, exactly (the headset's clock is 44,100 a second: a player
/// that sends 44,000 runs it dry once a minute), and never more than the
/// lead the headset holds.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    rate: u32,
    lead: u32,
    start: u32,
    sent: u64,
    /// A sample has been sent.
    begun: bool,
    /// The gap being heard now: over once half the lead is in the headset
    /// again.
    gap: Gap,
    /// Nothing sent since the last silence: the next is the same gap. (The
    /// cut above ends only with the store half full again: a stream at its
    /// edge is one cut to it, and heard as chop after chop.)
    silent: bool,
    /// The gaps since the log last took them.
    shorts: Shorts,
    /// When the last gaps for want of sound began, the newest first.
    dry_at: [Option<u32>; DRY_GAPS],
}

/// This many gaps for want of sound within [`DRY_WITHIN_MS`] are a stream
/// at its edge, however short each is.
const DRY_GAPS: usize = 3;
/// See [`DRY_GAPS`] (ms).
const DRY_WITHIN_MS: u32 = 10_000;
/// One gap for want of sound this long (ms) is a stream run dry (R873).
const DRY_MS: u32 = 250;

/// Every gap at the headset since the last line of the log, by [`Short`],
/// the ones under [`CUT_MS`] too: how many, and their length in all (ms).
/// Kit 21's log said nothing of a gap under 150 ms, so a station chopping
/// a little left no trace (today-0291).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shorts {
    /// How many began.
    pub n: [u16; 3],
    /// Their length in all (ms).
    pub ms: [u16; 3],
}

impl Shorts {
    /// None.
    pub const NONE: Self = Self {
        n: [0; 3],
        ms: [0; 3],
    };
}

impl core::fmt::Display for Shorts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let ([a, s, w], [la, ls, lw]) = (self.n, self.ms);
        write!(
            f,
            "the air {a} ({la} ms), no sound ready {s} ({ls} ms), nobody sent {w} ({lw} ms)"
        )
    }
}

impl Pace {
    /// A stream of `rate` samples a second starting at `now` (ms), kept
    /// `lead` samples ahead of real time.
    #[must_use]
    pub const fn new(rate: u32, lead: u32, now: u32) -> Self {
        Self {
            rate,
            lead,
            start: now,
            sent: 0,
            begun: false,
            gap: Gap::NONE,
            silent: false,
            shorts: Shorts::NONE,
            dry_at: [None; DRY_GAPS],
        }
    }

    /// Samples to send now, the lead at most. What passed beyond it was
    /// silence at the headset: it goes to `cuts` and is not owed.
    pub fn due(&mut self, now: u32, cuts: &mut Cuts) -> u32 {
        // A step back of up to 5 s is a pass that took its time before a
        // hold while the sound thread sent on: nothing is due yet (the
        // headset check, 2026-12-15: read as a stall of 2,006 ms).
        let early = self.start.wrapping_sub(now);
        if early > 0 && early <= 5_000 {
            return 0;
        }
        let ms = now.wrapping_sub(self.start);
        if ms >= 1 << 31 {
            // a clock that went backwards: from now, no stall
            (self.start, self.sent) = (now, 0);
            return self.lead;
        }
        if !self.begun {
            cuts.start_ms = cuts.start_ms.saturating_add(ms);
            self.start = now;
            return self.lead;
        }
        let owed = self.owed(ms);
        let gap = owed.saturating_sub(u64::from(self.lead)) * 1000 / u64::from(self.rate.max(1));
        if gap > 0 {
            let gap = gap as u32;
            self.start = self.start.wrapping_add(gap);
            let new = !core::mem::replace(&mut self.silent, true);
            self.gap.past(gap, cuts);
            for (k, why) in [Short::Air, Short::Sound, Short::Away]
                .into_iter()
                .enumerate()
            {
                if self.gap.of(why) > 0 {
                    let s = &mut self.shorts;
                    s.n[k] = s.n[k].saturating_add(u16::from(new));
                    s.ms[k] = s.ms[k].saturating_add(gap.min(u32::from(u16::MAX)) as u16);
                }
            }
            if new && self.gap.of(Short::Sound) > 0 {
                self.dry_at.rotate_right(1);
                self.dry_at[0] = Some(now);
            }
            return self.lead;
        }
        if owed <= u64::from(self.lead / 2) {
            self.gap.over();
        }
        owed.min(u64::from(self.lead)) as u32
    }

    fn owed(&self, ms: u32) -> u64 {
        let due = u64::from(ms) * u64::from(self.rate) / 1000 + u64::from(self.lead);
        due.saturating_sub(self.sent)
    }

    /// A pass over: what it ran short of with sound still due, if anything.
    pub const fn ended(&mut self, short: Option<Short>) {
        self.gap.ended(short);
    }

    /// On time as of `now`, whatever was sent (R878: the headset's silent
    /// measure, mid-song too; kit 38243dec's ran the clock on through it
    /// and the music began 600-870 ms behind).
    pub fn hold(&mut self, now: u32) {
        let sent_ms = self.sent * 1000 / u64::from(self.rate.max(1));
        self.start = now.wrapping_sub(sent_ms as u32);
        self.gap.ended(None);
    }

    /// `n` samples were sent.
    pub fn sent(&mut self, n: u32) {
        self.sent += u64::from(n);
        self.begun = true;
        self.silent = false;
    }

    /// The gap being heard now (ms, 0 none), whatever its cause.
    #[must_use]
    pub const fn gap_ms(&self) -> u32 {
        self.gap.ms()
    }

    /// The gap being heard now if `why` caused it. The air's steers the
    /// headset's level and Wi-Fi's wake; the others are not the radio's.
    #[must_use]
    pub fn gap_of(&self, why: Short) -> u32 {
        self.gap.of(why)
    }

    /// Sound was due at `now` and none was ready: whether the stream has
    /// run dry and should fill its cushion again before it goes on.
    ///
    /// Rule 0. Players refill on an empty buffer at once (a pause for each
    /// late packet) or, as ours did, only once one gap passes a quarter
    /// second: a station that keeps up but has nothing in hand then chops a
    /// little for as long as it plays (today-0291). Ours also counts: one
    /// short gap is played through, the third in 10 s buys the cushion.
    pub fn run_dry(&mut self, now: u32) -> bool {
        if self.gap.of(Short::Sound) > DRY_MS {
            return true;
        }
        let edge = self
            .dry_at
            .iter()
            .all(|t| t.is_some_and(|t| now.wrapping_sub(t) < DRY_WITHIN_MS));
        if edge {
            self.dry_at = [None; DRY_GAPS];
        }
        edge
    }

    /// The gaps since the last call ([`Shorts`]).
    pub const fn take_shorts(&mut self) -> Shorts {
        core::mem::replace(&mut self.shorts, Shorts::NONE)
    }
}

#[cfg(test)]
mod tests;
