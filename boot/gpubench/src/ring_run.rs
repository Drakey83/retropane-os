//! Run CR2 (`RP_GPUBENCH_RING`, R491): the carousel's ring on the X51v's
//! 3D core, unattended (docs/design/spb-pages.md "Rule 0 for the carousel
//! on the X51v"; its overturn test). CR1 (2026-12-04) proved the row-order
//! pages, the perspective and the reflections draw where the model puts
//! them, at 35 / 31 fps point sampled and 23 bilinear on Windows Mobile's
//! clock with the target outside the safe region; its pages came out
//! undimmed (the combine word, since fixed in the driver). CR2 asks:
//!
//! 1. **Right now?** The five views against the model ([`ring::MODEL`]),
//!    point then bilinear, on Windows Mobile's clock; views 0 and 2 dumped
//!    (`RP_GPUBENCH_RING_DUMP`) for the PC to set beside the model: the
//!    pages' backs must now be dark.
//! 2. **Fast enough with the OS's levers?** The overview spun through one
//!    page and the level view swiped through one, 120 frames each, on
//!    Windows Mobile's clock and on the OS's 149.50 / 2 rung (ADR-0035,
//!    ruled for 16-bit targets in the safe region), with the full-size
//!    pictures and with the half-size ones for small pages, point and
//!    bilinear: the bar is 60 fps, 30 the floor.
//! 3. **Hangs?** Every render's recovery counted.
//!
//! The 16-bit target sits in the safe region below the label band
//! ([`gc2::INSIDE_AT`], ADR-0034 amendment P) and is on the screen as it
//! runs (the label rule: the card first, then the ring itself); the pages,
//! their halves and the glow are pool blocks (ADR-0027). Windows Mobile's
//! rung is put back before the run ends (ADR-0035 rules 2 and 8).

use super::*;
use crate::ring::{
    self, BAND_WORDS, BANDS, CODE, GLOW_CODE, HALF_BYTES, HALF_CODE, HALF_H, HALF_STRIDE,
    PAGE_BYTES, PAGE_H, PAGES, SLOTS, STRIDE, TALLER,
};

/// The target: 16-bit, inside the safe region.
const AT: u32 = gc2::INSIDE_AT;
const _: () = assert!(AT + 480 * 640 * 2 <= gc2::SAFE_END);
const T16: Target = Target {
    picture: Picture::packed(AT, 480, 640, PixelFormat::Rgb565),
    x: 0,
    y: 0,
};
/// Frames a spin.
const FRAMES: usize = 120;

fn set_scene(g: &mut Rig, r: &mut Renderer, slots: &[Option<Draw>; SLOTS]) {
    for (s, d) in slots.iter().enumerate() {
        g.set(r, s, *d);
    }
}

/// The target's band hashes, read back.
fn bands(g: &mut Rig) -> [u32; BANDS] {
    let mut out = [0; BANDS];
    for (b, h) in out.iter_mut().enumerate() {
        let base = AT + 4 * BAND_WORDS * b as u32;
        *h = (0..BAND_WORDS).fold(gc2::HASH_START, |h, i| {
            gc2::fold(h, g.mem.load((base + 4 * i) as usize).unwrap_or(0))
        });
    }
    out
}

/// The cause run (`RP_GPUBENCH_RING_DUMP`): views 0 and 2 (point) read
/// back on an 8-pixel grid into the log, for the PC to set beside the
/// model's picture (`RP_RING_DUMP=1 cargo test -p rp-gpubench ring`).
const DUMP: bool = option_env!("RP_GPUBENCH_RING_DUMP").is_some();

