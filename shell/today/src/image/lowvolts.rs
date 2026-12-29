//! Dell's voltage for 208 MHz while the standby clock is up (ADR-0031's
//! amendment of 2026-12-25; approval that day; R659): when it goes down
//! and comes back. How is `rp_hal_x51v::lowvolt`'s, which also raises it
//! by itself for a faster clock, the card and the sound.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_hal_pxa27x::clocks;
use rp_hal_x51v::lowvolt;

/// Built in only when asked for, until the run attended, and only with the
/// crash path that raises it ([`CLOCK_TOP`]'s).
pub(super) const ON: bool = option_env!("RP_LOW_VOLTS").is_some() && CLOCK_TOP;
/// The test run's build (`RP_LOW_VOLTS=2`): [`WAYS`] ways down and up at
/// the first standby, each timed and the RAM summed after it.
const CHECK: bool =
    ON && matches!(option_env!("RP_LOW_VOLTS"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'2');
const WAYS: u32 = 1_000;
/// The emulator's check (`cargo xtask emu-volts`): its X51v has no battery,
/// so the face is played from [`TEST_FROM_MS`] on, and the run limit's
/// seconds name what goes wrong while the voltage is low.
const TEST: bool = ON && option_env!("RP_LOW_VOLTS_TEST").is_some();
const TEST_FROM_MS: u64 = 20_000;
/// How long the played face stays up.
const TEST_FOR_MS: u64 = 20_000;
/// [`TEST`]'s run 26: the storage worker holds the card open as the face
/// comes up ([`holds_card`]).
const HELD: u32 = 26;
const HELD_FOR_MS: u64 = 10_000;
/// [`TEST`]'s run 27: the sound's DMA channel left running with no thread
/// near it, as a ring that plays on.
const RING: u32 = 27;

struct Rest {
    /// Said for this face (the line is a card write: said first, so it is
    /// over before the voltage goes down).
    said: bool,
    /// Its ways down.
    downs: u32,
    from: u64,
    raises: u32,
    /// The passes that found it held up, by the card and by the sound: a
    /// thing touched now and then would keep it up for good.
    held: [u32; 2],
    checked: bool,
    /// Refused once: the voltage stays up for the whole run.
    given_up: bool,
}

static REST: rt::Global<Rest> = rt::Global::new(Rest {
    said: false,
    downs: 0,
    from: 0,
    raises: 0,
    held: [0; 2],
    checked: false,
    given_up: false,
});

/// [`TEST`]'s run 25: the real standby clock on a played battery (half full
/// from 5 s on, docked from 200 s to 205 s), for a wake by a button, the
/// dock and an alarm (its appointment on the check's card, at 240 s).
const WAKES: u32 = 25;

/// [`WAKES`]'s battery at `now_ms`.
pub(super) fn play(shell: &mut Shell, now_ms: u64) {
    if TEST && now_ms >= 5_000 && limit() == WAKES {
        shell.set_battery(rp_shell::Battery {
            mv: 3_800,
            level: 50,
            docked: (200_000..205_000).contains(&now_ms),
        });
    }
}

/// [`TEST`]: a chime has just started: the pins as it sounds.
pub(super) fn rings() {
    if TEST {
        let _ = rp_logln!(
            RunLog,
            "volts: a chime sounds, the pins {:03b}, the core's PLL at {} MHz",
            lowvolt::code().0,
            clocks::read().point().turbo_khz() / 1000
        );
    }
}

/// How far down: Dell's 104 MHz only in a build that has it, and as the
/// user does only with both radios off.
fn level() -> lowvolt::Level {
    if lowvolt::DEEP_BUILT && power::RADIOS.load(core::sync::atomic::Ordering::Relaxed) == 0 {
        lowvolt::Level::Deep
    } else {
        lowvolt::Level::Low
    }
}

/// How long the played face stays up: run 26's holds the card for part of it.
fn for_ms() -> u64 {
    TEST_FOR_MS
        + if matches!(limit(), HELD | RING) {
            3 * HELD_FOR_MS
        } else {
            0
        }
}

/// [`HELD`], in the storage worker: the card's host opened by a touch and
/// kept while the thread waits, as a long transfer would be: how long to
/// wait so, once.
pub(crate) fn holds_card() -> Option<u32> {
    static DONE: rt::Global<bool> = rt::Global::new(false);
    if !TEST || limit() != HELD || rt::ticks() / TICKS_MS < TEST_FROM_MS as u32 {
        return None;
    }
    if DONE.with(|d| core::mem::replace(d, true)) {
        return None;
    }
    // (the SD controller's status: its read changes nothing)
    rp_hal_pxa27x::hosts::touch(0x4110_0004);
    HOLDING.with(|h| *h = true);
    Some(HELD_FOR_MS as u32 * TICKS_MS)
}

/// The worker holds the card now ([`holds_card`]).
static HOLDING: rt::Global<bool> = rt::Global::new(false);

/// The worker's hold over, its host closed.
pub(crate) fn card_let_go() {
    HOLDING.with(|h| *h = false);
}

/// [`HELD`]'s looks, each pass: whether the voltage was ever low while the
/// worker held the card; said once it let go. The loop's own opening is
/// asked too: it must be refused in the pass that made it.
fn held_look() {
    static SEEN: rt::Global<(u32, u32, bool)> = rt::Global::new((0, 0, false));
    if HOLDING.with(|h| *h) {
        let low = lowvolt::is_low();
        SEEN.with(|s| {
            s.0 += 1;
            s.1 += u32::from(low);
        });
        return;
    }
    if SEEN.with(|s| s.0 == 0 || core::mem::replace(&mut s.2, true)) {
        return;
    }
    let (looks, low, _) = SEEN.with(|s| *s);
    let _ = rp_logln!(
        RunLog,
        "volts: test: another thread held the card open: low in {low} of {looks} looks"
    );
    rp_hal_pxa27x::hosts::touch(0x4110_0004);
    let own = lowvolt::down(level());
    let _ = rp_logln!(
        RunLog,
        "volts: test: down asked with the loop's own card open: {own:?}"
    );
}

/// [`RING`]'s looks, each pass: whether the voltage was ever low while the
/// channel ran; said once it stopped.
fn ring_look(now_ms: u64) {
    static SEEN: rt::Global<(u32, u32, bool)> = rt::Global::new((0, 0, false));
    let on = now_ms < TEST_FROM_MS + HELD_FOR_MS;
    let (looks, low, over) = SEEN.with(|s| *s);
    if over {
        return;
    }
    if !on {
        SEEN.with(|s| s.2 = true);
        rp_hal_pxa27x::dma::hold_audio_for_test(false);
        let _ = rp_logln!(
            RunLog,
            "volts: test: the sound's channel ran by itself: low in {low} of {looks} looks"
        );
        return;
    }
    if looks == 0 {
        rp_hal_pxa27x::dma::hold_audio_for_test(true);
    }
    let low = lowvolt::is_low();
    SEEN.with(|s| {
        s.0 += 1;
        s.1 += u32::from(low);
    });
}

/// The run limit's seconds, [`TEST`]'s choice of run.
fn limit() -> u32 {
    rt::run_limit_ms().unwrap_or(0) / 1000
}

/// [`TEST`]: the writes of the pins and the clock since the last call, in
/// their order, each clock with the pins as they read just before it.
fn orders() {
    if !TEST {
        return;
    }
    let (mut first, mut sep) = (None, "volts: order: ");
    clocks::orders_taken(|[at, khz, pins]| {
        let us = at.wrapping_sub(*first.get_or_insert(at)) / 13 * 4;
        let _ = if khz == 0 {
            rp_log!(RunLog, "{sep}+{us} us pins {pins:03b}")
        } else {
            rp_log!(RunLog, "{sep}+{us} us clock {} pins {pins:03b}", khz / 1000)
        };
        sep = ", ";
    });
    if first.is_some() {
        let _ = rp_logln!(RunLog, "");
    }
}

/// Once a pass, before the light and the frame: the voltage down if it `may`
/// be, else up. Nothing is logged between the two ways: a line is a card
/// write, and that raises it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn step(may: bool, now_ms: u64) {
    if !ON {
        return;
    }
    let played =
        TEST && limit() != WAKES && (TEST_FROM_MS..TEST_FROM_MS + for_ms()).contains(&now_ms);
    let may = may || played;
    if played && lowvolt::is_low() {
        test_fault();
    }
    if !may {
        up(now_ms);
        return;
    }
    if TEST && limit() == HELD {
        held_look();
    }
    if TEST && limit() == RING {
        ring_look(now_ms);
    }
    let level = level();
    if REST.with(|r| r.given_up) || lowvolt::at() == Some(level) {
        return;
    }
    if !REST.with(|r| core::mem::replace(&mut r.said, true)) {
        REST.with(|r| (r.from, r.raises) = (now_ms, lowvolt::raises()));
        let _ = lowvolt::low_ms();
        let _ = rp_logln!(
            RunLog,
            "volts: down to Dell's for {} MHz with the standby clock, once the card and the sound are quiet, from {now_ms} ms",
            level.khz() / 1000
        );
        return;
    }
    // The loop's unit of work over: what it opened closed. Nothing else closes
    // the loop's hosts (emu-volts, 2026-12-26: one read of the card held the
    // voltage up for the whole of a standby); the close counts as a use, so
    // what it began has its 2 s all the same.
    rp_hal_pxa27x::hosts::close();
    // (refused while the card or the sound is open for any thread, or was
    // within its 2 s: asked again each pass, a few loads)
    match lowvolt::down(level) {
        Ok(()) => {
            if CHECK && !REST.with(|r| core::mem::replace(&mut r.checked, true)) {
                lowvolt::up();
                ways();
                let _ = lowvolt::low_ms();
                clocks::orders_taken(|_| {});
                return;
            }
            REST.with(|r| r.downs += 1);
        }
        Err(lowvolt::Refused::Busy { card, sound }) => REST.with(|r| {
            r.held[0] += u32::from(card);
            r.held[1] += u32::from(sound);
        }),
        Err(why) => {
            REST.with(|r| r.given_up = true);
            let _ = rp_logln!(RunLog, "volts: BAD left as they were: {why:?}");
        }
    }
}

