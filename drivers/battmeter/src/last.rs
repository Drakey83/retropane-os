//! What the OS does as the battery runs out, off the dock (R707, R740,
//! ADR-0031 "A battery running out"). No I/O: each reading in, what to do
//! out.
//!
//! **What Dell does** (`battdrvr`): 0% forced under 3,450 mV and a notice;
//! nothing is saved for it. **The textbook:** save at the last moment and
//! turn off. **Ours:** the saving is over while the card surely still has
//! power, and the last moment only ends what drains. **Why it wins:** a worn
//! cell under load drops faster than a last-moment write takes, and a write
//! cut off is the one thing charging can't undo.
//!
//! "Surely" is measured: the worn X51v wrote its log to the card at
//! [`PROVEN_MV`] under load, the lowest of its 182 kept readings on the
//! battery. [`CARD_MV`] is above it, whatever the percentage says.

/// The lowest voltage under load at which the X51v is known to have
/// written its card (its card logs to 2026-12-26), mV.
pub const PROVEN_MV: u32 = 3_455;
/// At or under this voltage under load the card's writes are finished now,
/// mV.
pub const CARD_MV: u32 = 3_500;
/// From this level (%) nothing waits for a still moment to be saved (the
/// low notice comes with it).
pub const SAVE_AT: u8 = 10;
/// At this level (%) a recording is ended and saved (Wi-Fi goes off here).
pub const RECORDING_AT: u8 = 5;

/// A reading a minute, down to [`NEAR`].
pub const EVERY_MS: u64 = 60_000;
/// From this level (%) a reading every [`NEAR_MS`]: the owner's worn pack
/// lost 75% in 8 minutes, 9% a minute, so a minute's step could fall from
/// over [`SAVE_AT`] to nothing. (From 21% it still lands over 11%.)
pub const NEAR: u8 = 20;
/// The time between two readings from [`NEAR`] down, ms.
pub const NEAR_MS: u64 = 10_000;
/// Empty, or a reading in doubt: the next one this soon.
pub const AGAIN_MS: u64 = 5_000;

/// What one reading asks for, each once.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Do {
    /// The log on the card now.
    pub save: bool,
    /// A recording ended and saved.
    pub recording: bool,
    /// The song and the radios off: it is empty.
    pub end: bool,
    /// On the dock's power again: what `end` ended comes back.
    pub back: bool,
}

/// The way down, reading by reading.
#[derive(Clone, Copy, Debug)]
pub struct Last {
    saving: bool,
    /// Readings in a row under a recording's limit.
    under: u8,
    recorded: bool,
    ended: bool,
    powered: bool,
}

impl Default for Last {
    fn default() -> Self {
        Self::NEW
    }
}

impl Last {
    /// Nothing low yet (for a `static`).
    pub const NEW: Self = Self {
        saving: false,
        under: 0,
        recorded: false,
        ended: false,
        powered: false,
    };

    /// A reading: the gauge's `level` (0 only once it is sure, see
    /// `Fuel`), the voltage under load, on the dock's power or not.
    pub fn reading(&mut self, level: u8, mv: u32, docked: bool) -> Do {
        if docked {
            let back = self.ended;
            *self = Self {
                powered: self.powered,
                ..Self::NEW
            };
            return Do {
                back,
                ..Do::default()
            };
        }
        self.saving |= level <= SAVE_AT || mv <= CARD_MV;
        let end = level == 0 && !self.ended;
        self.ended |= end;
        // one sagging reading ends no recording: two in a row do
        self.under = if level <= RECORDING_AT || mv <= CARD_MV {
            self.under.saturating_add(1)
        } else {
            0
        };
        let recording = (self.under >= 2 || end) && !self.recorded;
        self.recorded |= recording;
        Do {
            save: self.saving,
            recording,
            end,
            back: false,
        }
    }

    /// Whether changes go to the card at once, moving or not.
    #[must_use]
    pub const fn saving(&self) -> bool {
        self.saving
    }

    /// The time to the next reading, ms; `doubt`: the gauge isn't sure.
    #[must_use]
    pub const fn next_ms(&self, level: u8, docked: bool, doubt: bool) -> u64 {
        if docked {
            EVERY_MS
        } else if doubt || self.ended || (self.under == 1 && !self.recorded) {
            AGAIN_MS
        } else if level <= NEAR {
            NEAR_MS
        } else {
            EVERY_MS
        }
    }

