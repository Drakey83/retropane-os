//! The system's jobs in the shell's loop (R787a, out of `fn main`): the
//! organiser's store, the system's changes (wallpaper, Classic, packs),
//! and the way back to the loader.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_mbx_display::scanout::{GAMMA_ENTRIES, VIDEO_GAMMA, WM_GAMMA, full_gamma, scale_gamma};

/// The screen's two gamma tables: the graphics plane's and the video
/// plane's (a film, a page sliding in), each its own.
const TABLES: [usize; 2] = [
    rp_drv_mbx_display::reg::GFXGAM0,
    rp_drv_mbx_display::reg::VIDGAM0,
];

/// Both tables with nothing dimmed ([`full_gamma`]).
#[inline(never)]
pub(super) fn picture_tables<R: rp_hal_api::RegisterBus>(
    regs: &mut R,
) -> [[u32; GAMMA_ENTRIES]; 2] {
    let found = TABLES.map(|t| core::array::from_fn(|k| regs.read32(t + 4 * k)));
    [
        full_gamma(found[0], WM_GAMMA),
        full_gamma(found[1], VIDEO_GAMMA),
    ]
}

/// The picture at `picture` 256ths of `full` on both planes: 34 words, as
/// the panel's refresh takes them.
#[inline(never)]
pub(super) fn set_picture<R: rp_hal_api::RegisterBus>(
    regs: &mut R,
    full: &[[u32; GAMMA_ENTRIES]; 2],
    picture: u32,
) {
    for (t, full) in TABLES.into_iter().zip(full) {
        for (k, v) in scale_gamma(full, picture).into_iter().enumerate() {
            regs.write32(t + 4 * k, v);
        }
    }
}

/// The last ask a program made of the card's files (a hash of its name and
/// words) and how many times since it came again unsaid.
static ASKED: rt::Global<(u32, u32)> = rt::Global::new((0, 0));

/// Finding 37: the pictures brought in this run, so one brought again is
/// said, with why.
pub(super) static AGAIN: rt::Global<rp_today::again::Again> =
    rt::Global::new(rp_today::again::Again::new());

/// The organiser's store (docs/design/pim-store.md), while nothing moves:
/// its load a piece a pass (32 KiB), then each change's sectors one a
/// pass, written in place.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn organiser_pass(
    now_ms: u64,
    still: bool,
    rest: bool,
    org: &Option<rp_today::organiser::Files>,
    card: &mut Option<(crate::image::Card, u32)>,
    shell: &mut Shell,
    org_load: &mut (usize, u32),
    org_buf: &mut [u8],
    org_saved: &mut (u32, u32),
    org_stall_logged: &mut bool,
    org_card: &u32,
    rec_live: Option<&[u8]>,
) {
    let battery = shell.battery().map(|b| (b.level, b.docked));
    let awake = !shell.on_standby();
    let mut refused = false;
    // R1020: the radio directory's read moved on while nothing moves
    if still {
        let t = rt::ticks();
        crate::osdir::step(card.as_mut().map(|(c, s)| (c, *s)), now_ms);
        slow_piece("the directory", t);
    }
    // The organiser's store (docs/design/pim-store.md), while
    // nothing moves: its load a piece a pass (32 KiB), then each
    // change's sectors one a pass, written in place. A save isn't
    // logged (a line mid-run is a card write in the loop, C59): the
    // totals are in the run's last lines.
    // (on a battery running out a change waits for no still moment: ADR-0031)
    runout::owe(shell, still);
    let owed = runout::saving()
        && shell
            .pim()
            .is_some_and(|s| s.loaded() && s.dirty() && !s.stalled() && !s.doubtful());
    if (still || owed)
        && let (Some(files), Some((c, start))) = (org.as_ref(), card.as_mut())
        && let Some(s) = shell.pim()
    {
        if s.doubtful() {
            // an app that could change them failed (O5): the card's word
            // over what it left
            rp_hal_x51v::cardsink::settle_sd();
            let _ = rp_today::organiser::begin(&mut *c, files, s);
            *org_load = (0, 0);
            let _ = rp_logln!(RunLog, "organiser: an app failed with it open; read again");
            if s.loaded() {
                shell.pim_loaded();
            }
        } else if !s.loaded() {
            rp_hal_x51v::cardsink::settle_sd();
            let t0 = rt::ticks();
            org_load.0 += rp_today::organiser::load(&mut *c, files, s, org_buf);
            org_load.1 += rt::ticks().wrapping_sub(t0) / 13 * 4;
            if s.loaded() {
                let n = s.len();
                shell.pim_loaded();
                let _ = rp_logln!(
                    RunLog,
                    "organiser: loaded, {n} records ({} sectors read in {} us)",
                    org_load.0,
                    org_load.1
                );
            }
        } else if s.dirty() && !s.stalled() {
            rp_hal_x51v::cardsink::settle_sd();
            let t0 = rt::ticks();
            let (n, failed) = rp_today::organiser::save(&mut *c, files, s, 1);
            org_saved.0 += n as u32;
            runout::wrote(still);
            org_saved.1 = org_saved.1.max(rt::ticks().wrapping_sub(t0) / 13 * 4);
            if failed && s.stalled() && !*org_stall_logged {
                *org_stall_logged = true;
                refused = true;
                let _ = rp_logln!(
                    RunLog,
                    "organiser: the card refused three writes; the changes stay in RAM and are tried again each minute"
                );
            }
        } else if crate::osradio::organizer(
            now_ms,
            battery,
            awake,
            s,
            *org_card,
            (&mut *c, *start, rec_live, rest),
        ) {
            // (what it changed goes to the card in the next passes)
            shell.pim_changed();
        }
        if refused {
            shell.tell("Not saved yet: the card refused it");
        }
        // R940: LegacySync's app told when how it stands changed
        let clock = shell.day_minute();
        if shell
            .pim()
            .is_some_and(|s| s.loaded() && crate::osradio::sync_news(s, clock))
        {
            shell.sync_changed();
        }
    }
}

/// The organizer's records with no place on the card (it was full, or there
/// was none, as the run began): the user told as they write, and the place
/// asked for again, so what they wrote is kept once there is room.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn organiser_unkept(
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    shell: &mut Shell,
    now_ms: u64,
) {
    let Some(unkept) = ls.org_unkept.as_mut() else {
        return;
    };
    if !shell.pim().is_some_and(|s| unkept.due(s, now_ms)) {
        return;
    }
    let t0 = rt::ticks();
    let got = card.as_mut().map(|(c, start)| {
        rp_hal_x51v::cardsink::settle_sd();
        rt::check_in();
        rp_today::organiser::place(c, *start, ls.map_scratch)
    });
    rt::check_in();
    let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
    let why = match got {
        Some(Ok(files)) => {
            let _ = rp_logln!(
                RunLog,
                "organiser: room on the card now, its files made in {us} us: what was in RAM only goes there"
            );
            ls.org = Some(files);
            return;
        }
        Some(Err(e)) => Some(e),
        None => None,
    };
    if shell.pim().is_some_and(|s| unkept.failed(s, now_ms)) {
        shell.tell(rp_today::organiser::unkept_words(why));
        let _ = rp_logln!(
            RunLog,
            "organiser: a change kept in RAM only, and said so ({}; {us} us)",
            why.unwrap_or("no SD card")
        );
    }
}

