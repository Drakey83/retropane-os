//! Standby (`PWRMODE` 2, ADR-0031 D3): the PLLs and the 13 MHz crystal
//! stop, SDRAM refreshes itself, and only a wake source of the power
//! manager's ends it. The core goes on at the next instruction, unlike
//! sleep, which comes back through reset.
//!
//! **Never unattended yet:** Windows Mobile uses only idle, sleep and deep
//! sleep (docs/hw/clocks.md). On the X51v (2026-12-28) the chip stood by
//! (`PSSR` STS) and went on at the next instruction with everything kept, but
//! by the reset button after 34 s, not by its alarm
//! (`rtc::Alarm::set_ahead`). The 2700G's picture stops with it: the panel
//! must be off before.
//!
//! `PRER`, `PFER` and `PKWR` are written, never read: they are three of the
//! eleven registers whose reads came before every hang of quality audit
//! C126. After a standby they stay at none.
//!
//! What is known of the entry (Linux's working PXA27x standby, read for its
//! facts 2026-12-25): the voltage sequencer's `PCFR` FVC must be off, or
//! the chip hangs; the edge status is cleared; `PWRMODE` 2 is written; at
//! the wake `PSSR`'s PH and STS are cleared, so the pins are the GPIO's
//! again. The memory controller does the SDRAM's self-refresh itself.
//!
//! **Only on a voltage made for it** ([`fit`]). Intel's datasheet (280002,
//! table 5-6) gives the core 1.045 to 1.21 V in standby; at 624 MHz Dell's
//! code asks for 1.574. And its pin note 3 has the pins hold a "standby"
//! state until PH is cleared, so the voltage's three pins may move to their
//! `PGSR` levels: those must be the levels they have (docs/hw/clocks.md).
//!
//! Ours over it: the clock's alarm is always armed and read back, so no call
//! can sleep without a way back by itself; every power register, the alarm and the
//! interrupt mask are put back; and the time the 3.25 MHz timer stood
//! still is given to the caller from the real-time clock.

/// The power manager's status: why it slept, what is still held.
pub const PSSR: usize = 0x40F0_0004;
/// What may wake it.
pub const PWER: usize = 0x40F0_000C;
/// Which of those pins wake it rising.
pub const PRER: usize = 0x40F0_0010;
/// Which of those pins wake it falling.
pub const PFER: usize = 0x40F0_0014;
/// Which pin's edge came (write 1 to clear).
pub const PEDR: usize = 0x40F0_0018;
/// The power manager's configuration.
pub const PCFR: usize = 0x40F0_001C;
/// The keypad's pins that may wake it.
pub const PKWR: usize = 0x40F0_0050;

/// `PWER` WERTC: the real-time clock's alarm wakes.
pub const PWER_RTC: u32 = 1 << 31;
/// The power button, GPIO0: its bit in `PWER`, `PRER` and `PFER`.
pub const POWER_BUTTON: u32 = 1 << 0;
/// `PCFR` FVC: the voltage-change sequencer runs with a mode change.
pub const PCFR_FVC: u32 = 1 << 10;
/// `PSSR` PH (the pins held) and STS (woke from standby), each cleared by
/// writing 1. RDH and the fault bits are not ours to clear.
pub const PSSR_WOKE: u32 = 1 << 4 | 1 << 3;

/// The longest standby one call may ask for: an hour, so a wrong sum can't
/// put the wake days away.
pub const LONGEST_S: u32 = 3600;

/// The registers that choose what wakes the X51v.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wake {
    /// [`PWER`].
    pub pwer: u32,
    /// [`PRER`].
    pub prer: u32,
    /// [`PFER`].
    pub pfer: u32,
    /// [`PKWR`].
    pub pkwr: u32,
    /// [`PCFR`].
    pub pcfr: u32,
}

impl Wake {
    /// The clock's alarm, and the power button at either edge if `button`:
    /// nothing else, whatever was `found` enabled (a source left on by
    /// Windows Mobile would end every standby at once).
    #[must_use]
    pub const fn by_alarm(found: Self, button: bool) -> Self {
        let b = if button { POWER_BUTTON } else { 0 };
        Self {
            pwer: PWER_RTC | b,
            prer: b,
            pfer: b,
            pkwr: 0,
            pcfr: found.pcfr & !PCFR_FVC,
        }
    }
}

