//! Today judges its own refreshes (R610; `RP_TODAY_TEAR`, replay builds
//! only): after each change of the planes the loop is held a few refreshes
//! and the display's own signature of each (`DSIG`) says whether it was one
//! whole picture ([`rp_drv_mbx_display::sig::Change`]).
//!
//! **Rule 0.** A torn refresh is usually looked for by eye or by a camera;
//! `rp-glesfeat`'s test U judged the OS's writes on pictures of its own.
//! Here the OS judges itself, on the pictures it really shows, from the
//! moments its own loop really writes at: an opening, its landing, one
//! ended part-way, the look's fade, a flip. The hold makes a movement
//! coarser, never what is written or on which line. A change made wrong on
//! purpose, now and then, shows that the judge sees one.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_mbx_display::layers::reg as lreg;
use rp_drv_mbx_display::sig::{self, Change, Seen};
use rp_drv_mbx_display::{flip_start, reg, scan_line};
use rp_hal_api::RegisterBus as _;

/// The build that judges.
pub(super) const TEAR: bool = checks::PROBES && option_env!("RP_TODAY_TEAR").is_some();

/// A refresh, in ticks (3.25 a us).
const REFRESH: u32 = 16_600 * 13 / 4;
/// The registers a change of the planes is seen by.
const PLANES: [usize; 6] = [
    reg::GSCADR,
    reg::GBBASE,
    lreg::VSCADR,
    lreg::VBBASE,
    lreg::VSADR,
    lreg::VSCTRL,
];
/// A change's kind, by the video plane before and after.
const KINDS: [&str; 4] = ["one plane", "off", "on", "two planes"];
/// Changes made wrong on purpose.
const CONTROLS: u32 = 6;
/// The looks changed on Today: from when, how often, how many (even: the
/// look ends as it began).
const LOOKS: (u64, u64, u32) = (22_000, 1_500, 10);

struct Tear {
    regs: [u32; 6],
    looked: u32,
    copies: u32,
    settled: Option<u32>,
    /// By kind: whole, half, alike, mixed, mixed before, not told.
    counts: [[u32; 6]; 4],
    /// Made wrong on purpose, and seen.
    controls: [u32; 2],
    controlled: bool,
    looks: u32,
    cut_at: u64,
    was: Option<rp_weather::settings::Appearance>,
}

static T: rt::Global<Tear> = rt::Global::new(Tear {
    regs: [0; 6],
    looked: 0,
    copies: 0,
    settled: None,
    counts: [[0; 6]; 4],
    controls: [0; 2],
    controlled: false,
    looks: 0,
    cut_at: 0,
    was: None,
});

fn next(regs: &mut Mmio) -> Option<u32> {
    sig::next(regs, rt::ticks, REFRESH)
}

/// A look at the planes: a change since the last held and judged.
#[inline(never)]
#[optimize(size)]
pub(super) fn pass(gfx: &mut Graphics<'static, Mmio, Vram>, now_ms: u64) {
    T.with(|t| judge(t, gfx, now_ms));
}

#[optimize(size)]
fn judge(t: &mut Tear, gfx: &mut Graphics<'static, Mmio, Vram>, now_ms: u64) {
    let st = gfx.starts();
    // (a copy or a render into the shown picture changes it with no
    // register written: what was held before is then not known)
    let copies = st
        .two_d_behind
        .wrapping_add(st.two_d_now)
        .wrapping_add(st.screen1)
        .wrapping_add(st.behind);
    if copies != t.copies {
        (t.copies, t.settled) = (copies, None);
    }
    let deep = gfx.two_d().depth_shown();
    t.controlled &= deep;
    let r = &mut gfx.two_d().parts().0.regs;
    let line = scan_line(r);
    let now = rt::ticks();
    let gap = now.wrapping_sub(core::mem::replace(&mut t.looked, now));
    let regs = PLANES.map(|o| r.read32(o));
    let old = core::mem::replace(&mut t.regs, regs);
    if regs == old || old == [0; 6] {
        return;
    }
    let on = |v: &[u32; 6]| usize::from(v[2] >> 31 != 0);
    let kind = on(&old) | on(&regs) << 1;
    let into = (line + 2) % 645 * (REFRESH / 645);
    // The refresh before it: the one ending now, or the last one ended.
    let prev = if line >= 643 {
        next(r)
    } else {
        while scan_line(r) < sig::PUBLISHED_LINE {}
        Some(r.read32(sig::DSIG))
    };
    let (Some(prev), Some(first), Some(settled)) = (prev, next(r), next(r)) else {
        return;
    };
    let c = Change {
        before: t.settled,
        prev,
        first,
        settled,
    };
    let seen = c.seen();
    t.settled = Some(settled);
    let n = if gap > into + REFRESH {
        5 // made at a refresh nobody looked at
    } else if matches!(seen, Seen::Mixed) && next(r) != Some(settled) {
        t.settled = None;
        5 // still changing (the engine, not the planes)
    } else {
        match seen {
            Seen::Whole => 0,
            Seen::Half => 1,
            Seen::Alike => 2,
            Seen::Mixed => 3,
            Seen::MixedBefore => 4,
        }
    };
    t.counts[kind][n] += 1;
    if matches!(n, 3 | 4) && t.counts[kind][n] <= 8 {
        let _ = rp_logln!(
            RunLog,
            "tear: {} ({}) at {now_ms} ms, seen on line {line}, {} us after the last look: {:x?} {prev:x} {first:x} {settled:x}; {old:x?} -> {regs:x?}",
            KINDS[kind],
            if n == 3 { "mixed" } else { "mixed before" },
            gap / 13 * 4,
            c.before,
        );
    }
    if deep && !t.controlled && kind == 3 && t.controls[0] < CONTROLS {
        t.controlled = true;
        control(t, r, settled);
    }
    t.looked = rt::ticks();
}

