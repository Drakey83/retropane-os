//! The MBX 2D engine of the Intel 2700G (ADR-0022): its command words, the
//! command FIFO's accounting, and a fenced command stream.
//!
//! Every word here is from docs/hw/2700g.md, "The MBX 2D engine": found in
//! Dell's driver (static analysis, no code copied) and measured on the
//! owner's X51v by `rp-mbx` where marked there. Commands are words stored
//! one after another into a 4 KiB window at `0x0FFF5000` (offset
//! [`PORT`] in the 2700G's register window); a command starts with a word
//! whose top nibble names it, and state words (surfaces, origin, key,
//! blend) stay set until replaced. The engine says nothing when it is done
//! (measured, 2026-10-14): completion is a "fence", a 1 × 1 fill of a
//! counter into a word of local memory that the CPU reads.
//!
//! Pure and host-tested; the register window comes in as a
//! [`RegisterBus`], the clock as a function, so the same code runs on the
//! device and in tests.

#![no_std]
#![forbid(unsafe_code)]

use rp_hal_api::RegisterBus;
use rp_hal_mem::load32_volatile;

/// The MBX core's registers in the 2700G register window (`0x0FFE0000`).
pub const MBX: usize = 0x4000;

/// MBX register offsets (all ones Dell's driver touches: reading any other
/// offset in the 2700G's register block can hang the bus).
pub mod reg {
    /// Core ID (`0x01020000` on the X51v).
    pub const ID: usize = 0xf00;
    /// Reset control: `0x111` asserts, 0 releases.
    pub const RESET: usize = 0x080;
    /// Interrupt status; bits 16-23 and 30 are also the command FIFO's level.
    pub const STATUS: usize = 0x12c;
    /// Interrupt enables.
    pub const ENABLE: usize = 0x130;
    /// Interrupt clear (write 1s).
    pub const CLEAR: usize = 0x134;
}

/// The 2D command window (`0x0FFF5000`) in the register window: 4 KiB,
/// written sequentially, wrapping.
pub const PORT: usize = 0x1_5000;
/// The command window's size.
pub const PORT_SIZE: usize = 0x1000;

/// A pixel format code, as the surface words carry it (bits 15-19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format(pub u32);

impl Format {
    /// 4 bpp coverage: a solid colour drawn through it (anti-aliased text).
    pub const COVERAGE4: Self = Self(0x2_8000);
    /// RGB 5:6:5.
    pub const RGB565: Self = Self(0x5_0000);
    /// 32 bits per pixel.
    pub const BPP32: Self = Self(0x6_0000);

    /// The format with code `n` (0-31), for probing codes not yet known.
    #[must_use]
    pub const fn code(n: u32) -> Self {
        Self((n & 0x1F) << 15)
    }
}

/// Pattern copy: fill with the colour.
pub const ROP_PATCOPY: u32 = 0xF0F0;
/// Source copy.
pub const ROP_SRCCOPY: u32 = 0xCCCC;
/// Ends a batch of commands (not a completion signal).
pub const FLUSH: u32 = 0x7000_0000;
/// The job-end mark: the engine sets status bit 10 ([`STATUS_JOB_END`]) when
/// it reaches this word, in order with the drawing (`rp-mbx-blend` B13a on
/// the X51v, 2026-12-07).
pub const JOB_END: u32 = 0xF000_0000;
/// Status bit 10: the engine reached a [`JOB_END`]; cleared through
/// [`reg::CLEAR`].
pub const STATUS_JOB_END: u32 = 1 << 10;
/// The FIFO's capacity in words.
pub const FIFO_WORDS: u32 = 0x1FE;
/// No scaling: the driver sends it once at start-up.
pub const SCALE_1_TO_1: u32 = 0x6080_0200;

/// The scale word: `sx` and `sy` 32nds of a source pixel a destination
/// pixel (32: 1:1; 64: half size; 16: twice), nearest pixel, no filtering
/// (rp-mbx-blend B9 on the X51v, docs/hw/2700g.md: source `(i * s) >> 5`).
/// Each is 1-1023.
#[must_use]
pub const fn scale(sx: u32, sy: u32) -> u32 {
    0x6000_0000 | (sx & 0x3FF) << 18 | (sy & 0x3FF) << 4
}

