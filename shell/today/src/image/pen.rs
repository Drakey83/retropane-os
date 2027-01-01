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
//! In a drag it samples every 3 ms (R1151): Dell's driver reads every 4 ms
//! from the first touch to the last, a hold included. Ours reads faster only
//! where more positions show, in a stroke, and only while the loop keeps up
//! with them ([`KEEP_UP`]): a heavy frame gets its time back, not a queue.
//!
//! A reading costs the loop little (R813, 2026-12-15): the panel takes
//! 0.5-0.8 ms a channel to settle, and Dell's driver, Windows Mobile's and
//! ours clocked conversions through it with the processor waiting, 2 ms of
//! every 5 while a finger dragged a list. Here the port clocks a whole
//! reading by itself, fed by the DMA controller ([`rp_drv_tsc2046::RUN`],
//! R1355), and the thread comes back once, for 26 answers. Each reading is
//! checked ([`rp_drv_tsc2046::Spread`]): one that hadn't settled, or never
//! ended, is read again whole, and a way that keeps doing so is left.
//!
//! The touch controller is shared with the battery gauge (its auxiliary
//! inputs) under one lock, and its two pins are the thread's own
//! ([`rp_drv_pxa_gpio::OwnPin`]: single register accesses, never racing
//! the loop's GPIO owner).

use rp_drv_pxa_keypad::Keypad;
use rp_drv_tsc2046::{RawTouch, Settle, Spread, Step, Trace};
use rp_hal_api::{SpiLeg, SpiRunner};
use rp_hal_pxa27x::{Mmio, rt};
use rp_image::crash;
use rp_kernel_os::{ShellEvent, ShellMutex, ShellShared};
use rp_today::keytrack::{Change, Track as KeyTrack};
use rp_today::penstat;
use rp_touch_cal::Pen;

/// The port's own readings (R1355), where its two channels and their room are
/// there.
pub(super) struct Run(Option<rp_hal_pxa27x::spirun::SpiRun>);

impl Run {
    /// With `room`; without it, or a channel, the port takes bytes alone.
    pub(super) fn new(room: Option<&'static mut rp_hal_pxa27x::spirun::Room>) -> Self {
        use rp_drv_pxa_ssp::{SSP1_DATA, SSP1_RX_REQUEST, SSP1_TX_REQUEST};
        use rp_hal_pxa27x::dma_map::{TOUCH_IN, TOUCH_OUT};
        Self(room.and_then(|room| {
            Some(rp_hal_pxa27x::spirun::SpiRun::new(
                rt::take_dma(TOUCH_OUT)?,
                rt::take_dma(TOUCH_IN)?,
                SSP1_DATA,
                (SSP1_TX_REQUEST, SSP1_RX_REQUEST),
                room,
            ))
        }))
    }
}

impl SpiRunner for Run {
    fn start(&mut self, legs: &[SpiLeg]) -> bool {
        self.0.as_mut().is_some_and(|r| r.start(legs))
    }
    fn done(&mut self) -> Option<bool> {
        self.0.as_mut().map_or(Some(false), SpiRunner::done)
    }
    fn kept(&self) -> &[u32] {
        self.0.as_ref().map_or(&[], SpiRunner::kept)
    }
    fn stop(&mut self) {
        if let Some(r) = &mut self.0 {
            r.stop();
        }
    }
}

/// The touch controller on SSP1, its chip select and pen line the
/// thread's own pins.
pub(super) type Touch = rp_drv_tsc2046::Tsc2046<
    rp_drv_pxa_ssp::Ssp<Mmio, Run>,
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

/// Samples waiting from which a drag goes back to the 5 ms pace: half as many
/// again as a 60 fps frame's at 3 ms, so the loop is behind its frames.
const KEEP_UP: usize = 8;

/// The loop's filter says a drag is under way.
static DRAG: rt::Global<bool> = rt::Global::new(false);

/// What the filter says of a drag, after each sample.
pub(super) fn dragging(on: bool) {
    DRAG.with(|d| *d = on);
}

/// Samples held for the loop: 64 at 5 ms is 320 ms of a busy loop; past
/// that the newest moves are dropped (the press, the last place and the
/// lift are always kept).
const QUEUE: usize = 64;

static TOUCH: ShellShared<Touch> = ShellShared::new();

