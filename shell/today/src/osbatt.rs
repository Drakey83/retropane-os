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

use rp_drv_battmeter::{AUX_DELL, SETTLE_US, mux};

/// One reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The battery's voltage, mV.
    pub mv: u32,
    /// The current it gives, mA (0 on the dock's power).
    pub ma: u32,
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
}

/// The reading's steps.
pub struct Gauge {
    phase: Phase,
    next_ms: u64,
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

impl Gauge {
    /// No reading yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: Phase::Rest,
            next_ms: FIRST_MS,
            was: 0,
        }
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
                if now_ms >= self.next_ms {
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
                // the meter's way: eight conversions' mean, the reference on
                let cmd = rp_drv_tsc2046::command_single(
                    rp_drv_tsc2046::single::AUX,
                    rp_drv_tsc2046::PD_REF_ON,
                );
                let _ = convert(cmd);
                let mut sum = 0u32;
                for _ in 0..8 {
                    sum += u32::from(convert(cmd));
                }
                let _ = convert(REST);
                mux(self.was);
                self.phase = Phase::Rest;
                self.next_ms = now_ms + EVERY_MS;
                Some(Reading {
                    mv,
                    ma: rp_drv_battmeter::ma((sum / 8) as u16),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_no_battery_can_give_is_not_one() {
        // the emulator's constant, and nothing at all
        assert!(!Reading { mv: 2_197, ma: 588 }.plausible());
        assert!(!Reading { mv: 0, ma: 0 }.plausible());
        // an empty battery and a full one are both real
        assert!(Reading { mv: 3_300, ma: 400 }.plausible());
        assert!(Reading { mv: 4_200, ma: 0 }.plausible());
    }

    /// A meter: the mux's bits, and what each setting reads.
    struct Board {
        bits: u16,
        log: std::vec::Vec<(u64, &'static str)>,
    }

    fn run(gauge: &mut Gauge, b: &mut Board, now: u64, volt: u16, curr: u16) -> Option<Reading> {
        let bits = core::cell::Cell::new(b.bits);
        let rests = core::cell::Cell::new(0);
        let r = gauge.pass(now, &mut |m| bits.replace(m), &mut |cmd| {
            if cmd == REST {
                rests.set(rests.get() + 1);
                0
            } else if cmd == AUX_DELL {
                assert_eq!(bits.get(), mux::VOLTAGE, "the voltage read on its setting");
                volt
            } else {
                assert_eq!(bits.get(), mux::CURRENT, "the current read on its setting");
                curr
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
            got[0].0 >= FIRST_MS + 2 * SETTLE_MS,
            "two settles before the first"
        );
        assert!((3_895..=3_905).contains(&got[0].1.mv), "{:?}", got[0].1);
        assert_eq!(got[0].1.ma, rp_drv_battmeter::ma(curr));
        assert!(!got[0].1.docked());
        assert_eq!(b.bits, 5, "the mux as found");
        // the touch chip asleep after each reading
        assert_eq!(b.log.len(), 6);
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
}