/// Operation header bit: no colour word follows.
pub const OP_NO_COLOUR: u32 = 1 << 16;
/// Operation header bit: the blend state applies (likely: Dell's
/// anti-aliased text sets it, with ROP `0xCCCC` and a 4 bpp coverage
/// source; `rp-mbx-blend` checks it).
pub const OP_BLEND: u32 = 1 << 17;
/// Operation header bit: the colour key applies (with [`OP_NO_COLOUR`], as
/// the driver sends it).
pub const OP_KEY: u32 = 1 << 20;
/// Operation header bit 24: copy bottom-up, for a destination below an
/// overlapping source (Dell's "y not positive", `0x0213f7d8`; measured on
/// the X51v, `rp-mbx-blend` B12f 2026-10-24: one row down over itself in
/// 256-pixel rows is exact with it, smeared without it or with bit 23).
/// [`copy`] sets it by itself; earlier docs read it as "right to left":
/// a copy right over itself is exact with or without it (B12f), which hid
/// what it does.
pub const OP_BOTTOM_UP: u32 = 1 << 24;
// Bit 23, Dell's "x not positive", is deliberately absent: a copy right
// over itself is exact without it (B12f), and it doesn't copy bottom-up
// (2026-10-14, B12f).

/// The blend state Dell's driver sets for anti-aliased text.
pub const BLEND_DELL_TEXT: u32 = 0x0910_0000;

/// A coordinate word: 13-bit x and y.
#[must_use]
pub fn xy(x: u16, y: u16) -> u32 {
    u32::from(x & 0x1FFF) << 16 | u32::from(y & 0x1FFF)
}

/// A destination surface word pair. `stride` is in bytes and may be
/// negative (15-bit two's complement: the surface then walks up through
/// memory; measured 2026-10-14).
#[must_use]
pub fn dest(format: Format, addr: usize, stride: i32) -> [u32; 2] {
    [
        0xA000_0000 | format.0 | (stride as u32 & 0x7FFF),
        addr as u32 & 0x03FF_FFFC,
    ]
}

/// A source surface word pair (as [`dest`]).
#[must_use]
pub fn source(format: Format, addr: usize, stride: i32) -> [u32; 2] {
    [
        0x9400_0000 | format.0 | (stride as u32 & 0x7FFF),
        addr as u32 & 0x03FF_FFFC,
    ]
}

/// The source origin: where in the source the rectangle starts.
#[must_use]
pub fn origin(sx: u16, sy: u16) -> u32 {
    0x3000_0000 | u32::from(sx & 0x1FFF) << 14 | u32::from(sy & 0x1FFF)
}

/// The colour key: source pixels whose bits under `mask` equal `key`
/// leave the destination as it was (with [`OP_KEY`]). `key(0, 0)` with no
/// `OP_KEY` is the driver's "key off".
#[must_use]
pub fn key(key: u32, mask: u32) -> [u32; 3] {
    [0x2000_0001, key, mask]
}

/// The blend state word (`0x20000004, value`): stays set until replaced,
/// across images too (the 2700G isn't reset between them).
#[must_use]
pub fn blend(value: u32) -> [u32; 2] {
    [0x2000_0004, value]
}

/// The largest coordinate a coordinate word holds (13 bits, [`xy`]).
pub const MAX_COORD: u16 = 0x1FFF;

/// Whether `[x0, x1) × [y0, y1)` is a rectangle the engine draws as asked:
/// not empty, not inverted, inside the 13-bit coordinate fields. On the
/// X51v a fill with `y1 < y0` doesn't draw nothing: it wrote far past its
/// surface, over a picture 4.5 MiB on (`rp-gpubench` run P2L, 2026-10-21;
/// quality audit C47), and a coordinate past 13 bits wraps. Every command
/// with a rectangle checks it and is refused (`None`) otherwise.
#[must_use]
pub const fn drawable((x0, y0, x1, y1): (u16, u16, u16, u16)) -> bool {
    x0 < x1 && y0 < y1 && x1 <= MAX_COORD && y1 <= MAX_COORD
}

