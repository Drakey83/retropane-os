//! Test P (`RP_GLESFEAT_FLIP`): a flip as one posted register list beside
//! today's (R610 item 1). Unattended, about 40 seconds, every refresh judged
//! by the display's own signature, every register put back.
//!
//! Today a flip is a `GSCADR` write the CPU must make inside the blanking (5
//! lines of 645, 129 us): the graphics service waits until 2.2 ms before it
//! and spins the rest, and a CPU that comes late waits a refresh more. The
//! chip can make the write itself: the CPU posts it on any line and goes on.
//!
//! - **P1:** posted at 13 chosen lines: when the chip takes it, whether any
//!   refresh tears, which refresh shows it, and which event marks it.
//! - **P2:** 240 flips a way, asked for at scattered moments: the CPU each
//!   costs and the refreshes until the picture shows.
//! - **P3:** P2's posted way with the 2D engine copying whole screens all
//!   along, the list on die and in local memory.
//! - **P4:** a posted flip replaced before it lands: only the last shows.
//! - **P5:** a layer change (the video plane's window moved onto another
//!   picture, nine registers, with a flip) that must land in one refresh:
//!   written at lines 640-641 as the graphics service does, as one list, and
//!   as two chained lists with the picture's start a frame ahead. The
//!   service's own note (`PLANE_FROM`) says a change written on line 643
//!   split across two refreshes, and 643 is where the chip takes a list.
//!
//! *Stop rule, one run:* one torn refresh in a posted way that today's way
//! doesn't have, or a list not taken at the next blanking, and the OS keeps
//! today's flip.

use super::*;
use rp_drv_mbx_display::layers::{
    Blend, Scale, Slot, VideoFormat, VideoPlane, park_hidden_video, reg as lreg,
};
use rp_drv_mbx_display::reglist;
use rp_drv_mbx_display::sig::{self, RefreshJudge, Watch};

/// The two pictures (RGB565) flipped between.
const PICS: [usize; 2] = [0x0020_0000, 0x0030_0000];
/// Each picture's strip: its first word in a row (12 pixels wide).
const STRIPS: [usize; 2] = [220, 230];
const _: () = assert!(STRIPS[1] + 6 <= LABEL_STRIDE / 4);
/// The list's place: on die, after a 16-bit screen; or local memory.
const ON_DIE: usize = 0x0009_6000;
const LOCAL: usize = 0x00EA_0000;
/// Two refreshes and a half: a posted list not taken by then never will be.
const GIVE_UP_US: u32 = 42_000;
/// What the graphics service spins at most (`FLIP_LEAD_US`).
const LEAD_US: u32 = 2_200;

fn line(e: &mut Engine<Mmio>) -> u32 {
    e.regs.read32(dreg::DVLNUM) & 0xFFF
}

fn scadr(k: usize) -> u32 {
    Layer::SOLO.scadr(1 << 31 | (PICS[k] / 16) as u32)
}

/// Picture `k`'s flip as a one-pair list at `at`, posted.
fn post(e: &mut Engine<Mmio>, vram: &mut [u8], at: usize, k: usize) {
    store(vram, at, &[dreg::GSCADR as u32, scadr(k)]);
    cpu::drain_write_buffer();
    reglist::post(&mut e.regs, at, 1);
}

/// Today's flip: spins until the blanking, then writes.
fn write(e: &mut Engine<Mmio>, w: &mut Watch, k: usize) {
    let t0 = rt::ticks();
    while !(640..=644).contains(&line(e)) && us_since(t0) < GIVE_UP_US {
        let _ = w.tick(&mut e.regs, rt::ticks());
    }
    e.regs.write32(dreg::GSCADR, scadr(k));
}

/// Ticks the watch for `us`.
fn watch_for(e: &mut Engine<Mmio>, w: &mut Watch, us: u32) {
    let t0 = rt::ticks();
    while us_since(t0) < us {
        let _ = w.tick(&mut e.regs, rt::ticks());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Spun for from the asking.
    Spin,
    /// The graphics service's: idle until [`LEAD_US`] before the blanking,
    /// then spun for.
    Lead,
    Posted(usize),
}

struct Flips {
    sigs: [u32; 2],
    front: usize,
    seq: u32,
    late: u32,
    /// The engine copies whole screens all along.
    busy: bool,
}

impl Flips {
    fn watch(&mut self, e: &mut Engine<Mmio>) -> Watch {
        self.seq += 1;
        let l = line(e);
        let judge = RefreshJudge::new(self.seq, self.sigs[self.front]);
        Watch::new(judge, l, rt::ticks(), self.late)
    }

    /// The other picture sent towards the screen.
    fn next(&mut self, w: &mut Watch) -> usize {
        self.front ^= 1;
        self.seq += 1;
        w.send(self.seq, self.sigs[self.front]);
        self.front
    }
}

/// Keeps the 2D engine copying: another whole-screen copy when the last
/// one's fence has landed.
fn load(e: &mut Engine<Mmio>, vram: &[u8], last: &mut u32) {
    if *last != 0 && load32_volatile(vram, FENCE) != Some(*last) {
        return;
    }
    let (copy, n) = rp_image::need(
        cmd::copy(
            Format::BPP32,
            (0x0040_0000, 1920),
            (0x0080_0000, 1920),
            (0, 0),
            (0, 0, 480, 640),
            0,
        ),
        "a 2D rectangle",
    );
    let f = e.next_fence();
    if e.submit(&copy[..n]).is_ok() && e.submit(&cmd::fence(FENCE, f)).is_ok() {
        *last = f;
    }
}

/// The two pictures drawn, and their signatures learned.
fn pictures(e: &mut Engine<Mmio>, vram: &mut [u8]) -> Flips {
    // The label's picture twice, a thin strip down the right edge at another
    // place in each: every row differs, so a refresh torn at any line is
    // neither picture; faint, so nothing flashes.
    for y in 0..H as usize {
        let mut row = [0u32; LABEL_STRIDE / 4];
        for (x, w) in row.iter_mut().enumerate() {
            *w = load32_volatile(vram, label_at() + y * LABEL_STRIDE + 4 * x).unwrap_or(0);
        }
        for (k, at) in PICS.into_iter().enumerate() {
            let mut r = row;
            r[STRIPS[k]..STRIPS[k] + 6].fill(0x0018_0018);
            store(vram, at + y * LABEL_STRIDE, &r);
        }
    }
    cpu::drain_write_buffer();
    let frame = FRAME_US * (rt::TICK_HZ / 1000) / 1000;
    let mut f = Flips {
        sigs: [0; 2],
        front: 0,
        seq: 0,
        late: frame + frame / 2,
        busy: false,
    };
    for k in [1, 0] {
        let mut w = Watch::new(RefreshJudge::new(0, 0), 0, rt::ticks(), f.late);
        write(e, &mut w, k);
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, frame).unwrap_or(0);
    }
    let told = f.sigs[0] != f.sigs[1] && f.sigs[0] != 0 && f.sigs[1] != 0;
    log!(
        "  P0 the two pictures' signatures {:08x?}: {}",
        f.sigs,
        if told {
            "distinct, every refresh judged"
        } else {
            "NOT distinct: torn and shown below mean nothing"
        }
    );
    f
}

pub(super) fn run(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    log!("P: a flip posted as a register list beside today's (R610)");
    let found = [dreg::GSCADR, reglist::DLLCTRL].map(|r| e.regs.read32(r));
    let mut f = pictures(e, vram);
    let taken = lines(e, vram, &mut f);
    rt::check_in();
    many(e, vram, &mut f, Way::Spin);
    many(e, vram, &mut f, Way::Lead);
    if taken {
        many(e, vram, &mut f, Way::Posted(ON_DIE));
        many(e, vram, &mut f, Way::Posted(LOCAL));
        f.busy = true;
        for way in [Way::Spin, Way::Posted(ON_DIE), Way::Posted(LOCAL)] {
            many(e, vram, &mut f, way);
        }
        let _ = e.finish_with(200_000, |at| load32_volatile(vram, at));
        f.busy = false;
        replaced(e, vram, &mut f);
    } else {
        log!("  the posted ways, P3 and P4 not run: no list was taken");
    }
    layer(e, vram, &mut f, taken);
    reglist::cancel(&mut e.regs);
    let t0 = rt::ticks();
    while !(640..=644).contains(&line(e)) && us_since(t0) < GIVE_UP_US {}
    e.regs.write32(dreg::GSCADR, found[0]);
    log!(
        "P: done, GSCADR back to 0x{:08x}, DLLCTRL found 0x{:08x} and left with nothing posted",
        e.regs.read32(dreg::GSCADR),
        found[1]
    );
}

