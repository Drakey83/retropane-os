//! The PXA27x DMA controller, for device FIFOs (PXA27x Developer's Manual,
//! DMA controller chapter).
//!
//! The channels `dma_map` lists, each through [`rp_hal_api::DmaEngine`] (a
//! transfer between a device FIFO and a memory buffer, paced by the
//! device's request line, in descriptor mode: 4 KiB per descriptor, any
//! length, streamed through the channel's ring of slots (its `dma_map`
//! chain) by [`crate::dmachain`] as [`DmaEngine::done`] is polled) or
//! [`rp_hal_api::DmaRing`] (a buffer looped into a device, for audio: cut
//! into as many pieces as the chain holds, the last linked back to the
//! first, until it is given an end; [`crate::dmaring`]).
//! The cache maintenance the VIVT caches need is done here, so no caller
//! can forget it: buffers are cleaned (and for reads discarded) before the
//! transfer, and reads discarded again after, so the CPU sees what the
//! device wrote.
//!
//! Buffers must be whole cache lines (32-byte aligned, a multiple of 32
//! bytes long) in identity-mapped memory (the bring-up map): the DMA
//! controller sees physical addresses.

use rp_hal_api::{DmaEngine, DmaRing, Port, RingEnd, Width, WindowDma};

use crate::cpu;
use crate::dma_map;
use crate::dmachain::{self, Addr, Next, Seen, Shape, Stream};
use crate::dmaqueue::{self, Look};
use crate::dmaring::{self, Ring};

const BASE: usize = 0x4000_0000;
const fn dcsr(ch: u32) -> usize {
    BASE + 4 * ch as usize
}
const fn drcmr(request: u8) -> usize {
    if request < 64 {
        BASE + 0x100 + 4 * request as usize
    } else {
        BASE + 0x1100 + 4 * (request as usize - 64)
    }
}
const fn ddadr(ch: u32) -> usize {
    BASE + 0x200 + 16 * ch as usize
}
const fn dsadr(ch: u32) -> usize {
    ddadr(ch) + 4
}
const fn dtadr(ch: u32) -> usize {
    ddadr(ch) + 8
}

/// `DALGN`: a channel's bit set lets its addresses and lengths be any
/// byte (clear: 8-byte aligned). PXA27x only; Linux's `pxa_dma` sets it for
/// a misaligned transfer (`(src | dst | len) & 7`): a finding, proven on
/// the X51v by ref_rp's chain (ref-rp.md step 4f).
const DALGN: usize = BASE + 0xA0;
pub use crate::dmachain::{CHAIN_MOST, CHAIN_STOP, chain_descriptor};

const DCSR_RUN: u32 = 1 << 31;
/// Descriptor-fetch mode is the reset default (NODESCFETCH clear).
const DCSR_BUSERR: u32 = 1 << 0;
const DCSR_STOPINTR: u32 = 1 << 3;
/// `DCSR` reads before a stopping channel is given up on (a 32-byte step
/// takes a few microseconds; this is ~10 ms).
const HALT_POLLS: u32 = 50_000;
const DRCMR_MAPVLD: u32 = 1 << 7;
const DCMD_INCSRC: u32 = 1 << 31;
const DCMD_INCTRG: u32 = 1 << 30;
const DCMD_FLOWSRC: u32 = 1 << 29;
const DCMD_FLOWTRG: u32 = 1 << 28;
/// 32-byte bursts (a FIFO request's worth).
const DCMD_SIZE32: u32 = 3 << 16;

/// DCMD's SIZE field for a burst of `burst` bytes (8, 16 or 32), shared
/// by every shaped copy.
const fn dcmd_size(burst: u32) -> Option<u32> {
    match burst {
        8 => Some(1 << 16),
        16 => Some(2 << 16),
        32 => Some(DCMD_SIZE32),
        _ => None,
    }
}

/// The DCMD width field for a port.
/// A buffer's address as the controller takes it: physical (a device
/// window moves under the kernel's map; RAM stays at its own address).
/// The cache maintenance keeps the virtual one.
fn phys(virt: u32) -> u32 {
    crate::devmap::pa(virt as usize) as u32
}

fn width(w: Width) -> u32 {
    match w {
        Width::Byte => 1 << 14,
        Width::Half => 2 << 14,
        Width::Word => 3 << 14,
    }
}

/// Bytes per descriptor (under the 8,191 the length field holds).
const CHUNK: u32 = dma_map::CHUNK as u32;

#[repr(C, align(16))]
struct Descriptors([[u32; 4]; dma_map::TOTAL]);

/// Every channel's ring of descriptor slots, each sized by the channel map
/// (`dma_map`); the flags in `rt` hand each channel out once, so each ring
/// has one user.
static mut CHAINS: Descriptors = Descriptors([[0; 4]; dma_map::TOTAL]);

