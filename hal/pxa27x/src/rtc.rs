//! The real-time clock's counter (docs/hw/rtc.md): `RCNR`, counting the
//! RTC's tick (1 Hz as Windows Mobile trims it, a claim until the X51v
//! shows it). Read only: RetroPane uses the difference between two
//! readings, never the count's own epoch.

/// The counter's physical address (Intel PXA27x Developer's Manual,
/// "Real-Time Clock").
pub const RCNR: usize = 0x4090_0000;

/// The counter now.
#[cfg(all(target_arch = "arm", target_os = "none"))]
#[must_use]
pub fn seconds() -> u32 {
    // SAFETY: RCNR is a read-only-in-use device register in the peripheral
    // window both device maps cover (`devmap`); a read has no side effect.
    unsafe { (crate::devmap::va(RCNR) as *const u32).read_volatile() }
}
