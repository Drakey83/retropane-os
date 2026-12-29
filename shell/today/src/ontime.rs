//! How long the device has been on, and why it last stopped (R740,
//! docs/hw/rtc.md "How long it has been on").
//!
//! Rule 0. Windows Mobile keeps a thread for this that writes the registry
//! every ten minutes, all day. Ours has no thread and asks for no write: it
//! counts when the shell passes by ([`Keeper`]) and goes out with a save the
//! OS makes anyway, as the screen goes off, or once an hour, and with the
//! word before a stop. It says what it can't know: a stop with
//! no word is [`Stop::Cut`], never guessed to be a crash.

/// The record's length.
pub const LEN: usize = 52;
const MAGIC: &[u8; 4] = b"RPON";
/// Started again this soon after a stop that was meant: to cure something
/// (Dell's three minutes).
const CURE_S: u32 = 180;

/// The longest the counts wait for a save (ms): what a cut can lose.
const KEEP_MS: u32 = 3_600_000;

/// Seconds counted three ways.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spans {
    /// By the clock, asleep or not.
    pub clock: u32,
    /// Awake.
    pub awake: u32,
    /// Awake with the screen on.
    pub used: u32,
}

/// Why it stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Turned off, or restarted, by its owner.
    Meant = 0,
    /// The battery empty.
    Empty = 1,
    /// Without a word: the reset button, the battery out, or a crash.
    Cut = 2,
    /// Meant, and started again within three minutes.
    Cure = 3,
}

impl Stop {
    const ALL: [Self; 4] = [Self::Meant, Self::Empty, Self::Cut, Self::Cure];
}

/// The counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnTime {
    /// Since the device was new to this system.
    pub life: Spans,
    /// Since it last started.
    pub now: Spans,
    /// How often it stopped each way, by [`Stop`].
    pub stops: [u32; 4],
    /// The last stop, and when (seconds since 1970, 0 when not known).
    pub last: Option<(Stop, u32)>,
    /// Milliseconds not yet a second, by the clock, awake, used.
    part: [u16; 3],
}

impl OnTime {
    /// At a start: the record as it was kept (none, or a damaged one, is a
    /// new device's), and the time, if known.
    #[must_use]
    pub fn started(kept: Option<&[u8]>, utc: Option<u32>) -> Self {
        let Some((mut t, word)) = kept.and_then(Self::read) else {
            return Self::default();
        };
        let (mut why, at) = word.unwrap_or((Stop::Cut, 0));
        let soon = utc.is_some_and(|u| at > 0 && u.checked_sub(at).is_some_and(|d| d < CURE_S));
        if why == Stop::Meant && soon {
            why = Stop::Cure;
        }
        let n = &mut t.stops[why as usize];
        *n = n.saturating_add(1);
        t.last = Some((why, at));
        t.now = Spans::default();
        t
    }

    /// `ms` have passed: `awake`, and with the screen on (`used`).
    pub fn pass(&mut self, ms: u32, awake: bool, used: bool) {
        for (k, on) in [true, awake, awake && used].into_iter().enumerate() {
            if !on {
                continue;
            }
            let all = u32::from(self.part[k]) + ms % 1000;
            let s = ms / 1000 + all / 1000;
            self.part[k] = (all % 1000) as u16;
            for spans in [&mut self.life, &mut self.now] {
                let to = [&mut spans.clock, &mut spans.awake, &mut spans.used];
                *to[k] = to[k].saturating_add(s);
            }
        }
    }

    /// The record: while it runs (`None`), or the word before a stop, with
    /// the time (0 when not known).
    #[must_use]
    pub fn record(&self, word: Option<(Stop, u32)>) -> [u8; LEN] {
        let mut b = [0u8; LEN];
        b[..4].copy_from_slice(MAGIC);
        let (l, n) = (self.life, self.now);
        let [a, c, d, e] = self.stops;
        let (why, at) = word.map_or((0xFF, 0), |(w, at)| (w as u32, at));
        let all = [
            l.clock, l.awake, l.used, n.clock, n.awake, a, c, d, e, why, at,
        ];
        for (to, v) in b[4..48].as_chunks_mut::<4>().0.iter_mut().zip(all) {
            *to = v.to_le_bytes();
        }
        let crc = rp_weather::store::crc32(&b[..48]);
        b[48..].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// A record read, checked as hostile input: the counts and its word.
    fn read(b: &[u8]) -> Option<(Self, Option<(Stop, u32)>)> {
        let b = b.get(..LEN)?;
        let at = |k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
        if &b[..4] != MAGIC || rp_weather::store::crc32(&b[..48]) != at(48) {
            return None;
        }
        let t = Self {
            life: Spans {
                clock: at(4),
                awake: at(8),
                used: at(12),
            },
            stops: [at(24), at(28), at(32), at(36)],
            ..Self::default()
        };
        let word = Stop::ALL.get(at(40) as usize).map(|&w| (w, at(44)));
        Some((t, word))
    }
}

/// The counts as the loop keeps them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keeper {
    /// The counts.
    pub on: OnTime,
    /// The loop's clock at the last look, and at the last save (ms).
    at: u32,
    kept: u32,
    /// The screen was on, the battery empty at the last look.
    used: bool,
    empty: bool,
    /// Something was kept since the start.
    begun: bool,
}

