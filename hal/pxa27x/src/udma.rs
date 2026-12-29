//! The DMA engine in the HAL's `user` build (`dma` there; os-build.md
//! O4c): the bare [`Dma`]'s methods, for Game Mode's game. A game never
//! writes a DMA register (the PXA270 has no IOMMU: a channel reaches every
//! byte). Each transfer's descriptors are built here, in the game's own
//! memory with its own addresses (a device side by the device's physical
//! address, as the hardware names it), and handed to the kernel in one
//! call (`SYS_DMA_CHAIN`), which checks every one, copies the chain into
//! its own memory and starts the channel. Progress is read from the
//! controller's status page, granted read only: polling costs no call.
//!
//! The audio's looping ring is the kernel's to run (`SYS_DMA_CTL`'s ring
//! operations), since its end is moved by rewriting descriptors the game
//! can't be allowed to hold; its position is read from the status page.

use rp_hal_api::{DmaEngine, DmaRing, Port, RingEnd, Width, WindowDma};
use rp_hal_user as sys;

pub use crate::dmachain::{CHAIN_MOST, CHAIN_STOP, chain_descriptor};

use crate::cpu;
use crate::devmap::va;

/// The controller's registers (PXA27x memory map), granted read only.
const BASE: usize = 0x4000_0000;
const fn dcsr(ch: u32) -> usize {
    BASE + 4 * ch as usize
}
const fn ddadr(ch: u32) -> usize {
    BASE + 0x200 + 16 * ch as usize
}

const DCSR_BUSERR: u32 = 1 << 0;
const DCSR_STOPINTR: u32 = 1 << 3;
const DCMD_INCSRC: u32 = 1 << 31;
const DCMD_INCTRG: u32 = 1 << 30;
const DCMD_FLOWSRC: u32 = 1 << 29;
const DCMD_FLOWTRG: u32 = 1 << 28;
const DCMD_SIZE32: u32 = 3 << 16;
/// Bytes per descriptor (whole pages: the kernel splits where the game's
/// pages aren't contiguous anyway).
const CHUNK: u32 = 4096;
/// Descriptors one transfer may take (256 KiB in pages): longer ones are
/// refused and the driver falls back to the CPU, as the bare engine's
/// callers do on any refusal.
const MOST: usize = 64;

fn read(addr: usize) -> u32 {
    // SAFETY: a DMA controller register in the status page the kernel
    // granted this game read only (`devmap::va` finds it).
    unsafe { (va(addr) as *const u32).read_volatile() }
}

fn width(w: Width) -> u32 {
    match w {
        Width::Byte => 1 << 14,
        Width::Half => 2 << 14,
        Width::Word => 3 << 14,
    }
}

/// The ring's state (the kernel holds its descriptors).
#[derive(Clone, Copy)]
struct Ring {
    /// Its physical base (the status page's `DSADR` minus it is the
    /// position).
    base: u32,
    len: u32,
    piece: u32,
}

/// One DMA channel the kernel lent the game.
pub struct Dma {
    ch: u32,
    /// A transfer started and not yet seen done.
    armed: bool,
    /// Made ready and not started ([`DmaEngine::ready_to_device`]): its
    /// descriptors and its request line.
    ready: Option<(usize, u8)>,
    ring: Option<Ring>,
    /// The descriptors handed over (four words each, in order).
    descs: [[u32; 4]; MOST],
}

impl Dma {
    /// Channel `ch` (the runtime's `take_dma` hands each out once).
    pub(crate) const fn lent(ch: u32) -> Option<Self> {
        Some(Self {
            ch,
            armed: false,
            ready: None,
            ring: None,
            descs: [[0; 4]; MOST],
        })
    }

    /// The channel's registers, read only (for logs): `DCSR`, `DDADR`,
    /// `DSADR`, `DTADR`, and 0 for the request map (the kernel's).
    #[must_use]
    pub fn registers(&self) -> [u32; 5] {
        let d = ddadr(self.ch);
        [read(dcsr(self.ch)), read(d), read(d + 4), read(d + 8), 0]
    }

    /// No ring failure is kept here (the kernel moves the ring's end).
    #[must_use]
    pub fn ring_failure(&self) -> Option<(&'static str, [u32; 2], bool)> {
        None
    }

    fn start(&mut self, n: usize, request: Option<u8>) -> bool {
        self.start_words(self.descs.as_ptr().cast(), n, request)
    }