/// A solid fill of `[x0, x1) × [y0, y1)` with `color` into the surface at
/// local-memory offset `addr`, `stride` bytes per line: seven words;
/// `None` for a rectangle that isn't [`drawable`].
#[must_use]
pub fn fill(
    format: Format,
    addr: usize,
    stride: usize,
    rect: (u16, u16, u16, u16),
    color: u32,
) -> Option<[u32; 7]> {
    if !drawable(rect) {
        return None;
    }
    let (x0, y0, x1, y1) = rect;
    let [d, a] = dest(format, addr, stride as i32);
    Some([
        d,
        a,
        0x8000_0000 | ROP_PATCOPY,
        color,
        xy(x0, y0),
        xy(x1, y1),
        FLUSH,
    ])
}

/// The general operation: surfaces, origin, the header (`0x80000000 | rop
/// | flags`), its colour word (left out with [`OP_NO_COLOUR`]), the
/// destination rectangle, end of batch. Ten words, or nine; `None` for a
/// rectangle that isn't [`drawable`].
#[must_use]
pub fn blit(
    dst: (Format, usize, i32),
    src: (Format, usize, i32),
    origin: (u16, u16),
    rect: (u16, u16, u16, u16),
    rop: u32,
    flags: u32,
    colour: u32,
) -> Option<([u32; 10], usize)> {
    drawable(rect).then(|| blit_unchecked(dst, src, origin, rect, rop, flags, colour))
}

/// [`blit`] without the rectangle check: **only for measuring what the
/// engine does with a rectangle [`drawable`] refuses** (`rp-mbx`'s ways
/// down, bit 23 with the destination given bottom to top: wrong on the
/// X51v, 2026-10-14; the emulator's model of C47). Never for drawing.
#[must_use]
pub fn blit_unchecked(
    (dst_format, dst, dst_stride): (Format, usize, i32),
    (src_format, src, src_stride): (Format, usize, i32),
    (sx, sy): (u16, u16),
    (x0, y0, x1, y1): (u16, u16, u16, u16),
    rop: u32,
    flags: u32,
    colour: u32,
) -> ([u32; 10], usize) {
    let [d, da] = dest(dst_format, dst, dst_stride);
    let [s, sa] = source(src_format, src, src_stride);
    let mut w = [
        d,
        da,
        s,
        sa,
        origin(sx, sy),
        0x8000_0000 | (rop & 0xFFFF) | flags,
        colour,
        xy(x0, y0),
        xy(x1, y1),
        FLUSH,
    ];
    if flags & OP_NO_COLOUR != 0 {
        w.copy_within(7.., 6);
        return (w, 9);
    }
    (w, 10)
}

/// A copy of the `[x0, x1) × [y0, y1)` destination rectangle from the
/// source surface at `src` (`src_stride`), starting at `(sx, sy)` there.
/// `flags`: [`OP_KEY`] or 0; [`OP_BOTTOM_UP`] is added here whenever the
/// copy moves rows down over themselves on one surface ([`overlaps_down`]),
/// so no caller can smear one.
/// Strides as [`dest`] takes them, given as 15-bit fields. Ten words (nine
/// keyed: no colour word); `None` for a rectangle that isn't [`drawable`].
#[must_use]
pub fn copy(
    format: Format,
    dst: (usize, usize),
    src: (usize, usize),
    origin: (u16, u16),
    rect: (u16, u16, u16, u16),
    flags: u32,
) -> Option<([u32; 10], usize)> {
    drawable(rect).then(|| copy_unchecked(format, dst, src, origin, rect, flags))
}

/// [`copy`] without the rectangle check: only for measurements, as
/// [`blit_unchecked`].
#[must_use]
pub fn copy_unchecked(
    format: Format,
    (dst, dst_stride): (usize, usize),
    (src, src_stride): (usize, usize),
    origin: (u16, u16),
    rect: (u16, u16, u16, u16),
    flags: u32,
) -> ([u32; 10], usize) {
    let flags = flags | if flags & OP_KEY != 0 { OP_NO_COLOUR } else { 0 };
    let flags = flags
        | if overlaps_down((dst, dst_stride), (src, src_stride), origin, rect) {
            OP_BOTTOM_UP
        } else {
            0
        };
    blit_unchecked(
        (format, dst, dst_stride as i32),
        (format, src, src_stride as i32),
        origin,
        rect,
        ROP_SRCCOPY,
        flags,
        0, // the colour word the driver always sends (ignored for a copy)
    )
}