/// Everything the user has, on the card, before anything of the way out is
/// shown or put down (R860): the card's log, a recording still running, the
/// organiser's changes.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn save_all(
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    card: &mut Option<(crate::image::Card, u32)>,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    now_ms: u64,
) {
    // R795: the card log's last sector programmed before the way out
    // writes the card (the recording, the loader's own card log)
    if let Some((c, _)) = card.as_mut() {
        c.settle_sent();
    }
    // A recording still running saved first (R561: the run
    // os-0009 left by Start > Back to loader with one running,
    // and it was lost): every way out finishes it, the
    // carousel's owed faces read out whole first.
    if let Some(rr) = ls.ring3d.as_mut() {
        rec_carousel(
            &mut *ls.recording,
            card,
            rr,
            gfx,
            true,
            true,
            now_ms,
            ls.map_scratch,
        );
    }
    rec_stop(&mut *ls.recording, card, shell, now_ms);
    // The organiser's changes still waiting reach the card
    // before the image leaves.
    if let (Some(files), Some((c, _))) = (ls.org.as_ref(), card.as_mut())
        && let Some(s) = shell.pim()
    {
        rp_hal_x51v::cardsink::settle_sd();
        let (n, _) = rp_today::organiser::save(&mut *c, files, s, 4096);
        ls.org_saved.0 += n as u32;
    }
}

