//! The frame's jobs in the shell's loop (R787a, out of `fn main`): the
//! video plane's guard, the opening's trace, the frame drawn and timed,
//! a movement's summary line.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_graphics::compose::SPENT;

/// R524: every moving list slid by the display whatever the switch says
/// (`RP_TODAY_SLIDE` set at build: an unattended run of the slide).
const SLIDE_ALWAYS: bool = option_env!("RP_TODAY_SLIDE").is_some();

/// R697 (kits os-0018 and os-0022): ten times a second, the video plane
/// checked against the shell's page and taken down where it would cover
/// the Start bar or menu.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn plane_guard(
    now_ms: u64,
    bar_next: &mut u64,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    shell: &mut Shell,
    bar_last: &mut Option<(&str, (u32, u32, u32, u32))>,
    bar_logged: &mut u32,
) {
    // R697 (kits os-0018 and os-0022: Weather shown over the Start bar and the Start menu's
    // top, though the shell's guard test proves it never asks for that): ten times a
    // second, the video plane as the chip has it, read off its registers, against the bar
    // and the layer the service believes it shows. A plane over the bar, or one left on
    // with no layer meant (and no commit on its way), is logged once each time it starts,
    // with the registers and the screen, so the run names the cause instead of a guess.
    // (R1111: an app with the whole screen has the plane over it all)
    if now_ms >= *bar_next && !shell.whole() && !gfx.commit_pending() && !gfx.busy() {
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
            } else if meant.is_none() && !gfx.plane_lent() {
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
                let _ = rp_log!(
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
                    Some(l) => rp_logln!(
                        RunLog,
                        "{},{} {}x{} from row {} (R697)",
                        l.win.x,
                        l.win.y,
                        l.win.w,
                        l.win.h,
                        l.win.row
                    ),
                    None => rp_logln!(RunLog, "none (R697)"),
                };
            } else if bad.is_none() && *bar_logged > 0 {
                let _ = rp_logln!(RunLog, "top bar clear again at {now_ms} ms (R697)");
            }
        }
    }
}

/// The opening's trace: once a refresh, after its signature is published,
/// what the display showed.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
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
            let _ = rp_logln!(
                RunLog,
                "trace of open {opens}: {trace_n} refreshes (ms, DSIG, GSCADR, VSCADR, VSADR, VSCTRL, SSSIZE; the window meant x,y,w,h,row; @ the last commit's line)"
            );
            // Every opening's end in one line: from the opening's
            // last refresh, how many times the picture changed
            // (none, if the end is seamless) and the refreshes the
            // samples missed (the loop busy), so a clean count is
            // known to be whole (2026-11-01).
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
                let _ = rp_logln!(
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
                let _ = rp_logln!(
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

/// The backdrop a press or the focus would open a window on, made ahead
/// while still so the window opens on it at once.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn window_pass(
    pc: Option<rp_graphics::ClientId>,
    ls: &mut Loop<'static>,
    commit: &mut Option<(Option<rp_graphics::LayerState>, bool, bool)>,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    late: bool,
    shell: &mut Shell,
    shown: Option<rp_app::aurora::Backdrop>,
    ahead_refused: &mut Option<rp_app::aurora::Backdrop>,
    ahead: &mut Option<rp_app::aurora::Painter>,
    held: &mut bool,
) {
    if let (Some(pc), Some(h)) = (pc, ls.window_pic)
        && commit.is_none()
        && !ls.revealing
        && !gfx.busy()
        && !gfx.aside_held()
        // (R777) never under a drag: its frames come first
        && (late || !shell.stroke_moved())
        && (late
            || (shown.is_none() || over_app(shell, shown))
                && !shell.needs_frame()
                // (A window still closing reads the picture.)
                && !shell.animating()
                && !shell.opening_app()
                && !shell.closing_app())
    {
        let want = if late {
            shown
        } else {
            shell
                .backdrop_ahead()
                .filter(|w| Some(*w) != ls.window_key && Some(*w) != *ahead_refused)
        };
        // Another guess: the one begun is dropped (the picture is
        // nobody's until one is finished).
        if let Some(w) = want
            && ahead.as_ref().is_none_or(|p| p.backdrop() != w)
        {
            *ahead = Some(rp_app::aurora::Painter::new(w));
            (ls.ahead_us, ls.ahead_passes, ls.ahead_ok) = (0, 0, true);
            ls.window_key = None;
        }
        if let Some(p) = ahead.as_mut()
            && matches!(gfx.poll(&mut ls.gclock), Step::Idle)
        {
            let t0 = rt::ticks();
            ls.ahead_ok &= backdrop_bands(gfx, pc, h, ls.window_lit.is_some(), p, AHEAD_BANDS);
            ls.ahead_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
            ls.ahead_passes += 1;
            *held = late && !p.done();
            if p.done() {
                let b = p.backdrop();
                *ahead = None;
                if ls.ahead_ok && gfx.floor_picture(pc, Some(h)).is_ok() {
                    ls.window_key = Some(b);
                } else {
                    *ahead_refused = Some(b);
                }
                let _ = rp_logln!(
                    RunLog,
                    "backdrop: {}, tint {:08X}, painted {} in {} us over {} passes{}",
                    rp_app::aurora::Style::NAMES[b.style as usize],
                    b.tint,
                    if late {
                        "under its window, the frame held,"
                    } else {
                        "ahead of its window"
                    },
                    ls.ahead_us,
                    ls.ahead_passes,
                    if ls.ahead_ok {
                        ""
                    } else {
                        " (a write was refused: painted again at the open)"
                    }
                );
            }
        }
    }
}

/// Whether the Start menu's press names another backdrop than the one the
/// app under it shows, with nothing to draw from that one (R823).
/// Nothing on screen moves or wants a frame: the pass for work that holds
/// the loop, a card write first (R884/R892: the Wi-Fi switch's kept
/// setting, the settings' save and a forecast's file, each written inside a
/// movement, held its frame 113-211 ms on the X51v). One test for all of
/// them, out of line. On a battery running out nothing waits (ADR-0031).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn at_rest(shell: &Shell) -> bool {
    (!shell.needs_frame() && !shell.animating()) || runout::saving()
}

pub(super) fn over_app(shell: &Shell, shown: Option<rp_app::aurora::Backdrop>) -> bool {
    shown.is_some()
        && !shell.needs_frame()
        && !shell.animating()
        && shell.backdrop_ahead().is_some_and(|b| Some(b) != shown)
}

/// A page of Today's part way made ahead, in no list of pages yet, gives
/// its picture back to whatever needs the room now, and is made again when
/// Today is back (R1237): with only finished pages asked, Contacts' list
/// went by the slow path for want of it, and a film got 5 frames for 6.
/// `true` if one did.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn part_made_lent(
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    pc: rp_graphics::ClientId,
    ls: &mut Loop<'static>,
) -> bool {
    let Some((job, i, t0, light)) = ls.page_job.take() else {
        return false;
    };
    while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
    if gfx.free_picture(pc, job.h).is_err() {
        ls.page_job = Some((job, i, t0, light));
        return false;
    }
    ls.pages_lent |= 1 << i;
    ls.pages_check = true;
    let _ = rp_logln!(
        RunLog,
        "page {i}: part way made, its picture given back for the room"
    );
    true
}

