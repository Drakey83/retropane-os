//! R779 M4a (docs/design/multitasking.md): the pen sampled by a thread of
//! its own, so a tap is never lost while the loop is busy.
//!
//! emu-happy found it (2026-12-14): a tap whose press and lift both fell
//! inside the loop's 200 ms of work on a new wallpaper was never seen (the
//! loop sampled the pen only between passes), Settings stayed where it was
//! and the next tap landed on the wrong page. The same happens to a quick
//! tap on the X51v during any long pass (an opening's ~450 ms).
//!
//! Rule 0: Windows CE sampled the touch screen in its driver's interrupt
//! thread, above the apps, into a queue the UI read; Linux's touch drivers
//! do the same with a threaded interrupt handler. Ours: a thread more
//! urgent than the loop (it cuts in at the timer), sampling at the rate
//! the filter was proven at (every 5 ms while the pen is down), into a
//! queue the loop drains through the same filter with each sample's own
//! time, so a busy loop answers a tap late but never loses it. It costs
//! nothing while the device idles: with the loop asleep and the pen up the
//! thread waits untimed, and the loop's next wake (a pen interrupt wakes
//! it) wakes the thread; only while the loop is busy does it look at the
//! pen line every 5 ms (one register read).
//!
//! The touch controller is shared with the battery gauge (its auxiliary
//! inputs) under one lock, and its two pins are the thread's own
//! ([`rp_drv_pxa_gpio::OwnPin`]: single register accesses, never racing
//! the loop's GPIO owner).

use rp_drv_tsc2046::{RawTouch, Trace};
use rp_hal_pxa27x::{Mmio, rt};
use rp_image::crash;
use rp_kernel_os::{ShellEvent, ShellMutex, ShellShared};

/// The touch controller on SSP1, its chip select and pen line the
/// thread's own pins.
pub(super) type Touch = rp_drv_tsc2046::Tsc2046<
    rp_drv_pxa_ssp::Ssp<Mmio>,
    rp_drv_pxa_gpio::OwnPin<Mmio>,
    rp_drv_pxa_gpio::OwnPin<Mmio>,
>;

/// A sample and when it was taken (ticks): `None` the pen up.
pub(super) type Sample = (Option<(RawTouch, Trace)>, u32);

/// More urgent than the loop (90), less than the sound (80): a sample
/// waits for nothing but the speaker's refill.
const PRIORITY: u8 = 85;
const _: () = assert!(rp_kernel_os::shell_priority_ok(PRIORITY));

/// The thread's stack (words): a sample and a lock's call.
pub(super) const STACK_WORDS: usize = 1024;

/// Samples held for the loop: 64 at 5 ms is 320 ms of a busy loop; past
/// that the newest moves are dropped (the press, the last place and the
/// lift are always kept).
const QUEUE: usize = 64;

static TOUCH: ShellShared<Touch> = ShellShared::new();

/// The samples waiting for the loop, oldest first.
struct Queue {
    items: [Sample; QUEUE],
    head: usize,
    len: usize,
}

static Q: rt::Global<Queue> = rt::Global::new(Queue {
    items: [(None, 0); QUEUE],
    head: 0,
    len: 0,
});

/// The thread's wake and its resume after a park (`None`: no thread, the
/// loop samples for itself).
static EVENTS: rt::Global<Option<(ShellEvent, ShellEvent)>> = rt::Global::new(None);

/// The loop asleep, the thread waiting untimed, a park asked, the thread
/// parked.
static STATE: rt::Global<(bool, bool, bool, bool)> = rt::Global::new((false, false, false, false));

/// Counts for the run log: samples queued, moves dropped (the queue
/// full), the most held at once.
static STATS: rt::Global<[u32; 3]> = rt::Global::new([0; 3]);

/// `f` with the controller (waiting for the thread's sample in progress).
pub(super) fn with<R>(f: impl FnOnce(&mut Touch) -> R) -> R {
    match TOUCH.with(f) {
        Some(r) => r,
        None => crash(format_args!("the touch controller not put in")),
    }
}

/// Whether the pen line reads down (one register read under the lock).
#[inline(never)]
pub(super) fn line_down() -> bool {
    with(Touch::pen_down)
}

/// A sample now (the loop's own, without a thread).
#[inline(never)]
pub(super) fn sample() -> Option<(RawTouch, Trace)> {
    with(Touch::sample_traced)
}

/// A conversion whatever the pen (the replay's real work).
#[inline(never)]
pub(super) fn convert() -> (RawTouch, Trace) {
    with(Touch::convert_traced)
}

/// The controller's command `cmd` (the battery gauge's inputs).
#[inline(never)]
pub(super) fn raw(cmd: u8) -> u16 {
    with(|t| t.raw(cmd))
}

