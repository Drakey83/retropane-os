//! The power jobs of the shell's loop (R787a, out of `fn main`): the
//! battery's reading, gauge and heat; the CPU's speed for what plays.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The battery (R707): read once a minute in steps, logged, the status
/// bar's gauge and the low notice; its heat judged and the charge rate
/// cut when hot.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn battery_pass(
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    spare_cpld: &mut Option<rp_audio_x51v::BoardCpld>,
    gauge: &mut crate::osbatt::Gauge,
    now_ms: u64,
    batt_odd: &mut bool,
    fuel: &mut rp_drv_battmeter::fuel::Fuel,
    heat: &mut crate::osbatt::Heat,
    gpio: &rp_audio_x51v::SharedGpio,
    rate_was: &mut Option<bool>,
    shell: &mut Shell,
) {
    let c = super::radios::cpld_of(audio, spare_cpld);
    if let Some(c) = c {
        use rp_drv_battmeter::{MUX_BITS, MUX_REG};
        let got = gauge.pass(
            now_ms,
            &mut |m| {
                let was = c.shadow(MUX_REG) & MUX_BITS;
                c.clear(MUX_REG, MUX_BITS);
                c.set(MUX_REG, m & MUX_BITS);
                was
            },
            &mut |cmd| pen::raw(cmd),
        );
        // A reading no running X51v's battery can give is no
        // reading (R750): said once in the log and passed by,
        // never taken as "empty" (the face with the light off).
        let got = got.filter(|r| batt_real(*r, batt_odd));
        if let Some(r) = got {
            let level = fuel.reading(r.mv, r.ma, r.docked(), now_ms);
            batt_log(r, fuel, now_ms);
            wakes_said(now_ms);
            if SLEEP_LOG {
                sleep_log(now_ms);
            }
            let was = *heat;
            *heat = heat.judge(&r);
            heat_log(&r, was, *heat);
            battery_rate(gpio, heat.cut, rate_was);
            shell.set_battery_hot(heat.hot);
            // Empty (R707): said and on the card at once, so a
            // battery that dies after this still leaves its log.
            if level == 0 && !r.docked() && !shell.battery_empty() {
                let _ = rp_logln!(
                    RunLog,
                    "battery: empty at {} mV at rest",
                    fuel.ocv(r.mv, r.ma)
                );
                rp_hal_x51v::cardsink::flush();
            }
            shell.set_battery(rp_shell::Battery {
                mv: u16::try_from(r.mv).unwrap_or(u16::MAX),
                docked: r.docked(),
                level,
            });
            // Wi-Fi off on a low battery (rp_wifi::low)
            crate::oswifi::battery(level, r.docked());
        }
    }
}

/// What the processor did since the last battery reading (R659, R858): the
/// share asleep, the times it woke a second, its clock now. A milliamp
/// figure alone can't say whether the OS or a part draws it, and the docked
/// X51v, whose battery gives nothing, can still say this.
fn sleep_log(now_ms: u64) {
    static LAST: rt::Global<(u32, u32, u32)> = rt::Global::new((0, 0, 0));
    let now = rt::ticks();
    let (slept, woke) = rt::slept();
    let was = LAST.with(|l| core::mem::replace(l, (now, slept, woke)));
    if let Some((share, wakes)) = crate::osbatt::asleep(was, (now, slept, woke), rt::TICK_HZ) {
        let _ = rp_logln!(
            RunLog,
            "power: asleep {}.{}% of the time since the last reading, {wakes} wake-ups a second, the core at {} MHz, at {} s",
            share / 10,
            share % 10,
            rp_hal_pxa27x::clocks::read().point().core_khz() / 1000,
            now_ms / 1000
        );
    }
}

/// How often each asked for the loop's next wake.
static ASKED: rt::Global<[u32; naps::N]> = rt::Global::new([0; naps::N]);

/// This pass's sleep was asked for by `who`.
#[inline(always)]
pub(super) fn asked(who: Who) {
    ASKED.with(|a| a[who as usize] = a[who as usize].wrapping_add(1));
}

/// Since the last battery reading: the loop's wakes a second and the three
/// that asked for most of them (the X51v's own count: the emulator's isn't).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn wakes_said(now_ms: u64) {
    static LAST: rt::Global<([u32; naps::N], u64)> = rt::Global::new(([0; naps::N], 0));
    let now = ASKED.with(|a| *a);
    let (was, at) = LAST.with(|l| core::mem::replace(l, (now, now_ms)));
    let ms = now_ms.saturating_sub(at).max(1);
    let all: u32 = now.iter().zip(&was).map(|(a, b)| a.wrapping_sub(*b)).sum();
    let [a, b, c] = naps::most(&now, &was);
    let _ = rp_logln!(
        RunLog,
        "power: {} loop wakes a second in {} s, asked by {} {}, {} {}, {} {}",
        u64::from(all) * 1000 / ms,
        ms / 1000,
        naps::NAMES[a.0],
        a.1,
        naps::NAMES[b.0],
        b.1,
        naps::NAMES[c.0],
        c.1
    );
}
