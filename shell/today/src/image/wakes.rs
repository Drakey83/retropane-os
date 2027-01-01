//! What wakes the OS's loop, counted (R659): who asked, a line at every
//! battery reading ([`said`], in every build); and, a build's own choice
//! (`RP_TODAY_WAKE_LOG`), each sleep, a line every 10 s. Rule 0: the usual counter says
//! how often the processor woke; this one says how much sleep was asked for
//! and how often it was cut short, so a timer nobody needed shows by itself.

#[allow(clippy::wildcard_imports)]
use super::*;

pub(super) const ON: bool = option_env!("RP_TODAY_WAKE_LOG").is_some();
/// (a line is a card write, which keeps the voltage up for 2 s: seldom enough
/// where the rest itself is measured)
const EVERY: u32 = if LIT { 30_000 } else { 10_000 } * TICKS_MS;
/// The emulator's check (`RP_TODAY_WAKE_LOG=2`, `cargo xtask emu-wakes`):
/// its X51v is always docked and has no battery, so both are played: off the
/// dock and half full from [`OFF_DOCK_MS`] on (the standby clock comes by
/// itself), empty from [`EMPTY_MS`] (its light off).
const PLAYED: bool = ON
    && matches!(option_env!("RP_TODAY_WAKE_LOG"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'2');
// (three 10 s lines before the clock face at 60 s, so one at least is the
// screen's alone: at 40 s a line begun late left the check waiting for ever)
const OFF_DOCK_MS: u64 = 28_000;
const EMPTY_MS: u64 = 270_000;

/// `cargo xtask emu-clock`'s build (`RP_TODAY_WAKE_LOG=3`): off the dock
/// and half full from the start, the cable's link kept (a station plays over
/// it, as over Wi-Fi off the dock).
const CLOCK: bool = ON
    && matches!(option_env!("RP_TODAY_WAKE_LOG"), Some(v) if v.len() == 1 && matches!(v.as_bytes()[0], b'3'..=b'5'));
/// `cargo xtask emu-dark`'s (`RP_TODAY_WAKE_LOG=4`): the same with no PC on
/// the cable, which the emulator always has: with one the voltage rightly
/// stays up, and 41 darks passed without it once going down (2026-12-28).
pub(super) const NO_PC: bool = ON
    && matches!(option_env!("RP_TODAY_WAKE_LOG"), Some(v) if v.len() == 1 && matches!(v.as_bytes()[0], b'4' | b'5'));
/// `cargo xtask emu-still`'s pages (`RP_TODAY_WAKE_LOG=5`): that, and the
/// standby clock never over them, so what rests low is the lit screen.
const LIT: bool = ON
    && matches!(option_env!("RP_TODAY_WAKE_LOG"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'5');

/// Whether the check has taken its played dock away ([`PLAYED`] only: no
/// other build ever loses its link here).
pub(super) fn dock_gone(now_ms: u64) -> bool {
    PLAYED && now_ms >= OFF_DOCK_MS
}

/// What the 10 s lines call the time now.
pub(super) fn state(shell: &Shell, now_ms: u64) -> &'static str {
    if PLAYED && !dock_gone(now_ms) {
        "docked"
    } else if !shell.on_standby() {
        "the screen on"
    } else if shell.backlight_level() == 0 {
        // (what the light is asked for: the emulator's own is not there)
        "standby, the light off"
    } else {
        "standby"
    }
}

/// [`PLAYED`]'s battery at `now_ms`.
pub(super) fn play(shell: &mut Shell, now_ms: u64) {
    if CLOCK {
        shell.set_battery(rp_shell::Battery {
            mv: 3_800,
            level: 50,
            docked: false,
        });
        if LIT {
            shell.allow_standby(false);
        }
        return;
    }
    if dock_gone(now_ms) {
        shell.set_battery(rp_shell::Battery {
            mv: 3_800,
            level: if now_ms < EMPTY_MS { 50 } else { 0 },
            docked: false,
        });
    }
}

/// The loop is asleep until its own seldom look ([`naps::look_ms`]): nothing
/// plays, runs or is asked.
static CALM: rt::Global<bool> = rt::Global::new(false);

/// Whether the OS is as good as asleep: the other threads then wait to be
/// woken, with no timer of their own. The sound's and the storage worker's
/// looks every 200 ms cut ten of the loop's sleeps short a second
/// (`emu-wakes`, 2026-12-27); only the loop can give either anything to do.
pub(crate) fn calm() -> bool {
    CALM.with(|c| *c)
}

/// Around each sleep of the loop's. The sound's thread is woken as a calm
/// sleep begins, to put its timer away, and as it ends, back to its own looks
/// before the loop can start a song or a chime; the storage worker is woken
/// by every sleep.
pub(super) fn be_calm(now: bool) {
    if CALM.with(|c| core::mem::replace(c, now)) != now {
        player::sound::wake();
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
pub(super) fn said(now_ms: u64) {
    static LAST: rt::Global<([u32; naps::N], u64)> = rt::Global::new(([0; naps::N], 0));
    let now = ASKED.with(|a| *a);
    let (was, at) = LAST.with(|l| core::mem::replace(l, (now, now_ms)));
    let ms = now_ms.saturating_sub(at).max(1);
    let all: u32 = now.iter().zip(&was).map(|(a, b)| a.wrapping_sub(*b)).sum();
    let [a, b, c] = naps::most(&now, &was);
    if let Some(all) = rp_today::coverart::tally() {
        let _ = write!(RunLog, "pictures kept: ");
        for (side, there, not) in all {
            let _ = write!(RunLog, "{side} px {there} there, {not} not; ");
        }
        let _ = writeln!(RunLog, "since the start");
    }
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

struct Seen {
    since: u32,
    loops: u32,
    early: u32,
    /// Ticks of sleep asked for, and had.
    asked: u64,
    had: u64,
    pen: u32,
    slept: (u32, u32),
    irqs: u32,
    samples: u32,
    by: [u32; naps::N],
}

static SEEN: rt::Global<Seen> = rt::Global::new(Seen {
    since: 0,
    loops: 0,
    early: 0,
    asked: 0,
    had: 0,
    pen: 0,
    slept: (0, 0),
    irqs: 0,
    samples: 0,
    by: [0; naps::N],
});

/// The last sleep: from, asked to wake at, and awake at.
static LAST: rt::Global<[u32; 3]> = rt::Global::new([0; 3]);

/// A button's press as the loop has it, first seen at `at`: whether its
/// interrupt had come (`irq`: it, not a look, ended the sleep) and how long
/// after waking it was read. The OS's own clock: timed from outside, the
/// check's own delay (~47 ms) hid ours.
pub(super) fn button(at: u32, irq: bool) {
    let [from, until, woke] = LAST.with(|l| *l);
    let _ = rp_logln!(
        RunLog,
        "wakes: a button seen by {}, {} us after waking, {} us of the sleep left, slept {} us",
        if irq { "its interrupt" } else { "a look" },
        // (the pen's thread may see it before the loop notes its waking)
        (at.wrapping_sub(woke) as i32).max(0) / 13 * 4,
        (until.wrapping_sub(woke) as i32).max(0) / 13 * 4,
        woke.wrapping_sub(from) / 13 * 4
    );
}

/// The loop slept from `from`, asked to wake at `until`, on this `screen`.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn slept(from: u32, until: u32, screen: &str) {
    let now = rt::ticks();
    LAST.with(|l| *l = [from, until, now]);
    let samples = pen::counts()[0];
    let by = ASKED.with(|a| *a);
    let (pen, irqs, sleeps) = (pen::wakes(), rp_kernel_os::shell_counts()[0], rt::slept());
    let line = SEEN.with(|s| {
        if s.since == 0 {
            s.since = now;
            (s.pen, s.irqs, s.slept, s.samples) = (pen, irqs, sleeps, samples);
            s.by = by;
        }
        s.loops += 1;
        s.asked += u64::from(until.wrapping_sub(from));
        s.had += u64::from(now.wrapping_sub(from));
        s.early += u32::from(until.wrapping_sub(now) as i32 > TICKS_MS as i32);
        let took = now.wrapping_sub(s.since);
        if took < EVERY {
            return None;
        }
        let was = core::mem::replace(
            s,
            Seen {
                since: now,
                loops: 0,
                early: 0,
                asked: 0,
                had: 0,
                pen,
                slept: sleeps,
                irqs,
                samples,
                by,
            },
        );
        Some((was, took))
    });
    if LIT && line.is_some() {
        // (the rest under way counted too, not in the next line)
        lowvolts::up(0);
        let (n, ms, [card, sound]) = lowvolts::lit_rests();
        let _ = rp_logln!(
            RunLog,
            "wakes: the lit screen rested at the low voltage {n} times, {ms} ms since the start; held up {card} passes by the card, {sound} by the sound"
        );
    }
    if LIT && line.is_some() {
        lowvolts::raisers();
    }
    if let Some((s, took)) = line {
        let ms = |t: u64| t / u64::from(TICKS_MS);
        let [x, y, z] = naps::most(&by, &s.by);
        let _ = rp_logln!(
            RunLog,
            "wakes: {screen}: in {} ms the loop woke {} times, {} before its time; asked {} ms of sleep, had {}; the pen's thread {}, interrupts {}; the processor slept {} times, {} ms; touch samples {}; asked by {} {}, {} {}, {} {}",
            ms(took.into()),
            s.loops,
            s.early,
            ms(s.asked),
            ms(s.had),
            pen.wrapping_sub(s.pen),
            irqs.wrapping_sub(s.irqs),
            sleeps.1.wrapping_sub(s.slept.1),
            ms(sleeps.0.wrapping_sub(s.slept.0).into()),
            samples.wrapping_sub(s.samples),
            naps::NAMES[x.0],
            x.1,
            naps::NAMES[y.0],
            y.1,
            naps::NAMES[z.0],
            z.1
        );
    }
}

/// The standby clock's comings and goings over what is open, said; and a
/// waking touch's time from its landing (the pen's own time for it, `input`)
/// to the picture whole on the screen (`shown`: nothing left to draw, no
/// flip waited for).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn clock(shell: &Shell, input: u32, shown: bool) {
    /// Whether the clock was up, and the touch whose picture is owed.
    static WAS: rt::Global<(bool, Option<u32>)> = rt::Global::new((false, None));
    let up = shell.on_standby();
    let now = super::player::music_ms();
    WAS.with(|(was, owed)| {
        if up != core::mem::replace(was, up) {
            let _ = rp_logln!(
                RunLog,
                "wakes: the clock {} over {:?} \"{}\"",
                if up { "came" } else { "went" },
                shell.screen(),
                shell.title()
            );
            *owed = (!up).then_some(input);
        }
        if shown && let Some(t) = owed.take() {
            let _ = rp_logln!(
                RunLog,
                "wakes: the clock's touch to the picture whole: {} ms",
                now.wrapping_sub(t)
            );
        }
    });
}
