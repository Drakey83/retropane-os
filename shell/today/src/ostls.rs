//! K12b: TLS under Music's station (`https://`), on its own thread in the
//! loop's sleeps: the station ([`crate::osradio`]) only moves bytes
//! ([`rp_tls::relay`], tested on the PC against OpenSSL), this worker does
//! the keys, the certificates and the records, less urgent than the loop,
//! so a frame or a sound block never waits for them.
//!
//! The one part of the OS with a heap: [`HEAP`], a fixed piece only this
//! thread takes from, so no server can take the OS's RAM.

extern crate alloc;

use alloc::sync::Arc;

use rp_hal_pxa27x::{heap::Arena, rt, thread as rt_thread};
use rp_hal_x51v::devices::RunLog;
use rp_image::crash;
use rp_kernel_os::ShellEvent;
use rp_player::stream::{Broken, Tunnel};
use rp_tls::client::{Bufs, Fault, ROOTS, config};
use rp_tls::relay::{End, Relay, Share, serve};

/// The heap (words): 104 KB, the most a hostile server makes a connection
/// hold measured under it (lib/tls tests/heap.rs).
pub const HEAP: usize = 104 * 1024 / 4;
/// The worker's stack (words): 15,688 B its most in a connection with
/// radio.plaza.one on the X51v (2026-12-16, [`deepest`] in the run log); the
/// compiler's own count sees 11 KB, rustls's calls being through pointers.
pub const STACK_WORDS: usize = 8_192;
/// Less urgent than the loop and than storage's worker (95).
const PRIORITY: u8 = 96;
const _: () = assert!(rp_kernel_os::shell_background_ok(PRIORITY));

#[global_allocator]
static ARENA: Arena = Arena::new();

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
static RNG: rt::Global<Option<rp_crypto::drbg::Generator>> = rt::Global::new(None);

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

#[derive(Debug)]
struct Sys;

impl rp_tls::SecureRandom for Sys {
    fn fill(&self, b: &mut [u8]) -> Result<(), rp_tls::GetRandomFailed> {
        RNG.with(|g| match g.as_mut() {
            Some(g) => {
                g.fill(b);
                Ok(())
            }
            None => Err(rp_tls::GetRandomFailed),
        })
    }
}

impl rp_tls::TimeProvider for Sys {
    fn current_time(&self) -> Option<rp_tls::UnixTime> {
        let (zero, now) = TIME.with(|t| *t);
        let s = u64::try_from(zero? + (now / 1000) as i64).ok()?;
        Some(rp_tls::UnixTime::since_unix_epoch(
            core::time::Duration::from_secs(s),
        ))
    }
}

/// The worker started on `stack` with `heap` as its RAM; the shell's
/// threads must be on.
///
/// # Errors
/// What is missing: `https://` stations are then refused as before.
pub fn start(stack: &'static mut [u32], heap: &'static mut [u32]) -> Result<(), &'static str> {
    if !rp_kernel_os::shell_threads_on() {
        return Err("the shell's threads aren't on");
    }
    if !ARENA.give(rp_hal_mem::words_as_doubles_mut(heap)) {
        return Err("its heap given twice");
    }
    let (Some(w), Some(r), Some(p)) = (ShellEvent::new(), ShellEvent::new(), ShellEvent::new())
    else {
        return Err("no events for it");
    };
    EVENTS.with(|e| *e = Some((w, r, p)));
    let Some(slot) = rp_kernel_os::shell_spawn(
        PRIORITY, worker, 0, stack,
        // no hosts (O5 P6b): keys and records only, the station moves bytes
        0,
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

/// `what` just done, with the most of its stack and its heap so far (R642).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn told(what: core::fmt::Arguments<'_>) {
    let _ = core::fmt::Write::write_fmt(
        &mut RunLog,
        format_args!(
            "tls: {what}; the most of its stack {} B, of its heap {} B\n",
            deepest(),
            ARENA.held().1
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

/// Until woken, parked meanwhile if asked.
fn rest() {
    let Some((wake, resume, parked)) = EVENTS.with(|e| *e) else {
        crash(format_args!("TLS's worker without its events"))
    };
    let _ = wake.wait(Some(rt::ticks().wrapping_add(200 * 3_250)));
    while PARK.with(|s| s.0) {
        PARK.with(|s| s.1 = true);
        parked.set();
        let _ = resume.wait(None);
        PARK.with(|s| s.1 = false);
    }
}

/// The client's settings and buffers, made once; out of [`worker`], so their
/// making's frame is gone before a connection runs.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
fn make() -> Option<(Arc<rp_tls::client::ClientConfig>, Bufs)> {
    config(&Sys, Arc::new(Sys), &ROOTS).map(|c| (c, Bufs::new()))
}

extern "C" fn worker(_: usize) -> ! {
    // Nothing is made until the first station asks (most runs never do).
    let mut made = None;
    loop {
        rest();
        if !Os.with(|r| r.asked()) {
            continue;
        }
        let t0 = rt::ticks();
        if made.is_none() {
            made = make();
            told(format_args!("its settings made"));
        }
        let Some((c, b)) = made.as_mut() else {
            crash(format_args!("TLS's roots don't read"))
        };
        let mut up = false;
        serve(
            &Os,
            c,
            b,
            |seed| RNG.with(|g| *g = Some(rp_crypto::drbg::Generator::new(seed))),
            || {
                if !up && Os.with(|r| r.up()) {
                    up = true;
                    told(format_args!(
                        "the server proved its name in {} ms (the network's time with it)",
                        rt::ticks().wrapping_sub(t0) / 3_250
                    ));
                }
                rest();
            },
        );
        if let Some(f) = Os.with(|r| r.over()) {
            told(format_args!("over, {f:?}"));
        }
    }
}
