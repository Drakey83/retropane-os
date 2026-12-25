//! The docked, unattended half of `rp-power` (`RP_POWER_DOCKED`, the night
//! of 2026-12-25): what the power lines need that the dock's power doesn't
//! hide. **On the dock the battery gives nothing, so no draw can be
//! measured here**: these are the times, clocks, temperatures and wake-ups
//! the policy is built from; the milliamps stay with the watched run.
//!
//! 1. The power manager as Windows Mobile left it (its registers), the
//!    core's voltage pins, the charger's pins, the CPLD's status words.
//! 2. The two thermometers beside each other by the measured reference
//!    (R33), and each battery signal's settling after the mux switches,
//!    against Dell's fixed 100 ms.
//! 3. The clocks (624, 208 by turbo off; 104 only where `WITH_104` asks):
//!    each counted, what each switch costs, and SDRAM kept across them.
//! 4. Waking from idle at each, turbo off only while asleep included
//!    (`rt::idle_turbo_off`), against staying awake.
//! 5. The real-time clock: its second against the 13 MHz crystal, and its
//!    alarm ending an idle that nothing else would end for seconds (R372).
//! 6. The charger's pins, the voltage and the temperatures over a minute.
//!
//! Nothing is left changed: the clocks, the mux, the alarm and turbo as
//! found. No voltage pin and no unproven board bit is written.

use core::fmt::Write;

use rp_drv_battmeter::{AUX_DELL, AUX_REF, mux};
use rp_hal_pxa27x::clocks::{self, POINTS, POWER_REGS};
use rp_hal_pxa27x::{Mmio, diag, rt, rtc, soc::irq};
use rp_hal_x51v::cardsink;

type Meter = rp_drv_battmeter::Meter<Mmio, Mmio, Mmio, rp_drv_cpld::handover::Table<'static>>;

/// Printed when every step ran; the checks that failed are counted beside.
pub const MARKER: &str = "RETROPANE-POWER-DOCKED";

/// SDRAM written before the first clock change and read after each.
const KEEP: usize = 1024 * 1024;

fn us_of(ticks: u32) -> u32 {
    (u64::from(ticks) * 1_000_000 / u64::from(rt::TICK_HZ)) as u32
}

/// Asleep for `us` (idle mode, ended by the timer).
fn sleep(us: u32) {
    let t = rt::ticks();
    let want = (u64::from(us) * u64::from(rt::TICK_HZ) / 1_000_000) as u32;
    while rt::ticks().wrapping_sub(t) < want {
        let left = want - rt::ticks().wrapping_sub(t).min(want);
        rt::sleep_until(rt::ticks().wrapping_add(left.min(rt::TICK_HZ)), || false);
        rt::check_in();
    }
}

struct Run<'a, W: Write> {
    out: &'a mut W,
    m: Meter,
    ram: &'static mut [u8],
    bad: u32,
}

/// A line in the log and on the screen.
macro_rules! say {
    ($r:expr, $($t:tt)*) => {{ let _ = writeln!($r.out, $($t)*); }};
}

