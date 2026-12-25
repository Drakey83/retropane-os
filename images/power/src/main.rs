//! R659: the X51v's battery current in each state RetroPane puts it in,
//! measured on battery (the dock's power cable out, the USB cable in)
//! through the battery meter (`rp_drv_battmeter`), to set beside Windows
//! Mobile's for the same states (`rp-wmstates`, `rp-wmpower`, `rp-wmudp`).
//!
//! Rule 0: Windows Mobile's gauge reports one figure a second for the
//! whole device, ±50 mA second to second, and nobody compares states with
//! it; ours holds each state still, samples the current every 250 ms
//! with the processor asleep between samples, and reports each state's
//! mean, low and high, so a difference of a few mA between two states is
//! seen. Every state runs as RetroPane would run it: the processor asleep
//! (PXA270 idle) whenever there's nothing to do.
//!
//! 1. The dock's power cable out (the meter's current line reads 0 on the
//!    dock's power): the screen says so and waits.
//! 2. Idle: the screen on and still, the backlight as found, the processor
//!    asleep (what RetroPane's kernel does when every thread waits).
//! 3. Busy: the same with the processor running flat out (what a wait
//!    that spins costs: the kernel's idle checked by difference).
//! 4. The backlight at 100, 70, 40, 20, 5 and 0 percent, asleep.
//! 5. The parts turned off one after another, asleep with the light off:
//!    the radios, the sound chip, the CompactFlash slot, the loader's extra
//!    clocks, turbo, the 2700G's cores, and with `RP_POWER_104` the
//!    104 MHz point (R659: Windows
//!    Mobile idles at 50 mA with its light off, ours at ~464).
//! 6. The power cable back in.
//!
//! Wi-Fi, Bluetooth and sound are as Windows Mobile left them (switch
//! Wi-Fi off in Windows Mobile before the run for the "no Wi-Fi" figure).
//! The meter switches CPLD `0x1E`'s AUX mux, which Dell's `battdrvr` owns:
//! by the board-bit rule the run is watched by the owner. Step 5 leaves the
//! radios off (their drivers start them from off) and puts the rest back.
//!
//! Built with `RP_POWER_DOCKED` it is the unattended run instead (the
//! `docked` module's docs): no draw, the times and wake-ups the power
//! policy needs, on the dock with nobody there. Built with
//! `RP_POWER_STANDBY` it is the standby and clock-wake run (the `standby`
//! module's docs), with the owner present.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-POWER-OK";

/// `RP_POWER_CLOCKS`: the docked run's step 4 (turbo off and on, each
/// sleep's cost). Off unless asked, so the plain docked run changes no
/// clock at all.
#[cfg(target_os = "none")]
const WITH_CLOCKS: bool = option_env!("RP_POWER_CLOCKS").is_some();

/// `RP_POWER_104`: the runs take the 104 MHz point too. Only with the owner
/// present: it is the one point that halves the memory clock, and only one run
/// is known to have gone there on the X51v (power-0002, one trip, back).
#[cfg(target_os = "none")]
const WITH_104: bool = option_env!("RP_POWER_104").is_some();

