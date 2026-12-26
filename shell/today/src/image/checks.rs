//! The shell's emulator and replay checks in its loop (R787a, out of
//! `fn main`): the look check's screen read back, the replay's end.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The look check (`cargo xtask emu-today-look`): Weather's screen read
/// back whole and compared, the image's half of the check.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn look_check_pass(
    pc: Option<rp_graphics::ClientId>,
    shell: &mut Shell,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    look_wrong: &mut u32,
    now_ms: u64,
    look_seen: &mut [[u32; 4]; 2],
    look_unknown: &mut u32,
    look_last: &mut Option<bool>,
) {
    if LOOK_CHECK
        && let Some(pc) = pc
        && matches!(shell.screen(), rp_shell::Screen::Weather)
        && !shell.needs_frame()
        && !gfx.busy()
        && !gfx.commit_pending()
        // Mid-fade the glass is the two looks mixed (R442 L4).
        && !gfx.fading()
    {
        let want = shell.light();
        let tab = shell.weather_page().0;
        let look = &rp_today::look::CHROME;
        // The page is judged only at rest: while it grows in its
        // content passes under the points (X51v run today-0062: two
        // single passes on Hourly, the dark glass right, the points
        // on its graph); the chrome always.
        let page = if shell.animating() {
            &[]
        } else {
            rp_today::look::page_points(tab)
        };
        // The chrome and the page vote apart: a page of the wrong
        // look under the right chrome (run r184s3c) is wrong.
        let mut cpx = [None; rp_today::look::CHROME.len()];
        let mut ppx = [None; 9];
        for (o, p) in cpx.iter_mut().zip(look) {
            *o = gfx.shown_at(pc, p.x, p.y);
        }
        // A page on the layer is judged only where the layer covers
        // it (a page growing in shows the wallpaper below its
        // window: the emulator's run, 2026-11-06).
        let on_layer = gfx.layer().is_some();
        for (o, p) in ppx.iter_mut().zip(page) {
            *o = gfx
                .shown_parts_at(pc, p.x, p.y)
                .filter(|s| !on_layer || s.over.is_some())
                .map(|s| s.out);
        }
        let chrome = rp_today::look::verdict(look, &cpx);
        let on_page = rp_today::look::verdict(page, &ppx[..page.len()]);
        // A Weather page the shell has on the layer but the display
        // shows no layer: the page is missing, whatever the pixels
        // say (the X51v's run today-0065: past Radar the bare
        // wallpaper showed, read "light", so only the dark look
        // caught it).
        let missing = !page.is_empty() && shell.page_layer().is_some() && !on_layer;
        let wrong = missing || chrome == Some(!want) || on_page == Some(!want);
        let moving = shell.animating() && !rp_today::look::page_points(tab).is_empty();
        let right = chrome == Some(want) && (page.is_empty() || on_page == Some(want));
        if wrong {
            *look_wrong += 1;
            if *look_wrong <= 8 {
                let l = |v: &Option<u32>| v.map_or(0, rp_today::look::luma);
                let (cl, pl) = (cpx.map(|v| l(&v)), ppx.map(|v| l(&v)));
                // Written by hand, not `{:?}` (R427: the derived
                // Debug cost the look image its room).
                let mut w = RunLog;
                let _ = write!(
                    w,
                    "LOOK WRONG at {now_ms} ms: page {tab}, the look is {}; the chrome says ",
                    if want { "light" } else { "dark" },
                );
                let _ = rp_today::look::write_vote(&mut w, chrome, &cl);
                let _ = w.write_str(", the page ");
                let _ = rp_today::look::write_vote(&mut w, on_page, &pl[..page.len()]);
                let _ = writeln!(
                    w,
                    "{}",
                    if missing {
                        "; no page on the layer"
                    } else {
                        ""
                    },
                );
                // Why: each plane's part at the page's first
                // points, and the layer's window as the service
                // has it.
                for p in page.iter().take(3) {
                    let _ = write!(w, "  at ({}, {}): ", p.x, p.y);
                    let parts = gfx
                        .shown_parts_at(pc, p.x, p.y)
                        .map(|s| (s.under, s.over, s.out));
                    let _ = rp_today::look::write_parts(&mut w, parts);
                    match gfx.layer() {
                        Some(l) => {
                            let _ = writeln!(
                                w,
                                "; the layer's window {},{} {}x{} from row {}",
                                l.win.x, l.win.y, l.win.w, l.win.h, l.win.row
                            );
                        }
                        None => {
                            let _ = w.write_str(
                                "; no layer
",
                            );
                        }
                    }
                }
            }
        } else if moving {
            // The chrome right, the page not judged while it moves.
        } else if right {
            look_seen[usize::from(want)][usize::from(tab.min(3))] += 1;
        } else {
            *look_unknown += 1;
            // Why it couldn't judge (R187: 1,688 unknown and the dark
            // Hourly page never judged at 4 PM, today-0071, with no
            // pixel logged): the first few, each point's brightness
            // (0 where not read), the chrome's and the page's.
            if *look_unknown <= 8 {
                let l = |v: &Option<u32>| v.map_or(0, rp_today::look::luma);
                let (cl, pl) = (cpx.map(|v| l(&v)), ppx.map(|v| l(&v)));
                let mut w = RunLog;
                let _ = write!(
                    w,
                    "LOOK UNKNOWN at {now_ms} ms: page {tab}, the look is {}; the chrome says ",
                    if want { "light" } else { "dark" },
                );
                let _ = rp_today::look::write_vote(&mut w, chrome, &cl);
                let _ = w.write_str(", the page ");
                let _ = rp_today::look::write_vote(&mut w, on_page, &pl[..page.len()]);
                let _ = writeln!(w, "; on the layer {on_layer}");
            }
        }
        if *look_last != Some(want) {
            *look_last = Some(want);
            let _ = rp_logln!(
                RunLog,
                "look check: the {} look chosen at {now_ms} ms",
                if want { "light" } else { "dark" }
            );
        }
    }
}

