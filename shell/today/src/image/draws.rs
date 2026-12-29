//! The whole OS's battery current measured by itself (R659,
//! [`rp_today::draws`]), in a build made for it (`RP_DRAW_RUN`, a run the
//! user starts). Every other build has nothing of it.
//!
//! He sees the light only: on, the Axim may come out of the dock or the run
//! is over; off, it is measuring.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_hal_x51v::lowvolt;
use rp_today::draws::{Doing, EVERY_MS, Light, Run, STATES, Said, as_asked};

pub(super) const ON: bool = option_env!("RP_DRAW_RUN").is_some();
// each saving it switches has to be there to switch
const _: () = assert!(
    !ON || (still::ON && lowvolts::ON),
    "RP_DRAW_RUN goes with RP_STILL_SLEEP and RP_LOW_VOLTS"
);
// and nothing that lowers the voltage by itself, nor the 104 MHz level
const _: () = assert!(
    !ON || (option_env!("RP_LOW_VOLTS_TEST").is_none() && !lowvolt::DEEP_BUILT),
    "RP_DRAW_RUN goes without the voltage's own tests and 104 MHz"
);
/// The emulator's check (`RP_DRAW_RUN=2`, `cargo xtask emu-draws`): its X51v
/// has no battery and is always docked, so both are played.
const PLAYED: bool =
    ON && matches!(option_env!("RP_DRAW_RUN"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'2');
/// The check's second run: the lower voltage not allowed.
const PLAYED_WITHOUT: bool = option_env!("RP_DRAW_NO_VOLTS").is_some();
const POWER_GONE_MS: u64 = 20_000;
const CABLE_GONE_MS: u64 = 75_000;
/// The board's USB power (CPLD `0x1C`, docs/hw/udc.md): Dell's driver
/// switches it with the cable.
const USB_REG: usize = 0x1C;
const USB_POWER: u16 = 1 << 3;
/// The external power's pin: 0 with power in (docs/hw/battery.md).
const POWER_IN: u8 = 11;
/// The USB client's frame number: the PC's own millisecond count, still once
/// the cable is out.
const UDCFNR: usize = 0x14;

static RUN: rt::Global<Run> = rt::Global::new(Run::new());
/// The 2700G's time asleep, ms ([`slept`]).
static CHIP_MS: rt::Global<u32> = rt::Global::new(0);
/// The board's USB power taken away by us.
static USB_OFF: rt::Global<bool> = rt::Global::new(false);

/// Whether the PC is on the cable: its frame number moved within 200 ms.
fn cable(udc: Option<u32>, now_ms: u64) -> bool {
    static SEEN: rt::Global<(u32, u64)> = rt::Global::new((u32::MAX, 0));
    if PLAYED {
        return now_ms < CABLE_GONE_MS;
    }
    let Some(n) = udc else { return false };
    SEEN.with(|s| {
        if s.0 != n {
            *s = (n, now_ms);
        }
        now_ms.saturating_sub(s.1) < 200
    })
}

/// The frame number's place, for the loop to read.
pub(super) const FRAME: usize = UDCFNR;

/// Begins the run: the dock's power is to go within three minutes.
/// `with_low_volts` is false unless the user has said yes to the lower core
/// voltage by name: then nothing in this build lowers it at any time. Whoever
/// calls writes nothing to the card, opens no sound and turns no radio on
/// until [`over`].
pub(super) fn start(with_low_volts: bool, now_ms: u64) {
    if ON {
        let _ = rp_logln!(
            RunLog,
            "draw: begun, the lower voltage {}",
            if with_low_volts {
                "allowed"
            } else {
                "not allowed"
            }
        );
        RUN.with(|r| r.start(now_ms, with_low_volts));
    }
}

/// Whether the run is over: its last state read, or cut short by the dock's
/// power, a low battery or a wait of three minutes
/// ([`rp_today::draws::LONGEST_MS`] at most, from [`start`]). The light, the
/// USB power, the 2700G's memory and standby are the shell's again by then.
pub(super) fn over() -> bool {
    ON && RUN.with(|r| r.over())
}

/// Whether a card write now would spoil a figure.
pub(super) fn quiet() -> bool {
    ON && RUN.with(|r| r.state().is_some())
}

/// Once a pass, before the voltage's step and the light's.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn step(
    shell: &mut Shell,
    gpio: &rp_audio_x51v::SharedGpio,
    frame: Option<u32>,
    cpld: Option<&mut rp_audio_x51v::BoardCpld>,
    now_ms: u64,
) {
    if !ON {
        return;
    }
    if PLAYED && now_ms >= 5_000 {
        static BEGUN: rt::Global<bool> = rt::Global::new(false);
        if !BEGUN.with(|b| core::mem::replace(b, true)) {
            start(!PLAYED_WITHOUT, now_ms);
        }
    }
    let power = if PLAYED {
        now_ms < POWER_GONE_MS
    } else {
        !gpio.borrow_mut().read(POWER_IN)
    };
    let cable = cable(frame, now_ms);
    let was_on = RUN.with(|r| r.on());
    // (one state's end and the next one's start in the same pass: the light
    // never comes on between them)
    while let Some(said) = RUN.with(|r| r.step(now_ms, power, cable)) {
        say(said);
    }
    let (on, state) = RUN.with(|r| (r.on(), r.state()));
    let off = state.is_some_and(|s| s.usb_off);
    // (only what this run took away is put back)
    if let Some(c) = cpld {
        USB_OFF.with(|u| {
            if off && !*u && c.shadow(USB_REG) & USB_POWER != 0 {
                c.clear(USB_REG, USB_POWER);
                *u = true;
            } else if !off && *u {
                c.set(USB_REG, USB_POWER);
                *u = false;
            }
        });
    }
    // The light off is the standby clock's: where the OS rests, and the one
    // place the user allowed the lower voltage.
    if on {
        let dark = state.is_some_and(|s| s.light == Light::Off);
        shell.allow_standby(dark);
        if dark {
            shell.stand_by();
        }
    } else if was_on {
        // (refused once, a standby that is up ends)
        shell.allow_standby(false);
        shell.allow_standby(true);
    }
}