/// The graphics plane's alpha changed in mid-refresh, as the OS never
/// does, then put back on the flip lines: the judge must see it.
#[optimize(size)]
fn control(t: &mut Tear, r: &mut Mmio, before: u32) {
    let g = r.read32(reg::GBBASE);
    let t0 = rt::ticks();
    while !(300..340).contains(&scan_line(r)) {
        if rt::ticks().wrapping_sub(t0) > 2 * REFRESH {
            return;
        }
    }
    r.write32(reg::GBBASE, g ^ 0x6000_0000);
    let (first, settled) = (next(r), next(r));
    let t0 = rt::ticks();
    while !flip_start(scan_line(r)) && rt::ticks().wrapping_sub(t0) < 2 * REFRESH {}
    r.write32(reg::GBBASE, g);
    // (the last wrong refresh, then one put right)
    let _ = (next(r), next(r));
    if let (Some(first), Some(settled)) = (first, settled) {
        let c = Change {
            before: Some(before),
            prev: before,
            first,
            settled,
        };
        t.controls[0] += 1;
        t.controls[1] += u32::from(c.seen() == Seen::Mixed);
    }
}

/// Today's look changed back and forth at rest, never saved, for the
/// fades: every second one ended part-way by a frame, as a tap's.
#[inline(never)]
#[optimize(size)]
pub(super) fn looks(shell: &mut Shell, still: bool, now_ms: u64) {
    use rp_weather::settings::Appearance;
    T.with(|t| {
        let (from, every, n) = LOOKS;
        if t.cut_at != 0 && now_ms >= t.cut_at {
            t.cut_at = 0;
            shell.redraw(rp_draw::Rect::new(0, 0, 480, 32));
        }
        if t.looks > n || now_ms < from + u64::from(t.looks) * every || !still {
            return;
        }
        if shell.screen() != rp_shell::Screen::Today {
            return;
        }
        let was = *t.was.get_or_insert(shell.appearance());
        if t.looks == n {
            shell.set_appearance(was);
        } else {
            shell.set_appearance(if shell.light() {
                Appearance::Dark
            } else {
                Appearance::Light
            });
            if t.looks % 2 == 1 {
                t.cut_at = now_ms + 110;
            }
        }
        t.looks += 1;
    });
}

/// The run's verdict, at its end.
#[inline(never)]
#[optimize(size)]
pub(super) fn report() {
    T.with(|t| {
        for (k, c) in KINDS.iter().zip(&t.counts) {
            let _ = rp_logln!(
                RunLog,
                "tear: {k}: {} whole, {} whole from their first refresh, {} alike, {} MIXED, {} mixed before, {} not told",
                c[0], c[1], c[2], c[3], c[4], c[5]
            );
        }
        let mixed: u32 = t.counts.iter().map(|c| c[3]).sum();
        let judged: u32 = t.counts.iter().map(|c| c[0] + c[1] + c[3] + c[4]).sum();
        let _ = rp_logln!(
            RunLog,
            "tear: {mixed} of {judged} judged changes mixed; made wrong on purpose {}, seen {}; looks changed {}",
            t.controls[0],
            t.controls[1],
            t.looks
        );
    });
}
