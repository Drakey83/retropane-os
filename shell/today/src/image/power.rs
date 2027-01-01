//! The power jobs of the shell's loop (R787a, out of `fn main`): the
//! battery's reading, gauge and heat; the CPU's speed for what plays.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The battery (R707): read once a minute (sooner near empty) in steps,
/// logged, the status bar's gauge and the low notice; its heat judged and
/// the charge rate cut when hot. What a battery running out asks for.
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
    light: u32,
    shell: &mut Shell,
) -> rp_drv_battmeter::last::Do {
    let mut asked = rp_drv_battmeter::last::Do::default();
    runout::power_look(gpio, gauge, now_ms);
    draws::first(gauge);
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
        let got = got
            .map(|r| draws::played(runout::played(r, now_ms), now_ms))
            .filter(|r| batt_real(*r, batt_odd));
        if let Some(r) = got
            && !draws::took(&r, gauge, shell.on_battery(), now_ms)
            && !eightcolors::took(&r, gauge, shell.on_battery(), now_ms)
        {
            let level = fuel.reading(r.mv, r.ma, r.docked(), now_ms);
            grouptest::reading(r.ma, r.docked(), now_ms);
            batt_log(r, fuel, now_ms);
            asked = runout::reading(&r, level, fuel.doubt(), gauge, now_ms);
            eightcolors::soon(gauge, now_ms);
            if !r.docked() {
                on_log(c, light, now_ms);
            }
            wakes::said(now_ms);
            parts_said(gpio, shell);
            LOGGED.store(true, core::sync::atomic::Ordering::Relaxed);
            if SLEEP_LOG {
                sleep_log(now_ms);
            }
            let was = *heat;
            *heat = heat.judge(&r);
            grouptest::warmth(heat.deci_c);
            heat_log(&r, was, *heat);
            battery_rate(gpio, heat.cut, rate_was);
            shell.set_battery_hot(heat.hot);
            card_failing(shell);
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
    asked
}

/// Says it when the SD card is failing (R1438), looked at with the battery.
fn card_failing(shell: &mut Shell) {
    static TOLD: rt::Global<u32> = rt::Global::new(0);
    let n = super::RESCUED.load(core::sync::atomic::Ordering::Relaxed);
    if TOLD.with(|t| rp_today::cardback::failing(n, t)) {
        let _ = rp_logln!(
            RunLog,
            "sd: THE CARD IS FAILING: {n} places read only block by block; the user is told"
        );
        shell.tell("SD card is failing");
    }
}

/// Whether the owner has Wi-Fi (bit 0) and Bluetooth (bit 1) on.
pub(super) static RADIOS: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Whether a radio has the loop look for its answers: Bluetooth on, or Wi-Fi
/// on and not left to its own line ([`crate::oswifi::still`]).
pub(super) fn radios_want() -> bool {
    match RADIOS.load(core::sync::atomic::Ordering::Relaxed) {
        0 => false,
        1 => !crate::oswifi::still(),
        _ => true,
    }
}

/// The radios as the shell has them, told at every change.
pub(super) fn radios_are(wifi: bool, bluetooth: bool) {
    RADIOS.store(
        u8::from(wifi) | u8::from(bluetooth) << 1,
        core::sync::atomic::Ordering::Relaxed,
    );
}

/// What was powered at the battery reading just logged (R659), so each
/// kit's log compares state by state with Windows Mobile's figures (`cargo
/// xtask draw`): the light, the radios, the sound chip, the processor's
/// speed and the clock enables. A radio powered while it is off for the
/// user, at two readings in a row (a minute apart: not one starting or
/// stopping), is `LEFT ON`, and that check fails on it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn on_log(c: &rp_audio_x51v::BoardCpld, light: u32, now_ms: u64) {
    static WAS: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
    let asked = RADIOS.load(core::sync::atomic::Ordering::Relaxed);
    // each radio's own supply (`rp_wifi_x51v::POWER_BITS`, bt's)
    let on = u8::from(c.shadow(0x1C) & 1 != 0) | u8::from(c.shadow(0x16) & 8 != 0) << 1;
    let extra = on & !asked;
    let left = extra & WAS.swap(extra, core::sync::atomic::Ordering::Relaxed);
    let name = |bit: u8, name: &'static str| if on & bit != 0 { name } else { "" };
    let _ = rp_logln!(
        RunLog,
        "power: on: light {}{}{}{}{}, clocks {:08x}, {} MHz, at {} s",
        light * 1000 / rp_drv_pxa_pwm::COUNTS,
        name(1, ", Wi-Fi"),
        name(2, ", Bluetooth"),
        if c.shadow(0x1C) & 2 != 0 {
            ", sound"
        } else {
            ""
        },
        if left != 0 { " (LEFT ON)" } else { "" },
        rt::clock_enables(),
        rp_hal_pxa27x::clocks::read().point().core_khz() / 1000,
        now_ms / 1000
    );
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

/// A battery reading was just logged: its split by parts is owed.
static LOGGED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// One is owed now (the draw run's, whose readings aren't logged).
pub(super) fn owe_split() {
    LOGGED.store(true, core::sync::atomic::Ordering::Relaxed);
}

/// Whether one is owed ([`super::draw::rest_line`]), once a reading.
pub(super) fn logged() -> bool {
    LOGGED.swap(false, core::sync::atomic::Ordering::Relaxed)
}

/// Ticks the loop has rested, wrapping: its own sleeps, in which the other
/// threads may work: not the processor's rest. (The processor's own count, [`sleep_log`], isn't shown on the X51v: C126.)
static RESTED: rt::Global<u32> = rt::Global::new(0);

/// The loop's rest so far, ticks, wrapping.
pub(super) fn rest_so_far() -> u32 {
    RESTED.with(|r| *r)
}

/// The loop is in one of its sleeps: another thread's work now is in none of
/// the loop's own time.
static RESTS: rt::Global<bool> = rt::Global::new(false);

/// Whether it is.
pub(super) fn resting() -> bool {
    RESTS.with(|r| *r)
}

/// The loop is about to sleep ([`rested`] ends it).
#[inline(always)]
pub(super) fn rests() {
    RESTS.with(|r| *r = true);
}

/// The loop slept for `ticks`.
#[inline(always)]
pub(super) fn rested(ticks: u32) {
    RESTS.with(|r| *r = false);
    RESTED.with(|r| *r = r.wrapping_add(ticks));
}

/// What could draw or heat the battery, beside its reading (kit 21 ended at
/// 48.3 C and its log could not split the parts). Every pin only read.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn parts_said(gpio: &rp_audio_x51v::SharedGpio, shell: &Shell) {
    static LAST: rt::Global<Option<(u32, u32)>> = rt::Global::new(None);
    let now = (rt::ticks(), RESTED.with(|r| *r));
    // (none in the first line: no reading before it to count from)
    let share = LAST
        .with(|l| l.replace(now))
        .and_then(|was| crate::osbatt::asleep((was.0, was.1, 0), (now.0, now.1, 0), rt::TICK_HZ))
        .map(|s| s.0 / 10);
    let pins = gpio.try_borrow_mut().ok().map(|mut g| {
        // GPIO93 low: charging; GPIO88 low: done; GPIO36 high: the fast
        // rate (docs/hw/battery.md)
        [93, 88, 36].map(|p| u8::from(g.read(p)))
    });
    let song = sound::with(|p| {
        p.music
            .as_ref()
            .is_some_and(|m| m.song.is_some() && !m.paused)
    });
    let _ = rp_logln!(
        RunLog,
        "power: charger pins 93, 88, 36 {pins:?}; light {}%; core {} MHz, the loop at rest {share:?} %; Wi-Fi {}; {}",
        shell.backlight_level(),
        rp_hal_pxa27x::clocks::read().point().core_khz() / 1000,
        match (crate::oswifi::is_on(), crate::oswifi::air().2) {
            (false, _) => "off",
            (true, true) => "dozing",
            (true, false) => "awake",
        },
        if crate::osradio::playing() {
            "a station playing"
        } else if song {
            "a song playing"
        } else {
            "no music"
        }
    );
}
