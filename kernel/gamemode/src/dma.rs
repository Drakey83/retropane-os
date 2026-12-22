//! A game's DMA, checked and translated by the kernel (G7a,
//! docs/design/game-mode-build.md G7).
//!
//! The PXA270 has no IOMMU: a DMA channel reaches every physical address.
//! A game given the controller's registers could copy over the kernel or a
//! frozen program, which is what Windows Mobile's in-process drivers and
//! Linux's UIO allow. Here the game never writes a DMA register. It builds
//! its chain in its own memory with its own (virtual) addresses and hands
//! it to the kernel in one system call; [`translate`] checks every
//! descriptor against the game's own mappings and grants and writes the
//! chain the controller runs, in the kernel's memory, with physical
//! addresses. Linux's `dma_map_single` costs a call a buffer; this costs one
//! a chain.
//!
//! - **Memory sides** (the address increments): every byte must be the
//!   game's, readable for a source and writable for a target. A descriptor
//!   is split where its pages are not physically contiguous (4 KiB demand
//!   pages; a section is contiguous for its whole megabyte).
//! - **Device sides** (the address holds still: a FIFO): the address must be
//!   inside a device window the game holds a grant for; it becomes the
//!   device's physical address.
//! - **Flags:** interrupts, fly-by and descriptor compare are refused (the
//!   game holds no interrupt; fly-by drives an external chip's pins).
//!   Flow control, width and burst size pass as given.
//! - **Bounded:** at most [`MAX_IN`] descriptors in, [`MAX_OUT`] out;
//!   anything beyond is refused before anything is written.

/// `DCMD` bits (PXA27x Developer's Manual, the DMA controller's `DCMDx`).
pub mod dcmd {
    /// The source address increments (a memory source).
    pub const INC_SRC: u32 = 1 << 31;
    /// The target address increments (a memory target).
    pub const INC_TRG: u32 = 1 << 30;
    /// Flow control by the source's request line.
    pub const FLOW_SRC: u32 = 1 << 29;
    /// Flow control by the target's request line.
    pub const FLOW_TRG: u32 = 1 << 28;
    /// Descriptor compare.
    pub const CMP_EN: u32 = 1 << 25;
    /// Address mode (with compare).
    pub const ADDR_MODE: u32 = 1 << 23;
    /// An interrupt when the descriptor starts.
    pub const START_IRQ: u32 = 1 << 22;
    /// An interrupt when the descriptor ends.
    pub const END_IRQ: u32 = 1 << 21;
    /// Fly-by source.
    pub const FLY_BY_S: u32 = 1 << 20;
    /// Fly-by target.
    pub const FLY_BY_T: u32 = 1 << 19;
    /// The length field (bytes, at most 8,191).
    pub const LEN: u32 = 0x1FFF;
    /// What a game may never set.
    pub const REFUSED: u32 = CMP_EN | ADDR_MODE | START_IRQ | END_IRQ | FLY_BY_S | FLY_BY_T;
}

/// `DDADR`'s stop bit: the chain ends after this descriptor.
pub const STOP: u32 = 1;
/// Descriptors a game may hand in at once.
pub const MAX_IN: usize = 32;
/// Descriptors the kernel's chain holds: each one in may split at most at
/// two page edges (8,191 bytes touch at most three pages).
pub const MAX_OUT: usize = 3 * MAX_IN;

const PAGE: u32 = 4096;

/// A descriptor as the game writes it: its own addresses; `next` is not
/// read (the chain is the array, in order).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Desc {
    /// The source address.
    pub src: u32,
    /// The target address.
    pub dst: u32,
    /// `DCMD`.
    pub cmd: u32,
}

/// A descriptor as the controller reads it (`DDADR`, `DSADR`, `DTADR`,
/// `DCMD`), 16 bytes.
pub type HwDesc = [u32; 4];

/// The kernel's chain, on the 16-byte boundary the controller needs of a
/// descriptor (`DDADR`'s low four bits are flags; `Dma::arm_chain` refuses
/// any other). The alignment lives in the type so no kernel's chain can
/// lose it: a bare `[HwDesc; N]` static is only 4-byte aligned (2026-12-04:
/// the OS kernel's was, and every game DMA was refused).
#[repr(C, align(16))]
pub struct Chain(pub [HwDesc; MAX_OUT]);

impl Chain {
    /// An empty chain.
    pub const fn new() -> Self {
        Self([[0; 4]; MAX_OUT])
    }
}

