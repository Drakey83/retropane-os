//! R779 M2 (docs/design/multitasking.md): the storage server. The card
//! (whatever the OS runs from) has one owner at a time: the shell's loop,
//! which lends it at each of its sleeps to a worker thread less urgent
//! than itself ([`PRIORITY`], `shell_background_ok`) and takes it back on
//! waking, waiting at most for the piece the worker is reading (priority
//! inheritance lends the worker the loop's priority meanwhile). The worker
//! runs storage's job in that idle time: the song read ahead into the
//! player's cache, and (M3b) a program's file read on the press that will
//! open it, into that program's own memory (R1189). It starts a piece
//! only when its own measured time for one fits before the loop's wake
//! (os-0030: one 32 KB song read took up to 41 ms on the X51v's card, the
//! emulator's under 0.3), so the loop finds the card free on waking.
//!
//! Rule 0: Windows CE's storage manager served every file call on the
//! caller's thread under the volume's lock, so a slow read anywhere held
//! the UI's thread; Linux's page cache reads ahead from a kernel thread
//! that competes with everything. Ours lends the one card to its reader
//! only while the loop has nothing to do, so a read never lands inside a
//! frame's work, and none of the loop's ~180 card uses had to change.

use rp_hal_pxa27x::rt;
use rp_image::crash;
use rp_kernel_os::{ShellEvent, ShellMutex, ShellShared};

/// The card and the first sector of its partition (the loop's `CARD`).
pub type Slot = Option<(crate::image::Card, u32)>;

/// A program's file read ahead on a press (M3b), lent with the card for
/// the sleep.
pub struct Ahead {
    /// Where a piece comes in from the card.
    pub buf: &'static mut [u8],
    /// The program, how far it is in its own memory (R1189).
    pub coming: &'static mut rp_today::program::Coming,
}

/// Storage's job: one piece of work done with the card (a bounded read)
/// and any program read ahead, with the ticks left before the loop wakes;
/// whether more is waiting.
pub type Job = fn(&mut Slot, &mut Option<Ahead>, u32) -> bool;

/// The worker's priority: below the shell's loop (90), above the idle
/// thread (CE numbering, 0 the most urgent): it runs only while the loop
/// sleeps.
const PRIORITY: u8 = 95;
const _: () = assert!(rp_kernel_os::shell_background_ok(PRIORITY));