/// A list refused for room ([`rp_graphics::compose::Why::room`]) has
/// Today's pages lend their pictures (R559): `true` if any did, so the list
/// is worth asking for again.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn list_room(
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    pc: Option<rp_graphics::ClientId>,
    pages: &mut [Option<(rp_graphics::Handle, u32)>; 3],
    ls: &mut Loop<'static>,
    now_ms: u64,
) -> bool {
    if let Some(st) = gfx.compose_stats()
        // Any refusal for room (R581: since 8eb8be23 named each room
        // check, none is `Why::Memory`, and this never ran)
        && st.why.is_some_and(rp_graphics::compose::Why::room)
        && st.skipped != ls.list_room_seen
        && ls.list_rounds < 2
        && let Some(pc) = pc
    {
        ls.list_room_seen = st.skipped;
        let (free, largest) = gfx.pool_room();
        while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
        let round: &[usize] = if ls.list_rounds == 0 { &[1] } else { &[0, 2] };
        ls.list_rounds += 1;
        let _ = part_made_lent(gfx, pc, ls);
        for &i in round {
            if let Some((h, k)) = pages[i].take() {
                if gfx.free_picture(pc, h).is_ok() {
                    ls.pages_lent |= 1 << i;
                } else {
                    pages[i] = Some((h, k));
                }
            }
        }
        ls.pages_check |= ls.pages_lent != 0;
        let _ = rp_logln!(
            RunLog,
            "list: refused for room at {now_ms} ms (the pool {free} bytes free, its largest block {largest}): the pages lent their pictures: {:#05b} (Hourly 0b010)",
            ls.pages_lent
        );
        return ls.pages_lent != 0;
    }
    false
}