/// Back to the loader (Start > Back to loader): a recording saved first
/// (R561), every service put down as found, the loader started.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn leave_pass(
    back: bool,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    now_ms: u64,
    shell: &mut Shell,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    gpio: &rp_audio_x51v::SharedGpio,
    before: &Snapshot,
) {
    if back {
        darkpanel::leave(
            &mut gfx.two_d().parts().0.regs,
            gpio,
            cpld_of(audio, &mut ls.spare_cpld),
        );
        draw::pool_lines(gfx.pool_room(), true);
        save_all(ls, shell, card, gfx, now_ms);
        // A song still playing: its counts in the log (R753: kit
        // os-0024's song was never stopped, so none were written).
        sound::with(|p| {
            if let Some(m) = p.music.as_mut() {
                m.stop("stopped: the run ended");
            }
        });
        // The USB connector back to the PC's side, its controller in reset
        if USB_HOST {
            usb_host_stop(&mut ls.usb, shell);
        }
        // Bluetooth powered down by Dell's sequence (the radio was
        // off when the OS started it), the pointer gone.
        sound::bt(|bt| {
            if let Some(b) = bt {
                let epoch = gfx.memory_epoch();
                let (engine, mem) = gfx.two_d().parts();
                bt_pointer(b, None, &mut engine.regs, mem, epoch);
                let c = match audio.as_mut() {
                    Some(a) => a.board_mut().cpld.as_mut(),
                    None => ls.spare_cpld.as_mut(),
                };
                if let Some(c) = c {
                    bt_power(b, false, gpio, c);
                }
                let _ = rp_logln!(
                    RunLog,
                    "bluetooth: {} reports read; powered down ({} of what the sound thread read didn't fit its queue)",
                    b.svc.reports,
                    b.queue_lost
                );
            }
        });
        // Wi-Fi left and powered down (it is back on at the
        // switch)
        crate::oswifi::with(|w| {
            if let Some(w) = w.as_deref_mut()
                && w.on_or_coming()
            {
                let c = match audio.as_mut() {
                    Some(a) => a.board_mut().cpld.as_mut(),
                    None => ls.spare_cpld.as_mut(),
                };
                if let Some(c) = c {
                    crate::oswifi::queue(rp_app::radio::Ask::WifiPower(false));
                    wifi_pass(w, None, shell, gpio, Some(c), card, now_ms);
                }
            }
        });
        // The light's driver and the light back, where the battery ran
        // empty and both went off: the next program starts lit.
        if let Some((b, found)) = ls.backlight.as_mut()
            && b.duty().0 == 0
        {
            if let Some(c) = cpld_of(audio, &mut ls.spare_cpld) {
                c.light_driver(true);
            }
            b.set_on(*found);
        }
        // Sound down, the board's two bits as they were found.
        if let Some(mut a) = audio.take() {
            let _ = a.down();
            let c = a.board_mut().cpld.take();
            rp_audio_x51v::put_back(c, ls.audio_found);
        }
        // (the loop's own counts: from 2026-12-14 to 12-25 this was handed
        // the values they start with, and every log's closing lines said 0)
        let Loop {
            frames,
            draw_us_worst,
            phantom,
            found_by_irq,
            found_by_poll,
            commits_busy,
            queue_worst,
            wait_worst,
            engine_worst,
            rebuilds,
            pics_missed,
            movements_quiet,
            repaints,
            slow_alike,
            slow_alike_worst,
            ..
        } = *ls;
        let (n, median, worst) = ls.latency.summary();
        let (stalls, fifo_full) = (gfx.two_d().stalls, gfx.two_d().fifo_full);
        let _ = rp_logln!(
            RunLog,
            "touch to flush: {n} answered, median {median} us, worst {worst} us \
             (promise: 50 ms); {frames} frames, worst draw {draw_us_worst} us; pen line down without pressure {phantom} times; \
             touches found by the interrupt {found_by_irq}, by the idle check {found_by_poll}; engine stalls {} (hangs, each a reset), \
             frames dropped on a full FIFO {}; button taps missed between scans {}; the pen's thread: {} samples, {} moves dropped, at most {} held for a busy loop; the pen's thread at the buttons: {} looks, {} changes seen",
            stalls,
            fifo_full,
            // (and any that gave way in the pen's thread's queue)
            ls.key_events.missed() + pen::keys_now().2,
            pen::counts()[0],
            pen::counts()[1],
            pen::counts()[2],
            pen::busy_looks()[0],
            pen::busy_looks()[1]
        );
        let (spin, late) = (gfx.two_d().line_wait_worst, gfx.two_d().late_flips);
        let _ = rp_logln!(
            RunLog,
            "the planes: the CPU's longest spin for a line to write them on {} us, {} written late",
            spin,
            late
        );
        if tear::TEAR {
            tear::report();
        }
        if crate::storage::RESTS {
            let (n, ms) = crate::storage::rested();
            let _ = rp_logln!(RunLog, "sd: its reads rested {n} times, {ms} ms");
        }
        let (made, unsettled, off, checked, (ax, ay)) = pen::spread_counts();
        let _ = rp_logln!(
            RunLog,
            "the pen's readings (R813): ({made}, {unsettled}, {off}, {checked}, ({ax}, {ay})) (spread, not settled, the spread way off, compared, the furthest apart on X and Y)"
        );
        let (way, seen) = pen::spread_seen();
        let _ = rp_logln!(
            RunLog,
            "the pen's quick reading (R1355): way {way} at the end (0 the port by itself, 1 the first left out, 2 the select held); an X by each way: {seen:?}"
        );
        let seen = pen::handed_seen();
        let _ = rp_logln!(
            RunLog,
            "the pen's positions (R1151): {:?} a second in the last long drag; held still, {:?} (the 90th percentile step in pixels, of how many)",
            seen.rate,
            seen.jitter
        );
        let _ = rp_logln!(
            RunLog,
            "worst draw: {draw_us_worst} us at {} ms on {:?} page {}{}",
            ls.draw_worst_at.0,
            ls.draw_worst_at.1,
            ls.draw_worst_at.2,
            if ls.draw_worst_at.3 { ", moving" } else { "" }
        );
        let up = gfx.two_d().mem().inner().stats();
        let _ = rp_logln!(
            RunLog,
            "uploads (R465): staged in SRAM {}; {} halves by DMA ({} words), {} words by the CPU, {} sends failed",
            gfx.two_d().mem().inner().staged(),
            up.sent,
            up.sent_words,
            up.cpu_words,
            up.failed
        );
        // R1199: ~12 MB/s in the OS, 33 in the test programs: which of these
        // it is, whole KB and us, a rate in KB/ms (MB/s)
        let t = gfx.two_d().mem().inner().times();
        let (all, wrote) = super::pages::BACKDROPS.with(|b| *b);
        let mut w = RunLog;
        let _ = write!(w, "uploads, timed (R1199):");
        for (what, n) in [
            ("by DMA", t.dma),
            ("by the CPU", t.cpu),
            ("of both, with a frame in the engines", t.in_frame),
            ("with a second plane on", t.second_plane),
        ] {
            let us = n.ticks * 4 / 13;
            let bytes = u64::from(n.words) * 4;
            let _ = write!(
                w,
                " {what} {} KB in {us} us ({} MB/s);",
                bytes / 1024,
                bytes / us.max(1)
            );
        }
        let _ = rp_logln!(
            RunLog,
            " {} words in short pieces, untimed; the windows' backdrops {} us, {} of it writing",
            t.short_words,
            all * 4 / 13,
            wrote * 4 / 13
        );
        let _ = rp_logln!(
            RunLog,
            "3d check: {} checks of the 3D-composed lists, {} tiles read, {} unlike the CPU's reference (R471), {} healed by a whole redraw (R840)",
            ls.checks,
            ls.check_tiles,
            ls.check_wrong,
            ls.check_healed
        );
        // The list frames that went by the 2D path, by reason
        // (R571).
        if let Some(st) = gfx.compose_stats() {
            let mut w = RunLog;
            let _ = write!(
                w,
                "3d list: {} frames composed, {} by the 2D path:",
                st.frames, st.skipped
            );
            for (name, n) in rp_graphics::compose::Why::NAMES.iter().zip(st.by) {
                if n > 0 {
                    let _ = write!(w, " {name} {n},");
                }
            }
            let _ = w.write_str(
                "
",
            );
        }
        let cm = gfx.commits();
        let _ = rp_logln!(
            RunLog,
            "plane path: {} commits (window moves and hand-offs), {} ending outside the plane window (lines 640-642), the last on line {:?}; {commits_busy} tried while the service was busy and tried again",
            cm.done,
            cm.late,
            cm.last_line
        );
        // R953 (os-slim R1): the frozen store's high-water against the
        // arena it was given, so the reserve can be sized by use
        if let Some(z) = shell.frozen() {
            let (peak, size) = z.high_water();
            let _ = rp_logln!(
                RunLog,
                "ram: the frozen store's high-water {peak} bytes of its {size} (R953)"
            );
        }
        let _ = rp_logln!(
            RunLog,
            "gpu frames: worst queueing {queue_worst} us, worst wait {wait_worst} us, worst queue-to-flip {engine_worst} us, background rebuilt {rebuilds}, pictures not drawn {pics_missed}; flips waited for blanking {}, slipped {}; copied behind the scan {}, flipped large {}, no copy window {}; copy times {} us",
            gfx.starts().flips_waited,
            gfx.starts().flips_slipped,
            gfx.starts().two_d_behind,
            gfx.starts().flips_large,
            gfx.starts().flips_no_window,
            super::OptPair(gfx.copy_times())
        );
        let _ = rp_logln!(
            RunLog,
            "gpu line (V17): 2D ends on it {}, {} wakes; {} looks found the 2D engine still at it; flips the chip made (R610) {}, refused {}",
            gfx.two_d().ends_on_line(),
            super::GPU_WAKES.with(|n| *n),
            gfx.starts().two_d_looks,
            gfx.starts().flips_posted,
            gfx.starts().flips_refused
        );
        for (line, rects, n, band) in &ls.windowless[..ls.windowless_n] {
            let _ = rp_logln!(
                RunLog,
                "windowless copy: at line {line}, {n} rectangles (top, rows, pixels) {}, the copies' band {} us",
                super::Triples(&rects[..(*n).min(3)]),
                super::OptPair(*band)
            );
        }
        // Typical values (medians) of each part of a tap's answer.
        for (name, l) in [
            ("the pen line's edge to its press", &mut *ls.pen_edge),
            ("a button's edge to its press", &mut *ls.key_edge),
            ("touch landing to the filter's verdict", &mut *ls.settle),
            ("shell frame + CPU queueing", &mut *ls.queueing),
            ("queue to flip (engine, polled every ms)", &mut *ls.to_flip),
        ] {
            let (n, median, worst) = l.summary();
            let _ = rp_logln!(
                RunLog,
                "  {name}: {n} times, median {median} us, worst {worst} us"
            );
        }
        super::draw::roll_lines(&ls.roll);
        let _ = rp_logln!(
            RunLog,
            "movement: {movements_quiet} more at 30 fps or better, or of a frame or two (not logged one by one); {repaints} bursts of repaints as content arrived, nothing moving (not movements); {} of those at their target had a frame under 30 fps, the worst {} us in the movement at {} ms",
            ls.dips.0,
            ls.dips.1,
            ls.dips.2
        );
        if ls.own.more.0 > 0 {
            let _ = rp_logln!(
                RunLog,
                "page movements: {} more under 30 fps past the first {} (counted, not logged one by one), the slowest one's period median {} us",
                ls.own.more.0,
                rp_today::own::LINES,
                ls.own.more.1
            );
        }
        if let Some((page, m)) = ls.own.met {
            let _ = rp_logln!(
                RunLog,
                "page movements: the slowest at 30 fps or better: {page} at {} ms, {} frames, period median {} us, worst {} us; queue to flip median {} us, worst {} us",
                m.at,
                m.n,
                m.period[0],
                m.period[1],
                m.engine[0],
                m.engine[1]
            );
        }
        if ls.slow_alike > 0 {
            let _ = rp_logln!(
                RunLog,
                "slow frames: {slow_alike} more while moving, each like the one logged before it (worst {slow_alike_worst} us)"
            );
        }
        if PROFILE {
            for (name, z) in [
                ("touch sample (SPI)", &ls.z_touch),
                ("touch filter", &ls.z_filter),
                ("shell frame (layout and draw list)", &ls.z_shell),
                ("compositor (2D queueing)", &ls.z_compositor),
            ] {
                let _ = rp_logln!(RunLog, "PROFILE {name}: {}", z.tally.split());
            }
            super::walled::say_spent();
        }
        // (again: what changed since)
        save_all(ls, shell, card, gfx, now_ms);
        // how long it was on, with the word that this stop is meant
        system_keep(&*shell, ls, card, true);
        let _ = rp_logln!(
            RunLog,
            "organiser: {} records; the load read {} sectors in {} us; {} sectors saved (slowest {} us){}",
            shell.pim().map_or(0, |s| s.len()),
            ls.org_load.0,
            ls.org_load.1,
            ls.org_saved.0,
            ls.org_saved.1,
            if shell.pim().is_some_and(|s| s.dirty()) {
                "; CHANGES NOT SAVED"
            } else {
                ""
            }
        );
        if let Some(n) = ls.net.as_mut() {
            pccards::stop(n, card, ls.cf, true);
            n.udc.disable();
        }
        if CLOCK_TOP {
            let a = rp_drv_mbx_display::clock::put_back(
                &mut gfx.two_d().parts().0.regs,
                rt::delay_us,
                set_cs3,
            );
            let _ = rp_logln!(RunLog, "clock: Windows Mobile's put back: {a:?}");
        }
        // (a flip still posted would land over the loader's screen)
        gfx.two_d().post_flips(None);
        let regs = &mut gfx.two_d().parts().0.regs;
        if let Some(full) = ls.gamma {
            set_picture(regs, &full, rp_drv_pxa_pwm::PICTURE_FULL);
        }
        before.restore(regs);
        // the core's voltage before its speed (ADR-0031)
        lowvolts::up(now_ms);
        // R969: the loader gets the core at full speed, whatever the
        // standby screen left (a trip home from it left 208 MHz for every
        // image after).
        idle_slow(false);
        core_full_speed("on the way home");
        rp_image::finish()
    }
}