impl Default for Chain {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a chain was refused (nothing was written).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum DmaError {
    /// No descriptors, or more than [`MAX_IN`].
    Count,
    /// Descriptor `n` sets a refused flag, has no length, or both sides
    /// hold still.
    Flags(u8),
    /// Descriptor `n` names memory that is not the game's (or not
    /// writable, for a target).
    NotYours(u8),
    /// Descriptor `n` names a device the game holds no grant for.
    NoGrant(u8),
    /// The split chain would pass [`MAX_OUT`].
    TooLong,
}

/// What the game may reach: its own memory, page by page, and its device
/// windows.
pub trait GameMemory {
    /// The physical address of the game's byte at `va` (the page's
    /// translation), if the game has it mapped, and writable when `write`.
    fn phys(&mut self, va: u32, write: bool) -> Option<u32>;
    /// The device's physical address for `va` inside a window the game is
    /// granted (and the window's bytes from `va` on), if it is.
    fn device(&mut self, va: u32) -> Option<(u32, u32)>;
    /// The physical address of the game's byte at `va` and how many bytes
    /// from it on are physically contiguous with the same rights: a page's
    /// rest by default; a kernel with sections answers for the megabyte,
    /// which is what makes [`translate_bulk`] cheap.
    fn span(&mut self, va: u32, write: bool) -> Option<(u32, u32)> {
        self.phys(va, write).map(|pa| (pa, PAGE - va % PAGE))
    }
}

/// The most descriptors [`translate_bulk`] reads in one call (the bare
/// runner's 192 KiB chain: 12,288).
pub const BULK_MOST: usize = 12_288;

/// A game's memory with the last two contiguous runs it was asked about
/// kept, and the last device window: a frame's chain reads its sources
/// from a few buffers, so nearly every side is answered by a compare and
/// an add, not a table walk.
///
/// Iterate, don't imitate (rule 0): Linux's `dma_map_sg` walks the page
/// tables for every entry, and our first form kept one run (one buffer).
/// The runner's chain alternates between two buffers on almost every
/// descriptor (a strip's header and end from its table of constants, its
/// corners from the frame's words), and every descriptor's target is the
/// TA's window: with one run kept, every other side was a table walk and
/// every target a search of the grants (kit 0201's Game Mode frames: the
/// CPU's feed 3.2-3.9 ms against the bare runner's 1.0-1.2). Two runs, the
/// last used in front, and the window: the fewest bytes that answer the
/// chain's alternation (rp-today sits at Game Mode's line: four runs with a
/// general move-to-front cost 1,176 B).
struct Spans<'a, M: GameMemory> {
    m: &'a mut M,
    /// `(va, len, pa, writable)` of the kept runs, the last used first,
    /// `len` 0 where none.
    runs: [(u32, u32, u32, bool); 2],
    /// `(va, room, pa)` of the last device answer, `room` 0 when none.
    window: (u32, u32, u32),
}

impl<M: GameMemory> GameMemory for Spans<'_, M> {
    fn phys(&mut self, va: u32, write: bool) -> Option<u32> {
        self.span(va, write).map(|(pa, _)| pa)
    }
    fn device(&mut self, va: u32) -> Option<(u32, u32)> {
        let (v, room, pa) = self.window;
        let off = va.wrapping_sub(v);
        if off >= room {
            return self.ask_device(va);
        }
        Some((pa + off, room - off))
    }
    fn span(&mut self, va: u32, write: bool) -> Option<(u32, u32)> {
        if !Self::fits(self.runs[0], va, write) {
            if Self::fits(self.runs[1], va, write) {
                self.runs.swap(0, 1);
            } else {
                self.ask_span(va, write)?;
            }
        }
        let (v, len, pa, _) = self.runs[0];
        let off = va - v;
        Some((pa + off, len - off))
    }
}