/// The frame: drawn when the shell or the carousel wants one and the
/// engine is free, timed, its commit and flip handed to the graphics
/// service.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn frame_pass(
    commit: &mut Option<(Option<rp_graphics::LayerState>, bool, bool)>,
    shell: &mut Shell,
    ring_due: bool,
    ls: &mut Loop<'static>,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    held: bool,
    pics: &'static rp_draw::pics::Pics<'static>,
    frame: &mut Frame,
    pc: Option<rp_graphics::ClientId>,
    ahead: &mut Option<rp_app::aurora::Painter>,
    now_ms: u64,
    pen_down: bool,
    card: &mut Option<(crate::image::Card, u32)>,
    pages: &mut [Option<(rp_graphics::Handle, u32)>; 3],
    burst_cpu: &mut Latency,
    cpu: &mut rp_gfx::render::CpuRenderer<'_>,
    pending: &mut Option<u32>,
    showing: &mut Option<u32>,
) {
    // K9: the engine's job as each pass sees it, each change kept with its
    // time (the last 48), printed with a finger drag's movement line
    let k = gfx.job_kind();
    if REPLAY_REALTIME && k != ls.jobs_seen_last {
        ls.jobs_seen_last = k;
        trace_push(ls, k);
    }
    // 21: the shell came to want a frame (a pen move it acted on, a tick)
    let want = shell.needs_frame();
    if REPLAY_REALTIME && want && !ls.want_seen {
        trace_push(ls, 21);
    }
    ls.want_seen = want;
    // K9: the next frame built while the last one's 3D list renders or is
    // copied, and its rows drawn into the ring meanwhile (each pass, in
    // strips that end before the service next wants polling): Calendar's
    // drag drew ~19 ms of rows after each frame was handed in, the CPU idle
    // through the render and the copy (os-0037-paging-27). The frame is
    // handed in as built by the next pass that may draw; nothing else
    // draws into it before then.
    // (Never one that puts a Weather page on its layer, changes it or takes
    // it down: a frame built ahead goes in with no commit, so leaving
    // Weather's settings, whose list was still rendering, showed Now's
    // chrome over the bare wallpaper for a frame and the page the frame
    // after, emu-today-look 2026-12-24. It waits for the engine and goes in
    // with its page, one commit.)
    if matches!(gfx.job_kind(), 4..=6)
        && shell.page_layer().map(|v| v.tab) == ls.shown_tab
        && commit.is_none()
        && !ls.revealing
        && !ring_due
        && !held
        && (ls.frame_prepared || shell.needs_frame())
    {
        if !ls.frame_prepared {
            if rp_today::keep_graph(shell, pics, &mut ls.graph_key) {
                ls.pages_check = true;
            }
            rp_today::keep_chart(shell, pics, &mut ls.chart_key);
            ls.z_shell.run(|| shell.frame(frame));
            ls.frame_prepared = true;
        }
        // its backdrop painted already (one painted in its own pass is
        // what the compose copies)
        if !(frame.floor_picture() && shell.backdrop_key() != ls.window_key) {
            ls.rows_ahead += gfx.rows_ahead(frame, &mut ls.gclock);
        }
    }
    // R813: the list on the screen, still, has its rows drawn into the ring a
    // few a pass, so a drag's first frame finds them there (a page that
    // opened drew them all in one frame, 280-378 ms with the loop held).
    // (A still list with a picture moving in it, the Music card's record,
    // is left alone while it moves: those rows change again at once.)
    if ls.rows_cold
        && (ls.list_moved || now_ms.wrapping_sub(ls.list_at.1) > 120)
        && !ls.frame_prepared
        && commit.is_none()
        && !ls.revealing
        && !held
        && !ring_due
        && (gfx.busy() || !shell.needs_frame())
        && !(frame.floor_picture() && shell.backdrop_key() != ls.window_key)
    {
        let seen = gfx.compose_stats();
        let more = gfx.rows_warm(frame);
        if let (Some(a), Some(b)) = (seen, gfx.compose_stats()) {
            filling_line(&mut ls.ring_fill, (&a, &b), more, now_ms as u32);
        }
        ls.rows_cold = more
            || shell.screen() == rp_shell::Screen::Program && list_room(gfx, pc, pages, ls, now_ms);
    }
    if ls.frame_prepared
        && !gfx.busy()
        && (commit.is_some() || ls.revealing || gfx.aside_held() || held)
    {
        // not handed in after all: the frame goes, its damage marked again
        ls.frame_prepared = false;
        for d in frame.dirty() {
            shell.redraw(*d);
        }
        frame.clear();
    }
    if (commit.is_some() || (shell.needs_frame() || ring_due || ls.frame_prepared) && !ls.revealing)
        && !gfx.busy()
        // (a layer's change waiting for the blanking lands first: the
        // slid list's move, R524's slide-1 on the X51v)
        && !gfx.commit_pending()
        && !gfx.aside_held()
        && !held
    {
        let ahead_built = core::mem::take(&mut ls.frame_prepared);
        let t0 = rt::ticks();
        // (a slow frame's line says which part held it)
        let mut built = t0;
        let draw = commit.is_none_or(|(_, _, d)| d);
        // A sky step alone leaves the app composed ahead as it was.
        let sky_only = shell.only_sky_changed();
        if draw {
            // The chart's line painted before the frame that shows
            // it (painted only when still, a chart opened over the
            // last one's line, then swapped: the video,
            // 2026-11-01).
            if !ahead_built {
                if rp_today::keep_graph(shell, pics, &mut ls.graph_key) {
                    ls.pages_check = true;
                }
                rp_today::keep_chart(shell, pics, &mut ls.chart_key);
                ls.z_shell.run(|| shell.frame(frame));
            }
            built = rt::ticks();
            // The window's backdrop, painted before the frame that
            // reads it: straight into the renderer's picture, with
            // the engine idle. What was painted ahead of this open
            // (R547) is kept; only what is left is painted here.
            if frame.floor_picture()
                && shell.backdrop_key() != ls.window_key
                && let (Some(pc), Some(h), Some(backdrop)) =
                    (pc, ls.window_pic, shell.backdrop_key())
            {
                let t0 = rt::ticks();
                let begun = ahead.as_ref().is_some_and(|p| p.backdrop() == backdrop);
                if !begun {
                    *ahead = Some(rp_app::aurora::Painter::new(backdrop));
                    (ls.ahead_us, ls.ahead_passes, ls.ahead_ok) = (0, 0, true);
                }
                let mut ok = ls.ahead_ok;
                if let Some(p) = ahead.as_mut() {
                    ok &= backdrop_bands(
                        gfx,
                        pc,
                        h,
                        ls.window_lit.is_some(),
                        p,
                        rp_app::aurora::BANDS,
                    );
                }
                *ahead = None;
                ok &= gfx.floor_picture(pc, Some(h)).is_ok();
                ls.window_key = shell.backdrop_key();
                let _ = rp_logln!(
                    RunLog,
                    "backdrop: {}, tint {:08X}, lightness {}, {} look, painted in {} us in this frame ({} us ahead of it in {} passes){}{}",
                    rp_app::aurora::Style::NAMES[backdrop.style as usize],
                    backdrop.tint,
                    backdrop.lightness,
                    if backdrop.light { "light" } else { "dark" },
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    ls.ahead_us,
                    ls.ahead_passes,
                    if ok { "" } else { " (a write was refused)" },
                    if ls.window_lit.is_some() {
                        ", with its copy lit for the glass"
                    } else {
                        ", no room for its copy lit for the glass (app glass has no streaks)"
                    }
                );
            }
            // Today left: its picture kept by the next draw (one
            // engine copy). Back to it: the frame starts from that
            // picture, drawing only where Today's list differs from
            // the one kept, or whole if it can't (the ruling of
            // 2026-11-12 on R191).
            if shell.take_left_today()
                && let Some(pc) = pc
            {
                let _ = gfx.keep_screen(pc);
                if let Some(l) = ls.recording.live.as_mut() {
                    (l.keep, l.kept) = (true, true);
                }
                let _ = rp_logln!(
                    RunLog,
                    "today: left at {now_ms} ms, its picture kept by the next draw"
                );
            }
            if shell.take_from_kept() {
                // While recording, only from a screen kept within
                // the recording (the replay has none from before).
                let kept_ok = ls.recording.live.as_ref().is_none_or(|l| l.kept);
                // Not under the Classic desktop (R687): its card's glass
                // and icons come from the 3D compose, which the kept 2D
                // copy lacks, so a seeded return showed the wallpaper
                // alone until something else redrew.
                let ok = kept_ok
                    && !shell.has_desk()
                    && pc.is_some_and(|pc| gfx.seed_next_frame(pc).is_ok());
                if let Some(l) = ls.recording.live.as_mut() {
                    l.seed = ok;
                }
                if !ok {
                    frame.damage(rp_draw::Rect::new(0, 0, W as u16, H as u16));
                }
                ls.back_from_kept = Some((ok, frame.dirty().len()));
            }
            // Commands past the frame's room are dropped: never
            // quietly (the tests walk every screen with the device's
            // pictures; this names one they missed).
            // Each time a run of full frames begins (R1011: once a run
            // hid which screen and whose commands filled it), with the
            // program's share; the frame after is drawn whole by the shell.
            if frame.overflowed() && !ls.overflow_logged {
                let (from, to) = shell.program_span();
                let _ = rp_logln!(
                    RunLog,
                    "frame {}: full ({} commands), the rest dropped on {:?} \"{}\": the shell's first {}, the program's {} from there",
                    ls.frames + 1,
                    rp_draw::MAX_CMDS,
                    shell.screen(),
                    shell.title(),
                    from,
                    to.saturating_sub(from)
                );
            }
            ls.overflow_logged = frame.overflowed();
        } else {
            frame.clear();
        }
        if shell.screen() == rp_shell::Screen::Today && !sky_only {}
        // R442 L4: the first frame of a new look fades in.
        if draw
            && let Some(was) = ls.drawn_light.replace(shell.light())
            && was != shell.light()
            && look_fade(
                gfx,
                !was,
                commit.is_some(),
                pen_down || pen::line_down(),
                now_ms,
            )
        {
            // The replay fades the screen it shows over the next
            // frame as the display's mixer does (R557).
            rec_event(
                &mut *ls.recording,
                card,
                now_ms,
                rp_capture::event::FADE,
                &[u8::from(!was)],
            );
        }
        // R860: Today's first frame comes under the startup screen's floor.
        if draw && ls.splash && ls.frames == 0 && !splash::before_today(gfx) {
            ls.splash = false;
            shell.start_bare(false);
        }
        // R1197: a flick up from the bar: Today fades in over the stack's
        // last picture, on the display's own mixer (a register a refresh).
        if draw && shell.take_flicked().is_some() {
            let faded = gfx.fade_begin().is_ok();
            let _ = rp_logln!(
                RunLog,
                "switcher: Today {} at {now_ms} ms, drawn first",
                if faded { "fading in" } else { "at once" }
            );
            if faded {
                rec_event(
                    &mut *ls.recording,
                    card,
                    now_ms,
                    rp_capture::event::FADE,
                    &[u8::from(shell.light())],
                );
            }
        }
        // A moving list's area changed in this frame, while a
        // recording runs: the 3D compose cuts it from the frame's
        // damage as it draws, and the recording must keep it, or
        // the replay never composes the list and keeps its old
        // pixels there (audit C112, 2026-12-06).
        let list_damage = if ls.recording.live.is_some() {
            list_damaged(frame)
        } else {
            None
        };
        gfx.set_opening(shell.opening_app());
        // R524: moving lists slid by the display, by the switch
        // (Settings' motion page) or the build's for an unattended run.
        gfx.set_slide_lists(SLIDE_ALWAYS || shell.system().slide_lists);
        if REPLAY_REALTIME && commit.is_none() {
            trace_push(ls, 9);
        }
        let parts0 = gfx.compose_stats().map_or([0; SPENT], |t| t.spent);
        let ready = rt::ticks();
        let drew = ls.z_compositor.run(|| match (*commit, pc) {
            (Some((layer, aside, _)), Some(pc)) => {
                let r = gfx.frame_commit(pc, frame, layer, aside, &mut ls.gclock);
                let cm = gfx.commits();
                // A commit the service has no room for yet (Busy)
                // is tried again next pass: counted, not a line
                // each (an opening's ~230 of them, with their
                // hand-off lines, filled the 64 KiB run log and
                // dropped its last lines: emu-today, 2026-12-06).
                if matches!(r, Err(rp_graphics::Error::Busy)) {
                    ls.commits_busy += 1;
                } else if r.is_ok() && ls.revealing && ls.reveal_started {
                    // (a Reveal's steps after its first: ~30 at 60 fps,
                    // said by its "Reveal done" line; one each filled
                    // os-0037-paging-9's 64 KiB log and cut its last line)
                } else {
                    let _ = rp_logln!(
                        RunLog,
                        "hand-off: {now_ms} ms, {} (the last commit on line {:?}, {} late so far)",
                        match (layer.map(|l| l.src), aside) {
                            (_, true) => "the app being composed aside for Reveal",
                            (Some(Source::Picture(_)), _) =>
                                "screen 0's chrome + a page on the layer",
                            _ => "the layer off, the page drawn on screen 0",
                        },
                        cm.last_line,
                        cm.late
                    );
                    if let Err(e) = r {
                        let _ = rp_logln!(RunLog, "plane path: a commit refused ({e:?})");
                    }
                }
                r
            }
            _ => {
                // K9: the service's share of a moving frame (its rows drawn
                // into the ring, the 2D frame, the render's start)
                let t = rt::ticks();
                let r = gfx.frame_moving(frame, &mut ls.gclock);
                let at = frame.moving();
                ls.list_moved = at != ls.list_at.0;
                ls.list_at = (at, now_ms);
                ls.rows_cold = at.is_some();
                let us = rt::ticks().wrapping_sub(t) / 13 * 4;
                ls.compose_cpu = (
                    ls.compose_cpu.0 + 1,
                    ls.compose_cpu.1.saturating_add(us),
                    ls.compose_cpu.2.max(us),
                );
                r
            }
        });
        let served = rt::ticks();
        // R524: a line as each slide is handed back (a drag's end).
        let sl = gfx.slide_stats();
        let took = gfx.slide_took();
        let d2 = gfx.slide_two_d();
        // (and each new reason a slide was refused, once)
        let why = sl.why.map(|w| w as u8);
        if why != ls.slide_why {
            ls.slide_why = why;
            let _ = rp_logln!(
                RunLog,
                "slid list refused: {why:?} at {now_ms} ms, {} slides so far",
                sl.begun
            );
        }
        if sl.ended != ls.slides_seen {
            ls.slides_seen = sl.ended;
            let _ = rp_logln!(
                RunLog,
                "slid list: {} frames in {} slides, {} rows, {} px behind; last refused {:?}; took us: plan {}, rows {} (keys {}, drawn {}, written {}), commit {} (behind {}, 2D queued {}, last poll {}); 2D (rects, blits, copied, blended, text, converted, waits): {:?}",
                sl.frames,
                sl.begun,
                sl.rows,
                sl.painted,
                sl.why.map(|w| w as u8),
                took[0],
                took[1],
                took[6],
                took[7],
                took[8],
                took[2],
                took[3],
                took[4],
                took[5],
                super::Seq(&d2),
            );
        }
        // The 3D-composed lists (R414): a line when a list stops
        // going by the 3D core or its reason changes, at its first
        // composed frame, and every 256 frames of either kind
        // (emu-apps requires one; `logpace::Compose`).
        // K9: each render's time once (a new start means the last one
        // finished), summed for the next line: the list's renders measured
        // on the X51v at no cost a frame
        let sts = gfx.starts();
        if let (Some(at), Some(us)) = (sts.last_start_us, sts.last_render_us)
            && at != ls.compose_renders.0
        {
            let r = &mut ls.compose_renders;
            *r = (
                at,
                r.1 + 1,
                r.2.saturating_add(us),
                r.3.max(us),
                r.4 + u32::from(us > 16_700),
            );
        }
        if let Some(st) = gfx.compose_stats()
            && ls
                .compose_seen
                .line(st.skipped, st.frames, st.why.map(|w| w as u8))
        {
            let t = super::Seq(&st.tiles);
            let _ = rp_log!(
                RunLog,
                "3d list: {} frames, {} rows drawn, tiles (content, banded, opaque, bare) {t:?}; {} by 2D (last {:?})",
                st.frames,
                st.rows,
                st.skipped,
                st.why.map(|w| w as u8),
            );
            // the renders and the service's share, on a line that had
            // renders only (the 64 KiB run log: os-0037-paging-26 filled
            // before its last drag)
            let r = ls.compose_renders;
            if r.1 > 0 {
                let _ = rp_log!(
                    RunLog,
                    "; renders {}, mean {} us, worst {} us, {} past a refresh; the service's share of {} moving frames mean {} us, worst {} us; {} rows drawn ahead; copies {} waited {} times, the last window lines {}-{}; behind the scan {}, with 2D {} ({} px; the last {:?})",
                    r.1,
                    r.2 / r.1,
                    r.3,
                    r.4,
                    ls.compose_cpu.0,
                    ls.compose_cpu.1 / ls.compose_cpu.0.max(1),
                    ls.compose_cpu.2,
                    ls.rows_ahead,
                    sts.screen1.wrapping_sub(ls.copy_seen.0),
                    sts.copy_waits.wrapping_sub(ls.copy_seen.1),
                    sts.copy_window.0,
                    sts.copy_window.1,
                    sts.behind.wrapping_sub(ls.copy_seen.2),
                    sts.with_2d.0.wrapping_sub(ls.copy_seen.3),
                    sts.with_2d.1.wrapping_sub(ls.copy_seen.4),
                    super::Seq(&sts.with_2d_last),
                );
                ls.copy_seen = (
                    sts.screen1,
                    sts.copy_waits,
                    sts.behind,
                    sts.with_2d.0,
                    sts.with_2d.1,
                );
                ls.rows_ahead = 0;
            }
            let _ = writeln!(RunLog);
            // K9: the last list renders' cost beside their tiles by kind
            // (us:content/banded/opaque/bare), for the fit
            if REPLAY_REALTIME && sts.costs_n != ls.costs_said {
                ls.costs_said = sts.costs_n;
                let n = (sts.costs_n as usize).min(32);
                let _ = rp_log!(RunLog, "3d costs:");
                for j in 0..n {
                    let (us, t) = sts.costs[(sts.costs_n as usize + 32 - n + j) % 32];
                    let _ = rp_log!(RunLog, " {us}:{}/{}/{}/{}", t[0], t[1], t[2], t[3]);
                }
                let _ = writeln!(RunLog);
            }
            ls.compose_cpu = (0, 0, 0);
            let at = ls.compose_renders.0;
            ls.compose_renders = (at, 0, 0, 0, 0);
        }
        // A moving list refused for room (R559, the run os-0009;
        // Contacts' list went by the 2D path 183 times, ~15 fps,
        // the last reason room: the compose gives its 3 MiB back
        // each time a list rests, and the pages' rebuild took it
        // meanwhile). Rule 0: Windows Mobile had no compositor to
        // feed; Android and iOS trim what isn't on screen when the
        // app in front needs memory (onTrimMemory, purgeable
        // caches). Ours, as the radar's (ADR-0027: the client gives
        // back, the service never evicts): Today's pages lend their
        // pictures while an app is open, Hourly (2.3 MB, seldom the
        // page returned to) first, then Now and 10 Day, and are
        // made again once Today is back and still.
        if matches!(
            shell.screen(),
            rp_shell::Screen::Today | rp_shell::Screen::Weather
        ) {
            ls.list_rounds = 0;
        } else if shell.screen() == rp_shell::Screen::Program {
            list_room(gfx, pc, pages, ls, now_ms);
        }
        // A frame refused draws nothing, yet the shell keeps its list
        // as drawn (the base the next frame's changes, a return to
        // Today's among them, are found against): the next frame is
        // drawn whole instead.
        // K9 (emu-today-motion's Reveal probe, os-0037's 20 fps glide): a
        // commit Busy (the engine still on the last; tried again next
        // pass, ~230 an opening) drew nothing either, but only its own
        // changes are owed: marking the whole screen made each Reveal step
        // after the second a 307,200-pixel frame (~13 ms of engine, three
        // refreshes a step).
        // K9 (os-0037-paging-9 on the X51v: two Reveals of 2 commits,
        // their first frame 512 ms, the backdrop and the page made in it
        // after an app had borrowed Today's pictures): the Reveal's clock
        // starts when its first frame is drawn (the shell's own rule,
        // `restart_entrance`), so it glides from the card whatever making
        // the app's first frame took.
        if ls.revealing && !ls.reveal_started && commit.is_some() && drew.is_ok() {
            ls.reveal_started = true;
            let ms = super::player::music_ms();
            if ms.wrapping_sub(now_ms as u32) > 25 {
                shell.restart_entrance(ms);
            }
        }
        if matches!(drew, Err(rp_graphics::Error::Busy)) {
            for &r in frame.dirty() {
                shell.redraw(r);
            }
        } else if drew.is_err() {
            shell.redraw_all();
        }
        // The screen recorder (R554): the frame drawn, recorded;
        // the screen drawn whole again while the recording lacks it.
        rec_owed(&mut *ls.recording, shell);
        if drew.is_ok() && draw {
            if let Some(a) = list_damage {
                frame.damage(a);
            }
            rec_frame(
                &mut *ls.recording,
                card,
                shell,
                frame,
                pics,
                ls.window_key,
                now_ms,
            );
        }
        let t1 = rt::ticks();
        let us = t1.wrapping_sub(t0) / 13 * 4;
        if let Some((ok, areas)) = ls.back_from_kept.take() {
            let s = gfx.two_d().last;
            let _ = rp_logln!(
                RunLog,
                "today: back at {now_ms} ms, CPU {us} us, {} ({areas} areas marked; {} blits, {} px converted)",
                if ok && s.seeded {
                    "started from the picture kept as it was left"
                } else if ok {
                    "the kept picture turned unusable: drawn whole"
                } else {
                    "no kept picture to start from: drawn whole"
                },
                s.blits,
                s.px_convert
            );
        }
        if core::mem::take(&mut ls.compare_frame) {
            let _ = rp_logln!(
                RunLog,
                "compare: the whole screen redrawn over it: CPU {us} us"
            );
        }
        // (R877) an opening in depth's refreshes since the last frame: its
        // fade and dimming stepped on screen at each, so its frames' period
        // is the screen's changes', not the redraws' alone (today-0179:
        // every opening graded 28-45 fps by its redraws, a refresh in two,
        // while the planes moved at every refresh)
        let steps = gfx.two_d().depth_steps(&mut ls.depth_seen);
        // An app's window opening (R395): one line when it lands,
        // the device's times for `cargo xtask motion-cost`'s prices.
        {
            let wait = gfx.two_d().last.wait_us;
            // (a page grown inside an app too, from its first capture: Games'
            // were logged as one frame in 0 ms, so how smooth was unseen)
            let (mut layered, mut landed) = (false, false);
            for c in frame.cmds() {
                if let rp_draw::Cmd::Layers { op } = c {
                    layered = true;
                    landed |= matches!(op, rp_draw::LayerOp::Land);
                }
            }
            if shell.opening_app() || layered {
                ls.closing |= shell.closing_app();
                let o = ls.app_open.get_or_insert((now_ms, 0, 0));
                // (R877: and the refreshes its fade stepped between)
                o.1 += steps;
                o.2 = o.2.max(wait);
                trace_mark(ls, 10);
                ls.glide.frame(THREADS.with(|w| *w));
            }
            if !shell.opening_app()
                && (landed || !layered)
                && let Some((t0, n, wait)) = ls.app_open.take()
            {
                let _ = rp_logln!(
                    RunLog,
                    "{}: {now_ms} ms, the app's window {}: {n} frames (the capture's among them) in {} ms, the worst wait for the engine {wait} us; in depth on the planes: {}; onto the shown screen mid-way, since start: {}",
                    if core::mem::take(&mut ls.closing) {
                        "close"
                    } else {
                        "open"
                    },
                    if landed {
                        "landed"
                    } else {
                        "ended early, drawn whole"
                    },
                    now_ms - t0,
                    if core::mem::take(&mut ls.open_planes) {
                        "yes"
                    } else {
                        "no"
                    },
                    gfx.starts().shown_mid_depth
                );
                // (R777) graded as an opening: its frames' mean
                // period (they aren't timed one by one here)
                if n > 1 {
                    let mean = (now_ms - t0) * 1000 / u64::from(n);
                    let fps10 = if mean > 0 { 10_000_000 / mean } else { 0 };
                    let _ = rp_logln!(
                        RunLog,
                        "movement at {t0} ms (opening): {n} frames in {} ms, period median {mean} us (~{}.{} fps; the frames' mean), worst wait for the engine {wait} us; in depth, its fade's refreshes counted (R877)",
                        now_ms - t0,
                        fps10 / 10,
                        fps10 % 10
                    );
                }
                if let Some((all, wait)) = ls.glide.over() {
                    glide_line(t0, &all, &wait);
                }
            }
        }
        if us > ls.draw_us_worst {
            ls.draw_worst_at = (
                now_ms,
                shell.screen(),
                shell.weather_page().0,
                shell.animating(),
            );
        }
        ls.draw_us_worst = ls.draw_us_worst.max(us);
        if ls.revealing {
            ls.reveal_cpu = (
                ls.reveal_cpu.0.saturating_add(us),
                ls.reveal_cpu.1 + 1,
                ls.reveal_cpu.2.max(us),
            );
        }
        ls.queueing.add(us);
        ls.last_frame_us = us;
        let s = gfx.two_d().last;
        // (a pass whose frame went by a commit or the 3D path leaves the
        // 2D renderer's last frame as it was: counted once, not again
        // each pass; os-0037's "389,000 px copied" a frame summed the
        // landing's whole-screen frame over many passes)
        let fresh = s.engine_us
            ^ s.px_copy.rotate_left(7)
            ^ s.queue_us.rotate_left(13)
            ^ s.px_convert.rotate_left(19);
        if ls.revealing && fresh != ls.reveal_eng[7] {
            ls.reveal_eng[7] = fresh;
            for (k, v) in [
                s.engine_us,
                s.wait_us,
                s.rects,
                s.px_copy,
                s.px_blend,
                s.px_convert,
                1,
            ]
            .into_iter()
            .enumerate()
            {
                ls.reveal_eng[k] = ls.reveal_eng[k].saturating_add(v);
            }
        }
        // The movement this frame belongs to (or starts). A step of the
        // living sky alone joins none (R777: an ambient pace of its own,
        // said on its own sky: line; stepping under 250 ms apart it chained
        // 10 s of Today into the Weather opening that followed and graded
        // both at 18.5 fps). Nor does a step of the lyrics' slow roll with
        // nothing else moving (R1064), whose evenness its own line gives:
        // joined, a drag beside it would read as smoother than it was. (A
        // finger's own frames in the middle of one are still the finger's.)
        let paced = shell.paced();
        let letters = gfx.two_d().last.glyphs;
        let rolled = ls
            .roll
            .drawn(now_ms as u32, shell.app_seen(), paced, us, letters);
        let apart = sky_only || rolled;
        // (the finger's own frames are graded apart: a page that draws by
        // itself joins every drag on it into its own stretch)
        let driven = ls.list_moved || (pen_down && ls.burst_moves != ls.drag_moves);
        let mut drag_period = None;
        ls.burst = match ls.burst {
            b if apart => b,
            Some((first, last)) if now_ms - last <= BURST_GAP_MS => {
                let asked = ls.want_ticks.unwrap_or(t0);
                let finger = pen_down || ls.burst_pen;
                match rp_today::logpace::period_us(finger, ls.burst_ticks, asked, t0) {
                    Some(us) => {
                        let us = us / steps;
                        drag_period = Some(us);
                        ls.burst_period.add(us);
                        if REPLAY_REALTIME && us > 50_000 {
                            let k = usize::from(ls.late_n);
                            if let Some(l) = ls.late.get_mut(k) {
                                let (spent, part) = ls.mark_worst;
                                *l = (now_ms as u32, us, spent, part);
                                ls.late_n += 1;
                            }
                        }
                    }
                    None => ls.burst_idle += 1,
                }
                Some((first, now_ms))
            }
            _ => {
                ls.burst_kind = 0;
                ls.own.begin();
                ls.burst_down = 0;
                ls.late_n = 0;
                // (the moves and holds since the last movement
                // ended are this one's start)
                ls.burst_moves = u32::from(pen_down);
                ls.burst_held = [0; 4];
                ls.burst_jobs = [0; 9];
                *burst_cpu = Latency::new();
                *ls.burst_engine = Latency::new();
                *ls.burst_period = Latency::new();
                ls.burst_idle = 0;
                ls.burst_cost = cost::now();
                (ls.burst_bg_px, ls.burst_rows, ls.burst_reused) = (0, 0, 0);
                ls.burst_parts = [0; 7];
                // (after this first frame's own rows)
                ls.burst_spent = gfx.compose_stats().map_or([0; SPENT], |t| t.spent);
                ls.burst_list = gfx.compose_stats().map_or([0; 2], |t| [t.rows, t.frames]);
                Some((now_ms, now_ms))
            }
        };
        ls.want_ticks = None;
        ls.mark_worst = (0, 0);
        if !apart && driven {
            ls.drag.frame(now_ms as u32, drag_period, us);
        }
        ls.drag_moves = ls.burst_moves;
        if sky_only && !pen_down {
            // The screen moved here too: what else changes beside the sky is
            // timed from the last frame shown, not from its own last one
            // (today-0273: the clock's place changing in every third frame
            // of a sky at 30 read as a movement at 10 fps).
            ls.burst_ticks = t0;
        }
        if !apart {
            ls.burst_ticks = t0;
            ls.burst_pen = pen_down;
            burst_cpu.add(us);
            // (a list still going after a flick is the finger's too: counted
            // apart, Music's drags had read as repaints, today-0099)
            ls.burst_down += u32::from(pen_down || ls.list_moved);
            ls.burst_kind |= if pen_down { BURST_FINGER } else { 0 }
                | if shell.opening_app() || shell.closing_app() {
                    BURST_OPENING
                } else {
                    0
                }
                | if shell.animating() || paced.glides {
                    BURST_ANIM
                } else {
                    0
                }
                | if shell.sky_live() || shell.notice().is_some() {
                    BURST_LIVE
                } else {
                    0
                };
            ls.own.frame(shell.page_moves());
            ls.burst_bg_px += u64::from(s.background_px);
            ls.burst_rows += s.rows_written;
            ls.burst_reused += s.rows_reused;
            let ends = [t0, built, ready, served, t1];
            for (p, e) in ls.burst_parts.iter_mut().zip(ends.windows(2)) {
                *p = p.wrapping_add(e[1].wrapping_sub(e[0]) / 13 * 4);
            }
            ls.burst_parts[4] += 1;
            // (R1183: the 2D engine's own share, as it counted it)
            ls.burst_parts[5] = ls.burst_parts[5].wrapping_add(s.queue_us);
            ls.burst_parts[6] = ls.burst_parts[6].wrapping_add(s.blits);
        }
        let moving = shell.animating() || burst_cpu.summary().0 > 1;
        if us > SLOW_FRAME_US
            && ls.frames > 0
            && (REPLAY_REALTIME && us > 33_000
                || (!REPLAY || LOOK_CHECK) && (!moving || LOOK_CHECK))
            && {
                let uploads = s.atlases + s.glyphs + s.images;
                // (moving or not: the living sky is no movement, and kit 18
                // wrote 5,506 of these, 3.7 MB, in three minutes of drizzle)
                let alike = uploads == 0
                    && ls.slow_last.is_some_and(|(scr, w, t)| {
                        scr == shell.screen() && s.words.abs_diff(w) < 64 && us.abs_diff(t) * 10 < t
                    });
                if alike {
                    ls.slow_alike += 1;
                    ls.slow_alike_worst = ls.slow_alike_worst.max(us);
                } else {
                    ls.slow_last = Some((shell.screen(), s.words, us));
                }
                !alike
            }
        {
            let _ = rp_logln!(
                RunLog,
                "slow frame {} at {} ms{}: {us} us (list {} us, backdrop+fade {} us, service {} us, after {} us; queueing {} us, wait {} us, background {} ({} px), rows written {} reused {}, {} rects, {} px dithered, {} command words, {} drawn; {} atlases begun ({} evicted), {} glyphs, {} pictures uploaded; engine px {} copied, {} blended, {} text, {} converted, {} blits; {} engine waits, {} copied forward, {} cached, {} hidden under a panel)",
                ls.frames + 1,
                now_ms,
                if moving { " (moving)" } else { "" },
                built.wrapping_sub(t0) / 13 * 4,
                ready.wrapping_sub(built) / 13 * 4,
                served.wrapping_sub(ready) / 13 * 4,
                t1.wrapping_sub(served) / 13 * 4,
                s.queue_us,
                s.wait_us,
                s.background,
                s.background_px,
                s.rows_written,
                s.rows_reused,
                s.rects,
                s.px_dither,
                s.words,
                frame.cmds().count(),
                s.atlases,
                s.atlases_evicted,
                s.glyphs,
                s.images,
                s.px_copy,
                s.px_blend,
                s.px_text,
                s.px_convert,
                s.blits,
                s.waits,
                s.forward,
                s.cache_hits,
                s.hidden
            );
            // Where the service's time went (R817: 150-205 ms of a pressed
            // icon's frame had no name, today-0135).
            let parts = gfx.compose_stats().map_or([0; SPENT], |t| t.spent);
            let _ = rp_log!(
                RunLog,
                "slow frame {}'s service, us (keys, rows drawn, classes, into the ring, backdrop, the whole compose, objects placed, the 2D engine, the scene's lists):",
                ls.frames + 1
            );
            for (a, b) in parts0.iter().zip(parts) {
                let _ = rp_log!(RunLog, " {}", b.wrapping_sub(*a) / 13 * 4);
            }
            let _ = rp_logln!(
                RunLog,
                "; the core set up {} times so far, the list {}",
                gfx.core_set_ups(),
                super::Moving(frame.moving())
            );
        }
        // Pictures drawn as nothing, by either renderer (R181).
        let cpu_new = cpu.missed.n.wrapping_sub(ls.cpu_missed_seen);
        ls.cpu_missed_seen = cpu.missed.n;
        for (n, last, by) in [
            (s.pics_missed.n, s.pics_missed.last, "the 2D engine"),
            (cpu_new, cpu.missed.last, "the CPU"),
        ] {
            ls.pics_missed = ls.pics_missed.saturating_add(n);
            if n > 0 && last != ls.missed_said && ls.missed_lines < 24 {
                ls.missed_said = last;
                ls.missed_lines += 1;
                if let Some((pic, why)) = last {
                    let _ = rp_logln!(
                        RunLog,
                        "pictures not drawn by {by}: {n} in frame {} at {now_ms} ms, the last picture {:#x} ({} x {}): {why:?}; {} so far",
                        ls.frames + 1,
                        pic.key(),
                        pic.w,
                        pic.h,
                        ls.pics_missed
                    );
                }
            }
        }
        ls.queue_worst = ls.queue_worst.max(s.queue_us);
        ls.wait_worst = ls.wait_worst.max(s.wait_us);
        ls.rebuilds += u32::from(s.background);
        ls.frames += 1;
        if ls.frames == 1 {
            let _ = rp_logln!(RunLog, "{} first frame {us} us", rp_today::MARKER);
            let _ = rp_logln!(
                RunLog,
                "start: the Today screen shown at {} ms after the image began",
                rt::ticks().wrapping_sub(ls.t_image) / TICKS_MS
            );
            // The emulator check waits for this on the serial port.
            let (stalls, fifo_full) = (gfx.two_d().stalls, gfx.two_d().fifo_full);
            let _ = writeln!(
                PxaUart::new(rt::emergency_uart()),
                "{} (engine stalls {stalls}, FIFO full {fifo_full})",
                rp_today::MARKER,
            );
        }
        // (a refused frame answers nothing: the one asked again does)
        if !matches!(drew, Err(rp_graphics::Error::Busy))
            && let Some(at) = pending.take()
        {
            // Answered by this frame: counted when it shows.
            *showing = Some(showing.unwrap_or(at).min(at));
        }
    }
}

