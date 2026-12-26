//! An app's code in user mode on the shell's own thread (O5 P2 and P3,
//! docs/design/app-processes.md, ADR-0016's migrating call): all it can
//! reach is its own memory, the OS's code and constants, and what the shell
//! hands it; a read or a write anywhere else, a device touched or a bad
//! instruction ends the call, not the OS.
//!
//! Rule 0: Windows CE switched address spaces and mapped pointers by hand
//! on each call, and let any process write any other; a desktop OS gives
//! each process its own map, whose second address for a shared page needs
//! cache work on this CPU each time it changes hands. Ours keeps one map
//! and one address for everything and changes only the rights: no cache or
//! TLB work on a call, about two exceptions' cost.

use super::{FRAMES, KERNEL, Mem, TABLES, XscaleMmu};
use rp_hal_pxa27x::rt::{self, Global};
use rp_hal_pxa27x::user::{self, Frame};
use rp_hal_user::{SYS_APP, SYS_EXIT, SYS_RETURN};
use rp_kernel_mm::arm::Ap;
use rp_kernel_mm::layout;

/// The calls under way (os-slim F5: the shell's loop and its sound thread
/// may each be in one, the sound thread's cutting into the loop's): per
/// thread slot, whether it is in a call and whether that call faulted.
/// Slots past [`CALLERS`] make none.
static CALL: Global<[(bool, bool); CALLERS]> = Global::new([(false, false); CALLERS]);

/// The thread slots that may call an app: the shell's loop and its helper
/// threads, numbered as the guarded calls' ([`rt::GUARD_THREADS`]).
const CALLERS: usize = rt::GUARD_THREADS;

/// The running thread's slot, if it is in an app's call.
fn caller() -> Option<usize> {
    let me = super::game::shell_thread_running()?;
    CALL.with(|c| c.get(me).is_some_and(|c| c.0)).then_some(me)
}

/// What answers each calling thread's requests.
static ASKS: [user::Answerer; CALLERS] = [const { user::Answerer::new() }; CALLERS];

/// The address of the last app's fault (what it touched), for the log.
static TOUCHED: Global<u32> = Global::new(0);

/// Whether the apps' rights are set up ([`apps_wall`]).
static WALL: Global<bool> = Global::new(false);

/// How many parts of memory apps may reach at once.
const PARTS: usize = 24;

/// What an app may do with a part of memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Right {
    /// Read it (and run it, code).
    Read,
    /// Read and change it.
    Write,
}

/// What apps may reach now: each part's start, length in bytes and right,
/// to set again after a game.
static OPEN: Global<[(u32, u32, Right); PARTS]> = Global::new([(0, 0, Right::Read); PARTS]);

/// No RAM page within an app's reach, but what [`app_may`] then opens: not
/// to be changed, nor read. Call it once the shell's memory is laid out
/// ([`super::give_back`]).
///
/// # Errors
/// No memory for a page table.
#[optimize(size)]
pub fn apps_wall() -> Result<(), &'static str> {
    rights(layout::RAM_PHYS, layout::RAM_SIZE, Ap::Kernel)?;
    for (at, len, right) in OPEN.with(|w| *w) {
        if len > 0 {
            rights(at, len, ap(right))?;
        }
    }
    WALL.with(|w| *w = true);
    Ok(())
}

const fn ap(right: Right) -> Ap {
    match right {
        Right::Read => Ap::UserRead,
        Right::Write => Ap::UserWrite,
    }
}

/// The rights as they are without apps: no RAM reachable from user mode (a
/// game has its own pages, never the kernel's). [`apps_wall`] and the open
/// parts are set again after. Whether they were up.
pub(super) fn apps_wall_down() -> bool {
    let up = WALL.with(|w| core::mem::replace(w, false));
    if up {
        // (whole megabytes: nothing to split, so nothing to fail)
        let _ = rights(layout::RAM_PHYS, layout::RAM_SIZE, Ap::Kernel);
        for (at, len, _) in OPEN.with(|w| *w) {
            if len > 0 && in_room(at as usize) {
                let _ = rights(at, len, Ap::Kernel);
            }
        }
    }
    up
}

/// Whether `at` is in an app's room ([`super::room_at`]).
fn in_room(at: usize) -> bool {
    super::ROOMS_AT.contains(&at)
}

/// `memory` (whole pages of RAM, or of one open room) within the reach of the app called next,
/// or, `None`, not any more.
///
/// # Errors
/// Not whole pages of RAM, the wall down, no memory for a page table, or
/// [`PARTS`] parts out already.
#[optimize(size)]
pub fn app_may(memory: core::ops::Range<usize>, right: Option<Right>) -> Result<(), &'static str> {
    let ram = layout::RAM_PHYS as usize..(layout::RAM_PHYS + layout::RAM_SIZE) as usize;
    let there = if in_room(memory.start) {
        let off = memory.start % super::ROOM;
        let n = (memory.start - super::ROOMS_AT.start) / super::ROOM;
        off + memory.len() <= super::room_len(n)
    } else {
        memory.start >= ram.start && memory.end <= ram.end
    };
    if !there || memory.start > memory.end {
        return Err("not RAM");
    }
    if !WALL.with(|w| *w) {
        return Err("the wall is down");
    }
    let (at, len) = (memory.start as u32, memory.len() as u32);
    if len == 0 {
        return Ok(());
    }
    // (the part itself, else, to open it, an empty place)
    let held = OPEN.with(|w| {
        let k = w
            .iter()
            .position(|p| (p.0, p.1) == (at, len))
            .or_else(|| right.and_then(|_| w.iter().position(|p| p.1 == 0)))?;
        w[k] = right.map_or((0, 0, Right::Read), |r| (at, len, r));
        Some(())
    });
    if held.is_none() {
        return Err(if right.is_some() {
            "no place for it"
        } else {
            "not given"
        });
    }
    rights(at, len, right.map_or(Ap::Kernel, ap))
}

