//! The board's handouts in Game Mode's game (`devices` in the `user`
//! build, os-build.md O4c): the same names the bare image takes, each at
//! the game's address. Device windows are the kernel's grants
//! (`rp_hal_user::grants`); RAM is the game's large region: the scratch
//! first, then the module pool to the length the kernel mapped; the CPLD's shadow table is the board page
//! the kernel copies in and out ([`rp_hal_user::BOARD_VA`]). The run log
//! is the kernel's (`SYS_LOG`); the end is the game's exit.

use core::ptr::NonNull;

use rp_hal_pxa27x::Mmio;
use rp_hal_pxa27x::devmap::va;
use rp_hal_pxa27x::rt::Global;
use rp_hal_user as sys;

use crate::{MBX_REG_OFFSET, MBX_REG_SIZE, MBX_VRAM_SIZE};

/// The CPLD's shadow table's size in words (`rp_drv_cpld::handover::WORDS`).
pub const CPLD_TABLE_WORDS: usize = 10;
/// The scratch RAM: the large region's sections' first 4 MiB (the bare
/// image's `SCRATCH_BASE`), after the runner's own image.
pub const SCRATCH_BASE: usize = sys::LARGE_SECTIONS as usize;
/// The scratch's size.
pub const SCRATCH_SIZE: usize = 4 * 1024 * 1024;
/// The module pool: after the scratch (the modules are linked for it).
pub const PORT_POOL_BASE: usize = SCRATCH_BASE + SCRATCH_SIZE;

/// The large region's mapped length from `LARGE_SECTIONS`, as the kernel
/// sized it at the game's start (the board page's `BOARD_LARGE_WORD`,
/// O4c-6b: what its free memory allowed).
fn large_len() -> usize {
    // SAFETY: the board page, mapped read and write by the kernel at
    // `BOARD_VA` for a game granted the CPLD (the runner is); a word read.
    unsafe { ((sys::BOARD_VA + 4 * sys::BOARD_LARGE_WORD) as *const u32).read_volatile() as usize }
}

/// One-owner flags, one bit a handout.
static TAKEN: Global<u32> = Global::new(0);

fn take_once(bit: u32) -> bool {
    TAKEN.with(|t| {
        let free = *t & 1 << bit == 0;
        *t |= 1 << bit;
        free
    })
}

/// The 2700G's registers and its 16 MiB of memory, once.
pub fn take_mbx() -> Option<(Mmio, &'static mut [u8])> {
    if !take_once(0) {
        return None;
    }
    mbx()
}

/// The 2700G for a crash path only, once [`take_mbx`] has handed it out.
pub fn emergency_mbx() -> Option<(Mmio, &'static mut [u8])> {
    if TAKEN.with(|t| *t & 1 == 0) {
        return None;
    }
    mbx()
}

fn mbx() -> Option<(Mmio, &'static mut [u8])> {
    let cs3 = 0x0C00_0000usize;
    let regs = NonNull::new(va(cs3 + MBX_REG_OFFSET as usize) as *mut u32)?;
    // SAFETY: the register block inside the 2700G's granted register
    // megabyte (uncached sections); the flag (or the crash path's rule)
    // keeps it to one holder.
    let regs = unsafe { Mmio::new(regs, MBX_REG_SIZE as usize) };
    // SAFETY: the 2700G's 16 MiB granted as sections at `va(cs3)`, which
    // nothing else in the game references.
    let vram =
        unsafe { core::slice::from_raw_parts_mut(va(cs3) as *mut u8, MBX_VRAM_SIZE as usize) };
    Some((regs, vram))
}

