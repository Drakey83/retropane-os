//! Which widths the display fetches right from a decoder's frame (R1171:
//! the owner's 320 x 132 film, turned for the full screen, is a plane 132
//! wide, and its picture was garbled; every film shown before was a
//! multiple of 16 wide).
//!
//! The PC can't tell what the panel got, and nobody watches: the display's
//! own signature of a refresh does. Each width is shown as the player's full
//! screen shows it, under a clear graphics plane; then the very same pixels
//! are shown out of a wider plane, a multiple of 16, whose extra columns the
//! graphics plane covers in black. The panel must get the same picture, so
//! the signatures must be equal; where they differ the narrow plane is
//! fetched wrong. A width that is a multiple of 16 is the control that must
//! agree, and one changed pixel the control that must not.

use core::{array::from_fn, fmt::Write};

use rp_drv_mbx_display::{
    self as disp, PixelFormat, Plane,
    console::Console,
    event,
    layers::{Blend, Layer, Slot, Snapshot, VideoFormat, VideoPlane, reg as vreg},
};
use rp_drv_mved::Frame420;
use rp_hal_api::RegisterBus;
use rp_hal_mem::store32_volatile;
use rp_hal_pxa27x::{Mmio, cpu, rt};
use rp_hal_x51v::devices::RunLog;

use super::{BASES, Gpu, between, set_up, settled, signature};

const STRIDE: usize = 256;
const ROWS: u16 = 320;
/// The cover's rows are the panel's, and it lies past the frames and lists.
const COVER: usize = 0x00A0_0000;
/// As the player's bar's plane: 96 columns it slides in by, then the panel's.
const COVER_STRIDE: usize = (96 + 480) * 2;
const COVER_AT: usize = COVER + 96 * 2;
/// Output pixels at an edge the scaler makes from what lies past it.
const EDGE: u16 = 10;

/// One plane over the pattern: from its column `from`, `w` wide, at `x` on
/// the panel.
#[derive(Clone, Copy)]
struct Way {
    from: u16,
    w: u16,
    x: u16,
}

/// The pattern's next word: something in every pixel, no two rows
/// alike, inside the studio range.
fn noise(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed & 0x7F7F_7F7F) + 0x2828_2828
}

/// The pattern in frame `at`: its brightness, its colors, or both.
fn pattern(vram: &mut [u8], at: usize, (luma, chroma): (bool, bool)) {
    let mut seed = 0x1234_5679;
    let rows = usize::from(ROWS);
    for k in (0..STRIDE * rows * 3 / 2).step_by(4) {
        let n = noise(&mut seed);
        let on = if k < STRIDE * rows { luma } else { chroma };
        let _ = store32_volatile(vram, at + k, if on { n } else { 0x8080_8080 });
    }
    cpu::drain_write_buffer();
}

/// The cover clear in the panel's columns `clear`, black elsewhere.
fn cover(vram: &mut [u8], clear: core::ops::Range<u16>) {
    for y in 0..640 {
        for x in (0..480u16).step_by(2) {
            let of = |x: u16| if clear.contains(&x) { 0 } else { 0xF000u32 };
            let at = COVER_AT + y * COVER_STRIDE + usize::from(x) * 2;
            let _ = store32_volatile(vram, at, of(x) | of(x + 1) << 16);
        }
    }
    cpu::drain_write_buffer();
}

fn show(regs: &mut Mmio, at: usize, way: Way, size: (u16, u16), slot: Slot) {
    show_cut(regs, at, way, size, slot, None);
}

/// As [`show`], the scaler told to stop after `cut` pixels of a row: its
/// step is the whole plane's, its output size alone is less.
fn show_cut(
    regs: &mut Mmio,
    at: usize,
    way: Way,
    (up, by): (u16, u16),
    slot: Slot,
    cut: Option<u16>,
) {
    let Some(f) = Frame420::new(STRIDE as u32, ROWS.into()) else {
        return;
    };
    let u = at + f.chroma() + usize::from(way.from) / 2;
    let plane = VideoPlane {
        format: VideoFormat::Yuv420,
        width: way.w,
        height: ROWS,
        offset: at + usize::from(way.from),
        stride: STRIDE,
        u_offset: u,
        v_offset: u + STRIDE / 2,
    };
    let scale = plane.scale_to(way.w * up / by, ROWS * up / by, way.x, 0);
    let layer = Layer {
        slot,
        blend: Blend::Opaque,
    };
    between(regs);
    set_up(regs, &plane, scale, false, layer);
    if let Some(w) = cut {
        let rows = regs.read32(vreg::SSSIZE) & 0xFFFF;
        regs.write32(vreg::SSSIZE, u32::from(w - 1) << 16 | rows);
    }
    rt::delay_us(1_000);
    between(regs);
    let on = regs.read32(vreg::VSCADR) | 1 << 31;
    regs.write32(vreg::VSCADR, on);
}