/// Whether a standby of `seconds` may be entered: at least two (the clock's
/// second may turn while the alarm is being set, and an alarm already past
/// never comes) and at most [`LONGEST_S`].
#[must_use]
pub const fn allowed(seconds: u32) -> bool {
    seconds >= 2 && seconds <= LONGEST_S
}

/// The fastest core a standby may be entered from (kHz): what Dell's two
/// lowest voltages carry, with no turbo to be lost at the wake.
pub const FASTEST_KHZ: u32 = 208_000;

/// Why a standby or a sleep was not entered. Nothing is left changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A time that is no use ([`allowed`]).
    Seconds,
    /// The core is faster than [`FASTEST_KHZ`], or its clock would not go
    /// where a sleep needs it.
    Clock,
    /// The voltage pins aren't at one of Dell's two codes inside Intel's
    /// range for standby (`000`, 1050 mV; `100`, 1163 mV).
    Voltage,
    /// The voltage pins would move: their `PGSR` levels aren't their levels.
    PinsAsleep,
    /// The clock's alarm did not read back as armed ([`crate::rtc::will_come`],
    /// [`PWER_RTC`]).
    Alarm,
    /// Something of ours lies where the wake comes back (a sleep's).
    Place,
}

/// Whether a standby may be entered with the core at `khz`, the voltage
/// pins' code as it reads and as `PGSR0` and `PGSR1` have it.
pub const fn fit(khz: u32, code: u32, asleep: u32) -> Result<(), Refused> {
    if khz > FASTEST_KHZ {
        Err(Refused::Clock)
    } else if code != 0b000 && code != 0b100 {
        Err(Refused::Voltage)
    } else if asleep != code {
        Err(Refused::PinsAsleep)
    } else {
        Ok(())
    }
}

/// How a standby went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Woke {
    /// Seconds of the real-time clock from the entry to the wake.
    pub seconds: u32,
    /// Ticks of the 3.25 MHz timer over the same time, as they subtract:
    /// whether it stood still or began again in standby is not known, so it
    /// proves nothing by itself (`PSSR` STS says whether the chip stood by).
    pub ticks: u32,
    /// `PEDR` at the wake: the pins whose edge ended it.
    pub edges: u32,
    /// `PSSR` at the wake, before it was cleared.
    pub pssr: u32,
    /// The alarm had matched.
    pub by_alarm: bool,
    /// `RCNR`, `RTAR`, `RTSR`, `OSCR`, `RCSR` and `PWER` last thing before.
    pub before: [u32; 6],
    /// The same first thing after, with what was pending (`ICIP`) for `PWER`.
    /// `RTSR` without ALE, or a bit in `RCSR`: a reset cleared it, not us.
    pub after: [u32; 6],
}