/// Whether a copy of `rect` (destination) from `origin` (source) moves rows
/// down over themselves: the same surface (address and stride), the
/// destination starting lower, and the two row ranges overlapping. Columns
/// don't matter: rows written before they're read smear whatever the x
/// overlap, and a copy right needs no bit (B12f).
#[must_use]
pub const fn overlaps_down(
    (dst, dst_stride): (usize, usize),
    (src, src_stride): (usize, usize),
    origin: (u16, u16),
    rect: (u16, u16, u16, u16),
) -> bool {
    let (sy, (_, y0, _, y1)) = (origin.1, rect);
    dst == src
        && dst_stride == src_stride
        && y0 > sy
        && y0 < sy.saturating_add(y1.saturating_sub(y0))
}

/// The fence: writes `n` into the 32-bit word at local-memory `addr`.
#[must_use]
pub fn fence(addr: usize, n: u32) -> [u32; 7] {
    let [d, a] = dest(Format::BPP32, addr, 4);
    [
        d,
        a,
        0x8000_0000 | ROP_PATCOPY,
        n,
        xy(0, 0),
        xy(1, 1),
        FLUSH,
    ]
}

/// Free bytes in the command FIFO, from the status register.
#[must_use]
pub fn free_bytes(status: u32) -> u32 {
    let used = ((status & 0x00FF_0000) | ((status >> 6) & 0x0100_0000)) >> 16;
    FIFO_WORDS.saturating_sub(used) * 4
}

/// Why the engine didn't take or finish work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuck {
    /// The FIFO stayed full for 100 ms (the status word then).
    FifoFull(u32),
    /// The fence wasn't written in time.
    Fence,
}

impl core::fmt::Display for Stuck {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Self::FifoFull(s) => write!(f, "FIFO full (status 0x{s:08x})"),
            Self::Fence => f.write_str("fence never written"),
        }
    }
}

/// Dell's reset of the whole MBX core (2D engine and 3D core, variant 2),
/// interrupts left masked. One definition for both renderers: after it the
/// 2D [`Engine`]'s window offset must restart ([`Engine::after_core_reset`]).
pub fn reset_core<B: RegisterBus>(regs: &mut B, mut delay_us: impl FnMut(u32)) {
    regs.write32(MBX + reg::RESET, 0x111);
    delay_us(2_000);
    let en = regs.read32(MBX + reg::ENABLE);
    regs.write32(MBX + reg::ENABLE, en & !0xFFFF);
    regs.write32(MBX + reg::RESET, 0);
    delay_us(2_000);
    regs.write32(MBX + reg::CLEAR, 0xFFFF);
}

/// The command stream: the register window, the window's write offset and
/// the fence counter. The clock is a free-running wrapping counter and its
/// rate (differences are taken in ticks, so its wrap is harmless).
pub struct Engine<R> {
    /// The 2700G register window (the MBX core at [`MBX`], the command
    /// window at [`PORT`]).
    pub regs: R,
    at: usize,
    fence: u32,
    fence_at: usize,
    now: fn() -> u32,
    ticks_per_ms: u32,
}

impl<R: RegisterBus> Engine<R> {
    /// A stream on `regs`, its fence word at local-memory `fence_at`; the
    /// clock `now` counts `ticks_per_ms` a millisecond.
    pub fn new(regs: R, fence_at: usize, now: fn() -> u32, ticks_per_ms: u32) -> Self {
        Self {
            regs,
            at: 0,
            fence: 0,
            fence_at,
            now,
            ticks_per_ms,
        }
    }

    /// Microseconds since the tick count `t0`.
    fn us_since(&self, t0: u32) -> u32 {
        let t = u64::from((self.now)().wrapping_sub(t0));
        (t * 1000 / u64::from(self.ticks_per_ms.max(1))) as u32
    }

    /// The MBX status register.
    pub fn status(&mut self) -> u32 {
        self.regs.read32(MBX + reg::STATUS)
    }

    /// Dell's reset (core variant 2), interrupts left masked; the command
    /// window's offset starts again at 0. `delay_us` waits.
    pub fn reset(&mut self, delay_us: fn(u32)) {
        reset_core(&mut self.regs, delay_us);
        self.at = 0;
    }