/// A way's signature once it stands, how many of 6 refreshes had another,
/// and the underruns flagged meanwhile.
fn read(regs: &mut Mmio) -> (u32, u32, u32) {
    let [_, sum] = settled(regs);
    let others = (0..6).filter(|_| signature(regs) != sum).count() as u32;
    let flags = disp::ack_events(regs, event::UNDER_OVERRUN) & event::UNDER_OVERRUN;
    (sum, others, flags)
}

/// The player's full screen without its film: the page off, black at the
/// back, the bar's plane over it, clear. What was there before.
pub fn stage(gpu: &mut Gpu<'_>) -> Snapshot {
    let found = Snapshot::take(gpu.regs);
    let bar = Plane {
        format: PixelFormat::Argb4444,
        width: 480,
        height: 640,
        offset: COVER_AT,
        stride: COVER_STRIDE,
    };
    let over = Layer {
        slot: Slot::Middle,
        blend: Blend::PixelAlpha,
    };
    cover(gpu.vram(), 0..480);
    between(gpu.regs);
    disp::video_hide(gpu.regs);
    gpu.regs.write32(vreg::BGCOLOR, 0);
    disp::graphics_set(gpu.regs, &bar, over, false);
    found
}

/// The owner's own case: a picture the 2700G drew of a film 320 x 132,
/// turned, twice as large, under the bar half see-through; judged by its
/// signature against the same picture out of a plane 144 wide, then both
/// held up, named on the screen, for a photograph of each.
#[inline(never)]
pub fn case(gpu: &mut Gpu<'_>) {
    const X: u16 = 108;
    let own = Way {
        from: 0,
        w: 132,
        x: X,
    };
    let wide = Way { w: 144, ..own };
    let mut sums = [(0, 0, 0); 2];
    for (n, way) in [own, wide].into_iter().enumerate() {
        // The film's edge covered while it is judged: there the scaler
        // takes in what lies past it.
        cover(gpu.vram(), X..X + 264 - EDGE);
        bar(gpu.vram(), X);
        show(gpu.regs, BASES[0], way, (2, 1), Slot::Bottom);
        sums[n] = read(gpu.regs);
        cover(gpu.vram(), X..X + 264);
        bar(gpu.vram(), X);
        let end = COVER_AT + 640 * COVER_STRIDE - 96 * 2;
        let mut con = Console::new(
            &mut gpu.vram()[COVER_AT..end],
            COVER_STRIDE,
            (0, 200),
            (100, 240),
            2,
            (0xFFFF, 0xF000),
        );
        let _ = write!(con, "PHOTO\n{} OF 2\n\nPLANE\n{}\nWIDE", n + 1, way.w);
        cpu::drain_write_buffer();
        for _ in 0..100 {
            rt::check_in();
            rt::delay_us(100_000);
        }
    }
    log!(
        "CASE: a film's picture 320 x 132 in full screen under the bar: {}; signatures {:08x?} 132 wide, {:08x?} 144 wide (each with refreshes unlike it, and flags)",
        if sums[0].0 == sums[1].0 {
            "the same out of both planes"
        } else {
            "NOT THE SAME out of a plane 132 wide"
        },
        sums[0],
        sums[1]
    );
}

/// A bar down the film's left, as the player's: dark, half see-through.
fn bar(vram: &mut [u8], x: u16) {
    for y in 12..628 {
        for x in (x + 8..x + 88).step_by(2) {
            let at = COVER_AT + y * COVER_STRIDE + usize::from(x) * 2;
            let _ = store32_volatile(vram, at, 0x8222_8222);
        }
    }
    cpu::drain_write_buffer();
}