/// The OS's own code and constants, whole pages: what an app may read of
/// the image (its fonts, its colors), and nothing that changes.
pub use rt::code_and_constants;

/// Whether the app may do `right` with the `len` bytes at `at`, in one
/// part open to it.
fn reaches(at: u32, len: usize, right: Right) -> bool {
    OPEN.with(|w| {
        w.iter().any(|&(from, n, r)| {
            let off = at.wrapping_sub(from) as usize;
            (r == right || r == Right::Write) && off < n as usize && len <= n as usize - off
        })
    })
}

/// The calling app's own bytes at `at` copied into `to`; `false`, and
/// nothing copied, when it may not read them itself.
#[must_use]
pub fn app_copy_in(at: u32, to: &mut [u8]) -> bool {
    let ok = reaches(at, to.len(), Right::Read);
    if ok {
        user::copy_in(at, to);
    }
    ok
}

/// `from` copied to the calling app's own bytes at `at`; `false`, and
/// nothing copied, when it may not change them itself.
#[must_use]
pub fn app_copy_out(from: &[u8], at: u32) -> bool {
    let ok = reaches(at, from.len(), Right::Write);
    if ok {
        user::copy_out(from, at);
    }
    ok
}

#[inline(never)]
#[optimize(size)]
fn rights(at: u32, len: u32, ap: Ap) -> Result<(), &'static str> {
    KERNEL.with(|k| {
        FRAMES.with(|frames| {
            TABLES.with(|t| {
                t.protect_exact(&mut Mem { k }, frames, &mut XscaleMmu, at, len, ap)
                    .map(|_| ())
                    .map_err(|e| e.name())
            })
        })
    })
}

/// Runs an app's `entry` with `args` in `r0`-`r3` on its own stack (its
/// top at `sp`), in user mode on the calling thread (the shell's loop, or
/// a thread the shell spawned: its sound thread calls the decoders,
/// os-slim F5); whether it came back
/// by its system call. `false`: it faulted, or this isn't the shell's
/// (`rt::guarded_fault` and [`app_touched`] say where). The interrupts, and
/// any more urgent thread, cut in as they do into the shell. Its requests
/// meanwhile ([`SYS_APP`]) are answered by `asks`, on this stack: the
/// request's number and its three words; `u32::MAX` refuses.
#[inline(never)]
pub fn call_app(entry: u32, sp: u32, args: [u32; 4], asks: &mut user::Answer<'_>) -> bool {
    let Some(me) = super::game::shell_thread_running().filter(|&me| me < CALLERS) else {
        return false;
    };
    if !WALL.with(|w| *w) {
        return false;
    }
    // (a thread's calls don't nest: one still recorded was left by a
    // fault an outer `guarded` caught)
    if CALL.with(|c| c[me].0) {
        user::forget_call(me);
    }
    CALL.with(|c| c[me] = (true, false));
    let held = super::game::holds();
    let back = ASKS[me].during(asks, || {
        rt::guarded(&mut || {
            let _ = user::call_user(me, entry, sp, args);
        })
    });
    if !back {
        user::forget_call(me);
        // (a fault in the shell's own answer to a request)
        super::game::let_go(held);
    }
    let faulted = CALL
        .with(|c| core::mem::replace(&mut c[me], (false, false)))
        .1;
    back && !faulted
}

/// What the last app to fault had touched.
#[must_use]
pub fn app_touched() -> u32 {
    TOUCHED.with(|t| *t)
}

/// An app's system call, if it is one: it comes back ([`SYS_RETURN`]),
/// gives up ([`SYS_EXIT`], its panic), or asks for something of its own
/// ([`SYS_APP`]). It has no other: a game's calls (the card's DMA, the
/// clocks) are refused.
pub(super) fn on_syscall(f: &mut Frame) -> bool {
    let Some(me) = caller() else {
        return false;
    };
    match f.number() {
        SYS_RETURN => user::resume_call(me, 0),
        SYS_EXIT => fail(me, rt::Fault::Undefined, f.pc, 0),
        SYS_APP => {
            let r = ASKS[me].ask(f.arg(0), [f.arg(1), f.arg(2), f.arg(3)]);
            f.set_result(r.unwrap_or(u32::MAX));
        }
        _ => f.set_result(u32::MAX),
    }
    true
}

/// A fault in user mode, when an app's: its call ends here (never returns).
pub(super) fn end_app_call(f: &mut Frame, kind: rt::Fault, addr: u32) {
    if let Some(me) = caller() {
        fail(me, kind, f.pc, addr);
    }
}

fn fail(me: usize, kind: rt::Fault, pc: u32, addr: u32) {
    rt::note_guarded_fault(kind, pc);
    TOUCHED.with(|t| *t = addr);
    CALL.with(|c| c[me].1 = true);
    user::resume_call(me, 0);
}