impl Keeper {
    /// Counting from now, a start.
    #[must_use]
    pub fn new(on: OnTime, now: u32) -> Self {
        Self {
            on,
            at: now,
            kept: now,
            used: true,
            ..Self::default()
        }
    }

    /// One look: whether the counts want a save. At once after a start, or
    /// the last stop's word would stand for a cut that follows.
    pub fn look(&mut self, now: u32, used: bool, empty: bool) -> bool {
        self.on.pass(now.wrapping_sub(self.at), true, self.used);
        let due = !self.begun
            || self.used && !used
            || self.empty != empty
            || now.wrapping_sub(self.kept) >= KEEP_MS;
        (self.at, self.used, self.empty) = (now, used, empty);
        due
    }

    /// The record for a save made now; `leaving` on a stop that is meant.
    pub fn record(&mut self, leaving: bool, utc: Option<u32>) -> [u8; LEN] {
        (self.kept, self.begun) = (self.at, true);
        let why = if self.empty { Stop::Empty } else { Stop::Meant };
        self.on
            .record((leaving || self.empty).then_some((why, utc.unwrap_or(0))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_add_up_three_ways_whatever_the_steps() {
        let mut t = OnTime::default();
        for _ in 0..3_000 {
            t.pass(333, true, false);
        }
        t.pass(1_001, true, true);
        t.pass(7_200_500, false, true);
        assert_eq!((t.now.clock, t.now.awake, t.now.used), (8_200, 1_000, 1));
        assert_eq!(t.life, t.now);
    }

    #[test]
    fn each_way_to_stop_is_told_apart() {
        let mut t = OnTime::default();
        t.pass(60_000, true, true);
        let off = 1_800_000_000;
        for (word, start, want) in [
            (Some((Stop::Meant, off)), Some(off + 3_600), Stop::Meant),
            (Some((Stop::Meant, off)), Some(off + 179), Stop::Cure),
            (Some((Stop::Empty, off)), Some(off + 10), Stop::Empty),
            // no word was written; no clock; a clock set back
            (None, Some(off), Stop::Cut),
            (Some((Stop::Meant, off)), None, Stop::Meant),
            (Some((Stop::Meant, off)), Some(off - 50), Stop::Meant),
        ] {
            let n = OnTime::started(Some(&t.record(word)), start);
            assert_eq!(n.last.map(|l| l.0), Some(want), "{word:?} {start:?}");
            assert_eq!((n.life.awake, n.now), (60, Spans::default()));
            assert_eq!(n.stops.iter().sum::<u32>(), 1);
            assert_eq!(n.stops[want as usize], 1);
        }
    }

    #[test]
    fn a_save_is_asked_for_only_when_a_cut_would_lose_much() {
        let mut k = Keeper::new(OnTime::default(), 0u32.wrapping_sub(500));
        assert!(k.look(500, true, false), "the old word goes at once");
        let stop = |b: [u8; LEN]| OnTime::started(Some(&b), Some(9_000)).last;
        assert_eq!(stop(k.record(false, Some(1))), Some((Stop::Cut, 0)));
        assert!(!k.look(1_500, true, false));
        assert!(k.look(2_500, false, false), "the screen off");
        let _ = k.record(false, None);
        assert!(!k.look(1_002_500, false, false));
        assert_eq!((k.on.now.awake, k.on.now.used), (1_003, 3));
        assert!(k.look(3_602_500, false, false), "an hour");
        let _ = k.record(false, None);
        assert!(k.look(3_603_000, true, true), "empty");
        assert_eq!(stop(k.record(false, Some(7))), Some((Stop::Empty, 7)));
        assert!(k.look(3_604_000, true, false), "on the dock again");
        assert_eq!(stop(k.record(true, Some(8))), Some((Stop::Meant, 8)));
    }

    #[test]
    fn a_new_device_and_a_damaged_record_begin_at_nothing() {
        let good = OnTime::default().record(None);
        assert_eq!(OnTime::started(None, None), OnTime::default());
        for k in 0..LEN {
            let mut b = good;
            b[k] ^= 1;
            assert_eq!(OnTime::started(Some(&b), None), OnTime::default(), "{k}");
        }
        assert_eq!(OnTime::started(Some(&good[..40]), None).last, None);
    }
}