impl<'a, M: GameMemory> Spans<'a, M> {
    /// `m` with nothing kept yet.
    fn new(m: &'a mut M) -> Self {
        Self {
            m,
            runs: [(0, 0, 0, false); 2],
            window: (0, 0, 0),
        }
    }
    /// Not kept (or a read run asked for a write): asked, kept in front,
    /// the older one let go. Out of line: the rare path, so the kept
    /// answers stay a few compares and the kernel's image stays inside
    /// Game Mode's line.
    #[inline(never)]
    fn ask_span(&mut self, va: u32, write: bool) -> Option<()> {
        let (p, n) = self.m.span(va, write)?;
        self.runs[1] = self.runs[0];
        self.runs[0] = (va, n, p, write);
        Some(())
    }
    /// A target outside the kept window: asked and kept (out of line, as
    /// [`Self::ask_span`]).
    #[inline(never)]
    fn ask_device(&mut self, va: u32) -> Option<(u32, u32)> {
        let (p, r) = self.m.device(va)?;
        self.window = (va, r, p);
        Some((p, r))
    }
    /// Whether run `r` answers `va` (for a write, only a writable run).
    fn fits(r: (u32, u32, u32, bool), va: u32, write: bool) -> bool {
        va.wrapping_sub(r.0) < r.1 && (r.3 || !write)
    }
}

/// The bulk form of [`translate`], for a frame's chain (the runner's feed
/// of the 2700G's tile accelerator: up to [`BULK_MOST`] descriptors a
/// frame). `read(k)` gives the game's `k`-th descriptor (`None` where its
/// memory can't be read); every one is checked as [`translate`] checks,
/// split where not contiguous, and written to `out` (whose first
/// descriptor is at physical `out_phys`, contiguous), linked, the last
/// marked [`STOP`]. One pass: each word of the game's is read once, so
/// changing it during the call changes nothing checked; on a refusal the
/// caller doesn't start the channel. With the game's runs kept
/// ([`GameMemory::span`]) a descriptor costs a few compares, where a page
/// walk a side would cost a frame's chain milliseconds.
pub fn translate_bulk(
    m: &mut impl GameMemory,
    count: usize,
    read: &mut dyn FnMut(usize) -> Option<Desc>,
    out: &mut [HwDesc],
    out_phys: u32,
) -> Result<usize, DmaError> {
    if count == 0 || count > BULK_MOST {
        return Err(DmaError::Count);
    }
    let mut spans = Spans::new(m);
    let mut n = 0;
    let mut over = false;
    for k in 0..count {
        // The index a refusal names: the low byte.
        let i = k as u8;
        let d = read(k).ok_or(DmaError::NotYours(i))?;
        pieces(&mut spans, i, &d, &mut |p| {
            if let Some(slot) = out.get_mut(n) {
                *slot = p;
                n += 1;
            } else {
                over = true;
            }
        })?;
        if over {
            return Err(DmaError::TooLong);
        }
    }
    link(&mut out[..n], out_phys);
    Ok(n)
}

/// Links `out` in order from physical `out_phys` (16 bytes a descriptor),
/// the last marked [`STOP`]: both chain forms' one linker.
fn link(out: &mut [HwDesc], out_phys: u32) {
    let n = out.len();
    for (k, d) in out.iter_mut().enumerate() {
        d[0] = if k + 1 == n {
            STOP
        } else {
            out_phys + 16 * (k as u32 + 1)
        };
    }
}

/// One side of a descriptor: where it starts and whether it moves.
#[derive(Clone, Copy)]
struct Side {
    va: u32,
    moves: bool,
    write: bool,
}

/// How many bytes from `va` (at most `len`) are physically contiguous in
/// the game's memory, and where they start; `None` if the first byte isn't
/// the game's.
fn run(m: &mut impl GameMemory, va: u32, len: u32, write: bool) -> Option<(u32, u32)> {
    let (start, first) = m.span(va, write)?;
    let mut n = first.min(len);
    while n < len {
        let (next, more) = m.span(va.checked_add(n)?, write)?;
        if next != start.wrapping_add(n) {
            break;
        }
        n = n.saturating_add(more).min(len);
    }
    Some((start, n))
}

/// Checks `chain` (the game's, in order) and writes the controller's chain
/// into `out`, its first descriptor at physical address `out_phys` (16-byte
/// aligned), each linked to the next and the last marked [`STOP`]. The
/// descriptors written, or why the chain was refused; on a refusal `out`
/// holds nothing that a channel could be started on (nothing is written
/// before every descriptor has been checked and split).
pub fn translate(
    m: &mut impl GameMemory,
    chain: &[Desc],
    out: &mut [HwDesc; MAX_OUT],
    out_phys: u32,
) -> Result<usize, DmaError> {
    if chain.is_empty() || chain.len() > MAX_IN {
        return Err(DmaError::Count);
    }
    // The same kept runs as the bulk form: one checker compiled, not two.
    let m = &mut Spans::new(m);
    // Pass 1: every descriptor checked and its pieces counted; nothing
    // written.
    let mut total = 0;
    for (i, d) in chain.iter().enumerate() {
        total += pieces(m, i as u8, d, &mut |_| {})?;
        if total > MAX_OUT {
            return Err(DmaError::TooLong);
        }
    }
    // Pass 2: the same walk, writing.
    let mut n = 0;
    for (i, d) in chain.iter().enumerate() {
        pieces(m, i as u8, d, &mut |p| {
            out[n] = p;
            n += 1;
        })?;
    }
    link(&mut out[..n], out_phys);
    Ok(n)
}