    fn start_words(&mut self, at: *const u32, n: usize, request: Option<u8>) -> bool {
        if self.armed || self.ring.is_some() || n == 0 {
            return false;
        }
        // The channel and the request line in r0 (bits 8-15 the line + 1).
        let ch = self.ch | request.map_or(0, |r| (u32::from(r) + 1) << 8);
        let t0 = crate::rt::ticks();
        let r = sys::dma_chain(ch, at, n as u32);
        crate::rt::note_call(true, crate::rt::ticks().wrapping_sub(t0));
        if sys::is_err(r) {
            return false;
        }
        self.armed = true;
        true
    }

    /// Fills the descriptors for `len` bytes, each side moving or not.
    fn shape(&mut self, src: u32, dst: u32, len: u32, cmd: u32) -> Option<usize> {
        let n = len.div_ceil(CHUNK) as usize;
        if len == 0 || n > MOST {
            return None;
        }
        let (src_step, dst_step) = (
            if cmd & DCMD_INCSRC != 0 { CHUNK } else { 0 },
            if cmd & DCMD_INCTRG != 0 { CHUNK } else { 0 },
        );
        for (k, d) in self.descs[..n].iter_mut().enumerate() {
            let k = k as u32;
            let piece = (len - k * CHUNK).min(CHUNK);
            *d = [0, src + k * src_step, dst + k * dst_step, cmd | piece];
        }
        Some(n)
    }

    fn arm(&mut self, port: Port, addr: u32, len: usize, to_device: bool) -> bool {
        match self.fill(port, addr, len, to_device) {
            Some(n) => self.start(n, Some(port.request)),
            None => false,
        }
    }

    /// Everything of [`arm`](Self::arm) but the start: how many
    /// descriptors.
    fn fill(&mut self, port: Port, addr: u32, len: usize, to_device: bool) -> Option<usize> {
        // Whole cache lines only, as the bare engine: a shared line could
        // be written back over what the device wrote.
        let len = u32::try_from(len).ok()?;
        // A send only reads memory: on a line, any length (a UART's
        // packet, M7b), as the bare engine.
        let lines = if to_device {
            addr & (cpu::LINE - 1) == 0
        } else {
            (addr | len) & (cpu::LINE - 1) == 0
        };
        if self.armed || !lines || len == 0 {
            return None;
        }
        let cmd = DCMD_SIZE32 | width(port.width);
        let n = if to_device {
            self.shape(addr, port.addr, len, DCMD_INCSRC | DCMD_FLOWTRG | cmd)
        } else {
            self.shape(port.addr, addr, len, DCMD_INCTRG | DCMD_FLOWSRC | cmd)
        }?;
        cpu::clean_invalidate_range(addr, len);
        Some(n)
    }

    /// A memory-to-memory copy of `src` (whole cache lines) to `dst` in
    /// the 2700G's memory (its physical address).
    pub fn arm_copy_to_device_memory(&mut self, src: &[u8], dst: u32) -> bool {
        let addr = src.as_ptr() as u32;
        let Ok(len) = u32::try_from(src.len()) else {
            return false;
        };
        if (addr | len) & (cpu::LINE - 1) != 0 || dst & 3 != 0 || len == 0 {
            return false;
        }
        cpu::clean_range(addr, len);
        let cmd = DCMD_INCSRC | DCMD_INCTRG | DCMD_SIZE32 | width(Width::Word);
        let Some(n) = self.shape(addr, dst, len, cmd) else {
            return false;
        };
        self.start(n, None)
    }

    /// Runs a chain the caller built (four words each, in order; the
    /// links aren't read): a frame's feed of the 2700G. Its descriptors
    /// are cleaned to memory here (the kernel reads them), the sources by
    /// the caller.
    pub fn arm_chain(&mut self, chain: &[u32]) -> bool {
        if chain.is_empty() || !chain.len().is_multiple_of(4) {
            return false;
        }
        cpu::clean_range(chain.as_ptr() as u32, 4 * chain.len() as u32);
        self.start_words(chain.as_ptr(), chain.len() / 4, None)
    }

    fn stop(&mut self) {
        let _ = sys::dma_ctl(sys::DMA_ABORT | self.ch << 8, 0, 0, 0);
        self.armed = false;
        self.ready = None;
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
        self.ready = if self.ring.is_some() {
            None
        } else {
            self.fill(port, buf.as_ptr() as u32, buf.len(), true)
                .map(|n| (n, port.request))
        };
        self.ready.is_some()
    }

