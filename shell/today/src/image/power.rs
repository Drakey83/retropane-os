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
    let c = match audio.as_mut() {
        Some(a) => a.board_mut().cpld.as_mut(),
        None => spare_cpld.as_mut(),
    };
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
            let was = *heat;
            *heat = heat.judge(&r);
            heat_log(&r, was, *heat);
            battery_rate(gpio, heat.cut, rate_was);
            shell.set_battery_hot(heat.hot);
            // Empty (R707): said and on the card at once, so a
            // battery that dies after this still leaves its log.
            if level == 0 && !r.docked() && !shell.battery_empty() {
                let _ = writeln!(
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