/// The DMA channel handed out by [`crate::rt::take_dma`].
pub struct Dma {
    ch: u32,
    request: u8,
    /// The transfer is paced by `request` (a device FIFO), not memory to
    /// memory: stopping unmaps the request line.
    paced: bool,
    /// The armed transfer's buffer (address, length) and direction.
    armed: Option<(u32, u32, bool)>,
    /// The armed transfer's descriptors, streamed through the chain.
    stream: Option<Stream>,
    /// The armed transfer was written whole, links and all, before the
    /// controller started: it can't stop short, so polls need only `DCSR`.
    whole: bool,
    /// The running ring: the engine reading it out to a device, or, when
    /// `inward`, a device looped into it (an intake). One field for both:
    /// a channel runs one or the other, and every image holding a `Dma`
    /// by value carries one ring, not two (the stack rule: rp-storfast).
    ring: Option<Ring>,
    /// The running ring is an intake.
    inward: bool,
}

fn write(addr: usize, v: u32) {
    // SAFETY: a DMA controller register (PXA27x memory map), at its address
    // in the map in use (`devmap::va`: identity under the bring-up map, the
    // kernel's window under the kernel's); only the one `Dma` writes them.
    unsafe { (crate::devmap::va(addr) as *mut u32).write_volatile(v) }
}

fn read(addr: usize) -> u32 {
    // SAFETY: as in `write`.
    unsafe { (crate::devmap::va(addr) as *const u32).read_volatile() }
}

/// Whether channel `ch` moves data now, whoever started it (R659: a ring
/// plays on with no thread near it). Reads one status register.
pub(crate) fn runs(ch: u32) -> bool {
    let s = read(dcsr(ch));
    s & DCSR_RUN != 0 && s & DCSR_STOPINTR == 0
}

/// `cargo xtask emu-volts` alone: the audio's channel set running with no
/// request to move anything, or stopped. Never on the X51v, and never with
/// a ring on it. (Not inlined: its symbol shows which images hold it.)
#[inline(never)]
pub fn hold_audio_for_test(on: bool) {
    let ch = dma_map::AUDIO;
    write(dcsr(ch), 0);
    if on {
        let at = phys((&raw const CHAINS) as u32);
        write(dsadr(ch), at);
        write(dtadr(ch), at);
        write(dtadr(ch) + 4, DCMD_FLOWSRC | DCMD_SIZE32 | (3 << 14) | 32);
        // (bit 30: no descriptor to fetch)
        write(dcsr(ch), DCSR_RUN | 1 << 30);
    }
}

impl Dma {
    /// The DMA channel `ch` (the caller owns it; see [`crate::rt::take_dma`]).
    pub(crate) const fn new(ch: u32) -> Self {
        Self {
            ch,
            request: 0,
            paced: false,
            armed: None,
            stream: None,
            whole: false,
            ring: None,
            inward: false,
        }
    }

    /// The channel's registers, read only (for logs): `DCSR`, `DDADR`,
    /// `DSADR`, `DTADR`, and the paced request's `DRCMR`.
    #[must_use]
    pub fn registers(&self) -> [u32; 5] {
        [
            read(dcsr(self.ch)),
            read(ddadr(self.ch)),
            read(dsadr(self.ch)),
            read(dtadr(self.ch)),
            read(drcmr(self.request)),
        ]
    }

    /// Why the running ring's last failed end failed, and the registers
    /// it read then (`DDADR`, `DSADR`, `DCSR` said stopped): for logs.
    #[must_use]
    pub fn ring_failure(&self) -> Option<(&'static str, [u32; 2], bool)> {
        let (why, s) = self.out()?.failure()?;
        Some((why, [s.ddadr, s.dsadr], s.stopped))
    }

    /// The running ring when the engine reads it out.
    fn out(&self) -> Option<Ring> {
        self.ring.filter(|_| !self.inward)
    }

    /// The running ring when a device loops into it.
    fn inn(&self) -> Option<Ring> {
        self.ring.filter(|_| self.inward)
    }

    /// Stops the channel and waits until it says it has stopped
    /// (`DCSR.STOPINTR`, bounded). A channel only stops once its current
    /// transfer step ends; until then it still reads its descriptors and
    /// takes no new descriptor address, so nothing may rewrite its chain or
    /// registers before this (2026-10-18: a ring restarted right after a
    /// stop stalled on the X51v, where one restarted seconds later played).
    fn halt(&mut self) -> bool {
        write(dcsr(self.ch), 0);
        for _ in 0..HALT_POLLS {
            if read(dcsr(self.ch)) & DCSR_STOPINTR != 0 {
                return true;
            }
        }
        false
    }