/// How far apart the packs read ahead are (each is ~20 ms of the card).
const AHEAD_PACE_MS: u64 = 400;

/// One thing Music's opening asks the card for, read and kept, the card
/// free and nothing asked ([`rp_today::askcache::AskCache::ahead`]).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn read_ahead(
    ls: &mut Loop<'static>,
    ask_cache: &mut rp_today::askcache::AskCache<'_>,
    card: &mut Option<(crate::image::Card, u32)>,
    now_ms: u64,
) {
    if card.is_none() {
        return;
    }
    use rp_today::askcache::{Ahead, digits};
    let mut d = [0u8; 5];
    let (what, name): (&[u8], &[u8]) = match ask_cache.ahead() {
        None => return,
        Some(Ahead::Songs(n)) => (b"CARDLIB", digits(n, &mut d)),
        Some(Ahead::Pack(name)) => (b"CARDPACK", name),
        Some(Ahead::List) => (b"CARDFILES", rp_today::askcache::LIST),
        Some(Ahead::Covers) => {
            super::player::covers_found(card);
            return;
        }
    };
    let t0 = rt::ticks();
    let answer = card_asked(
        card,
        ls.song_info,
        (what, name, 0),
        now_ms as u32,
        ls.net_buf,
        ls.map_scratch,
        &mut |_, _| 0,
    );
    match answer {
        Ok(n) => ask_cache.put(what, name, &ls.net_buf[..n]),
        Err(e) => ask_cache.refused(what, name, e),
    }
    let _ = rp_logln!(
        RunLog,
        "card files: {} {} read ahead in {} us",
        core::str::from_utf8(what).unwrap_or("?"),
        core::str::from_utf8(name).unwrap_or("?"),
        rt::ticks().wrapping_sub(t0) / 13 * 4
    );
}

/// R1049: the open program's words for the player, answered in the pass they
/// are made, whatever moves on the screen, reads the card or waits on the
/// network ([`card_asks_pass`] waits for all three, and Now Playing's record
/// never stands still): `true` if one was more than a look at its state, so
/// the caller lets the player act on it at once. The answer lies past any
/// the network is putting in the buffer, and is read before this returns.
///
/// Iterate: Windows Mobile's player posted a message to its own window and
/// paused after what stood before it; Android's session hands the key to
/// another process. Ours goes first in the loop that owns the sound chip:
/// no queue, no second thread, silent in the same pass.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn player_words_pass(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    now_ms: u64,
) -> bool {
    /// A state's most: the queue (256 digits), a station's names and
    /// LegacySync's line (1 KB).
    const SAID: usize = 4096;
    let at = ls.net_buf.len() - SAID;
    if ls.net.as_ref().is_some_and(|n| n.got > at) || ls.forecast_owed.is_some_and(|f| f.0 > at) {
        return false;
    }
    let mut acted = false;
    // (a queue sent, its shuffle, the state after: three; never a loop)
    for _ in 0..4 {
        let Some((what, arg)) = shell.player_ask() else {
            break;
        };
        let words = arg.get();
        let look = matches!(
            (what, words),
            (b"CARDPLAY", b"state") | (b"CARDFILM", b"state" | b"card")
        );
        if !look {
            acted = true;
            super::player::pressed(ls.input_ms as u32);
            let _ = rp_logln!(
                RunLog,
                "card files: {} {} asked",
                core::str::from_utf8(what).unwrap_or("?"),
                core::str::from_utf8(words).unwrap_or("?")
            );
        }
        if !ls.card_tried {
            ls.card_tried = true;
            *card = take_card();
        }
        let len = words
            .split(|&c| c == b' ')
            .next()
            .and_then(|w| core::str::from_utf8(w).ok()?.parse().ok())
            .unwrap_or(0);
        let answer = card_asked(
            card,
            ls.song_info,
            (what, words, len),
            now_ms as u32,
            &mut ls.net_buf[at..],
            ls.map_scratch,
            &mut |at, out| shell.program_body(at, out),
        );
        match answer {
            Ok(n) => shell.player_answer(true, &ls.net_buf[at..at + n]),
            Err(e) => {
                let _ = rp_logln!(
                    RunLog,
                    "card files: {} {} -> {e}",
                    core::str::from_utf8(what).unwrap_or("?"),
                    core::str::from_utf8(words).unwrap_or("?")
                );
                shell.player_answer(false, e.as_bytes());
            }
        }
    }
    acted
}

/// The clock, as a card's files have it.
fn stamp_now(shell: &Shell) -> rp_fat::node::Stamp {
    let (day, minute) = shell.now_parts();
    let (year, month, day) = rp_today::clock::civil(i64::from(day));
    rp_fat::node::Stamp {
        year: year as u16,
        month,
        day,
        hour: (minute / 60) as u8,
        minute: (minute % 60) as u8,
        ..Default::default()
    }
}