/// A movement over (no frame for a while): its one summary line.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
/// K9's trace: `k` (the engine's job, or 9 for a frame handed in) at now.
fn trace_push(ls: &mut Loop<'static>, k: u8) {
    let i = ls.jobs_seen_n as usize % ls.jobs_seen.len();
    ls.jobs_seen[i] = (rt::ticks() / 13 * 4, k);
    ls.jobs_seen_n = ls.jobs_seen_n.wrapping_add(1);
}

/// K9: the job and pass trace's entries kept (oldest first) on one
/// "trace:" line, ms from the first (see [`burst_log`] for the kinds).
pub(super) fn trace_print(ls: &Loop<'static>) {
    let len = ls.jobs_seen.len();
    let n = (ls.jobs_seen_n as usize).min(len);
    let start = ls.jobs_seen_n as usize + len - n;
    let t0 = ls.jobs_seen[start % len].0;
    let _ = rp_log!(RunLog, "trace:");
    for j in 0..n {
        let (t, k) = ls.jobs_seen[(start + j) % len];
        let ms10 = t.wrapping_sub(t0) / 100;
        let _ = rp_log!(RunLog, " {k}@{}.{}", ms10 / 10, ms10 % 10);
    }
    let _ = writeln!(RunLog);
}

/// Ticks the film's thread (0) and the sound's (1) have worked, wrapping:
/// each adds its own, from start to end of a turn: the film's has in it what
/// the sound's, more urgent, took meanwhile.
static THREADS: rt::Global<[u32; 2]> = rt::Global::new([0; 2]);