impl<W: Write> Run<'_, W> {
    fn check(&mut self, what: &str, ok: bool) {
        if !ok {
            self.bad += 1;
        }
        say!(self, "  {} {what}", if ok { "ok " } else { "BAD" });
    }

    /// False when the timer or its interrupt is dead: no sleep may follow.
    fn as_found(&mut self) -> bool {
        let regs = clocks::power_snapshot();
        for (c, r) in POWER_REGS.chunks(4).zip(regs.chunks(4)) {
            let _ = self.out.write_str(" ");
            for ((name, _), v) in c.iter().zip(r) {
                let _ = write!(self.out, " {name} {v:08x}");
            }
            say!(self, "");
        }
        // everything the probe reads safely, beside Windows Mobile's own
        // values (docs/hw/probe-2026-10-11.md): which clocks and pins the
        // loader leaves on that Windows Mobile has off (R659)
        let mut all = [0u32; diag::COUNT];
        diag::snapshot(&mut all);
        let mut at = all.iter();
        for (name, regs) in diag::GROUPS {
            let _ = write!(self.out, "  {name}:");
            for (r, v) in regs.iter().zip(&mut at) {
                let _ = write!(self.out, " {} {v:08x}", r.name);
            }
            say!(self, "");
        }
        let _ = self.out.write_str("  CPLD written:");
        for o in (2..=0x1E).step_by(2) {
            let v = self.m.cpld().shadow(o);
            let _ = write!(self.out, " {o:02x}={v:04x}");
        }
        say!(self, "");
        let c = clocks::read();
        say!(
            self,
            "  CCCR {:08x} CCSR {:08x} CLKCFG {:x} MDREFR {:08x}: {} MHz",
            c.cccr,
            c.ccsr,
            c.clkcfg,
            c.mdrefr,
            c.point().core_khz() / 1000
        );
        let cpld = self.m.cpld();
        let words = [0x00, 0x04, 0x06, 0x14].map(|o| cpld.read(o));
        let volts = [38, 4, 3].map(|p| u8::from(self.m.gpio().read(p)));
        say!(
            self,
            "  CPLD 00/04/06/14: {words:04x?}; GPIO13 {}; the voltage code (GPIO38, 4, 3) {volts:?}",
            u8::from(self.m.gpio().read(13))
        );
        self.charger();
        // before the first sleep waits on it: counted by loops, so a timer
        // that stands still is said and not waited for
        let t = rt::ticks();
        let ran = (0..1_000_000).any(|_| rt::ticks().wrapping_sub(t) > 1000);
        self.check("the 3.25 MHz timer runs", ran);
        // and that its interrupt comes, awake: np-docked's first sleep was
        // never ended by it (quality audit C126)
        let came = ran && rt::tick_arrives();
        self.check("the timer's interrupt comes", came);
        cardsink::flush();
        came
    }

    /// The charger's pins: power in (11), charging (93), done (88), all 0
    /// for yes; the rate (36), and whether it is an output.
    fn charger(&mut self) {
        let [p, c, d, r] = [11, 93, 88, 36].map(|n| u8::from(self.m.gpio().read(n)));
        let o = self.m.gpio().is_output(36);
        say!(
            self,
            "  charger: GPIO11 {p} (0 power in), GPIO93 {c} (0 charging), GPIO88 {d} (0 done), GPIO36 {r} (rate, output {o})"
        );
    }

    fn mean8(&mut self, cmd: u8) -> u32 {
        let _ = self.m.convert(cmd);
        (0..8).map(|_| u32::from(self.m.convert(cmd))).sum()
    }

    /// The thermistor and the chip's two diodes: (the reference in mV, the
    /// thermistor raw, the diodes).
    fn warmth(&mut self) -> (u32, u32, rp_drv_tsc2046::Diode) {
        let was = self.m.switch(mux::THERMISTOR);
        sleep(rp_drv_battmeter::SETTLE_US);
        let off = self.mean8(AUX_DELL);
        let on = self.mean8(AUX_REF);
        let mut diode = |ch| {
            let cmd = rp_drv_tsc2046::command_single(ch, rp_drv_tsc2046::PD_REF_ON);
            let _ = self.m.convert(cmd);
            (0..rp_drv_tsc2046::DIODE_SAMPLES)
                .map(|_| u32::from(self.m.convert(cmd)))
                .sum()
        };
        let d = rp_drv_tsc2046::Diode {
            temp0_sum: diode(rp_drv_tsc2046::single::TEMP0),
            temp1_sum: diode(rp_drv_tsc2046::single::TEMP1),
        };
        self.m.rest();
        self.m.switch(was);
        (rp_drv_battmeter::ref_mv(off, on), off / 8, d)
    }

    fn warmth_line(&mut self) {
        let (r, raw, d) = self.warmth();
        let mv = self.m.battery_mv(&mut sleep);
        let ma = self.m.ma(&mut sleep).0;
        say!(
            self,
            "  the thermistor raw {raw}; the chip {} tenths C by its reference of {r} mV, TEMP0 {}; the battery {mv} mV, giving {ma} mA",
            d.celsius_x10_at(r).unwrap_or(i32::MIN),
            d.temp0()
        );
    }

    /// Each signal's settling: the mux from the thermistor (or, for it,
    /// from the voltage) to the signal, read at once and at growing waits.
    fn settling(&mut self) {
        const AT_MS: [u32; 8] = [0, 1, 2, 5, 10, 20, 50, 100];
        for (name, to, from) in [
            ("voltage", mux::VOLTAGE, mux::THERMISTOR),
            ("thermistor", mux::THERMISTOR, mux::VOLTAGE),
            ("type", mux::TYPE, mux::VOLTAGE),
        ] {
            let was = self.m.switch(from);
            sleep(200_000);
            self.m.switch(to);
            let t = rt::ticks();
            let mut got = [0u16; AT_MS.len()];
            for (g, ms) in got.iter_mut().zip(AT_MS) {
                while us_of(rt::ticks().wrapping_sub(t)) < ms * 1000 {}
                let _ = self.m.convert(AUX_DELL);
                *g = self.m.convert(AUX_DELL);
            }
            self.m.rest();
            self.m.switch(was);
            rt::check_in();
            say!(self, "  {name}, raw at {AT_MS:?} ms: {got:?}");
        }
    }

    fn fill(&mut self) {
        for (i, w) in self.ram[..KEEP].chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&(i as u32).wrapping_mul(0x9E37_79B1).to_le_bytes());
        }
    }

    fn kept(&self) -> bool {
        self.ram[..KEEP]
            .chunks_exact(4)
            .enumerate()
            .all(|(i, w)| w == (i as u32).wrapping_mul(0x9E37_79B1).to_le_bytes())
    }

    /// `n` sleeps of 2 ms: how late each came back to its caller, in ticks
    /// of the 3.25 MHz timer (mean x 100, the worst).
    fn lateness(&mut self, n: u32) -> (u32, u32) {
        let (mut sum, mut worst) = (0, 0);
        for _ in 0..n {
            let at = rt::ticks().wrapping_add(rt::TICK_HZ / 500);
            rt::sleep_until(at, || false);
            let late = rt::ticks().wrapping_sub(at);
            sum += late;
            worst = worst.max(late);
        }
        rt::check_in();
        (sum * 100 / n, worst)
    }

    fn counted(&mut self, name: &str, want_khz: u32) {
        let khz = clocks::measure_core_khz(20);
        say!(self, "  {name}: the core counted at {khz} kHz");
        self.check(
            "the core at the clock asked for (1%)",
            khz.abs_diff(want_khz) <= want_khz / 100,
        );
        let kept = self.kept();
        self.check("1 MiB of memory kept", kept);
    }

    fn clocks(&mut self) {
        if !super::WITH_CLOCKS {
            say!(self, "  not run: this build changes no clock");
            return;
        }
        let found = clocks::save();
        let top = found.point();
        self.fill();
        say!(self, "  waking late, ticks of 0.31 us (mean x 100, worst):");
        let l = self.lateness(500);
        say!(self, "    asleep at {} MHz: {l:?}", top.core_khz() / 1000);
        let was = rt::idle_turbo_off(true);
        let l = self.lateness(500);
        rt::idle_turbo_off(was);
        say!(
            self,
            "    asleep with turbo off, back on at the wake: {l:?}"
        );
        self.counted("after 500 of those sleeps", top.core_khz());

        // the switch alone, many times
        let t = rt::ticks();
        for _ in 0..10_000 {
            clocks::set_turbo(false);
            clocks::set_turbo(true);
        }
        let each = us_of(rt::ticks().wrapping_sub(t)) / 20;
        say!(self, "  turbo off or on: {each} ns each (20,000 switches)");
        rt::check_in();
        cardsink::flush();

        clocks::set_turbo(false);
        self.counted("turbo off", top.with_turbo(false).core_khz());
        let l = self.lateness(500);
        say!(self, "    asleep and awake at 208 MHz: {l:?}");
        clocks::set_turbo(top.turbo);
        cardsink::flush();

        if super::WITH_104 {
            self.at_104(found);
        }
        self.counted("as found", top.core_khz());
        let now = clocks::read();
        self.check(
            "CCCR, CCSR and MDREFR as found",
            (now.cccr, now.ccsr, now.mdrefr) == (found.cccr, found.ccsr, found.mdrefr),
        );
    }

    /// The 104 MHz point, there and back nine times (owner present).
    fn at_104(&mut self, found: clocks::Raw) {
        let top = found.point();
        let slow = POINTS[0].1;
        let (mut down, mut up) = ([0u32; 8], [0u32; 8]);
        for (i, (d, u)) in down.iter_mut().zip(up.iter_mut()).enumerate() {
            say!(self, "  trip {} to 104 MHz starts", i + 1);
            cardsink::flush();
            rt::check_in();
            let t = rt::ticks();
            let ok = clocks::change(slow);
            *d = us_of(rt::ticks().wrapping_sub(t));
            sleep(5_000);
            let t = rt::ticks();
            let back = clocks::restore(found);
            *u = us_of(rt::ticks().wrapping_sub(t));
            if !(ok && back) {
                self.check("the 104 MHz point taken and left", false);
            }
            sleep(5_000);
        }
        say!(self, "  to 104 MHz, us each: {down:?}; back: {up:?}");
        self.counted("after 8 trips to 104 MHz", top.core_khz());
        if clocks::change(slow) {
            self.counted("the 104 MHz point", slow.core_khz());
            let l = self.lateness(500);
            say!(self, "    asleep and awake at 104 MHz: {l:?}");
        }
        let back = clocks::restore_saved();
        self.check("the clocks put back as found", back);
    }

    /// The timer's count as the RTC's second turns.
    fn next_second(&mut self) -> (u32, u32) {
        let s = rtc::seconds();
        let t = rt::ticks();
        while rtc::seconds() == s {
            // a stopped clock never turns: two seconds is enough to know
            if rt::ticks().wrapping_sub(t) > 2 * rt::TICK_HZ {
                break;
            }
        }
        rt::check_in();
        (rtc::seconds(), rt::ticks())
    }

    fn real_time(&mut self) {
        let mut line = rt::take_irq(irq::RTC_ALARM);
        let mut alarm = rtc::Alarm::take();
        crate::image::ALARM_LENT.store(true, core::sync::atomic::Ordering::Relaxed);
        let (rtar, rtsr) = alarm.raw();
        let (s0, t0) = self.next_second();
        say!(
            self,
            "  RCNR {s0}, RTAR {rtar:08x}, RTSR {rtsr:04x} as found"
        );
        self.check("the clock's second turns", s0 != 0);
        for ahead in [2, 3] {
            let (s, t) = self.next_second();
            say!(self, "  asleep now until the alarm, {ahead} s ahead");
            cardsink::flush();
            alarm.set(s.wrapping_add(ahead));
            // asleep until any interrupt: the timer only as the way out,
            // two seconds after the alarm is due
            let out = t.wrapping_add((ahead + 2) * rt::TICK_HZ);
            let matched = || rtc::Alarm::take().matched();
            rt::sleep_until(out, matched);
            let woke = us_of(rt::ticks().wrapping_sub(t));
            let by_alarm = line.as_mut().is_some_and(|l| l.take());
            say!(
                self,
                "  the alarm {ahead} s ahead: awake after {woke} us, by the alarm {by_alarm}"
            );
            self.check(
                "the clock's alarm ended the sleep on its second",
                by_alarm && woke.abs_diff(ahead * 1_000_000) < 20_000,
            );
            // the status cleared before the line is armed again
            alarm.off();
            if let Some(l) = line.as_mut() {
                l.done();
            }
            rt::check_in();
        }
        alarm.give_back();
        crate::image::ALARM_LENT.store(false, core::sync::atomic::Ordering::Relaxed);
        let back = rtc::Alarm::take().raw();
        self.check("the alarm's second put back as found", back.0 == rtar);
        // (the emulator's clock can't clear an enable: `emu-power` knows)
        self.check(
            "the alarm's enable put back as found",
            back.1 & rtc::ALE == rtsr & rtc::ALE,
        );
        // the second against the 13 MHz crystal, over 40 s with step 6's
        // readings in between
        for k in 0..4 {
            say!(self, "  after {} s:", k * 10);
            self.charger();
            self.warmth_line();
            sleep(9_000_000);
        }
        let (s1, t1) = self.next_second();
        let secs = s1.wrapping_sub(s0);
        let ticks = t1.wrapping_sub(t0);
        let want = secs.wrapping_mul(rt::TICK_HZ);
        let off = i64::from(ticks) - i64::from(want);
        say!(
            self,
            "  {secs} of the clock's seconds were {ticks} ticks: {} parts per million",
            off * 1_000_000 / i64::from(want.max(1))
        );
        self.check(
            "the clock's tick is one second (0.1%)",
            off.unsigned_abs() < u64::from(want / 1000).max(1),
        );
    }
}