    /// This channel's ring of descriptor slots (its slice of the shared
    /// array).
    fn chain(&mut self) -> &'static mut [[u32; 4]] {
        let (at, n) = (dma_map::first(self.ch), dma_map::descriptors(self.ch));
        // SAFETY: each channel's slice is touched only by its one `Dma`
        // (handed out once by `rt::take_dma`, only for listed channels:
        // slices don't overlap). While the controller runs, only slots it
        // has finished with are written (`dmachain`); the ring's slots are
        // written only while it is stopped.
        unsafe {
            let all: &'static mut Descriptors = &mut *core::ptr::addr_of_mut!(CHAINS);
            &mut all.0[at..at + n]
        }
    }

    /// Fills the chain with a ring of `len` bytes at `addr` looped into
    /// `port` (cut by [`dmaring::cut`]) and starts the channel; `None` if
    /// it can't be cut.
    fn program_ring(&mut self, port: Port, addr: u32, len: u32) -> Option<Ring> {
        self.halt();
        let chain = self.chain();
        let base = chain.as_ptr() as u32;
        let cmd = DCMD_INCSRC | DCMD_FLOWTRG | DCMD_SIZE32 | width(port.width);
        let ring = Ring::start(addr, len, port.addr, cmd, chain, base)?;
        // The controller reads the chain from memory.
        cpu::clean_range(base, 16 * ring.pieces());
        write(dcsr(self.ch), 0);
        write(drcmr(port.request), DRCMR_MAPVLD | self.ch);
        write(ddadr(self.ch), base);
        write(dcsr(self.ch), DCSR_RUN);
        self.request = port.request;
        self.paced = true;
        Some(ring)
    }

    /// The registers, `DCSR` first (once it says stopped, the others read
    /// after it are final).
    fn seen(&self) -> Seen {
        let stopped = read(dcsr(self.ch)) & DCSR_STOPINTR != 0;
        self.snapshot(stopped)
    }

    /// The address registers, agreeing with each other
    /// ([`dmachain::snapshot`]; `stopped` is `DCSR`'s, read first).
    fn snapshot(&self, stopped: bool) -> Seen {
        let ch = self.ch;
        dmachain::snapshot(stopped, |a| {
            read(match a {
                Addr::Ddadr => ddadr(ch),
                Addr::Dsadr => dsadr(ch),
                Addr::Dtadr => dtadr(ch),
            })
        })
    }

    /// Starts streaming `shape`: the first descriptors written, the chain
    /// cleaned, the channel run from its first slot, paced by `request` or
    /// memory to memory. `false` if the shape is refused.
    fn begin(&mut self, shape: Shape, request: Option<u8>) -> bool {
        let ok = self.prime(shape, request);
        if ok {
            write(dcsr(self.ch), DCSR_RUN);
        }
        ok
    }

    /// Everything of [`begin`](Self::begin) but the channel's start.
    fn prime(&mut self, shape: Shape, request: Option<u8>) -> bool {
        self.halt();
        let chain = self.chain();
        let base = chain.as_ptr() as u32;
        let Some(stream) = Stream::start(shape, chain, base) else {
            return false;
        };
        // The controller reads the chain from memory: the slots written
        // (the first ones; a short transfer uses few of the ring's).
        cpu::clean_range(base, 16 * stream.written());
        write(dcsr(self.ch), 0);
        if let Some(r) = request {
            write(drcmr(r), DRCMR_MAPVLD | self.ch);
            self.request = r;
        }
        write(ddadr(self.ch), base);
        self.paced = request.is_some();
        self.whole = stream.written() == stream.count();
        self.stream = Some(stream);
        true
    }

    fn arm(&mut self, port: Port, addr: u32, len: usize, to_device: bool) -> bool {
        let ok = self.hold(port, addr, len, to_device);
        if ok {
            write(dcsr(self.ch), DCSR_RUN);
        }
        ok
    }

    /// Everything of [`arm`](Self::arm) but the channel's start.
    fn hold(&mut self, port: Port, addr: u32, len: usize, to_device: bool) -> bool {
        self.hold_sized(port, addr, len, to_device, DCMD_SIZE32)
    }

    /// [`DmaEngine::arm_to_device`] with the burst size (8, 16 or 32 bytes):
    /// how a FIFO takes its last words may depend on it (the USB port's,
    /// R1512). `false` also for any other burst.
    pub fn arm_to_device_sized(&mut self, port: Port, buf: &[u8], burst: u32) -> bool {
        let Some(size) = dcmd_size(burst) else {
            return false;
        };
        let ok = self.hold_sized(port, buf.as_ptr() as u32, buf.len(), true, size);
        if ok {
            write(dcsr(self.ch), DCSR_RUN);
        }
        ok
    }

    fn hold_sized(
        &mut self,
        port: Port,
        addr: u32,
        len: usize,
        to_device: bool,
        size: u32,
    ) -> bool {
        // Whole cache lines only: a line shared with other data could be
        // dirtied by the CPU mid-transfer and written back over what the
        // device wrote. Callers fall back to programmed I/O.
        let Ok(len) = u32::try_from(len) else {
            return false;
        };
        // A send only reads memory: its buffer starts on a line (cleaned
        // whole below) and may end anywhere (a UART's packet, M7a); the
        // channel's DALGN lets the length be any byte.
        let lines = if to_device {
            addr & (cpu::LINE - 1) == 0
        } else {
            (addr | len) & (cpu::LINE - 1) == 0
        };
        if self.armed.is_some() || self.ring.is_some() || !lines || len == 0 {
            return false;
        }
        let any = read(DALGN);
        write(
            DALGN,
            if len & 7 != 0 {
                any | 1 << self.ch
            } else {
                any & !(1 << self.ch)
            },
        );
        let cmd = size | width(port.width);
        let shape = if to_device {
            Shape {
                src: phys(addr),
                dst: port.addr,
                src_step: CHUNK,
                dst_step: 0,
                chunk: CHUNK,
                len,
                cmd: DCMD_INCSRC | DCMD_FLOWTRG | cmd,
            }
        } else {
            Shape {
                src: port.addr,
                dst: phys(addr),
                src_step: 0,
                dst_step: CHUNK,
                chunk: CHUNK,
                len,
                cmd: DCMD_INCTRG | DCMD_FLOWSRC | cmd,
            }
        };
        // Dirty lines would overwrite what the device writes when evicted;
        // for writes, memory must hold what the CPU wrote.
        cpu::clean_invalidate_range(addr, len);
        if !self.prime(shape, Some(port.request)) {
            return false;
        }
        self.armed = Some((addr, len, to_device));
        true
    }

    /// Starts a memory-to-memory copy of `src` (SDRAM, whole cache lines,
    /// any length) to physical address `dst` in device memory that the
    /// CPU doesn't cache (2700G local memory): no request line, the
    /// controller runs at its own pace while the CPU does other work.
    /// Finish with [`DmaEngine::done`] (each poll also feeds the chain).
    /// `false` if refused (busy, not whole lines, or `dst` not word
    /// aligned).
    pub fn arm_copy_to_device_memory(&mut self, src: &[u8], dst: u32) -> bool {
        self.arm_copy_to_device_memory_shaped(src, dst, 32, Some(Width::Word))
    }

    /// [`Self::arm_copy_to_device_memory`] with the burst size (`8`, `16`
    /// or `32` bytes) and the width field (`None`: 0) chosen: the gate's
    /// P12 sweep into 2700G memory. `false` also for any other burst.
    pub fn arm_copy_to_device_memory_shaped(
        &mut self,
        src: &[u8],
        dst: u32,
        burst: u32,
        w: Option<Width>,
    ) -> bool {
        let Some(size) = dcmd_size(burst) else {
            return false;
        };
        let addr = src.as_ptr() as u32;
        let Ok(len) = u32::try_from(src.len()) else {
            return false;
        };
        if self.armed.is_some()
            || self.ring.is_some()
            || (addr | len) & (cpu::LINE - 1) != 0
            || dst & 3 != 0
            || len == 0
        {
            return false;
        }
        // The controller reads memory, not the cache.
        cpu::clean_range(addr, len);
        let shape = Shape {
            src: phys(addr),
            dst,
            src_step: CHUNK,
            dst_step: CHUNK,
            chunk: CHUNK,
            len,
            cmd: DCMD_INCSRC | DCMD_INCTRG | size | w.map_or(0, width),
        };
        if !self.begin(shape, None) {
            return false;
        }
        self.armed = Some((addr, len, true));
        true
    }

    /// `src`, rows of `wide` bytes one after another, made ready to go to
    /// physical `dst` in device memory the CPU doesn't cache, `step` bytes
    /// from a row to the next, by `chain` (4 words a row, on 16 bytes),
    /// built here: a [`dmaqueue::Piece`] for a queue. Neither may be written
    /// until the queue says it is over. `None` where the rows don't lie so:
    /// on 8 bytes, whole rows, `step` whole lines, a row that begins inside
    /// a line of `dst` ending in it (no burst over a line's edge), `chain`
    /// long enough.
    pub fn rows_piece(
        chain: &mut [u32],
        src: &[u8],
        wide: usize,
        dst: u32,
        step: u32,
    ) -> Option<dmaqueue::Piece> {
        const EDGE: u32 = cpu::LINE - 1;
        let addr = src.as_ptr() as u32;
        let len = u32::try_from(src.len()).ok()?;
        let row = u32::try_from(wide).ok()?;
        if row == 0
            || !row.is_multiple_of(8)
            || row > dmachain::CHAIN_MOST
            || len == 0
            || !len.is_multiple_of(row)
            || step & EDGE != 0
            || (addr | dst) & 7 != 0
            || (dst & EDGE != 0 && (dst & EDGE) + row > EDGE + 1)
        {
            return None;
        }
        let rows = src.len() / wide;
        let chain = chain.get_mut(..4 * rows)?;
        let (from, first) = (phys(addr), chain.as_ptr() as u32);
        if !first.is_multiple_of(16) {
            return None;
        }
        for (k, d) in chain.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let k = k as u32;
            let next = (k as usize + 1 < rows).then(|| phys(first) + 16 * (k + 1));
            *d = dmachain::chain_descriptor(next, from + k * row, dst + k * step, row);
        }
        // The controller reads memory, not the cache.
        cpu::clean_range(addr, len);
        cpu::clean_range(first, 16 * rows as u32);
        Some(dmaqueue::Piece {
            first: phys(first),
            last: phys(first) + 16 * (rows as u32 - 1),
            start: from,
            end: from + len,
        })
    }

    /// Bytes that lie together in RAM or the SRAM at the bus's address
    /// `from`, each of `runs` its place past `from`, the bus's address it
    /// goes to in device memory and its length, made a [`dmaqueue::Piece`]
    /// by `chain` (on 16 bytes, four words a run): as [`Self::rows_piece`],
    /// for memory whose cache the caller cleaned. The runs follow each other
    /// without a gap. How many runs it took, as `chain` has room.
    pub fn runs_piece(
        chain: &mut [u32],
        from: u32,
        runs: &mut dyn Iterator<Item = (u32, u32, u32)>,
    ) -> Option<dmaqueue::Piece> {
        let first = chain.as_ptr() as u32;
        if !first.is_multiple_of(16) {
            return None;
        }
        let (mut n, mut end, mut start) = (0, from, from);
        for d in chain.as_chunks_mut::<4>().0 {
            let Some((off, dst, len)) = runs.next() else {
                break;
            };
            let src = from + off;
            if n == 0 {
                (start, end) = (src, src);
            }
            if (src | dst | len) & 15 != 0 || len == 0 || len > dmachain::CHAIN_MOST || src != end {
                return None;
            }
            n += 1;
            end = src + len;
            // (each goes on to the next; the last is mended below)
            *d = dmachain::chain_descriptor(Some(phys(first) + 16 * n), src, dst, len);
        }
        let last = n.checked_sub(1)? as usize;
        chain[4 * last] = dmachain::CHAIN_STOP;
        cpu::clean_range(first, 16 * n);
        Some(dmaqueue::Piece {
            first: phys(first),
            last: phys(first) + 16 * last as u32,
            start,
            end,
        })
    }

    /// Runs a chain the caller built ([`chain_descriptor`], 4 words each,
    /// linked in order, the last ending it), memory to memory with no
    /// request line: ref_rp's frame into the TA window (ref-rp.md step 4f).
    /// The chain is cleaned to memory here and the channel let take any
    /// byte alignment (`DALGN`); the sources the descriptors name must be
    /// in memory already (the caller cleans them: they are not one range).
    /// Finish with [`DmaEngine::done`]. `false` if refused (busy, empty,
    /// not 16-byte aligned, or not whole descriptors).
    pub fn arm_chain(&mut self, chain: &[u32]) -> bool {
        self.arm_chain_paced(chain, None)
    }

    /// A ring at physical `addr` (whole lines, cleaned to memory by the
    /// caller): [`DmaRing::start`]'s work for a ring the caller translated
    /// itself, Game Mode's game's (`SYS_DMA_CTL`, os-build.md O4c-5: the
    /// kernel checks the game's ring is its own, contiguous memory).
    pub fn start_ring_at(&mut self, port: Port, addr: u32, len: u32) -> bool {
        if self.armed.is_some()
            || self.ring.is_some()
            || dmaring::cut(len, dma_map::descriptors(self.ch) as u32).is_none()
            || addr & (cpu::LINE - 1) != 0
        {
            return false;
        }
        self.ring = self.program_ring(port, addr, len);
        let Some(ring) = self.ring else {
            return false;
        };
        // Quality audit C56: until the first piece is loaded, `DSADR` is
        // the previous transfer's (inside this ring when it was stopped and
        // started again) and `position` would report it. The load takes a
        // descriptor fetch; bounded, and a ring that never loads is refused.
        for _ in 0..FIRST_LOAD_POLLS {
            if ring.first_loaded(self.seen()) {
                return true;
            }
        }
        DmaRing::stop(self);
        false
    }

    /// [`Self::arm_chain`] paced by peripheral request line `request`
    /// (its `DRCMR` mapped to this channel; the descriptors' flow bits
    /// name which side waits), or memory to memory for `None`: Game Mode's
    /// game's chains, built in its memory and checked by the kernel
    /// (`SYS_DMA_CHAIN`, os-build.md O4c-5).
    pub fn arm_chain_paced(&mut self, chain: &[u32], request: Option<u8>) -> bool {
        let base = chain.as_ptr() as u32;
        let Ok(len) = u32::try_from(chain.len() * 4) else {
            return false;
        };
        if self.armed.is_some()
            || self.ring.is_some()
            || chain.is_empty()
            || !chain.len().is_multiple_of(4)
            || base & 15 != 0
        {
            return false;
        }
        self.halt();
        cpu::clean_range(base, len);
        write(DALGN, read(DALGN) | 1 << self.ch);
        write(dcsr(self.ch), 0);
        if let Some(r) = request {
            write(drcmr(r), DRCMR_MAPVLD | self.ch);
            self.request = r;
        }
        write(ddadr(self.ch), base);
        write(dcsr(self.ch), DCSR_RUN);
        self.paced = request.is_some();
        self.whole = true;
        self.stream = None;
        self.armed = Some((base, len, true));
        true
    }

    /// Starts a memory-to-memory copy of `src` into `dst`, both SDRAM
    /// (identity-mapped, as under the bring-up map), whole cache lines and
    /// the same length: the controller as a general copy engine while the
    /// CPU does other work (the performance gate's C11). Finish with
    /// [`DmaEngine::done`]. `false` if refused (busy, the lengths differ,
    /// not whole lines, empty).
    pub fn arm_copy(&mut self, src: &[u8], dst: &mut [u8]) -> bool {
        self.arm_copy_shaped(src, dst, 32, Some(Width::Word))
    }

    /// [`Self::arm_copy`] with the burst size (`8`, `16` or `32` bytes,
    /// DCMD SIZE) and the width field (`None`: 0) chosen: the gate's C11
    /// sweep. `false` also for any other burst.
    pub fn arm_copy_shaped(
        &mut self,
        src: &[u8],
        dst: &mut [u8],
        burst: u32,
        w: Option<Width>,
    ) -> bool {
        let Some(size) = dcmd_size(burst) else {
            return false;
        };
        let (s, d) = (src.as_ptr() as u32, dst.as_mut_ptr() as u32);
        let Ok(len) = u32::try_from(src.len()) else {
            return false;
        };
        if self.armed.is_some()
            || self.ring.is_some()
            || src.len() != dst.len()
            || (s | d | len) & (cpu::LINE - 1) != 0
            || len == 0
        {
            return false;
        }
        // The controller reads memory, not the cache; and lines the CPU
        // holds of the destination would overwrite what it writes.
        cpu::clean_range(s, len);
        cpu::clean_invalidate_range(d, len);
        let shape = Shape {
            src: phys(s),
            dst: phys(d),
            src_step: CHUNK,
            dst_step: CHUNK,
            chunk: CHUNK,
            len,
            cmd: DCMD_INCSRC | DCMD_INCTRG | size | w.map_or(0, width),
        };
        if !self.begin(shape, None) {
            return false;
        }
        self.armed = Some((d, len, false));
        true
    }

    /// Starts a copy of device memory from physical `src` (2700G local
    /// memory, which the CPU doesn't cache) into `dst` (SDRAM, whole cache
    /// lines) in 32-byte bursts: [`Self::arm_copy_to_device_memory`] the
    /// other way (R25). Finish with [`DmaEngine::done`]. `false` if refused
    /// (busy, not whole lines, `src` not word aligned).
    pub fn arm_copy_from_device_memory(&mut self, src: u32, dst: &mut [u8]) -> bool {
        let addr = dst.as_mut_ptr() as u32;
        let Ok(len) = u32::try_from(dst.len()) else {
            return false;
        };
        if self.armed.is_some()
            || self.ring.is_some()
            || (addr | len) & (cpu::LINE - 1) != 0
            || src & 3 != 0
            || len == 0
        {
            return false;
        }
        // Dirty lines would overwrite what the controller writes.
        cpu::clean_invalidate_range(addr, len);
        let shape = Shape {
            src,
            dst: phys(addr),
            src_step: CHUNK,
            dst_step: CHUNK,
            chunk: CHUNK,
            len,
            cmd: DCMD_INCSRC | DCMD_INCTRG | DCMD_SIZE32 | width(Width::Word),
        };
        if !self.begin(shape, None) {
            return false;
        }
        self.armed = Some((addr, len, false));
        true
    }

    /// Starts a memory-to-memory copy into `dst` (SDRAM, whole cache lines)
    /// from device memory the CPU doesn't cache, read `window` bytes at a
    /// time from the same physical address `src`: for a device whose data
    /// register repeats across a window (a CompactFlash card's common
    /// memory 0x400-0x7FF, docs/research/storage-speed.md), one descriptor per
    /// window. No request line: the caller starts it only when the device
    /// has the data (DRQ). Finish with [`DmaEngine::done`]. `false` if
    /// refused (busy, not whole lines, `dst` not whole windows, a window
    /// over 4 KiB, or `src` not word aligned).
    pub fn arm_copy_from_device_window(&mut self, src: u32, window: usize, dst: &mut [u8]) -> bool {
        let addr = dst.as_mut_ptr() as u32;
        let (Ok(len), Ok(window)) = (u32::try_from(dst.len()), u32::try_from(window)) else {
            return false;
        };
        if self.armed.is_some()
            || self.ring.is_some()
            || (addr | len) & (cpu::LINE - 1) != 0
            || src & 3 != 0
            || window == 0
            || window > CHUNK
            || len == 0
            || !len.is_multiple_of(window)
        {
            return false;
        }
        // Dirty lines would overwrite what the controller writes.
        cpu::clean_invalidate_range(addr, len);
        let shape = Shape {
            src,
            dst: phys(addr),
            src_step: 0,
            dst_step: window,
            chunk: window,
            len,
            cmd: DCMD_INCSRC | DCMD_INCTRG | DCMD_SIZE32 | width(Width::Word),
        };
        if !self.begin(shape, None) {
            return false;
        }
        self.armed = Some((addr, len, false));
        true
    }

    /// Bytes the armed transfer has moved so far (diagnostics: where a
    /// paced transfer stalled), from the channel's current memory address;
    /// `None` if nothing is armed.
    pub fn moved(&mut self) -> Option<u32> {
        let (addr, len, to_device) = self.armed?;
        // DSADR (to a device) or DTADR (from one): the memory side.
        let at = read(ddadr(self.ch) + if to_device { 4 } else { 8 });
        Some(at.wrapping_sub(phys(addr)).min(len))
    }

    // One copy: `done` alone ends a transfer five ways (the loader is at
    // its size budget).
    #[inline(never)]
    fn stop(&mut self) {
        self.halt();
        if self.paced {
            write(drcmr(self.request), 0);
        }
        self.stream = None;
        if let Some((addr, len, to_device)) = self.armed.take()
            && !to_device
        {
            // What the device wrote, not stale lines.
            cpu::clean_invalidate_range(addr, len);
        }
    }
}

