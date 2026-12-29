//! The OS's battery reading (R707): the X51v's battery meter (the CPLD's
//! AUX mux into the touch chip's AUX input, `rp_drv_battmeter`'s scales,
//! measured against the X51v 2026-12-09) read once a minute, in steps
//! between the main loop's passes so touch and drawing never wait on the
//! mux's 100 ms settling.
//!
//! Rule 0. Windows Mobile's `battdrvr` samples once a second in its own
//! thread and holds the touch driver off while it does. Ours reads once a
//! minute (the battery moves slower than that) and never blocks: the mux
//! is switched, the loop runs on, and the reading is taken on the first
//! pass after it settled; the touch chip is put back to sleep with its
//! pen interrupt armed after each reading, as the touch driver leaves
//! it. Each reading goes to the card log, so a drain is a trail to fit
//! the gauge's curve to this exact hardware.
//!
//! The chip's own thermometer needs the reference its conversions really
//! have, so each reading measures it (the thermistor converted with the
//! internal reference off and on, `rp_drv_battmeter::ref_mv`). Taken as TI's
//! 2.5 V, it put the chip 25 to 31 C under the thermistor in all 714
//! readings of the X51v's card logs, so the check below refused every one
//! and the heat guard could never act (2026-12-25).

use rp_drv_battmeter::{AUX_DELL, AUX_REF, SETTLE_US, mux};

/// One reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The battery's voltage, mV.
    pub mv: u32,
    /// The current it gives, mA (0 on the dock's power).
    pub ma: u32,
    /// The battery's thermistor, its raw 12-bit reading (R741: Dell's
    /// driver's mux setting `0,1,0`, read as the voltage is).
    pub therm: u16,
    /// The touch chip's own temperature, tenths of a degree C (its two
    /// diode currents, TI's method: no calibration), if it has one: the
    /// check on the thermistor's conversion.
    pub chip: Option<i32>,
    /// The reference that temperature was read by, mV.
    pub ref_mv: u16,
}

/// Dell's thermistor conversion (R741, battery.md and touch.md: `battdrvr`
/// at `0x023dfa3c`: a B = 3174 K thermistor normalised at 25 C behind its
/// divider) computed offline at every 64th raw count, tenths of a degree C
/// (`None` under the divider's floor: no thermistor). Linear between the
/// points: within 0.5 C of the exact curve from -20 C to 90 C. Integers
/// only on the device, where Dell's driver ran floats and a logarithm.
const THERM: [i16; 65] = [
    i16::MIN,
    i16::MIN,
    1462,
    1107,
    925,
    807,
    720,
    652,
    596,
    550,
    509,
    474,
    443,
    415,
    389,
    366,
    345,
    325,
    307,
    289,
    273,
    258,
    244,
    230,
    217,
    205,
    194,
    182,
    172,
    162,
    152,
    142,
    133,
    124,
    116,
    108,
    100,
    92,
    85,
    78,
    71,
    64,
    57,
    51,
    44,
    38,
    32,
    26,
    21,
    15,
    10,
    4,
    -1,
    -6,
    -11,
    -16,
    -21,
    -25,
    -30,
    -35,
    -39,
    -43,
    -48,
    -52,
    -56,
];

/// The thermistor's raw reading as tenths of a degree C, by [`THERM`];
/// `None` off its curve (nothing there, or past -5 C.. 90 C, where a
/// reading is far likelier a fault than the battery).
#[must_use]
pub fn deci_c(raw: u16) -> Option<i32> {
    let k = usize::from(raw.min(4095) / 64);
    let (a, b) = (THERM[k], *THERM.get(k + 1)?);
    if a == i16::MIN || b == i16::MIN {
        return None;
    }
    let f = i32::from(raw % 64);
    let t = i32::from(a) + (i32::from(b) - i32::from(a)) * f / 64;
    (-50..=900).contains(&t).then_some(t)
}

/// What the battery's heat asks of the OS (R741, Dell's driver's jobs as
/// the floor, R740): its charge rate cut above 45 C (GPIO36 cleared, as
/// Dell's driver does), and above 63 C on two readings in a row the device
/// put to rest (Dell forces a suspend; ours, which has no suspend yet, puts
/// the screen out and says why). Nothing acts on a reading the touch
/// chip's own thermometer disagrees with by more than 15 C: a wrong
/// divider (the conversion's one part not yet proven on the X51v) never
/// slows the charger or sleeps the device by mistake.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heat {
    /// The charge rate cut (back below 44 C).
    pub cut: bool,
    /// Too hot: rest (back below 60 C).
    pub hot: bool,
    /// The last reading was over 63 C (the first of two).
    over: bool,
    /// The last reading's temperature, if trusted.
    pub deci_c: Option<i32>,
}

