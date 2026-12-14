//! The frame's jobs in the shell's loop (R787a, out of `fn main`): the
//! video plane's guard, the opening's trace, the frame drawn and timed,
//! a movement's summary line.

#[allow(clippy::wildcard_imports)]
use super::*;

/// R697 (the owner's kits os-0018 and os-0022): ten times a second, the
/// video plane checked against the shell's page and taken down where it
/// would cover the Start bar or menu.
#[inline(never)]
pub(super) fn plane_guard(
    now_ms: u64,
    bar_next: &mut u64,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    shell: &mut Shell,
    bar_last: &mut Option<(&str, (u32, u32, u32, u32))>,
    bar_logged: &mut u32,
) {
    // R697 (the owner's kits os-0018 and os-0022: Weather shown
    // over the Start bar and the Start menu's top, though the shell's
    // guard test proves it never asks for that): ten times a second, the video plane as the
    // chip has it, read off its registers, against the bar and the
    // layer the service believes it shows. A plane over the bar, or
    // one left on with no layer meant (and no commit on its way), is
    // logged once each time it starts, with the registers and the
    // screen, so the run names the cause instead of a guess.
    if now_ms >= *bar_next && !gfx.commit_pending() && !gfx.busy() {
        *bar_next = now_ms + 100;
        let chip = rp_drv_mbx_display::layers::video_now(&mut gfx.two_d().parts().0.regs);
        let meant = gfx.layer();
        let menu = shell.menu_open();
        let bar = u32::from(rp_shell::SOFTKEYS_TOP);
        let bad = chip.filter(|c| c.over).and_then(|c| {
            if menu {
                Some(("OVER THE START MENU", c))
            } else if c.win.1 + c.win.3 > bar {
                Some(("START BAR COVERED", c))
            } else if c.win.1 < u32::from(rp_shell::TITLE_CLOCK.bottom()) {
                Some(("TOP BAR COVERED", c))
            } else if meant.is_none() {
                Some(("LAYER STUCK", c))
            } else {
                None
            }
        });
        let key = bad.map(|(w, c)| (w, c.win));
        if key != *bar_last {
            *bar_last = key;
            if let Some((what, c)) = bad
                && *bar_logged < 16
            {
                *bar_logged += 1;
                let _ = write!(
                    RunLog,
                    "{what} at {now_ms} ms on {}{}: the chip's video plane at {},{} {}x{} (VSCADR {:#010x} VSADR {:#010x} VSCTRL {:#010x} SSSIZE {:#010x}); the layer meant ",
                    shell.screen().name(),
                    if menu { ", the Start menu open" } else { "" },
                    c.win.0,
                    c.win.1,
                    c.win.2,
                    c.win.3,
                    c.regs[0],
                    c.regs[1],
                    c.regs[2],
                    c.regs[3],
                );
                let _ = match meant {
                    Some(l) => writeln!(
                        RunLog,
                        "{},{} {}x{} from row {} (R697)",
                        l.win.x, l.win.y, l.win.w, l.win.h, l.win.row
                    ),
                    None => writeln!(RunLog, "none (R697)"),
                };
            } else if bad.is_none() && *bar_logged > 0 {
                let _ = writeln!(RunLog, "top bar clear again at {now_ms} ms (R697)");
            }
        }
    }
}