impl DmaEngine for Dma {
    fn arm_from_device(&mut self, port: Port, buf: &mut [u8]) -> bool {
        let (addr, len) = (buf.as_mut_ptr() as u32, buf.len());
        self.arm(port, addr, len, false)
    }

    fn arm_to_device(&mut self, port: Port, buf: &[u8]) -> bool {
        let (addr, len) = (buf.as_ptr() as u32, buf.len());
        self.arm(port, addr, len, true)
    }

    fn ready_to_device(&mut self, port: Port, buf: &[u8]) -> bool {
        self.hold(port, buf.as_ptr() as u32, buf.len(), true)
    }

    fn go(&mut self) {
        if self.armed.is_some() {
            write(dcsr(self.ch), DCSR_RUN);
        }
    }

    fn done(&mut self) -> Option<bool> {
        self.armed?;
        let s = read(dcsr(self.ch));
        if s & DCSR_BUSERR != 0 {
            self.stop();
            return Some(false);
        }
        if self.whole {
            // Nothing to top up and no stop short of the end: the one
            // register the pre-streaming chain read (the emulator's SD
            // benches lost 4-26% to full polls on short reads, 2026-10-15).
            if s & DCSR_STOPINTR == 0 {
                return None;
            }
            self.stop();
            return Some(true);
        }
        // DCSR first: when it says stopped, the address registers read
        // after it are final.
        let seen = self.snapshot(s & DCSR_STOPINTR != 0);
        let mut stream = self.stream?;
        let chain = self.chain();
        let base = chain.as_ptr() as u32;
        // Each new descriptor reaches memory before the link to it.
        let next = stream.poll(chain, seen, &mut |slot| {
            cpu::clean_range(base + 16 * slot as u32, 16);
        });
        self.stream = Some(stream);
        match next {
            Next::Running => None,
            Next::Resume(at) => {
                write(ddadr(self.ch), at);
                write(dcsr(self.ch), DCSR_RUN);
                None
            }
            Next::Done => {
                self.stop();
                Some(true)
            }
            Next::Failed => {
                self.stop();
                Some(false)
            }
        }
    }