/// The Installer's step, its body `len` bytes long (0: none is open any
/// more, so what is half done is taken back), the answer in the buffer.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn install_step(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    len: usize,
    ask_cache: &mut rp_today::askcache::AskCache<'_>,
) -> Result<usize, &'static str> {
    let now = stamp_now(shell);
    let mut undo = [0; rp_app::install::HEAD];
    let mut out = [0; 5];
    let was = files::gone_question().is_some();
    let said = if was { shell.delete_said() } else { None };
    let (r, ended) = if len == 0 {
        let (n, _) = rp_app::install::Step::Undo.put(&mut undo);
        files::installed(&undo[..n], now, None, card, &mut out, ls.map_scratch)
    } else {
        let Some(body) = ls.net_buf.get_mut(..len) else {
            return Err("not an ask");
        };
        let mut n = 0;
        while n < len {
            match shell.program_body(n, &mut body[n..]) {
                0 => return Err("not an ask"),
                k => n += k,
            }
        }
        files::installed(body, now, said, card, &mut out, ls.map_scratch)
    };
    match files::gone_question() {
        // (asked by the shell itself, as for files: ADR-0045 rule 15)
        Some(q) if !was => shell.ask_delete(q),
        None if was => shell.delete_dropped(),
        _ => {}
    }
    if ended {
        // (as when the PC changed files: each list read again)
        ask_cache.written(true);
        AGAIN.with(rp_today::again::Again::written);
        places_gone();
        rp_fat::card_left();
        games::card_moved(0, true);
        files::card_changed(0);
    }
    let n = r?;
    ls.net_buf[..n].copy_from_slice(&out[..n]);
    Ok(n)
}

/// A step of a change File Explorer asked for (ADR-0045 rules 12 to 16),
/// and what it changed told to everything that keeps a list of a card.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn file_edit(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    words: &[u8],
    ask_cache: &mut rp_today::askcache::AskCache<'_>,
) -> Result<usize, &'static str> {
    let now = stamp_now(shell);
    let was = files::question().is_some();
    let said = if was { shell.delete_said() } else { None };
    let (r, touched) = files::edited(
        words,
        (said, now),
        (card, ls.cf),
        ls.net_buf,
        ls.map_scratch,
    );
    match files::question() {
        // (asked by the shell itself: rule 15)
        Some(q) if !was => shell.ask_delete(q),
        None if was => shell.delete_dropped(),
        _ => {}
    }
    if touched[0] {
        ask_cache.written(true);
        AGAIN.with(rp_today::again::Again::written);
    }
    if touched != [false; 2] {
        // (as when the PC changed files: each list read again)
        places_gone();
        rp_fat::card_left();
        for (k, _) in touched.iter().enumerate().filter(|t| *t.1) {
            games::card_moved(k as u8, true);
            files::card_changed(k as u8);
        }
    }
    r
}

