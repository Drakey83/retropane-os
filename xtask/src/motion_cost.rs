//! `cargo xtask motion-cost`: Calendar's motion (calendar-rule0.md, group E)
//! drawn frame by frame through the image's own shell, the app and the 2D
//! renderer on the engine's model, each frame priced from what the engine
//! is asked to do, against the owner's frame rule (33 ms a moving frame,
//! one whole-screen change up to 45 ms: lookcheck.rs).
//!
//! The emulator models the engine's pixels, not its time (docs/hw/
//! emulator.md: "no 2D timing is modelled"), so each frame's work (blits,
//! and pixels copied, blended, dithered, converted) is priced at the rates
//! measured on the X51v: ~6 us a command (run F), copies at 32 Mpx/s and
//! blends at 16 Mpx/s (a full-screen 2x scale 18.7 ms at half a copy's
//! speed, P6; coverage ~16 Mpx/s; the 4 x 4 dither 18.9 ms a screen,
//! ADR-0034 C2). Fitted against run today-0140/0141's frames (Today's
//! whole screen, 650 blits and ~278k blended pixels: 55.5 ms measured, 59
//! priced; the Start menu, 191 blits: 18.2 ms measured) the price runs a
//! little high: a frame priced under 33 ms is under it on the device. The
//! device's own times come with the next device run (reminder R381).

use rp_draw::{Frame, Renderer};
use rp_mbx_render::model::{self, Bus, Mem};
use rp_mbx_render::{Layout, Mbx2dRenderer};
use rp_shell::Input;

/// A frame's price, microseconds, from the engine's work.
fn price(s: &rp_mbx_render::FrameStats) -> u32 {
    let px = |n: u32, mpx: u32| n / mpx;
    s.blits * 6
        + px(s.px_copy, 32)
        + px(s.px_blend, 16)
        + px(s.px_text, 16)
        + px(s.px_dither, 16)
        + px(s.px_convert, 32)
}

/// The same frame's damage composed by the 3D core instead (R414's route
/// (a): the window's backdrop and its rows as two textures, blended in
/// the tile buffer and dithered on output), priced from run LIM on the
/// X51v (`docs/hw/2700g.md`, 16-bit target): ~16 us a render, each listed
/// 8 x 16 tile 5.20 us bare, a textured layer 5.6 more, a translucent
/// layer 5.18 more; the rows are a second, translucent *textured* layer,
/// whose own texture fetch LIM didn't separate, so the price is a range:
/// low 16.0 us a tile (the 5.18 taken to include it), high 21.6 (another
/// 5.6 for it). Then amendment P's copy of the area between the screens
/// (16-bit, 600 KiB in 5.0 ms: G20, ~61 Mpx/s). Microseconds, (low,
/// high); not built, so a price, never a measurement.
fn price_3d(frame: &Frame) -> (u32, u32) {
    let mut tiles = std::collections::BTreeSet::new();
    let mut px = 0u32;
    for r in frame.dirty() {
        px += u32::from(r.w) * u32::from(r.h);
        for ty in r.y / 16..r.bottom().div_ceil(16) {
            for tx in r.x / 8..r.right().div_ceil(8) {
                tiles.insert((tx, ty));
            }
        }
    }
    if tiles.is_empty() {
        return (0, 0);
    }
    let n = tiles.len() as u32;
    let copy = px * 10 / 610;
    (16 + n * 160 / 10 + copy, 16 + n * 216 / 10 + copy)
}

/// With `RP_MOTION_DETAIL` set, a frame's pixel work, one line (R414).
fn detail(l: &rp_mbx_render::FrameStats, frame: &Frame) {
    if std::env::var("RP_MOTION_DETAIL").is_ok() {
        let area: u32 = frame
            .dirty()
            .iter()
            .map(|r| u32::from(r.w) * u32::from(r.h))
            .sum();
        println!(
            "      damage {} rects {area} px; bg {} px; copy {} blend {} text {} dither {} convert {}; blits {}",
            frame.dirty().len(),
            l.background_px,
            l.px_copy,
            l.px_blend,
            l.px_text,
            l.px_dither,
            l.px_convert,
            l.blits
        );
    }
}

/// One motion: its name (and its frames' file names), the view it starts
/// on, and what starts it.
struct Scene {
    name: &'static str,
    file: &'static str,
    view: rp_app_calendar::View,
    start: Vec<Input>,
}