    fn abort(&mut self) {
        self.stop();
    }

    fn left(&mut self) -> Option<usize> {
        let (_, len, _) = self.armed?;
        // (until the first descriptor is loaded the addresses are the last
        // transfer's, quality audit C56: all of it is still to come)
        let first = self.chain().as_ptr() as u32;
        let moved = if read(ddadr(self.ch)) & !0xF == first {
            0
        } else {
            Self::moved(self)?
        };
        Some((len - moved) as usize)
    }
}

impl rp_hal_api::DmaTake for Dma {
    fn moved(&mut self) -> Option<usize> {
        if self.armed.is_none() {
            return Some(0);
        }
        // DDADR first: once it has left the first descriptor, DTADR is this
        // transfer's (quality audit C56; night-radios-rp-radios-4: a look
        // right behind the start took the last buffer's address for 2,048
        // bytes received)
        let base = self.chain().as_ptr() as u32;
        (read(ddadr(self.ch)) & !0xF != base).then(|| Self::moved(self).unwrap_or(0) as usize)
    }

    fn take(&mut self, _: &mut [u8]) -> usize {
        // the burst under way ends first: the address read after is final
        self.halt();
        let n = rp_hal_api::DmaTake::moved(self).unwrap_or(0);
        self.stop();
        n
    }
}