/// The CPLD's registers and its shadow table (the board page), once. The
/// bus timing is the kernel's (it set it for the OS).
pub fn take_cpld() -> Option<(Mmio, &'static mut [u32; CPLD_TABLE_WORDS])> {
    if !take_once(1) {
        return None;
    }
    let base = NonNull::new(va(0x1000_0000) as *mut u32)?;
    // SAFETY: the CPLD's 0x20-byte window in its granted page.
    let regs = unsafe { Mmio::new(base, 0x20) };
    // SAFETY: the board page the kernel mapped into the game (read and
    // write, its own frame) at `BOARD_VA`, word aligned; the flag makes
    // this the only reference.
    let table = unsafe { &mut *(sys::BOARD_VA as *mut [u32; CPLD_TABLE_WORDS]) };
    Some((regs, table))
}

/// The scratch RAM, once.
pub fn take_scratch() -> Option<&'static mut [u8]> {
    if !take_once(2) {
        return None;
    }
    // SAFETY: the large region's first 4 MiB, mapped read and write by the
    // kernel at the game's start (sections, else demand pages); the flag
    // makes this the only slice.
    Some(unsafe { core::slice::from_raw_parts_mut(SCRATCH_BASE as *mut u8, SCRATCH_SIZE) })
}

/// The module pool, once.
pub fn take_port_pool() -> Option<&'static mut [u8]> {
    if !take_once(3) {
        return None;
    }
    // The pool is the rest of what the kernel mapped (none if it mapped
    // no more than the scratch).
    let len = large_len().checked_sub(SCRATCH_SIZE)?;
    // SAFETY: the large region past the scratch, mapped by the kernel to
    // the length it wrote on the board page; the flag makes this the only
    // slice.
    Some(unsafe { core::slice::from_raw_parts_mut(PORT_POOL_BASE as *mut u8, len) })
}

/// A line's bytes kept until its end, then one `SYS_LOG` call.
struct Line {
    buf: [u8; sys::LOG_MOST as usize],
    n: usize,
}

static LINE: Global<Line> = Global::new(Line {
    buf: [0; sys::LOG_MOST as usize],
    n: 0,
});

/// Appends to the run log (the kernel's): whole lines at a time.
pub fn log_write(data: &[u8]) {
    LINE.with(|l| {
        for &b in data {
            if l.n == l.buf.len() {
                sys::log(&l.buf[..l.n]);
                l.n = 0;
            }
            l.buf[l.n] = b;
            l.n += 1;
            if b == b'\n' {
                sys::log(&l.buf[..l.n]);
                l.n = 0;
            }
        }
    });
}

/// A `core::fmt::Write` sink for [`log_write`].
pub struct RunLog;

impl core::fmt::Write for RunLog {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        log_write(s.as_bytes());
        Ok(())
    }
}

/// Whether a run log is open, as the loader's is when it starts a bare
/// image: always, here (the kernel's, `SYS_LOG`), so a program's lines
/// and its crash box's hold go where they go under the loader, never to a
/// serial line the game has no grant for.
#[must_use]
pub fn loader_present() -> bool {
    true
}

/// Whether the OS asks the game to end (R570: Power held 3 s): the board
/// page's `BOARD_QUIT_WORD`, which the kernel sets (and writes back from
/// every cache, this mapping's line included) before its grace starts.
#[must_use]
pub fn quit_asked() -> bool {
    // SAFETY: the board page, mapped read and write by the kernel at
    // `BOARD_VA` for a game granted the CPLD (the runner is); a word read.
    unsafe { ((sys::BOARD_VA + 4 * sys::BOARD_QUIT_WORD) as *const u32).read_volatile() != 0 }
}

/// Whether the game's last save is whole on the card, told to the OS
/// (`SYS_SAVED`, R482).
pub fn saved(whole: bool) {
    sys::saved(whole);
}

/// What's left of a line, then the game's clean end (`SYS_EXIT 0`).
pub fn return_to_loader() {
    log_write(b"\n");
    sys::exit(0)
}

/// The game's exit code for a crash its own crash path reported.
pub const CRASH_EXIT: u32 = 0xDEAD_0001;

/// What's left of a line, then the game's end as a crash.
pub fn crash_return() {
    log_write(b"\n");
    sys::exit(CRASH_EXIT)
}