/// Thread `k` worked `ticks`.
pub(super) fn worked(k: usize, ticks: u32) {
    THREADS.with(|w| w[k] = w[k].wrapping_add(ticks));
}

/// An opening's or closing's time by the loop's parts, and its longest wait
/// for a frame by the same.
#[inline(never)]
#[optimize(size)]
fn glide_line(t0: u64, all: &rp_today::logpace::Spent, wait: &rp_today::logpace::Spent) {
    use rp_today::logpace::ticks_us;
    let _ = rp_log!(RunLog, "glide at {t0} ms:");
    for (s, what) in [
        (all, " in all, us by the loop's part (0 asleep)"),
        (wait, "; its longest wait for a frame"),
    ] {
        let _ = rp_log!(RunLog, "{what} {} =", ticks_us(s.all));
        for (k, t) in s.longest::<5>() {
            if t > 0 {
                let _ = rp_log!(RunLog, " {k}: {}", ticks_us(t));
            }
        }
        let _ = rp_log!(
            RunLog,
            ", the film's thread {} and the sound's {} inside them",
            ticks_us(s.threads[0]),
            ticks_us(s.threads[1])
        );
    }
    let _ = rp_logln!(RunLog, "");
}

/// Where the loop's time went since the last battery reading (R659), by the
/// same parts as an opening's line: kit 22.1 was awake 8 to 10% of a still
/// screen's time, at 624 and at 208 MHz alike, and nothing said on what.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn rest_line(ls: &Loop<'static>) {
    use rp_today::logpace::{Spent, ticks_us};
    static LAST: rt::Global<Spent> = rt::Global::new(Spent {
        all: 0,
        parts: [0; 32],
        threads: [0; 2],
    });
    let s = LAST.with(|l| ls.glide.since(l));
    let _ = rp_log!(
        RunLog,
        "power: the loop by its parts, us (0 asleep) of {}:",
        ticks_us(s.all)
    );
    for (k, t) in s.longest::<9>() {
        if t > 0 {
            let _ = rp_log!(RunLog, " {k}: {}", ticks_us(t));
        }
    }
    let _ = rp_logln!(
        RunLog,
        ", the film's thread {} and the sound's {} inside them",
        ticks_us(s.threads[0]),
        ticks_us(s.threads[1])
    );
}