impl WindowDma for Dma {
    fn arm_from_window(&mut self, src: u32, window: usize, buf: &mut [u8]) -> bool {
        self.arm_copy_from_device_window(src, window, buf)
    }

    fn done(&mut self) -> Option<bool> {
        DmaEngine::done(self)
    }

    fn abort(&mut self) {
        DmaEngine::abort(self);
    }
}

/// The channel as a queue of rows' pieces has it ([`Dma::rows_piece`]).
impl dmaqueue::Channel for Dma {
    fn run(&mut self, piece: &dmaqueue::Piece) {
        self.halt();
        write(DALGN, read(DALGN) | 1 << self.ch);
        write(dcsr(self.ch), 0);
        write(ddadr(self.ch), piece.first);
        write(dcsr(self.ch), DCSR_RUN);
        // Until its first descriptor is loaded the source address is an
        // earlier piece's (a fetch; bounded: one that never loads is late).
        for _ in 0..FIRST_LOAD_POLLS {
            let at = read(dsadr(self.ch));
            if at == piece.start || piece.reached(at) {
                break;
            }
        }
    }

    fn link(&mut self, last: u32, first: u32) {
        // (RAM stays at its own address: `phys`)
        let at = last as *mut u32;
        // SAFETY: a last descriptor of a chain `rows_piece` built, whose
        // piece its queue still holds: nothing else writes it, and the
        // controller only reads it.
        unsafe { at.write_volatile(first) };
        cpu::clean_range(at as u32, 16);
    }