/// The samples waiting for the loop, oldest first (3.8 KB, in the RAM
/// pool: the image must end a megabyte before the loader, Game Mode's).
pub(super) struct Queue {
    items: [Sample; QUEUE],
    head: usize,
    len: usize,
}

impl Queue {
    /// Empty.
    pub(super) const fn new() -> Self {
        Self {
            items: [(None, 0); QUEUE],
            head: 0,
            len: 0,
        }
    }
}

static Q: rt::Global<Option<&'static mut Queue>> = rt::Global::new(None);

/// The thread's wake and its resume after a park (`None`: no thread, the
/// loop samples for itself).
static EVENTS: rt::Global<Option<(ShellEvent, ShellEvent)>> = rt::Global::new(None);

/// The loop asleep, the thread waiting untimed, a park asked, the thread
/// parked.
static STATE: rt::Global<(bool, bool, bool, bool)> = rt::Global::new((false, false, false, false));

/// Counts for the run log: samples queued, moves dropped (the queue
/// full), the most held at once.
static STATS: rt::Global<[u32; 3]> = rt::Global::new([0; 3]);

/// A reading under way (the chip's pen line is off until it ends), and how
/// many times another user had the controller.
static SHARED: rt::Global<(bool, u32)> = rt::Global::new((false, 0));

/// A replay's sample asked for: a reading's work with the pen up.
static WORK: rt::Global<bool> = rt::Global::new(false);

/// The thread's readings so far, for the run log.
static SPREAD: rt::Global<Spread> = rt::Global::new(Spread::NEW);

/// `f` with the controller (waiting for the thread's sample in progress).
pub(super) fn with<R>(f: impl FnOnce(&mut Touch) -> R) -> R {
    match TOUCH.with(f) {
        Some(r) => r,
        None => crash(format_args!("the touch controller not put in")),
    }
}

/// [`with`] as a guarded unit of work (R847, O5 P6b): `None` when a fault
/// in the touch controller's driver (or, strict, a touch outside the pen's
/// host) ended it, the controller given back and the fault counted; the
/// next sample sets the controller up again as any reading does.
fn guarded<R>(f: impl FnOnce(&mut Touch) -> R) -> Option<R> {
    match TOUCH.with_guarded(f) {
        Some(Some(r)) => Some(r),
        Some(None) => {
            let (kind, pc) = rt::guarded_fault();
            FAULTED.with(|f| *f = (f.0.wrapping_add(1), Some((kind, pc))));
            None
        }
        None => crash(format_args!("the touch controller not put in")),
    }
}

/// The wall check's one touch outside the pen's grants made (R847).
static WALL_STRAY: rt::Global<bool> = rt::Global::new(false);

/// Samples a fault ended (R847), and the last one's kind and pc.
static FAULTED: rt::Global<(u32, Option<(rt::Fault, u32)>)> = rt::Global::new((0, None));

/// Samples a fault ended so far, and the last one's kind and pc (R847).
#[must_use]
pub(super) fn faulted() -> (u32, Option<(rt::Fault, u32)>) {
    FAULTED.with(|f| *f)
}

/// The positions handed on, for the drivers' record ([`penstat`]).
static HANDED: rt::Global<penstat::PenStat> = rt::Global::new(penstat::PenStat::new());

/// What the filter said of a sample at `ms`, its place on screen by `map`.
pub(super) fn handed(ev: Pen, ms: u32, map: impl Fn(u16, u16) -> (u16, u16)) {
    let map = |x, y| {
        let (x, y) = map(x, y);
        (i32::from(x), i32::from(y))
    };
    HANDED.with(|h| match ev {
        Pen::Down(x, y) => h.down(ms, map(x, y)),
        Pen::Move(x, y) | Pen::Hold(x, y) => h.moved(ms, map(x, y)),
        Pen::Up(..) => h.up(ms),
        Pen::Nothing => {}
    });
}

/// The last long touches' figures.
pub(super) fn handed_seen() -> penstat::Seen {
    HANDED.with(|h| h.seen())
}

/// The keypad controller: this thread looks while the loop is busy, the
/// loop as each pass starts.
static KEYPAD: ShellShared<Keypad<Mmio>> = ShellShared::new();