/// Descriptor `d`'s pieces (`DDADR` left 0 for [`translate`] to link),
/// each given to `put`; how many, or why `d` is refused.
fn pieces(
    m: &mut impl GameMemory,
    i: u8,
    d: &Desc,
    put: &mut dyn FnMut(HwDesc),
) -> Result<usize, DmaError> {
    let len = d.cmd & dcmd::LEN;
    let src = Side {
        va: d.src,
        moves: d.cmd & dcmd::INC_SRC != 0,
        write: false,
    };
    let dst = Side {
        va: d.dst,
        moves: d.cmd & dcmd::INC_TRG != 0,
        write: true,
    };
    if d.cmd & dcmd::REFUSED != 0 || len == 0 || !(src.moves || dst.moves) {
        return Err(DmaError::Flags(i));
    }
    // A device side: inside its window for every byte the descriptor
    // moves through it (a FIFO's address holds still, so its one word).
    let mut fixed = |s: Side| -> Result<u32, DmaError> {
        match m.device(s.va) {
            Some((pa, room)) if room >= 4 => Ok(pa),
            _ => Err(DmaError::NoGrant(i)),
        }
    };
    let src_dev = if src.moves { None } else { Some(fixed(src)?) };
    let dst_dev = if dst.moves { None } else { Some(fixed(dst)?) };
    let keep = d.cmd & !dcmd::LEN;
    let mut done = 0;
    let mut count = 0;
    while done < len {
        let left = len - done;
        let mut piece = left;
        let mut at = [0u32; 2];
        for (k, (side, dev)) in [(src, src_dev), (dst, dst_dev)].into_iter().enumerate() {
            at[k] = match dev {
                Some(pa) => pa,
                None => {
                    let va = side.va.checked_add(done).ok_or(DmaError::NotYours(i))?;
                    let (pa, n) = run(m, va, left, side.write).ok_or(DmaError::NotYours(i))?;
                    piece = piece.min(n);
                    pa
                }
            };
        }
        put([0, at[0], at[1], keep | piece]);
        done += piece;
        count += 1;
    }
    Ok(count)
}

/// A cache operation a game may ask for ([`check_range`] first).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum CacheOp {
    /// Write back the D-cache lines (before a device reads memory).
    Clean,
    /// Discard them (after a device wrote memory): needs write access.
    Invalidate,
    /// Write back, then discard.
    CleanInvalidate,
    /// Drain the write buffer (no range).
    Drain,
}

impl CacheOp {
    /// From the system call's operation number.
    #[must_use]
    pub const fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Clean),
            1 => Some(Self::Invalidate),
            2 => Some(Self::CleanInvalidate),
            3 => Some(Self::Drain),
            _ => None,
        }
    }
}

/// The most a cache call covers: beyond it the whole D-cache is cheaper
/// than line by line, and a game asking for more is refused (it can ask
/// again) so one call can't hold the kernel for long.
pub const CACHE_MOST: u32 = 64 * 1024;

/// Whether `op` on `va..va + len` is allowed: every page the game's
/// (writable, for a discard: a discard throws away what's in the cache, so
/// it is a write). [`CacheOp::Drain`] takes no range.
pub fn check_range(m: &mut impl GameMemory, op: CacheOp, va: u32, len: u32) -> bool {
    if op == CacheOp::Drain {
        return true;
    }
    if len == 0 || len > CACHE_MOST {
        return false;
    }
    let Some(end) = va.checked_add(len) else {
        return false;
    };
    let write = op != CacheOp::Clean;
    let mut page = va & !(PAGE - 1);
    while page < end {
        if m.phys(page.max(va), write).is_none() {
            return false;
        }
        page += PAGE;
    }
    true
}

#[cfg(test)]
mod tests;