    fn look(&mut self) -> Look {
        let s = read(dcsr(self.ch));
        // (its place read after its state: once stopped it is final)
        let at = read(dsadr(self.ch));
        if s & DCSR_BUSERR != 0 {
            Look::Failed
        } else if s & DCSR_STOPINTR != 0 {
            Look::Stopped(at)
        } else {
            Look::Runs(at)
        }
    }
}

/// The channel as [`Ring::end_at`] needs it.
struct RingChannel<'a>(&'a mut Dma);

impl dmaring::Engine for RingChannel<'_> {
    fn seen(&mut self) -> Seen {
        self.0.seen()
    }

    fn link(&mut self, slot: usize, word: u32) {
        let chain = self.0.chain();
        chain[slot][0] = word;
        cpu::clean_range(chain.as_ptr() as u32 + 16 * slot as u32, 16);
    }

    fn restart(&mut self, at: u32) {
        write(ddadr(self.0.ch), at);
        write(dcsr(self.0.ch), DCSR_RUN);
    }
}

impl rp_hal_api::DmaIntake for Dma {
    fn start_intake(&mut self, port: Port, ring: &[u8]) -> bool {
        let addr = ring.as_ptr() as u32;
        let Ok(len) = u32::try_from(ring.len()) else {
            return false;
        };
        if self.armed.is_some()
            || self.ring.is_some()
            || dmaring::cut(len, dma_map::descriptors(self.ch) as u32).is_none()
            || addr & (cpu::LINE - 1) != 0
        {
            return false;
        }
        // No dirty line of the ring may be written back over what the
        // engine puts there.
        cpu::clean_invalidate_range(addr, len);
        self.halt();
        let chain = self.chain();
        let base = chain.as_ptr() as u32;
        let cmd = DCMD_INCTRG | DCMD_FLOWSRC | DCMD_SIZE32 | width(port.width);
        let Some(r) = Ring::start_in(phys(addr), len, port.addr, cmd, chain, base) else {
            return false;
        };
        cpu::clean_range(base, 16 * r.pieces());
        write(dcsr(self.ch), 0);
        write(drcmr(port.request), DRCMR_MAPVLD | self.ch);
        write(ddadr(self.ch), base);
        write(dcsr(self.ch), DCSR_RUN);
        self.request = port.request;
        self.paced = true;
        self.ring = Some(r);
        self.inward = true;
        // the first piece loaded (its target inside the ring), bounded
        for _ in 0..FIRST_LOAD_POLLS {
            if r.offset(read(dtadr(self.ch))).is_some() {
                return true;
            }
        }
        self.stop_intake();
        false
    }