/// The card while the loop sleeps (`None` while the loop has it).
static LENT: ShellShared<Option<(&'static mut Slot, Option<Ahead>)>> = ShellShared::new();
/// The worker's wake, its resume after a park, and its "parked" answer
/// (`None`: no worker, the loop reads for itself).
static EVENTS: rt::Global<Option<(ShellEvent, ShellEvent, ShellEvent)>> = rt::Global::new(None);
/// The job, a park asked, and the worker parked.
static STATE: rt::Global<(Option<Job>, bool, bool)> = rt::Global::new((None, false, false));
/// The loop's wake (ticks) during a lend, and the worker's measure of a
/// piece's time (ticks: the longest lately, decaying an eighth a piece).
static CLOCK: rt::Global<(u32, u32)> = rt::Global::new((0, 0));
/// Counts for the run log: lends, pieces read in them, takes that waited
/// for a piece, the longest such wait (ticks), pieces put off as too long
/// for the time left, the worker's wakes by a lend, and wakes that found no
/// card lent (the loop had taken it back).
static STATS: rt::Global<[u32; 7]> = rt::Global::new([0; 7]);

/// Pieces a fault ended (R847, O5 P6b), and the last one's kind and pc.
static FAULTED: rt::Global<(u32, Option<(rt::Fault, u32)>)> = rt::Global::new((0, None));

/// Pieces a fault ended so far, and the last one's kind and pc (R847).
#[must_use]
pub fn faulted() -> (u32, Option<(rt::Fault, u32)>) {
    FAULTED.with(|f| *f)
}

/// R779 M2 (O12b): the worker's pieces by class (a program's file, a song,
/// the card log): how many, their ticks in all, the longest.
static BY_CLASS: rt::Global<[[u32; 3]; 3]> = rt::Global::new([[0; 3]; 3]);

/// The pieces by class since the last said ([`BY_CLASS`]: a program's file,
/// a song, the card log; each its count, its time in all and its longest,
/// in us), taken (counted afresh from here).
#[must_use]
pub fn by_class() -> [[u32; 3]; 3] {
    let mut c = BY_CLASS.with(core::mem::take);
    for k in &mut c {
        k[1] = k[1] / 13 * 4;
        k[2] = k[2] / 13 * 4;
    }
    c
}

/// The piece under way (K9, proving which piece makes the loop wait): its
/// kind (1 a program's file, 2 a song, 3 the card log; set by the job),
/// the ticks of the loop's sleep left when it started, and the worker's
/// estimate then.
pub static PIECE: rt::Global<(u8, u32, u32)> = rt::Global::new((0, 0, 0));

/// The worker started on `stack` (the shell's own RAM), running `job` in
/// the loop's sleeps; the shell's threads must be on (`sound::start`).
/// Why not, when a part is missing: the loop then reads for itself.
pub fn start(stack: &'static mut [u32], job: Job) -> Result<(), &'static str> {
    if !rp_kernel_os::shell_threads_on() {
        return Err("the shell's threads aren't on");
    }
    let (Some(m), Some(w), Some(r), Some(p)) = (
        ShellMutex::new(),
        ShellEvent::new(),
        ShellEvent::new(),
        ShellEvent::new(),
    ) else {
        return Err("no events for storage's lock");
    };
    if LENT.put(None).is_err() {
        crash(format_args!("storage started twice"));
    }
    LENT.attach(m);
    STATE.with(|s| s.0 = Some(job));
    EVENTS.with(|e| *e = Some((w, r, p)));
    rp_kernel_os::shell_spawn(
        PRIORITY,
        worker,
        0,
        stack,
        // its hosts (O5 P6b): the card's alone
        1 << rp_hal_pxa27x::hosts::Host::Storage as u8,
    )
    .map(|_| ())
    .ok_or("no thread for storage")
}

/// Whether the worker runs (else the loop reads for itself).
#[must_use]
pub fn on() -> bool {
    EVENTS.with(|e| e.is_some())
}

/// `sleep` (until the loop's wake at `until`, ticks) with `card` (and a
/// program read ahead, if any) lent to the worker, both given back after
/// (waiting at most for the piece the worker is reading).
pub fn lent(
    card: &'static mut Slot,
    ahead: Option<Ahead>,
    until: u32,
    sleep: impl FnOnce(),
) -> (&'static mut Slot, Option<Ahead>) {
    let Some((wake, _, _)) = EVENTS.with(|e| *e) else {
        sleep();
        return (card, ahead);
    };
    CLOCK.with(|c| c.0 = until);
    LENT.with(|l| *l = Some((card, ahead)));
    STATS.with(|s| s[0] = s[0].wrapping_add(1));
    // less urgent than the loop: it runs once the loop sleeps
    wake.set();
    sleep();
    let t0 = rt::ticks();
    let back = LENT.with(Option::take).flatten();
    let waited = rt::ticks().wrapping_sub(t0);
    // a take that found the worker mid-piece waited for it (a free lock
    // takes a few microseconds)
    if waited > 13 * 20 / 4 {
        STATS.with(|s| {
            s[2] = s[2].wrapping_add(1);
            s[3] = s[3].max(waited);
        });
        // K9: a wait over 2 ms named, with what the worker knew when it
        // started the piece
        if waited > 13 * 2000 / 4 {
            let (kind, left, est) = PIECE.with(|p| *p);
            let _ = core::fmt::Write::write_fmt(
                &mut rp_hal_x51v::devices::RunLog,
                format_args!(
                    "storage: the loop waited {} us for the worker's {} piece (started with {} us of the sleep left, its estimate {} us)\n",
                    waited / 13 * 4,
                    match kind {
                        1 => "program",
                        2 => "song",
                        3 => "card log",
                        _ => "other",
                    },
                    left / 13 * 4,
                    est / 13 * 4
                ),
            );
        }
    }
    match back {
        Some(c) => c,
        None => crash(format_args!("the card wasn't given back")),
    }
}

/// The worker parked (a game is next: the shell's RAM, its stack with
/// it, is frozen until [`resume`]); whether it is. The loop waits for its
/// answer (the worker is less urgent: it runs only while the loop waits).
pub fn park() -> bool {
    let Some((wake, _, parked)) = EVENTS.with(|e| *e) else {
        return true;
    };
    STATE.with(|s| s.1 = true);
    wake.set();
    let _ = parked.wait(Some(rt::ticks().wrapping_add(50 * 3250)));
    STATE.with(|s| s.2)
}

/// The worker back from a park.
pub fn resume() {
    let Some((_, resume, _)) = EVENTS.with(|e| *e) else {
        return;
    };
    STATE.with(|s| s.1 = false);
    resume.set();
}

/// Lends, pieces read in them, takes that waited for a piece, the longest
/// such wait (us), pieces put off as too long for the time left, the
/// worker's wakes, and wakes that found the card taken back, for the run
/// log.
#[must_use]
pub fn counts() -> [u32; 7] {
    let mut s = STATS.with(|s| *s);
    s[3] = s[3] / 13 * 4;
    s
}

/// Reads rest while the card's data comes ([`rest`]): in the sound's cost run
/// and the drivers' test, off elsewhere until the X51v has read right so.
pub const RESTS: bool = option_env!("RP_TODAY_SD_REST").is_some()
    || option_env!("RP_SOUND_COST").is_some()
    || option_env!("RP_TODAY_DRIVERS").is_some();

/// Never set: what [`rest`] waits on, until its time.
static NEVER: rt::Global<Option<ShellEvent>> = rt::Global::new(None);
/// The rests and their time (ticks), for the run log.
static RESTED: rt::Global<[u32; 2]> = rt::Global::new([0; 2]);

/// The calling thread rests `us` while the controller moves its blocks
/// (`rp_drv_pxa_mmc::PxaMmc::set_rest`): the others run, or the core sleeps.
/// At once back where nothing can wait: before the shell's threads are on, or
/// with interrupts off.
///
/// The card keeps its one owner: the read's caller holds it, so whoever runs
/// meanwhile finds none ([`LENT`] empty, or its lock taken), and the card
/// log's own writes stopped when the OS took the controller.
#[inline(never)]
pub fn rest(us: u32) {
    if !rp_kernel_os::shell_threads_on() || !rt::irqs_enabled_now() {
        return;
    }
    let Some(never) = NEVER.with(|n| {
        if n.is_none() {
            *n = ShellEvent::new();
        }
        *n
    }) else {
        return;
    };
    let t0 = rt::ticks();
    let _ = never.wait(Some(t0.wrapping_add(us * 13 / 4)));
    let took = rt::ticks().wrapping_sub(t0);
    RESTED.with(|r| *r = [r[0].wrapping_add(1), r[1].wrapping_add(took)]);
}

/// Reads' rests so far, and their time in ms.
#[must_use]
pub fn rested() -> (u32, u32) {
    let r = RESTED.with(|r| *r);
    (r[0], r[1] / 3_250)
}

extern "C" fn worker(_: usize) -> ! {
    let Some((wake, resume, parked)) = EVENTS.with(|e| *e) else {
        crash(format_args!("storage's worker without its events"))
    };
    loop {
        if STATE.with(|s| s.1) {
            STATE.with(|s| s.2 = true);
            parked.set();
            let _ = resume.wait(None);
            STATE.with(|s| s.2 = false);
            continue;
        }
        // O5 P6: the last pieces done: the card's host closed
        rp_hal_pxa27x::hosts::close();
        // (the voltage's check alone: never in a kit)
        if let Some(ticks) = crate::image::holds_card() {
            // (every sleep of the loop's wakes this: one wait was over after a
            // single pass, not the ten seconds asked for, 2026-12-28)
            let t0 = rt::ticks();
            while rt::ticks().wrapping_sub(t0) < ticks {
                let _ = wake.wait(Some(t0.wrapping_add(ticks)));
            }
            rp_hal_pxa27x::hosts::close();
            crate::image::card_let_go(rt::ticks().wrapping_sub(t0));
        }
        // (untimed while the OS is calm: every sleep of the loop's wakes this)
        let look = (!crate::image::calm() || crate::image::hold_due())
            .then(|| rt::ticks().wrapping_add(200 * 3250));
        let woke = wake.wait(look);
        STATS.with(|s| s[5] = s[5].wrapping_add(u32::from(woke)));
        let Some(job) = STATE.with(|s| s.0) else {
            continue;
        };
        // pieces until the job is done, the loop takes the card back, the
        // next piece wouldn't fit before the loop's wake, or a park is asked
        while !STATE.with(|s| s.1) {
            let (until, est) = CLOCK.with(|c| *c);
            if (until.wrapping_sub(rt::ticks()) as i32) <= est as i32 {
                // put off: the estimate shrinks an eighth anyway, or one
                // slow piece (a first mount, a preemption) kept it too long
                // for any sleep for good (emu-today-sound: 3,817 of 3,913
                // lends put off, the cache left low, the speaker dry 720 ms)
                STATS.with(|s| s[4] = s[4].wrapping_add(1));
                CLOCK.with(|c| c.1 -= c.1 / 8);
                break;
            }
            let t0 = rt::ticks();
            // (never below none: the loop due already read as 22 minutes of
            // sleep left, and a piece was sized to it, card log 0131)
            let left = (until.wrapping_sub(t0) as i32).max(0) as u32;
            PIECE.with(|p| *p = (0, left, est));
            // O5 P6b (R847): a piece is a guarded unit of work: a fault in
            // the card's driver (or, strict, a touch outside its host) ends
            // the piece, never the OS; the card handed back to the loop,
            // whose next read finds the error and sets the card up again
            let more = match LENT.with_guarded(|l| match l.as_mut() {
                Some((slot, ahead)) => {
                    STATS.with(|s| s[1] = s[1].wrapping_add(1));
                    job(slot, ahead, left)
                }
                None => {
                    STATS.with(|s| s[6] = s[6].wrapping_add(1));
                    false
                }
            }) {
                Some(Some(more)) => more,
                Some(None) => {
                    let (kind, pc) = rt::guarded_fault();
                    FAULTED.with(|f| *f = (f.0.wrapping_add(1), Some((kind, pc))));
                    false
                }
                None => false,
            };
            let took = rt::ticks().wrapping_sub(t0);
            CLOCK.with(|c| c.1 = took.max(c.1 - c.1 / 8));
            let kind = PIECE.with(|p| p.0);
            if (1..=3).contains(&kind) {
                BY_CLASS.with(|b| {
                    let k = &mut b[usize::from(kind - 1)];
                    k[0] = k[0].wrapping_add(1);
                    k[1] = k[1].wrapping_add(took);
                    k[2] = k[2].max(took);
                });
            }
            if !more {
                break;
            }
        }
    }
}