pub fn run(root: &std::path::Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let wall = crate::emu::today_wallpaper(&release)?;
    use rp_app_calendar::View;
    let strip_y = 36 + 76 + 6 + 30;
    let drag: Vec<Input> = std::iter::once(Input::PenDown { x: 400, y: strip_y })
        .chain((1..=10).map(|k| Input::PenMove {
            x: 400 - k * 24,
            y: strip_y,
        }))
        .chain(std::iter::once(Input::PenUp { x: 160, y: strip_y }))
        .collect();
    // Monday 1 January 2024's cell in the month (the app's tests hold it).
    let tap = |x, y| vec![Input::PenDown { x, y }, Input::PenUp { x, y }];
    let scenes = [
        Scene {
            name: "strip: drag a week left, release, settle (Day)",
            file: "strip",
            view: View::Day,
            start: drag,
        },
        Scene {
            name: "zoom D: Month into Day (the chosen day tapped)",
            file: "month-day",
            view: View::Month,
            start: tap(110, 189),
        },
        Scene {
            name: "zoom D: Day out to Month (the Month tab)",
            file: "day-month",
            view: View::Day,
            start: tap(416, 578),
        },
        Scene {
            name: "zoom D: Week into Day (the day's wide column)",
            file: "week-day",
            view: View::Week,
            start: tap(150, 140),
        },
    ];
    let out = root.join("target").join("motion-cost");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut worst_moving = 0;
    for sc in &scenes {
        let mem = model::memory();
        let mut gpu = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        gpu.set_pics(crate::emu::preview_pics());
        rp_today::show_gpu(&mut gpu, &wall, |_| {}, &mut rp_today::WallScratch::new());
        let mut shell =
            rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
        shell.use_backdrops(true);
        // The two lists the image keeps (the draw-list difference).
        shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
        crate::app_mockups::sample_week(&mut shell);
        shell.give_pics(crate::emu::preview_pics());
        let mut c = rp_app_calendar::Calendar::new(&crate::app_mockups::CALS, 19_723);
        c.show(sc.view);
        shell.open_program(Box::leak(Box::new(c)));
        let mut frame = Frame::new();
        let mut shown = None;
        let mut now = 1000u32;
        let mut shot = 0;
        let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| {
            crate::emu::backdrop(gpu, shell, &wall, None, &mut shown);
            shell.frame(&mut frame);
            gpu.draw(&frame);
            while !gpu.poll() {}
            // The screen as shown, kept (the frames the owner's pick names).
            let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
            let base = ((scadr & 0x7F_FFFF) * 16) as usize;
            let rgb: Vec<u8> = mem.borrow()[base..base + rp_mbx_render::SCREEN_BYTES]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| crate::emu::shown_565(u16::from_le_bytes(*p)))
                .collect();
            let _ = std::fs::write(
                out.join(format!("{}-{shot:02}.png", sc.file)),
                crate::ui_preview::png_rgb(480, 640, &rgb),
            );
            shot += 1;
            (price(&gpu.last), gpu.last.blits)
        };
        // Settled first (the whole screen once: not the motion's).
        for _ in 0..3 {
            shell.settle();
            draw(&mut shell, &mut gpu);
        }
        println!("{}:", sc.name);
        let mut moving = Vec::new();
        for &e in &sc.start {
            let _ = shell.input(e);
            now += 16;
            let _ = shell.tick(now);
            let (us, blits) = draw(&mut shell, &mut gpu);
            moving.push((us, blits));
        }
        // The motion's frames: a tick every 33 ms until nothing moves.
        for _ in 0..12 {
            now += 33;
            let _ = shell.tick(now);
            let (us, blits) = draw(&mut shell, &mut gpu);
            moving.push((us, blits));
        }
        let line: Vec<String> = moving
            .iter()
            .filter(|(us, _)| *us > 0)
            .map(|(us, b)| format!("{:.1} ms/{b}", f64::from(*us) / 1000.0))
            .collect();
        let worst = moving.iter().map(|m| m.0).max().unwrap_or(0);
        worst_moving = worst_moving.max(worst);
        println!("    frames (priced ms / blits): {}", line.join(", "));
        println!(
            "    worst {:.1} ms: {}",
            f64::from(worst) / 1000.0,
            if worst <= crate::lookcheck::BUDGET_US {
                "inside the 33 ms rule"
            } else if worst <= crate::lookcheck::WHOLE_SCREEN_US {
                "over 33 ms (a whole-screen change may take 45 once)"
            } else {
                "OVER the frame rule"
            }
        );
    }
    worst_moving = worst_moving.max(contacts_scroll(&wall)?);
    for (name, app) in [
        (
            "tasks: a list of 40 dragged up 300 px and flung (R414)",
            0u8,
        ),
        (
            "notes: the home's 23 sheets dragged up 300 px and flung (R414)",
            1,
        ),
        (
            "calendar: the agenda's days dragged up 300 px and flung (R414)",
            2,
        ),
    ] {
        worst_moving = worst_moving.max(list_scroll(&wall, name, app)?);
    }
    worst_moving = worst_moving.max(app_opens(&wall, &out)?);
    println!(
        "motion-cost: worst frame priced {:.1} ms (the price runs high: device times owed)",
        f64::from(worst_moving) / 1000.0
    );
    Ok(())
}

