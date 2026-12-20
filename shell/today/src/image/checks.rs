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
            let _ = writeln!(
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