/// P1. Whether any list was taken.
#[inline(never)]
fn lines(e: &mut Engine<Mmio>, vram: &mut [u8], f: &mut Flips) -> bool {
    let mut any = false;
    for at in [
        2, 100, 320, 600, 630, 637, 638, 639, 640, 641, 642, 643, 644,
    ] {
        rt::check_in();
        let mut w = f.watch(e);
        let (mut never, mut shown_late) = (0u32, 0u32);
        let (mut us_min, mut us_max) = (u32::MAX, 0u32);
        let (mut l_min, mut l_max) = (u32::MAX, 0u32);
        let (mut posted_max, mut event) = (0u32, 0u32);
        for _ in 0..8 {
            let t0 = rt::ticks();
            while line(e) != at && us_since(t0) < GIVE_UP_US {
                let _ = w.tick(&mut e.regs, rt::ticks());
            }
            let k = f.next(&mut w);
            rp_drv_mbx_display::ack_events(&mut e.regs, rp_drv_mbx_display::event::VEVENT0);
            let t0 = rt::ticks();
            post(e, vram, ON_DIE, k);
            posted_max = posted_max.max(line(e));
            while reglist::pending(&mut e.regs) && us_since(t0) < GIVE_UP_US {
                let _ = w.tick(&mut e.regs, rt::ticks());
            }
            let (us, l) = (us_since(t0), line(e));
            if us >= GIVE_UP_US {
                never += 1;
                reglist::cancel(&mut e.regs);
                break;
            }
            any = true;
            // Set by the time the list is taken: the event may stand for it.
            event +=
                u32::from(e.regs.read32(dreg::DINTRS) & rp_drv_mbx_display::event::VEVENT0 != 0);
            (us_min, us_max) = (us_min.min(us), us_max.max(us));
            (l_min, l_max) = (l_min.min(l), l_max.max(l));
            // The refresh just begun shows it; its signature comes after it.
            watch_for(e, &mut w, 2 * FRAME_US + 2_000);
            shown_late += u32::from(w.shown.is_none());
        }
        log!(
            "  P1 posted at line {at} (by line {posted_max} at the latest): taken after {us_min} to {us_max} us, seen gone at lines {l_min} to {l_max}, never {never}; VEVENT0 set by then {event}; torn {}, back {}, missed {}, not shown two refreshes on {shown_late}",
            w.judge.torn,
            w.judge.back,
            w.missed
        );
        if !any {
            return false;
        }
    }
    any
}