/// The replay's end: every step taken, every answer on the screen.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn replay_end(
    replay: &mut core::iter::Peekable<impl Iterator<Item = rp_today::replay::Step>>,
    showing: &mut Option<u32>,
    pending: &mut Option<u32>,
    shell: &mut Shell,
    latency: &mut Latency,
    settle: &mut Latency,
    queueing: &mut Latency,
    to_flip: &mut Latency,
    period: &mut Latency,
    back: &mut bool,
) {
    // The replay's end: every step taken, every answer on the screen.
    if REPLAY
        && replay.peek().is_none()
        && showing.is_none()
        && pending.is_none()
        && !shell.needs_frame()
    {
        let (n, median, worst) = latency.summary();
        let (sn, smedian, sworst) = settle.summary();
        let (_, qmedian, qworst) = queueing.summary();
        let (_, fmedian, fworst) = to_flip.summary();
        let (pn, pmedian, pworst) = period.summary();
        let _ = writeln!(
            RunLog,
            // Every number named in full: the ratchet names each
            // by the words before it (`cargo xtask perf`).
            "TR touch replay{}: touch to flush median Some({median}), touch to flush worst Some({worst}); \
             landing to verdict median Some({smedian}), landing to verdict worst Some({sworst}); \
             frame and queueing median Some({qmedian}), frame and queueing worst Some({qworst}); \
             queue to flip median Some({fmedian}), queue to flip worst Some({fworst}); \
             pen-down period median Some({pmedian}), pen-down period worst Some({pworst}) \
             (us; {n} answered, {sn} presses, {pn} periods)",
            if REPLAY_RECORD {
                " with the recorder"
            } else {
                ""
            }
        );
        *back = true;
    }
}

/// R914 and R922's probes: in replay builds only (the unattended runs
/// that prove them), never in a kit.
pub(super) const PROBES: bool =
    option_env!("RP_TODAY_REPLAY").is_some() || option_env!("RP_TODAY_PROBES").is_some();
/// R914's run holds the light look (`RP_TODAY_HOLD_LIGHT`, replay builds).
pub(super) const HOLD_LIGHT: bool = PROBES && option_env!("RP_TODAY_HOLD_LIGHT").is_some();