/// K9: checkpoint `id` of the loop's pass (0 its start): a stretch of over
/// 3 ms since the last checkpoint goes into the trace as 10 + `id`, timed
/// at its start (the next entry is its end), so a long stall names the
/// part of the pass it was in. 20 to 31 part the services between 1 and 2:
/// 20 keys, 21 Bluetooth's input and the battery, 22 Wi-Fi, 23 the decoders
/// and TLS, 24 the music, 25 the radios to the chime, 26 the organizer and
/// the card's asks, 27 the system's changes, 28 the pack, 29 the still
/// screen's work, 30 the relay, 31 the link and the covers; 9 the film's
/// part, 10 an opening's frame. The trace in replay builds only; every
/// build adds them up for an opening's line ([`rp_today::logpace::Glide`]).
pub(super) fn trace_mark(ls: &mut Loop<'static>, id: u8) {
    let t = rt::ticks();
    ls.glide.spent(id, t.wrapping_sub(ls.mark_ticks));
    ls.mark_ticks = t;
    if id == 0 {
        ls.glide.pass_threads(THREADS.with(|w| *w));
    }
    if !REPLAY_REALTIME {
        return;
    }
    let now = t / 13 * 4;
    let spent = now.wrapping_sub(ls.mark_t);
    if id != 0 && spent > ls.mark_worst.0 {
        ls.mark_worst = (spent, id);
    }
    if id != 0 && spent > 3_000 {
        let i = ls.jobs_seen_n as usize % ls.jobs_seen.len();
        ls.jobs_seen[i] = (ls.mark_t, 10 + id);
        ls.jobs_seen_n = ls.jobs_seen_n.wrapping_add(1);
    }
    ls.mark_t = now;
}