/// An app opening out of Today, and one app switched to from another (the
/// owner on the X51v, 2026-11-24: "when switching between apps the
/// transition animations seemed very slow and choppy"): each step of the
/// window growing (or coming over from the right edge) priced as drawn,
/// planes on as on the device. The worst frame priced.
fn app_opens(wall: &[u8], out: &std::path::Path) -> Result<u32, String> {
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::new(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut rp_today::WallScratch::new());
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.use_backdrops(true);
    shell.use_planes(true);
    shell.use_layers(true);
    shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
    crate::app_mockups::sample_week(&mut shell);
    crate::app_mockups::sample_tasks(&mut shell);
    shell.give_pics(crate::emu::preview_pics());
    let mut frame = Frame::new();
    let mut shown = None;
    let mut now = 1000u32;
    let mut shot = 0;
    let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>, file: &str| {
        crate::emu::backdrop(gpu, shell, wall, None, &mut shown);
        shell.frame(&mut frame);
        gpu.draw(&frame);
        while !gpu.poll() {}
        let _ = file;
        shot += 1;
        (price(&gpu.last), gpu.last.blits)
    };
    let _ = out;
    for _ in 0..3 {
        shell.settle();
        draw(&mut shell, &mut gpu, "today");
    }
    let mut worst_all = 0;
    let report = |name: &str, frames: &[(u32, u32)]| {
        let worst = frames.iter().map(|f| f.0).max().unwrap_or(0);
        let sum: u32 = frames.iter().map(|f| f.0).sum();
        let line: Vec<String> = frames
            .iter()
            .map(|(us, b)| format!("{:.1}/{b}", f64::from(*us) / 1000.0))
            .collect();
        println!("{name}:");
        println!(
            "    {} frames, priced ms/blits: {}",
            frames.len(),
            line.join(", ")
        );
        println!(
            "    worst {:.1} ms, all {:.0} ms: {}",
            f64::from(worst) / 1000.0,
            f64::from(sum) / 1000.0,
            if worst <= crate::lookcheck::BUDGET_US {
                "inside the 33 ms rule"
            } else {
                "OVER the 33 ms rule"
            }
        );
        worst
    };
    for (k, name) in [
        "app open: Calendar out of Today",
        "app switch: Tasks over Calendar",
    ]
    .into_iter()
    .enumerate()
    {
        if k == 0 {
            let c = rp_app_calendar::Calendar::new(&crate::app_mockups::CALS, 19_723);
            shell.open_program(Box::leak(Box::new(c)));
        } else {
            let mut t = rp_app_tasks::Tasks::new(&crate::app_mockups::LISTS);
            t.show(rp_app_tasks::View::Home);
            shell.open_program(Box::leak(Box::new(t)));
        }
        // A tick every 16 ms (the image's pace while something moves)
        // until the window is whole.
        let mut frames = Vec::new();
        for _ in 0..60 {
            now += 16;
            let _ = shell.tick(now);
            // (Its capture, steps and landing: R395.)
            let open = shell.opening_app();
            frames.push(draw(&mut shell, &mut gpu, name));
            if !open {
                break;
            }
        }
        worst_all = worst_all.max(report(name, &frames));
        for _ in 0..3 {
            now += 100;
            let _ = shell.tick(now);
            shell.settle();
            draw(&mut shell, &mut gpu, "settled");
        }
    }
    Ok(worst_all)
}

