//! The battery's level from the meter's voltage and current (R707).
//!
//! **What Dell does** (`battdrvr.dll`, read 2026-12-11, local/re): the voltage plus the current times a fixed
//! resistance for the battery's type (235, 250 or 165 milliohm), then a five-step table (0, 2, 10, 20 % and
//! above), shifted by temperature. **The textbook:** a lithium-ion cell's open-circuit voltage against its
//! charge, or a coulomb counter. **Ours:** the open-circuit voltage from the reading and a resistance learned
//! on this X51v (each pair of readings a minute apart at currents 100 mA or more apart says what the sag was),
//! started at Dell's for the standard pack, under what a pack this old has, so an unlearned gauge reads low
//! rather than high; a full curve rather than five steps; and off the dock's power the level never climbs (a
//! lighter load lifts the voltage, not the charge). **Why it wins:** os-0019's first ours-only gauge read 38%
//! at 884 mA on a battery its voltage alone put near 80% resting: the sag is 0.2-0.4 V at the X51v's loads, a
//! third of the cell's range. The pack, from 37 of its load changes and dock pulls in the card logs: 380 to
//! 570 milliohm, twice Dell's figure (a worn cell), so a fixed one can't be right for every Axim's.

/// The resistance the gauge starts from, milliohm: Dell's for the standard
/// pack (type 0, its factor `0xEB`: `mV x 10 x 235 / 1050` over
/// `mV x 10 / 10.5` mA). A cell only gains resistance with age, so an
/// unlearned gauge under-corrects and reads low.
pub const R_START_MOHM: u32 = 235;
/// The resistances a learned value is kept within, milliohm.
pub const R_RANGE_MOHM: (u32, u32) = (100, 900);
/// Readings this far apart in current teach the resistance (mA).
const LEARN_MA: u32 = 100;
/// ... and this close in time (ms): the charge used between them is small.
const LEARN_MS: u64 = 90_000;

/// The cell's open-circuit voltage (mV) against its level (%): Dell's
/// table's points at the low end (0 % at 3,519, 2 % at 3,635, 10 % at
/// 3,687, 20 % at 3,739, its type 1), a lithium cobalt cell's curve above
/// (to be fitted to the X51v's own drain from the card log's trail, audit
/// C119).
const OCV: [(u32, u8); 12] = [
    (3_519, 0),
    (3_635, 2),
    (3_687, 10),
    (3_739, 20),
    (3_775, 30),
    (3_805, 40),
    (3_840, 50),
    (3_880, 60),
    (3_930, 70),
    (3_990, 80),
    (4_070, 90),
    (4_160, 100),
];

/// Level at or under which the low notice comes, %.
pub const LOW: u8 = 10;
/// Level at which the OS stops cleanly (the log closed), %.
pub const EMPTY: u8 = 0;
/// The least between the two readings that make a battery empty, ms (asked
/// for 5 s apart).
const SURE_MS: u64 = 4_000;

/// A level (%) from an open-circuit voltage (mV), straight between the
/// curve's points.
#[must_use]
pub fn level_of(ocv: u32) -> u8 {
    if ocv <= OCV[0].0 {
        return 0;
    }
    for w in OCV.windows(2) {
        let ((v0, p0), (v1, p1)) = (w[0], w[1]);
        if ocv <= v1 {
            return p0 + ((ocv - v0) * u32::from(p1 - p0) / (v1 - v0)) as u8;
        }
    }
    100
}

/// One reading as the gauge keeps it.
#[derive(Clone, Copy, Debug)]
struct Seen {
    mv: u32,
    ma: u32,
    at: u64,
}

/// The gauge.
#[derive(Clone, Copy, Debug)]
pub struct Fuel {
    r_mohm: u32,
    last: Option<Seen>,
    level: Option<u8>,
    docked: bool,
    learned: u16,
    /// The last reading said empty and nothing has confirmed it yet: when
    /// it came.
    doubt: Option<u64>,
}

impl Default for Fuel {
    fn default() -> Self {
        Self::new()
    }
}

