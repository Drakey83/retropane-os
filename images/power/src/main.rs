//! R659: the X51v's battery current in each state RetroPane puts it in,
//! measured on battery (the dock's power cable out, the USB cable in)
//! through the battery meter (`rp_drv_battmeter`), to set beside Windows
//! Mobile's for the same states (`rp-wmstates`, `rp-wmpower`, `rp-wmudp`).
//!
//! The plain build is the battery run nobody watches (the `parts` module's
//! docs): it waits by itself for the dock's power cable to come out, then
//! turns the parts off one after another and says what each drew.
//!
//! Built with `RP_POWER_DOCKED` it is the unattended run instead (the
//! `docked` module's docs): no draw, the times and wake-ups the power
//! policy needs, on the dock with nobody there. Built with
//! `RP_POWER_STANDBY` it is the standby and clock-wake run (the `standby`
//! module's docs), with the owner present; with `RP_POWER_SLEEP` the first
//! sleeps (the `asleep` module's docs), the same.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-POWER-OK";

/// `RP_POWER_CLOCKS`: the docked run's step 4 (turbo off and on, each
/// sleep's cost). Off unless asked, so the plain docked run changes no
/// clock at all.
#[cfg(target_os = "none")]
const WITH_CLOCKS: bool = option_env!("RP_POWER_CLOCKS").is_some();

/// `RP_POWER_104`: the runs take the 104 MHz point too. Only attended: it is
/// the one point that halves the memory clock, and only one run is known to
/// have gone there on the X51v (power-0002, one trip, back).
#[cfg(target_os = "none")]
const WITH_104: bool = option_env!("RP_POWER_104").is_some();

/// Neither sleep without the user there: the build says so, and so does
/// the program's first line (`rt::owner_present`).
#[cfg(target_os = "none")]
const _: () = {
    let sleeps =
        option_env!("RP_POWER_SLEEP").is_some() || option_env!("RP_POWER_STANDBY").is_some();
    assert!(
        sleeps == rp_hal_pxa27x::rt::OWNER_PRESENT,
        "RP_OWNER_PRESENT goes with RP_POWER_SLEEP and RP_POWER_STANDBY, and only with them"
    );
};