/// The lyrics' roll so far (R1064; `cargo xtask motion` grades it): none
/// said when there was none.
pub(super) fn roll_lines(r: &rp_today::roll::Roll) {
    if r.any() {
        let _ = rp_logln!(RunLog, "{r}");
    }
}

/// A list's window drawn into an empty ring, said once as the filling ends
/// (R1111: what a list costs to bring back after a film took its room; the
/// kit 20 log had every other picture's price and not this one). `fill` is
/// what the still passes since the last end drew: the rows, when they began,
/// and [`rp_graphics::compose::Stats::spent`]'s first five parts in ticks.
/// A few rows that changed say nothing.
#[inline(never)]
fn filling_line(
    fill: &mut (u32, u32, [u32; 5]),
    (a, b): (&rp_graphics::compose::Stats, &rp_graphics::compose::Stats),
    more: bool,
    now_ms: u32,
) {
    /// Under any list's window in either orientation, over any one row.
    const WINDOW: u32 = 256;
    let rows = b.rows.wrapping_sub(a.rows);
    if fill.0 == 0 {
        (fill.1, fill.2) = (now_ms, [0; 5]);
    }
    fill.0 += rows;
    for (f, (b, a)) in fill.2.iter_mut().zip(b.spent.iter().zip(&a.spent)) {
        *f = f.wrapping_add(b.wrapping_sub(*a));
    }
    if more {
        return;
    }
    if fill.0 >= WINDOW {
        let us = fill.2.map(|t| t / 13 * 4);
        let _ = rp_logln!(
            RunLog,
            "list ring: a window filled at rest: {} rows, {} us of CPU over {} ms (keys {}, drawing {}, classes {}, into the 2700G {}, backdrop {}), end {}",
            fill.0,
            us.iter().sum::<u32>(),
            now_ms.wrapping_sub(fill.1),
            us[0],
            us[1],
            us[2],
            us[3],
            us[4],
            b.warm_end,
        );
    }
    fill.0 = 0;
}

/// What the 2700G's pool was asked for, for the log (R1185, ADR-0011's
/// amendment of 2026-12-26: kit 20's history had to be worked out from nine
/// readings).
pub(super) static POOL_TAPE: rp_vram_map::tape::Tape = rp_vram_map::tape::Tape::new();

/// The pool's takes (`+address,bytes`), gives (`-`) and refusals (`!largest
/// piece,bytes asked`) since the last line, in hex: 16 a line, one a pass at
/// rest once a line is full, all that is left as the shell ends.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn pool_lines(room: (u32, u32), end: bool) {
    /// A line's events.
    const LINE: u32 = 16;
    if !end && POOL_TAPE.waiting() < LINE {
        return;
    }
    while let Some(line) = POOL_TAPE.line(LINE) {
        let _ = rp_logln!(RunLog, "pool: {line}");
        if !end {
            return;
        }
    }
    let (refused, low) = POOL_TAPE.worst();
    let _ = rp_logln!(
        RunLog,
        "pool: at the end {} bytes free, the largest piece {}; the smallest that has been {low}, {refused} refused",
        room.0,
        room.1
    );
}

