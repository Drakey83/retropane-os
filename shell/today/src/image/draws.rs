//! The whole OS's battery current measured by itself (R659,
//! [`rp_today::draws`]), in a build made for it (`RP_DRAW_RUN`, a run the
//! user starts). Every other build has nothing of it.
//!
//! He sees the light only: on, the Axim may come out of the dock or the run
//! is over; off, it is measuring.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_hal_x51v::lowvolt;
use rp_today::draws::{
    Allowed, Core, Doing, EVERY_MS, Light, Radio, Run, SETTLE_MS, STATES, Said, Screen, Sky,
    as_asked,
};

pub(super) const ON: bool = option_env!("RP_DRAW_RUN").is_some();
// each saving it switches has to be there to switch
const _: () = assert!(
    !ON || (still::ON && lowvolts::ON),
    "RP_DRAW_RUN goes with RP_STILL_SLEEP and RP_LOW_VOLTS"
);
// and nothing that lowers the voltage by itself, nor the 104 MHz level
const _: () = assert!(
    !ON || option_env!("RP_LOW_VOLTS_TEST").is_none(),
    "RP_DRAW_RUN goes without the voltage's own tests"
);
// (the lines low in every state would leave the first without its step)
const _: () = assert!(
    !ON || !rp_audio_x51v::LINES_LOW,
    "RP_DRAW_RUN goes without RP_LINES_LOW"
);
// (its fourth state is the radio told it may sleep)
const _: () = assert!(
    !rp_today::draws::RADIOS || option_env!("RP_BT_SLEEP").is_some(),
    "RP_DRAW_RADIOS goes with RP_BT_SLEEP"
);
/// The emulator's check (`RP_DRAW_RUN=2`, `cargo xtask emu-draws`): its X51v
/// has no battery and is always docked, so both are played.
const PLAYED: bool =
    ON && matches!(option_env!("RP_DRAW_RUN"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'2');
/// Docked and alone ([`rp_today::draws::DRY`]): the dock's power and the PC are
/// taken as gone, and nothing is allowed that would need them to be.
const DRY: bool = rp_today::draws::DRY;
const _: () = assert!(
    !DRY || (!lowvolt::DEEP_BUILT && !PLAYED),
    "RP_DRAW_DRY goes without RP_LOW_VOLTS_104 and the emulator's played dock"
);
/// The check's second run: the lower voltage not allowed.
const PLAYED_WITHOUT: bool = option_env!("RP_DRAW_NO_VOLTS").is_some();
const POWER_GONE_MS: u64 = 20_000;
/// The start-up's own work is over by then.
const BOOT_MS: u64 = 15_000;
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
/// It is off now, by us or as found (out of the dock it may be already).
static USB_IS_OFF: rt::Global<bool> = rt::Global::new(false);
/// A state has begun: its first reading is owed at the end of its settling,
/// ms (0: none). The gauge's own next one can be a minute away.
static FIRST_AT: rt::Global<u64> = rt::Global::new(0);

/// The sound's lines as they were (function, output, level) before a state
/// held them low; `None`: untouched.
static SOUND_WAS: rt::Global<Option<[(u8, bool, bool); 5]>> = rt::Global::new(None);
/// The Wi-Fi chip's reset was high before a state held it low.
static WIFI_WAS_HIGH: rt::Global<bool> = rt::Global::new(false);

/// The lines into the sound's and the Wi-Fi's chip, each held low only while
/// its chip has no supply, and put back as found.
fn lines(
    s: Option<&rp_today::draws::State>,
    gpio: &rp_audio_x51v::SharedGpio,
    c: &rp_audio_x51v::BoardCpld,
) {
    use rp_audio_x51v::{CODEC_POWER, I2S_PINS};
    use rp_wifi_x51v::{POWER_BITS, WIFI_RESET};
    let mut g = gpio.borrow_mut();
    let codec_off = c.shadow(CODEC_POWER.0) & CODEC_POWER.1 == 0;
    let sound = codec_off && s.is_some_and(|s| s.sound_low);
    SOUND_WAS.with(|was| {
        if sound && was.is_none() {
            *was = Some(I2S_PINS.map(|(p, ..)| (g.function(p), g.is_output(p), g.read(p))));
            for (p, ..) in I2S_PINS {
                g.make_output(p, false);
                g.set_function(p, 0);
            }
        } else if !sound && let Some(old) = was.take() {
            // (a codec powered meanwhile has set its own lines)
            if codec_off {
                for ((p, ..), (function, output, high)) in I2S_PINS.into_iter().zip(old) {
                    g.set_function(p, function);
                    if output {
                        g.make_output(p, high);
                    } else {
                        g.make_input(p);
                    }
                }
            }
        }
    });
    // (its first bit, `0x02`'s, is no supply: Dell's power-down sets it)
    let wifi_off = POWER_BITS[1..].iter().all(|&(r, b)| c.shadow(r) & b == 0);
    let wifi = wifi_off && s.is_some_and(|s| s.wifi_low);
    WIFI_WAS_HIGH.with(|was| {
        if wifi && !*was && g.read(WIFI_RESET) {
            g.make_output(WIFI_RESET, false);
            *was = true;
        } else if !wifi && *was {
            if wifi_off {
                g.make_output(WIFI_RESET, true);
            }
            *was = false;
        }
    });
    LINES_LOW.with(|l| {
        *l = (
            I2S_PINS.iter().all(|&(p, ..)| g.is_output(p) && !g.read(p)),
            !g.read(WIFI_RESET),
        );
    });
}

/// What the last sleep of the 2700G had off ([`napped`]), the longest its PLL
/// took to lock (us), and that it once did not.
static NAPPED: rt::Global<(u8, u32, bool)> = rt::Global::new((0, 0, false));
/// What the state wants off with the 2700G asleep; a PLL that once did not
/// lock is left alone.
pub(super) fn extra() -> u8 {
    let want = if ON {
        RUN.with(|r| r.state().map_or(0, |s| s.extra))
    } else {
        still::DEEPER
    };
    if NAPPED.with(|n| n.2) {
        want & !rp_today::draws::PLL
    } else {
        want
    }
}

pub(super) fn napped(what: u8) {
    if ON {
        NAPPED.with(|n| n.0 = what);
    }
}

/// `PLLSTAT` with the PLL written off, at the last sleep that did it.
static PLL_STAT: rt::Global<u32> = rt::Global::new(0);

pub(super) fn pll_stat(stat: u32) {
    if ON {
        PLL_STAT.with(|s| *s = stat);
    }
}

pub(super) fn locked(us: u32) {
    if ON {
        NAPPED.with(|n| n.1 = n.1.max(us));
    }
}

#[cold]
#[inline(never)]
pub(super) fn never_locked() {
    NAPPED.with(|n| n.2 = true);
    let _ = rp_logln!(
        RunLog,
        "still: BAD the 2700G's PLL did not lock again; it goes on with the display's clock, the PLL left alone from here on"
    );
}

/// The radios as they are now, told by [`radios_are`] each pass.
static AIR: rt::Global<Option<Radio>> = rt::Global::new(Some(Radio::None));

/// The radios as the loop has them ([`rp_today::draws::radio_is`]).
pub(super) fn radios_are(wifi: rp_app::radio::WifiNow, bt: rp_app::radio::BtNow) {
    use rp_app::radio::{BtNow, WifiNow};
    if ON {
        let wifi = match wifi {
            WifiNow::Off => None,
            w => Some(matches!(w, WifiNow::Joined { .. })),
        };
        let is =
            rp_today::draws::radio_is(wifi, !matches!(bt, BtNow::Off), rp_bt_x51v::slept_last());
        AIR.with(|a| *a = is);
    }
}

/// The state's radio switched on, the one before's off, once a state. The
/// owner's own switches on the card are not touched.
fn radios(s: Option<&rp_today::draws::State>) {
    use rp_app::radio::Ask;
    static HAS: rt::Global<Radio> = rt::Global::new(Radio::None);
    let want = s.map_or(Radio::None, |s| s.radio);
    let was = HAS.with(|h| core::mem::replace(h, want));
    if want == was {
        return;
    }
    let bluetooth = |r| matches!(r, Radio::Bluetooth | Radio::BluetoothSleeps);
    if (want == Radio::Wifi) != (was == Radio::Wifi) {
        crate::oswifi::queue(Ask::WifiPower(want == Radio::Wifi));
    }
    if bluetooth(want) || bluetooth(was) {
        rp_bt_x51v::may_sleep(want == Radio::BluetoothSleeps);
        ASKED.with(|a| {
            *a = [
                bluetooth(was).then_some(false),
                bluetooth(want).then_some(true),
            ]
        });
    }
}

/// Bluetooth's switches still to be made, in order.
static ASKED: rt::Global<[Option<bool>; 2]> = rt::Global::new([None; 2]);

/// Bluetooth's next switch, `up` whether it is powered: off is waited for
/// before on again.
pub(super) fn bluetooth(up: bool) -> Option<bool> {
    if !ON {
        return None;
    }
    ASKED.with(|a| match *a {
        [Some(false), _] => a[0].take().filter(|_| up),
        [None, Some(true)] if !up => a[1].take(),
        _ => None,
    })
}

/// The unused clocks off while the state asks.
fn clocks(s: Option<&rp_today::draws::State>) {
    unused::rest(s.is_some_and(|s| s.extra & rp_today::draws::CLOCKS != 0));
}

/// The picture is all white ([`white`]).
static WHITE: rt::Global<bool> = rt::Global::new(false);

/// We made the picture white and have not had it drawn afresh since.
static WHITENED: rt::Global<bool> = rt::Global::new(false);

/// The picture shown made all white while the state asks for it, once a pass
/// with the engine idle; again after the clock face drew over it. `true` once
/// when the state is over: the shell has to draw a whole new frame, for its
/// own next one may draw no more than what changed (draws3: a whole state read
/// with the white still there). What is shown is read each pass whatever the
/// state asks, and [`step`] starts no reading until the two agree.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
#[must_use]
pub(super) fn white(mem: &mut impl rp_vram_map::LocalMem, front: usize, idle: bool) -> bool {
    const PICTURE: usize = 480 * 640 * 2;
    const ALL: [u32; 240] = [u32::MAX; 240];
    if !ON || !RUN.with(|r| r.on()) && !WHITENED.with(|w| *w) {
        return false;
    }
    let mut is = (0..PICTURE)
        .step_by(PICTURE / 64)
        .all(|at| mem.load(front + at) == Some(u32::MAX));
    let want = RUN.with(|r| r.state().is_some_and(|s| s.white));
    if want && !is && idle {
        for at in (front..front + PICTURE).step_by(ALL.len() * 4) {
            mem.store(at, &ALL);
        }
        mem.sync();
        (is, _) = (true, WHITENED.with(|w| *w = true));
    }
    WHITE.with(|w| *w = is);
    !want && WHITENED.with(|w| core::mem::take(w))
}

/// The sound's five lines, and the Wi-Fi chip's reset, read low.
static LINES_LOW: rt::Global<(bool, bool)> = rt::Global::new((false, false));

/// The time the memory on the 2700G's chip slept, ms ([`slept_on_die`]).
static ON_DIE_MS: rt::Global<u32> = rt::Global::new(0);

/// How far down the screen is to be now.
fn screen_wanted() -> Screen {
    RUN.with(|r| r.state().map_or(Screen::Up, |s| s.screen))
}

/// Whether this run has the panel's supplies off now; none in every other
/// build ([`darkpanel`]'s own reason holds there).
pub(super) fn panel_off() -> Option<bool> {
    ON.then(|| screen_wanted() != Screen::Up)
}

/// Whether the memory on the 2700G's chip may sleep with the loop.
pub(super) fn chip_off() -> bool {
    ON && screen_wanted() == Screen::ChipOff && darkpanel::dark()
}

/// It slept so long.
pub(super) fn slept_on_die(ticks: u32) {
    if ON {
        ON_DIE_MS.with(|c| *c = c.wrapping_add(ticks / TICKS_MS));
    }
}

/// Whether the PC is on the cable: its frame number moved within 200 ms.
fn cable(udc: Option<u32>, now_ms: u64) -> bool {
    static SEEN: rt::Global<(u32, u64)> = rt::Global::new((u32::MAX, 0));
    if PLAYED {
        return now_ms < CABLE_GONE_MS;
    }
    if DRY {
        return false;
    }
    let Some(n) = udc else { return false };
    SEEN.with(|s| {
        if s.0 != n {
            *s = (n, now_ms);
        }
        now_ms.saturating_sub(s.1) < 200
    })
}

/// Whether a PC is on the cable: `here`, or as played.
pub(super) fn pc(here: bool, now_ms: u64) -> bool {
    if PLAYED { now_ms < CABLE_GONE_MS } else { here }
}

/// The frame number's place, for the loop to read.
pub(super) const FRAME: usize = UDCFNR;

/// Begins the run: the dock's power is to go within three minutes.
/// `allowed`: the clock and voltage pairs the owner has said yes to by name;
/// without them nothing in this build lowers the voltage at any time. Whoever
/// calls writes nothing to the card, opens no sound and turns no radio on
/// until [`over`].
pub(super) fn start(allowed: Allowed, now_ms: u64) {
    if ON {
        let _ = rp_logln!(
            RunLog,
            "draw: begun; allowed: 208 MHz at its voltage {}, 104 MHz at its {}, the panel off {}",
            allowed.at208,
            allowed.at104,
            allowed.panel
        );
        RUN.with(|r| r.start(now_ms, allowed));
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
    let power = if PLAYED {
        now_ms < POWER_GONE_MS
    } else {
        !DRY && !gpio.borrow_mut().read(POWER_IN)
    };
    // (on the X51v it begins as he lifts it out of the dock, however long
    // that takes; the first build had only the emulator's start and did
    // nothing, 2026-12-27)
    if now_ms >= if PLAYED { 5_000 } else { BOOT_MS } && (PLAYED || !power) {
        static BEGUN: rt::Global<bool> = rt::Global::new(false);
        if !BEGUN.with(|b| core::mem::replace(b, true)) {
            let all = Allowed {
                at208: true,
                at104: lowvolt::DEEP_BUILT,
                panel: true,
            };
            start(
                if PLAYED_WITHOUT || DRY {
                    Allowed::default()
                } else {
                    all
                },
                now_ms,
            );
        }
    }
    let cable = cable(frame, now_ms);
    let (pins, slow) = (
        lowvolt::code().0,
        rp_hal_pxa27x::clocks::read().point().core_khz() <= 104_000,
    );
    let as_asked = match RUN.with(|r| r.core()) {
        Core::Usual => true,
        Core::At208 => pins == 0b100,
        Core::At104 => pins == 0 && slow,
    };
    let picture = RUN.with(|r| r.state().is_none_or(|s| s.white == WHITE.with(|w| *w)));
    let radio = RUN.with(|r| r.state().is_none_or(|s| AIR.with(|a| *a) == Some(s.radio)));
    if RUN.with(|r| r.hold(now_ms, as_asked && picture && radio)) {
        FIRST_AT.with(|f| *f = now_ms + SETTLE_MS);
    }
    let was_on = RUN.with(|r| r.on());
    // (one state's end and the next one's start in the same pass: the light
    // never comes on between them)
    while let Some(said) = RUN.with(|r| r.step(now_ms, power, cable)) {
        if matches!(said, Said::Begin(_)) {
            FIRST_AT.with(|f| *f = now_ms + SETTLE_MS);
        }
        say(said);
    }
    let (on, state) = RUN.with(|r| (r.on(), r.state()));
    let off = state.is_some_and(|s| s.usb_off);
    clocks(state);
    if rp_today::draws::RADIOS {
        radios(state);
    }
    if rp_today::draws::SKY {
        static MOVES: rt::Global<bool> = rt::Global::new(false);
        let moves = state.is_some_and(|s| s.sky != Sky::Stands);
        if MOVES.with(|m| core::mem::replace(m, moves)) != moves {
            shell.preview_sky(moves);
        }
    }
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
        USB_IS_OFF.with(|u| *u = c.shadow(USB_REG) & USB_POWER == 0);
        lines(state, gpio, c);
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
    match said {
        Said::Begin(k) => {
            let _ = rp_logln!(
                RunLog,
                "draw: state {}: {}; the board's USB power {} as found; the radios {:02b}",
                k + 1,
                STATES[k].name,
                if USB_IS_OFF.with(|u| *u) { "off" } else { "on" },
                RADIOS.load(core::sync::atomic::Ordering::Relaxed)
            );
        }
        Said::Done(k, f) => {
            // (read before the first line: a line is a card write, and that
            // raises the voltage)
            let mut regs = [0; rp_hal_pxa27x::diag::COUNT];
            rp_hal_pxa27x::diag::snapshot(&mut regs);
            let _ = rp_logln!(
                RunLog,
                "draw: state {} {}: {} mA ({} to {}, {} readings); the pins at 100 in {}, 104 MHz at 000 in {}, 208 MHz or less in {}, the USB power off in {}, the sound's lines low in {}, the Wi-Fi reset low in {}, the picture white in {}, the extras {} (PLL lock {} us at most, PLLSTAT {} while off), the 2700G asleep {} ms, the panel off in {}, the memory on the chip asleep {} ms, less light in {}: {} of 256 less, the radios as asked in {}, low between the sky's steps {} ms",
                k + 1,
                if as_asked(&STATES[k], &f) {
                    "read"
                } else {
                    "BAD, not as asked"
                },
                f.mean(),
                f.low,
                f.high,
                f.n,
                f.volts,
                f.deep,
                f.slow,
                f.usb,
                f.sound,
                f.wifi,
                f.white,
                f.extra.0,
                NAPPED.with(|n| n.1),
                PLL_STAT.with(|s| *s),
                f.chip.1.wrapping_sub(f.chip.0),
                f.panel,
                f.on_die.1.wrapping_sub(f.on_die.0),
                f.given.0,
                f.given.1,
                f.radio,
                f.between.1.wrapping_sub(f.between.0)
            );
            // what Windows Mobile's own list is held against (docs/hw/battery.md)
            let mut at = regs.iter();
            for (group, names) in rp_hal_pxa27x::diag::GROUPS {
                let _ = rp_log!(RunLog, "draw: regs {}, {group}:", k + 1);
                for (reg, v) in names.iter().zip(&mut at) {
                    let _ = rp_log!(RunLog, " {} {v:08x}", reg.name);
                }
                let _ = rp_logln!(RunLog, "");
            }
            power::owe_split();
            // (all of it on the card before the panel is ever touched)
            rp_hal_x51v::cardsink::flush();
        }
        Said::Passed(k) => {
            let _ = rp_logln!(
                RunLog,
                "draw: state {} passed by: its clock and voltage were not allowed",
                k + 1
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

/// Whether the state wants the light to follow the picture ([`lift`]).
pub(super) fn follows() -> bool {
    ON && RUN.with(|r| r.state().is_some_and(|s| s.follows))
}

/// Whether the voltage may go down: `may`, the standby clock's, in every
/// other build; in this one only in the states that ask for it as well, and
/// never where [`start`] was not told it may.
pub(super) fn volts(may: bool) -> bool {
    if !ON {
        return may;
    }
    may && RUN.with(|r| r.core()) != Core::Usual
}

/// Whether the home screen up and lit is to rest at the low clock and
/// voltage too: this run's lit state, nowhere else.
pub(super) fn lit_low() -> bool {
    ON && RUN.with(|r| r.core() != Core::Usual && r.state().is_some_and(|s| s.light != Light::Off))
}

/// Whether 104 MHz is this state's; in every other build `usual`.
pub(super) fn deep(usual: bool) -> bool {
    if ON {
        RUN.with(|r| r.core()) == Core::At104
    } else {
        usual
    }
}

/// Whether the voltage is to go down between two steps of the sky: this run's
/// one state, nowhere else, and never where [`start`] was not told it may.
pub(super) fn between() -> bool {
    ON && rp_today::draws::SKY
        && RUN.with(|r| r.at208() && r.state().is_some_and(|s| s.sky == Sky::LowBetween))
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

/// The state's first reading asked of `gauge` in time, once a state.
pub(super) fn first(gauge: &mut crate::osbatt::Gauge) {
    if ON {
        let at = FIRST_AT.with(core::mem::take);
        if at != 0 {
            gauge.next_at(at);
        }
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
        usb_off: USB_OFF.with(|u| *u)
            || USB_IS_OFF.with(|u| *u) && RUN.with(|r| r.state().is_some_and(|s| s.usb_off)),
        sound_low: LINES_LOW.with(|l| l.0),
        wifi_low: LINES_LOW.with(|l| l.1),
        white: WHITE.with(|w| *w),
        extra: NAPPED.with(|n| n.0)
            | if unused::CLOCKS
                .iter()
                .all(|b| rt::clock_enables() & 1 << b == 0)
            {
                rp_today::draws::CLOCKS
            } else {
                0
            },
        panel_off: darkpanel::dark(),
        on_die_ms: ON_DIE_MS.with(|c| *c),
        between_ms: lowvolts::between_ms(),
        given: lift::given(),
        followed: lift::followed(),
        radio: AIR.with(|a| *a),
    };
    RUN.with(|run| {
        if run.state().is_none() {
            return false;
        }
        run.reading(now_ms, r.mv, r.ma, doing);
        gauge.next_at(now_ms + EVERY_MS);
        // (the shell has to know it is off the dock: one reading of its own,
        // after which it asks for the next a minute on; the first run's
        // state 1 had that one alone)
        if !known {
            FIRST_AT.with(|f| *f = now_ms + EVERY_MS);
        }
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