/// R914 (the owner, kit dede9f31: words gray on the light glass on the
/// X51v, dark in LegacySync's replay): once in the light look, Weather's
/// first page at rest, its word rows read back point by point; the
/// darkest word pixel's parts in the card log, the graphics plane's, the
/// video plane's colour and alpha over it, and the pixel shown. A dark
/// colour under an alpha short of 255 is the composing (the engine's
/// 32 bpp blend lowering the alpha, docs/hw/2700g.md B6); a gray colour
/// at full alpha is the word as drawn.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn word_probe(
    pc: Option<rp_graphics::ClientId>,
    shell: &Shell,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    now_ms: u64,
) {
    use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static DONE: AtomicBool = AtomicBool::new(false);
    let Some(pc) = pc.filter(|_| PROBES) else {
        return;
    };
    if DONE.load(Relaxed)
        || !shell.light()
        || !matches!(shell.screen(), rp_shell::Screen::Weather)
        || shell.weather_page().0 != 0
        || shell.animating()
        || shell.needs_frame()
        || gfx.busy()
        || gfx.fading()
    {
        return;
    }
    DONE.store(true, Relaxed);
    let mut at = None::<(u16, u16)>;
    let (mut best, mut dark, mut n) =
        (None::<(u32, rp_drv_mbx_display::layers::Shown)>, 0u32, 0u32);
    for y in [140u16, 155, 170, 185, 215, 222] {
        for x in (40u16..220).step_by(2) {
            let Some(s) = gfx.shown_parts_at(pc, x, y) else {
                continue;
            };
            let l = u32::from(rp_today::look::luma(s.out));
            n += 1;
            if l < 96 {
                dark += 1;
            }
            if best.is_none_or(|b| l < b.0) {
                best = Some((l, s));
                at = Some((x, y));
            }
        }
    }
    // the line through the darkest point, 12 px each side: the stroke and
    // its glow ring's width and level (R914's next suspect)
    if let Some((_, s0)) = best {
        let _ = s0;
    }
    if let Some((bx, by)) = at {
        let _ = rp_log!(RunLog, "look probe (R914) the line through it at y {by}:");
        for x in bx.saturating_sub(12)..=bx + 12 {
            if let Some(s) = gfx.shown_parts_at(pc, x, by) {
                let _ = rp_log!(RunLog, " {}", rp_today::look::luma(s.out));
            }
        }
        let _ = writeln!(RunLog);
    }
    let _ = match best {
        Some((l, s)) => rp_logln!(
            RunLog,
            "look probe (R914) at {now_ms} ms, light glass, Weather's words: {n} points, {dark} dark (under 96); the darkest {l}: graphics {:06x}, video over {:?}, shown {:06x}",
            s.under,
            s.over,
            s.out
        ),
        None => rp_logln!(RunLog, "look probe (R914): nothing read back"),
    };
}

/// R922 (the owner, kit dede9f31: Calendar's bottom row gone on Agenda):
/// with a program shown and still, the foot's word row read back each
/// 2 s; logged when it changes: how many of its points differ from the
/// row's mean (words drawn) and whether the video plane covers it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn foot_probe(
    pc: Option<rp_graphics::ClientId>,
    shell: &Shell,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    now_ms: u64,
) {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static LAST: AtomicU32 = AtomicU32::new(u32::MAX);
    let Some(pc) = pc.filter(|_| PROBES) else {
        return;
    };
    let now = now_ms as u32;
    if now < NEXT.load(Relaxed)
        || matches!(
            shell.screen(),
            rp_shell::Screen::Today | rp_shell::Screen::Weather
        )
        || shell.needs_frame()
        || gfx.busy()
    {
        return;
    }
    NEXT.store(now + 4000, Relaxed);
    let _ = LAST.load(Relaxed);
    let _ = rp_log!(
        RunLog,
        "foot probe (R922) at {now_ms} ms on {:?}:",
        shell.screen()
    );
    for y in [566u16, 576, 586, 530] {
        let mut px = [0u32; 112];
        for (i, p) in px.iter_mut().enumerate() {
            if let Some(s) = gfx.shown_parts_at(pc, 16 + 4 * i as u16, y) {
                *p = u32::from(rp_today::look::luma(s.out));
            }
        }
        let mean = px.iter().sum::<u32>() / px.len() as u32;
        let (lo, hi) = (
            px.iter().min().copied().unwrap_or(0),
            px.iter().max().copied().unwrap_or(0),
        );
        let words = px.iter().filter(|&&l| l.abs_diff(mean) > 24).count();
        let _ = rp_log!(RunLog, " y {y}: {words} off mean {mean} ({lo}-{hi});");
    }
    let _ = writeln!(RunLog);
}