/// The controller `t` put in, then the thread started on `stack` (one
/// call, so the put can't follow the lock the start attaches, which
/// refuses it: emu-happy-m6's boot crash); the shell's threads must be
/// on. Why not: the loop then samples for itself with `t`, as before.
pub(super) fn start(t: Touch, stack: &'static mut [u32]) -> Result<(), &'static str> {
    if TOUCH.put(t).is_err() {
        crash(format_args!("the touch controller put in twice"));
    }
    if !rp_kernel_os::shell_threads_on() {
        return Err("the shell's threads aren't on");
    }
    let (Some(m), Some(w), Some(r)) = (ShellMutex::new(), ShellEvent::new(), ShellEvent::new())
    else {
        return Err("no events for the pen's lock");
    };
    TOUCH.attach(m);
    EVENTS.with(|e| *e = Some((w, r)));
    rp_kernel_os::shell_spawn(PRIORITY, thread, 0, stack)
        .map(|_| ())
        .ok_or("no thread for the pen")
}

/// Whether the thread samples (else the loop does).
#[must_use]
pub(super) fn on() -> bool {
    EVENTS.with(|e| e.is_some())
}

/// The oldest sample waiting, if any.
pub(super) fn next() -> Option<Sample> {
    Q.with(|q| {
        if q.len == 0 {
            return None;
        }
        let s = q.items[q.head];
        q.head = (q.head + 1) % QUEUE;
        q.len -= 1;
        Some(s)
    })
}

/// Samples waiting.
#[must_use]
pub(super) fn pending() -> usize {
    Q.with(|q| q.len)
}

/// The loop going to sleep (`true`) or awake again; awake, a thread
/// waiting untimed is woken (the pen interrupt wakes the loop, not it).
pub(super) fn loop_asleep(asleep: bool) {
    let untimed = STATE.with(|s| {
        s.0 = asleep;
        s.1
    });
    if !asleep
        && untimed
        && let Some((wake, _)) = EVENTS.with(|e| *e)
    {
        wake.set();
    }
}

/// The thread parked (a game is next: the shell's RAM is frozen until
/// [`resume`]); whether it is. Never from inside [`with`].
pub(super) fn park() -> bool {
    let Some((wake, _)) = EVENTS.with(|e| *e) else {
        return true;
    };
    STATE.with(|s| s.2 = true);
    // it outranks the loop: woken, it parks before this returns
    wake.set();
    STATE.with(|s| s.3)
}

/// The thread back from a park.
pub(super) fn resume() {
    let Some((_, resume)) = EVENTS.with(|e| *e) else {
        return;
    };
    STATE.with(|s| s.2 = false);
    resume.set();
}

/// Samples queued, moves dropped, the most held at once.
#[must_use]
pub(super) fn counts() -> [u32; 3] {
    STATS.with(|s| *s)
}

/// `s` queued; a full queue drops the newest move (its place is the one
/// before it, near enough) but always takes a press or a lift over it.
fn push(s: Sample) {
    Q.with(|q| {
        if q.len == QUEUE {
            let last = (q.head + QUEUE - 1) % QUEUE;
            let lift_or_press = s.0.is_none() || q.items[last].0.is_none();
            STATS.with(|t| t[1] = t[1].wrapping_add(1));
            if lift_or_press {
                q.items[last] = s;
            }
            return;
        }
        q.items[(q.head + q.len) % QUEUE] = s;
        q.len += 1;
        let held = q.len as u32;
        STATS.with(|t| {
            t[0] = t[0].wrapping_add(1);
            t[2] = t[2].max(held);
        });
    });
}

extern "C" fn thread(_: usize) -> ! {
    let Some((wake, resume)) = EVENTS.with(|e| *e) else {
        crash(format_args!("the pen's thread without its events"))
    };
    let every = super::PEN_DOWN_SLEEP_MS * super::TICKS_MS;
    // a touch in progress: sampled until the pen has read up as many
    // times in a row as the loop's filter takes for a lift
    // (rp_today::pentrack: one empty sample was queued and the filter,
    // taking it for a dropout, never lifted: emu-happy-m9)
    let mut track = rp_today::pentrack::Track::new();
    loop {
        if STATE.with(|s| s.2) {
            STATE.with(|s| s.3 = true);
            let _ = resume.wait(None);
            STATE.with(|s| s.3 = false);
            continue;
        }
        let at = rt::ticks();
        if track.touching() || line_down() {
            let s = sample();
            // a press, every move, and the empty samples that end it
            if track.step(s.is_some()).queue {
                push((s, at));
            }
            // the next at the proven rate after this one
            let _ = wake.wait(Some(at.wrapping_add(every)));
            continue;
        }
        // the pen up: untimed while the loop sleeps (its wake wakes this),
        // the line looked at every 5 ms while it's busy
        let asleep = STATE.with(|s| {
            s.1 = s.0;
            s.0
        });
        let _ = wake.wait((!asleep).then(|| at.wrapping_add(every)));
        STATE.with(|s| s.1 = false);
    }
}
