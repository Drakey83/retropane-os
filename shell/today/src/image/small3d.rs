//! `rp-wmtriangles`' 2,000 shaded triangles inside 16 x 16 pixels each (R1151,
//! `3d.small-triangles`), inside the OS at the clock it runs the chip at.
//!
//! Dell's driver draws beside the screen and copies; so did ours, and the copy
//! missed a refresh (32.9 ms a frame for 15.9 of work). Here the chip sorts
//! the triangles itself, draws them straight into the picture shown, begun
//! where the beam is never caught up with, and has the next frame's lists
//! cleared meanwhile. The service takes no loose triangles, so this goes to
//! the chip itself between two of its frames, in the 3D core's own fixed
//! memory, idle while no scene is open; the next scene sets it up again.

use super::*;
use rp_drv_blit2d::{MBX, reg};
use rp_drv_mbx3d::{self as m3, ta};
use rp_hal_api::RegisterBus;
use rp_mbx3d_render::{LocalMem, Picture, PixelFormat, Target, binner, fixed};
use rp_vram_map::{PARAMS, PM_TABLE, SAFE_END};

const TRIANGLES: usize = 2_000;
const FRAMES: u32 = 20;
/// The two scenes' region arrays and tails (128 KiB aligned), then the
/// parameters: all in [`PARAMS`].
const SCENES: [ta::Layout; 2] = [
    scene(0x0011_0000, 0x0012_0000),
    scene(0x0011_8000, 0x0014_0000),
];
const LISTS: u32 = 0x0016_0000;
const LISTS_SIZE: u32 = PARAMS.end() - LISTS;
const _: () = assert!(PARAMS.at <= 0x0011_0000 && SCENES[1].tail + 0x1_0000 <= LISTS);
const LINES: u32 = 645;
const AHEAD: u32 = 48;
const LIMIT_US: u32 = 200_000;
const CLOCK: ta::Clock = ta::Clock {
    now: rt::ticks,
    ticks_per_ms: rt::TICK_HZ / 1000,
};
const fn scene(regions: u32, tail: u32) -> ta::Layout {
    ta::Layout {
        tail,
        tail_bytes: 0x1_0000,
        regions,
        width: W as u32,
        height: H as u32,
    }
}

const fn us(ticks: u32) -> u32 {
    ticks / 13 * 4
}

fn since(t0: u32) -> u32 {
    us(rt::ticks().wrapping_sub(t0))
}

/// Dell's test's corners: Windows CE's `rand` from the same start.
fn corners(out: &mut [u32]) {
    let mut s = 13u32;
    let mut next = || {
        s = s.wrapping_mul(214_013).wrapping_add(2_531_011);
        s >> 16 & 0x7FFF
    };
    for t in out.chunks_exact_mut(6) {
        let (x, y) = (next() % (W as u32 - 16), next() % (H as u32 - 16));
        for c in t.chunks_exact_mut(2) {
            let right = x * 16 + next() % 256;
            c[0] = right | (y * 16 + next() % 256) << 16;
            let (red, green) = (next() & 255, next() & 255);
            c[1] = 0xFF00_0000 | red << 16 | green << 8 | next() & 255;
        }
    }
}

/// The first line the beam may be on as a render of `render` us begins, for
/// the render never to pass it.
const fn safe_from(render: u32, refresh: u32) -> u32 {
    let from = (H as u32 + AHEAD).saturating_sub(render.saturating_mul(LINES) / refresh);
    if from < AHEAD {
        AHEAD
    } else if from > H as u32 {
        H as u32
    } else {
        from
    }
}

fn clear(mem: &mut Vram, l: &ta::Layout) {
    let (cols, rows) = l.grid();
    for (at, bytes) in [(l.tail, l.tail_bytes), (l.regions, 8 * (cols * rows + 1))] {
        for k in (0..bytes).step_by(1024) {
            let n = (bytes - k).min(1024) as usize / 4;
            mem.store((at + k) as usize, &[0; 256][..n]);
        }
    }
    mem.sync();
}

fn hash(mem: &Vram, at: u32) -> u32 {
    (0..W * H / 2).fold(0x811C_9DC5, |h, k| {
        let w = mem.load(at as usize + 4 * k).unwrap_or(0);
        (h ^ w).wrapping_mul(0x0100_0193)
    })
}