fn dump(g: &mut Rig, v: usize) {
    log!("  CR2 dump view {v}: 60 x 80 RGB565 pixels, every 8th from (4, 4)");
    for gy in 0..80u32 {
        let mut line = [b' '; 300];
        for gx in 0..60u32 {
            let (x, y) = (4 + 8 * gx, 4 + 8 * gy);
            let w = g
                .mem
                .load((AT + 2 * (y * 480 + x)) as usize & !3)
                .unwrap_or(0);
            let px = if x % 2 == 0 { w & 0xFFFF } else { w >> 16 };
            for k in 0..4 {
                let d = (px >> (12 - 4 * k)) & 15;
                line[5 * gx as usize + k as usize] = b"0123456789abcdef"[d as usize];
            }
        }
        let line = core::str::from_utf8(&line).unwrap_or("?");
        log!("  CR2 d{v} {gy:02} {line}");
    }
}

/// Median, smallest and largest of `t`.
fn spread(t: &mut [u32]) -> (u32, u32, u32) {
    t.sort_unstable();
    (t[t.len() / 2], t[0], t[t.len() - 1])
}

/// One picture set written into the pool row by row at `stride` texels:
/// `texel(page, x, y)` for `rows` rows. `None` when the pool is full.
fn write_pictures(
    g: &mut Rig,
    bytes: u32,
    stride: u32,
    rows: u32,
    code: u8,
    texel: fn(usize, u32, u32) -> u16,
) -> [Option<Texture>; PAGES] {
    let mut out = [None; PAGES];
    let mut row = [0u32; (STRIDE / 2) as usize];
    for (p, slot) in out.iter_mut().enumerate() {
        let Some(at) = g.pool.alloc(bytes, 128) else {
            log!("  CR2: no memory for picture {p} ({bytes} bytes)");
            break;
        };
        let row = &mut row[..(stride / 2) as usize];
        for y in 0..rows {
            for (k, w) in row.iter_mut().enumerate() {
                let x = 2 * k as u32;
                *w = u32::from(texel(p, x, y)) | u32::from(texel(p, x + 1, y)) << 16;
            }
            g.mem.store((at + y * stride * 2) as usize, row);
        }
        *slot = Some(Texture::rows_at(at, code, TALLER, format::RGB565));
        rt::check_in();
    }
    out
}