/// P2 and P3: 240 flips one `way`, each asked for at a scattered moment.
#[inline(never)]
fn many(e: &mut Engine<Mmio>, vram: &mut [u8], f: &mut Flips, way: Way) {
    let mut w = f.watch(e);
    let mut cost = [0u16; 240];
    let mut shown = [0u16; 240];
    let (mut last, mut never) = (0u32, 0u32);
    for n in 0..240u32 {
        if n % 40 == 0 {
            rt::check_in();
        }
        // Scattered over a refresh, the same moments for every way.
        let wait = n.wrapping_mul(0x9E37_79B1) >> 18;
        let t0 = rt::ticks();
        while us_since(t0) < wait {
            if f.busy {
                load(e, vram, &mut last);
            }
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
        let asked = rt::ticks();
        if way == Way::Lead {
            let from = 640 - LEAD_US * 1000 / 25_690;
            while !(from..=644).contains(&line(e)) && us_since(asked) < GIVE_UP_US {
                let _ = w.tick(&mut e.regs, rt::ticks());
            }
        }
        let k = f.next(&mut w);
        let t0 = rt::ticks();
        match way {
            Way::Spin | Way::Lead => write(e, &mut w, k),
            Way::Posted(at) => post(e, vram, at, k),
        }
        cost[n as usize] = us_since(t0).min(65_535) as u16;
        // Until a refresh showed it whole and its signature is out.
        let t0 = rt::ticks();
        while w.shown.is_none() && us_since(t0) < 4 * FRAME_US {
            if f.busy {
                load(e, vram, &mut last);
            }
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
        match w.shown {
            Some(at) => {
                let ticks = (at.wrapping_sub(asked) as i32).max(0).unsigned_abs();
                shown[n as usize] = (ticks / 13 * 4).min(65_535) as u16;
            }
            None => never += 1,
        }
    }
    cost.sort_unstable();
    shown.sort_unstable();
    let (what, at) = match way {
        Way::Spin => ("written, spun for from the asking", 0),
        Way::Lead => ("written, spun for from 2.2 ms before (the service's)", 0),
        Way::Posted(at) => ("posted", at),
    };
    log!(
        "  {} {what} (list at 0x{at:x}): the CPU held median {} us, worst {}, {} in all; asked to shown median {} us, worst {}; torn {}, back {}, missed {}, never shown {never}",
        if f.busy { "P3 the engine busy," } else { "P2" },
        cost[120],
        cost[239],
        cost.iter().map(|&c| u32::from(c)).sum::<u32>(),
        shown[120],
        shown[239],
        w.judge.torn,
        w.judge.back,
        w.missed
    );
}

/// P4: a flip posted, then the one after it over it, long before the
/// blanking: the first must never show.
#[inline(never)]
fn replaced(e: &mut Engine<Mmio>, vram: &mut [u8], f: &mut Flips) {
    let mut w = f.watch(e);
    let (mut moved, mut never) = (0u32, 0u32);
    for _ in 0..40 {
        rt::check_in();
        let t0 = rt::ticks();
        while line(e) != 200 && us_since(t0) < GIVE_UP_US {
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
        // The other picture, then the one on screen again, at another place.
        post(e, vram, ON_DIE, f.front ^ 1);
        rt::delay_us(1_000);
        post(e, vram, ON_DIE + 16, f.front);
        let t0 = rt::ticks();
        while reglist::pending(&mut e.regs) && us_since(t0) < GIVE_UP_US {
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
        never += u32::from(us_since(t0) >= GIVE_UP_US);
        moved += u32::from(e.regs.read32(dreg::GSCADR) != scadr(f.front));
    }
    watch_for(e, &mut w, 2 * FRAME_US);
    log!(
        "  P4 40 flips replaced before the blanking: the replaced one landed {moved} times, shown {} times (torn or not the last), never taken {never}",
        w.judge.torn + w.judge.back
    );
}

/// P5's window: the video plane's size, its two places and its pictures.
const WIN: (u16, u16) = (480, 160);
const WIN_Y: [u16; 2] = [140, 360];
const WIN_AT: [usize; 2] = [0x0090_0000, 0x0098_0000];

/// How a layer change lands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Land {
    Written,
    List,
    /// The picture's start in one list, which posts the rest for the frame
    /// after.
    Ahead,
}

/// P5's two looks: every register of the video plane, then the flip.
fn looks(e: &mut Engine<Mmio>, vram: &mut [u8]) -> [[(usize, u32); 10]; 2] {
    let gamma = e.regs.read32(dreg::GSCTRL) & 1 << 26 != 0;
    let over = Layer {
        slot: Slot::Middle,
        blend: Blend::Opaque,
    };
    // Every row of each picture its own faint grey, so a picture shown from
    // the wrong row, or a window at the wrong place, is another signature.
    let sets = [0, 1].map(|k| {
        for y in 0..usize::from(WIN.1) {
            let g = (y / 4 % 8 + k) as u32;
            let px = 0x2104 + (g << 11 | g << 6 | g);
            store(
                vram,
                WIN_AT[k] + y * LABEL_STRIDE,
                &[px | px << 16; LABEL_STRIDE / 4],
            );
        }
        let v = VideoPlane::new(VideoFormat::Rgb565, WIN.0, WIN.1, WIN_AT[k]);
        let scale = Scale {
            y: WIN_Y[k],
            ..Scale::NONE
        };
        let r = v.registers_scaled(over, gamma, scale);
        let mut all = [(dreg::GSCADR, scadr(k)); 10];
        all[..9].copy_from_slice(&r);
        all
    });
    cpu::drain_write_buffer();
    sets
}

/// P5: 120 layer changes a way, each between two whole looks.
#[inline(never)]
fn layer(e: &mut Engine<Mmio>, vram: &mut [u8], f: &mut Flips, lists: bool) {
    let sets = looks(e, vram);
    let found = sets[0].map(|(off, _)| (off, e.regs.read32(off)));
    let clock = e.regs.read32(lreg::VOVRCLK);
    let hidden = e.regs.read32(lreg::VSCADR) & !(1 << 31);
    e.regs.write32(lreg::VSCADR, hidden);
    e.regs.write32(lreg::VOVRCLK, clock | 1);
    let land = |e: &mut Engine<Mmio>, w: &mut Watch, k: usize| {
        let t0 = rt::ticks();
        while !(640..=641).contains(&line(e)) && us_since(t0) < GIVE_UP_US {
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
        for (off, v) in sets[k] {
            e.regs.write32(off, v);
        }
    };
    let frame = f.late / 3 * 2;
    let mut sigs = [0u32; 2];
    for k in [1, 0] {
        let mut w = Watch::new(RefreshJudge::new(0, 0), 0, rt::ticks(), f.late);
        land(e, &mut w, k);
        sigs[k] = sig::settled(&mut e.regs, rt::ticks, frame).unwrap_or(0);
    }
    f.front = 0;
    let alone = core::mem::replace(&mut f.sigs, sigs);
    log!("  P5 the two layer looks' signatures {sigs:08x?} (the plain pictures' {alone:08x?})");
    for (what, way) in [
        ("written at lines 640-641", Land::Written),
        ("one list", Land::List),
        ("two lists, the picture's start a frame ahead", Land::Ahead),
    ] {
        if way != Land::Written && !lists {
            continue;
        }
        let mut w = f.watch(e);
        let (mut never, mut held) = (0u32, 0u32);
        for n in 0..120u32 {
            if n % 40 == 0 {
                rt::check_in();
            }
            watch_for(e, &mut w, n.wrapping_mul(0x9E37_79B1) >> 18);
            let k = f.next(&mut w);
            let t0 = rt::ticks();
            match way {
                Land::Written => land(e, &mut w, k),
                Land::List => {
                    let word = reglist::write(vram, ON_DIE, &sets[k]);
                    cpu::drain_write_buffer();
                    e.regs.write32(reglist::DLLCTRL, word);
                }
                Land::Ahead => {
                    let start = sets[k]
                        .into_iter()
                        .find(|&(off, _)| off == lreg::VSCADR)
                        .unwrap_or(sets[k][0]);
                    let second = reglist::write(vram, ON_DIE + 0x100, &sets[k]);
                    let first = reglist::write(vram, ON_DIE, &[start, (reglist::DLLCTRL, second)]);
                    cpu::drain_write_buffer();
                    e.regs.write32(reglist::DLLCTRL, first);
                }
            }
            held += us_since(t0);
            let t0 = rt::ticks();
            while w.shown.is_none() && us_since(t0) < 5 * FRAME_US {
                let _ = w.tick(&mut e.regs, rt::ticks());
            }
            never += u32::from(w.shown.is_none());
        }
        log!(
            "  P5 {what}: 120 layer changes, refreshes showing neither look {}, back {}, missed {}, never shown {never}; the CPU held {} us each",
            w.judge.torn,
            w.judge.back,
            w.missed,
            held / 120
        );
    }
    // The window off, then its registers as found (its stream stays off),
    // all while the plane's clock still runs.
    let off = e.regs.read32(lreg::VSCADR) & !(1 << 31);
    e.regs.write32(lreg::VSCADR, off);
    for (off, v) in found {
        if off != dreg::GSCADR {
            let v = if off == lreg::VSCADR {
                v & !(1 << 31)
            } else {
                v
            };
            e.regs.write32(off, v);
        }
    }
    park_hidden_video(&mut e.regs);
    e.regs.write32(lreg::VOVRCLK, clock);
}

/// Test E (`RP_GLESFEAT_EDGE`): on which scan lines a written flip, and a
/// written layer change, shows whole. Test P's run (night-2700g-flip)
/// judged every flip the CPU wrote at line 640 as a refresh of neither
/// picture and every posted one (line 643) whole; runs blend-0018 and GC2DB
/// put the clean window at lines 643 to 1 or 3. If so the display's line
/// count runs a few lines ahead of the picture, and the OS's window (lines
/// 640-644, layer changes 640-642) tears the last rows of every flip.
/// Unattended, about 40 seconds, every register put back.
///
/// *Stop rule, one run:* the driver's window becomes the lines whose cells
/// are all whole, for a flip and for a layer change apart.
pub(super) fn edge(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    log!("E: the scan lines on which a written flip or layer change is whole (R610)");
    let found = e.regs.read32(dreg::GSCADR);
    let mut f = pictures(e, vram);
    let lines = || (636..=644).chain(0..=8).chain([320]);
    for at in lines() {
        rt::check_in();
        let mut w = f.watch(e);
        for _ in 0..8 {
            wait_line(e, &mut w, at);
            let k = f.next(&mut w);
            e.regs.write32(dreg::GSCADR, scadr(k));
            watch_for(e, &mut w, 2 * FRAME_US + 2_000);
        }
        log!(
            "  E1 a flip written at line {at}, 8 of them: refreshes of neither picture {}, back {}, missed {}",
            w.judge.torn,
            w.judge.back,
            w.missed
        );
    }
    let sets = looks(e, vram);
    let was = sets[0].map(|(off, _)| (off, e.regs.read32(off)));
    let clock = e.regs.read32(lreg::VOVRCLK);
    let hidden = e.regs.read32(lreg::VSCADR) & !(1 << 31);
    e.regs.write32(lreg::VSCADR, hidden);
    e.regs.write32(lreg::VOVRCLK, clock | 1);
    let frame = f.late / 3 * 2;
    for k in [1, 0] {
        let mut w = Watch::new(RefreshJudge::new(0, 0), 0, rt::ticks(), f.late);
        wait_line(e, &mut w, 643);
        for (off, v) in sets[k] {
            e.regs.write32(off, v);
        }
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, frame).unwrap_or(0);
    }
    f.front = 0;
    // The registers the two looks differ in, the flip last.
    let mut few = [[(0usize, 0u32); 10]; 2];
    let mut n = 0;
    for i in 0..10 {
        if sets[0][i].1 != sets[1][i].1 {
            few[0][n] = sets[0][i];
            few[1][n] = sets[1][i];
            n += 1;
        }
    }
    log!(
        "  E2 the two layer looks' signatures {:08x?}, {n} registers apart: {:04x?}",
        f.sigs,
        few[0].map(|r| r.0)
    );
    for (what, set, len) in [
        ("all ten registers", &sets, 10),
        ("only those apart", &few, n),
    ] {
        for at in lines() {
            rt::check_in();
            let mut w = f.watch(e);
            let mut ended = 0;
            for _ in 0..8 {
                wait_line(e, &mut w, at);
                let k = f.next(&mut w);
                for &(off, v) in &set[k][..len] {
                    e.regs.write32(off, v);
                }
                ended = line(e);
                watch_for(e, &mut w, 2 * FRAME_US + 2_000);
            }
            log!(
                "  E2 {what} written at line {at} (ending on {ended}), 8 changes: refreshes of neither look {}, back {}, missed {}",
                w.judge.torn,
                w.judge.back,
                w.missed
            );
        }
    }
    // The same registers as one list, and how long the chip takes over it.
    let mut w = f.watch(e);
    let mut longest = 0;
    for _ in 0..40 {
        rt::check_in();
        wait_line(e, &mut w, 300);
        let k = f.next(&mut w);
        let word = reglist::write(vram, ON_DIE, &few[k][..n]);
        cpu::drain_write_buffer();
        e.regs.write32(reglist::DLLCTRL, word);
        let t0 = rt::ticks();
        while reglist::pending(&mut e.regs) && us_since(t0) < GIVE_UP_US {
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
        let t0 = rt::ticks();
        while e.regs.read32(dreg::GSCADR) != scadr(k) && us_since(t0) < GIVE_UP_US {}
        longest = longest.max(us_since(t0));
        watch_for(e, &mut w, 2 * FRAME_US + 2_000);
    }
    log!(
        "  E3 those {n} as one list, 40 changes: refreshes of neither look {}, back {}, missed {}; the last register in at most {longest} us after the list was taken",
        w.judge.torn,
        w.judge.back,
        w.missed
    );
    reglist::cancel(&mut e.regs);
    let off = e.regs.read32(lreg::VSCADR) & !(1 << 31);
    e.regs.write32(lreg::VSCADR, off);
    for (off, v) in was {
        if off != dreg::GSCADR {
            let v = if off == lreg::VSCADR {
                v & !(1 << 31)
            } else {
                v
            };
            e.regs.write32(off, v);
        }
    }
    park_hidden_video(&mut e.regs);
    e.regs.write32(lreg::VOVRCLK, clock);
    e.regs.write32(dreg::GSCADR, found);
    log!(
        "E: done, GSCADR back to 0x{:08x}, the video plane off",
        e.regs.read32(dreg::GSCADR)
    );
}

/// Ticks the watch until the scan is on line `at`.
fn wait_line(e: &mut Engine<Mmio>, w: &mut Watch, at: u32) {
    let t0 = rt::ticks();
    while line(e) != at && us_since(t0) < GIVE_UP_US {
        let _ = w.tick(&mut e.regs, rt::ticks());
    }
}

/// Test S's one way to land a change: up to three groups of registers, each
/// written once the scan is on its line and `us` past that line's start.
struct Part<'a> {
    at: u32,
    us: u32,
    sets: [&'a [(usize, u32)]; 2],
}

/// Eight changes between the two looks, each written as `parts` say; what
/// the refreshes showed, logged under `what`.
fn cell(e: &mut Engine<Mmio>, f: &mut Flips, what: core::fmt::Arguments<'_>, parts: &[Part<'_>]) {
    rt::check_in();
    let mut w = f.watch(e);
    let mut ended = 0;
    for _ in 0..8 {
        let k = f.front ^ 1;
        for (n, p) in parts.iter().enumerate() {
            wait_line(e, &mut w, p.at);
            if p.us > 0 {
                rt::delay_us(p.us);
            }
            if n == 0 {
                let _ = f.next(&mut w);
            }
            for &(off, v) in p.sets[k] {
                e.regs.write32(off, v);
            }
        }
        ended = line(e);
        watch_for(e, &mut w, 2 * FRAME_US + 2_000);
    }
    log!(
        "  {what} (ending on {ended}): refreshes of neither look {}, back {}, missed {}",
        w.judge.torn,
        w.judge.back,
        w.missed
    );
}

/// The two looks' signatures learned, look 0 left on screen.
fn learn(e: &mut Engine<Mmio>, f: &mut Flips, what: &str, sets: [&[(usize, u32)]; 2]) {
    for k in [1, 0] {
        for &(off, v) in sets[k] {
            e.regs.write32(off, v);
        }
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
    }
    f.front = 0;
    log!("  {what}: the two looks' signatures {:08x?}", f.sigs);
}

/// Forty changes between the two looks, each posted as one register list
/// from a scattered moment.
fn posted(
    e: &mut Engine<Mmio>,
    vram: &mut [u8],
    f: &mut Flips,
    what: core::fmt::Arguments<'_>,
    sets: [&[(usize, u32)]; 2],
) {
    rt::check_in();
    let mut w = f.watch(e);
    let mut never = 0;
    for n in 0..40u32 {
        if n == 20 {
            rt::check_in();
        }
        watch_for(e, &mut w, n.wrapping_mul(0x9E37_79B1) >> 18);
        let k = f.next(&mut w);
        let word = reglist::write(vram, ON_DIE, sets[k]);
        cpu::drain_write_buffer();
        e.regs.write32(reglist::DLLCTRL, word);
        let t0 = rt::ticks();
        while reglist::pending(&mut e.regs) && us_since(t0) < GIVE_UP_US {
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
        if us_since(t0) >= GIVE_UP_US {
            // never taken (the emulator): written, for the next look
            never += 1;
            reglist::cancel(&mut e.regs);
            for &(off, v) in sets[k] {
                e.regs.write32(off, v);
            }
        }
        watch_for(e, &mut w, FRAME_US + 2_000);
    }
    log!(
        "  {what} as one list, 40 changes: refreshes of neither look {}, back {}, missed {}, never taken {never}",
        w.judge.torn,
        w.judge.back,
        w.missed
    );
}

/// Test S (`RP_GLESFEAT_SPLIT`): a layer change in two parts, the video
/// plane's registers before line 643 and the graphics plane's from it on.
/// Test E showed a flip whole on lines 643 to 3, and a change of both planes
/// only on line 643's first microseconds; run today-0048 (2026-11-01) had
/// the OS's own changes, written later in that line, split. The older runs
/// say more: the video plane's address acts at once, as the graphics
/// plane's does (gpubench run C, W4), and was whole on lines 643 to 2 for a
/// window clear of the last rows (run WG); so what is taken at one moment
/// would be the window's place. Each is asked apart here, with the window
/// at the bottom, in the middle and at the top. Unattended, about a minute
/// and a half, every register put back.
///
/// - **S1:** place and address at 636-642, the flip at 643-3.
/// - **S2:** the video plane alone, line by line: both, the place alone, the
///   address alone, and the address of a window over the screen's bottom
///   half, top half and the whole of it.
/// - **S3:** how far into line 643 the video plane, and both, may come.
/// - **S4, S5:** each plane's alpha alone (the look's fade, an opening).
/// - **S6:** an opening's first and last change: the video plane on or off
///   in the bottom slot, the graphics plane's slot, alpha and picture.
/// - **S7:** the address by a posted list, for each of S2's windows and for
///   a 4:2:0 picture's three (the video player's way).
///
/// *Stop rule, one run:* the OS writes each kind only on lines whose cells
/// are all whole here.
pub(super) fn split(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    log!("S: a layer change in two parts, the video plane before line 643 (R610)");
    let mut f = pictures(e, vram);
    let sets = looks(e, vram);
    let was = sets[0].map(|(off, _)| (off, e.regs.read32(off)));
    let clock = e.regs.read32(lreg::VOVRCLK);
    let bg = e.regs.read32(lreg::BGCOLOR);
    let gb = e.regs.read32(dreg::GBBASE);
    let hidden = e.regs.read32(lreg::VSCADR) & !(1 << 31);
    e.regs.write32(lreg::VSCADR, hidden);
    e.regs.write32(lreg::VOVRCLK, clock | 1);
    e.regs.write32(lreg::BGCOLOR, 0);
    learn(e, &mut f, "S1 window and picture", [&sets[0], &sets[1]]);
    let pick =
        |off: usize| [0, 1].map(|k| sets[k].into_iter().find(|r| r.0 == off).unwrap_or((off, 0)));
    let (place, start) = (pick(lreg::VSADR), pick(lreg::VSCADR));
    let few = [[place[0], start[0]], [place[1], start[1]]];
    let few = [&few[0][..], &few[1][..]];
    let nine = [&sets[0][..9], &sets[1][..9]];
    let flip = [&sets[0][9..], &sets[1][9..]];
    for a in [636, 640, 641, 642] {
        for b in [643, 644, 0, 2, 3] {
            cell(
                e,
                &mut f,
                format_args!("S1 the window at line {a}, the flip at {b}"),
                &[
                    Part {
                        at: a,
                        us: 0,
                        sets: few,
                    },
                    Part {
                        at: b,
                        us: 0,
                        sets: flip,
                    },
                ],
            );
        }
    }
    for (a, b) in [(640, 643), (642, 643), (641, 0), (642, 2)] {
        cell(
            e,
            &mut f,
            format_args!("S1 all nine video registers at line {a}, the flip at {b}"),
            &[
                Part {
                    at: a,
                    us: 0,
                    sets: nine,
                },
                Part {
                    at: b,
                    us: 0,
                    sets: flip,
                },
            ],
        );
    }
    let lines = || [320, 636].into_iter().chain(639..=644).chain(0..=5);
    for us in [2, 4, 8, 12, 16, 20] {
        cell(
            e,
            &mut f,
            format_args!("S3 both {us} us into line 643"),
            &[
                Part {
                    at: 643,
                    us,
                    sets: few,
                },
                Part {
                    at: 643,
                    us: 0,
                    sets: flip,
                },
            ],
        );
    }
    // The window alone, picture 0 under it throughout.
    e.regs.write32(dreg::GSCADR, scadr(0));
    learn(e, &mut f, "S2 the window alone", few);
    for at in lines() {
        cell(
            e,
            &mut f,
            format_args!("S2 the window alone at line {at}"),
            &[Part {
                at,
                us: 0,
                sets: few,
            }],
        );
    }
    for us in [2, 4, 8, 12, 16, 20] {
        cell(
            e,
            &mut f,
            format_args!("S3 the window alone {us} us into line 643"),
            &[Part {
                at: 643,
                us,
                sets: few,
            }],
        );
    }
    // Its place alone, and its address alone: the middle window, then ones
    // that reach the screen's last row, its first, and both.
    learn(
        e,
        &mut f,
        "S2 the window's place alone",
        [&place[..1], &place[1..]],
    );
    for at in lines() {
        cell(
            e,
            &mut f,
            format_args!("S2 the window's place alone at line {at}"),
            &[Part {
                at,
                us: 0,
                sets: [&place[..1], &place[1..]],
            }],
        );
    }
    let gamma = e.regs.read32(dreg::GSCTRL) & 1 << 26 != 0;
    let mid = Layer {
        slot: Slot::Middle,
        blend: Blend::Opaque,
    };
    for (name, y, h) in [
        ("middle", 200u16, 160u16),
        ("bottom half", 320, 320),
        ("top half", 0, 320),
        ("whole screen", 0, 640),
    ] {
        let full = PICS.map(|at| {
            let v = VideoPlane::new(
                VideoFormat::Rgb565,
                480,
                h,
                at + usize::from(y) * LABEL_STRIDE,
            );
            v.registers_scaled(mid, gamma, Scale { y, ..Scale::NONE })
        });
        let at = full.map(|r| {
            r.into_iter()
                .find(|r| r.0 == lreg::VSCADR)
                .unwrap_or((lreg::VSCADR, 0))
        });
        learn(e, &mut f, "S2 an address alone", [&full[0], &full[1]]);
        for l in lines() {
            cell(
                e,
                &mut f,
                format_args!("S2 the address alone, a window over the {name}, at line {l}"),
                &[Part {
                    at: l,
                    us: 0,
                    sets: [&at[..1], &at[1..]],
                }],
            );
        }
        posted(
            e,
            vram,
            &mut f,
            format_args!("S7 the address, a window over the {name}"),
            [&at[..1], &at[1..]],
        );
    }
    // The video player's: a 4:2:0 picture's three addresses, one list.
    for (name, y, h) in [("middle", 200u16, 160u16), ("whole screen", 0, 640)] {
        let full = PICS.map(|at| {
            let u = at + 480 * usize::from(h);
            let v = VideoPlane {
                format: VideoFormat::Yuv420,
                width: 480,
                height: h,
                offset: at,
                stride: 480,
                u_offset: u,
                v_offset: u + 120 * usize::from(h),
            };
            v.registers_scaled(mid, gamma, Scale { y, ..Scale::NONE })
        });
        let three = full.map(|r| {
            [lreg::VSCADR, lreg::VUBASE, lreg::VVBASE]
                .map(|off| r.into_iter().find(|r| r.0 == off).unwrap_or((off, 0)))
        });
        learn(e, &mut f, "S7 a 4:2:0 picture", [&full[0], &full[1]]);
        posted(
            e,
            vram,
            &mut f,
            format_args!("S7 a 4:2:0 picture's three addresses over the {name}"),
            [&three[0], &three[1]],
        );
        for l in [640, 642, 643, 644, 0, 2] {
            cell(
                e,
                &mut f,
                format_args!("S7 the same three written at line {l} over the {name}"),
                &[Part {
                    at: l,
                    us: 0,
                    sets: [&three[0], &three[1]],
                }],
            );
        }
    }
    // The video plane's alpha alone (the look's fade: over the graphics).
    let over = [255, 96].map(|a| Layer {
        slot: Slot::Middle,
        blend: Blend::Global(a),
    });
    let v = VideoPlane::new(VideoFormat::Rgb565, WIN.0, WIN.1, WIN_AT[0]);
    let fade = over.map(|l| v.registers(l, gamma));
    let vb = fade.map(|r| {
        r.into_iter()
            .find(|r| r.0 == lreg::VBBASE)
            .unwrap_or((lreg::VBBASE, 0))
    });
    learn(
        e,
        &mut f,
        "S4 the video plane's alpha",
        [&fade[0], &fade[1]],
    );
    for at in lines() {
        cell(
            e,
            &mut f,
            format_args!("S4 the video plane's alpha at line {at}"),
            &[Part {
                at,
                us: 0,
                sets: [&vb[..1], &vb[1..]],
            }],
        );
    }
    // The graphics plane's alpha alone, the video plane under it.
    let under = Layer {
        slot: Slot::Bottom,
        blend: Blend::Global(255),
    };
    let g = [255, 96].map(|a| Layer {
        slot: Slot::Middle,
        blend: Blend::Global(a),
    });
    let word = |l: Layer, k: usize| (dreg::GSCADR, l.scadr(1 << 31 | (PICS[k] / 16) as u32));
    e.regs.write32(word(g[0], 0).0, word(g[0], 0).1);
    for (off, val) in v.registers(under, gamma) {
        e.regs.write32(off, val);
    }
    let ga = g.map(|l| (dreg::GBBASE, l.bbase(gb)));
    learn(
        e,
        &mut f,
        "S5 the graphics plane's alpha",
        [&ga[..1], &ga[1..]],
    );
    for at in lines() {
        cell(
            e,
            &mut f,
            format_args!("S5 the graphics plane's alpha at line {at}"),
            &[Part {
                at,
                us: 0,
                sets: [&ga[..1], &ga[1..]],
            }],
        );
    }
    // An opening's ends: one plane alone, and both.
    let shown = v.registers(under, gamma);
    let mut away = shown;
    for r in &mut away {
        if r.0 == lreg::VSCADR {
            r.1 &= !(1 << 31);
        }
    }
    let solo = [
        (dreg::GBBASE, Layer::SOLO.bbase(gb)),
        (dreg::GSCADR, scadr(0)),
    ];
    let both = [(dreg::GBBASE, g[1].bbase(gb)), word(g[1], 1)];
    for (off, val) in shown {
        e.regs.write32(off, val);
    }
    // Learned in the order each is safe in: the slots never shared for long.
    for (k, gfx, vid) in [(1, both, shown), (0, solo, away)] {
        for (off, val) in vid.into_iter().chain(gfx) {
            e.regs.write32(off, val);
        }
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
    }
    f.front = 0;
    log!(
        "  S6 an opening's ends: the two looks' signatures {:08x?}",
        f.sigs
    );
    for (a, b) in [
        (640, 640),
        (640, 643),
        (641, 643),
        (642, 643),
        (642, 0),
        (642, 2),
        (643, 643),
    ] {
        cell(
            e,
            &mut f,
            format_args!("S6 the video plane on or off at line {a}, the graphics plane at {b}"),
            &[
                Part {
                    at: a,
                    us: 0,
                    sets: [&away, &shown],
                },
                Part {
                    at: b,
                    us: 0,
                    sets: [&solo, &both],
                },
            ],
        );
    }
    let off = e.regs.read32(lreg::VSCADR) & !(1 << 31);
    e.regs.write32(lreg::VSCADR, off);
    e.regs.write32(dreg::GBBASE, gb);
    for (off, v) in was {
        let v = if off == lreg::VSCADR {
            v & !(1 << 31)
        } else {
            v
        };
        e.regs.write32(off, v);
    }
    park_hidden_video(&mut e.regs);
    e.regs.write32(lreg::VOVRCLK, clock);
    e.regs.write32(lreg::BGCOLOR, bg);
    log!(
        "S: done, GSCADR back to 0x{:08x}, GBBASE 0x{:08x}, the video plane off",
        e.regs.read32(dreg::GSCADR),
        e.regs.read32(dreg::GBBASE)
    );
}

/// One step of a change: its registers, written once the scan is on line
/// `at`, `after` microseconds or more past the step before.
struct Step<'a> {
    after: u32,
    at: u32,
    set: &'a [(usize, u32)],
}

/// Eight changes each way between the two looks, `ways[k]` the steps to look
/// `k` and `shows[k]` which of them changes what is seen. The bad refreshes
/// are counted for each way apart. `away`: where the hidden window waits
/// before each change to look 1, so one that lands a refresh late shows.
fn both_ways(
    e: &mut Engine<Mmio>,
    f: &mut Flips,
    what: core::fmt::Arguments<'_>,
    ways: [&[Step<'_>]; 2],
    shows: [usize; 2],
    away: Option<&[(usize, u32)]>,
) {
    let mut w = f.watch(e);
    let mut bad = [0u32; 2];
    let bits = rp_drv_mbx_display::event::UNDER_OVERRUN;
    // `DINTRS`'s under- and overruns: from the set-up, and once shown.
    let mut flags = [0u32; 2];
    let park = |e: &mut Engine<Mmio>, w: &mut _| {
        if let Some(set) = away {
            wait_line(e, w, 320);
            for &(off, v) in set {
                e.regs.write32(off, v);
            }
            watch_for(e, w, FRAME_US + 2_000);
        }
    };
    if f.front == 0 {
        park(e, &mut w);
    }
    for _ in 0..16 {
        rt::check_in();
        let k = f.front ^ 1;
        let before = w.judge.torn + w.judge.back;
        rp_drv_mbx_display::ack_events(&mut e.regs, bits);
        for (n, s) in ways[k].iter().enumerate() {
            watch_for(e, &mut w, s.after);
            wait_line(e, &mut w, s.at);
            if n == shows[k] {
                if k == 1 {
                    flags[0] |= rp_drv_mbx_display::ack_events(&mut e.regs, bits) & bits;
                }
                let _ = f.next(&mut w);
            }
            for &(off, v) in s.set {
                e.regs.write32(off, v);
            }
        }
        watch_for(e, &mut w, 2 * FRAME_US + 2_000);
        if k == 1 {
            flags[1] |= e.regs.read32(dreg::DINTRS) & bits;
        } else {
            park(e, &mut w);
        }
        bad[k] += w.judge.torn + w.judge.back - before;
    }
    log!(
        "  {what}: bad refreshes to look 1 {} of 8 changes, to look 0 {}; missed {}; flags 0x{:x} setting up, 0x{:x} shown",
        bad[1],
        bad[0],
        w.missed,
        flags[0],
        flags[1]
    );
}

/// The registers in which two sets differ, look by look, and how many.
fn apart(
    sets: &[[(usize, u32); 9]; 2],
    keep: impl Fn(usize) -> bool,
) -> ([[(usize, u32); 9]; 2], usize) {
    let mut out = [[(0, 0); 9]; 2];
    let mut n = 0;
    for i in 0..9 {
        if sets[0][i].1 != sets[1][i].1 && keep(sets[0][i].0) {
            out[0][n] = sets[0][i];
            out[1][n] = sets[1][i];
            n += 1;
        }
    }
    (out, n)
}

/// Test T (`RP_GLESFEAT_ENDS`): what test S left open. Its S6 had the hidden
/// video plane in the graphics plane's slot, which garbles the picture
/// (R606), so its counts say nothing; and no test changed a window's size.
/// Unattended, about a minute, every register put back.
///
/// - **T1:** the window's width alone and its height alone, line by line,
///   over the bottom rows and over the top ones.
/// - **T2:** a whole layer change as the OS makes it (place, height, address
///   and flip): the size with the place, or with the address.
/// - **T3:** the layer put on and taken off with a flip.
/// - **T5:** the video plane alone put on and off, as a film starts and ends:
///   all at once, the stream bit alone, or unseen a refresh before.
/// - **T4:** an opening in depth's first and last change, at once, or with
///   the video plane put on unseen (alpha 0, above) a refresh before.
///
/// *Stop rule, one run:* the OS makes each change the way that is whole here.
pub(super) fn ends(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    log!("T: a window's size, and planes put on and taken off (R610)");
    let mut f = pictures(e, vram);
    let plain = f.sigs[0];
    let gamma = e.regs.read32(dreg::GSCTRL) & 1 << 26 != 0;
    let mid = Layer {
        slot: Slot::Middle,
        blend: Blend::Opaque,
    };
    // Picture 1 as a window's picture, from the row the window starts on.
    let window = |w: u16, y: u16, h: u16, l: Layer| {
        let mut v = VideoPlane::new(
            VideoFormat::Rgb565,
            w,
            h,
            PICS[1] + usize::from(y) * LABEL_STRIDE,
        );
        v.stride = LABEL_STRIDE;
        v.registers_scaled(l, gamma, Scale { y, ..Scale::NONE })
    };
    let was = window(480, 0, 640, mid).map(|(off, _)| (off, e.regs.read32(off)));
    let clock = e.regs.read32(lreg::VOVRCLK);
    let bg = e.regs.read32(lreg::BGCOLOR);
    let gb = e.regs.read32(dreg::GBBASE);
    let v = e_off(e, lreg::VSCADR);
    e.regs.write32(lreg::VSCADR, v);
    e.regs.write32(lreg::VOVRCLK, clock | 1);
    e.regs.write32(lreg::BGCOLOR, 0);
    e.regs.write32(dreg::GSCADR, scadr(0));
    let lines = || [320, 636].into_iter().chain(640..=644).chain(0..=4);
    for (name, sets) in [
        (
            "width over the bottom half",
            [window(480, 320, 320, mid), window(240, 320, 320, mid)],
        ),
        (
            "width over the top half",
            [window(480, 0, 320, mid), window(240, 0, 320, mid)],
        ),
        (
            "height, down to the last row",
            [window(480, 320, 320, mid), window(480, 320, 160, mid)],
        ),
        (
            "height, from the first row",
            [window(480, 0, 320, mid), window(480, 0, 160, mid)],
        ),
    ] {
        let (few, n) = apart(&sets, |_| true);
        learn(e, &mut f, "T1", [&sets[0], &sets[1]]);
        log!(
            "  T1 {name}: {n} registers apart {:04x?}",
            few[0].map(|r| r.0)
        );
        for at in lines() {
            cell(
                e,
                &mut f,
                format_args!("T1 {name}, at line {at}"),
                &[Part {
                    at,
                    us: 0,
                    sets: [&few[0][..n], &few[1][..n]],
                }],
            );
        }
    }
    // A window grown to the last row, with a flip, as Reveal hands over.
    let sets = [window(480, 200, 240, mid), window(480, 36, 604, mid)];
    let flip = [[(dreg::GSCADR, scadr(0))], [(dreg::GSCADR, scadr(1))]];
    let (sized, ns) = apart(&sets, |off| off != lreg::VSCADR);
    let (addr, na) = apart(&sets, |off| off == lreg::VSCADR);
    let (place, np) = apart(&sets, |off| off == lreg::VSADR);
    let (rest, nr) = apart(&sets, |off| off != lreg::VSADR);
    for k in [1, 0] {
        for (off, v) in sets[k].into_iter().chain(flip[k]) {
            e.regs.write32(off, v);
        }
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
    }
    f.front = 0;
    log!("  T2 signatures {:08x?}", f.sigs);
    for (what, first, second) in [
        (
            "place and size, then address and flip",
            [&sized[0][..ns], &sized[1][..ns]],
            [&addr[0][..na], &addr[1][..na]],
        ),
        (
            "place, then size, address and flip",
            [&place[0][..np], &place[1][..np]],
            [&rest[0][..nr], &rest[1][..nr]],
        ),
    ] {
        for (a, b) in [
            (320, 643),
            (636, 643),
            (640, 643),
            (642, 643),
            (642, 0),
            (642, 2),
        ] {
            let way = |k: usize| {
                [
                    Step {
                        after: 0,
                        at: a,
                        set: first[k],
                    },
                    Step {
                        after: 0,
                        at: b,
                        set: second[k],
                    },
                    Step {
                        after: 0,
                        at: b,
                        set: &flip[k],
                    },
                ]
            };
            let ways = [way(0), way(1)];
            both_ways(
                e,
                &mut f,
                format_args!("T2 {what}, at {a} and {b}"),
                [&ways[0], &ways[1]],
                [0, 0],
                None,
            );
        }
    }
    // Where the hidden window waits between: elsewhere, smaller, its stream
    // off (the video session's point: left in place, one that lands a
    // refresh late looks right).
    let away = window(240, 100, 64, mid).map(|(off, v)| {
        (
            off,
            if off == lreg::VSCADR {
                v & !(1 << 31)
            } else {
                v
            },
        )
    });
    // The layer on and off, its slot its own throughout.
    let on = window(480, 36, 604, mid);
    let base = on
        .into_iter()
        .find(|r| r.0 == lreg::VSCADR)
        .unwrap_or((lreg::VSCADR, 0));
    let off = [(lreg::VSCADR, base.1 & !(1 << 31))];
    let shown = [base];
    let unlit = |r: [(usize, u32); 9]| {
        r.map(|(off, v)| {
            (
                off,
                if off == lreg::VSCADR {
                    v & !(1 << 31)
                } else {
                    v
                },
            )
        })
    };
    let ready = unlit(on);
    for k in [1, 0] {
        for (o, v) in on
            .into_iter()
            .chain(if k == 0 { off } else { shown })
            .chain(flip[k])
        {
            e.regs.write32(o, v);
        }
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
    }
    f.front = 0;
    log!(
        "  T3 signatures {:08x?}; off is the plain picture: {}",
        f.sigs,
        f.sigs[0] == plain
    );
    for (a, b) in [
        (640, 640),
        (636, 643),
        (640, 643),
        (642, 643),
        (643, 643),
        (644, 644),
        (0, 0),
        (2, 2),
    ] {
        let ways: [&[Step<'_>]; 2] = [
            &[
                Step {
                    after: 0,
                    at: a,
                    set: &off[..],
                },
                Step {
                    after: 0,
                    at: b,
                    set: &flip[0],
                },
            ],
            &[
                Step {
                    after: 0,
                    at: 320,
                    set: &ready[..],
                },
                Step {
                    after: FRAME_US / 2,
                    at: a,
                    set: &shown[..],
                },
                Step {
                    after: 0,
                    at: b,
                    set: &flip[1],
                },
            ],
        ];
        both_ways(
            e,
            &mut f,
            format_args!("T3 the stream on or off at {a}, the flip at {b}"),
            ways,
            [0, 1],
            Some(&away),
        );
    }
    // The video plane alone put on and off over the whole screen, no flip
    // (a film's first and last picture): every register new on one line, the
    // stream bit alone with the rest already in, and on unseen (alpha 0) a
    // refresh before one alpha write shows it.
    let seen = window(
        480,
        0,
        640,
        Layer {
            slot: Slot::Middle,
            blend: Blend::Global(255),
        },
    );
    let hid = window(
        480,
        0,
        640,
        Layer {
            slot: Slot::Middle,
            blend: Blend::Global(0),
        },
    );
    let pick = |r: &[(usize, u32); 9], off: usize| {
        r.iter().copied().find(|r| r.0 == off).unwrap_or((off, 0))
    };
    let stop = [(lreg::VSCADR, pick(&seen, lreg::VSCADR).1 & !(1 << 31))];
    let start = [pick(&seen, lreg::VSCADR)];
    let ready = unlit(seen);
    let clear = [pick(&hid, lreg::VBBASE)];
    let solid = [pick(&seen, lreg::VBBASE)];
    for k in [1, 0] {
        for (o, v) in seen
            .into_iter()
            .chain(if k == 0 { stop } else { start })
            .chain(flip[0])
        {
            e.regs.write32(o, v);
        }
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
    }
    f.front = 0;
    log!(
        "  T5 signatures {:08x?}; off is the plain picture: {}",
        f.sigs,
        f.sigs[0] == plain
    );
    for at in [320, 640, 642, 643, 644, 0, 2] {
        let ways = [
            [Step {
                after: 0,
                at,
                set: &stop[..],
            }],
            [Step {
                after: 0,
                at,
                set: &seen[..],
            }],
        ];
        both_ways(
            e,
            &mut f,
            format_args!("T5 all registers at {at}"),
            [&ways[0], &ways[1]],
            [0, 0],
            Some(&away),
        );
    }
    for at in [320, 636, 640, 642, 643, 644, 0, 1, 2] {
        let ways: [&[Step<'_>]; 2] = [
            &[Step {
                after: 0,
                at,
                set: &stop[..],
            }],
            &[
                Step {
                    after: 0,
                    at: 320,
                    set: &ready[..],
                },
                Step {
                    after: FRAME_US / 2,
                    at,
                    set: &start[..],
                },
            ],
        ];
        both_ways(
            e,
            &mut f,
            format_args!("T5 the stream bit alone at {at}"),
            ways,
            [0, 1],
            Some(&away),
        );
    }
    for at in [643, 644, 0, 2] {
        let ways = [
            [
                Step {
                    after: 0,
                    at,
                    set: &clear[..],
                },
                Step {
                    after: FRAME_US / 2,
                    at: 643,
                    set: &stop[..],
                },
            ],
            [
                Step {
                    after: 0,
                    at: 643,
                    set: &hid[..],
                },
                Step {
                    after: FRAME_US / 2,
                    at,
                    set: &solid[..],
                },
            ],
        ];
        both_ways(
            e,
            &mut f,
            format_args!("T5 unseen a refresh, its alpha at {at}"),
            [&ways[0], &ways[1]],
            [0, 1],
            Some(&away),
        );
    }
    // An opening's ends. Closed: the graphics plane alone in the bottom
    // slot, the video plane off in the middle one. Open: the video plane
    // under it, the graphics plane in the middle at an alpha.
    let under = Layer {
        slot: Slot::Bottom,
        blend: Blend::Global(255),
    };
    let over = Layer {
        slot: Slot::Middle,
        blend: Blend::Global(96),
    };
    let unseen = Layer {
        slot: Slot::Middle,
        blend: Blend::Global(0),
    };
    let video = window(480, 0, 640, under);
    let ghost = window(480, 0, 640, unseen);
    let of = |r: &[(usize, u32); 9], off: usize| {
        r.iter().copied().find(|r| r.0 == off).unwrap_or((off, 0))
    };
    let gone = [(lreg::VSCADR, of(&ghost, lreg::VSCADR).1 & !(1 << 31))];
    let closed = [
        (dreg::GBBASE, Layer::SOLO.bbase(gb)),
        (dreg::GSCADR, scadr(0)),
    ];
    let open = [
        (dreg::GBBASE, over.bbase(gb)),
        (dreg::GSCADR, over.scadr(1 << 31 | (PICS[0] / 16) as u32)),
    ];
    let sink = [of(&video, lreg::VSCADR), of(&video, lreg::VBBASE)];
    let rise = [of(&ghost, lreg::VSCADR), of(&ghost, lreg::VBBASE)];
    for k in [1, 0] {
        if k == 1 {
            for (o, v) in video.into_iter().chain(open) {
                e.regs.write32(o, v);
            }
        } else {
            for (o, v) in closed.into_iter().chain(gone) {
                e.regs.write32(o, v);
            }
        }
        f.sigs[k] = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
    }
    f.front = 0;
    log!(
        "  T4 signatures {:08x?}; closed is the plain picture: {}",
        f.sigs,
        f.sigs[0] == plain
    );
    for (a, b) in [(640, 640), (640, 643), (642, 643), (643, 643), (0, 0)] {
        let ways = [
            [
                Step {
                    after: 0,
                    at: a,
                    set: &gone[..],
                },
                Step {
                    after: 0,
                    at: b,
                    set: &closed[..],
                },
            ],
            [
                Step {
                    after: 0,
                    at: a,
                    set: &video[..],
                },
                Step {
                    after: 0,
                    at: b,
                    set: &open[..],
                },
            ],
        ];
        both_ways(
            e,
            &mut f,
            format_args!("T4 at once: the video plane at {a}, the graphics plane at {b}"),
            [&ways[0], &ways[1]],
            [0, 0],
            Some(&away),
        );
    }
    for at in [643, 644, 0, 2] {
        let ways = [
            [
                Step {
                    after: 0,
                    at,
                    set: &closed[..],
                },
                Step {
                    after: 0,
                    at,
                    set: &rise[..],
                },
                Step {
                    after: FRAME_US / 2,
                    at: 643,
                    set: &gone[..],
                },
            ],
            [
                Step {
                    after: 0,
                    at: 643,
                    set: &ghost[..],
                },
                Step {
                    after: FRAME_US / 2,
                    at,
                    set: &sink[..],
                },
                Step {
                    after: 0,
                    at,
                    set: &open[..],
                },
            ],
        ];
        both_ways(
            e,
            &mut f,
            format_args!("T4 unseen a refresh before or after: the change at {at}"),
            [&ways[0], &ways[1]],
            [0, 1],
            Some(&away),
        );
    }
    let v = e_off(e, lreg::VSCADR);
    e.regs.write32(lreg::VSCADR, v);
    e.regs.write32(dreg::GBBASE, gb);
    for (off, v) in was {
        let v = if off == lreg::VSCADR {
            v & !(1 << 31)
        } else {
            v
        };
        e.regs.write32(off, v);
    }
    park_hidden_video(&mut e.regs);
    e.regs.write32(lreg::VOVRCLK, clock);
    e.regs.write32(lreg::BGCOLOR, bg);
    log!(
        "T: done, GSCADR back to 0x{:08x}, GBBASE 0x{:08x}, the video plane off",
        e.regs.read32(dreg::GSCADR),
        e.regs.read32(dreg::GBBASE)
    );
}

/// The plane changes test U makes as the OS does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Own {
    /// `services/graphics`' `layer.rs`: `write_place`, then `apply_commit`.
    Layer,
    /// `fade.rs`: `fade_begin`, `fade_rise` with the flip, `fade_end`.
    Fade,
    /// `rp-mbx-render`: `depth_ready`, `depth_planes`, `depth_off`.
    Depth,
}

/// One of test U's changes: what the video plane shows, and the graphics
/// plane's part.
struct OwnPlane {
    kind: Own,
    set: [(usize, u32); 9],
    gb: u32,
}

impl OwnPlane {
    fn video(&self) -> u32 {
        self.set
            .iter()
            .find(|r| r.0 == lreg::VSCADR)
            .map_or(0, |r| r.1)
    }

    /// The set-up, unseen: the overlay clock on first.
    fn ready(&self, e: &mut Engine<Mmio>) {
        if self.kind != Own::Layer {
            let v = e_off(e, lreg::VSCADR);
            e.regs.write32(lreg::VSCADR, v);
        }
        let c = e.regs.read32(lreg::VOVRCLK);
        e.regs.write32(lreg::VOVRCLK, c | 1);
        for (off, v) in self.set {
            if off != lreg::VSCADR {
                e.regs.write32(off, v);
            } else if self.kind == Own::Fade {
                e.regs.write32(off, v & !(1 << 31));
            }
        }
    }

    /// The stream on, with the graphics plane's change.
    fn go(&self, e: &mut Engine<Mmio>) {
        match self.kind {
            Own::Layer => {
                e.regs.write32(lreg::VSCADR, self.video());
                e.regs.write32(dreg::GSCADR, scadr(1));
            }
            Own::Fade => {
                let v = e.regs.read32(lreg::VSCADR);
                e.regs.write32(lreg::VSCADR, v | 1 << 31);
                e.regs.write32(dreg::GSCADR, scadr(1));
            }
            Own::Depth => {
                let g = e.regs.read32(dreg::GBBASE);
                e.regs.write32(dreg::GBBASE, OPEN.bbase(g));
                e.regs.write32(lreg::VSCADR, self.video());
                let g = e.regs.read32(dreg::GBBASE);
                e.regs.write32(dreg::GBBASE, g);
                let v = e.regs.read32(lreg::VBBASE);
                e.regs
                    .write32(lreg::VBBASE, (v & 0x00FF_FFFF) | OPEN_DIM << 24);
                e.regs
                    .write32(dreg::GSCADR, OPEN.scadr(1 << 31 | (PICS[0] / 16) as u32));
            }
        }
    }

    /// The plane off, picture 1 alone left.
    fn end(&self, e: &mut Engine<Mmio>) {
        if self.kind == Own::Depth {
            let g = e.regs.read32(dreg::GBBASE);
            e.regs.write32(dreg::GBBASE, Layer::SOLO.bbase(g));
            let s = e.regs.read32(dreg::GSCADR);
            e.regs.write32(dreg::GSCADR, Layer::SOLO.scadr(s));
        }
        rp_drv_mbx_display::video_hide(&mut e.regs);
        e.regs.write32(dreg::GSCADR, scadr(1));
    }

    /// Picture 0 alone, the hidden window waiting elsewhere, so a set-up
    /// that lands a refresh late shows; its clock off, as the OS leaves it,
    /// or `kept` on.
    fn rest(&self, e: &mut Engine<Mmio>, away: &[(usize, u32); 9], kept: bool) {
        until_flip(e, None);
        e.regs.write32(dreg::GSCADR, scadr(0));
        e.regs.write32(dreg::GBBASE, self.gb);
        let c = e.regs.read32(lreg::VOVRCLK);
        e.regs.write32(lreg::VOVRCLK, c | 1);
        for &(off, v) in away {
            e.regs.write32(off, v);
        }
        rt::delay_us(2 * FRAME_US);
        if !kept {
            rp_drv_mbx_display::video_hide(&mut e.regs);
        }
    }
}

/// An opening's graphics plane part of the way in, and the brightness of the
/// screen under it.
const OPEN: Layer = Layer {
    slot: Slot::Middle,
    blend: Blend::Global(96),
};
const OPEN_DIM: u32 = 200;

/// Spins for a line on which the OS begins a flip.
fn until_flip(e: &mut Engine<Mmio>, mut w: Option<&mut Watch>) {
    let t0 = rt::ticks();
    while !rp_drv_mbx_display::flip_start(line(e)) && us_since(t0) < GIVE_UP_US {
        if let Some(w) = w.as_deref_mut() {
            let _ = w.tick(&mut e.regs, rt::ticks());
        }
    }
}

/// How one of test U's rows goes about it.
struct OwnWay {
    what: &'static str,
    /// The set-up's line.
    at: u32,
    /// Everything on that one line, as the OS did before: the known bad.
    once: bool,
    /// The overlay clock left on while the plane is hidden.
    kept: bool,
    /// Refreshes the plane is off before each time.
    off: u32,
    times: u32,
}

/// Test U (`RP_GLESFEAT_OWN`): the OS's own plane changes, register for
/// register and in its order (R610's fix, `07afb14a`). Test T kept the
/// video plane's overlay clock on throughout; the OS has it off while the
/// plane is hidden and switches it on with the set-up, as little as 77 us
/// before the plane shows. Unattended, a minute or two, every register put
/// back.
///
/// A layer of four sizes, a look's fade and an opening, each switched on
/// from picture 0 and off onto picture 1, the set-up on each line the OS
/// may make it on; then the clock kept on, the plane off for longer, and
/// the old way, which must be caught or the test sees nothing.
///
/// *Stop rule, one run:* the OS's lines whole: its way stays. Whole only
/// from line 320, or only with the clock kept on: the OS sets up that way.
pub(super) fn own(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    log!("U: the OS's own plane changes, its overlay clock included (R610)");
    let mut f = pictures(e, vram);
    let plain = f.sigs;
    let gamma = e.regs.read32(dreg::GSCTRL) & 1 << 26 != 0;
    let gb = e.regs.read32(dreg::GBBASE);
    // Picture `k` from `row` on, in a window `h` rows high from `y`.
    let window = |k: usize, row: usize, w: u16, y: u16, h: u16, l: Layer| {
        let mut v = VideoPlane::new(VideoFormat::Rgb565, w, h, PICS[k] + row * LABEL_STRIDE);
        v.stride = LABEL_STRIDE;
        v.registers_scaled(l, gamma, Scale { y, ..Scale::NONE })
    };
    let mid = |blend| Layer {
        slot: Slot::Middle,
        blend,
    };
    let was = window(0, 0, 480, 0, 640, mid(Blend::Opaque)).map(|(o, _)| (o, e.regs.read32(o)));
    let clock = e.regs.read32(lreg::VOVRCLK);
    let bg = e.regs.read32(lreg::BGCOLOR);
    e.regs.write32(lreg::BGCOLOR, 0);
    let away = window(1, 100, 240, 100, 64, mid(Blend::Opaque)).map(|(o, v)| {
        let on = if o == lreg::VSCADR { 1 << 31 } else { 0 };
        (o, v & !on)
    });
    // (a layer's picture 8 rows off its place, so it is seen to be there)
    let layer = |w, y: u16, h| window(0, usize::from(y) + 8, w, y, h, mid(Blend::Opaque));
    let under = Layer {
        slot: Slot::Bottom,
        blend: Blend::Global(255),
    };
    let ways = [
        ("the OS's way, set up at", 640, false, false, 2, 16),
        ("the OS's way, set up at", 642, false, false, 2, 16),
        ("set up at", 320, false, false, 2, 8),
        ("set up at", 644, false, false, 2, 8),
        ("the clock kept on, set up at", 640, false, true, 2, 8),
        ("off for 40 refreshes, set up at", 640, false, false, 40, 4),
        ("CONTROL, all of it as before at", 640, true, false, 2, 8),
    ]
    .map(|(what, at, once, kept, off, times)| OwnWay {
        what,
        at,
        once,
        kept,
        off,
        times,
    });
    for (name, kind, set) in [
        (
            "U1 a layer 480x604 from row 36",
            Own::Layer,
            layer(480, 36, 604),
        ),
        ("U1 a layer 480x640", Own::Layer, layer(480, 0, 640)),
        (
            "U1 a layer 480x320 from row 0",
            Own::Layer,
            layer(480, 0, 320),
        ),
        (
            "U1 a layer 240x160 from row 240",
            Own::Layer,
            layer(240, 240, 160),
        ),
        (
            "U2 a look's fade",
            Own::Fade,
            window(0, 0, 480, 0, 640, mid(Blend::Global(255))),
        ),
        (
            "U3 an opening",
            Own::Depth,
            window(1, 0, 480, 0, 640, under),
        ),
    ] {
        let p = OwnPlane { kind, set, gb };
        p.rest(e, &away, false);
        p.ready(e);
        rt::delay_us(2 * FRAME_US);
        p.go(e);
        let shown = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
        p.end(e);
        let left = sig::settled(&mut e.regs, rt::ticks, f.late / 3 * 2).unwrap_or(0);
        log!(
            "  {name}: shown {shown:08x}, picture 0 {:08x}, picture 1 {:08x}; off leaves picture 1: {}",
            plain[0],
            plain[1],
            left == plain[1]
        );
        // A fade's first refresh must look like the picture before it.
        let same = shown == plain[0];
        for way in &ways {
            own_way(e, &mut f, &p, way, &away, (name, shown, same));
        }
    }
    until_flip(e, None);
    rp_drv_mbx_display::video_hide(&mut e.regs);
    e.regs.write32(dreg::GSCADR, scadr(0));
    e.regs.write32(dreg::GBBASE, gb);
    for (off, v) in was {
        let on = if off == lreg::VSCADR { 1 << 31 } else { 0 };
        e.regs.write32(off, v & !on);
    }
    park_hidden_video(&mut e.regs);
    e.regs.write32(lreg::VOVRCLK, clock);
    e.regs.write32(lreg::BGCOLOR, bg);
    log!(
        "U: done, GSCADR back to 0x{:08x}, GBBASE 0x{:08x}, the video plane off",
        e.regs.read32(dreg::GSCADR),
        e.regs.read32(dreg::GBBASE)
    );
}

/// One row of test U: change `p` made `way.times` times, every refresh from
/// the set-up on judged.
#[inline(never)]
fn own_way(
    e: &mut Engine<Mmio>,
    f: &mut Flips,
    p: &OwnPlane,
    way: &OwnWay,
    away: &[(usize, u32); 9],
    (name, shown, same): (&str, u32, bool),
) {
    let (mut on, mut off, mut never, mut missed, mut late) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut us_max = 0;
    for _ in 0..way.times {
        rt::check_in();
        p.rest(e, away, way.kept);
        f.front = 0;
        let mut w = f.watch(e);
        watch_for(e, &mut w, way.off * FRAME_US);
        wait_line(e, &mut w, way.at);
        p.ready(e);
        let t0 = rt::ticks();
        if !way.once {
            // (as `depth_ready`: set up past line 643, the next one's)
            while rp_drv_mbx_display::flip_line(line(e)) && us_since(t0) < GIVE_UP_US {
                let _ = w.tick(&mut e.regs, rt::ticks());
            }
            until_flip(e, Some(&mut w));
        }
        us_max = us_max.max(us_since(t0));
        if !same {
            f.seq += 1;
            w.send(f.seq, shown);
        }
        p.go(e);
        late += u32::from(!way.once && !rp_drv_mbx_display::flip_line(line(e)));
        watch_for(e, &mut w, 2 * FRAME_US + 2_000);
        never += u32::from(!same && w.shown.is_none());
        let before = w.judge.torn + w.judge.back;
        on += before;
        if way.once {
            wait_line(e, &mut w, way.at);
        } else {
            until_flip(e, Some(&mut w));
        }
        f.seq += 1;
        w.send(f.seq, f.sigs[1]);
        p.end(e);
        late += u32::from(!way.once && !rp_drv_mbx_display::flip_line(line(e)));
        watch_for(e, &mut w, 2 * FRAME_US + 2_000);
        never += u32::from(w.shown.is_none());
        off += w.judge.torn + w.judge.back - before;
        missed += w.missed;
    }
    log!(
        "  {name}, {} {}: bad refreshes coming on {on} of {} times, going off {off}; never shown {never}, missed {missed}, ended past the flip lines {late}; on at most {us_max} us after the set-up",
        way.what,
        way.at,
        way.times
    );
}

/// Stream register `off` as it stands, its stream off.
fn e_off(e: &mut Engine<Mmio>, off: usize) -> u32 {
    e.regs.read32(off) & !(1 << 31)
}