    fn go(&mut self) {
        // Refused by the kernel: `done` never comes, and the driver's own
        // limit ends the transfer as failed.
        if let Some((n, request)) = self.ready.take() {
            self.start(n, Some(request));
        }
    }

    fn done(&mut self) -> Option<bool> {
        if !self.armed {
            return None;
        }
        let s = read(dcsr(self.ch));
        if s & DCSR_BUSERR != 0 {
            self.stop();
            return Some(false);
        }
        if s & DCSR_STOPINTR == 0 {
            return None;
        }
        self.armed = false;
        Some(true)
    }

    fn abort(&mut self) {
        self.stop();
    }
}

impl WindowDma for Dma {
    fn arm_from_window(&mut self, src: u32, window: usize, buf: &mut [u8]) -> bool {
        // A window read (the 2700G's memory into RAM): the source moves
        // through the window, as the bare engine's.
        let addr = buf.as_mut_ptr() as u32;
        let Ok(len) = u32::try_from(buf.len()) else {
            return false;
        };
        if window == 0 || (addr | len) & (cpu::LINE - 1) != 0 || len == 0 {
            return false;
        }
        cpu::clean_invalidate_range(addr, len);
        let cmd = DCMD_INCSRC | DCMD_INCTRG | DCMD_SIZE32 | width(Width::Word);
        let Some(n) = self.shape(src, addr, len, cmd) else {
            return false;
        };
        self.start(n, None)
    }

    fn done(&mut self) -> Option<bool> {
        DmaEngine::done(self)
    }

    fn abort(&mut self) {
        DmaEngine::abort(self);
    }
}

impl DmaRing for Dma {
    fn start(&mut self, port: Port, ring: &[u8]) -> bool {
        let addr = ring.as_ptr() as u32;
        let Ok(len) = u32::try_from(ring.len()) else {
            return false;
        };
        if self.armed || self.ring.is_some() || addr & (cpu::LINE - 1) != 0 {
            return false;
        }
        cpu::clean_range(addr, len);
        let w = match port.width {
            Width::Byte => 1,
            Width::Half => 2,
            Width::Word => 4,
        };
        let op = sys::DMA_RING_START | self.ch << 8 | u32::from(port.request) << 16 | w << 24;
        let piece = sys::dma_ctl(op, addr, len, port.addr);
        if sys::is_err(piece) {
            return false;
        }
        let base = sys::dma_ctl(sys::DMA_RING_BASE | self.ch << 8, 0, 0, 0);
        if sys::is_err(base) {
            let _ = sys::dma_ctl(sys::DMA_RING_STOP | self.ch << 8, 0, 0, 0);
            return false;
        }
        self.ring = Some(Ring { base, len, piece });
        true
    }

    fn position(&mut self) -> Option<usize> {
        let r = self.ring?;
        // DSADR: the source address the channel reads next.
        let at = read(ddadr(self.ch) + 4).wrapping_sub(r.base);
        match at {
            a if a == r.len => Some(0),
            a if a < r.len => Some(a as usize),
            _ => None,
        }
    }

    fn filled(&mut self, part: &[u8]) {
        if self.ring.is_some() {
            cpu::clean_range(part.as_ptr() as u32, part.len() as u32);
        }
    }

    fn stop(&mut self) {
        if self.ring.take().is_some() {
            let _ = sys::dma_ctl(sys::DMA_RING_STOP | self.ch << 8, 0, 0, 0);
        }
    }

    fn piece(&self) -> usize {
        self.ring.map_or(0, |r| r.piece as usize)
    }

    fn stopped(&mut self) -> bool {
        self.ring.is_some() && sys::dma_ctl(sys::DMA_RING_STOPPED | self.ch << 8, 0, 0, 0) == 1
    }

    fn end_at(&mut self, at: usize) -> RingEnd {
        if self.ring.is_none() {
            return RingEnd::Failed;
        }
        let Ok(at) = u32::try_from(at) else {
            return RingEnd::Failed;
        };
        match sys::dma_ctl(sys::DMA_RING_END_AT | self.ch << 8, at, 0, 0) {
            0 => RingEnd::Running,
            1 => RingEnd::Restarted,
            2 => RingEnd::Raced,
            3 => RingEnd::Stopped,
            _ => RingEnd::Failed,
        }
    }
}