#[inline(never)]
pub(super) fn run(g: &mut Rig) {
    log!(
        "CR2: R491's carousel ring on the 3D core: 8 row-order page pictures (512 x 564, RGB565) and their halves, 17 perspective quads into the safe region; clock as found: COREPLL {:08X} MBXCLK {:08X}",
        g.e.regs.read32(clock::COREPLL),
        g.e.regs.read32(MBXCLK)
    );
    wm_clock_first(g);
    clock_card(
        g,
        ["RUN CR2", "THE CAROUSEL RING", "TWO CLOCKS, TIMED"],
        ring::STAGE,
        2,
    );
    let Some(mut r) = Renderer::new(&mut g.pool, 480, 640) else {
        log!("  CR2: no renderer");
        return;
    };
    let _ = r.set_background(Some(ring::STAGE));

    let pages = write_pictures(g, PAGE_BYTES, STRIDE, PAGE_H, CODE, ring::texel);
    let halves = write_pictures(
        g,
        HALF_BYTES,
        HALF_STRIDE,
        HALF_H,
        HALF_CODE,
        ring::half_texel,
    );
    let glow =
        tex16(g, GLOW_CODE, format::RGB565, 1, &ring::glow_over_stage).map(|t| t.with_linear(true));
    let all = pages.iter().chain(&halves).all(Option::is_some);
    let (Some(glow), true) = (glow, all) else {
        log!("  CR2: no memory for the pictures and the glow: stopped");
        release_all(g, r, &pages, &halves, glow);
        return;
    };
    let empty = Texture::rows_at(0, CODE, TALLER, format::RGB565);
    let full = pages.map(|p| p.unwrap_or(empty));
    let half = halves.map(|p| p.unwrap_or(empty));
    let hangs0 = g.hangs;
    // The ring on the screen from here on.
    p2w_show(&mut g.e.regs, AT, 960, PlaneFormat::Rgb565 as u32);

    // 1: the views against the model, point sampled then bilinear.
    for linear in [false, true] {
        let kind = if linear { "bilinear" } else { "point" };
        let pt = full.map(|t| t.with_linear(linear));
        for (v, (name, cam, spin)) in ring::views().iter().enumerate() {
            set_scene(g, &mut r, &ring::scene(cam, *spin, &pt, None, glow));
            let t = g.full(&mut r, T16, 3);
            if DUMP && !linear && (v == 0 || v == 2) {
                dump(g, v);
            }
            let got = bands(g);
            let want = ring::MODEL[usize::from(linear) * 5 + v];
            let right = got.iter().zip(want).filter(|(a, b)| **a == *b).count();
            let first = got.iter().zip(want).position(|(a, b)| *a != b);
            let (m, lo, hi, n) = (t.median(), t.min(), t.max(), t.n);
            match first {
                Some(b) => log!(
                    "  CR2 view {v} ({name}), {kind}: {m} us (min {lo}, max {hi}, n {n}); {right} of {BANDS} bands as the model, first wrong band {b} (rows {}-{})",
                    b * 16,
                    b * 16 + 15
                ),
                None => log!(
                    "  CR2 view {v} ({name}), {kind}: {m} us (min {lo}, max {hi}, n {n}); {right} of {BANDS} bands as the model: exact"
                ),
            }
            rt::check_in();
        }
    }

    // 2 (CR3): where the frame's time goes, on the OS's rung, the halves
    // on: the ring as planned, then with depth, then with parts taken out.
    if clock_apply(g, gc2_step(23, 2, 0, 2)).is_none() {
        log!("  CR4: the OS's rung did not take; the ways skipped");
    } else {
        // The depth way must draw the same picture: its views against the
        // model, as the planned way's above.
        let pt = full.map(|t| t.with_linear(false));
        for (v, (name, cam, spin)) in ring::views().iter().enumerate() {
            set_scene(
                g,
                &mut r,
                &shape(Way::Depth, ring::scene(cam, *spin, &pt, None, glow)),
            );
            let _ = g.full(&mut r, T16, 1);
            let got = bands(g);
            let right = got
                .iter()
                .zip(ring::MODEL[v])
                .filter(|(a, b)| **a == *b)
                .count();
            log!("  CR4 depth view {v} ({name}), point: {right} of {BANDS} bands as the model");
            rt::check_in();
        }
        for way in Way::ALL {
            for (what, cam) in [
                ("overview spin", ring::overview()),
                ("level swipe", ring::level(0.28)),
            ] {
                for linear in [false, true] {
                    spin(
                        g,
                        &mut r,
                        (way, what, true, linear),
                        &cam,
                        &full,
                        &half,
                        glow,
                    );
                }
            }
        }
    }
    if clock_apply(g, WM_STEP).is_none() {
        log!("  CR4: Windows Mobile's rung did not come back");
    }

    // 3: hangs.
    log!(
        "  CR4: {} renders hung and were recovered",
        g.hangs - hangs0
    );
    let _ = show_screen(&mut g.e.regs);
    release_all(g, r, &pages, &halves, Some(glow));
    log!("CR4: done");
}