/// Every step, each named before it starts and flushed to the card, so a
/// run that never returns still says where it stopped.
pub fn run(out: &mut impl Write, m: Meter, ram: &'static mut [u8]) {
    let mut r = Run {
        out,
        m,
        ram,
        bad: 0,
    };
    say!(
        r,
        "RetroPane power, docked (nobody needed, about 90 s). On the dock's power the battery gives nothing: no draw is measured."
    );
    const N: usize = 5;
    const STEPS: [&str; N] = [
        "the power manager and the charger as found",
        "the two thermometers",
        "the battery signals' settling",
        "the clocks already proven",
        "the real-time clock and the charger, 50 s",
    ];
    for (k, name) in STEPS.iter().enumerate() {
        say!(r, "step {} of {N}: {name}", k + 1);
        cardsink::flush();
        match k {
            0 => {
                if !r.as_found() {
                    say!(r, "{MARKER}: ended at step 1, nothing could wake a sleep");
                    cardsink::flush();
                    return;
                }
            }
            1 => (0..3).for_each(|_| r.warmth_line()),
            2 => r.settling(),
            3 => r.clocks(),
            _ => r.real_time(),
        }
        rt::check_in();
    }
    let bad = r.bad;
    say!(r, "{MARKER}: {N} steps, {bad} BAD");
    cardsink::flush();
}