#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn say(said: Said) {
    let low_volts = RUN.with(|r| r.low_volts());
    match said {
        Said::Begin(k) => {
            let _ = rp_logln!(
                RunLog,
                "draw: state {}: {}{}; the radios {:02b}",
                k + 1,
                STATES[k].name,
                if STATES[k].volts && !low_volts {
                    " but the voltage"
                } else {
                    ""
                },
                RADIOS.load(core::sync::atomic::Ordering::Relaxed)
            );
        }
        Said::Done(k, f) => {
            let _ = rp_logln!(
                RunLog,
                "draw: state {} {}: {} mA ({} to {}, {} readings); the pins at 100 in {}, 208 MHz or less in {}, the USB power off in {}, the 2700G asleep {} ms",
                k + 1,
                if as_asked(&STATES[k], low_volts, &f) {
                    "read"
                } else {
                    "BAD, not as asked"
                },
                f.mean(),
                f.low,
                f.high,
                f.n,
                f.volts,
                f.slow,
                f.usb,
                f.chip.1.wrapping_sub(f.chip.0)
            );
        }
        Said::Passed(k) => {
            let _ = rp_logln!(
                RunLog,
                "draw: state {} passed by: {}",
                k + 1,
                if STATES[k].volts {
                    "the lower voltage was not allowed"
                } else {
                    "its cable was out already"
                }
            );
        }
        Said::Lift => {
            let _ = rp_logln!(RunLog, "draw: the light on: out of the dock now");
        }
        Said::Over(whole) => {
            let _ = rp_logln!(
                RunLog,
                "draw: over, {}",
                if whole {
                    "every state had its turn"
                } else {
                    "cut short by the dock's power, a low battery or a wait too long"
                }
            );
            rp_hal_x51v::cardsink::flush();
        }
    }
}

/// The light's counts for `want`, the shell's own.
pub(super) fn light(want: u32) -> u32 {
    if !ON {
        return want;
    }
    let counts = rp_drv_pxa_pwm::COUNTS;
    RUN.with(|r| match r.state().map(|s| s.light) {
        Some(Light::Off) => 0,
        Some(Light::Of216(n)) => counts * n / 216,
        None if r.lifting() => counts,
        None => want,
    })
}

/// Whether the voltage may go down: `may`, the standby clock's, in every
/// other build; in this one only in the states that ask for it as well, and
/// never where [`start`] was not told it may.
pub(super) fn volts(may: bool) -> bool {
    if !ON {
        return may;
    }
    may && RUN.with(|r| r.volts())
}

/// Whether the 2700G may sleep.
pub(super) fn memory() -> bool {
    !ON || RUN.with(|r| r.state().is_some_and(|s| s.memory))
}

/// The 2700G slept so long.
pub(super) fn slept(ticks: u32) {
    if ON {
        CHIP_MS.with(|c| *c = c.wrapping_add(ticks / TICKS_MS));
    }
}

/// A reading: the next one soon (`known`: the shell knows the battery is in
/// use), and whether this run keeps it (no line on
/// the card for it: a write would raise the voltage and draw).
pub(super) fn took(
    r: &crate::osbatt::Reading,
    gauge: &mut crate::osbatt::Gauge,
    known: bool,
    now_ms: u64,
) -> bool {
    if !ON {
        return false;
    }
    let doing = Doing {
        pins: lowvolt::code().0,
        mhz: rp_hal_pxa27x::clocks::read().point().core_khz() / 1000,
        chip_ms: CHIP_MS.with(|c| *c),
        usb_off: USB_OFF.with(|u| *u),
    };
    RUN.with(|run| {
        if run.state().is_none() {
            return false;
        }
        run.reading(now_ms, r.mv, r.ma, doing);
        gauge.next_at(now_ms + EVERY_MS);
        // (the shell has to know it is off the dock: one reading of its own)
        known
    })
}

/// [`PLAYED`]'s battery: half full, 200 mA.
pub(super) fn played(r: crate::osbatt::Reading, now_ms: u64) -> crate::osbatt::Reading {
    if !PLAYED {
        return r;
    }
    crate::osbatt::Reading {
        mv: 3_900,
        ma: if now_ms < POWER_GONE_MS { 0 } else { 200 },
        ..r
    }
}
