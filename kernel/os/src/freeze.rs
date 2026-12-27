//! The shell's RAM frozen while a game runs, and thawed byte for byte after
//! (os-build.md O4b; Game Mode design B's fast tier).
//!
//! Rule 0 (written before the code): consoles keep the system UI resident
//! and give the game what is left; Android kills background apps and
//! relaunches them from saved state; Linux handhelds relaunch the frontend
//! from scratch. Design B keeps the session whole in RAM, compressed (G1's
//! measurement 2: the shell's heap packs about 6:1 with LZ4). The shell's
//! RAM is one run of pages at the OS RAM's start (O4a), so here each page is
//! one entry of a table: a zero page costs nothing (the shell's big buffers
//! are mostly zeros between uses), a page LZ4 shrinks to at most
//! [`MAX_OBJECT`] bytes goes into the compressed store (`ZPool`, size
//! classes of 64 bytes, under 64 bytes wasted a page), and the rest are
//! copied to a frame whole. The pages themselves then become the kernel's
//! frames for the game; on the way back each is taken back (every frame of
//! the game is free by then) and filled from its entry. Why it wins: the
//! return is exact by construction (the bytes, not a record of them), the
//! cost is one pass of LZ4 over 22 MB that is mostly zeros, and nothing in
//! the shell knows it happened.
//!
//! Pure: memory and frames through traits; host tested.

use rp_kernel_mm::frames::Frames;
use rp_kernel_mm::pagetable::FrameAlloc;
use rp_kernel_mm::zpool::{Handle, MAX_OBJECT, Pages, ZBuffers, ZError, ZPool};

/// A page's bytes.
pub const PAGE: usize = 4096;

/// An entry for a page that was all zeros.
pub const ZERO: u32 = 0;
/// The flag of an entry naming a whole frame (the page copied there).
pub const WHOLE: u32 = 1 << 31;

/// Why a freeze or thaw stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No frame for a compressed or whole page (everything stored so far
    /// was freed again: the shell's pages are as they were).
    NoMemory,
    /// A page's frame wasn't free to take back (a kernel allocation kept
    /// it: nothing of the thaw was done).
    Held(usize),
    /// A compressed page didn't decompress to a whole page.
    Damaged(usize),
}

impl Error {
    /// A short name for logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NoMemory => "no memory for the frozen pages",
            Self::Held(_) => "a frozen page's frame is held",
            Self::Damaged(_) => "a frozen page is damaged",
        }
    }
}

/// What a freeze did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frozen {
    /// Pages frozen.
    pub pages: usize,
    /// Of them, all zeros.
    pub zero: usize,
    /// Of them, kept whole.
    pub whole: usize,
    /// Frames the compressed store holds for the rest.
    pub store_frames: usize,
    /// R995: the whole pages by MiB of the frozen run (page `k` in
    /// `k / 256`): whose they are, read against the shell's own map.
    pub whole_mib: [u16; WHOLE_MIBS],
}

/// MiBs [`Frozen::whole_mib`] tells apart (the last holds the rest).
pub const WHOLE_MIBS: usize = 32;

impl Frozen {
    /// Frames the frozen pages cost while frozen.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.whole + self.store_frames
    }
}

/// The working buffers: the compressor's table and output, and a page.
pub struct Work {
    /// LZ4's table and its output.
    pub z: ZBuffers,
    /// A page being moved (memory is reached one page at a time).
    pub page: [u8; PAGE],
}

impl Default for Work {
    fn default() -> Self {
        Self::new()
    }
}

impl Work {
    /// Zeroed buffers.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            z: ZBuffers::new(),
            page: [0; PAGE],
        }
    }
}

/// What a freeze and a thaw work with: the frame allocator (which holds the
/// frozen pages as allocated frames, one each, while the shell runs), the
/// memory, the compressed store and the buffers.
pub struct Parts<'a, const N: usize, M: Pages> {
    /// The frames.
    pub frames: &'a mut Frames<N>,
    /// Every frame's bytes.
    pub mem: &'a mut M,
    /// The compressed store.
    pub store: &'a mut ZPool,
    /// The buffers.
    pub work: &'a mut Work,
}