/// The charge rate's cut and its release, tenths of a degree C.
pub const CUT_AT: i32 = 450;
const CUT_OFF: i32 = 440;
/// Too hot and its release (Dell's 63.0 C on, 60.0 C off).
pub const HOT_AT: i32 = 630;
const HOT_OFF: i32 = 600;
/// The most the thermistor and the chip may disagree and still be
/// trusted (the battery sits beside the board; under load they part by a
/// few degrees, a wrong conversion by tens).
const AGREE: i32 = 150;

impl Heat {
    /// Reading `r` judged: the new state.
    #[must_use]
    pub fn judge(self, r: &Reading) -> Self {
        let t = deci_c(r.therm).filter(|t| r.chip.is_none_or(|c| (t - c).abs() <= AGREE));
        let Some(t) = t else {
            // untrusted: whatever was decided stands, nothing new
            return Self {
                deci_c: None,
                over: false,
                ..self
            };
        };
        let cut = if self.cut { t >= CUT_OFF } else { t >= CUT_AT };
        let over = t >= HOT_AT;
        let hot = if self.hot {
            t >= HOT_OFF
        } else {
            over && self.over
        };
        Self {
            cut,
            hot,
            over,
            deci_c: Some(t),
        }
    }
}

/// The least a running X51v's battery can read, mV. Its cell's own
/// protection opens near 2.5 V and the X51v's supplies drop out well above
/// that (the lowest reading in the X51v's own run logs so far is 3,509 mV, at
/// "empty"): under this, the meter was not read (its mux or the touch
/// chip gave nothing), it is not a battery at that voltage. The emulator's
/// touch chip answers the meter's input with a constant that reads as
/// 2,197 mV at 588 mA, which R707 took for an empty battery off the dock
/// and put the standby face up 3 s after every start (R750).
pub const LEAST_MV: u32 = 2_700;

impl Reading {
    /// Whether a battery can read so (not under [`LEAST_MV`]).
    #[must_use]
    pub const fn plausible(&self) -> bool {
        self.mv >= LEAST_MV
    }