/// The open program's card questions (rp_today::cardfiles: an import's
/// list of files, a file, an export written), answered here with no dock,
/// in the RAM pool while no network answer is coming into it.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn card_asks_pass(
    card_free: bool,
    ahead_free: bool,
    serve_now: bool,
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    ask_cache: &mut rp_today::askcache::AskCache<'_>,
    serve: &mut u8,
    card: &mut Option<(crate::image::Card, u32)>,
    (mut radar, kept_map): (Option<&mut RadarMem>, &mut KeptMap),
    now_ms: u64,
) {
    // 12 ms: under a frame at 60 a second, with what is left drawn in it.
    // Nothing moving, no frame is waited for: twice that, still far under
    // the 50 ms a touch may wait (R1109)
    files::open_now(shell.open_app());
    files::strays(shell);
    // (File Explorer closed in the middle of a change: taken back)
    if card_free && files::left(shell.open_app()) {
        let words = files::take_back();
        let _ = file_edit(shell, ls, card, words.get(), ask_cache);
    }
    // (the Installer closed half way: likewise)
    if card_free && files::install_left(shell.open_app()) {
        let _ = install_step(shell, ls, card, 0, ask_cache);
    }
    let art_pass = if card_free { 24 } else { 12 } * (rt::TICK_HZ / 1000);
    let pass = rt::ticks();
    loop {
        let asked = if card_free || serve_now {
            shell.card_ask()
        } else {
            None
        };
        // A page held behind Today (R504) settles once its questions
        // stop: passes with the card free and nothing asked.
        if shell.holds_behind() {
            match (card_free, asked.is_some()) {
                (true, false) => ls.warm.quiet = ls.warm.quiet.saturating_add(1),
                (_, true) => ls.warm.quiet = 0,
                _ => {}
            }
        }
        let Some((what, arg, len)) = asked else {
            if ahead_free && now_ms.wrapping_sub(ls.ahead_at) >= AHEAD_PACE_MS {
                ls.ahead_at = now_ms;
                let t = rt::ticks();
                read_ahead(ls, ask_cache, card, now_ms);
                slow_piece("a read ahead", t);
            }
            break;
        };
        if rp_today::askcache::AskCache::keeps(what)
            && let Some(kept) = ask_cache.get(what, arg.get())
        {
            let t = rt::ticks();
            if rp_today::askcache::AskCache::lacking(what, kept) {
                shell.card_answer(false, rp_today::askcache::LACKS.as_bytes());
            } else {
                shell.card_answer(true, kept);
            }
            slow_piece("an answer kept, taken by the app", t);
            *serve -= 1;
            if *serve == 0 {
                break;
            }
            continue;
        }
        {
            if !ls.card_tried {
                ls.card_tried = true;
                *card = take_card();
            }
            let words = arg.get();
            if what == b"CARDAREA" {
                let mut out = [0u8; 32];
                let n = crate::osstreets::area_asked(
                    words,
                    card.as_mut().map(|(c, start)| (c, *start)),
                    ls.map_scratch,
                    &mut out,
                );
                shell.card_answer(n > 0, &out[..n]);
                break;
            }
            // The Radio widget's (R1146): station "a" on, as Radio keeps
            // them in the store, to the player.
            if what == b"CARDSTATION" {
                let k = words
                    .first()
                    .map_or(0, |c| usize::from(c.wrapping_sub(b'a')));
                let got = shell
                    .station_url(k, ls.net_buf)
                    .ok_or("no such station")
                    .and_then(|n| super::player::station(ls.net_buf, n));
                let _ = rp_logln!(
                    RunLog,
                    "radio widget: station {k} asked for: {}",
                    got.is_ok()
                );
                match got {
                    Ok(n) => shell.card_answer(true, &ls.net_buf[..n]),
                    Err(e) => shell.card_answer(false, e.as_bytes()),
                }
                break;
            }
            // ... and its logo, off the card or made
            if what == b"CARDLOGO" {
                let (k, how) = match words {
                    [k, how] => (usize::from(k.wrapping_sub(b'a')), *how),
                    _ => (usize::MAX, 0),
                };
                let got = shell
                    .station_logo(k, ls.net_buf)
                    .ok_or("the station has no logo")
                    .and_then(|id| super::player::logo_shown(card, &id, how, now_ms, ls.net_buf));
                match got {
                    Ok(n) => shell.card_answer(true, &ls.net_buf[..n]),
                    Err(e) => shell.card_answer(false, e.as_bytes()),
                }
                break;
            }
            if what == rp_shell::radar_widget::ASK {
                let got = weather::widget_asked(
                    shell,
                    words,
                    radar.as_deref_mut(),
                    kept_map,
                    (ls.layers_of, ls.coloured),
                    ls.net_buf,
                );
                match got {
                    Ok(n) => shell.card_answer(true, &ls.net_buf[..n]),
                    Err(e) => shell.card_answer(false, e.as_bytes()),
                }
                break;
            }
            // R761 (os-0027's two watchdog resets, each log ending
            // at the last question answered): each question said as
            // it starts, a whole line (the card log takes a line once
            // it ends), so a hang inside one names it.
            // (a cover's later pieces not: twenty-five of them filled the
            // log, its first names the song)
            // (nor the full screen's bar: a piece a finger's step)
            let piece = what == b"CARDCOVER" && !words.ends_with(b" 0")
                || matches!(what, b"CARDFILMBAR" | b"CARDGAMES" | b"CARDGAMESNEW")
                || matches!(
                    what,
                    rp_app::door::ASK | rp_app::door::EDIT | rp_app::install::ASK
                );
            // the same ask again (Music's polls of LegacySync, every few
            // ms: today-0177's 1,950 of 3,915 lines, the loader's copy cut
            // by them) counted, not said; said again once it changes, with
            // its count
            let key = what.iter().chain(words).fold(0x811c_9dc5u32, |h, &b| {
                (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
            });
            let again = ASKED.with(|(k, n)| {
                if *k == key {
                    *n += 1;
                    true
                } else {
                    if *n > 0 {
                        let _ = rp_logln!(RunLog, "card files: the ask before {} more times", *n);
                    }
                    (*k, *n) = (key, 0);
                    false
                }
            });
            let piece = piece || again;
            if !piece {
                let _ = rp_logln!(
                    RunLog,
                    "card files: {} {} asked",
                    core::str::from_utf8(what).unwrap_or("?"),
                    core::str::from_utf8(words).unwrap_or("?")
                );
            }
            // Answered outside this function (R749: the loop's own
            // body had grown past what its code can reach).
            let t0 = rt::ticks();
            super::player::BRISK.with(|b| *b = ls.burst.is_some());
            let mut kept = true;
            let bench = if what == b"CARDFILE" {
                grouptest::bench(words, card, ls.cf, ls.net_buf)
            } else {
                None
            };
            // the battery's run: answered once it is over, nothing said or
            // written before (`grouptest::battery`)
            if matches!(bench, Some(Err(grouptest::LATER))) {
                break;
            }
            kept &= bench.is_none();
            let sent = games::opened(what, words);
            let answer = if let Some(b) = bench {
                b
            } else if games::asks(what) && sent.is_none() {
                games::asked((what, words), card, ls.cf, ls.net_buf, ls.map_scratch)
            } else if what == rp_app::install::ASK {
                kept = false;
                install_step(shell, ls, card, len, ask_cache)
            } else if what == rp_app::door::EDIT {
                kept = false;
                file_edit(shell, ls, card, words, ask_cache)
            } else if what == rp_app::door::ASK || sent.is_some() {
                // (a tap in File Explorer, or on a file's icon on the desktop)
                let said = match sent {
                    Some(n) => files::open_sent(n, card, ls.cf, ls.net_buf),
                    None => files::asked(words, card, ls.cf, ls.net_buf),
                };
                match said {
                    Ok(files::Said::Bytes(n)) => Ok(n),
                    Ok(files::Said::Song(n)) => {
                        let mut b = [0; 5];
                        let w = rp_today::askcache::digits(n as u16, &mut b);
                        card_asked(
                            card,
                            ls.song_info,
                            (b"CARDPLAY", w, 0),
                            now_ms as u32,
                            ls.net_buf,
                            ls.map_scratch,
                            &mut |_, _| 0,
                        )
                        .map(|_| {
                            ls.net_buf[0] = rp_app::system::MUSIC;
                            1
                        })
                    }
                    Err(e) => Err(e),
                }
            } else if let Some(r) =
                files::handed(shell.open_app(), (what, words), card, ls.cf, ls.net_buf)
            {
                // (the next file handed over is another: never kept)
                kept = false;
                r
            } else {
                card_asked(
                    card,
                    ls.song_info,
                    (what, words, len),
                    now_ms as u32,
                    ls.net_buf,
                    ls.map_scratch,
                    &mut |at, out| shell.program_body(at, out),
                )
            };
            // (File Explorer's questions: no name out of them, and only so
            // many refusals a start)
            let door = matches!(
                what,
                rp_app::door::ASK | rp_app::door::EDIT | rp_app::install::ASK
            );
            let quiet = door && answer.is_err() && !files::may_say();
            let words = if door { b"" } else { words };
            // said each time, but the music card's state poll answered (48
            // lines filled 1.7 KB of a replay's 64 KiB log,
            // os-0037-paging-26; a refusal still said, and its asked line
            // names a hang)
            let read_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
            if what == b"CARDCOVER" {
                COVER_AT.with(|t| *t = Some(rt::ticks()));
            }
            // (a refusal or a slow answer said again the next time too)
            if answer.is_err() || read_us > 20_000 {
                ASKED.with(|(k, _)| *k = 0);
            }
            let again = answer.ok().and_then(|_| {
                let bring = |a: &mut rp_today::again::Again| a.brought(what, words, now_ms);
                AGAIN.with(bring)
            });
            if let Some(r) = again {
                let _ = rp_logln!(
                    RunLog,
                    "card files: {} {} -> done in {read_us} us, time {} in this run, {} s after the last: {}",
                    core::str::from_utf8(what).unwrap_or("?"),
                    core::str::from_utf8(words).unwrap_or("?"),
                    r.times,
                    r.after,
                    r.why.words()
                );
            } else if !quiet
                && (answer.is_err() || !(piece || what == b"CARDPLAY") || read_us > 20_000)
            {
                let _ = rp_logln!(
                    RunLog,
                    "card files: {} {} -> {} in {read_us} us",
                    core::str::from_utf8(what).unwrap_or("?"),
                    core::str::from_utf8(words).unwrap_or("?"),
                    match answer {
                        Ok(_) => "done",
                        Err(e) => e,
                    }
                );
            }
            // Kept for the next time it is asked (a write forgets all).
            match (answer, what) {
                (Ok(n), _) if kept && rp_today::askcache::AskCache::keeps(what) => {
                    ask_cache.put(what, words, &ls.net_buf[..n]);
                }
                (Err(e), _) => ask_cache.refused(what, words, e),
                // (a cover kept is in no list: R1067)
                (Ok(_), b"CARDPUT" | b"CARDDEL" | b"CARDPLSSAVE" | b"CARDPLSDROP") => {
                    ask_cache.written(what == b"CARDDEL");
                    files::card_changed(0);
                    AGAIN.with(rp_today::again::Again::written);
                }
                _ => {}
            }
            // A refusal's reason as its body (an app may say it).
            match answer {
                Ok(n) => shell.card_answer(true, &ls.net_buf[..n]),
                Err(e) => shell.card_answer(false, e.as_bytes()),
            }
            // (the app's own part said when a frame could feel it)
            let app_us = rt::ticks().wrapping_sub(t0) / 13 * 4 - read_us;
            if app_us > 10_000 {
                let _ = rp_logln!(RunLog, "card files: its answer took the app {app_us} us");
            }
            // R1067: a finished cover is one short read and a copy, so
            // the next is asked in the same pass while the pass is short: a
            // page's covers come together, not one a frame. The player's
            // state reads nothing at all: what is asked after it goes on
            // (never as a program opens: its first picture is captured then,
            // and what the answers after it set moving ended the opening at
            // its second capture frame, radiorun19-fifth)
            let quick =
                what == b"CARDART" || (card_free && (what, arg.get()) == (b"CARDPLAY", b"state"));
            if quick && *serve > 1 && rt::ticks().wrapping_sub(pass) < art_pass {
                *serve -= 1;
                continue;
            }
        }
        break;
    }
}

/// Replay builds only: a piece of the loop's work since `t0` (ticks) that
/// a frame could feel, named in the log (R1120: the loop's marks said
/// only, and the first name given was wrong). The first 80 of a run.
pub(crate) fn slow_piece(name: &str, t0: u32) {
    if !REPLAY_REALTIME {
        return;
    }
    let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
    static SAID: rt::Global<u8> = rt::Global::new(0);
    if us > 8_000
        && SAID.with(|n| {
            *n = n.saturating_add(1);
            *n <= 80
        })
    {
        let _ = rp_logln!(RunLog, "loop piece: {name}: {us} us");
    }
}

/// The system's changes (O3), while nothing moves and the answer buffer
/// holds nothing of a network answer: the wallpaper read and shown,
/// Classic loaded, the packs.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn system_pass(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    still: bool,
    card: &mut Option<(crate::image::Card, u32)>,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    maker: &mut rp_today::Maker<'static>,
) {
    // The system's changes (O3), while nothing moves and the answer
    // buffer holds nothing of a network answer (the card asks'
    // rule): the wallpaper read and shown, Classic loaded, the
    // record kept (one sector in place).
    {
        let night_dim = shell.system().dim_at_night && shell.night();
        if night_dim != ls.sys.dimmed {
            ls.sys.wall = true;
        }
    }
    if still
        && ls
            .net
            .as_ref()
            .is_none_or(|n| !n.waiting || (n.hn == 0 && n.len.is_none() && n.got == 0 && !n.ping))
    {
        system_wall(shell, ls, card, gfx, maker);
        system_own_wall(shell, ls, card);
        system_desk(shell, ls, card);
        system_save(shell, ls, card);
        system_clock(ls, card);
    } else if runout::saving() {
        system_save(shell, ls, card);
    }
}