/// Freezes pages `first..first + table.len()` (frame numbers, each held
/// alone by `frames` as an allocated frame) into `table`, one entry a page,
/// their contents kept in the store and in whole frames; then gives each
/// page to `frames` (free for the game). Pages `lent` names are passed
/// over (lent back to the kernel already, os-slim R3: free, not the
/// shell's): their entries [`ZERO`], neither freed here nor taken by
/// [`thaw`], which must be given the same `lent`.
///
/// # Errors
/// [`Error::NoMemory`]: everything stored so far is freed again and the
/// pages are still held (nothing changed).
pub fn freeze<const N: usize, M: Pages>(
    first: usize,
    table: &mut [u32],
    lent: &impl Fn(usize) -> bool,
    p: &mut Parts<'_, N, M>,
) -> Result<Frozen, Error> {
    let Parts {
        frames,
        mem,
        store,
        work,
    } = p;
    let store_before = store.stats().0;
    let mut out = Frozen {
        pages: table.len(),
        ..Frozen::default()
    };
    for k in 0..table.len() {
        if lent(first + k) {
            table[k] = ZERO;
            continue;
        }
        work.page.copy_from_slice(mem.page(first + k));
        let entry = if work.page.iter().all(|&b| b == 0) {
            out.zero += 1;
            Ok(ZERO)
        } else {
            pack(&work.page, *frames, *mem, store, &mut work.z).inspect(|e| {
                if e & WHOLE != 0 {
                    out.whole += 1;
                    let m = (k / 256).min(WHOLE_MIBS - 1);
                    out.whole_mib[m] = out.whole_mib[m].saturating_add(1);
                }
            })
        };
        match entry {
            Ok(e) => table[k] = e,
            Err(e) => {
                release(&table[..k], *frames, *mem, store);
                return Err(e);
            }
        }
    }
    out.store_frames = store.stats().0 - store_before;
    for k in (0..table.len()).filter(|&k| !lent(first + k)) {
        FrameAlloc::free(*frames, first + k);
    }
    Ok(out)
}

/// One page's entry: compressed into the store, or whole in a frame.
fn pack(
    page: &[u8; PAGE],
    frames: &mut impl FrameAlloc,
    mem: &mut impl Pages,
    store: &mut ZPool,
    z: &mut ZBuffers,
) -> Result<u32, Error> {
    let n = rp_lz4::compress_with(&mut z.table, page, &mut z.packed).ok();
    if let Some(n) = n.filter(|&n| n <= MAX_OBJECT) {
        match store.store(frames, mem, &z.packed[..n]) {
            Ok(h) => return Ok(h.raw()),
            Err(ZError::NoMemory) => return Err(Error::NoMemory),
            Err(ZError::TooBig) => {}
        }
    }
    let f = frames.alloc(0).ok_or(Error::NoMemory)?;
    mem.page(f).copy_from_slice(page);
    Ok(WHOLE | f as u32)
}

/// Frees what `table`'s entries hold (a freeze undone, or a thaw done).
fn release(table: &[u32], frames: &mut impl FrameAlloc, mem: &mut impl Pages, store: &mut ZPool) {
    for &e in table {
        if e & WHOLE != 0 {
            frames.free((e & !WHOLE) as usize);
        } else if e != ZERO {
            store.free(frames, mem, Handle::from_raw(e));
        }
    }
}

/// Thaws `table` back into pages `first..first + table.len()`: each page's
/// frame taken back from `frames` first (all of them, or none: a page a
/// kernel allocation still holds refuses the thaw with nothing changed),
/// then filled from its entry, and the entry's store or frame freed.
///
/// # Errors
/// [`Error::Held`] (nothing changed), [`Error::Damaged`] (the page is left
/// zeroed, the rest thawed: the caller must not run the shell on it).
pub fn thaw<const N: usize, M: Pages>(
    first: usize,
    table: &[u32],
    lent: &impl Fn(usize) -> bool,
    p: &mut Parts<'_, N, M>,
) -> Result<(), Error> {
    let Parts {
        frames,
        mem,
        store,
        work,
    } = p;
    for k in (0..table.len()).filter(|&k| !lent(first + k)) {
        if !frames.take(first + k) {
            for j in (0..k).filter(|&j| !lent(first + j)) {
                FrameAlloc::free(*frames, first + j);
            }
            return Err(Error::Held(first + k));
        }
    }
    let mut damaged = None;
    for (k, &e) in table.iter().enumerate() {
        if lent(first + k) {
            continue;
        }
        if e == ZERO {
            work.page.fill(0);
        } else if e & WHOLE != 0 {
            work.page.copy_from_slice(mem.page((e & !WHOLE) as usize));
        } else {
            let n = rp_lz4::decompress(store.get(*mem, Handle::from_raw(e)), &mut work.page);
            if n != Ok(PAGE) {
                work.page.fill(0);
                damaged.get_or_insert(first + k);
            }
        }
        mem.page(first + k).copy_from_slice(&work.page);
    }
    release(table, *frames, *mem, store);
    damaged.map_or(Ok(()), |p| Err(Error::Damaged(p)))
}

#[cfg(test)]
mod tests;
