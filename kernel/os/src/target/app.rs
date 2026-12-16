//! An app's code in user mode on the shell's own thread (O5 P2 and P3,
//! docs/design/app-processes.md, ADR-0016's migrating call): what it may
//! write is its own memory and what the shell hands it; a write anywhere
//! else, a device touched or a bad instruction ends the call, not the OS.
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
use rp_hal_user::{SYS_EXIT, SYS_RETURN};
use rp_kernel_mm::arm::Ap;
use rp_kernel_mm::layout;

/// The call under way: the thread it runs on, and whether it faulted.
static CALL: Global<(Option<usize>, bool)> = Global::new((None, false));

/// The address of the last app's fault (what it touched), for the log.
static TOUCHED: Global<u32> = Global::new(0);

/// Whether the apps' rights are set up ([`apps_wall`]).
static WALL: Global<bool> = Global::new(false);

/// How many parts of memory may be writable by apps at once.
const PARTS: usize = 16;

/// What apps may write now: each part's start and length in bytes, to set
/// again after a game.
static WRITABLE: Global<[(u32, u32); PARTS]> = Global::new([(0, 0); PARTS]);

/// Every RAM page readable by an app and none writable, but what
/// [`app_may_write`] then names. Call it once the shell's memory is laid
/// out ([`super::give_back`]). Reading stays open in this step (P3 closes
/// it): the rights stop an app's fault from spreading, not yet its eyes.
///
/// # Errors
/// No memory for a page table.
#[optimize(size)]
pub fn apps_wall() -> Result<(), &'static str> {
    rights(layout::RAM_PHYS, layout::RAM_SIZE, Ap::UserRead)?;
    for (at, len) in WRITABLE.with(|w| *w) {
        if len > 0 {
            rights(at, len, Ap::UserWrite)?;
        }
    }
    WALL.with(|w| *w = true);
    Ok(())
}

/// The rights as they are without apps: no RAM reachable from user mode (a
/// game has its own pages, never the kernel's). [`apps_wall`] and the
/// writable parts are set again after. Whether they were up.
pub(super) fn apps_wall_down() -> bool {
    let up = WALL.with(|w| core::mem::replace(w, false));
    if up {
        // (whole megabytes: nothing to split, so nothing to fail)
        let _ = rights(layout::RAM_PHYS, layout::RAM_SIZE, Ap::Kernel);
    }
    up
}

/// `memory` (whole pages of RAM) writable by the app called next, or not
/// any more.
///
/// # Errors
/// Not whole pages of RAM, the wall down, no memory for a page table, or
/// [`PARTS`] parts out already.
#[optimize(size)]
pub fn app_may_write(memory: core::ops::Range<usize>, yes: bool) -> Result<(), &'static str> {
    let ram = layout::RAM_PHYS as usize..(layout::RAM_PHYS + layout::RAM_SIZE) as usize;
    if memory.start < ram.start || memory.end > ram.end || memory.start > memory.end {
        return Err("not RAM");
    }
    if !WALL.with(|w| *w) {
        return Err("the wall is down");
    }
    let part = (memory.start as u32, memory.len() as u32);
    // (the part itself to take back, an empty place to give)
    let find = if yes { (0, 0) } else { part };
    let put = if yes { part } else { (0, 0) };
    let held = WRITABLE.with(|w| {
        (!yes || !w.contains(&part))
            .then(|| w.iter_mut().find(|p| **p == find))
            .flatten()
            .map(|p| *p = put)
    });
    if held.is_none() {
        return Err(if yes { "no place for it" } else { "not given" });
    }
    let ap = if yes { Ap::UserWrite } else { Ap::UserRead };
    rights(part.0, part.1, ap)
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
/// top at `sp`), in user mode on the shell's thread; whether it came back
/// by its system call. `false`: it faulted, or this isn't the shell's loop
/// (`rt::guarded_fault` and [`app_touched`] say where). The interrupts, and
/// any more urgent thread, cut in as they do into the shell.
#[inline(never)]
pub fn call_app(entry: u32, sp: u32, args: [u32; 4]) -> bool {
    let Some(me) = super::game::shell_running() else {
        return false;
    };
    if !WALL.with(|w| *w) {
        return false;
    }
    // (apps' calls don't nest: one still recorded was left by a fault an
    // outer `guarded` caught)
    if CALL.with(|c| c.0.is_some()) {
        user::forget_call(me);
    }
    CALL.with(|c| *c = (Some(me), false));
    let back = rt::guarded(&mut || {
        let _ = user::call_user(me, entry, sp, args);
    });
    if !back {
        user::forget_call(me);
    }
    let faulted = CALL.with(|c| core::mem::replace(c, (None, false))).1;
    back && !faulted
}

/// What the last app to fault had touched.
#[must_use]
pub fn app_touched() -> u32 {
    TOUCHED.with(|t| *t)
}

/// An app's system call, if it is one: it comes back ([`SYS_RETURN`]), or
/// gives up ([`SYS_EXIT`], its panic). It has no other: a game's calls
/// (the card's DMA, the clocks) are refused.
pub(super) fn on_syscall(f: &mut Frame) -> bool {
    let Some(me) = CALL.with(|c| c.0) else {
        return false;
    };
    match f.number() {
        SYS_RETURN => user::resume_call(me, 0),
        SYS_EXIT => fail(me, rt::Fault::Undefined, f.pc, 0),
        _ => f.set_result(u32::MAX),
    }
    true
}

/// A fault in user mode, when an app's: its call ends here (never returns).
pub(super) fn on_fault(f: &mut Frame, kind: rt::Fault, addr: u32) {
    if let Some(me) = CALL.with(|c| c.0) {
        fail(me, kind, f.pc, addr);
    }
}

fn fail(me: usize, kind: rt::Fault, pc: u32, addr: u32) {
    rt::note_guarded_fault(kind, pc);
    TOUCHED.with(|t| *t = addr);
    CALL.with(|c| c.1 = true);
    user::resume_call(me, 0);
}