/// The scene to the chip's own sorting; whether it said done.
fn feed(regs: &mut Mmio, ready: &m3::ta::Ready, l: &ta::Layout, corners: &[u32]) -> bool {
    let one = 1.0f32.to_bits();
    let mut feed = ta::Feed::start(regs, ready, l, CLOCK, LIMIT_US);
    let clip = ta::clip(W as u32, H as u32);
    let mut ok = feed.put_words(&[0x1000_0053, 0x2260_0E80, m3::ISP_ALWAYS, clip, 0, ta::STRIP]);
    for (x, y) in [(0, 0), (W, 0), (0, H), (W, H)] {
        let f = |v: usize| fixed::f32_bits(v as i32, 0);
        ok &= feed.put_words(&[f(x), f(y), one, one, 0xFF00_0000]);
    }
    ok &= feed.put(ta::Item::End);
    let state = m3::TSP_DELL | m3::TSP_GOURAUD;
    ok &= feed.put_words(&[0x1000_0053, state, m3::ISP_ALWAYS, clip, 0, ta::LIST]);
    let mut words = [0u32; 24 * 3 * 5];
    for run in corners.chunks(24 * 3 * 2) {
        for (c, v) in run.chunks_exact(2).zip(words.chunks_exact_mut(5)) {
            let part = |v: u32| fixed::f32_bits(v as i32, 4);
            v.copy_from_slice(&[part(c[0] & 0xFFFF), part(c[0] >> 16), one, one, c[1]]);
        }
        ok &= feed.put_words(&words[..run.len() / 2 * 5]);
    }
    let _ = ok && feed.put(ta::Item::End);
    feed.finish().done && ok
}

/// `l`'s lists drawn into the picture at `at`, `during` once meanwhile: how
/// long it took, us.
fn render(
    regs: &mut Mmio,
    mem: &mut Vram,
    l: &ta::Layout,
    at: u32,
    other: &ta::Layout,
) -> Option<u32> {
    let from = binner::Layout {
        params: LISTS,
        params_size: LISTS_SIZE,
        regions: l.regions,
        w: W as u16,
        h: H as u16,
    };
    let target = Target {
        picture: Picture::packed(at, W as u16, H as u16, PixelFormat::Rgb565),
        x: 0,
        y: 0,
    };
    let en = regs.read32(MBX + reg::ENABLE);
    regs.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
    regs.write32(MBX + reg::ENABLE, en | m3::RENDER_DONE);
    let t0 = rt::ticks();
    for (off, v) in binner::start_table(&from, target) {
        regs.write32(MBX + off, v);
    }
    clear(mem, other);
    let mut took = None;
    while took.is_none() && since(t0) < LIMIT_US {
        if regs.read32(MBX + reg::STATUS) & m3::RENDER_DONE != 0 {
            took = Some(since(t0));
        }
    }
    regs.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
    regs.write32(MBX + reg::ENABLE, en);
    took
}

/// The round, its corners in `room` (the page layer's scratch, idle between
/// two frames; two words a corner: `x | y << 16` in 1/16 pixels, then its
/// colour), zeroed after. An error says what stopped it; the chip is reset either way.
pub(super) fn round(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    room: &mut [u32],
) -> Result<(), &'static str> {
    let list = room
        .get_mut(..TRIANGLES * 6)
        .ok_or("no room for the corners")?;
    let d = gfx.two_d();
    d.settle();
    let [s0, s1] = d.screens();
    if d.front() != s0 {
        // The round before left the other picture shown, outside the fast
        // memory: the same picture there, shown at the top of a refresh.
        if !d.copy_screens(s0, s1, &[rp_draw::Rect::new(0, 0, W as u16, H as u16)]) {
            return Err("the 2D engine never copied the picture");
        }
        d.show_other();
        d.settle();
    }
    let front = d.front();
    let back = if front == s0 { s1 } else { s0 };
    if front as u32 + (W * H * 2) as u32 > SAFE_END {
        return Err("the picture shown isn't in the chip's fast memory");
    }
    if !d.finish() {
        return Err("the 2D engine never finished");
    }
    let (e, mem) = d.parts();
    e.reset(rt::delay_us);
    corners(list);
    let r = frames(&mut e.regs, mem, list, (front as u32, back as u32));
    list.fill(0);
    if r.is_err() {
        rp_drv_mbx_display::clock::cycle_3d(&mut e.regs, rt::delay_us);
    }
    e.reset(rt::delay_us);
    // (both pictures drawn over: the next frames are drawn whole)
    d.screen_taken();
    r
}