pub(super) fn burst_log(
    ls: &mut Loop<'static>,
    gfx: &rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    now_ms: u64,
    showing: &mut Option<u32>,
    burst_cpu: &mut Latency,
) {
    // How the lyrics rolled, at 64 steps and each doubling.
    if ls.roll.due() {
        roll_lines(&ls.roll);
    }
    // A drag over inside a page's own drawing (one that ends with its
    // movement, the finger's, is that movement's line below).
    let whole = ls
        .burst
        .is_some_and(|(_, last)| now_ms - last > BURST_GAP_MS)
        && ls.burst_down * 2 > burst_cpu.summary().0;
    if let Some(d) = ls.drag.over(now_ms as u32, BURST_GAP_MS as u32)
        && (!REPLAY || REPLAY_REALTIME)
        && !whole
        && (d.missed() || REPLAY_REALTIME && d.periods >= 4)
    {
        let _ = rp_logln!(
            RunLog,
            "movement at {} ms (finger): {} frames in {} ms, period median {} us of {}, worst {} us; {} frames under 30 fps; CPU mean {} us; the page drawing by itself too",
            d.first,
            d.frames,
            d.ms,
            d.median,
            d.periods,
            d.worst,
            d.under_30,
            d.cpu
        );
    }
    if ls.burst.is_none() {
        pool_lines(gfx.pool_room(), false);
    }
    // A movement over (no frame for a while): its one summary line.
    if let Some((first, last)) = ls.burst
        && now_ms - last > BURST_GAP_MS
        && showing.is_none()
        && (!REPLAY || REPLAY_REALTIME)
    {
        ls.burst = None;
        let (n, cpu_med, cpu_worst) = burst_cpu.summary();
        let (periods, per_med, per_worst) = ls.burst_period.summary();
        // Only the movements worth reading: under their target
        // (interaction.md, Motion: 60 fps when the finger drives it,
        // 30 the floor for the rest; 2026-12-06) over five frames or
        // more. A line each filled the 64 KiB run log (138 lines, 31
        // KB, the run of 2026-10-31); the rest are counted, one line
        // at the end. `cargo xtask cardlog` grades every line
        // (R562).
        let (kind, target) = burst_kind_name(ls.burst_kind, ls.burst_down * 2 > n);
        // What a page moves by itself (R1111: it had counted as nothing
        // moving), or beside the sky or a notice.
        let page = match kind {
            "repaint" | "unattended" => ls.own.of(n),
            _ => None,
        };
        let (kind, target) = page.map_or((kind, target), |_| ("page", 33_333));
        let mut slow = periods >= 4 && per_med > target;
        if kind == "repaint" {
            ls.repaints += 1;
        } else if n > 1 && !slow {
            ls.movements_quiet += 1;
            // (three refreshes: the panel shows nothing between)
            if per_worst > rp_today::logpace::REFRESH_US * 5 / 2 {
                ls.dips.0 += 1;
                if per_worst > ls.dips.1 {
                    (ls.dips.1, ls.dips.2) = (per_worst, first as u32);
                }
            }
        }
        let (_, eng_med, eng_worst) = ls.burst_engine.summary();
        if page.is_some() {
            slow = ls.own.over(
                slow,
                rp_today::own::Numbers {
                    at: first as u32,
                    n,
                    period: [per_med, per_worst],
                    engine: [eng_med, eng_worst],
                },
            );
        }
        // the motion replay names every movement, met or not, whatever its
        // kind: a movement fixed shows its own line on the X51v, never only
        // an absence (Calendar's list drag, os-0037-paging-13 and -18)
        let named = REPLAY_REALTIME && periods >= 4 && kind != "repaint";
        // K9: a long "repaint" (no finger, opening or animation seen) in a
        // replay said too, with its trace: os-0037-paging-32 and -33's
        // Calendar strokes drew 30 list frames and no movement line
        let long_repaint = REPLAY_REALTIME && kind == "repaint" && n >= 8;
        if long_repaint {
            let _ = rp_logln!(
                RunLog,
                "movement at {first} ms (repaint): {n} frames in {} ms, {} under the pen, {} pen moves, period median {per_med} us of {periods}; CPU median {cpu_med} us",
                last - first,
                ls.burst_down,
                ls.burst_moves,
            );
        }
        if REPLAY_REALTIME && ls.late_n > 0 {
            let _ = rp_log!(
                RunLog,
                "movement at {first} ms: its late frames (at ms: us; the longest part of a pass before it, us):"
            );
            for (at, us, spent, part) in &ls.late[..usize::from(ls.late_n)] {
                let _ = rp_log!(RunLog, " {at}: {us}; part {part} {spent}");
            }
            let _ = writeln!(RunLog);
        }
        if n > 1 && (slow || named || long_repaint) {
            let c = cost::now();
            let per = |k: usize| u64::from(c[k].wrapping_sub(ls.burst_cost[k]) / 13 * 4 / n.max(1));
            movement_lines(&MovementLine {
                first: first as u64,
                ms: (last - first) as u64,
                kind,
                page: page.map_or([""; 2], |p| [" ", p]),
                frames: u64::from(n),
                cost: core::array::from_fn(per),
                moves: u64::from(ls.burst_moves),
                held: ls.burst_held,
                jobs: ls.burst_jobs,
                per_med: u64::from(per_med),
                per_worst: u64::from(per_worst),
                cpu: [u64::from(cpu_med), u64::from(cpu_worst)],
                engine: [u64::from(eng_med), u64::from(eng_worst)],
                bg_px: ls.burst_bg_px as u64,
                rows: ls.burst_rows as u64,
                reused: ls.burst_reused as u64,
                list: gfx.compose_stats().map_or([0; 2], |t| {
                    [
                        t.rows.wrapping_sub(ls.burst_list[0]),
                        t.frames.wrapping_sub(ls.burst_list[1]),
                    ]
                }),
                idle: ls.burst_idle as u64,
            });
            hand_in_line(first as u64, ls.burst_parts);
            // R813: where the list rows' CPU time went
            if REPLAY_REALTIME && let Some(t) = gfx.compose_stats() {
                let mut us = t.spent;
                for (u, b) in us.iter_mut().zip(ls.burst_spent) {
                    *u = u.wrapping_sub(b) / 13 * 4;
                }
                let _ = rp_logln!(
                    RunLog,
                    "movement at {first} ms: list rows: keys {} us, drawing {} us, classes {} us, into the 2700G {} us, backdrop {} us ({} rows), compose {} us (placed {} us); last moving frame's rows missing {:?} (n, of, from, first), warm-up end {}; frames beside a render {:?} (R824), looks by end {:?}",
                    us[0],
                    us[1],
                    us[2],
                    us[3],
                    us[4],
                    t.backs,
                    us[5],
                    us[6],
                    super::Seq(&t.cold),
                    t.warm_end,
                    super::Seq(&t.aheads),
                    super::Seq(&t.ahead_whys)
                );
            }
            if (kind == "finger" || long_repaint) && REPLAY_REALTIME {
                // K9: the drag's frames step by step (job@ms since the
                // first kept: 0 idle, 1 2D, 2 flip, 3 armed, 4 3D, 5 aside,
                // 6 copy, 7 commit, 8 compose, 9 a frame handed in; 11-18
                // a stretch over 3 ms of the pass, from the entry's time,
                // ending at checkpoint 1 the poll, 2 radar, 3 the pages,
                // 4 the planes, 5 the window, 6 the frame, 7 the log,
                // 8 the pages' pictures, between 4 and 5)
                trace_print(ls);
            }
        }
    }
}