/// Up, if down: before anything that needs the full clock.
pub(super) fn up(now_ms: u64) {
    if !ON {
        return;
    }
    lowvolt::up();
    let (said, downs, from, raises, [card, sound]) = REST.with(|r| {
        (
            core::mem::take(&mut r.said),
            core::mem::take(&mut r.downs),
            r.from,
            r.raises,
            core::mem::take(&mut r.held),
        )
    });
    if said && downs == 0 {
        let (mine, [c, s]) = rp_hal_pxa27x::hosts::holders();
        let _ = rp_logln!(
            RunLog,
            "volts: never down in {} s of standby: held up {card} passes by the card, {sound} by the sound; open now: {mine:#x} the loop's, threads {c:#x} the card, {s:#x} the sound",
            now_ms.wrapping_sub(from) / 1000
        );
    }
    let late = rp_hal_pxa27x::hosts::late();
    if late > 0 {
        let _ = rp_logln!(
            RunLog,
            "volts: BAD {late} switches to a thread with the card or the sound open while low"
        );
    }
    if downs > 0 {
        let _ = rp_logln!(
            RunLog,
            "volts: up at {now_ms} ms, after {} s of standby: down {downs} times, low for {} ms in all, raised {} times by the card or the sound; held up {card} passes by the card, {sound} by the sound; the core's PLL at {} MHz",
            now_ms.wrapping_sub(from) / 1000,
            lowvolt::low_ms(),
            lowvolt::raises().wrapping_sub(raises),
            clocks::read().point().turbo_khz() / 1000
        );
        orders();
    }
}

