//! The program's own pages (`SYS_PROGRAM`), filled by the loader, then
//! started.

use crate::edge::call;
use rp_hal_user::{
    PROGRAM_BOTH, PROGRAM_CODE, PROGRAM_CONST, PROGRAM_PAGES, PROGRAM_VA, cache, is_err, program,
};

/// The longest piece one cache call takes (`rp_kernel_gamemode::dma`).
const PIECE: u32 = 64 * 1024;

/// The pages at [`PROGRAM_VA`]: the program's, then those of the libraries it
/// brought. Offsets are from the first.
pub struct Pages {
    len: u32,
}

impl Pages {
    /// None yet. One a program: there is one such place.
    #[must_use]
    pub const fn none() -> Self {
        Self { len: 0 }
    }

    /// `len` zeroed bytes (whole pages) more, right behind the ones there;
    /// whether the kernel gave them.
    #[must_use]
    pub fn more(&mut self, len: u32) -> bool {
        let given = program(PROGRAM_PAGES, 0, len);
        if given {
            self.len += len;
            crate::calls::pages_are(self.len);
        }
        given
    }

    /// Their bytes.
    #[must_use]
    pub const fn len(&self) -> u32 {
        self.len
    }

    /// Whether there are none yet.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn at(&self, off: u32, len: usize) -> Option<*mut u8> {
        let end = u32::try_from(len).ok()?.checked_add(off)?;
        (end <= self.len).then_some((PROGRAM_VA + off) as usize as *mut u8)
    }

    /// Writes `bytes` at `off`; whether they fit. Before [`Self::code`] or
    /// [`Self::constants`] made the page something else (a fault, the
    /// program's end).
    #[must_use]
    pub fn write(&mut self, off: u32, bytes: &[u8]) -> bool {
        let Some(to) = self.at(off, bytes.len()) else {
            return false;
        };
        // SAFETY: `at` keeps the range inside the pages the kernel gave
        // this process, which no Rust object lies in; `&mut self` is their
        // only writer until the program, or the library, starts.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) };
        true
    }

    /// The pages `off..off + len` are code from now on: their bytes sent
    /// to memory, where instructions are fetched from, then the right to
    /// write them given up, unless the program is to keep it (`write`).
    #[must_use]
    pub fn code(&mut self, off: u32, len: u32, write: bool) -> bool {
        let op = if write { PROGRAM_BOTH } else { PROGRAM_CODE };
        self.at(off, len as usize).is_some()
            && fresh(PROGRAM_VA + off, len)
            && program(op, PROGRAM_VA + off, len)
    }

    /// The pages `off..off + len` can't be written from now on.
    #[must_use]
    pub fn constants(&mut self, off: u32, len: u32) -> bool {
        self.at(off, len as usize).is_some() && program(PROGRAM_CONST, PROGRAM_VA + off, len)
    }
}

/// The process's own bytes `va..va + len`, just written, made what the
/// processor runs there: sent to memory, and no older copy kept.
#[must_use]
pub fn fresh(va: u32, len: u32) -> bool {
    let mut done = 0;
    while done < len {
        let n = PIECE.min(len - done);
        if is_err(cache(2, va.wrapping_add(done), n)) {
            return false;
        }
        done += n;
    }
    true
}

/// What it was started with: nothing.
static NO_LINE: [u16; 1] = [0];

/// `GetCommandLineW`.
pub extern "C" fn command_line() -> *const u16 {
    NO_LINE.as_ptr()
}

/// Starts the program whose first instruction is at `entry` (an address in its
/// code) as Windows starts one: the module's handle (its base), no previous
/// one, an empty command line, shown as normal. What it returns.
#[must_use]
pub fn start(entry: u32) -> u32 {
    const SW_SHOWNORMAL: u32 = 1;
    let line = NO_LINE.as_ptr() as usize as u32;
    run(entry, [PROGRAM_VA, 0, line, SW_SHOWNORMAL])
}

/// Tells the library at `base` that it is loaded, by its first function at
/// `entry`, as `LoadLibrary` does; whether it agreed to be.
#[must_use]
pub fn begin(base: u32, entry: u32) -> bool {
    const DLL_PROCESS_ATTACH: u32 = 1;
    run(entry, [base, DLL_PROCESS_ATTACH, 0, 0]) != 0
}

/// A setup library's two functions, as Windows Mobile's installer calls them
/// (`ce_setup.h`): `Install_Init` before the files are there (the first time,
/// nothing there before), `Install_Exit` after, no file, folder or setting
/// having failed; `dir` is where the program's folder is written.
///
/// Whether both came to their end: one that broke is left where it did.
#[must_use]
pub fn set_up(init: Option<u32>, exit: Option<u32>, dir: u32) -> bool {
    extern "C" fn first(a: *const u32) {
        // SAFETY: the two words below.
        let [f, dir] = unsafe { *a.cast::<[u32; 2]>() };
        run(f, [0, 1, 0, dir]);
    }
    extern "C" fn last(a: *const u32) {
        // SAFETY: the two words below; as in `run`.
        unsafe {
            let [f, dir] = *a.cast::<[u32; 2]>();
            crate::edge::call_with_noughts(inside(f), 0, dir);
        }
    }
    let one = |f: Option<u32>, by| f.is_none_or(|f| crate::raise::tried(by, &[f, dir]));
    let began = one(init, first);
    one(exit, last) && began
}

/// `entry`, kept inside the program's own pages.
fn inside(entry: u32) -> usize {
    let last = PROGRAM_VA + crate::calls::pages().saturating_sub(1);
    entry.clamp(PROGRAM_VA, last) as usize
}

fn run(entry: u32, a: [u32; 4]) -> u32 {
    let at = inside(entry);
    // SAFETY: code inside the program's own pages, by the platform's
    // calling convention. What it does is bounded by this process, not by
    // Rust: the kernel ends it on a bad access (ADR-0043 rule 6).
    unsafe { call(at, a[0], a[1], a[2], a[3]) }
}
