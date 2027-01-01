//! The search for the panel's 8-color mode ([`rp_today::colors8`], R136,
//! ADR-0031), in a build made for it (`RP_EIGHT_COLORS`), a run the owner
//! starts and films. Every other build has nothing of it.
//!
//! What fails: a word may leave the picture dark or torn; the next turn takes
//! it on in 10 s, and the panel goes off and on by Dell's order at the end.
//! No word can be read back, and register 0's start is not known: only the
//! power gone for sure puts it back. GPIO106, tried here before, stops the
//! X51v when low (docs/reports/runs/2026-12-30-pin106.md): never again.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_today::colors8::{
    Mean, Now, SETTLE_MS, TURN_MS, TURNS, WORDS, at, dot, number, word as word_of,
};

pub(super) const ON: bool = option_env!("RP_EIGHT_COLORS").is_some();
/// The start-up's own work is over by then.
/// (75 s: Today's sky moves for its first minute, 180 mA on 2026-12-30.)
const BOOT_MS: u64 = 75_000;

/// The panel's supplies were all off at the last pass.
static DARK: rt::Global<bool> = rt::Global::new(false);
/// The last state acted on.
static AT: rt::Global<Option<Now>> = rt::Global::new(None);

/// Docked, the meter doesn't read what the device draws: the run waits for the
/// dock's power to be out, but no longer than this.
const LATEST_MS: u64 = 300_000;
/// When it began.
static FROM: rt::Global<Option<u64>> = rt::Global::new(None);
/// The meter over each turn, by itself.
static MEAN: rt::Global<[Mean; TURNS]> = rt::Global::new([Mean::NONE; TURNS]);

fn now(now_ms: u64) -> Option<Now> {
    if !ON {
        return None;
    }
    FROM.with(|f| *f).map(|from| at(now_ms - from))
}

/// Begins once the start is over and the dock's power is out (`battery`).
pub(super) fn begin(battery: bool, now_ms: u64) {
    if ON && now_ms >= BOOT_MS && (battery || now_ms >= LATEST_MS) {
        FROM.with(|f| {
            if f.is_none() {
                *f = Some(now_ms);
            }
        });
    }
}

/// A reading of the battery, the next one asked for in 2 s. `true`: the run
/// keeps it, with no line on the card (`known`: the shell knows it is off the
/// dock).
pub(super) fn took(
    r: &crate::osbatt::Reading,
    gauge: &mut crate::osbatt::Gauge,
    known: bool,
    now_ms: u64,
) -> bool {
    if !ON {
        return false;
    }
    gauge.next_at(now_ms + 2_000);
    let Some(from) = FROM.with(|f| *f) else {
        return false;
    };
    let t = now_ms - from;
    if known
        && t % TURN_MS >= SETTLE_MS
        && let Now::Turn(k) = at(t)
    {
        MEAN.with(|m| m[k].add(r.ma));
    }
    known
}

/// After any reading: the next one soon, whatever its own schedule said (it
/// put the first run's back to once a minute: one part of four was read).
pub(super) fn soon(gauge: &mut crate::osbatt::Gauge, now_ms: u64) {
    if ON {
        gauge.next_at(now_ms + 2_000);
    }
}

/// Whether the panel's supplies are to be off; `None`: not this run's to say.
pub(super) fn panel_off() -> Option<bool> {
    ON.then(|| AT.with(|a| matches!(a, Some(Now::Off))))
}

/// The light's counts: `want`, a full one while the run is on, none with the
/// panel to go off.
pub(super) fn light(want: u32) -> u32 {
    match ON.then(|| AT.with(|a| *a)).flatten() {
        Some(Now::Off) => 0,
        Some(Now::Turn(_)) => rp_drv_pxa_pwm::COUNTS / 8,
        _ => want,
    }
}

/// The run's step, once a pass, before the light's. `true` once when it is
/// over: the shell draws a whole new frame.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn step(
    mem: &mut impl rp_vram_map::LocalMem,
    front: usize,
    idle: bool,
    gpio: &rp_audio_x51v::SharedGpio,
    mut cpld: Option<&mut rp_audio_x51v::BoardCpld>,
    now_ms: u64,
) -> bool {
    let Some(n) = now(now_ms) else { return false };
    let dark = darkpanel::dark();
    if DARK.with(|d| core::mem::replace(d, dark)) != dark {
        let _ = rp_logln!(RunLog, "colors: panel {}", if dark { "off" } else { "on" });
    }
    if let Now::Turn(k) = n
        && idle
    {
        paint(mem, front, number(k));
    }
    if AT.with(|a| *a == Some(n)) {
        return false;
    }
    let mut say = |(reg, v)| {
        let sent = cpld
            .as_deref_mut()
            .is_some_and(|c| darkpanel::try_word(gpio, c, reg, v));
        let _ = rp_logln!(
            RunLog,
            "colors: word {reg}:{v:02x} {}",
            if sent { "sent" } else { "BAD not sent" }
        );
    };
    match n {
        Now::Turn(k) => {
            let _ = rp_logln!(RunLog, "colors: step {} of {TURNS}", k + 1);
            say(WORDS[word_of(k)]);
        }
        Now::Off => {
            for (k, m) in MEAN.with(|m| *m).iter().enumerate() {
                let (reg, v) = WORDS[word_of(k)];
                let _ = rp_logln!(
                    RunLog,
                    "eight: turn {k} page {} word {reg}:{v:02x}: {} mA ({} readings)",
                    number(k),
                    m.ma(),
                    m.n
                );
            }
        }
        Now::Over => {
            let _ = rp_logln!(RunLog, "colors: over");
        }
    }
    AT.with(|a| *a = Some(n));
    n == Now::Over
}

/// The number last painted: a new step's picture always is. Asked of the
/// screen's dots alone, eleven steps kept an older number (the emulator's
/// check, 2026-12-28).
static PAINTED: rt::Global<usize> = rt::Global::new(usize::MAX);

/// The picture, if it is not there (the shell may have drawn over it).
fn paint(mem: &mut impl rp_vram_map::LocalMem, front: usize, number: usize) {
    let word = |i: usize| {
        let (x, y) = (i * 2 % 480, i * 2 / 480);
        u32::from(dot(number, x, y)) | u32::from(dot(number, x + 1, y)) << 16
    };
    const ALL_DOTS: usize = 480 * 640 / 2;
    // (91 words on in each next row looked at: all over the screen)
    if PAINTED.with(|p| core::mem::replace(p, number)) == number
        && (0..ALL_DOTS)
            .step_by(331)
            .all(|i| mem.load(front + i * 4) == Some(word(i)))
    {
        return;
    }
    let mut row = [0; 240];
    for y in 0..640 {
        for (k, w) in row.iter_mut().enumerate() {
            *w = word(y * 240 + k);
        }
        mem.store(front + y * 960, &row);
    }
    mem.sync();
}