/// On a crash or a stopped run: up before anything else.
pub(super) fn rescue() {
    if ON && lowvolt::is_low() {
        lowvolt::up();
        let _ = rp_logln!(
            RunLog,
            "volts: raised by the way out, the pins {:03b}, the core's PLL at {} MHz",
            lowvolt::code().0,
            clocks::read().point().turbo_khz() / 1000
        );
        orders();
    }
}

/// [`TEST`]'s faults, by the run limit's seconds.
#[inline(never)]
fn test_fault() {
    static DONE: rt::Global<bool> = rt::Global::new(false);
    match limit() {
        21 if !DONE.with(|d| core::mem::replace(d, true)) => {
            let low = lowvolt::code().0;
            let ok = clocks::change(clocks::POINTS[3].1);
            let _ = rp_logln!(
                RunLog,
                "volts: test: the pins {low:03b}, 312 MHz asked for ({ok}): the pins {:03b}, the PLL at {} MHz",
                lowvolt::code().0,
                clocks::read().point().turbo_khz() / 1000
            );
        }
        22 => crash(format_args!("volts: test: a crash while low")),
        23 => loop {
            core::hint::spin_loop();
        },
        24 => {
            lowvolt::test_dead_pins();
            clocks::change(clocks::POINTS[3].1);
            crash(format_args!("volts: test: came back from dead pins"))
        }
        _ => {}
    }
}

/// [`CHECK`]'s ways: the wallpaper's packed bytes summed after each, both
/// ways timed.
#[inline(never)]
fn ways() {
    let sum = || {
        rp_hal_pxa27x::cpu::clean_invalidate_all();
        WALLPAPER_PACKED
            .chunks_exact(4)
            .fold(0x811C_9DC5u32, |h, b| {
                (h ^ u32::from_le_bytes([b[0], b[1], b[2], b[3]])).wrapping_mul(0x0100_0193)
            })
    };
    let want = sum();
    let (mut down, mut up, mut bad, mut done) = (0, 0, 0u32, 0u32);
    for _ in 0..WAYS {
        let t0 = rt::ticks();
        let went = lowvolt::down(level());
        if matches!(went, Err(lowvolt::Refused::Busy { .. })) {
            // another thread took the card or the sound: too few ways, so
            // the line below says BAD
            break;
        }
        if let Err(why) = went {
            REST.with(|r| r.given_up = true);
            let _ = rp_logln!(RunLog, "volts: BAD refused on way {done}: {why:?}");
            break;
        }
        let t1 = rt::ticks();
        bad += u32::from(sum() != want);
        let t2 = rt::ticks();
        lowvolt::up();
        let t3 = rt::ticks();
        bad += u32::from(sum() != want);
        down = down.max(t1.wrapping_sub(t0));
        up = up.max(t3.wrapping_sub(t2));
        done += 1;
        rt::check_in();
    }
    let _ = rp_logln!(
        RunLog,
        "volts: {}{done} ways down and up, the RAM wrong {bad} times; the longest down {} us, up {} us",
        if bad == 0 && done == WAYS { "" } else { "BAD " },
        down / 13 * 4,
        up / 13 * 4
    );
}