/// The changes it saw, for the loop ([`rp_today::keytrack`]).
static KEYS: rt::Global<KeyTrack> = rt::Global::new(KeyTrack::new());

/// The keypad's place in [`rt::time_line`], and the pen's.
pub(super) const KEY_LINE: usize = 0;
pub(super) const PEN_LINE: usize = 1;

/// The controller put in, enabled.
pub(super) fn keypad_in(k: Keypad<Mmio>) {
    if KEYPAD.put(k).is_err() {
        crash(format_args!("the keypad put in twice"));
    }
}

/// One look at the buttons, a change kept with its interrupt's time where
/// it had one, else the time it was seen. The
/// thread's (`moved` true) is one register read, the latch, and goes on only
/// if a key moved. The loop's always reads what is held: a button let go
/// inside a game, whose own reads cleared the latch, is seen up.
/// A guarded unit, as the pen's: a fault in it costs that look, not the
/// thread.
#[inline(never)]
pub(super) fn look_at_keys(moved: bool) {
    // Read and queued under the keypad's one lock: queued after it, the
    // loop's older "nothing held" could land behind a press the thread saw
    // meanwhile, and the next look made a second press of it.
    let done = KEYPAD.with_guarded(|k| {
        rp_today::keytrack::look_into(k, moved, |scan| {
            let at = rt::line_came(KEY_LINE).unwrap_or_else(rt::ticks);
            KEYS.with(|t| t.look(scan, at));
        })
    });
    match done {
        Some(Some(seen)) if moved => {
            BUSY.with(|b| *b = [b[0].wrapping_add(1), b[1].wrapping_add(u32::from(seen))]);
        }
        Some(None) => {
            let (kind, pc) = rt::guarded_fault();
            FAULTED.with(|f| *f = (f.0.wrapping_add(1), Some((kind, pc))));
        }
        _ => {}
    }
}

/// Every look of the thread's at the buttons (one each time its 5 ms ran
/// out: the loop busy, a touch, or the loop's sleep begun since), and the
/// changes it saw before the loop did, for the run log.
static BUSY: rt::Global<[u32; 2]> = rt::Global::new([0; 2]);

/// [`BUSY`]'s counts.
pub(super) fn busy_looks() -> [u32; 2] {
    BUSY.with(|b| *b)
}

/// What is held this moment, the controller's latch left as it is (it is
/// a game's meanwhile: R482's question).
pub(super) fn held_now() -> rp_drv_pxa_keypad::Pressed {
    KEYPAD
        .with(Keypad::pressed)
        .unwrap_or(rp_drv_pxa_keypad::Pressed::NONE)
}

/// The changes the loop hasn't had, dropped: from before a game.
pub(super) fn forget_keys() {
    while next_key().is_some() {}
}

/// The oldest change of the buttons the loop hasn't had.
pub(super) fn next_key() -> Option<Change> {
    KEYS.with(KeyTrack::oldest)
}

/// What is held as of the last look, how many changes wait, and how many
/// gave way for want of room.
pub(super) fn keys_now() -> (rp_drv_pxa_keypad::Pressed, usize, u32) {
    KEYS.with(|t| (t.held(), t.waiting(), t.over()))
}

/// Whether the pen line reads down (one register read under the lock; a
/// read a fault ended reads up).
#[inline(never)]
pub(super) fn line_down() -> bool {
    // (a reading begins only with the pen down, and ends within 3 ms)
    guarded(|t| SHARED.with(|s| s.0) || t.pen_down()).unwrap_or(false)
}

/// A sample now (the loop's own, without a thread).
#[inline(never)]
pub(super) fn sample() -> Option<(RawTouch, Trace)> {
    other(Touch::sample_traced)
}

/// `f` with the controller, a reading under way begun again after it.
fn other<R>(f: impl FnOnce(&mut Touch) -> R) -> R {
    with(|t| {
        SHARED.with(|s| s.1 = s.1.wrapping_add(1));
        f(t)
    })
}

/// A replay's sample: a reading's work, by the thread as a real one's is,
/// or here without a thread.
#[inline(never)]
pub(super) fn work() {
    match EVENTS.with(|e| *e) {
        Some((wake, _)) => {
            WORK.with(|w| *w = true);
            wake.set();
        }
        None => {
            let _ = convert();
        }
    }
}