fn frames(
    regs: &mut Mmio,
    mem: &mut Vram,
    corners: &[u32],
    (front, back): (u32, u32),
) -> Result<(), &'static str> {
    // the manager's own set-up, as the driver's (`m3::ta::set_up`), through
    // the OS's way to the chip's memory
    for k in 0..PM_TABLE.size / 1024 {
        mem.store((PM_TABLE.at + 1024 * k) as usize, &[0; 256]);
    }
    mem.sync();
    let en = regs.read32(MBX + reg::ENABLE);
    regs.write32(MBX + reg::ENABLE, en | m3::PM_READY);
    regs.write32(MBX + reg::CLEAR, m3::PM_READY);
    for (off, v) in m3::pm_init_table(LISTS, LISTS_SIZE, PM_TABLE.at) {
        regs.write32(MBX + off, v);
    }
    let t0 = rt::ticks();
    let mut up = false;
    while !up && since(t0) < LIMIT_US {
        up = regs.read32(MBX + reg::STATUS) & m3::PM_READY != 0;
    }
    regs.write32(MBX + reg::CLEAR, m3::PM_READY);
    regs.write32(MBX + reg::ENABLE, en);
    if !up {
        return Err("the 3D core's memory manager never said ready");
    }
    let ready = ta::Ready::set_up_by_caller(ta::ParamMemory {
        at: LISTS,
        size: LISTS_SIZE,
        table: PM_TABLE.at,
    });
    let mut top = || {
        let (t0, mut was) = (rt::ticks(), 0);
        while since(t0) < 50_000 {
            let line = rp_drv_mbx_display::scan_line(regs);
            if line < was {
                return Some(rt::ticks());
            }
            was = line;
        }
        None
    };
    const STILL: &str = "the display's line counter stood still";
    let t0 = top().ok_or(STILL)?;
    for _ in 0..7 {
        top().ok_or(STILL)?;
    }
    let refresh = us(top().ok_or(STILL)?.wrapping_sub(t0)) / 8;
    clear(mem, &SCENES[0]);
    clear(mem, &SCENES[1]);
    // The picture to hold it to: the same, beside the screen.
    if !feed(regs, &ready, &SCENES[0], corners) {
        return Err("the triangles were never all taken");
    }
    let hung = "a frame never finished";
    let mut last = render(regs, mem, &SCENES[0], back, &SCENES[1]).ok_or(hung)?;
    clear(mem, &SCENES[0]);
    let right = hash(mem, back);
    let (mut from, mut was, mut slowest) = (0, 0, 0);
    // (the first is not one of the 20)
    for i in 0..=FRAMES {
        rt::check_in();
        let (mine, other) = (&SCENES[(i % 2) as usize], &SCENES[(i + 1) as usize % 2]);
        if !feed(regs, &ready, mine, corners) {
            return Err("the triangles were never all taken");
        }
        let (safe, t) = (safe_from(last, refresh), rt::ticks());
        while !(safe..LINES).contains(&rp_drv_mbx_display::scan_line(regs)) {
            if since(t) > 50_000 {
                return Err(STILL);
            }
        }
        last = render(regs, mem, mine, front, other).ok_or(hung)?;
        let now = rt::ticks();
        if i == 0 {
            from = now;
        } else {
            slowest = slowest.max(us(now.wrapping_sub(was)));
        }
        was = now;
    }
    let total = us(was.wrapping_sub(from));
    let same = hash(mem, front) == right;
    let _ = rp_logln!(
        RunLog,
        "group: 3D small triangles: {} us a frame ({FRAMES} frames drawn and shown in {total} us, the slowest {slowest}), the last drawn in {last}, a refresh {refresh}; the picture {}",
        total / FRAMES,
        if same { "right" } else { "WRONG" }
    );
    Ok(())
}