/// Every width at every size: how many of the controls were as they must
/// be, of how many. The widths themselves are the finding, for the log.
#[inline(never)]
pub fn widths(gpu: &mut Gpu<'_>) -> (u32, u32) {
    const WIDTHS: [u16; 15] = [
        128, 130, 132, 134, 136, 138, 140, 144, 148, 150, 152, 156, 160, 168, 176,
    ];
    let found = stage(gpu);
    let (mut right, mut controls) = (0, 0);
    pattern(gpu.vram(), BASES[0], (true, true));
    pattern(gpu.vram(), BASES[1], (true, false));
    pattern(gpu.vram(), BASES[2], (false, true));
    // One pixel of the first's middle changed.
    pattern(gpu.vram(), BASES[3], (true, true));
    let _ = store32_volatile(gpu.vram(), BASES[3] + 160 * STRIDE + 64, 0x2828_2828);
    for size in [(1, 1), (3, 2), (2, 1)] {
        for w in WIDTHS {
            rt::check_in();
            let (up, by) = size;
            if by == 2 && !w.is_multiple_of(4) {
                // (no even width half as large again: other steps)
                continue;
            }
            let out = w * up / by;
            let x = (480 - out) / 2 & !1;
            cover(gpu.vram(), x + EDGE..x + out - EDGE);
            let own = Way { from: 16, w, x };
            // The same columns, the plane's right end further on ...
            let wide = Way {
                w: (w / 16 + 1) * 16,
                ..own
            };
            // ... and its left end further back too (not at 3 / 2, where
            // the scaler's steps would fall elsewhere).
            let both = Way {
                from: 0,
                w: (w / 16 + 2) * 16,
                x: x - 16 * up / by,
            };
            let mut sums = [[(0, 0, 0); 3]; 3];
            for (k, row) in sums.iter_mut().enumerate() {
                for (to, way) in row.iter_mut().zip([own, wide, both]) {
                    show(gpu.regs, BASES[k], way, size, Slot::Bottom);
                    *to = read(gpu.regs);
                }
            }
            show(gpu.regs, BASES[3], own, size, Slot::Bottom);
            let changed = read(gpu.regs).0;
            let same: [[bool; 2]; 3] =
                from_fn(|k| [sums[k][0].0 == sums[k][1].0, sums[k][0].0 == sums[k][2].0]);
            let odd: u32 = sums.iter().flatten().map(|s| s.1).sum();
            let flags = sums.iter().flatten().fold(0, |a, s| a | s.2);
            let is = |k: usize| {
                if same[k][0] && (same[k][1] || by == 2) {
                    "right"
                } else {
                    "WRONG"
                }
            };
            log!(
                "WIDTH {w} x {up}/{by} at {x}: {}; brightness alone {}, colors alone {}; as wider to the right, and both ways: {same:?}; signatures {:08x?}; refreshes unlike the rest {odd}, flags 0x{flags:x}",
                is(0),
                is(1),
                is(2),
                sums[0].map(|s| s.0),
            );
            controls += 1;
            right += u32::from(changed != sums[0][0].0);
            if w.is_multiple_of(16) {
                controls += 1;
                right += u32::from(is(0) == "right");
            }
        }
    }
    between(gpu.regs);
    disp::video_hide(gpu.regs);
    found.restore(gpu.regs);
    (right, controls)
}

/// The fix that would need no cover, asked last of all: a plane 144 wide,
/// the scaler stopped after a 132 wide film's pixels. Intel's datasheet
/// (4.14.6, `SSSIZE`): pixels past the output's width "will be discarded",
/// if the line leaves time for it. The picture must be the covered one's
/// and nothing may show past it. The control: not stopped, something does.
#[inline(never)]
pub fn cut(gpu: &mut Gpu<'_>) {
    const X: u16 = 108;
    const SIZE: (u16, u16) = (2, 1);
    let wide = Way {
        from: 0,
        w: 144,
        x: X,
    };
    let found = stage(gpu);
    pattern(gpu.vram(), BASES[0], (true, true));
    let mut at = |clear: core::ops::Range<u16>, cut| {
        rt::check_in();
        cover(gpu.vram(), clear);
        show_cut(gpu.regs, BASES[0], wide, SIZE, Slot::Bottom, cut);
        read(gpu.regs)
    };
    let inside = [None, Some(264)].map(|c| at(X..X + 264 - EDGE, c));
    let past = [None, Some(264)].map(|c| [at(X..X + 264, c), at(0..480, c)]);
    let size = gpu.regs.read32(vreg::SSSIZE);
    between(gpu.regs);
    disp::video_hide(gpu.regs);
    found.restore(gpu.regs);
    let back = Snapshot::take(gpu.regs) == found;
    log!(
        "CUT: 144 wide, stopped at 264 of 288 (SSSIZE 0x{size:08x}): the picture {}, past it {}; control {}; signatures (each with refreshes unlike it, and flags) covered and stopped {inside:08x?}, past it not stopped and stopped {past:08x?}; the display's registers {}",
        if inside[0].0 == inside[1].0 {
            "the same"
        } else {
            "NOT THE SAME"
        },
        if past[1][0].0 == past[1][1].0 {
            "nothing"
        } else {
            "SOMETHING"
        },
        if past[0][0].0 == past[0][1].0 {
            "BAD: it can't tell"
        } else {
            "good"
        },
        if back {
            "put back as found"
        } else {
            "NOT AS FOUND"
        },
    );
}
