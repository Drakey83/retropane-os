//! K12b: TLS under Music's station (`https://`), on its own thread in the
//! loop's sleeps: the station ([`crate::osradio`]) only moves bytes
//! ([`rp_tls_relay::relay`], tested on the PC against OpenSSL), this worker
//! has the keys, the certificates and the records done, less urgent than
//! the loop, so a frame or a sound block never waits for them.
//!
//! os-slim F6: the work itself is a program of its own (`rp-tls-program`,
//! rustls and its heap out of the image and the RAM pool), held by the
//! shell while a station is on `https://` (`image::held::TLS`): this thread
//! calls it once a pass and answers its requests on the relay, and rests
//! between passes, so the program never blocks and a game's park finds
//! the thread between calls.

use rp_hal_pxa27x::{rt, thread as rt_thread};
use rp_hal_x51v::devices::RunLog;
use rp_image::crash;
use rp_kernel_os::ShellEvent;
use rp_player::stream::{Broken, Tunnel};
use rp_tls_relay::call::{self as tls, Answering};
use rp_tls_relay::relay::{End, Fault, Relay, Share};

use crate::image::held::{Copies, TLS};

/// The worker's stack (words): its answering only (the program runs on
/// its own, in its room); measured as [`deepest`] in the run log.
pub const STACK_WORDS: usize = 4_096;
/// Less urgent than the loop and than storage's worker (95).
const PRIORITY: u8 = 96;
const _: () = assert!(rp_kernel_os::shell_background_ok(PRIORITY));

/// What the station and the worker share, in the RAM pool ([`give`]).
static RELAY: rt::Global<Option<&'static mut Relay>> = rt::Global::new(None);
/// The worker's thread ([`deepest`]).
static SLOT: rt::Global<Option<usize>> = rt::Global::new(None);
/// The worker's wake, its resume after a park, its "parked" answer.
static EVENTS: rt::Global<Option<(ShellEvent, ShellEvent, ShellEvent)>> = rt::Global::new(None);
/// A park asked, and the worker parked.
static PARK: rt::Global<(bool, bool)> = rt::Global::new((false, false));
/// The time: UTC at the OS's start (seconds), and the loop's clock (ms).
static TIME: rt::Global<(Option<i64>, u64)> = rt::Global::new((None, 0));

/// Connections a fault ended (O5 P6b), and the last one's kind and pc.
static FAULTED: rt::Global<(u32, Option<(rt::Fault, u32)>)> = rt::Global::new((0, None));

/// [`FAULTED`], for the run log.
pub fn faulted() -> (u32, Option<(rt::Fault, u32)>) {
    FAULTED.with(|f| *f)
}

/// The relay made in `at` (`crate::osradio::give`, before either side runs).
pub fn give(at: &'static mut core::mem::MaybeUninit<Relay>) {
    let r = at.write(Relay::new());
    RELAY.with(|k| *k = Some(r));
}

/// The OS's side of the relay.
pub struct Os;

impl Share for Os {
    fn with<R>(&self, f: impl FnOnce(&mut Relay) -> R) -> R {
        RELAY.with(|r| match r.as_deref_mut() {
            Some(r) => f(r),
            None => panic!("the relay's room"),
        })
    }
    fn wake(&self) {
        if let Some((w, _, _)) = EVENTS.with(|e| *e) {
            w.set();
        }
    }
}

/// The station's tunnel.
pub struct Line(End<Os>);

impl Line {
    /// Not connected.
    pub const fn new() -> Self {
        Self(End::new(Os))
    }
}

const fn broken(f: Fault) -> Broken {
    match f {
        Fault::Untrusted => Broken::Untrusted,
        Fault::Broken => Broken::Lost,
    }
}

impl Tunnel for Line {
    fn able(&self) -> bool {
        EVENTS.with(|e| e.is_some())
    }
    fn start(&mut self, host: &str, seed: [u8; 32]) -> bool {
        self.able() && self.0.start(host, seed)
    }
    fn stop(&mut self) {
        self.0.stop();
    }
    fn to_send(&mut self) -> &[u8] {
        self.0.to_send()
    }
    fn sent(&mut self, n: usize) {
        self.0.sent(n);
    }
    fn room(&mut self) -> &mut [u8] {
        self.0.room()
    }
    fn received(&mut self, n: usize) -> Result<(), Broken> {
        self.0.received(n).map_err(broken)
    }
    fn write(&mut self, data: &[u8]) -> Result<bool, Broken> {
        self.0.write(data).map_err(broken)
    }
    fn read(&mut self, out: &mut [u8]) -> Result<usize, Broken> {
        self.0.read(out).map_err(broken)
    }
}

/// The date known: UTC at the loop's clock 0 (seconds).
pub fn utc(at_zero: i64) {
    TIME.with(|t| t.0 = Some(at_zero));
}

/// The loop's clock (ms), kept for the certificates' dates.
pub fn tick(now: u64) {
    TIME.with(|t| t.1 = now);
}

/// UTC now (seconds), once the date is known.
pub(crate) fn utc_now() -> Option<u64> {
    let (zero, now) = TIME.with(|t| *t);
    u64::try_from(zero? + (now / 1000) as i64).ok()
}

/// Whether a connection is asked for (the loop holds the program while
/// one is).
pub fn busy() -> bool {
    RELAY.with(|r| r.as_deref().is_some_and(Relay::asked))
}