#[cfg(target_os = "none")]
// (the full sleep's run and `rp_hal_pxa27x::sleep` are held back until they
// have run on the X51v: R1490)
const _: () = assert!(
    option_env!("RP_POWER_SLEEP").is_none(),
    "the full sleep isn't in this copy yet (R1490)"
);
#[cfg(target_os = "none")]
mod docked;
#[cfg(target_os = "none")]
mod draw;
#[cfg(target_os = "none")]
mod parts;
#[cfg(target_os = "none")]
mod standby;

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_mbx_display::{Display, memsleep};
    use rp_drv_pxa_gpio::Gpio;
    use rp_hal_pxa27x::clocks;
    use rp_hal_pxa27x::{Mmio, rt};
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::MARKER;

    rp_image::entry!(main);

    pub type Meter =
        rp_drv_battmeter::Meter<Mmio, Mmio, Mmio, rp_drv_cpld::handover::Table<'static>>;

    /// `RP_POWER_QUICK`: the same states held for a second and no wait for
    /// the cable, for the emulator (which has no cable and no battery): that every part goes off and comes back, never a figure.
    pub const QUICK: bool = option_env!("RP_POWER_QUICK").is_some();
    pub fn us_since(t0: u32) -> u64 {
        u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ)
    }

    /// The processor asleep (PXA270 idle) for `us`, woken by the timer.
    pub fn sleep(us: u32) {
        let t = rt::ticks();
        loop {
            let gone = us_since(t);
            if gone >= u64::from(us) {
                return;
            }
            let left = (u64::from(us) - gone).min(1_000_000);
            let at = rt::ticks().wrapping_add((left * u64::from(rt::TICK_HZ) / 1_000_000) as u32);
            rt::sleep_until(at, || false);
            rt::check_in();
        }
    }

    /// [`sleep`] without checking in: the run limit goes on counting, so it
    /// ends whatever these waits are part of.
    pub fn sleep_counted(us: u32) {
        let t = rt::ticks();
        while us_since(t) < u64::from(us) {
            let left = u64::from(us) - us_since(t).min(u64::from(us));
            let at = rt::ticks().wrapping_add((left * u64::from(rt::TICK_HZ) / 1_000_000) as u32);
            rt::sleep_until(at, || false);
        }
    }

    /// The processor busy for `us` (a spin, checked in).
    pub fn spin(us: u32) {
        let t = rt::ticks();
        while us_since(t) < u64::from(us) {
            rt::check_in();
        }
    }

    /// Writes to the screen and the run log.
    struct Tee<'a, 'b>(&'a mut Console<'b>);

    impl Write for Tee<'_, '_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let _ = self.0.write_str(s);
            devices::log_write(s.as_bytes());
            Ok(())
        }
    }

    /// The docked run has the real-time clock's alarm.
    pub static ALARM_LENT: core::sync::atomic::AtomicBool =
        core::sync::atomic::AtomicBool::new(false);

    /// The clocks as found, on a crash: every step that changes them saves
    /// them first, and nothing is done where none did (R969: a loader left
    /// at a crashed image's slower clock).
    fn put_back() {
        // the voltage before anything else: the clock, the report, a card
        crate::standby::rescue();
        crate::parts::rescue();
        rt::idle_turbo_off(false);
        let _ = clocks::restore_saved();
        // step 5's alarm, never left to fire under the loader
        if ALARM_LENT.load(core::sync::atomic::Ordering::Relaxed) {
            rp_hal_pxa27x::rtc::Alarm::take().off();
        }
    }

    fn main() -> ! {
        rp_image::on_crash(put_back);
        crate::parts::crash_again_set();
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            rp_image::fail("no display")
        };
        let mut disp = Display::new(regs);
        let (plane, _) = disp.adopt(MBX_VRAM_SIZE as usize);
        let plane = crate::parts::picture_on_die(&mut disp, vram, plane);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        let (on_die, rest) = vram.split_at_mut(memsleep::ON_DIE_END);
        let mut con = Console::new(
            &mut on_die[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            if crate::standby::BUTTON { 3 } else { 2 },
            (0xFFFF, 0x0000),
        );
        let mut out = Tee(&mut con);
        if let Some(l) = rt::owner_present() {
            let _ = writeln!(out, "{l}");
        }
        let _ = writeln!(out, "RetroPane battery states (R659)");
        let (Some(gpio_bus), Some((bus, table)), Some(ssp), Some(pwm)) = (
            rt::take_gpio(),
            devices::take_cpld(),
            rt::take_ssp1(),
            rt::take_pwm0(),
        ) else {
            let _ = writeln!(out, "GPIO, CPLD, SSP1 or PWM0 unavailable");
            finish()
        };
        let (cpld, _) = Cpld::adopt(bus, table);
        if option_env!("RP_POWER_DOCKED").is_some() {
            let Some(ram) = devices::take_scratch() else {
                let _ = writeln!(out, "no memory to check the clocks with");
                finish()
            };
            let m = rp_drv_battmeter::Meter::new(Gpio::new(gpio_bus), cpld, ssp);
            crate::docked::run(&mut out, m, ram);
            finish()
        }
        if option_env!("RP_POWER_STANDBY_DRAW").is_some() {
            crate::draw::run(&mut out, cpld, Gpio::new(gpio_bus), ssp, pwm);
            finish()
        }
        if option_env!("RP_POWER_STANDBY").is_some() {
            if let Some(ram) = devices::take_scratch() {
                let gpio = Gpio::new(gpio_bus);
                if crate::standby::BUTTON {
                    // a page is all there is on the screen: 26 lines of it
                    let page = |t: &str| {
                        let _ = write!(
                            out,
                            "{}{t}{}",
                            "\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n", "\n\n\n\n\n\n"
                        );
                    };
                    crate::standby::run(&mut devices::RunLog, ram, cpld, gpio, pwm, page);
                } else {
                    crate::standby::run(&mut out, ram, cpld, gpio, pwm, |_| {});
                }
            }
            finish()
        }
        let m = rp_drv_battmeter::Meter::new(Gpio::new(gpio_bus), cpld, ssp);
        crate::parts::run(&mut out, m, &mut disp, pwm, rest);
        finish()
    }

    /// The CPLD driver's waits.
    pub struct Wait;
    impl rp_drv_cpld::Delay for Wait {
        fn delay_us(&mut self, us: u32) {
            rt::delay_us(us);
        }
    }

    fn finish() -> ! {
        rp_hal_x51v::cardsink::sums();
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
        }
        rp_image::finish()
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