/// The wallpaper read from the card and shown (dimmed at night). (R787a: one of `system_pass`'s jobs, out of line so each
/// frame holds only its own card buffers, the stack rule's 4 KB.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn system_wall(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    maker: &mut rp_today::Maker<'static>,
) {
    if ls.sys.wall && ls.backdrop_shown.is_none() {
        ls.sys.wall = false;
        if !ls.card_tried {
            ls.card_tried = true;
            *card = take_card();
        }
        let s = shell.system();
        let dim = s.dim_at_night && shell.night();
        let t0 = rt::ticks();
        let got = wall_into(card, s.wallpaper, ls.net_buf, ls.wallpaper);
        if let Err(e) = got {
            let _ = wall_into(
                card,
                rp_app::system::Wallpaper::BuiltIn,
                ls.net_buf,
                ls.wallpaper,
            );
            shell.tell(match e {
                "no card" | "not on the card" => "That wallpaper isn't on the card",
                _ => "That wallpaper's file is damaged",
            });
        }
        if dim {
            rp_today::dim_wallpaper(ls.wallpaper);
        }
        ls.sys.dimmed = dim;
        while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
        ls.wall.set_picture(s.contrast, s.original);
        if maker.set_look(s.contrast, s.original) {
            ls.keeper.remake();
            // the kept pictures are the old look's
            ls.snap_key = None;
        }
        ls.look_key = (s.contrast, s.original);
        shell.set_dial(s.contrast, s.original);
        rp_today::load_wallpaper(gfx.two_d(), ls.wallpaper, Depth::Rgb565, ls.wall);
        shell.set_wall(ls.wall.found());
        gfx.two_d().wallpaper_changed();
        ls.wall_id += 1;
        gfx.two_d().wallpaper_is(ls.wall_id);
        shell.wallpaper_changed();
        let (k, n) = wall_tag(s.wallpaper);
        let _ = rp_logln!(
            RunLog,
            "wallpaper: {k}{n}{}{} in {} us",
            if dim { ", dimmed for the night" } else { "" },
            match got {
                Ok(()) => "",
                Err(_) => " (refused: the built-in put back)",
            },
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
        log_glass(shell);
    }
}

/// A picture made the wallpaper (Settings' own): made and kept. (R787a: one of `system_pass`'s jobs, out of line so each
/// frame holds only its own card buffers, the stack rule's 4 KB.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn system_own_wall(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
) {
    if let Some(n) = ls.sys.own.take() {
        // The making borrows the kept pictures' room (os-slim R2, R954):
        // not while their file is being written from it (a pass or two of
        // pieces), and the kept pictures read again from the card after.
        if !matches!(
            ls.snap_step,
            super::weather::SnapStep::Idle | super::weather::SnapStep::Build
        ) {
            ls.sys.own = Some(n);
            return;
        }
        if !ls.card_tried {
            ls.card_tried = true;
            *card = take_card();
        }
        let t0 = rt::ticks();
        let made = match card.as_mut() {
            Some((c, start)) => {
                rp_hal_x51v::cardsink::settle_sd();
                // the kept pictures' room no longer their file: never
                // served from until read again
                (ls.snap_key, ls.snap_len, ls.snap_tried) = (None, 0, false);
                match rp_hal_mem::bytes_as_words_mut(ls.snap_file)
                    .and_then(rp_today::ownwall::place)
                {
                    Some(mut work) => rp_today::ownwall::make(
                        &mut *c,
                        *start,
                        n,
                        ls.net_buf,
                        &mut work,
                        ls.wallpaper,
                        &mut ls.map_scratch[..rp_today::cardfiles::SCRATCH],
                    ),
                    None => Err("no room"),
                }
            }
            None => Err("no card"),
        };
        let _ = rp_logln!(
            RunLog,
            "wallpaper: the card's picture {n} made the wallpaper: {} in {} us",
            match made {
                Ok(()) => "done",
                Err(e) => e,
            },
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
        if made.is_err() {
            shell.tell("That picture can't be made a wallpaper");
        }
        // Shown from the copy kept (or the one before, refused).
        ls.sys.wall = true;
    }
}

/// Classic loaded from the card into its slot and opened. (R787a: one of `system_pass`'s jobs, out of line so each
/// frame holds only its own card buffers, the stack rule's 4 KB.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn system_desk(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
) {
    if ls.sys.load_desk && !shell.has_desk() {
        ls.sys.load_desk = false;
        if !ls.card_tried {
            ls.card_tried = true;
            *card = take_card();
        }
        // Classic has no ring: no page behind it.
        shell.drop_behind();
        ls.warm.card = None;
        let (name, stem) = rp_today::program::CLASSIC;
        let t0 = rt::ticks();
        let came = match ls.coming.as_deref_mut() {
            Some(coming) => rooms::place(
                shell,
                (walled::DESKTOP, rp_today::program::PackRead::new(stem)),
                coming,
                card,
                (&mut *ls.game_file, &mut *ls.prog_scratch),
            ),
            None => rooms::Came::none(),
        };
        match came.placed {
            Some(Ok(placed)) => {
                let mut opening = rp_app::Opening::new(shell.today_days());
                opening.system = shell.system();
                if !walled::open(walled::DESKTOP, placed, &mut opening) {
                    opening_fault();
                    opening.desktop = None;
                }
                match opening.desktop.take() {
                    Some(d) => {
                        shell.set_desktop(Some(d));
                        shell.restore_desk(ls.sys.desk.get());
                        let _ = rp_logln!(
                            RunLog,
                            "desktop: {name} loaded in {} us ({} bytes)",
                            rt::ticks().wrapping_sub(t0) / 13 * 4,
                            came.bytes
                        );
                    }
                    None => {
                        let _ = rp_logln!(
                            RunLog,
                            "desktop: {name} refused to open: the shell's shapes {:?}, the program's {:?}",
                            super::Seq(&opening.layout),
                            super::Seq(&opening.theirs)
                        );
                        shell.desktop_failed("Classic needs updating");
                    }
                }
            }
            Some(Err(why)) => {
                let _ = rp_logln!(RunLog, "desktop: {name} not loaded: {why:?}");
                shell.desktop_failed("Classic's file is damaged");
            }
            None => {
                let _ = rp_logln!(RunLog, "desktop: {name}: no file on the card");
                shell.desktop_failed("Classic isn't on the card");
            }
        }
        // Modern again after a refusal: kept so.
        ls.sys.save |= !shell.has_desk();
    }
}