/// The opening's trace: once a refresh, after its signature is published,
/// what the display showed.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn trace_pass(
    trace_on: &mut bool,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    last_line: &mut u32,
    trace_due: &mut bool,
    trace_n: &mut usize,
    now_ms: u64,
    meant: &mut (u16, u16, u16, u16, u16),
    trace: &mut [u32],
    revealing: bool,
    trace_end: &mut Option<usize>,
    trace_tail: &mut u32,
    opens: u32,
) {
    // The opening's trace: once a refresh, after its signature is
    // published (line 3 of the next), what the display showed.
    if *trace_on {
        use rp_hal_api::RegisterBus as _;
        let regs = &mut gfx.two_d().parts().0.regs;
        let line = regs.read32(rp_drv_mbx_display::reg::DVLNUM) & 0xFFF;
        // A new refresh began since the last look (the line went
        // back): sampled once its signature is published (line 3).
        if line < *last_line {
            *trace_due = true;
        }
        let published = line >= rp_drv_mbx_display::sig::PUBLISHED_LINE;
        if *trace_due && published && *trace_n < TRACE {
            *trace_due = false;
            let rd = |r: &mut Mmio, o: usize| r.read32(o);
            let t = Refresh {
                ms: now_ms as u32,
                sig: rd(regs, rp_drv_mbx_display::sig::DSIG),
                regs: [
                    rd(regs, rp_drv_mbx_display::reg::GSCADR),
                    rd(regs, rp_drv_mbx_display::layers::reg::VSCADR),
                    rd(regs, rp_drv_mbx_display::layers::reg::VSADR),
                    rd(regs, rp_drv_mbx_display::layers::reg::VSCTRL),
                    rd(regs, rp_drv_mbx_display::layers::reg::SSSIZE),
                ],
                meant: *meant,
                line: gfx.commits().last_line.unwrap_or(0xFFF),
            };
            trace[*trace_n * 10..*trace_n * 10 + 10].copy_from_slice(&t.words());
            *trace_n += 1;
            // After the opening, its tail counts refreshes sampled
            // (it counted loop passes, ~1 a ms, so every trace
            // ended at "Reveal done" and the hand-off was never
            // seen: the run of 2026-10-31).
            if !revealing && !gfx.aside_held() {
                if trace_end.is_none() {
                    *trace_end = Some(*trace_n - 1);
                }
                *trace_tail = trace_tail.saturating_sub(1);
            }
        }
        *last_line = line;
        if *trace_tail == 0 || *trace_n == TRACE {
            *trace_on = false;
            let _ = writeln!(
                RunLog,
                "trace of open {opens}: {trace_n} refreshes (ms, DSIG, GSCADR, VSCADR, VSADR, VSCTRL, SSSIZE; the window meant x,y,w,h,row; @ the last commit's line)"
            );
            // Every opening's end in one line: from the opening's
            // last refresh, how many times the picture changed
            // (none, if the end is seamless) and the refreshes the
            // samples missed (the loop busy), so a clean count is
            // known to be whole (the owner, 2026-11-01: "I asked
            // you to make the logs be able to see it").
            if let Some(e) = trace_end.filter(|&e| e >= 1 && e < *trace_n) {
                let at = |i: usize| Refresh::from_words(&trace[i * 10..i * 10 + 10]);
                let last = at(e - 1);
                let (mut changes, mut missed, mut prev) = (0u32, 0u32, last);
                let mut first = 0;
                for i in e..*trace_n {
                    let t = at(i);
                    if t.sig != prev.sig {
                        if changes == 0 {
                            first = t.ms - last.ms;
                        }
                        changes += 1;
                    }
                    missed += (t.ms - prev.ms).saturating_sub(8) / 17;
                    prev = t;
                }
                let _ = writeln!(
                    RunLog,
                    "open {opens} end: the picture changed {changes} times in the {} refreshes sampled after the opening's last ({} ms; the first change at +{first} ms), {missed} refreshes not sampled",
                    *trace_n - e,
                    prev.ms - last.ms
                );
            }
            // The first opening's refreshes only: every opening's
            // filled the 64 KiB log by the seventh (the option C
            // run, 2026-10-31, lost its end).
            for w in trace[..if opens <= 1 { *trace_n * 10 } else { 0 }].chunks(10) {
                let t = Refresh::from_words(w);
                let _ = writeln!(
                    RunLog,
                    "T {} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} | {},{},{},{},{} @{}",
                    t.ms,
                    t.sig,
                    t.regs[0],
                    t.regs[1],
                    t.regs[2],
                    t.regs[3],
                    t.regs[4],
                    t.meant.0,
                    t.meant.1,
                    t.meant.2,
                    t.meant.3,
                    t.meant.4,
                    t.line
                );
            }
        }
    }
}