/// The worker started on `stack`; the shell's threads must be on.
///
/// # Errors
/// What is missing: `https://` stations are then refused as before.
pub fn start(stack: &'static mut [u32]) -> Result<(), &'static str> {
    if !rp_kernel_os::shell_threads_on() {
        return Err("the shell's threads aren't on");
    }
    let (Some(w), Some(r), Some(p)) = (ShellEvent::new(), ShellEvent::new(), ShellEvent::new())
    else {
        return Err("no events for it");
    };
    EVENTS.with(|e| *e = Some((w, r, p)));
    let Some(slot) = rp_kernel_os::shell_spawn(
        PRIORITY,
        worker,
        0,
        stack,
        // no device's host (O5 P6b): the station moves the bytes; the
        // program's domain, opened for each of its calls
        1 << rp_hal_pxa27x::hosts::Host::Program as u8,
    ) else {
        EVENTS.with(|e| *e = None);
        return Err("no thread for it");
    };
    SLOT.with(|s| *s = Some(slot));
    Ok(())
}

/// The most of its stack the worker ever used (bytes).
fn deepest() -> usize {
    SLOT.with(|s| *s)
        .and_then(|s| rt_thread::stack_free_words(s, STACK_WORDS))
        .map_or(0, |free| (STACK_WORDS - free) * 4)
}

/// `what` just done, with the most of its stack and the program's heap so
/// far (R642).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn told(what: core::fmt::Arguments<'_>, heap: u32) {
    let _ = core::fmt::Write::write_fmt(
        &mut RunLog,
        format_args!(
            "tls: {what}; the most of its stack {} B, of its heap {heap} B\n",
            deepest(),
        ),
    );
}

/// The worker parked before a game (see [`crate::storage::park`]): a
/// signature's check under way ends first, at most a second.
pub fn park() -> bool {
    let Some((wake, _, parked)) = EVENTS.with(|e| *e) else {
        return true;
    };
    PARK.with(|s| s.0 = true);
    wake.set();
    let _ = parked.wait(Some(rt::ticks().wrapping_add(1_000 * 3_250)));
    PARK.with(|s| s.1)
}

/// The worker back from a park.
pub fn resume() {
    if let Some((_, resume, _)) = EVENTS.with(|e| *e) {
        PARK.with(|s| s.0 = false);
        resume.set();
    }
}

/// Until woken, parked meanwhile if asked. A look every 200 ms only while a
/// connection is asked for (its program may still be loading): starting and
/// stopping one both wake it, and a look with none asked for cut the loop's
/// sleep short 5 times a second (R659).
fn rest() {
    let Some((wake, resume, parked)) = EVENTS.with(|e| *e) else {
        crash(format_args!("TLS's worker without its events"))
    };
    let look = busy().then(|| rt::ticks().wrapping_add(200 * 3_250));
    let _ = wake.wait(look);
    while PARK.with(|s| s.0) {
        PARK.with(|s| s.1 = true);
        parked.set();
        let _ = resume.wait(None);
        PARK.with(|s| s.1 = false);
    }
}

/// One pass of the program: its pass's answer and the most heap it has
/// held; `None` when it is not open, faulted, or its answer isn't one.
fn pass(answering: &mut Answering) -> Option<(u32, u32)> {
    let mut said = None;
    let ok = TLS.call(|o| {
        rp_kernel_os::call_app(o.serve, o.sp, [o.record, 0, 0, 0], &mut |op, w| {
            answering.answer(&Os, utc_now(), &mut Copies(o.area), op, w)
        }) && {
            said = tls::said(&mut Copies(o.area))
                .filter(|&(p, _)| matches!(p, tls::MOVED | tls::IDLE | tls::OVER));
            said.is_some()
        }
    });
    said.filter(|_| ok)
}

extern "C" fn worker(_: usize) -> ! {
    let mut heap = 0;
    // the wall check's one touch outside this thread's grants
    let mut stray = option_env!("RP_TODAY_WALL_TEST").is_some();
    loop {
        rest();
        if !stray && !Os.with(|r| r.asked()) {
            continue;
        }
        // A connection is a guarded unit, as storage's piece is: a touch
        // of a device (this thread holds none) or a fault ends it as a
        // broken one, never the OS.
        let ran = rp_kernel_os::guarded_unit(&mut || {
            if core::mem::take(&mut stray) {
                rp_hal_pxa27x::hosts::touch(0x4110_0004);
            }
            connection(&mut heap);
        });
        if !ran {
            let at = rt::guarded_fault();
            FAULTED.with(|f| *f = (f.0.wrapping_add(1), Some(at)));
            Os.with(|r| r.give_up(Fault::Broken));
        }
    }
}

/// The connection asked for, until it is over.
fn connection(heap: &mut u32) {
    // (the loop loads it while a connection is asked for; one that
    // couldn't be loaded fails the connection, as a broken one)
    if !TLS.ready() {
        if TLS.failed() {
            Os.with(|r| r.give_up(Fault::Broken));
        }
        return;
    }
    let t0 = rt::ticks();
    let (mut up, mut answering) = (false, Answering::new());
    loop {
        let Some((said, held)) = pass(&mut answering) else {
            // the program broken: the connection with it
            Os.with(|r| r.give_up(Fault::Broken));
            break;
        };
        *heap = held;
        match said {
            tls::MOVED => {}
            tls::IDLE => {
                if !up && Os.with(|r| r.up()) {
                    up = true;
                    told(
                        format_args!(
                            "the server proved its name in {} ms (the network's time with it)",
                            rt::ticks().wrapping_sub(t0) / 3_250
                        ),
                        *heap,
                    );
                }
                rest();
            }
            _ => break,
        }
    }
    if let Some(f) = Os.with(|r| r.over()) {
        told(format_args!("over, {f:?}"), *heap);
    }
}