/// One spin: 120 frames of `cam` turning the ring through one page.
fn spin(
    g: &mut Rig,
    r: &mut Renderer,
    (way, what, halves_on, linear): (Way, &str, bool, bool),
    cam: &ring::Cam,
    full: &[Texture; PAGES],
    half: &[Texture; PAGES],
    glow: Texture,
) {
    let pf = full.map(|t| t.with_linear(linear));
    let ph = half.map(|t| t.with_linear(linear));
    let halves = halves_on.then_some(&ph);
    let (pics, kind) = (
        if halves_on {
            "with halves"
        } else {
            "full only"
        },
        if linear { "bilinear" } else { "point" },
    );
    let (mut set, mut draw, mut whole) = ([0u32; FRAMES], [0u32; FRAMES], [0u32; FRAMES]);
    let mut n = 0;
    for f in 0..FRAMES {
        let s = f as f32 / FRAMES as f32;
        let t0 = g.clock.now_us();
        set_scene(g, r, &shape(way, ring::scene(cam, s, &pf, halves, glow)));
        let t1 = g.clock.now_us();
        if let Some(us) = g.frame(r, T16) {
            set[n] = t1.wrapping_sub(t0);
            draw[n] = us;
            whole[n] = g.clock.now_us().wrapping_sub(t0);
            n += 1;
        }
        rt::check_in();
    }
    if n == 0 {
        log!(
            "  CR4 {} {what}, {pics}, {kind}: no frame finished",
            way.name()
        );
        return;
    }
    let (sm, smin, smax) = spread(&mut set[..n]);
    let (dm, dmin, dmax) = spread(&mut draw[..n]);
    let (wm, wmin, wmax) = spread(&mut whole[..n]);
    log!(
        "  CR4 {} {what}, {pics}, {kind}: {n} of {FRAMES} frames; set {sm} us (min {smin}, max {smax}), rendered {dm} us (min {dmin}, max {dmax}), the whole frame {wm} us (min {wmin}, max {wmax}) = {} fps at the median, {} at the slowest",
        way.name(),
        1_000_000 / wm.max(1),
        1_000_000 / wmax.max(1)
    );
}

fn release_all(
    g: &mut Rig,
    r: Renderer,
    pages: &[Option<Texture>; PAGES],
    halves: &[Option<Texture>; PAGES],
    glow: Option<Texture>,
) {
    let mut r = r;
    for s in 0..SLOTS {
        g.set(&mut r, s, None);
    }
    // The pictures were taken whole from the pool, not as textures: given
    // back the same way.
    for t in pages.iter().flatten() {
        let _ = g.pool.free(t.at, PAGE_BYTES);
    }
    for t in halves.iter().flatten() {
        let _ = g.pool.free(t.at, HALF_BYTES);
    }
    if let Some(t) = glow {
        let _ = rp_mbx3d_render::release(&mut g.pool, t);
    }
    let _ = r.release(&mut g.pool);
}

/// CR3's ways of drawing the ring: as planned, and with one thing changed
/// or taken out, so each part's share of the frame is measured.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// CR2's: painter's order, no depth test.
    Planned,
    /// The pages with a depth test (greater passes, written), each its own
    /// depth by rank: the hidden-surface pass resolves them, not the order.
    Depth,
    /// No reflections.
    NoReflections,
    /// No floor glow.
    NoGlow,
    /// The nearest page alone.
    FrontOnly,
    /// Nothing but the stage: the render's fixed cost.
    StageOnly,
}

impl Way {
    /// CR4: the opaque glow (as planned), then without the reflections.
    const ALL: [Way; 2] = [Way::Planned, Way::NoReflections];

    const fn name(self) -> &'static str {
        match self {
            Way::Planned => "as planned",
            Way::Depth => "with depth",
            Way::NoReflections => "no reflections",
            Way::NoGlow => "no glow",
            Way::FrontOnly => "front page only",
            Way::StageOnly => "stage only",
        }
    }
}

/// The scene `s` drawn `way`: slot 0 the glow, 1-8 the reflections, 9-16
/// the pages far to near.
fn shape(way: Way, mut s: [Option<Draw>; SLOTS]) -> [Option<Draw>; SLOTS] {
    let pages = 1 + PAGES..SLOTS;
    match way {
        Way::Planned => {}
        Way::Depth => {
            for (k, d) in s[pages].iter_mut().enumerate() {
                *d = d.map(|d| {
                    d.with_depth(rp_mbx3d_render::Depth {
                        mode: rp_mbx3d_render::depth::GREATER,
                        write: true,
                        z: 4000 * (k as u16 + 1),
                    })
                });
            }
        }
        Way::NoReflections => s[1..1 + PAGES].fill(None),
        Way::NoGlow => s[0] = None,
        Way::FrontOnly => {
            let front = pages.clone().rev().find(|&k| s[k].is_some());
            for k in 0..SLOTS {
                if Some(k) != front {
                    s[k] = None;
                }
            }
        }
        Way::StageOnly => s.fill(None),
    }
    s
}