#[cfg(target_os = "none")]
mod docked;
#[cfg(target_os = "none")]
mod standby;

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_cpld::Cpld;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_mbx_display::{Display, clock};
    use rp_drv_pxa_gpio::Gpio;
    use rp_drv_pxa_pwm::Backlight;
    use rp_hal_pxa27x::clocks;
    use rp_hal_pxa27x::{Mmio, rt};
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    use super::MARKER;

    rp_image::entry!(main);

    type Meter = rp_drv_battmeter::Meter<Mmio, Mmio, Mmio, rp_drv_cpld::handover::Table<'static>>;

    /// Steps shown on the screen (the label-the-screen rule).
    const STEPS: u32 = 6;
    /// How long each state is held (the first second not counted: the
    /// state settles).
    const HOLD_US: u64 = if QUICK { 1_500_000 } else { 10_000_000 };
    /// `RP_POWER_QUICK`: the same steps held for a second and no wait for
    /// the cable at the end, for the emulator (which has no cable and no
    /// battery): that every part goes off and comes back, never a figure.
    const QUICK: bool = option_env!("RP_POWER_QUICK").is_some();
    /// The backlight's levels measured, percent.
    const LEVELS: [u32; 6] = [100, 70, 40, 20, 5, 0];

    fn us_since(t0: u32) -> u64 {
        u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ)
    }

    /// The processor asleep (PXA270 idle) for `us`, woken by the timer.
    fn sleep(us: u32) {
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

    /// The processor busy for `us` (a spin, checked in).
    fn spin(us: u32) {
        let t = rt::ticks();
        while us_since(t) < u64::from(us) {
            rt::check_in();
        }
    }

    /// A state held for [`HOLD_US`]: the mux on the current, `wait`
    /// between samples (sleep or spin), every 250 ms after the first
    /// second; mean, low, high and the count.
    fn hold(m: &mut Meter, wait: fn(u32)) -> (u32, u32, u32, u32) {
        let was = m.begin();
        let t = rt::ticks();
        wait(1_000_000);
        let (mut sum, mut lo, mut hi, mut n) = (0u32, u32::MAX, 0u32, 0u32);
        while us_since(t) < HOLD_US {
            wait(250_000);
            let (ma, _) = m.sample();
            sum += ma;
            lo = lo.min(ma);
            hi = hi.max(ma);
            n += 1;
        }
        m.end(was);
        (sum / n.max(1), lo, hi, n)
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
        rt::idle_turbo_off(false);
        let _ = clocks::restore_saved();
        // step 5's alarm, never left to fire under the loader
        if ALARM_LENT.load(core::sync::atomic::Ordering::Relaxed) {
            rp_hal_pxa27x::rtc::Alarm::take().off();
        }
    }

    fn main() -> ! {
        rp_image::on_crash(put_back);
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            rp_image::fail("no display")
        };
        let mut disp = Display::new(regs);
        let (plane, _) = disp.adopt(MBX_VRAM_SIZE as usize);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        let mut con = Console::new(
            &mut vram[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            2,
            (0xFFFF, 0x0000),
        );
        let mut out = Tee(&mut con);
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
        if option_env!("RP_POWER_STANDBY").is_some() {
            if let Some(ram) = devices::take_scratch() {
                crate::standby::run(&mut out, ram);
            }
            finish()
        }
        let mut m: Meter = rp_drv_battmeter::Meter::new(Gpio::new(gpio_bus), cpld, ssp);
        let mut light = Backlight::new(pwm);
        let found = light.level();
        let mut settle = |us: u32| sleep(us);

        let _ = writeln!(
            out,
            "step 1 of {STEPS}: >>> UNPLUG THE DOCK'S POWER CABLE NOW, leave the USB in <<<"
        );
        if !m.wait_cable(false, 1200, &mut settle) {
            let _ = writeln!(
                out,
                "  the power cable stayed in for 2 minutes: nothing measured"
            );
            finish()
        }
        let _ = writeln!(
            out,
            "  on battery: {} mV. Don't touch the X51v until step 5.",
            m.battery_mv(&mut settle)
        );

        let _ = writeln!(
            out,
            "step 2 of {STEPS}: idle, the processor asleep, the backlight at {found}% (10 s)"
        );
        let idle = hold(&mut m, sleep);
        let _ = writeln!(
            out,
            "step 3 of {STEPS}: busy, the processor flat out (10 s)"
        );
        let busy = hold(&mut m, spin);
        let _ = writeln!(
            out,
            "step 4 of {STEPS}: the backlight's levels, asleep (10 s each)"
        );
        let mut lit = [(0u32, 0u32, 0u32, 0u32); LEVELS.len()];
        for (r, &level) in lit.iter_mut().zip(&LEVELS) {
            light.fade_to(level, &mut |us| sleep(us));
            *r = hold(&mut m, sleep);
        }
        // R659's idle gap (ours 218 mA asleep with the light off, Windows
        // Mobile 50): the parts one at a time, asleep, the light off.
        let _ = writeln!(
            out,
            "step 5 of {STEPS}: the parts, asleep, the backlight off (10 s each)"
        );
        let (point, cken) = (clocks::read().point(), rt::clock_enables());
        let parts = parts(&mut out, &mut m, &mut disp);
        light.fade_to(found, &mut |us| sleep(us));
        let mv = m.battery_mv(&mut settle);

        let _ = writeln!(
            out,
            "step 6 of {STEPS}: >>> PLUG THE DOCK'S POWER CABLE BACK IN NOW <<<"
        );
        let back = m.wait_cable(true, if QUICK { 2 } else { 1800 }, &mut settle);
        let _ = writeln!(
            out,
            "R659 results (mA: mean, low, high, samples), battery {mv} mV after:"
        );
        let _ = writeln!(out, "  idle, asleep, backlight {found}%: {idle:?}");
        let _ = writeln!(out, "  busy, backlight {found}%: {busy:?}");
        for (r, level) in lit.iter().zip(LEVELS) {
            let _ = writeln!(out, "  backlight {level}%, asleep: {r:?}");
        }
        for (name, r) in PARTS.iter().zip(parts) {
            if r.3 == 0 {
                let _ = writeln!(out, "  not run: {name}");
                continue;
            }
            let _ = writeln!(out, "  backlight 0%, asleep, {name}: {r:?}");
        }
        let _ = writeln!(
            out,
            "  the processor's sleep saves {} mA; the backlight costs {} mA from 0 to 100%",
            busy.0.saturating_sub(idle.0),
            lit[0].0.saturating_sub(lit[LEVELS.len() - 1].0)
        );
        let _ = writeln!(
            out,
            "  the power cable back in: {back}; the mux as found: {:#X}",
            m.last.0
        );
        let kept = clocks::read().point() == point && rt::clock_enables() == cken;
        let _ = writeln!(
            out,
            "  {} the core's clock and the clock enables as found",
            if kept { "ok " } else { "BAD" }
        );
        let _ = writeln!(out, "RETROPANE-POWER-WATCHED: {STEPS} steps, done");
        finish()
    }

    /// The states of step 5, each adding one part to the ones before, the
    /// parts likeliest to be the ~250 mA ours draws busy or idle first
    /// (battery.md "The current's scale").
    const PARTS: [&str; 9] = [
        "as the loader leaves it",
        "the Wi-Fi chip off (Dell's power-down)",
        "Bluetooth off (Dell's power-down)",
        "the sound chip and the speaker's amplifier off",
        "the CompactFlash slot's power off (left on with a card in it)",
        "the loader's USB host, serial and DMA clocks off",
        "turbo off while asleep (ADR-0031 rule 2)",
        "the 104 MHz point",
        "the 2700G's core clocks stopped",
    ];
    /// Each state's current: mean, low, high, samples.
    type Parts = [(u32, u32, u32, u32); PARTS.len()];

    /// Step 5: the backlight already at 0 (the last level of step 4).
    /// Every bit has a driver that switches it on the X51v already: the
    /// radios by their own power-downs, the codec's and the amplifier's
    /// bits, the CF slot's power; the 2700G's core clocks only through
    /// `clock::stop_whole` (no core register touched while they are off;
    /// the display keeps scanning, rp-gpubench run WG). The clocks are put
    /// back after; the radios stay off (their drivers start them from off).
    fn parts<B: rp_hal_api::RegisterBus>(
        out: &mut dyn Write,
        m: &mut Meter,
        disp: &mut Display<B>,
    ) -> Parts {
        let mut r: Parts = [(0, 0, 0, 0); PARTS.len()];
        let mut found = [0u16; 8];
        for (f, o) in found
            .iter_mut()
            .zip([0x02, 0x10, 0x12, 0x14, 0x16, 0x18, 0x1A, 0x1C])
        {
            *f = m.cpld().shadow(o);
        }
        let cken = rt::clock_enables();
        let _ = writeln!(
            out,
            "  CPLD 02/10/12/14/16/18/1A/1C {found:04x?}, CKEN {cken:08x}, the Wi-Fi reset (GPIO89) {}",
            u8::from(m.gpio().read(rp_wifi_x51v::WIFI_RESET))
        );
        r[0] = hold(m, sleep);
        {
            let (g, c) = m.board();
            rp_wifi_x51v::power_down(g, c);
        }
        r[1] = hold(m, sleep);
        {
            let (g, c) = m.board();
            rp_bt_x51v::power_down(g, c);
        }
        r[2] = hold(m, sleep);
        let sound = [(0x14, 1 << 1), (0x1C, 1 << 1)].map(|(o, bit)| {
            let was = m.cpld().shadow(o) & bit;
            m.cpld().clear(o, bit);
            (o, was)
        });
        r[3] = hold(m, sleep);
        if !m.cpld().cf_present() {
            m.cpld().set_cf_power(false, &mut Wait);
        }
        r[4] = hold(m, sleep);
        for bit in [rt::CKEN_UHC, rt::CKEN_FFUART, rt::CKEN_DMA] {
            rt::disable_clock(bit);
        }
        r[5] = hold(m, sleep);
        clocks::save();
        let was = rt::idle_turbo_off(true);
        r[6] = hold(m, sleep);
        rt::idle_turbo_off(was);
        let slow = clocks::POINTS[0].1;
        if crate::WITH_104 && clocks::change(slow) {
            r[7] = hold(m, sleep);
        }
        clocks::restore_saved();
        let stopped = clock::stop_whole(disp.regs());
        r[8] = hold(m, sleep);
        stopped.resume();
        rt::set_clock_enables(cken);
        for (o, was) in sound {
            m.cpld().set(o, was);
        }
        r
    }

    /// The CPLD driver's waits.
    struct Wait;
    impl rp_drv_cpld::Delay for Wait {
        fn delay_us(&mut self, us: u32) {
            rt::delay_us(us);
        }
    }

    fn finish() -> ! {
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
        }
        rp_image::finish()
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
