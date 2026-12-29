//! The program's own pages (`SYS_PROGRAM`), filled by the loader, then
//! started.

use crate::edge::call;
use rp_hal_user::{
    PROGRAM_BOTH, PROGRAM_CODE, PROGRAM_CONST, PROGRAM_PAGES, PROGRAM_VA, cache, is_err, program,
};

/// The longest piece one cache call takes (`rp_kernel_gamemode::dma`).
const PIECE: u32 = 64 * 1024;

/// The pages at [`PROGRAM_VA`], from [`Pages::new`] on. Offsets are the
/// image's RVAs.
pub struct Pages {
    len: u32,
}

impl Pages {
    /// `len` zeroed bytes (whole pages) from the kernel; `None` if it
    /// refuses, a second time in a run included, so there is one `Pages`.
    #[must_use]
    pub fn new(len: u32) -> Option<Self> {
        program(PROGRAM_PAGES, 0, len).then_some(Self { len })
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
        // only writer until the program starts.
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

/// Starts the program loaded in `pages` at `entry` (an RVA in its code) as
/// Windows starts one: the module's handle (its base), no previous one, an
/// empty command line, shown as normal. What it returns.
pub fn start(pages: Pages, entry: u32) -> u32 {
    static NO_LINE: [u16; 1] = [0];
    const SW_SHOWNORMAL: u32 = 1;
    crate::calls::pages_are(pages.len);
    let at = (PROGRAM_VA + entry.min(pages.len - 1)) as usize;
    // SAFETY: code inside the program's own pages, by the platform's
    // calling convention. What it does is bounded by this process, not by
    // Rust: the kernel ends it on a bad access (ADR-0043 rule 6).
    unsafe {
        call(
            at,
            PROGRAM_VA,
            0,
            NO_LINE.as_ptr() as usize as u32,
            SW_SHOWNORMAL,
        )
    }
}
