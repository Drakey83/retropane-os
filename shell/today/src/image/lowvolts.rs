//! Dell's voltage for 208 MHz while the standby clock is up (ADR-0031's
//! amendment of 2026-12-25; approval that day; R659): when it goes down
//! and comes back. How is `rp_hal_x51v::lowvolt`'s, which also raises it
//! by itself for a faster clock, the card and the sound.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_hal_pxa27x::clocks;
use rp_hal_x51v::{lowvolt, savings};

/// Asked for by its own switch, whatever the card says of the last start.
const FORCED: bool = option_env!("RP_LOW_VOLTS").is_some();
/// Built in only with the crash path that raises it ([`CLOCK_TOP`]'s).
pub(super) const ON: bool = savings::built(savings::VOLTS, FORCED) && CLOCK_TOP;
/// The test run's build (`RP_LOW_VOLTS=2`): [`WAYS`] ways down and up at
/// the first standby, each timed and the RAM summed after it.
const CHECK: bool =
    ON && matches!(option_env!("RP_LOW_VOLTS"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'2');
const WAYS: u32 = 1_000;
/// The log's lines gathered while the voltage is low (`RP_LOG_GATHER`, off):
/// one line a minute held it up 2 s each time (draws7, 2026-12-28).
const GATHER_FORCED: bool = option_env!("RP_LOG_GATHER").is_some();
const GATHER: bool = ON && savings::built(savings::LOG, GATHER_FORCED);
/// A lit screen left alone rests low too (`RP_LIT_LOW`, off): 30 mA on the
/// home screen by the measuring run (draws2, 264 to 234, 2026-12-28).
const LIT_FORCED: bool = option_env!("RP_LIT_LOW").is_some();
const LIT: bool = ON && savings::built(savings::LIT, LIT_FORCED);
/// The loop's last sleep was a still screen's, slept to its end ([`woke`]).
static STILL: rt::Global<bool> = rt::Global::new(false);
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
    /// This rest is a lit screen's ([`LIT`]): counted, not logged. Each line
    /// is a card write, and there is a rest after every touch.
    lit: bool,
    /// The lit rests since they were last said: how many, their ms.
    lit_sum: (u32, u32),
    /// The lit screen's passes held up by the card and by the sound.
    lit_held: [u32; 2],
}