/// The voltage's code in the pins' levels, as Dell's table writes it:
/// GPIO38, GPIO4, GPIO3.
#[must_use]
pub const fn voltage_code(levels: [u32; 4]) -> u32 {
    (levels[1] >> 6 & 1) << 2 | (levels[0] >> 4 & 1) << 1 | levels[0] >> 3 & 1
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
mod dev {
    use super::*;
    use rp_hal_api::RegisterBus as _;

    use crate::devmap::va;
    use crate::soc::{intc_reg, irq};
    use crate::{clocks, rt, rtc};

    /// Why the chip last started: read under Windows Mobile and by our probe
    /// on the X51v (0 both times), not one of C126's registers.
    const RCSR: usize = 0x40F0_0030;

    fn rd(a: usize) -> u32 {
        // SAFETY: a power-manager register in the peripheral window both
        // device maps cover; reads change nothing.
        unsafe { (va(a) as *const u32).read_volatile() }
    }

    fn wr(a: usize, v: u32) {
        // SAFETY: as in `rd`; only the registers above are written.
        unsafe { (va(a) as *mut u32).write_volatile(v) }
    }

    impl Wake {
        /// As the registers are now, `PRER`, `PFER` and `PKWR` as none:
        /// never read (C126).
        #[must_use]
        pub fn read() -> Self {
            Self {
                pwer: rd(PWER),
                prer: 0,
                pfer: 0,
                pkwr: 0,
                pcfr: rd(PCFR),
            }
        }

        pub(crate) fn write(self) {
            wr(PCFR, self.pcfr);
            wr(PRER, self.prer);
            wr(PFER, self.pfer);
            wr(PKWR, self.pkwr);
            wr(PWER, self.pwer);
        }
    }

    /// `PGSR0` to `PGSR3`: a pin's level in a low-power mode. No read of one
    /// is known from the X51v, so whoever reads it puts a line on the card
    /// first.
    #[must_use]
    pub fn pins_asleep(word: usize) -> u32 {
        rd(0x40F0_0020 + 4 * (word & 3))
    }

    /// The outputs of a word whose level now isn't the one of `asleep`, its
    /// `PGSR`: the plain ones, then those of an alternate function.
    #[must_use]
    pub fn pins_moving(word: usize, asleep: u32) -> [u32; 2] {
        let w = word & 3;
        let far = |near: usize, last: usize| 0x40E0_0000 + if w == 3 { last } else { near + 4 * w };
        let other = [0, 1].map(|half| rd(0x40E0_0054 + 8 * w + 4 * half));
        let plain = (0..32).fold(0, |m, p| {
            m | u32::from(other[p / 16] >> (2 * (p % 16)) & 3 == 0) << p
        });
        let moving = rd(far(0x0C, 0x10C)) & (rd(far(0, 0x100)) ^ asleep);
        [moving & plain, moving & !plain]
    }

    /// `PGSR0` or `PGSR1` written: `rp_hal_x51v::lowstandby` alone, which
    /// changes the core voltage's three bits and nothing else (ADR-0031).
    pub fn put_pins_asleep(word: usize, value: u32) {
        wr(0x40F0_0020 + 4 * (word & 1), value);
    }

    /// The pins' levels, `GPLR0` and `GPLR1`.
    fn levels() -> [u32; 4] {
        [rd(0x40E0_0000), rd(0x40E0_0004), 0, 0]
    }

    /// Standby for `seconds` of the real-time clock, or until the power
    /// button if `button`; refused, nothing done, when [`allowed`] or
    /// [`fit`] says so or the alarm doesn't read back. `asleep` is `PGSR0`
    /// and `PGSR1`, read by the caller ([`pins_asleep`]).
    ///
    /// The caller has finished with everything that runs from a clock:
    /// DMA, the card, sound, USB. The core runs on from here at the wake.
    pub fn enter(seconds: u32, button: bool, asleep: [u32; 2]) -> Result<Woke, Refused> {
        if !allowed(seconds) {
            return Err(Refused::Seconds);
        }
        fit(
            clocks::read().point().core_khz(),
            voltage_code(levels()),
            voltage_code([asleep[0], asleep[1], 0, 0]),
        )?;
        let was = rt::irq_save();
        let mut intc = rt::intc();
        let masks = [intc_reg::ICMR, intc_reg::ICMR2].map(|r| intc.0.read32(r));
        let found = Wake::read();
        let mut alarm = rtc::Alarm::take();

        // only what may end it is left able to (IRQs stay masked in the
        // core: nothing is served before everything is back)
        let b = if button { 1 << irq::GPIO0 } else { 0 };
        intc.0.write32(intc_reg::ICMR2, 0);
        intc.0.write32(intc_reg::ICMR, 1 << irq::RTC_ALARM | b);
        Wake::by_alarm(found, button).write();
        wr(PEDR, u32::MAX);

        let from = alarm.set_ahead(seconds);
        let s0 = from.unwrap_or(0);
        if from.is_none() || !alarm.set_for(s0.wrapping_add(seconds)) || rd(PWER) & PWER_RTC == 0 {
            found.write();
            alarm.give_back();
            intc.0.write32(intc_reg::ICMR, masks[0]);
            intc.0.write32(intc_reg::ICMR2, masks[1]);
            rt::irq_restore(was);
            return Err(Refused::Alarm);
        }
        let [rcnr, rtar, rtsr] = alarm.seen();
        let before = [rcnr, rtar, rtsr, rt::ticks(), rd(RCSR), rd(PWER)];
        halt();
        let pssr = rd(PSSR);
        wr(PSSR, PSSR_WOKE);
        let [rcnr, rtar, rtsr] = alarm.seen();
        let after = [
            rcnr,
            rtar,
            rtsr,
            rt::ticks(),
            rd(RCSR),
            intc.0.read32(intc_reg::ICIP),
        ];
        let woke = Woke {
            seconds: rcnr.wrapping_sub(s0),
            ticks: after[3].wrapping_sub(before[3]),
            edges: rd(PEDR),
            pssr,
            by_alarm: rtsr & rtc::AL != 0,
            before,
            after,
        };

        wr(PEDR, u32::MAX);
        found.write();
        alarm.give_back();
        intc.0.write32(intc_reg::ICMR, masks[0]);
        intc.0.write32(intc_reg::ICMR2, masks[1]);
        rt::irq_restore(was);
        Ok(woke)
    }

    /// `PWRMODE` 2 at the start of a cache line, so the first instructions
    /// after the wake are in the cache and ask nothing of the SDRAM yet.
    #[inline(never)]
    #[instruction_set(arm::a32)]
    fn halt() {
        // SAFETY: the caller armed a wake source; the core's state is kept.
        unsafe {
            core::arch::asm!(
                "b 2f",
                ".p2align 5",
                "2: mcr p14, 0, {m}, c7, c0, 0",
                "nop",
                "nop",
                m = in(reg) 2u32,
                options(nostack)
            );
        }
    }
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub use dev::{enter, pins_asleep, pins_moving, put_pins_asleep};

#[cfg(test)]
mod tests {
    use super::*;

    const WM: Wake = Wake {
        pwer: 0x8000_7803,
        prer: 0x7803,
        pfer: 0x5803,
        pkwr: 0x000A_0000,
        pcfr: 0x5031 | PCFR_FVC,
    };

    #[test]
    fn the_voltage_s_code_is_read_in_dells_order() {
        assert_eq!(voltage_code([1 << 3, 1 << 6, 0, 0]), 0b101);
        assert_eq!(voltage_code([1 << 4, 0, 0, 0]), 0b010);
        assert_eq!(voltage_code([!(1 << 3 | 1 << 4), !(1 << 6), !0, !0]), 0);
    }

    #[test]
    fn only_the_alarm_and_the_button_wake() {
        let w = Wake::by_alarm(WM, false);
        assert_eq!((w.pwer, w.prer, w.pfer, w.pkwr), (PWER_RTC, 0, 0, 0));
        let w = Wake::by_alarm(WM, true);
        assert_eq!((w.pwer, w.prer, w.pfer), (PWER_RTC | 1, 1, 1));
    }

    #[test]
    fn the_voltage_sequencer_never_runs_with_it() {
        assert_eq!(Wake::by_alarm(WM, true).pcfr, 0x5031);
    }

    #[test]
    fn only_on_a_voltage_made_for_it() {
        // as the X51v runs: 624 MHz at Dell's 1574 mV
        assert_eq!(fit(624_000, 0b111, 0b111), Err(Refused::Clock));
        // the turbo alone off, the voltage still up
        assert_eq!(fit(208_000, 0b111, 0b111), Err(Refused::Voltage));
        for code in [0b001, 0b010, 0b011, 0b101, 0b110] {
            assert_eq!(fit(208_000, code, code), Err(Refused::Voltage));
        }
        // the pins would move as the chip stops
        assert_eq!(fit(208_000, 0b100, 0b000), Err(Refused::PinsAsleep));
        assert_eq!(fit(91_000, 0b000, 0b111), Err(Refused::PinsAsleep));
        assert_eq!(fit(208_000, 0b100, 0b100), Ok(()));
        assert_eq!(fit(91_000, 0b000, 0b000), Ok(()));
    }

    #[test]
    fn no_standby_without_a_wake_that_comes() {
        use crate::rtc::{AL, ALE, will_come};
        assert!(will_come(105, ALE, 100, 105));
        assert!(will_come(3, ALE | AL, u32::MAX, 3), "over the wrap");
        assert!(!will_come(104, ALE, 100, 105), "another second");
        assert!(!will_come(105, AL, 100, 105), "not enabled");
        assert!(!will_come(105, ALE, 105, 105), "already there");
        assert!(!will_come(105, ALE, 106, 105), "already past");
        assert!(!allowed(0) && !allowed(1) && allowed(2));
        assert!(allowed(LONGEST_S) && !allowed(LONGEST_S + 1));
    }
}