    fn written_to(&mut self) -> Option<usize> {
        // DTADR: the target address the channel writes next.
        let at = self.inn()?.offset(read(dtadr(self.ch)))?;
        Some(at as usize)
    }

    fn taking(&mut self, part: &[u8]) {
        let (at, len) = (part.as_ptr() as u32, part.len() as u32);
        if let Some(r) = self.inn()
            && r.offset(phys(at)).is_some()
            && r.offset(phys(at) + len - 1).is_some()
        {
            cpu::clean_invalidate_range(at, len);
        }
    }

    fn stop_intake(&mut self) {
        if self.inward {
            self.inward = false;
            self.ring = None;
            self.halt();
            write(drcmr(self.request), 0);
        }
    }
}

/// Register reads a ring's start waits at most for the first piece's load
/// (a descriptor fetch: far fewer; not measured on the X51v).
const FIRST_LOAD_POLLS: u32 = 10_000;

impl DmaRing for Dma {
    fn start(&mut self, port: Port, ring: &[u8]) -> bool {
        let addr = ring.as_ptr() as u32;
        let Ok(len) = u32::try_from(ring.len()) else {
            return false;
        };
        // At least two pieces, whole lines (`dmaring::cut`): the engine can
        // be reading one part while the CPU refills another.
        if self.armed.is_some()
            || self.ring.is_some()
            || dmaring::cut(len, dma_map::descriptors(self.ch) as u32).is_none()
            || addr & (cpu::LINE - 1) != 0
        {
            return false;
        }
        cpu::clean_range(addr, len);
        self.start_ring_at(port, phys(addr), len)
    }

    fn position(&mut self) -> Option<usize> {
        // DSADR: the source address the channel reads next.
        let at = self.out()?.offset(read(dsadr(self.ch)))?;
        Some(at as usize)
    }

    fn filled(&mut self, part: &[u8]) {
        let (at, len) = (part.as_ptr() as u32, part.len() as u32);
        if let Some(r) = self.out()
            && r.offset(phys(at)).is_some()
            && r.offset(phys(at) + len).is_some()
            && len <= r.pieces() * r.piece()
        {
            cpu::clean_range(at, len);
        }
    }

    fn stop(&mut self) {
        if !self.inward && self.ring.take().is_some() {
            self.halt();
            write(drcmr(self.request), 0);
        }
    }

    fn piece(&self) -> usize {
        self.out().map_or(0, |r| r.piece() as usize)
    }

    fn stopped(&mut self) -> bool {
        self.out().is_some_and(|r| r.stopped(self.seen()))
    }

    fn end_at(&mut self, at: usize) -> RingEnd {
        let (Some(mut ring), Ok(at)) = (self.out(), u32::try_from(at)) else {
            return RingEnd::Failed;
        };
        // The race's wait (four reads a poll): well over a piece (8 ms at
        // 44.1 kHz); it bounds only a failure.
        let r = ring.end_at(at, &mut RingChannel(self), HALT_POLLS);
        self.ring = Some(ring);
        r
    }
}