static REST: rt::Global<Rest> = rt::Global::new(Rest {
    said: false,
    downs: 0,
    from: 0,
    raises: 0,
    held: [0; 2],
    checked: false,
    given_up: false,
    lit: false,
    lit_sum: (0, 0),
    lit_held: [0; 2],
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

/// Whether a PC is on the cable, `here`. [`WAKES`] plays it as out: the
/// emulator's sets the port up and its count then never moves, which is taken
/// for a PC that is there, so the voltage rightly stayed up.
pub(super) fn pc(here: bool) -> bool {
    here && !(TEST && limit() == WAKES) && !wakes::NO_PC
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

/// The loop's sleep over: `still`, a screen nobody touches with nothing to
/// answer (`naps::look_ms`), and `cut` short, by a finger, a button or a card.
/// Then the clock and voltage are up here, before the pass looks at what woke
/// it, so its frame is drawn at full speed. `face`: the standby clock is up,
/// which has its own way back.
///
/// Rule 0: Dell's comes down a step a quarter second and up only as his load
/// average sees the work. Ours comes up at the touch's own interrupt.
pub(super) fn woke(still: bool, cut: bool, face: bool, now_ms: u64) {
    if !LIT {
        return;
    }
    let rests = still && !cut;
    let did = STILL.with(|s| core::mem::replace(s, rests));
    if did && !rests && !face && !played(now_ms) {
        up(now_ms);
    }
}

/// The time low between two steps of the sky, ticks ([`between`]).
static BETWEEN: rt::Global<u64> = rt::Global::new(0);
/// A rest shorter than this (ms) isn't worth the way down and up.
const LEAST_MS: u32 = 10;

/// About to sleep `ms` to the sky's next step, a state of the measuring run
/// ([`draws::between`]): down for it. Whether it went, for [`stepped`].
pub(super) fn between(sky: bool, ms: u32) -> Option<u32> {
    if !rp_today::draws::SKY || !sky || ms < LEAST_MS || !draws::between() {
        return None;
    }
    rp_hal_pxa27x::hosts::close();
    let at = rt::ticks();
    match lowvolt::down(lowvolt::Level::Low) {
        Ok(()) => Some(at),
        Err(lowvolt::Refused::Busy { .. }) => None,
        Err(why) => {
            let _ = rp_logln!(RunLog, "volts: BAD between the sky's steps: {why:?}");
            None
        }
    }
}

/// Awake for the step: up again before anything is drawn.
pub(super) fn stepped(at: Option<u32>) {
    if let Some(at) = at {
        lowvolt::up();
        BETWEEN.with(|b| *b += u64::from(rt::ticks().wrapping_sub(at)));
        // (each way checked by its own code; a line for each would be a write)
        clocks::orders_taken(|_| {});
    }
}

/// The time low between the sky's steps so far, ms.
pub(super) fn between_ms() -> u32 {
    (BETWEEN.with(|b| *b) / u64::from(TICKS_MS)) as u32
}

/// Whether the lit screen may rest low now.
pub(super) fn lit() -> bool {
    LIT && savings::on(savings::LIT, LIT_FORCED) && STILL.with(|s| *s)
}

/// The lit screen's rests since the start, their ms, and its passes held up
/// by the card and by the sound (a check's build says them; a kit says the
/// first two when the clock comes).
pub(super) fn lit_rests() -> (u32, u32, [u32; 2]) {
    REST.with(|r| (r.lit_sum.0, r.lit_sum.1, r.lit_held))
}

/// How far down: Dell's 104 MHz only in a build that has it, and as the
/// user does only with both radios off.
fn level() -> lowvolt::Level {
    let quiet = power::RADIOS.load(core::sync::atomic::Ordering::Relaxed) == 0;
    let deep = option_env!("RP_LOW_VOLTS_104").is_some();
    if lowvolt::DEEP_BUILT && savings::on(savings::DEEP, deep) && draws::deep(quiet) {
        lowvolt::Level::Deep
    } else {
        lowvolt::Level::Low
    }
}

/// Whether [`TEST`] plays the face now. It counts as the real one: a rest
/// taken for a lit screen's says nothing in the log, and the check reads it
/// there (it failed so once the lit screen rested low too, 2026-12-28).
fn played(now_ms: u64) -> bool {
    TEST && limit() != WAKES && (TEST_FROM_MS..TEST_FROM_MS + for_ms()).contains(&now_ms)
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
///
/// Asked for by the face's own pass ([`HOLD`]), not by a clock of its own:
/// the timer has run since the loader began, so 20 s by it came seconds
/// before the face's 20 s and the hold could be over by then (2026-12-28).
pub(crate) fn holds_card() -> Option<u32> {
    if !TEST || HOLD.with(|h| *h != Hold::Asked) {
        return None;
    }
    HOLD.with(|h| *h = Hold::Taken);
    let _ = rp_logln!(RunLog, "volts: test: the worker holds the card from now");
    // (the SD controller's status: its read changes nothing)
    rp_hal_pxa27x::hosts::touch(0x4110_0004);
    HOLDING.with(|h| *h = true);
    Some(HELD_FOR_MS as u32 * TICKS_MS)
}

/// Whether this run is [`HELD`]'s: its worker has to look by itself. It
/// sleeps untimed on a still screen since 32705d06c, and a hold nobody woke it
/// for never came (2026-12-28).
pub(crate) fn hold_due() -> bool {
    TEST && limit() == HELD
}

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    No,
    Asked,
    Taken,
}

/// Where [`HELD`]'s one hold is.
static HOLD: rt::Global<Hold> = rt::Global::new(Hold::No);

/// The worker holds the card now ([`holds_card`]).
static HOLDING: rt::Global<bool> = rt::Global::new(false);
/// How long it held it, ticks, once it let go.
static HELD_TICKS: rt::Global<u32> = rt::Global::new(0);

/// The worker's hold over, its host closed.
pub(crate) fn card_let_go(held: u32) {
    HELD_TICKS.with(|h| *h = held);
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
        "volts: test: another thread held the card open: low in {low} of {looks} looks, for {} ms",
        HELD_TICKS.with(|h| *h) / TICKS_MS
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
/// write, and that raises it. `face`: the standby clock is up.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn step(may: bool, face: bool, now_ms: u64) {
    if !ON {
        return;
    }
    let played = played(now_ms);
    let may = (may || played) && savings::on(savings::VOLTS, FORCED);
    if played && lowvolt::is_low() {
        test_fault();
    }
    if !may {
        up(now_ms);
        return;
    }
    if TEST && limit() == HELD {
        // (not down before the worker has it: that is what is looked at)
        if HOLD.with(|h| {
            if *h == Hold::No {
                *h = Hold::Asked;
            }
            *h == Hold::Asked
        }) {
            return;
        }
        held_look();
    }
    if TEST && limit() == RING {
        ring_look(now_ms);
    }
    let lit = LIT && !face && !played;
    if REST.with(|r| core::mem::replace(&mut r.lit, lit)) != lit && lowvolt::is_low() {
        // (the face comes up over a lit rest, or goes: each counted as its own)
        REST.with(|r| r.lit = !lit);
        up(now_ms);
        REST.with(|r| r.lit = lit);
    }
    let level = level();
    if REST.with(|r| r.given_up) || lowvolt::at() == Some(level) {
        return;
    }
    // The log's lines wait from the rest's start, not from the way down: one
    // in its first seconds is a card write, and that put the way down off by
    // another 2 s (R659; `up` lets them go).
    if GATHER && savings::on(savings::LOG, GATHER_FORCED) {
        rp_hal_x51v::cardsink::gather(true);
    }
    if !lit && !REST.with(|r| core::mem::replace(&mut r.said, true)) {
        let (n, ms) = REST.with(|r| core::mem::take(&mut r.lit_sum));
        if n > 0 {
            let _ = rp_logln!(
                RunLog,
                "volts: a lit screen left alone rested low {n} times, {ms} ms in all"
            );
        }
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
            let held = if lit { &mut r.lit_held } else { &mut r.held };
            held[0] = held[0].wrapping_add(u32::from(card));
            held[1] = held[1].wrapping_add(u32::from(sound));
        }),
        Err(why) => {
            REST.with(|r| r.given_up = true);
            let _ = rp_logln!(RunLog, "volts: BAD left as they were: {why:?}");
        }
    }
}

/// A check's build: what raised the voltage since the last time, a line each.
pub(super) fn raisers() {
    lowvolt::raisers(|ago, who| {
        let _ = match who {
            Some((pc, addr)) => rp_logln!(
                RunLog,
                "volts: raised {ago} ms ago by the code at {pc:#010x}, address {addr:#010x}"
            ),
            None => rp_logln!(RunLog, "volts: raised {ago} ms ago by a faster clock"),
        };
    });
}

/// Up, if down: before anything that needs the full clock.
pub(super) fn up(now_ms: u64) {
    if !ON {
        return;
    }
    lowvolt::up();
    if GATHER {
        rp_hal_x51v::cardsink::gather(false);
    }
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
    if REST.with(|r| r.lit) {
        if downs > 0 {
            let ms = lowvolt::low_ms();
            REST.with(|r| {
                r.lit_sum.0 = r.lit_sum.0.wrapping_add(downs);
                r.lit_sum.1 = r.lit_sum.1.wrapping_add(ms);
            });
            // (its steps up are the face's own, checked there)
            clocks::orders_taken(|_| {});
        }
        return;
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
        raisers();
        orders();
    }
}

/// On a crash or a stopped run: up before anything else.
pub(super) fn rescue() {
    if GATHER {
        rp_hal_x51v::cardsink::gather(false);
    }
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
