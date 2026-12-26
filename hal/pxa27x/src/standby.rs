//! Standby (`PWRMODE` 2, ADR-0031 D3): the PLLs and the 13 MHz crystal
//! stop, SDRAM refreshes itself, and only a wake source of the power
//! manager's ends it. The core goes on at the next instruction, unlike
//! sleep, which comes back through reset.
//!
//! **Not yet run on the X51v, and never unattended:** Windows Mobile uses
//! only idle, sleep and deep sleep there (docs/hw/clocks.md), so nothing
//! has shown this board waking from standby. If it doesn't, only the reset
//! button brings it back.
//!
//! It also reads `PRER`, `PFER` and `PKWR`, three of the eleven registers
//! whose reads came before every hang of quality audit C126; Dell's own
//! suspend writes the first two, but no run has shown their reads safe.
//!
//! What is known of the entry (Linux's working PXA27x standby, read for its
//! facts 2026-12-25): the voltage sequencer's `PCFR` FVC must be off, or
//! the chip hangs; the edge status is cleared; `PWRMODE` 2 is written; at
//! the wake `PSSR`'s PH and STS are cleared, so the pins are the GPIO's
//! again. The memory controller does the SDRAM's self-refresh itself.
//!
//! Ours over it: the clock's alarm is always armed, so no call can sleep
//! without a way back by itself; every power register, the alarm and the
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

/// How a standby went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Woke {
    /// Seconds of the real-time clock from the entry to the wake.
    pub seconds: u32,
    /// Ticks of the 3.25 MHz timer over the same time: near none if the
    /// chip was in standby, as many as the seconds if it only idled.
    pub ticks: u32,
    /// `PEDR` at the wake: the pins whose edge ended it.
    pub edges: u32,
    /// `PSSR` at the wake, before it was cleared.
    pub pssr: u32,
    /// The alarm had matched.
    pub by_alarm: bool,
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
mod dev {
    use super::*;
    use rp_hal_api::RegisterBus as _;

    use crate::devmap::va;
    use crate::soc::{intc_reg, irq};
    use crate::{rt, rtc};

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
        /// As the registers are now.
        #[must_use]
        pub fn read() -> Self {
            Self {
                pwer: rd(PWER),
                prer: rd(PRER),
                pfer: rd(PFER),
                pkwr: rd(PKWR),
                pcfr: rd(PCFR),
            }
        }

        fn write(self) {
            wr(PCFR, self.pcfr);
            wr(PRER, self.prer);
            wr(PFER, self.pfer);
            wr(PKWR, self.pkwr);
            wr(PWER, self.pwer);
        }
    }

    /// Standby for `seconds` of the real-time clock, or until the power
    /// button if `button`; `None` (nothing done) when [`allowed`] refuses.
    ///
    /// The caller has finished with everything that runs from a clock:
    /// DMA, the card, sound, USB. The core runs on from here at the wake.
    pub fn enter(seconds: u32, button: bool) -> Option<Woke> {
        if !allowed(seconds) {
            return None;
        }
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

        let (s0, t0) = (rtc::seconds(), rt::ticks());
        alarm.set(s0.wrapping_add(seconds));
        halt();
        let pssr = rd(PSSR);
        wr(PSSR, PSSR_WOKE);
        let woke = Woke {
            seconds: rtc::seconds().wrapping_sub(s0),
            ticks: rt::ticks().wrapping_sub(t0),
            edges: rd(PEDR),
            pssr,
            by_alarm: alarm.matched(),
        };

        wr(PEDR, u32::MAX);
        found.write();
        alarm.give_back();
        intc.0.write32(intc_reg::ICMR, masks[0]);
        intc.0.write32(intc_reg::ICMR2, masks[1]);
        rt::irq_restore(was);
        Some(woke)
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
pub use dev::enter;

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
    fn no_standby_without_a_wake_that_comes() {
        assert!(!allowed(0) && !allowed(1) && allowed(2));
        assert!(allowed(LONGEST_S) && !allowed(LONGEST_S + 1));
    }
}