/// The way the quick reading ended on, and each way's first X, conversion by
/// conversion (R1355; all zeros: never tried).
pub(super) fn spread_seen() -> (u8, [[u16; rp_drv_tsc2046::READ]; rp_drv_tsc2046::WAYS]) {
    SPREAD.with(|s| (s.way, s.seen))
}

/// The thread's readings: spread, not settled, the spread way off, and
/// how far the first ones were from a whole reading on X and Y.
#[must_use]
pub(super) fn spread_counts() -> (u32, u32, bool, u32, (u16, u16)) {
    SPREAD.with(|s| (s.made, s.unsettled, s.off, s.checked, s.apart))
}

/// A conversion whatever the pen (the replay's real work).
#[inline(never)]
fn convert() -> (RawTouch, Trace) {
    other(Touch::convert_traced)
}

/// The controller's command `cmd` (the battery gauge's inputs).
#[inline(never)]
pub(super) fn raw(cmd: u8) -> u16 {
    other(|t| t.raw(cmd))
}

/// The controller `t` put in, then the thread started on `stack` (one
/// call, so the put can't follow the lock the start attaches, which
/// refuses it: emu-happy-m6's boot crash); the shell's threads must be
/// on. Why not: the loop then samples for itself with `t`, as before.
pub(super) fn start(
    t: Touch,
    stack: &'static mut [u32],
    queue: &'static mut Queue,
) -> Result<(), &'static str> {
    Q.with(|q| *q = Some(queue));
    if TOUCH.put(t).is_err() {
        crash(format_args!("the touch controller put in twice"));
    }
    if !rp_kernel_os::shell_threads_on() {
        return Err("the shell's threads aren't on");
    }
    let (Some(m), Some(km), Some(w), Some(r)) = (
        ShellMutex::new(),
        ShellMutex::new(),
        ShellEvent::new(),
        ShellEvent::new(),
    ) else {
        return Err("no events for the pen's lock");
    };
    TOUCH.attach(m);
    KEYPAD.attach(km);
    EVENTS.with(|e| *e = Some((w, r)));
    rp_kernel_os::shell_spawn(
        PRIORITY,
        thread,
        0,
        stack,
        // its hosts (O5 P6b): the touch screen's alone
        1 << rp_hal_pxa27x::hosts::Host::Input as u8,
    )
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
        let q = q.as_deref_mut()?;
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
    Q.with(|q| q.as_ref().map_or(0, |q| q.len))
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

/// The deadline the thread waits for with the pen up and nothing to do but
/// look again, if it does.
static LOOK_AT: rt::Global<Option<u32>> = rt::Global::new(None);
/// How often its wait has ended ([`super::wakes`]).
static WAKES: rt::Global<u32> = rt::Global::new(0);

/// The looks left to run out, as before R659: only to measure what that
/// costs (`cargo xtask emu-wakes`, and on the X51v).
const LOOK_ALWAYS: bool = option_env!("RP_TODAY_LOOK_ALWAYS").is_some();

/// [`WAKES`].
pub(super) fn wakes() -> u32 {
    WAKES.with(|w| *w)
}