/// The system's settings and the desktop's arrangement kept on the card (one sector in place). (R787a: one of `system_pass`'s jobs, out of line so each
/// frame holds only its own card buffers, the stack rule's 4 KB.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn system_save(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
) {
    // The desktop's arrangement changed (an icon moved, its
    // widget or size): kept with the settings.
    // written in place (it writes only when it returns a
    // length): no 256-byte copy in main's frame, which sits
    // under every deepest call path (`cargo xtask stacks`)
    if let Some(n) = shell.desk_kept(&mut ls.sys.desk.b) {
        ls.sys.desk.n = n.min(rp_app::desktop::KEEP) as u16;
        ls.sys.save = true;
    }
    // The look set from the shade or Weather settings: kept
    // with the system's settings (read after Weather settings'
    // at start).
    ls.sys.save |= shell.system_owed();
    let (used, empty) = (!shell.is_off(), shell.battery_empty());
    ls.sys.save |= ls.sys.on.look(shell.now(), used, empty);
    // (R884, the Wi-Fi switch's class: a card write inside a movement held
    // its frame; written at the first pass nothing moves)
    // (with the card out of its slot, or locked, it waits: tried at once it
    // was dropped, and the setting gone at the next start, R740)
    if ls.sys.save && !ls.switches.no_writes() && super::draw::at_rest(shell) {
        system_keep(shell, ls, card, false);
    }
}

/// The settings' sector written; `leaving` when the system stops by its
/// owner's wish.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn system_keep(
    shell: &Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    leaving: bool,
) {
    ls.sys.save = false;
    let utc = utc_secs();
    let on = ls.sys.on.record(leaving, utc);
    if ls.switches.no_writes() {
        return;
    }
    if let (Some(k), Some((c, _))) = (ls.sys.kept.as_mut(), card.as_mut()) {
        rp_hal_x51v::cardsink::settle_sd();
        k.on = on;
        let s = shell.system();
        if let Err(e) = rp_today::syscard::save(&mut *c, k, &s, &ls.sys.desk) {
            let _ = rp_logln!(RunLog, "system: not kept: {e}");
        }
    }
}

/// UTC in seconds, once the date is known.
fn utc_secs() -> Option<u32> {
    crate::ostls::utc_now().and_then(|t| u32::try_from(t).ok())
}

/// The counts taken up at a start, from the record `kept`, and told to the
/// log: how long it has been on, and why it last stopped (docs/hw/rtc.md).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn on_started(kept: &[u8], now: u32) -> rp_today::ontime::Keeper {
    use rp_today::ontime::{OnTime, Stop};
    let on = OnTime::started(Some(kept), utc_secs());
    let [meant, empty, cut, cure] = on.stops;
    let _ = rp_logln!(
        RunLog,
        "on time: {} s in all, {} s with the screen on; stops: {meant} meant, {empty} battery empty, {cut} without a word, {cure} restarted at once; the last: {}",
        on.life.clock,
        on.life.used,
        match on.last.map(|l| l.0) {
            None => "none kept",
            Some(Stop::Meant) => "meant",
            Some(Stop::Empty) => "battery empty",
            Some(Stop::Cut) => "without a word",
            Some(Stop::Cure) => "restarted at once",
        }
    );
    rp_today::ontime::Keeper::new(on, now)
}

/// The dock's time kept as the card's anchor (R587). (R787a: one of `system_pass`'s jobs, out of line so each
/// frame holds only its own card buffers, the stack rule's 4 KB.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn system_clock(ls: &mut Loop<'static>, card: &mut Option<(crate::image::Card, u32)>) {
    // The dock's time as the card's anchor (R587): the next
    // start from the card carries it, not the staged file's.
    // (kept owed while another card is in the slot)
    if !super::visiting()
        && let Some(a) = ls.clock_owed.take()
    {
        if !ls.card_tried {
            ls.card_tried = true;
            *card = take_card();
        }
        let kept = card.as_mut().is_some_and(|(c, start)| {
            rp_hal_x51v::cardsink::settle_sd();
            AnyVolume::mount(&mut *c, *start)
                .ok()
                .is_some_and(|mut vol| {
                    rp_today::cardread::with(|scratch| vol.put("RPCLKA.PAK", &a, scratch).is_ok())
                })
        });
        let _ = rp_logln!(
            RunLog,
            "clock: the dock's time kept with the real-time clock ({})",
            if kept { "on the card" } else { "not written" }
        );
    }
}