    /// The external power's pin as it is now: whether to read the battery at
    /// once (power has just come or gone; until 2026-12-26 only power come to
    /// an empty battery, so the dock was noticed up to a minute late). The
    /// reading decides, so a pin that misled would cost one reading.
    pub fn power_in(&mut self, on: bool) -> bool {
        core::mem::replace(&mut self.powered, on) != on
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuel::Fuel;

    /// A cell of `ocv` resting and 550 milliohm (the worn one), under
    /// `ma`.
    fn under(ocv: u32, ma: u32) -> u32 {
        ocv - ma * 550 / 1000
    }

    #[test]
    fn the_saving_is_over_where_the_card_is_known_to_write() {
        const { assert!(CARD_MV > PROVEN_MV) };
        let mut l = Last::NEW;
        assert_eq!(l.reading(11, 3_600, false), Do::default());
        assert!(!l.saving());
        assert!(l.reading(10, 3_600, false).save);
        // the voltage alone does it too, whatever the percentage says
        let mut l = Last::NEW;
        assert!(l.reading(30, CARD_MV, false).save);
        assert!(l.saving());
        // and stays so until the dock
        assert!(l.reading(30, 3_800, false).save);
        assert_eq!(l.reading(30, 3_800, true), Do::default());
        assert!(!l.saving());
    }

    #[test]
    fn a_recording_ends_on_two_readings_never_on_one_sag() {
        let mut l = Last::NEW;
        assert!(!l.reading(40, 3_480, false).recording, "one sag");
        assert_eq!(l.next_ms(40, false, false), AGAIN_MS, "looked at again");
        assert!(!l.reading(40, 3_700, false).recording, "it recovered");
        assert!(!l.reading(40, 3_480, false).recording);
        assert!(l.reading(40, 3_470, false).recording, "two in a row");
        assert!(!l.reading(40, 3_470, false).recording, "once");
    }

    #[test]
    fn empty_ends_once_and_the_dock_brings_it_back_at_once() {
        let mut l = Last::NEW;
        l.reading(3, 3_550, false);
        let d = l.reading(0, 3_500, false);
        assert!(d.end && d.recording && d.save);
        assert!(!l.reading(0, 3_500, false).end, "once");
        assert_eq!(l.next_ms(0, false, false), AGAIN_MS);
        // the power's pin: a reading at once, once
        assert!(!l.power_in(false));
        assert!(l.power_in(true));
        assert!(!l.power_in(true));
        assert!(l.reading(0, 3_700, true).back);
        assert!(!l.reading(1, 3_700, true).back, "once");
        // and off the dock still empty: it ends again
        assert!(l.reading(0, 3_500, false).end);
    }

    #[test]
    fn the_dock_brings_nothing_back_that_was_never_ended() {
        let mut l = Last::NEW;
        l.reading(8, 3_550, false);
        // power come or gone is read at once, at any charge, and once
        assert!(l.power_in(true) && !l.power_in(true));
        assert_eq!(l.reading(8, 3_700, true), Do::default());
        assert!(l.power_in(false) && !l.power_in(false));
    }

    /// The gauge and this together: a burst of load drags a cell with a
    /// quarter of its charge under 0%'s voltage, and it recovers.
    #[test]
    fn a_sag_under_load_that_recovers_ends_nothing() {
        let (mut f, mut l) = (Fuel::new(), Last::NEW);
        let mut step = |mv, ma, at| {
            let lv = f.reading(mv, ma, false, at);
            (lv, l.reading(lv, mv, false), f.doubt())
        };
        let ocv = 3_760;
        let (before, ..) = step(under(ocv, 300), 300, 0);
        // 3,000 mV under a burst the current's reading missed
        let (lv, d, doubt) = step(3_000, 300, 60_000);
        assert_eq!(lv, before, "the level shown doesn't jump to empty");
        assert!(doubt && !d.end && !d.recording);
        assert!(d.save, "what's unsaved is written all the same");
        let (lv, d, doubt) = step(under(ocv, 300), 300, 65_000);
        assert!(lv > 0 && !doubt && !d.end && !d.recording);
        // and it is no first of two for a sag an hour later
        let (_, d, doubt) = step(3_000, 300, 3_600_000);
        assert!(doubt && !d.end);
    }

    /// The worn pack, 9% a minute under a game's load: every step comes
    /// in its order, and the saving starts with charge left.
    #[test]
    fn a_worn_pack_drained_fast_saves_before_it_ends() {
        let (mut f, mut l) = (Fuel::new(), Last::NEW);
        let (mut at, mut saved, mut recorded, mut ended) = (0u64, None, None, None);
        while ended.is_none() {
            assert!(at < 3_600_000, "never ended");
            // from 3,900 mV resting, 40 mV a minute
            let ocv = 3_900 - (at / 1_500) as u32;
            let ma = if (at / 10_000).is_multiple_of(2) {
                850
            } else {
                950
            };
            let mv = under(ocv, ma);
            let lv = f.reading(mv, ma, false, at);
            let d = l.reading(lv, mv, false);
            if d.save && saved.is_none() {
                saved = Some((at, mv));
            }
            if d.recording {
                recorded = Some(at);
            }
            if d.end {
                ended = Some(at);
            }
            at += l.next_ms(lv, false, f.doubt());
        }
        let ((s, _), r, e) = (saved.unwrap(), recorded.unwrap(), ended.unwrap());
        assert!(s < r && r <= e, "saved {s}, recording {r}, ended {e}");
        assert!(
            e - s >= 30_000,
            "half a minute and more to save in: {}",
            e - s
        );
    }
}