/// The loop going to sleep until `until`. A look due before that is called
/// off: the thread runs now, sees the loop asleep and waits with no timer.
/// Left to run out it cut the sleep short, and the loop's pass set the next
/// one: 200 wakes a second on a still screen (R659, found by the rule 0
/// session). A touch keeps its rhythm: its waits aren't looks.
pub(super) fn loop_sleeps(until: u32) {
    STATE.with(|s| s.0 = true);
    if !LOOK_ALWAYS
        && LOOK_AT.with(|d| d.is_some_and(|d| rp_today::pentrack::cuts_short(d, until)))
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
        let Some(q) = q.as_deref_mut() else { return };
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

/// One reading from `at`, the loop running while each channel settles;
/// `None`: given up for a park.
fn reading(s: &mut Spread, wake: ShellEvent, at: u32) -> Option<Option<(RawTouch, Trace)>> {
    let mut seen = None;
    let mut again = 0;
    let got = loop {
        let us = u64::from(rt::ticks().wrapping_sub(at)) * 4 / 13;
        let parking = STATE.with(|s| s.2);
        // (a guarded unit, R847: a fault ends this reading, no sample)
        let step = guarded(|t| {
            let others = SHARED.with(|u| u.1);
            if parking || seen.is_some_and(|n| n != others) {
                t.spread_end(s);
                again += 1;
            }
            seen = Some(others);
            let step = if parking {
                None
            } else if again > 2 {
                Some(Step::Read(t.sample()))
            } else {
                Some(t.spread(s, us))
            };
            SHARED.with(|u| u.0 = s.under_way());
            step
        })?;
        match step? {
            Step::Read(r) => break r,
            Step::Wait => {
                let due = rt::ticks().wrapping_add((s.settles_us() * 13 / 4) as u32 + 1);
                let _ = wake.wait(Some(due));
            }
        }
    };
    let at = |value| Settle {
        value,
        ..Settle::default()
    };
    Some(got.map(|r| {
        (
            r,
            Trace {
                x: at(r.x),
                y: at(r.y),
            },
        )
    }))
}

extern "C" fn thread(_: usize) -> ! {
    let Some((wake, resume)) = EVENTS.with(|e| *e) else {
        crash(format_args!("the pen's thread without its events"))
    };
    let every = super::PEN_DOWN_SLEEP_MS * super::TICKS_MS;
    let drag = super::PEN_DRAG_SLEEP_MS * super::TICKS_MS;
    // a touch in progress: sampled until the pen has read up as many
    // times in a row as the loop's filter takes for a lift
    // (rp_today::pentrack: one empty sample was queued and the filter,
    // taking it for a dropout, never lifted: emu-happy-m9)
    let mut track = rp_today::pentrack::Track::new();
    let mut spread = Spread::NEW;
    let mut mimic = Spread::NEW;
    mimic.mimic = true;
    // its 5 ms ran out before anything woke it
    let mut overran = false;
    loop {
        // R847's check (the wall check's build, hosts strict): one read of
        // the card controller's status, the storage host's, outside the
        // pen's grants: refused, the unit ended by its guard, the OS on
        if super::WALL_TEST && !WALL_STRAY.with(|w| core::mem::replace(w, true)) {
            let _ = guarded(|_| rp_hal_pxa27x::hosts::touch(0x4110_0004));
        }
        if STATE.with(|s| s.2) {
            STATE.with(|s| s.3 = true);
            let _ = resume.wait(None);
            STATE.with(|s| s.3 = false);
            continue;
        }
        let at = rt::ticks();
        // the buttons too, each time the 5 ms ran out: a tap inside a long
        // pass of the loop's. No wake is added for it, but one register is
        // read at each that was there (emu-buttons, 2026-12-25: 20,604 in
        // ~100 s, so the 5 ms ran out through its quiet stretches too).
        if core::mem::take(&mut overran) {
            look_at_keys(true);
        }
        if WORK.with(core::mem::take) {
            let _ = reading(&mut mimic, wake, at);
            continue;
        }
        if track.touching() || line_down() {
            let Some(s) = reading(&mut spread, wake, at) else {
                continue;
            };
            SPREAD.with(|n| *n = spread);
            // a press, every move, and the empty samples that end it
            if track.step(s.is_some()).queue {
                push((s, at));
            }
            // the next at the proven rate after this one (O5 P6: a sample's
            // work done, its host closed); sooner in a drag, never after an
            // empty sample (the lift's rule counts them) nor with the whole
            // readings that hold the processor 2 ms
            let sooner = s.is_some() && !spread.off && pending() < KEEP_UP && DRAG.with(|d| *d);
            let next = if sooner { drag } else { every };
            rp_hal_pxa27x::hosts::close();
            overran = !wake.wait(Some(at.wrapping_add(next)));
            continue;
        }
        // the pen up: untimed while the loop sleeps (its wake wakes this),
        // the line looked at every 5 ms while it's busy
        let asleep = STATE.with(|s| {
            s.1 = s.0;
            s.0
        });
        rp_hal_pxa27x::hosts::close();
        let look = (!asleep).then(|| at.wrapping_add(every));
        LOOK_AT.with(|d| *d = look);
        overran = !wake.wait(look);
        LOOK_AT.with(|d| *d = None);
        WAKES.with(|w| *w = w.wrapping_add(1));
        STATE.with(|s| s.1 = false);
    }
}