impl Fuel {
    /// No reading yet; the resistance at [`R_START_MOHM`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            r_mohm: R_START_MOHM,
            last: None,
            level: None,
            docked: false,
            learned: 0,
            doubt: None,
        }
    }

    /// One reading at `now_ms`: the battery's `mv`, the `ma` it gives
    /// (0 on the dock's power, `docked`). The level (%).
    pub fn reading(&mut self, mv: u32, ma: u32, docked: bool, now_ms: u64) -> u8 {
        if docked {
            // charging: the voltage reads high by the charge current, which
            // the meter doesn't see; never shown under the level docked at
            self.last = None;
            let lv = level_of(mv).max(self.level.unwrap_or(0));
            self.level = Some(lv);
            self.docked = true;
            self.doubt = None;
            return lv;
        }
        if let Some(p) = self.last
            && now_ms.saturating_sub(p.at) <= LEARN_MS
            && p.ma.abs_diff(ma) >= LEARN_MA
        {
            // the sag of the heavier against the lighter: their voltages
            // apart over their currents apart
            let dv = i64::from(p.mv) - i64::from(mv);
            let di = i64::from(ma) - i64::from(p.ma);
            if (dv > 0) == (di > 0) && dv != 0 {
                let r = (dv * 1000 / di) as u32;
                let (lo, hi) = R_RANGE_MOHM;
                if (lo..=hi).contains(&r) {
                    // a quarter at a time: one reading's noise moves it little
                    self.r_mohm = (3 * self.r_mohm + r) / 4;
                    self.learned = self.learned.saturating_add(1);
                }
            }
        }
        self.last = Some(Seen { mv, ma, at: now_ms });
        let lv = level_of(self.ocv(mv, ma));
        // Empty takes two readings: off the dock the level never climbs, so
        // one sag taken at its word stood until the dock. Until the second
        // the level stays as it was, never 0.
        if lv == EMPTY && self.level != Some(EMPTY) {
            let first = *self.doubt.get_or_insert(now_ms);
            if now_ms.saturating_sub(first) < SURE_MS {
                return self.level.unwrap_or(1).max(1);
            }
        }
        self.doubt = None;
        // off the dock the charge only falls: a lighter load lifts the
        // voltage, not the level (the first reading off the dock sets it)
        let lv = match (self.level, self.docked) {
            (Some(was), false) => lv.min(was),
            _ => lv,
        };
        self.level = Some(lv);
        self.docked = false;
        lv
    }

    /// The open-circuit voltage (mV) of a reading under `ma`.
    #[must_use]
    pub const fn ocv(&self, mv: u32, ma: u32) -> u32 {
        mv + ma * self.r_mohm / 1000
    }

    /// The resistance now, milliohm, and how many pairs taught it.
    #[must_use]
    pub const fn resistance(&self) -> (u32, u16) {
        (self.r_mohm, self.learned)
    }

    /// Whether the last reading said empty and waits for a second (taken in
    /// 5 s, not a minute).
    #[must_use]
    pub const fn doubt(&self) -> bool {
        self.doubt.is_some()
    }

    /// The level last given.
    #[must_use]
    pub const fn level(&self) -> Option<u8> {
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_rises_with_the_voltage_and_meets_dells_low_points() {
        assert_eq!(level_of(3_400), 0);
        assert_eq!(level_of(3_519), 0);
        assert_eq!(level_of(3_635), 2);
        assert_eq!(level_of(3_687), 10);
        assert_eq!(level_of(3_739), 20);
        assert_eq!(level_of(4_200), 100);
        let mut last = 0;
        for mv in 3_400..=4_250 {
            let l = level_of(mv);
            assert!(l >= last, "{mv}");
            last = l;
        }
    }

    /// os-0019's trail: 3,755 mV at 884 mA (logged as 415, by the scale
    /// before 2026-12-25) read 38% by the voltage alone.
    #[test]
    fn a_heavy_load_reads_the_charge_not_the_sag() {
        let mut f = Fuel::new();
        let lv = f.reading(3_755, 884, false, 0);
        assert!(lv >= 50, "the sag corrected: {lv}%");
        assert!(
            lv < level_of(3_755 + 884 * 380 / 1000),
            "unlearned reads low, never high"
        );
    }

    #[test]
    fn readings_at_two_loads_teach_the_resistance() {
        let mut f = Fuel::new();
        // a cell of 3,900 mV resting, 550 milliohm: 200 then 450 mA
        let r = 550;
        let mut t = 0;
        for k in 0..12 {
            let ma = if k % 2 == 0 { 200 } else { 450 };
            f.reading(3_900 - ma * r / 1000, ma, false, t);
            t += 60_000;
        }
        let (got, n) = f.resistance();
        assert!(n >= 8, "taught {n} times");
        assert!(got.abs_diff(r) < 30, "learned {got} of {r}");
    }

    #[test]
    fn off_the_dock_the_level_never_climbs_and_on_it_never_falls() {
        let mut f = Fuel::new();
        let a = f.reading(3_700, 450, false, 0);
        // the load lighter: the voltage up, the level not
        let b = f.reading(3_820, 150, false, 200_000);
        assert!(b <= a, "{a} then {b}");
        // docked: charging, never under where it was
        let c = f.reading(3_600, 0, true, 260_000);
        assert!(c >= b);
        // off again: from the reading, not held at the docked level
        let d = f.reading(3_950, 300, false, 320_000);
        assert!(d > b, "charged on the dock: {b} then {d}");
    }

    #[test]
    fn a_learned_value_stays_in_range_whatever_the_noise() {
        let mut f = Fuel::new();
        // a load change with the voltage the wrong way: no lesson
        f.reading(3_800, 200, false, 0);
        f.reading(3_850, 450, false, 60_000);
        assert_eq!(f.resistance(), (R_START_MOHM, 0));
        // a huge sag (a reading mid-burst): out of range, no lesson
        f.reading(3_300, 700, false, 120_000);
        assert_eq!(f.resistance().1, 0);
    }
}
