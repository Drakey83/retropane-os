//! The real-time clock's counter (docs/hw/rtc.md): `RCNR`, counting the
//! RTC's tick (1 Hz as Windows Mobile trims it, a claim until the X51v
//! shows it). The counter is only read: RetroPane uses the difference
//! between two readings, never the count's own epoch. Its alarm (`RTAR`,
//! interrupt 31) is what wakes the X51v from a sleep at a given second
//! (R372), and is put back as found by whoever borrows it.

/// The counter's physical address (Intel PXA27x Developer's Manual,
/// "Real-Time Clock").
pub const RCNR: usize = 0x4090_0000;

/// The alarm's second (`RTAR`), compared with [`RCNR`].
pub const RTAR: usize = 0x4090_0004;
/// The status and the interrupt enables (`RTSR`).
pub const RTSR: usize = 0x4090_0008;
/// The tick's trim (`RTTR`): the crystal's clocks a second less one in the
/// low 16 bits, the clocks dropped every 1023 s in bits 25:16. Only read:
/// it keeps what Windows Mobile left there.
pub const RTTR: usize = 0x4090_000C;

/// `RTSR` AL: the alarm matched (write 1 to clear).
pub const AL: u32 = 1 << 0;
/// `RTSR` ALE: the alarm's interrupt enabled.
pub const ALE: u32 = 1 << 2;
/// `RTSR`'s status bits, each cleared by writing 1: a plain read, change
/// and write back would clear every event waiting in them.
const STATUS: u32 = 0x1553;

/// `RTSR` as it must be written to switch the alarm's interrupt to `on`,
/// from what it reads (`was`): every other enable kept, every other waiting
/// event left waiting. Off clears the alarm's own status with it; on never
/// does (an alarm that matches just as it is armed must not be lost).
#[must_use]
pub const fn rtsr_for(was: u32, on: bool) -> u32 {
    (was & !(STATUS | ALE)) | if on { ALE } else { AL }
}

/// Whether the alarm, read back, will come at `at`: its second is that one,
/// its interrupt is enabled, and the counter is still before it.
#[must_use]
pub const fn will_come(rtar: u32, rtsr: u32, rcnr: u32, at: u32) -> bool {
    let left = at.wrapping_sub(rcnr);
    rtar == at && rtsr & ALE != 0 && left != 0 && left <= u32::MAX / 2
}

/// The alarm as [`Alarm::take`] found it.
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub struct Alarm {
    rtar: u32,
    armed: bool,
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
impl Alarm {
    fn rd(a: usize) -> u32 {
        // SAFETY: the RTC's alarm and status registers, in the peripheral
        // window both device maps cover; a read has no side effect.
        unsafe { (crate::devmap::va(a) as *const u32).read_volatile() }
    }

    fn wr(a: usize, v: u32) {
        // SAFETY: as in `rd`; `RTAR` and `RTSR` only (the callers below):
        // the counter and its trim are never written.
        unsafe { (crate::devmap::va(a) as *mut u32).write_volatile(v) }
    }

    /// Borrows the alarm, remembering what it was set to.
    #[must_use]
    pub fn take() -> Self {
        Self {
            rtar: Self::rd(RTAR),
            armed: Self::rd(RTSR) & ALE != 0,
        }
    }

    /// The alarm at counter value `at`, its interrupt enabled.
    pub fn set(&mut self, at: u32) {
        Self::wr(RTSR, rtsr_for(Self::rd(RTSR), false));
        Self::wr(RTAR, at);
        Self::wr(RTSR, rtsr_for(Self::rd(RTSR), true));
    }

    /// The alarm `seconds` after a turn of the counter, returned once that
    /// turn has come: at least a second after the alarm was written, so it has
    /// long reached the clock's own 32 kHz side before that side is the only
    /// one left running. The second it counts from; `None` if the counter
    /// stands still. (X51v, 2026-12-28: an alarm 3 s ahead, written
    /// microseconds before a standby, had not matched 34 s later. Dell's
    /// kernel never sets one less than 10 s ahead of his sleep.)
    pub fn set_ahead(&mut self, ahead: u32) -> Option<u32> {
        let from = seconds().wrapping_add(2);
        self.set(from.wrapping_add(ahead));
        let t0 = crate::rt::ticks();
        while (seconds().wrapping_sub(from) as i32) < 0 {
            if crate::rt::ticks().wrapping_sub(t0) > 3 * crate::rt::TICK_HZ {
                return None;
            }
        }
        Some(from)
    }

    /// The counter, the alarm's second and the status, as they read now.
    #[must_use]
    pub fn seen(&self) -> [u32; 3] {
        let (rtar, rtsr) = self.raw();
        [seconds(), rtar, rtsr]
    }

    /// The alarm off and its match cleared, its second left.
    pub fn off(&mut self) {
        Self::wr(RTSR, rtsr_for(Self::rd(RTSR), false));
    }

    /// Whether it matched.
    #[must_use]
    pub fn matched(&self) -> bool {
        Self::rd(RTSR) & AL != 0
    }

    /// `RTAR` and `RTSR` as they read now, for the run log.
    #[must_use]
    pub fn raw(&self) -> (u32, u32) {
        (Self::rd(RTAR), Self::rd(RTSR))
    }

    /// Whether it will come at `at` ([`will_come`]), read back from the chip.
    #[must_use]
    pub fn set_for(&self, at: u32) -> bool {
        let (rtar, rtsr) = self.raw();
        will_come(rtar, rtsr, seconds(), at)
    }

    /// The alarm put back as [`Self::take`] found it.
    pub fn give_back(self) {
        Self::wr(RTSR, rtsr_for(Self::rd(RTSR), false));
        Self::wr(RTAR, self.rtar);
        Self::wr(RTSR, rtsr_for(Self::rd(RTSR), self.armed));
    }
}

/// The counter now.
#[cfg(all(target_arch = "arm", target_os = "none"))]
#[must_use]
pub fn seconds() -> u32 {
    // SAFETY: RCNR is a read-only-in-use device register in the peripheral
    // window both device maps cover (`devmap`); a read has no side effect.
    unsafe { (crate::devmap::va(RCNR) as *const u32).read_volatile() }
}

/// The tick's trim, [`RTTR`], as it reads now.
#[cfg(all(target_arch = "arm", target_os = "none"))]
#[must_use]
pub fn trim() -> u32 {
    // SAFETY: as in `seconds`: the peripheral window, read only.
    unsafe { (crate::devmap::va(RTTR) as *const u32).read_volatile() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_the_alarm_leaves_every_other_event_and_enable() {
        // the 1 Hz tick enabled and waiting, a stopwatch alarm waiting
        let was = 1 << 1 | 1 << 3 | 1 << 8 | AL;
        let on = rtsr_for(was, true);
        assert_eq!(on & ALE, ALE);
        assert_eq!(on & AL, 0, "a match as it is armed is not cleared");
        assert_eq!(on & (1 << 1 | 1 << 8), 0, "the others' status not");
        assert_eq!(on & 1 << 3, 1 << 3, "the tick's enable kept");
        assert_eq!(rtsr_for(on, false) & (ALE | AL), AL, "off clears it");
        assert_eq!(rtsr_for(on, false) & 1 << 3, 1 << 3);
    }
}