/// Contacts' list under the stylus (R414): sixty people, a drag up of
/// 300 px over ten moves, its lift flung, the fling's frames until it
/// stops; each priced. Drawn as the week strip is (the list's window
/// redrawn at its offset, the draw-list difference keeping the rest).
fn contacts_scroll(wall: &[u8]) -> Result<u32, String> {
    use rp_pim::store::{Kind, tag};
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::new(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut rp_today::WallScratch::new());
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.use_backdrops(true);
    shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
    crate::app_mockups::sample_week(&mut shell);
    if let Some(s) = shell.pim() {
        for k in 0..60u8 {
            let first = [b'A' + k % 26, b'a' + k / 26];
            let last = [b'A' + ((u16::from(k) * 7) % 26) as u8, b'k'];
            let _ = s.put(
                Kind::Contact,
                None,
                &[
                    (tag::FIRST, &first),
                    (tag::LAST, &last),
                    (tag::MOBILE, b"+12065550142"),
                    (tag::COMPANY, b"RetroPane Test"),
                ],
            );
        }
    }
    shell.give_pics(crate::emu::preview_pics());
    shell.open_program(Box::leak(Box::new(rp_app_contacts::Contacts::new())));
    let mut frame = Frame::new();
    let mut shown = None;
    let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| {
        crate::emu::backdrop(gpu, shell, wall, None, &mut shown);
        shell.frame(&mut frame);
        gpu.draw(&frame);
        while !gpu.poll() {}
        detail(&gpu.last, &frame);
        (price(&gpu.last), gpu.last.blits, price_3d(&frame))
    };
    for _ in 0..3 {
        shell.settle();
        draw(&mut shell, &mut gpu);
    }
    let mut now = 1000u32;
    let mut frames = Vec::new();
    let mut steps = vec![Input::PenDown { x: 200, y: 500 }];
    steps.extend((1..=10).map(|k| Input::PenMove {
        x: 200,
        y: 500 - k * 30,
    }));
    steps.push(Input::PenUp { x: 200, y: 200 });
    for e in steps {
        let _ = shell.input(e);
        now += 16;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    for _ in 0..30 {
        now += 33;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    let line: Vec<String> = frames
        .iter()
        .filter(|(us, _, _)| *us > 0)
        .map(|(us, b, _)| format!("{:.1} ms/{b}", f64::from(*us) / 1000.0))
        .collect();
    let worst = frames.iter().map(|m| m.0).max().unwrap_or(0);
    println!("contacts: the list dragged up 300 px and flung (R414):");
    println!("    frames (priced ms / blits): {}", line.join(", "));
    println!(
        "    worst {:.1} ms: {}",
        f64::from(worst) / 1000.0,
        if worst <= crate::lookcheck::BUDGET_US {
            "inside the 33 ms rule"
        } else {
            "OVER the 33 ms rule"
        }
    );
    print_3d(&frames);
    Ok(worst)
}

/// Another app's list dragged and flung (R414), as Contacts' is priced:
/// 0 Tasks' Today list, 1 Notes' home, 2 Calendar's agenda.
fn list_scroll(wall: &[u8], name: &str, app: u8) -> Result<u32, String> {
    use rp_pim::store::{Kind, tag};
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::new(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(crate::emu::preview_pics());
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut rp_today::WallScratch::new());
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.use_backdrops(true);
    shell.keep_lists(vec![0u32; rp_shell::SHOWN_WORDS].leak());
    crate::app_mockups::sample_week(&mut shell);
    let today = 19_723i32;
    if let Some(s) = shell.pim() {
        for k in 0..40u32 {
            let title = format!("Kit item {k}");
            match app {
                0 => {
                    let due = (today as u32).to_le_bytes();
                    let _ = s.put(
                        Kind::Task,
                        None,
                        &[(tag::TITLE, title.as_bytes()), (tag::DUE, &due)],
                    );
                }
                1 if k < 23 => {
                    let text = format!(
                        "Kit note {k}
A line of it
Another"
                    );
                    let _ = s.put(Kind::Note, None, &[(tag::TEXT, text.as_bytes())]);
                }
                2 => {
                    let at = (rp_pim::date::start_of(today + (k / 2) as i32) + 9 * 60 + k * 30)
                        .to_le_bytes();
                    let _ = s.put(
                        Kind::Appointment,
                        None,
                        &[
                            (tag::TITLE, title.as_bytes()),
                            (tag::START, &at),
                            (tag::MINUTES, &30u32.to_le_bytes()),
                        ],
                    );
                }
                _ => {}
            }
        }
    }
    shell.give_pics(crate::emu::preview_pics());
    match app {
        0 => {
            let mut t = rp_app_tasks::Tasks::new(&crate::app_mockups::LISTS);
            t.show(rp_app_tasks::View::List(None));
            shell.open_program(Box::leak(Box::new(t)));
        }
        1 => shell.open_program(Box::leak(Box::new(rp_app_notes::Notes::new(&[])))),
        _ => {
            let mut c = rp_app_calendar::Calendar::new(&crate::app_mockups::CALS, today);
            c.show(rp_app_calendar::View::Agenda);
            shell.open_program(Box::leak(Box::new(c)));
        }
    }
    let mut frame = Frame::new();
    let mut shown = None;
    let mut draw = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| {
        crate::emu::backdrop(gpu, shell, wall, None, &mut shown);
        shell.frame(&mut frame);
        gpu.draw(&frame);
        while !gpu.poll() {}
        detail(&gpu.last, &frame);
        (price(&gpu.last), gpu.last.blits, price_3d(&frame))
    };
    for _ in 0..3 {
        shell.settle();
        draw(&mut shell, &mut gpu);
    }
    let mut now = 1000u32;
    let mut frames = Vec::new();
    let mut steps = vec![Input::PenDown { x: 200, y: 500 }];
    steps.extend((1..=10).map(|k| Input::PenMove {
        x: 200,
        y: 500 - k * 30,
    }));
    steps.push(Input::PenUp { x: 200, y: 200 });
    for e in steps {
        let _ = shell.input(e);
        now += 16;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    for _ in 0..30 {
        now += 33;
        let _ = shell.tick(now);
        frames.push(draw(&mut shell, &mut gpu));
    }
    let moving: Vec<&(u32, u32, (u32, u32))> =
        frames.iter().filter(|(us, _, _)| *us > 1000).collect();
    let line: Vec<String> = moving
        .iter()
        .map(|(us, b, _)| format!("{:.1}/{b}", f64::from(*us) / 1000.0))
        .collect();
    let worst = frames.iter().map(|m| m.0).max().unwrap_or(0);
    let median = {
        let mut v: Vec<u32> = moving.iter().map(|m| m.0).collect();
        v.sort_unstable();
        v.get(v.len() / 2).copied().unwrap_or(0)
    };
    println!("{name}:");
    println!(
        "    {} moving frames, priced ms/blits: {}",
        moving.len(),
        line.join(", ")
    );
    println!(
        "    median {:.1} ms (~{} fps), worst {:.1} ms: {}",
        f64::from(median) / 1000.0,
        1_000_000u32.checked_div(median).unwrap_or(0),
        f64::from(worst) / 1000.0,
        if worst <= crate::lookcheck::BUDGET_US {
            "inside the 33 ms rule"
        } else {
            "OVER the 33 ms rule"
        }
    );
    print_3d(&frames);
    Ok(worst)
}

/// The moving frames' 3D-core price ([`price_3d`]): median and worst, low
/// and high.
fn print_3d(frames: &[(u32, u32, (u32, u32))]) {
    let mut lo: Vec<u32> = frames
        .iter()
        .filter(|f| f.0 > 1000)
        .map(|f| f.2.0)
        .collect();
    let mut hi: Vec<u32> = frames
        .iter()
        .filter(|f| f.0 > 1000)
        .map(|f| f.2.1)
        .collect();
    lo.sort_unstable();
    hi.sort_unstable();
    let mid = |v: &[u32]| v.get(v.len() / 2).copied().unwrap_or(0);
    let ms = |us: u32| f64::from(us) / 1000.0;
    let fps = |us: u32| 1_000_000u32.checked_div(us).unwrap_or(0);
    println!(
        "    3D core instead (priced from run LIM, not built): median {:.1}-{:.1} ms (~{}-{} fps), worst {:.1}-{:.1} ms",
        ms(mid(&lo)),
        ms(mid(&hi)),
        fps(mid(&hi)),
        fps(mid(&lo)),
        ms(lo.last().copied().unwrap_or(0)),
        ms(hi.last().copied().unwrap_or(0)),
    );
}