    /// After something else reset the MBX core ([`reset_core`]: the 3D
    /// renderer recovering from a hung render), the command window's
    /// offset starts again at 0.
    pub fn after_core_reset(&mut self) {
        self.at = 0;
    }

    /// Where the next command word goes: its offset in the command window
    /// from [`PORT`] (bytes), for another writer (DMA, the gate's T3) to put
    /// words there; [`Self::advanced`] then moves past them.
    #[must_use]
    pub const fn window_offset(&self) -> usize {
        self.at
    }

    /// Another writer put `bytes` of command words into the window at
    /// [`Self::window_offset`]: the next word goes after them (wrapping as
    /// the window does).
    pub fn advanced(&mut self, bytes: usize) {
        self.at = (self.at + bytes) % PORT_SIZE;
    }

    /// Queues `words`, waiting (up to 100 ms) for room in the FIFO.
    pub fn submit(&mut self, words: &[u32]) -> Result<(), Stuck> {
        let need = 4 * words.len() as u32;
        let t0 = (self.now)();
        loop {
            let s = self.status();
            if free_bytes(s) >= need {
                break;
            }
            if self.us_since(t0) > 100_000 {
                return Err(Stuck::FifoFull(s));
            }
        }
        for &w in words {
            self.regs.write32(PORT + self.at, w);
            self.at = (self.at + 4) % PORT_SIZE;
        }
        Ok(())
    }

    /// Queues a fence and waits (up to `limit_us`) for the engine to write
    /// it into `vram`: everything queued before it is done. Returns the
    /// wait in microseconds.
    pub fn finish(&mut self, vram: &[u8], limit_us: u32) -> Result<u32, Stuck> {
        self.finish_with(limit_us, |at| load32_volatile(vram, at))
    }

    /// [`Self::finish`], reading the fence word through `read` (local
    /// memory held by something else, e.g. a model of the engine in tests).
    pub fn finish_with(
        &mut self,
        limit_us: u32,
        mut read: impl FnMut(usize) -> Option<u32>,
    ) -> Result<u32, Stuck> {
        self.fence = self.fence.wrapping_add(1);
        let n = self.fence;
        self.submit(&fence(self.fence_at, n))?;
        let t0 = (self.now)();
        loop {
            let waited = self.us_since(t0);
            if read(self.fence_at) == Some(n) {
                return Ok(waited);
            }
            if waited > limit_us {
                return Err(Stuck::Fence);
            }
        }
    }