    /// On the dock's power: the battery gives nothing.
    #[must_use]
    pub const fn docked(&self) -> bool {
        self.ma == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Waiting for the next reading's time.
    Rest,
    /// The mux on the voltage since then.
    Volt(u64),
    /// The mux on the current since then (the voltage read).
    Curr(u64, u32),
    /// The mux on the thermistor since then (the voltage and current read).
    Temp(u64, u32, u32),
}

/// The reading's steps.
pub struct Gauge {
    phase: Phase,
    next_ms: u64,
    /// One more at once, whatever the next one's time ([`Gauge::soon`]).
    soon: bool,
    /// The mux's bits as found.
    was: u16,
}

/// The first reading this long after start (the OS's own start first).
const FIRST_MS: u64 = 3_000;
/// A reading this often.
pub const EVERY_MS: u64 = 60_000;
const SETTLE_MS: u64 = SETTLE_US as u64 / 1000;
/// The touch chip to sleep, its pen interrupt armed (as the meter rests it).
pub const REST: u8 = rp_drv_tsc2046::command(rp_drv_tsc2046::channel::X);

/// Eight conversions of `cmd` summed, after one to settle the converter.
fn eight(cmd: u8, convert: &mut dyn FnMut(u8) -> u16) -> u32 {
    let _ = convert(cmd);
    (0..8).map(|_| u32::from(convert(cmd))).sum()
}

impl Gauge {
    /// No reading yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: Phase::Rest,
            next_ms: FIRST_MS,
            soon: false,
            was: 0,
        }
    }

    /// The next reading no sooner than `at` (one under way goes on).
    pub const fn next_at(&mut self, at: u64) {
        self.next_ms = at;
    }

    /// A reading at once; one under way is followed by another (it may have
    /// measured what was before).
    pub const fn soon(&mut self) {
        self.soon = true;
    }

    /// One pass at `now_ms`: `mux` sets the AUX mux's bits and gives the
    /// ones it held; `convert` makes one conversion with a control byte.
    /// After each reading the touch chip is put back to sleep with its pen
    /// interrupt armed (a differential conversion, [`REST`]). A reading
    /// when one finished.
    #[inline(never)]
    pub fn pass(
        &mut self,
        now_ms: u64,
        mux: &mut dyn FnMut(u16) -> u16,
        convert: &mut dyn FnMut(u8) -> u16,
    ) -> Option<Reading> {
        match self.phase {
            Phase::Rest => {
                if now_ms >= self.next_ms || self.soon {
                    self.soon = false;
                    self.was = mux(mux::VOLTAGE);
                    self.phase = Phase::Volt(now_ms);
                }
                None
            }
            Phase::Volt(t) => {
                if now_ms < t + SETTLE_MS {
                    return None;
                }
                let _ = convert(AUX_DELL);
                let mv = rp_drv_battmeter::mv(convert(AUX_DELL));
                let _ = convert(REST);
                mux(mux::CURRENT);
                self.phase = Phase::Curr(now_ms, mv);
                None
            }
            Phase::Curr(t, mv) => {
                if now_ms < t + SETTLE_MS {
                    return None;
                }
                let sum = eight(AUX_DELL, convert);
                let _ = convert(REST);
                mux(rp_drv_battmeter::mux::THERMISTOR);
                self.phase = Phase::Temp(now_ms, mv, rp_drv_battmeter::ma((sum / 8) as u16));
                None
            }
            Phase::Temp(t, mv, ma) => {
                if now_ms < t + SETTLE_MS {
                    return None;
                }
                // read as the voltage is (Dell's driver's way), then with
                // the internal reference on: the two give that reference
                let off = eight(AUX_DELL, convert);
                let therm = (off / 8) as u16;
                let ref_mv = rp_drv_battmeter::ref_mv(off, eight(AUX_REF, convert));
                // the chip's own diode at its two currents, 64 each
                let diode = |ch: u8, convert: &mut dyn FnMut(u8) -> u16| {
                    let cmd = rp_drv_tsc2046::command_single(ch, rp_drv_tsc2046::PD_REF_ON);
                    let _ = convert(cmd);
                    (0..rp_drv_tsc2046::DIODE_SAMPLES)
                        .map(|_| u32::from(convert(cmd)))
                        .sum()
                };
                let chip = rp_drv_tsc2046::Diode {
                    temp0_sum: diode(rp_drv_tsc2046::single::TEMP0, convert),
                    temp1_sum: diode(rp_drv_tsc2046::single::TEMP1, convert),
                }
                .celsius_x10_at(ref_mv);
                let _ = convert(REST);
                mux(self.was);
                self.phase = Phase::Rest;
                self.next_ms = now_ms + EVERY_MS;
                Some(Reading {
                    mv,
                    ma,
                    therm,
                    chip,
                    ref_mv: ref_mv as u16,
                })
            }
        }
    }
}