    /// Takes the next fence number, to queue a fence by hand.
    pub fn next_fence(&mut self) -> u32 {
        self.fence = self.fence.wrapping_add(1);
        self.fence
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use rp_hal_mock::MockBus;

    use super::*;

    const FENCE: usize = 0x00FF_F000;

    #[test]
    fn fill_words() {
        let w = fill(Format::RGB565, 0x6_0000, 960, (40, 120, 440, 320), 0xF800);
        assert_eq!(
            w,
            Some([
                0xA005_03C0,
                0x0006_0000,
                0x8000_F0F0,
                0xF800,
                0x0028_0078,
                0x01B8_0140,
                0x7000_0000
            ])
        );
    }

    /// C47: what the X51v drew past its surface (a fill with `y1 < y0`) and
    /// every other rectangle the engine can't take as asked are refused.
    #[test]
    fn undrawable_rectangles_are_refused() {
        for r in [
            (0, 280, 480, 40),
            (40, 0, 10, 10),
            (0, 0, 0, 10),
            (0, 0, 10, 0),
            (0, 0, MAX_COORD + 1, 1),
            (0, 0, 1, MAX_COORD + 1),
        ] {
            assert!(!drawable(r), "{r:?}");
            assert_eq!(fill(Format::BPP32, 0, 1920, r, 0), None, "{r:?}");
            assert_eq!(
                copy(Format::BPP32, (0, 1920), (0, 1920), (0, 0), r, 0),
                None
            );
        }
        assert!(drawable((0, 0, 1, 1)));
        assert!(drawable((0, 0, MAX_COORD, MAX_COORD)));
    }

    #[test]
    fn fence_is_one_pixel_of_32_bits() {
        let w = fence(FENCE, 7);
        assert_eq!(w[0], 0xA006_0004);
        assert_eq!(w[1], 0x00FF_F000);
        assert_eq!((w[3], w[4], w[5]), (7, 0, 0x0001_0001));
    }

    #[test]
    fn fifo_level() {
        assert_eq!(free_bytes(0), 0x1FE * 4);
        // WM's fills showed 0x00950000: 0x95 words queued.
        assert_eq!(free_bytes(0x0095_0000), (0x1FE - 0x95) * 4);
        // Bit 30 is the level's ninth bit; other bits are ignored.
        assert_eq!(free_bytes(0x4000_0004), (0x1FE - 0x100) * 4);
        assert_eq!(free_bytes(0x40FF_0000), 0);
    }

    #[test]
    fn a_copy_down_over_itself_goes_bottom_up_and_no_other() {
        let surf = (0x10_0000, 960);
        let header = |dst, src, origin, rect| {
            let (w, n) = copy(Format::RGB565, dst, src, origin, rect, 0).unwrap();
            w[..n].iter().find(|&&w| w >> 28 == 0x8).copied().unwrap()
        };
        // One row down, 64 rows tall: overlapping, bottom-up.
        assert_ne!(
            header(surf, surf, (0, 100), (0, 101, 480, 165)) & OP_BOTTOM_UP,
            0
        );
        // The edges: down by exactly the height (no overlap) and by one
        // less (overlap); up by one (none needed); in place (none).
        assert_eq!(
            header(surf, surf, (0, 100), (0, 164, 480, 228)) & OP_BOTTOM_UP,
            0
        );
        assert_ne!(
            header(surf, surf, (0, 100), (0, 163, 480, 227)) & OP_BOTTOM_UP,
            0
        );
        assert_eq!(
            header(surf, surf, (0, 100), (0, 99, 480, 163)) & OP_BOTTOM_UP,
            0
        );
        assert_eq!(
            header(surf, surf, (0, 100), (8, 100, 488, 164)) & OP_BOTTOM_UP,
            0
        );
        // Another surface, or the same address with another stride: none.
        assert_eq!(
            header(surf, (0x20_0000, 960), (0, 100), (0, 101, 480, 165)) & OP_BOTTOM_UP,
            0
        );
        assert_eq!(
            header(surf, (0x10_0000, 1920), (0, 100), (0, 101, 480, 165)) & OP_BOTTOM_UP,
            0
        );
        // Coordinates at the top of their range don't wrap.
        assert!(!overlaps_down(
            surf,
            surf,
            (u16::MAX, u16::MAX),
            (0, 0, 1, 1)
        ));
        assert!(overlaps_down(
            surf,
            surf,
            (0, u16::MAX - 3),
            (0, u16::MAX - 2, 1, u16::MAX)
        ));
    }

    #[test]
    fn copy_words() {
        let (w, n) = copy(
            Format::RGB565,
            (0, 960),
            (0x80_0000, 128),
            (3, 5),
            (40, 360, 104, 424),
            OP_BOTTOM_UP,
        )
        .unwrap();
        assert_eq!(
            w[..n],
            [
                0xA005_03C0,
                0,
                0x9405_0080,
                0x0080_0000,
                0x3000_C005,
                0x8100_CCCC,
                0,
                0x0028_0168,
                0x0068_01A8,
                0x7000_0000
            ]
        );
    }

    #[test]
    fn keyed_copy_has_no_colour_word() {
        let (w, n) = copy(
            Format::RGB565,
            (0, 960),
            (0, 960),
            (0, 0),
            (0, 0, 1, 1),
            OP_KEY,
        )
        .unwrap();
        assert_eq!(n, 9);
        assert_eq!(w[5], 0x8011_CCCC, "the driver's keyed header");
        assert_eq!(w[6..9], [0, 0x0001_0001, 0x7000_0000]);
    }

    #[test]
    fn coordinates_are_13_bits() {
        assert_eq!(xy(0x2001, 0xFFFF), 0x0001_1FFF);
    }

    #[test]
    fn negative_stride_is_15_bit_twos_complement() {
        // As rp-mbx sent it on the device: 0x8000 - 960.
        assert_eq!(
            dest(Format::RGB565, 0, -960)[0],
            0xA005_0000 | (0x8000 - 960)
        );
        assert_eq!(source(Format::RGB565, 0, -128)[0] & 0x7FFF, 0x8000 - 128);
    }

    #[test]
    fn dell_text_blit() {
        // Dell's anti-aliased text (0x02100604): 4 bpp coverage source, the
        // origin's x the nibble within the byte, header 0x8002CCCC, the
        // brush colour as the colour word.
        let (w, n) = blit(
            (Format::RGB565, 0x6_0000, 960),
            (Format::COVERAGE4, 0x80_0000, 8),
            (1, 0),
            (0, 0, 16, 1),
            ROP_SRCCOPY,
            OP_BLEND,
            0xF800,
        )
        .unwrap();
        assert_eq!(n, 10);
        assert_eq!(w[2], 0x9402_8008);
        assert_eq!(w[4], 0x3000_4000, "Dell: ((sx & 1) | 0xC000) << 14");
        assert_eq!(w[5], 0x8002_CCCC);
        assert_eq!(w[6], 0xF800);
        assert_eq!(blend(BLEND_DELL_TEXT), [0x2000_0004, 0x0910_0000]);
    }

    #[test]
    fn format_codes() {
        assert_eq!(Format::code(5), Format::COVERAGE4);
        assert_eq!(Format::code(0xA), Format::RGB565);
        assert_eq!(Format::code(0xC), Format::BPP32);
    }

    // Each test's own clock (R389): a static shared by the tests let one
    // test's reads move another's time (libtest runs them on parallel
    // threads, one thread a test), and a 20 ms limit ran out in another
    // test's ticks (6 of 300 runs). Starts just short of the wrap: timeouts
    // must survive it.
    std::thread_local! {
        static NOW: core::cell::Cell<u32> = const { core::cell::Cell::new(u32::MAX - 5_000) };
    }
    fn tick() -> u32 {
        NOW.with(|n| {
            let t = n.get();
            n.set(t.wrapping_add(1_000));
            t
        })
    }

    #[test]
    fn submit_writes_sequentially_and_wraps() {
        let mut e = Engine::new(MockBus::new(), FENCE, tick, 1_000);
        e.at = PORT_SIZE - 8;
        e.submit(&[1, 2, 3]).unwrap();
        let w: std::vec::Vec<_> = e
            .regs
            .writes()
            .into_iter()
            .filter(|&(o, _)| o >= PORT)
            .collect();
        assert_eq!(
            w,
            [
                (PORT + PORT_SIZE - 8, 1),
                (PORT + PORT_SIZE - 4, 2),
                (PORT, 3)
            ]
        );
    }

    #[test]
    fn another_writers_words_move_the_offset_and_wrap() {
        let mut e = Engine::new(MockBus::new(), FENCE, tick, 1_000);
        assert_eq!(e.window_offset(), 0);
        e.advanced(64);
        assert_eq!(e.window_offset(), 64);
        e.advanced(PORT_SIZE - 32);
        assert_eq!(e.window_offset(), 32, "wraps as the window does");
        // The engine's own next word goes after them.
        e.submit(&[7]).unwrap();
        let w: std::vec::Vec<_> = e
            .regs
            .writes()
            .into_iter()
            .filter(|&(o, _)| o >= PORT)
            .collect();
        assert_eq!(w, [(PORT + 32, 7)]);
        assert_eq!(e.window_offset(), 36);
    }

    #[test]
    fn full_fifo_times_out() {
        let mut bus = MockBus::new();
        bus.preset(MBX + reg::STATUS, 0x40FF_0000);
        let mut e = Engine::new(bus, FENCE, tick, 1_000);
        assert_eq!(e.submit(&[0]), Err(Stuck::FifoFull(0x40FF_0000)));
    }

    #[test]
    fn fence_waits_for_its_number() {
        let mut e = Engine::new(MockBus::new(), FENCE, tick, 1_000);
        let mut vram = std::vec![0u8; 16 << 20];
        // Nothing writes it: stuck.
        assert_eq!(e.finish(&vram, 10_000), Err(Stuck::Fence));
        // The next fence is 2; the "engine" already wrote it.
        vram[FENCE..FENCE + 4].copy_from_slice(&2u32.to_le_bytes());
        assert!(e.finish(&vram, 10_000).is_ok());
    }
}