/// The tenths of a percent asleep and the wake-ups a second between two
/// readings of `(the timer, the ticks slept, the sleeps)`, each wrapping;
/// `None` for two readings less than a tenth of a second apart.
#[must_use]
pub fn asleep(was: (u32, u32, u32), now: (u32, u32, u32), hz: u32) -> Option<(u32, u32)> {
    let of = |a: u32, b: u32| u64::from(b.wrapping_sub(a));
    let (time, slept, woke) = (of(was.0, now.0), of(was.1, now.1), of(was.2, now.2));
    if time < u64::from(hz / 10) {
        return None;
    }
    let share = (slept * 1000 / time).min(1000) as u32;
    Some((share, (woke * u64::from(hz) / time) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_asleep_holds_across_the_counters_wrapping() {
        let hz = 3_250_000;
        // a minute, 54 s of it asleep, 6,000 wake-ups, each counter wrapping
        let was = (u32::MAX - 5, u32::MAX - 100, u32::MAX - 7);
        let now = (
            was.0.wrapping_add(60 * hz),
            was.1.wrapping_add(54 * hz),
            was.2.wrapping_add(6_000),
        );
        assert_eq!(asleep(was, now, hz), Some((900, 100)));
        // asleep all the time, never more; too close together, nothing
        assert_eq!(asleep((0, 0, 0), (hz, hz + 9, 1), hz), Some((1000, 1)));
        assert_eq!(asleep((0, 0, 0), (hz / 20, 0, 0), hz), None);
    }

    #[test]
    fn a_reading_no_battery_can_give_is_not_one() {
        // the emulator's constant, and nothing at all
        let at = |mv, ma| Reading {
            mv,
            ma,
            therm: 0,
            chip: None,
            ref_mv: 2_697,
        };
        assert!(!at(2_197, 588).plausible());
        assert!(!at(0, 0).plausible());
        // an empty battery and a full one are both real
        assert!(at(3_300, 400).plausible());
        assert!(at(4_200, 0).plausible());
    }

    /// A meter: the mux's bits, and what each setting reads.
    struct Board {
        bits: u16,
        log: std::vec::Vec<(u64, &'static str)>,
    }

    #[test]
    fn a_reading_asked_for_sooner_comes_then_and_not_a_minute_on() {
        let mut g = Gauge::new();
        let mut b = Board {
            bits: 0,
            log: std::vec::Vec::new(),
        };
        // when the next reading comes, passes 10 ms apart
        let mut next = |g: &mut Gauge, from: u64| {
            (from..from + 200_000)
                .step_by(10)
                .find(|&t| run(g, &mut b, t, 2_300, 700).is_some())
                .expect("a reading")
        };
        let first = next(&mut g, 0);
        g.next_at(first + 5_000);
        let soon = next(&mut g, first + 10);
        assert!((5_000..6_000).contains(&(soon - first)), "{first} {soon}");
        // unasked, a minute
        let last = next(&mut g, soon + 10);
        assert!((60_000..61_000).contains(&(last - soon)), "{soon} {last}");
        // at once, and once
        g.soon();
        let at_once = next(&mut g, last + 10);
        assert!(at_once - last < 1_000, "{last} {at_once}");
        let after = next(&mut g, at_once + 10);
        assert!((60_000..61_000).contains(&(after - at_once)));
    }

    /// The thermistor's raw reading at 25 C, and the chip's diode sums at
    /// 25 C (TEMP1 above TEMP0 by what reads 25.0).
    const THERM_25: u16 = 1380;
    const DIODE_25: (u16, u16) = (880, 880 + 176);

    fn run(gauge: &mut Gauge, b: &mut Board, now: u64, volt: u16, curr: u16) -> Option<Reading> {
        let bits = core::cell::Cell::new(b.bits);
        let rests = core::cell::Cell::new(0);
        let single = |ch| rp_drv_tsc2046::command_single(ch, rp_drv_tsc2046::PD_REF_ON);
        let r = gauge.pass(now, &mut |m| bits.replace(m), &mut |cmd| {
            if cmd == REST {
                rests.set(rests.get() + 1);
                0
            } else if cmd == AUX_DELL {
                match bits.get() {
                    mux::VOLTAGE => volt,
                    mux::CURRENT => curr,
                    mux::THERMISTOR => THERM_25,
                    m => panic!("the AUX read on setting {m}"),
                }
            } else if cmd == AUX_REF {
                // the X51v's internal reference: 1.1125 times the count
                assert_eq!(bits.get(), mux::THERMISTOR, "the reference's signal");
                (u32::from(THERM_25) * 89 / 80) as u16
            } else if cmd == single(rp_drv_tsc2046::single::TEMP0) {
                DIODE_25.0
            } else if cmd == single(rp_drv_tsc2046::single::TEMP1) {
                DIODE_25.1
            } else {
                panic!("command {cmd:#x}")
            }
        });
        b.bits = bits.get();
        if rests.get() > 0 {
            b.log.push((now, "rest"));
        }
        r
    }

    #[test]
    fn a_reading_every_minute_never_before_the_mux_settled_and_the_mux_put_back() {
        let mut g = Gauge::new();
        let mut b = Board {
            bits: 5,
            log: std::vec::Vec::new(),
        };
        // 3.9 V and 300 mA in the meter's raw units
        let volt = (3_900u32 * 4096 / 4500 + 1) as u16;
        let curr = 1_020u16;
        let mut got = std::vec::Vec::new();
        for now in (0..130_000u64).step_by(16) {
            if let Some(r) = run(&mut g, &mut b, now, volt, curr) {
                got.push((now, r));
            }
        }
        assert_eq!(got.len(), 3, "at 3 s, 63 s and 123 s: {got:?}");
        assert!(
            got[0].0 >= FIRST_MS + 3 * SETTLE_MS,
            "three settles before the first"
        );
        // the thermistor at 25 C, the chip agreeing
        assert_eq!(got[0].1.therm, THERM_25);
        assert!(deci_c(got[0].1.therm).is_some_and(|t| (245..=255).contains(&t)));
        assert!(
            got[0].1.chip.is_some_and(|c| (200..=300).contains(&c)),
            "{:?}",
            got[0].1.chip
        );
        assert!((2_690..=2_704).contains(&got[0].1.ref_mv), "{:?}", got[0].1);
        assert!((3_895..=3_905).contains(&got[0].1.mv), "{:?}", got[0].1);
        assert_eq!(got[0].1.ma, rp_drv_battmeter::ma(curr));
        assert!(!got[0].1.docked());
        assert_eq!(b.bits, 5, "the mux as found");
        // the touch chip asleep after each reading's three steps
        assert_eq!(b.log.len(), 9);
    }

    #[test]
    fn the_dock_s_power_reads_as_docked() {
        let mut g = Gauge::new();
        let mut b = Board {
            bits: 0,
            log: std::vec::Vec::new(),
        };
        let r = (0..5_000u64)
            .step_by(10)
            .find_map(|t| run(&mut g, &mut b, t, 3_800, 0))
            .unwrap();
        assert!(r.docked());
    }

    /// Dell's curve, as its driver computes it, at three points: 25 C at
    /// the divider's middle, colder as the reading rises; nothing under
    /// the divider's floor or past the battery's range.
    #[test]
    fn the_thermistor_reads_as_dells_driver_computes_it() {
        assert!(deci_c(THERM_25).is_some_and(|t| (245..=255).contains(&t)));
        // raw 896: Dell's exact 38.9 C; raw 2560: 7.1 C
        assert!(
            deci_c(896).is_some_and(|t| (385..=393).contains(&t)),
            "{:?}",
            deci_c(896)
        );
        assert!(
            deci_c(2560).is_some_and(|t| (67..=75).contains(&t)),
            "{:?}",
            deci_c(2560)
        );
        assert_eq!(deci_c(0), None, "no thermistor");
        assert_eq!(deci_c(100), None, "past 90 C: a fault");
        assert_eq!(deci_c(4095), None, "past -5 C: a fault");
    }

    /// The card logs' own readings (thermistor raw, the chip as it was
    /// logged by a 2.5 V reference): each one refused then, trusted by the
    /// reference the X51v has.
    #[test]
    fn the_x51vs_logged_readings_are_trusted_by_its_own_reference() {
        for (raw, logged) in [
            (965, 85),
            (983, 82),
            (816, 142),
            (679, 197),
            (929, 100),
            (886, 112),
            (813, 144),
        ] {
            let was = Reading {
                mv: 4_160,
                ma: 0,
                therm: raw,
                chip: Some(logged),
                ref_mv: 2_500,
            };
            assert_eq!(Heat::default().judge(&was).deci_c, None, "raw {raw}");
            // the same counts by 2,697 mV
            let now = Reading {
                chip: Some((logged + 2_730) * 2_697 / 2_500 - 2_730),
                ref_mv: 2_697,
                ..was
            };
            let h = Heat::default().judge(&now);
            assert!(h.deci_c.is_some(), "raw {raw}: {now:?}");
            assert!(!h.hot);
        }
    }

    /// R741: the charge rate cut at 45 C and given back below 44; too hot
    /// only on two readings over 63 C, over until below 60; nothing acts
    /// on a reading the chip's own thermometer disagrees with.
    #[test]
    fn the_battery_s_heat_cuts_its_charge_and_rests_the_device_only_when_trusted() {
        // the raw reading at a temperature (the curve inverted by search)
        let raw_at = |t: i32| {
            (65..4095u16)
                .find(|&r| deci_c(r).is_some_and(|d| d <= t))
                .unwrap()
        };
        let at = |t: i32, chip: Option<i32>| Reading {
            mv: 4_000,
            ma: 0,
            therm: raw_at(t),
            chip,
            ref_mv: 2_697,
        };
        let mut h = Heat::default();
        h = h.judge(&at(300, Some(320)));
        assert!(!h.cut && !h.hot);
        h = h.judge(&at(455, Some(430)));
        assert!(h.cut, "cut at 45 C");
        h = h.judge(&at(445, Some(430)));
        assert!(h.cut, "held until under 44 C");
        h = h.judge(&at(430, Some(430)));
        assert!(!h.cut, "given back");
        // over 63 C: the first reading warns, the second rests
        h = h.judge(&at(640, Some(560)));
        assert!(h.cut && !h.hot);
        h = h.judge(&at(640, Some(560)));
        assert!(h.hot, "two readings over 63 C");
        h = h.judge(&at(610, Some(560)));
        assert!(h.hot, "held until under 60 C");
        h = h.judge(&at(590, Some(560)));
        assert!(!h.hot);
        // a reading the chip disagrees with by more than 15 C: no new act,
        // what stood stands
        let cool = Heat::default().judge(&at(300, Some(300)));
        let wrong = cool.judge(&at(700, Some(300)));
        assert!(!wrong.cut && !wrong.hot && wrong.deci_c.is_none());
        let wrong = wrong.judge(&at(700, Some(300)));
        assert!(!wrong.hot, "two untrusted readings are no reason either");
        // no chip thermometer (a model without TEMP1): the thermistor alone
        assert!(Heat::default().judge(&at(460, None)).cut);
    }
}
