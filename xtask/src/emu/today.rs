//! The Today screen's emulator checks and previews: its screens drawn on the PC, the replays, the steps and the watch (emu-today, ui-preview's helpers).

#[allow(clippy::wildcard_imports)]
use super::*;

/// The wallpaper rp-today was built with: its build script's output, the
/// newest `wallpaper.yuv` under the release build folder in an `rp-today`
/// folder (Cargo's layout is `build/rp-today-<hash>/out` or, newer,
/// `build/rp-today/<hash>/out`: both are searched).
pub(crate) fn today_wallpaper(release: &Path) -> Result<Vec<u8>, String> {
    today_output(release, "wallpaper.yuv")
}

/// The radar map's layers rp-today was built with (`radar.zz`: the canned
/// relay's map), unpacked as the image unpacks them, or `None` if it isn't
/// there.
pub(crate) fn today_map(release: &Path) -> Option<Vec<u8>> {
    let packed = today_output(release, "radar.zz").ok()?;
    let mut map = vec![0u8; rp_weather::maplayers::BYTES];
    rp_weather::maplayers::unpack(&packed, &mut map).ok()?;
    Some(map)
}

/// The newest `name` among rp-today's build outputs.
pub(crate) fn today_output(release: &Path, name: &str) -> Result<Vec<u8>, String> {
    fn find(dir: &Path, depth: u32, in_today: bool, name: &str, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.filter_map(Result::ok) {
            let p = e.path();
            let today = in_today || e.file_name().to_string_lossy().starts_with("rp-today");
            if p.is_dir() && depth > 0 {
                find(&p, depth - 1, today, name, out);
            } else if today && e.file_name() == name {
                out.push(p);
            }
        }
    }
    let mut found = Vec::new();
    find(&release.join("build"), 4, false, name, &mut found);
    let newest = found
        .into_iter()
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        .ok_or_else(|| format!("today: no {name} from rp-today's build"))?;
    std::fs::read(&newest).map_err(|e| format!("{}: {e}", newest.display()))
}

/// What rp-today should show: the same set-up (`rp_today::show_gpu`),
/// shell and GPU renderer (ADR-0023) as the image, on the Rust model of
/// the 2D engine, frame after frame; the emulator's own model of the
/// engine must draw the same pictures. `steps` are applied between
/// screens; the first screen is before any. The clock's time is
/// arbitrary: the check masks it. `settle` ends any movement before each
/// picture (the preview's pictures show pages in place; the emulator check
/// keeps the image's own timing). `alerts` is an alerts answer as the
/// relay brings it (the previews'; the emulator's image has no relay).
/// `prepare` sets the shell up further before the first screen (the
/// organiser apps' memory and records).
/// Texts drawn past what holds them, one a screen drawn
/// ([`rp_app::kit::clipped_text`], R469): ui-preview reports them.
pub(crate) static CLIPPED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// Each screen [`today_screens`] drew with a translucent fill or gradient
/// over a panel before it (`Frame::fill_through_panel`, R487): the
/// command, which shows the wallpaper through the panel.
pub(crate) static THROUGH: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// For each screen [`today_screens`] drew since this was last emptied: the
/// lit backdrop's pieces of its moving list, were the 3D core to compose
/// it (R536; none without a list it would).
pub(crate) static GLASS: std::sync::Mutex<Vec<Vec<rp_graphics::compose::Piece>>> =
    std::sync::Mutex::new(Vec::new());

pub(crate) fn today_screens(
    wall: &[u8],
    map: Option<&[u8]>,
    steps: &[rp_shell::Input],
    settle: bool,
    alerts: Option<&[u8]>,
    prepare: &dyn Fn(&mut rp_shell::Shell),
) -> Vec<Vec<u8>> {
    use rp_draw::{Frame, Renderer};
    use rp_mbx_render::model::{self, Bus, Mem};
    use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};

    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(preview_pics());
    let mut scratch = rp_today::WallScratch::new();
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), today_icons(), true);
    rp_today::keep_graph(&mut shell, preview_pics(), &mut None);
    // As the image: the glass follows what the wallpaper needs (R901).
    shell.set_wall(scratch.found());
    shell.set_dials(today_dials());
    shell.set_time(preview_clock(rp_shell::Time {
        hour: 12,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    }));
    if let Some(a) = alerts {
        shell.set_alerts_from_nws(a);
        // The previews' station too (the relay's canned Tempest shape).
        shell.set_station_from_tempest(PREVIEW_STATION);
        shell.set_history_from_tempest(preview_history().as_bytes());
    }
    // As the image: the windows' backdrops painted (it has the picture).
    shell.use_backdrops(true);
    prepare(&mut shell);
    let mut frame = Frame::new();
    let mut screens = Vec::new();
    let mut shown = None;
    let mut painted = None;
    let mut chart_painted = None;
    // The window backdrop painted last.
    let mut window: Option<rp_app::aurora::Backdrop> = None;
    for step in std::iter::once(None).chain(steps.iter().map(Some)) {
        if let Some(&e) = step
            && let rp_shell::Action::OpenProgram(n) = shell.input(e)
            && let Some(p) =
                model_program(n, shell.today_days(), shell.take_intent(), shell.system())
        {
            shell.open_program(p);
        }
        if settle {
            shell.settle();
        }
        preview_net(&mut shell);
        // A chart opened: its line painted into its own picture, as the
        // image does.
        rp_today::keep_graph(&mut shell, preview_pics(), &mut painted);
        rp_today::keep_chart(&mut shell, preview_pics(), &mut chart_painted);
        backdrop(&mut gpu, &shell, wall, map, &mut shown);
        shell.frame(&mut frame);
        if let Some((ink, within, text)) = rp_app::kit::clipped_text(&frame) {
            CLIPPED.lock().unwrap().push(format!(
                "\"{}\" at {:?} past {:?}",
                String::from_utf8_lossy(text),
                ink,
                within
            ));
        }
        // R1060: a frame past its room draws without its last commands (a
        // key's marks, the softkeys), with no other word of it here
        let n = frame.cmds().count();
        if frame.overflowed() || n > rp_draw::MAX_CMDS * 15 / 16 {
            CLIPPED.lock().unwrap().push(format!(
                "the page: {n} commands of the {} a frame holds, some may be missing",
                rp_draw::MAX_CMDS
            ));
        }
        // R726: a word a key drawn after it partly covers
        if let Some((ink, key, text)) = rp_app::kit::covered_text(&frame) {
            CLIPPED.lock().unwrap().push(format!(
                "\"{}\" at {:?} under a key at {:?}",
                String::from_utf8_lossy(text),
                ink,
                key
            ));
        }
        if let Some(i) = frame.fill_through_panel() {
            THROUGH
                .lock()
                .unwrap()
                .push(format!("{:?}", frame.cmds_clipped().nth(i).map(|(c, _)| c)));
        }
        window_backdrop(&mut gpu, &mem, &shell, &frame, &mut window);
        // The lit backdrop's pieces under the Aero panels of a list the
        // image's 3D core composes (R536): where its screen may be a step
        // from this 2D picture (`Piece::slack`).
        {
            use rp_graphics::compose::{LITS, Piece, eligible, lit_pieces};
            let mut ps = [Piece::default(); LITS];
            let area = eligible(&frame).ok().map(|(_, _, area)| area);
            let n = area
                .and_then(|area| lit_pieces(&frame, area, &mut ps).ok())
                .unwrap_or(0);
            let mut ps = ps[..n].to_vec();
            // With glass in it, the list's whole area a step too (what
            // is see-through between the cards: `Piece::whole`).
            if let Some(a) = area.filter(|_| n > 0) {
                ps.push(Piece::whole(a));
            }
            GLASS.lock().unwrap().push(ps);
        }
        rp_today::frost_look(&mut gpu, &mut scratch, shell.streaks());
        gpu.draw(&frame);
        while !gpu.poll() {}
        let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        let base = ((scadr & 0x7F_FFFF) * 16) as usize;
        let m = mem.borrow();
        let out = m[base..base + SCREEN_BYTES]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| shown_565(u16::from_le_bytes(*p)))
            .collect();
        screens.push(out);
    }
    screens
}

/// The window's backdrop in the model, as the image has it (every model
/// path that draws a frame calls this before the draw, so no path is left
/// on the old look: 2026-11-14, the plane path's model compared the X51v's
/// backdrop against none): painted into the model's pool when the screen
/// up wants another than `painted`, and given to the renderer.
pub(crate) fn window_backdrop(
    gpu: &mut rp_mbx_render::Mbx2dRenderer<rp_mbx_render::model::Bus, rp_mbx_render::model::Mem>,
    mem: &rp_mbx_render::model::Shared,
    shell: &rp_shell::Shell,
    frame: &rp_draw::Frame,
    painted: &mut Option<rp_app::aurora::Backdrop>,
) {
    if frame.floor_picture() {
        paint_window_backdrop(gpu, mem, shell.backdrop_key(), painted);
    }
}

/// The window's backdrop `want` painted into the model's pool and given to
/// the renderer, unless it is `painted` already ([`window_backdrop`]; a
/// recording's replay, `crate::capture`, from its events).
pub(crate) fn paint_window_backdrop(
    gpu: &mut rp_mbx_render::Mbx2dRenderer<rp_mbx_render::model::Bus, rp_mbx_render::model::Mem>,
    mem: &rp_mbx_render::model::Shared,
    want: Option<rp_app::aurora::Backdrop>,
    painted: &mut Option<rp_app::aurora::Backdrop>,
) {
    // LegacySync's, the one its recordings replay through (R554).
    rp_legacysync::capture::paint_window_backdrop(gpu, mem, want, painted);
}

/// App program `n` as the image's entry opens it (`rp_today::program`'s
/// order): the PC's model of a loaded program.
pub(crate) fn model_program(
    n: u8,
    today: i32,
    intent: u8,
    sys: rp_app::system::System,
) -> Option<&'static mut dyn rp_app::Program> {
    Some(match n {
        0 => Box::leak(Box::new(rp_app_calendar::opened(today))),
        1 => Box::leak(Box::new(rp_app_contacts::opened(today))),
        2 => Box::leak(Box::new(rp_app_tasks::opened(today))),
        3 => Box::leak(Box::new(rp_app_notes::opened_for(today, intent))),
        4 => Box::leak(Box::new(rp_app_calculator::opened(today))),
        // (As the image's entries make them: from the shell's settings.)
        5 if intent == rp_app::INTENT_WALLPAPER => Box::leak(Box::new(
            rp_app_settings::Settings::at(today, sys, rp_app_settings::Page::Wallpaper),
        )),
        5 => Box::leak(Box::new(rp_app_settings::Settings::new(today, sys))),
        6 => Box::leak(Box::new(rp_app_home::Pages::opened(sys, intent))),
        _ => return None,
    })
}

/// The organiser apps' memory with an empty store, as the image has it on
/// a card with no records yet.
pub(crate) fn empty_organiser(shell: &mut rp_shell::Shell) {
    shell.give_apps(vec![0u8; rp_shell::apps::MEMORY].leak());
    if let Some(s) = shell.pim() {
        s.load_start(None);
    }
    shell.pim_loaded();
}

/// Hourly as the X51v shows it on the plane path (the preview's device
/// shot): screen 0 the app's chrome through the 2D engine model, the page
/// the CPU's picture (bands of the page, Hourly's graph its one picture,
/// out to ARGB4444 dithered as the image writes it) blended over it in the
/// page's window, at rest (ARGB8888, as the image writes its pages).
pub(crate) fn today_hourly_on_planes(wall: &[u8], icons: Option<rp_shell::Icons>) -> Vec<u8> {
    today_page_on_planes(wall, icons, 1, Some(NWS_ALERTS))
}

/// Weather's page `tab` as the X51v shows it on the plane path: the app's
/// chrome on screen 0 and the page's picture blended over it, Hourly's at
/// ARGB8888 with its graph picture, the others at ARGB4444
/// dithered (the image's `build_page`). `alerts`: the NWS answer the
/// header shows (the previews' canned one), or none (the image with no
/// link, as emu-today runs it).
pub(crate) fn today_page_on_planes(
    wall: &[u8],
    icons: Option<rp_shell::Icons>,
    tab: u8,
    alerts: Option<&[u8]>,
) -> Vec<u8> {
    use rp_draw::{Frame, Renderer};
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    use rp_mbx_render::model::{self, Bus, Mem};
    use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};

    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(preview_pics());
    let mut scratch = rp_today::WallScratch::new();
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
    // The caller's set, else the image's (the previews' store holds one
    // set at a time: making the image's would give the caller's back).
    let icons = icons.unwrap_or_else(today_icons);
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), icons, true);
    rp_today::keep_graph(&mut shell, preview_pics(), &mut None);
    shell.set_dials(today_dials());
    shell.set_time(preview_clock(rp_shell::Time {
        hour: 12,
        minute: 0,
        weekday: 0,
        day: 1,
        month: 1,
    }));
    shell.use_planes(true);
    shell.use_backdrops(true);
    if let Some(a) = alerts {
        shell.set_alerts_from_nws(a);
    }
    let right = core::iter::repeat_n(rp_shell::Input::Key(rp_shell::Key::Right), usize::from(tab));
    for e in [
        rp_shell::Input::PenDown { x: 240, y: 150 },
        rp_shell::Input::PenUp { x: 240, y: 150 },
    ]
    .into_iter()
    .chain(right)
    {
        shell.input(e);
        shell.settle();
    }
    let mut frame = Frame::new();
    shell.frame(&mut frame);
    window_backdrop(&mut gpu, &mem, &shell, &frame, &mut None);
    rp_today::frost_look(&mut gpu, &mut scratch, shell.streaks());
    gpu.draw(&frame);
    while !gpu.poll() {}
    let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
    let base = ((scadr & 0x7F_FFFF) * 16) as usize;
    let mut out: Vec<u8> = {
        let m = mem.borrow();
        m[base..base + SCREEN_BYTES]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| shown_565(u16::from_le_bytes(*p)))
            .collect()
    };
    // The page's picture, as the image builds it.
    let rows = u32::from(rp_shell::picture_rows(tab));
    let mut px = vec![0u32; 480 * rows as usize];
    let mut plane = vec![0u8; 480 * 4 * rows as usize];
    let mut converted = None;
    {
        let mut cpu = CpuRenderer::new(
            Layer::new(&mut px, 480, rows, 480).expect("the layer"),
            &mut plane,
            480 * 4,
            PlaneFormat::Argb8888,
        );
        cpu.set_pics(preview_pics());
        // The window glass lit by the streaks, as the image draws it when
        // its lit backdrop copy has room (R509; shell/today main.rs).
        cpu.set_streaks(Some(
            i32::from(rp_shell::weather_app::PAGE.y) - i32::from(rp_shell::LAYER_MARGIN),
        ));
        let mut f = Frame::new();
        let mut top = 0u16;
        while u32::from(top) < rows {
            let n = rp_today::PAGE_BAND.min(rows as u16 - top);
            shell.page_band(tab, &mut f, top, n);
            let _ = cpu.draw(&f);
            top += n;
        }
        if tab != 1 {
            // To the panel's ARGB4444, dithered, as the image sends it;
            // back to 8888 (each nibble repeated) for the blend below.
            let mut wide = vec![0u8; 480 * 4 * rows as usize];
            let mut half = [0u8; 480 * 2];
            for y in 0..rows {
                let r = rp_gfx::Rect::new(0, y, 480, 1);
                let _ = rp_gfx::layer::flush(
                    &cpu.layer().view(),
                    PlaneFormat::Argb4444Dithered,
                    &mut half,
                    0,
                    &[r],
                );
                for (x, q) in half.as_chunks::<2>().0.iter().enumerate() {
                    let v = u16::from_le_bytes(*q);
                    let n4 = |s: u16| u32::from((v >> s) & 15) * 17;
                    let w = n4(12) << 24 | n4(8) << 16 | n4(4) << 8 | n4(0);
                    let at = (y as usize * 480 + x) * 4;
                    wide[at..at + 4].copy_from_slice(&w.to_le_bytes());
                }
            }
            converted = Some(wide);
        }
    }
    if let Some(wide) = converted {
        plane = wide;
    }
    // Over screen 0 in the page's window (at rest: row LAYER_MARGIN at its
    // top), each 4444 pixel by its alpha.
    let v = shell.page_layer().expect("the page on the layer");
    for y in 0..usize::from(v.win.h) {
        for x in 0..usize::from(v.win.w) {
            let at = (usize::from(v.row) + y) * 480 * 4 + (usize::from(v.win.x) + x) * 4;
            let p = u32::from_le_bytes([plane[at], plane[at + 1], plane[at + 2], plane[at + 3]]);
            let a = p >> 24;
            let c = [(p >> 16) & 255, (p >> 8) & 255, p & 255];
            let o = ((usize::from(v.win.y) + y) * 480 + usize::from(v.win.x) + x) * 3;
            for k in 0..3 {
                let d = u32::from(out[o + k]);
                // The emulator's mix (intel-2700g.c's planes), rounded.
                out[o + k] = ((c[k] * a + d * (255 - a) + 127) / 255) as u8;
            }
        }
    }
    out
}

/// The movement after the last of `steps` (the others applied and settled):
/// a screen every `every_ms` from the moment of that input, `n` of them,
/// through the same set-up, shell and 2D engine model as [`today_screens`].
/// For the preview's moving pictures; the device runs the same frames.
pub(crate) fn today_motion(
    wall: &[u8],
    map: Option<&[u8]>,
    steps: &[rp_shell::Input],
    every_ms: u32,
    n: u32,
) -> Vec<Vec<u8>> {
    today_live(
        wall,
        map,
        rp_shell::Motion::Stagger,
        steps,
        &[],
        every_ms,
        n,
    )
}

/// The movement of a live stroke: `setup` applied and settled, then each
/// of `live` one `every_ms` after the other (the pen's samples, a frame
/// after each), then `n` more frames as it moves by itself (a fling, a
/// rebound, an entrance); pages arrive as `motion`. With `live` empty,
/// the last of `setup` starts the movement.
/// What the display shows while Reveal's video window grows: `today`
/// (RGB, 480 x 640) around the window, `app` inside it in place (the
/// shell's `reveal_window`; R469: the app held still in it). Unchanged
/// without both.
pub(crate) fn reveal_over(
    today: Option<&[u8]>,
    app: Vec<u8>,
    window: Option<rp_draw::Rect>,
) -> Vec<u8> {
    let (Some(today), Some(r)) = (today, window) else {
        return app;
    };
    let mut out = today.to_vec();
    for y in r.y..r.bottom().min(640) {
        let (x0, x1) = (usize::from(r.x), usize::from(r.right().min(480)));
        let (d, s) = (
            (usize::from(y) * 480 + x0) * 3,
            (usize::from(y) * 480 + x0) * 3,
        );
        out[d..d + (x1 - x0) * 3].copy_from_slice(&app[s..s + (x1 - x0) * 3]);
    }
    out
}

/// The light look in `style` at `hour` (noon the light look, night the
/// dark; the pick, 2026-11-01): the Today screen with a rainy living sky,
/// the Weather app's Now page with a station live, and its settings, as
/// the image draws them.
pub(crate) fn today_light(wall: &[u8], style: rp_shell::LightStyle, hour: u8) -> [Vec<u8>; 3] {
    use rp_draw::{Frame, Renderer};
    use rp_mbx_render::model::{self, Bus, Mem};
    use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};

    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(preview_pics());
    let mut scratch = rp_today::WallScratch::new();
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), today_icons(), true);
    shell.set_dials(today_dials());
    shell.set_time(rp_shell::Time {
        hour,
        minute: 0,
        weekday: 6,
        day: 1,
        month: 11,
    });
    shell.set_light_style(style);
    shell.set_station_from_tempest(PREVIEW_STATION);
    let mut wx = *shell.forecast();
    wx.now.sky.wmo = 63;
    wx.now.sky.cover = 90;
    shell.set_forecast(wx);
    shell.preview_sky(true);
    let mut frame = Frame::new();
    let mut shot = |shell: &mut rp_shell::Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| {
        shell.frame(&mut frame);
        rp_today::frost_look(gpu, &mut scratch, shell.streaks());
        gpu.draw(&frame);
        while !gpu.poll() {}
        let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        let base = ((scadr & 0x7F_FFFF) * 16) as usize;
        let m = mem.borrow();
        m[base..base + SCREEN_BYTES]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| shown_565(u16::from_le_bytes(*p)))
            .collect::<Vec<u8>>()
    };
    for k in 0..90 {
        shell.tick(10_000 + k * rp_shell::sky::STEP_MS);
    }
    let today = shot(&mut shell, &mut gpu);
    shell.input(rp_shell::Input::PenDown { x: 240, y: 150 });
    shell.input(rp_shell::Input::PenUp { x: 240, y: 150 });
    shell.settle();
    let now = shot(&mut shell, &mut gpu);
    shell.input(rp_shell::Input::PenDown { x: 400, y: 620 });
    shell.input(rp_shell::Input::PenUp { x: 400, y: 620 });
    // Menu opens the band's menu (R469); its Settings row.
    let n = shell.weather_actions().1;
    let r = shell.rect_of(rp_shell::Target::MoreItem(n));
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    shell.input(rp_shell::Input::PenDown { x, y });
    shell.input(rp_shell::Input::PenUp { x, y });
    shell.settle();
    let settings = shot(&mut shell, &mut gpu);
    [today, now, settings]
}

/// For panel mock-ups: the Today screen's and the Now page's words and
/// pictures alone (no panels, no wallpaper) as an RGBA layer, by the CPU
/// renderer the device's 2D path is held to, in the light look or the dark;
/// and the wallpaper alone. Each [480 x 640 x 4] (RGBA), the wallpaper RGB.
pub(crate) fn panel_mock_layers(wall: &[u8], light: bool) -> (Vec<u8>, [Vec<u8>; 2]) {
    use rp_draw::{Frame, Renderer};
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_mbx_render::model::{self, Bus, Mem};
    use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};

    // The wallpaper alone, through the 2D model.
    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(preview_pics());
    let mut scratch = rp_today::WallScratch::new();
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
    rp_today::frost_look(&mut gpu, &mut scratch, rp_draw::frost::Streaks::of(light));
    let mut frame = Frame::new();
    frame.damage(rp_draw::Rect::new(0, 0, 480, 640));
    gpu.draw(&frame);
    while !gpu.poll() {}
    let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
    let base = ((scadr & 0x7F_FFFF) * 16) as usize;
    let wall_rgb: Vec<u8> = mem.borrow()[base..base + SCREEN_BYTES]
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|p| shown_565(u16::from_le_bytes(*p)))
        .collect();
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), today_icons(), true);
    shell.set_time(rp_shell::Time {
        hour: if light { 12 } else { 22 },
        minute: 0,
        weekday: 6,
        day: 1,
        month: 11,
    });
    shell.set_station_from_tempest(PREVIEW_STATION);
    shell.preview_panels_off(true);
    let layer = |shell: &mut rp_shell::Shell| -> Vec<u8> {
        let mut px = vec![0u32; 480 * 640];
        let mut plane = vec![0u8; 480 * 4 * 640];
        {
            let mut cpu = rp_gfx::render::CpuRenderer::new(
                Layer::new(&mut px, 480, 640, 480).expect("the layer"),
                &mut plane,
                480 * 4,
                PlaneFormat::Argb8888,
            );
            cpu.set_pics(preview_pics());
            let mut f = Frame::new();
            shell.redraw_all();
            shell.frame(&mut f);
            let _ = cpu.draw(&f);
        }
        // BGRA to RGBA.
        plane
            .chunks(4)
            .flat_map(|c| [c[2], c[1], c[0], c[3]])
            .collect()
    };
    let today = layer(&mut shell);
    shell.input(rp_shell::Input::PenDown { x: 240, y: 150 });
    shell.input(rp_shell::Input::PenUp { x: 240, y: 150 });
    shell.settle();
    let now = layer(&mut shell);
    (wall_rgb, [today, now])
}

/// The living sky on the Today screen (W6, `rp_shell::sky`): `n` frames
/// `every_ms` apart with the sample forecast's sky set to `wmo` (cloud
/// cover `cover` %, wind `kmh10` from `from` degrees), as the image draws
/// it with a real forecast.
pub(crate) fn today_sky(
    wall: &[u8],
    (wmo, cover, kmh10, from): (u8, u8, u16, u16),
    hour: u8,
    every_ms: u32,
    n: u32,
) -> Vec<Vec<u8>> {
    use rp_draw::{Frame, Renderer};
    use rp_mbx_render::model::{self, Bus, Mem};
    use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};

    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(preview_pics());
    let mut scratch = rp_today::WallScratch::new();
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), today_icons(), true);
    shell.set_time(rp_shell::Time {
        hour,
        minute: 0,
        weekday: 3,
        day: 30,
        month: 10,
    });
    let mut wx = *shell.forecast();
    wx.now.sky.wmo = wmo;
    wx.now.sky.cover = cover;
    wx.now.sky.wind = kmh10;
    wx.now.wind_from = from;
    shell.set_forecast(wx);
    shell.preview_sky(true);
    let mut frame = Frame::new();
    let mut frames = Vec::new();
    for k in 0..n {
        shell.tick(10_000 + k * every_ms);
        shell.frame(&mut frame);
        rp_today::frost_look(&mut gpu, &mut scratch, shell.streaks());
        gpu.draw(&frame);
        while !gpu.poll() {}
        let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        let base = ((scadr & 0x7F_FFFF) * 16) as usize;
        let m = mem.borrow();
        frames.push(
            m[base..base + SCREEN_BYTES]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| shown_565(u16::from_le_bytes(*p)))
                .collect::<Vec<u8>>(),
        );
    }
    frames
}

pub(crate) fn today_live(
    wall: &[u8],
    map: Option<&[u8]>,
    motion: rp_shell::Motion,
    setup: &[rp_shell::Input],
    live: &[rp_shell::Input],
    every_ms: u32,
    n: u32,
) -> Vec<Vec<u8>> {
    let steps = setup;
    use rp_draw::{Frame, Renderer};
    use rp_mbx_render::model::{self, Bus, Mem};
    use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};

    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(preview_pics());
    let mut scratch = rp_today::WallScratch::new();
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
    let mut shell = rp_shell::Shell::new(rp_today::shell_fonts(), today_icons(), true);
    rp_today::keep_graph(&mut shell, preview_pics(), &mut None);
    shell.set_dials(today_dials());
    shell.set_time(preview_clock(rp_shell::Time {
        hour: 12,
        minute: 0,
        weekday: 3,
        day: 30,
        month: 10,
    }));
    let mut frame = Frame::new();
    let mut shown = None;
    let mut show = |shell: &mut rp_shell::Shell| {
        backdrop(&mut gpu, shell, wall, map, &mut shown);
        shell.frame(&mut frame);
        rp_today::frost_look(&mut gpu, &mut scratch, shell.streaks());
        gpu.draw(&frame);
        while !gpu.poll() {}
        let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        let base = ((scadr & 0x7F_FFFF) * 16) as usize;
        let m = mem.borrow();
        m[base..base + SCREEN_BYTES]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| shown_565(u16::from_le_bytes(*p)))
            .collect::<Vec<u8>>()
    };
    shell.set_motion(motion);
    let t0 = 10_000;
    shell.tick(t0);
    let (before, last) = if live.is_empty() {
        let Some((last, before)) = steps.split_last() else {
            return vec![show(&mut shell)];
        };
        (before, Some(*last))
    } else {
        (steps, None)
    };
    for &e in before {
        shell.input(e);
        shell.settle();
        show(&mut shell);
    }
    let mut frames = Vec::new();
    let mut t = t0;
    // Reveal's look on the plane path: the app's picture shown through a
    // growing window over the Today screen (sheet weather-gpu-movement.md),
    // composed here from the Today frame and the app's frames.
    let today = (motion == rp_shell::Motion::Reveal).then(|| show(&mut shell));
    if let Some(e) = last {
        shell.input(e);
    }
    for &e in live {
        t += every_ms;
        shell.tick(t);
        shell.input(e);
        let rgb = show(&mut shell);
        frames.push(reveal_over(today.as_deref(), rgb, shell.reveal_window()));
    }
    for k in 0..n {
        shell.tick(t + k * every_ms);
        let rgb = show(&mut shell);
        frames.push(reveal_over(today.as_deref(), rgb, shell.reveal_window()));
    }
    frames
}

thread_local! {
    /// The previews' picture store (`rp_draw::pics`): a slot for every
    /// condition at every size and Hourly's graph, made once a thread and kept (the renderers
    /// hold it for good, as the image's do). It holds one set at a time:
    /// [`preview_set`] gives the last one back.
    pub(crate) static PREVIEW_PICS: &'static rp_draw::pics::Pics<'static> = {
        // The shell's pictures: the previews make every icon at every
        // size (the image makes those on screen), so their classes are
        // roomier here; the big pictures' slots are the device's shape
        // (250 x 176: square, a short big picture took the graph's slot).
        let mut classes: Vec<(u16, u16, u8)> = rp_shell::Size::ALL
            .iter()
            .map(|&z| {
                let h = if z == rp_shell::Size::Hero { rp_shell::HERO_PIC_H } else { z.side() };
                (z.side(), h, 22)
            })
            .collect();
        let (gw, gh) = rp_shell::weather_app::GRAPH_PIC;
        classes.push((gw, gh, 1));
        let (cw, ch) = rp_shell::chart::CHART_PIC;
        classes.push((cw, ch, 1));
        // the standby face's glyph's own slot (rp_today::PIC_CLASSES)
        classes.push((rp_shell::STANDBY_GLYPH, rp_shell::STANDBY_GLYPH, 1));
        // the clouds' last pixels at the weather card's sides
        let (ew, eh) = rp_shell::sky::EDGE_PIC;
        classes.push((ew, eh, rp_shell::sky::EDGES as u8));
        let shell = classes.len();
        // The app programs': exactly the image's (rp_app::kit), behind
        // the same wall, so an app runs out here where it does there.
        classes.extend_from_slice(&rp_app::kit::PIC_CLASSES);
        let pics: &'static rp_draw::pics::Pics<'static> =
            Box::leak(Box::new(rp_draw::pics::Pics::new(
                Box::leak(vec![0; rp_draw::pics::Pics::words(&classes)].into_boxed_slice()),
                &classes,
            )));
        pics.wall(&classes[..shell]);
        // Every slot asked for made (the store leaves out past its room in
        // silence: the previews lost a program's map and ink layers so).
        assert_eq!(
            pics.slots(),
            classes.iter().map(|c| usize::from(c.2)).sum::<usize>(),
            "the previews' picture store is short of slots"
        );
        pics
    };
}

/// The previews' picture store (every renderer here draws from it).
pub(crate) fn preview_pics() -> &'static rp_draw::pics::Pics<'static> {
    PREVIEW_PICS.with(|p| *p)
}

/// Pack `file`'s pictures made at every size as the image makes them
/// (its big pictures decoded and shrunk by `rp_today::Maker`) into the
/// previews' store, the set before given back, with the radar's rain cells
/// drawn as the image draws them. No pictures if it isn't a pack.
pub(crate) fn preview_set(file: &[u8]) -> rp_shell::Icons {
    let pics = preview_pics();
    pics.clear();
    let mut big = vec![0; rp_today::BIG_WORDS];
    let mut shrink = vec![0; rp_today::Maker::shrink_words()];
    let mut icons =
        rp_today::make_all(file, pics, &mut rp_today::Maker::new(&mut big, &mut shrink));
    icons.radar = rp_today::radar_into(
        Box::leak(vec![0; rp_today::RADAR_WORDS].into_boxed_slice()),
        Box::leak(Box::new([rp_today::NO_IMAGE; 3])),
    );
    icons
}

/// The pictures the Today image shows with no other pack chosen: the
/// default pack (pack 0, VClouds) as it makes them, if the build made it
/// (the image carries none of its own: option C).
pub(crate) fn today_icons() -> rp_shell::Icons {
    let release = crate::arm_release(&crate::workspace_root());
    let n = PREVIEW_PACK.with(std::cell::Cell::get);
    preview_set(&today_output(&release, &format!("rp-icons{n}.pak")).unwrap_or_default())
}

/// An SD card image holding the default icon pack in its parts
/// (`RPIC0A.PAK`,...) as `cargo xtask load` puts it there, and the PC's
/// time. A build without the art in local/ (GitHub's runners, a fresh
/// worktree) makes no pack: the card then holds the time and an empty
/// first part, a card with no pictures, so the run starts as the X51v's
/// does with an empty pack (R556: no card at all left the image's clock
/// and its kept-forecast path unlike the references').
pub(crate) fn today_card(root: &Path, release: &Path) -> Result<Option<PathBuf>, String> {
    today_card_of(root, release, 0)
}

/// [`today_card`], pack `chosen` on it too and chosen (0: none).
fn today_card_of(root: &Path, release: &Path, chosen: u8) -> Result<Option<PathBuf>, String> {
    let pack = today_output(release, "rp-icons0.pak").unwrap_or_default();
    let mut parts: Vec<(String, &[u8])> = pack
        .chunks(rp_today::PACK_PART)
        .enumerate()
        .map(|(p, c)| (format!("RPIC0{}.PAK", (b'A' + p as u8) as char), c))
        .collect();
    parts.push((
        format!("RPIC0{}.PAK", (b'A' + parts.len() as u8) as char),
        &[],
    ));
    // The PC's time at the load, as `cargo xtask load` puts it (R182): the
    // build's, so the screens match the references drawn at that time.
    let (utc, off) = rp_today::build_minutes();
    let time = rp_today::clock::card_time(utc, off);
    parts.push(("RPTIMA.PAK".to_string(), &time[..]));
    parts.push(("RPTIMB.PAK".to_string(), &[]));
    let (own, record);
    if chosen != 0 {
        own = today_output(release, &format!("rp-icons{chosen}.pak"))?;
        record = pack_record(chosen);
        let part = |p: usize| format!("RPIC{chosen}{}.PAK", (b'A' + p as u8) as char);
        let n = own.chunks(rp_today::PACK_PART).len();
        for (p, c) in own.chunks(rp_today::PACK_PART).enumerate() {
            parts.push((part(p), c));
        }
        parts.push((part(n), &[]));
        parts.push(("RPSETA.PAK".to_string(), &record[..]));
        parts.push(("RPSETB.PAK".to_string(), &[]));
    }
    let files: Vec<rp_fat::format::Entry> = parts
        .iter()
        .map(|(name, data)| rp_fat::format::Entry { name, data })
        .collect();
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (SD_IMAGE_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &files,
        blocked_clusters: &[],
        ballast: 0,
    });
    let path = scratch(root, "today-card.img")?;
    std::fs::write(&path, img).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(path))
}

/// The weather settings with icon pack `n` chosen, as the card keeps them.
fn pack_record(n: u8) -> [u8; rp_weather::store::LEN] {
    rp_weather::store::encode(&rp_weather::settings::Settings {
        pack: n,
        ..rp_weather::settings::Settings::DEFAULT
    })
}

thread_local! {
    /// The icon pack the references wear: a card's own while a check has
    /// one chosen, else the default.
    static PREVIEW_PACK: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// The clock the references are drawn at instead of the previews'
    /// noon: the image's own start (its build's local time) while a check
    /// compares the image's screens, whose look (Auto: light by day, dark
    /// by night) follows its clock.
    pub(crate) static PREVIEW_CLOCK: std::cell::Cell<Option<rp_shell::Time>> =
        const { std::cell::Cell::new(None) };
}

/// `noon`, or the image's clock while a check compares against it.
/// The previews' clock from now on (`None`: noon again).
pub(crate) fn set_preview_clock(t: Option<rp_shell::Time>) {
    PREVIEW_CLOCK.with(|c| c.set(t));
}

pub(crate) fn preview_clock(noon: rp_shell::Time) -> rp_shell::Time {
    PREVIEW_CLOCK.with(std::cell::Cell::get).unwrap_or(noon)
}

/// The relay's canned alerts answer (`ALERTS`), for the previews.
pub(crate) const NWS_ALERTS: &[u8] =
    include_bytes!("../../../shell/weather/tests/data/nws-alerts-two.json");

/// Icon pack `n` as the image unpacks it from the card, if the build made it.
pub(crate) fn today_pack(release: &Path, n: usize) -> Option<rp_shell::Icons> {
    let pack = today_output(release, &format!("rp-icons{n}.pak")).ok()?;
    pack_icons(&pack)
}

/// A pack file's set, made as the image makes it.
pub(crate) fn pack_icons(pack: &[u8]) -> Option<rp_shell::Icons> {
    rp_today::PackIndex::read(pack)?;
    Some(preview_set(pack))
}

/// A station's reading for the previews (Tempest's shape).
pub(crate) const PREVIEW_STATION: &[u8] = br#"{"latitude": 44.1, "longitude": -123.123,
  "location_name": "Harborview Hill Station",
  "current_conditions": {"time": 1761900000, "conditions": "Clear", "icon": "clear-day",
    "air_temperature": 19.9, "feels_like": 19.6, "relative_humidity": 61, "dew_point": 12.2,
    "wind_avg": 12.9, "wind_gust": 33.8, "wind_direction": 315, "uv": 3,
    "sea_level_pressure": 1016.4, "pressure_trend": "rising", "precip_accum_local_day": 1.0,
    "solar_radiation": 420, "lightning_strike_count_last_3hr": 4,
    "lightning_strike_last_distance": 10}}"#;

/// The previews' station day: a day of Tempest's one-minute rows (every
/// fifth), cool at dawn and warm mid-afternoon, a breeze building, ending
/// at [`PREVIEW_STATION`]'s reading.
pub(crate) fn preview_history() -> String {
    let end = 1_761_900_000i64;
    let rows: Vec<String> = (0..288)
        .map(|k| {
            let t = end - (287 - k) * 300;
            // Hours before noon: the day's shape as a smooth wave.
            let h = (k as f64 - 287.0) / 12.0;
            let temp = 15.5 + 4.5 * ((h + 9.0) * std::f64::consts::PI / 12.0).sin();
            let wind = 2.5 + 1.5 * ((h + 4.0) * std::f64::consts::PI / 10.0).sin().abs();
            let rh = 72.0 - 12.0 * ((h + 9.0) * std::f64::consts::PI / 12.0).sin();
            let p = 985.0 + 0.08 * (k as f64 / 12.0);
            // Daylight from 7 AM (hour -5) to 6 PM; a shower mid-morning
            // with a few strikes.
            let sun = (((h + 5.0) / 11.0 * std::f64::consts::PI).sin() * 780.0).max(0.0);
            let uv = sun / 85.0;
            let rain = if (-3.5..-2.0).contains(&h) { 0.06 } else { 0.0 };
            let strikes = u32::from((-3.0..-2.5).contains(&h)) * (k as u32 % 3);
            format!(
                "[{t},{:.2},{wind:.2},{:.2},300,60,{p:.1},{temp:.1},{rh:.0},{:.0},{uv:.2},{sun:.0},{rain:.3},1,9,{strikes}]",
                wind * 0.6,
                wind * 1.8,
                sun * 120.0
            )
        })
        .collect();
    format!("{{\"obs\":[{}]}}", rows.join(","))
}

/// The Station screen's dials as the image paints them.
pub(crate) fn today_dials() -> rp_shell::station::Dials {
    rp_today::dials_into(
        Box::leak(vec![0; rp_shell::station::DIAL_WORDS].into_boxed_slice()),
        Box::leak(Box::new(
            [rp_today::NO_IMAGE; rp_shell::station::DIALS.len()],
        )),
    )
}

thread_local! {
    /// The look the previews colour the radar's map in instead of the
    /// shell's (`RP_PREVIEW_MAPS` draws each look).
    pub(crate) static PREVIEW_LOOK: std::cell::Cell<Option<rp_weather::maplayers::Look>> =
        const { std::cell::Cell::new(None) };
}

/// The previews' radar look from now on (`None`: the settings' again).
pub(crate) fn set_preview_look(l: Option<rp_weather::maplayers::Look>) {
    PREVIEW_LOOK.with(|c| c.set(l));
}

thread_local! {
    /// A RainViewer tile (PNG) the previews' real radar shows in every
    /// tile of its view, every frame (R184 step 2: the rain over each
    /// look), with the relay's answers given to the shell.
    pub(crate) static PREVIEW_RAIN: std::cell::RefCell<Option<Vec<u8>>> =
        const { std::cell::RefCell::new(None) };
}

/// The previews' real rain from now on (`None`: the sample's again).
pub(crate) fn set_preview_rain(png: Option<Vec<u8>>) {
    PREVIEW_RAIN.with(|c| *c.borrow_mut() = png);
}

/// With the previews' rain set, the shell's radar asks answered as the
/// relay would: 13 frames ten minutes apart, the map (the build's own,
/// already shown), every tile (kept by the preview, not the shell).
pub(crate) fn preview_net(shell: &mut rp_shell::Shell) {
    if PREVIEW_RAIN.with(|c| c.borrow().is_none()) {
        return;
    }
    // The shell's network turn: the radar's asks once it is open.
    shell.tick(1);
    let times: Vec<String> = (0..13u32)
        .map(|k| (1_793_450_000 + 600 * k).to_string())
        .collect();
    while let Some(q) = shell.next_ask() {
        match q.ask {
            rp_shell::Ask::Frames => {
                // (a whole view's frame is the US weather service's, R159)
                let us = PREVIEW_RAIN
                    .with(|c| c.borrow().as_ref().is_some_and(|f| f.starts_with(b"RPRN")));
                let from = if us { "MRMS " } else { "" };
                shell.net_answer(true, (from.to_string() + &times.join(" ")).as_bytes());
            }
            rp_shell::Ask::Tile => shell.net_answer(true, b""),
            _ => shell.net_answer(false, b""),
        }
    }
    // The preview composes every frame alike (`preview_bands`): all ready.
    shell.set_radar_ready((1 << 13) - 1);
}

/// The previews' rain composed over the coloured map as the image does
/// (`rp_today::rain`: the rainy bands into a 16-bit picture in 2700G
/// memory, the wallpaper's bands pointed at it).
pub(crate) fn preview_bands(
    gpu: &mut rp_mbx_render::Mbx2dRenderer<rp_mbx_render::model::Bus, rp_mbx_render::model::Mem>,
    shell: &rp_shell::Shell,
    map: &[u32],
    look: rp_weather::maplayers::Look,
) {
    use rp_mbx_render::LocalMem;
    use rp_today::rain::{BAND_H, BANDS};
    use rp_weather::tiles::{VIEW_H, VIEW_W};
    let Some(png) = PREVIEW_RAIN.with(|c| c.borrow().clone()) else {
        return;
    };
    if !matches!(shell.radar_real(), Some(Some(_))) {
        return;
    }
    let mut tile = vec![0u32; 256 * 256];
    let mut data = vec![0u8; 256 * 1024];
    let mut raw = vec![0u8; 256 * (1 + 256 * 4)];
    let mut rain = vec![0u32; VIEW_W * VIEW_H];
    if png.starts_with(b"RPRN") {
        // A whole view's frame, as the relay sends it.
        if rp_weather::rprn::decode(&png, &mut rain).is_err() {
            return;
        }
    } else {
        if rp_weather::png::decode(&png, &mut tile, &mut data, &mut raw) != Ok((256, 256)) {
            return;
        }
        let v = shell.radar_view();
        for k in 0..9 {
            v.place(k, &tile, &mut rain);
        }
    }
    let spans = rp_today::rain::bands_of(&rain);
    let at = rp_vram_map::POOL.at as usize;
    let mut bands = [None; BANDS];
    let mut row = 0usize;
    let mut words = [0u32; VIEW_W / 2];
    for b in 0..BANDS {
        if spans[b].is_none() {
            continue;
        }
        bands[b] = Some(at + row * VIEW_W * 2);
        for y in 0..usize::from(BAND_H) {
            let i = (b * usize::from(BAND_H) + y) * VIEW_W;
            rp_today::rain::row565(&map[i..i + VIEW_W], &rain[i..i + VIEW_W], look, &mut words);
            gpu.parts().1.store(at + (row + y) * VIEW_W * 2, &words);
        }
        row += usize::from(BAND_H);
    }
    gpu.wallpaper_bands(
        rp_today::MAP_TOP,
        BAND_H,
        &bands,
        &[rp_draw::Rect::new(0, 0, 480, 640)],
    );
}

/// The radar's map under the Weather page while Radar is open, its layers
/// coloured in the look the settings name, the wallpaper after, as the
/// image does (`rp_today::show_backdrop`).
pub(crate) fn backdrop(
    gpu: &mut rp_mbx_render::Mbx2dRenderer<rp_mbx_render::model::Bus, rp_mbx_render::model::Mem>,
    shell: &rp_shell::Shell,
    wall: &[u8],
    map: Option<&[u8]>,
    shown: &mut Option<rp_weather::maplayers::Look>,
) {
    let want = shell
        .backdrop()
        .map(|l| PREVIEW_LOOK.with(std::cell::Cell::get).unwrap_or(l))
        .filter(|_| map.is_some());
    if want != *shown {
        let coloured = want.zip(map).map(|(look, layers)| {
            let mut view = vec![0u32; rp_weather::maplayers::W * rp_weather::maplayers::H];
            rp_weather::maplayers::colour(layers, look, &mut view);
            view
        });
        gpu.wallpaper_bands(0, 1, &[], &[]);
        rp_today::show_backdrop(
            gpu,
            wall,
            coloured.as_deref(),
            want.and(shell.radar_window()),
            &mut {
                let mut s = rp_today::WallScratch::new();
                s.set_light(shell.streaks());
                s
            },
            rp_today::WALL_BASE,
        );
        if let (Some(look), Some(view)) = (want, coloured.as_deref()) {
            preview_bands(gpu, shell, view, look);
        }
        *shown = want;
    }
}

/// A screen pixel (RGB565) as the emulator's screendump shows it: each
/// channel shifted up, its low bits 0 (the fork's scan-out, docs/hw/2700g.md
/// "Plane composition": "RGB565 shifted up without bit replication").
pub(crate) fn shown_565(p: u16) -> [u8; 3] {
    let p = u32::from(p);
    [
        ((p >> 11) << 3) as u8,
        (((p >> 5) & 0x3F) << 2) as u8,
        ((p & 0x1F) << 3) as u8,
    ]
}

/// The wallpaper comparison's screens (the test image's "Wallpaper
/// compare", the owner's 16-bit check; since ADR-0023's L1 dithered
/// against plain 16 bits, quality audit C48): the wallpaper alone as the
/// OS keeps it (dithered), then plain, each once its notice has gone,
/// through the same shell and renderer code as the image.
pub(crate) fn compare_screens(wall: &[u8]) -> [Vec<u8>; 2] {
    use rp_draw::{Frame, Renderer};
    use rp_mbx_render::model::{self, Bus, Mem};
    use rp_mbx_render::{Layout, Mbx2dRenderer, SCREEN_BYTES};
    use rp_shell::{Action, Input, Shell};

    let mem = model::memory();
    let mut gpu = Mbx2dRenderer::new(
        Bus::emulator(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        || 0,
        1,
    );
    gpu.set_pics(preview_pics());
    let mut scratch = rp_today::WallScratch::new();
    rp_today::show_gpu(&mut gpu, wall, |_| {}, &mut scratch);
    let mut shell = Shell::new(rp_today::shell_fonts(), today_icons(), true);
    let mut frame = Frame::new();
    let mut step = |shell: &mut Shell, gpu: &mut Mbx2dRenderer<Bus, Mem>| -> Vec<u8> {
        shell.frame(&mut frame);
        gpu.draw(&frame);
        while !gpu.poll() {}
        let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
        let base = ((scadr & 0x7F_FFFF) * 16) as usize;
        let m = mem.borrow();
        m[base..base + SCREEN_BYTES]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| shown_565(u16::from_le_bytes(*p)))
            .collect()
    };
    let tap = |shell: &mut Shell, r: rp_draw::Rect| {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        shell.input(Input::PenDown { x, y });
        shell.input(Input::PenUp { x, y })
    };
    step(&mut shell, &mut gpu);
    tap(&mut shell, rp_shell::START);
    step(&mut shell, &mut gpu);
    tap(
        &mut shell,
        Shell::menu_entry(Shell::menu_entries(true, true) - 4),
    );
    assert!(
        shell.wallpaper_only(),
        "the compare entry is fourth from the end (then Sky test, Align, Back)"
    );
    step(&mut shell, &mut gpu);
    shell.tick(10_000);
    let dithered = step(&mut shell, &mut gpu);
    let act = tap(&mut shell, rp_draw::Rect::new(200, 300, 80, 40));
    assert_eq!(act, Action::WallpaperDepth { dithered: false });
    rp_today::load_wallpaper(&mut gpu, wall, rp_today::Depth::Full, &mut scratch);
    gpu.wallpaper_changed();
    step(&mut shell, &mut gpu);
    shell.tick(20_000);
    let plain = step(&mut shell, &mut gpu);
    [dithered, plain]
}

/// Pixels that differ outside the clock's areas (their text depends on
/// when the check runs).
pub(crate) fn today_differ(got: &[u8], want: &[u8]) -> usize {
    let masked = [
        rp_shell::DATE_BOX,
        rp_shell::FORECAST_ROW,
        rp_shell::TITLE_CLOCK,
    ];
    got.chunks(3)
        .zip(want.chunks(3))
        .enumerate()
        .filter(|(i, (a, b))| {
            let (x, y) = ((i % rp_today::W) as u16, (i / rp_today::W) as u16);
            a != b && !masked.iter().any(|r| r.contains_point(x, y))
        })
        .count()
}

/// A drag at `x` through `ys`, each sample held 60 ms of the image's own
/// time (`hold`: never the wall clock, so a starved guest still sees every
/// sample), then the lift: emu-today's one stroke that isn't a press
/// waiting on the screen (the page moves after it, checked by the caller).
pub(crate) fn today_drag(
    qmp: &mut crate::screen::Qmp,
    x: u16,
    ys: &[u16],
    hold: &dyn Fn(u32) -> Result<(), String>,
) -> Result<(), String> {
    for (k, &y) in ys.iter().enumerate() {
        if k > 0 {
            hold(60)?;
        }
        touch(qmp, &Action::TouchDown(x, y))?;
    }
    hold(60)?;
    touch(qmp, &Action::TouchUp).map(drop)
}

/// The Weather page's area (`weather_app::PAGE`'s rows): pixels further than an ARGB4444
/// step plus its dither from `want` in any channel (48 of 255), and pixels
/// that differ at all.
/// The Now page's Sunset bar (how much of the day has gone: the clock's,
/// like the masked clocks) is left out.
pub(crate) fn page_differ(got: &[u8], want: &[u8]) -> (usize, usize) {
    let w = rp_today::W * 3;
    let page = rp_shell::weather_app::PAGE;
    let rows = usize::from(page.y) * w..usize::from(page.bottom()) * w;
    let (a, b) = (&got[rows.clone()], &want[rows]);
    let sunset = rp_shell::weather_app::SUNSET_BAR;
    a.chunks(3)
        .zip(b.chunks(3))
        .enumerate()
        .filter(|(i, _)| {
            let (x, y) = ((i % rp_today::W) as u16, page.y + (i / rp_today::W) as u16);
            !sunset.contains_point(x, y)
        })
        .fold((0, 0), |(far, any), (_, (p, q))| {
            let d = p
                .iter()
                .zip(q)
                .map(|(x, y)| x.abs_diff(*y))
                .max()
                .unwrap_or(0);
            (far + usize::from(d > 48), any + usize::from(d > 0))
        })
}

/// Pixels that differ within 32 px of a press at (`x`, `y`), unmasked.
pub(crate) fn press_answer(got: &[u8], want: &[u8], x: u16, y: u16) -> usize {
    let near = rp_draw::Rect::new(x.saturating_sub(32), y.saturating_sub(32), 64, 64);
    got.chunks(3)
        .zip(want.chunks(3))
        .enumerate()
        .filter(|(i, (a, b))| {
            let (px, py) = ((i % rp_today::W) as u16, (i / rp_today::W) as u16);
            a != b && near.contains_point(px, py)
        })
        .count()
}

/// How long emu-today waits for the image to answer a press on screen: a
/// backstop only, never a timing (the press waits for the answer).
pub(crate) const PRESS_ANSWER: Duration = Duration::from_secs(60);
/// A tap the image answers on the lift, held this long in its own time
/// (its pen filter lands a press in ~30 ms of samples).
pub(crate) const TAP_GUEST_MS: u32 = 150;

/// The hosts each helper thread of Today's may open (P6b), in order: the
/// storage worker's card; the pen thread's screen; the secure stations'
/// program; the film thread's 2700G and program; the sound thread's speaker,
/// radio and program.
const HELPER_HOSTS: [&str; 5] = ["0x01", "0x02", "0x20", "0x22", "0x2c"];

/// O5 P2's proof (docs/design/app-processes.md): the OS built with
/// `RP_TODAY_WALL_TEST` runs code the way an app will run and tries every
/// way out of its own memory (`shell/today/src/image/wall.rs`); its verdict
/// is in the run log, and the OS must still come up and return by itself.
pub fn boot_loader_today_wall(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    today wall: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let loader = super::raw_image(root, "rp-loader")?;
    let image = super::variant_image(root, "rp-today", ("RP_TODAY_WALL_TEST", "1"))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let sd = today_card(root, &crate::arm_release(root))?.ok_or("today wall: no card image")?;
    let mut args: Vec<String> = usb_args(2).into();
    args.extend(["-icount".into(), "shift=0,sleep=off".into()]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let log = std::cell::RefCell::new(String::new());
    let check = || -> Result<(), String> {
        let mut s = usb_connect(2)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        usb_read_line(&mut s, "RPL OK sha256 ", 240)?;
        *log.borrow_mut() = usb_read_until(&mut s, "RPL END", 240)?;
        Ok(())
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(600),
        },
    );
    let log = log.into_inner();
    let keep = super::scratch(root, "today-wall.log")?;
    let _ = std::fs::write(&keep, &log);
    for l in log.lines().filter(|l| l.starts_with("APPWALL")) {
        eprintln!("    {l}");
    }
    ran.map_err(|e| format!("today wall: {e} ({})", keep.display()))?;
    if !log.contains("APPWALL PASS") {
        return Err(format!("today wall: not passed ({})", keep.display()));
    }
    // The verdict is early in the run: an OS that froze or crashed after it
    // passed here once (R847, a lock a faulted worker still held).
    if let Some(l) = log
        .lines()
        .find(|l| l.starts_with("FAULT ") || l.contains("the image crashed"))
    {
        return Err(format!(
            "today wall: the OS crashed after the check: {l} ({})",
            keep.display()
        ));
    }
    // O5 P6b: the helper threads held to their grants, strictly, and none
    // touched a host outside them but the check's own one (R847): the
    // storage worker's first piece reads the display host's LCD controller,
    // refused, and the piece ends by its guard, the OS running on (before,
    // a refused touch crashed the run)
    if !log.contains("held to its grants (strict") {
        return Err(format!(
            "today wall: the hosts not strict ({})",
            keep.display()
        ));
    }
    // (the storage worker's on the display host, the pen thread's on the
    // storage host: the 1st and 2nd outside)
    let planted = |l: &str| {
        (l.contains("touched the display and input host") || l.contains("touched the storage host"))
            && l.contains(" so far)")
    };
    if let Some(l) = log
        .lines()
        .find(|l| l.starts_with("hosts: OUTSIDE") && !planted(l))
    {
        return Err(format!("today wall: {l} ({})", keep.display()));
    }
    let outside = log
        .lines()
        .filter(|l| l.starts_with("hosts: OUTSIDE") && planted(l))
        .count();
    // (the log says the count at its 1st, 2nd, 4th ...: two touches
    // between two passes show as one line, "2 so far")
    if outside == 0
        || !log.contains("hosts: the storage worker's piece ended by a fault")
        || !log.contains("hosts: the pen thread's sample ended by a fault")
        || !log.contains("hosts: the sound thread's wake ended by a fault")
        || !log.contains("hosts: the secure connection ended by a fault")
        || !log.contains("hosts: the film's turn ended by a fault")
    {
        return Err(format!(
            "today wall: the storage worker's, the pen thread's, the sound thread's, the secure connection's and the film thread's touches outside their hosts didn't each end their unit with the OS running on (R847) ({})",
            keep.display()
        ));
    }
    // R694, R847: a driver class's turn in the loop that faults, with the
    // player's and Bluetooth's parts held, or fails a check: each ends that
    // turn, rests as it should, and the loop runs on to its end
    for want in [
        "unit: Wi-Fi's turn ended by a DataAbort",
        "(3 so far), the OS running on; again in 400 ms",
        "PANIC the wall check's failed check",
        "unit: the battery's reading ended by a Panic",
        "hosts: the card left mid-read by a fault, read again: the same bytes",
    ] {
        if !log.contains(want) {
            return Err(format!(
                "today wall: no {want:?}: a driver's turn that faulted didn't end alone (R694) ({})",
                keep.display()
            ));
        }
    }
    // and the grants are kept under the number each thread runs by (the
    // scheduler's: the loop 1, idle 2, helpers from 3): none on the loop or
    // idle (2026-12-17: grants kept one number off, the sound thread's on
    // idle's 2, passed this check with nothing touching outside here, and
    // failed on the X51v). Each helper's grants are named, not counted: one
    // more helper, or one more host for any, is said here.
    let mut granted: Vec<(&str, &str)> = log
        .lines()
        .filter_map(|l| l.strip_prefix("hosts: thread ")?.split_once(" granted "))
        .collect();
    granted.sort_by_key(|&(_, g)| g);
    let hosts: Vec<&str> = granted.iter().map(|&(_, g)| g).collect();
    if hosts != HELPER_HOSTS || granted.iter().any(|(n, _)| matches!(*n, "0" | "1" | "2")) {
        return Err(format!(
            "today wall: the helpers' (thread, grants) are {granted:?}, not {HELPER_HOSTS:?} on threads 3 on ({})",
            keep.display()
        ));
    }
    eprintln!(
        "    today wall OK: every write outside was stopped, the OS up after; every helper thread within its hosts"
    );
    Ok(())
}

/// The shell's Today screen (ADR-0021) under the loader: pixel-exact
/// against the reference (clocks masked), still there after 40 s untouched
/// (past the run limit: idle sleeps must check in), a stylus tap on Start opens the
/// menu (pixel-exact again), and the menu's "Back to loader" returns with
/// the touch-to-flush latencies in the run log.
pub fn boot_loader_today(root: &Path) -> Result<(), String> {
    boot_loader_today_pack(root, 0)
}

/// [`boot_loader_today`] with a card's own icon pack chosen (`pack`; 0:
/// none, the default pack): its pictures come off the card and are made part
/// by part as the user uses it; the same screens, in that pack.
pub fn boot_loader_today_pack(root: &Path, pack: u8) -> Result<(), String> {
    PREVIEW_PACK.with(|p| p.set(pack));
    let r = boot_loader_today_in(root, pack);
    PREVIEW_PACK.with(|p| p.set(0));
    r
}

fn boot_loader_today_in(root: &Path, pack: u8) -> Result<(), String> {
    use rp_shell::Input;
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let wall = today_wallpaper(&release)?;
    let map = today_map(&release);
    // The references at the image's own clock: its look (Auto) follows it.
    PREVIEW_CLOCK.with(|c| c.set(Some(rp_today::build_time())));
    // The card the X51v's has: the default icon pack (option C: the image
    // carries no pictures), read and decoded as on the device; the
    // references draw it as the image makes it (`today_icons`).
    let sd = today_card_of(root, &release, pack)?;
    // R194: this exact run (the images, the card, the wallpaper and map,
    // and xtask itself, which draws the references) passed before? Then
    // it is not booted again.
    let (exe, map_bytes) = (super::memo::host_exe()?, map.clone().unwrap_or_default());
    let mut files: Vec<&Path> = vec![&loader, &bin];
    files.extend(sd.as_deref());
    let Some(memo) = super::memo::run(
        root,
        if pack == 0 { "today" } else { "today-pack" },
        &files,
        &[&exe, &wall, &map_bytes],
    )?
    else {
        return Ok(());
    };
    let start = rp_shell::START;
    let (sx, sy) = (start.x + start.w / 2, start.y + start.h / 2);
    let want = today_screens(
        &wall,
        map.as_deref(),
        &[
            Input::PenDown { x: sx, y: sy },
            Input::PenUp { x: sx, y: sy },
        ],
        false,
        None,
        // As the image (R533): its organiser's entries open the programs
        // on the card (`use_programs`), which is also what puts the
        // carousel's orb in the bar (773a8102). Without it the reference
        // had no orb: 875 pixels at the foot's middle.
        &|s| {
            s.use_programs(true);
            empty_organiser(s);
            if pack != 0 {
                s.settings_from_card(&pack_record(pack));
            }
        },
    );
    let bare = compare_screens(&wall);
    // The Weather app's pages as the plane path shows them (screen 0's
    // chrome through the 2D engine model, the page's picture over it), the
    // model the image's own path is held to: the 2D path's drawing differs
    // where the two paths draw differently by design (Hourly's line: pieces
    // on screen 0, painted per pixel in the picture), so it was the wrong
    // reference (919 pixels "far" on the line alone, 2026-10-31).
    let weather = [0u8, 1].map(|tab| today_page_on_planes(&wall, None, tab, None));
    let wsl = matches!(emulator(root)?, Emulator::Wsl);
    let dump = |name: &str| -> Result<Vec<u8>, String> {
        let shot = scratch(root, &format!("today-{name}.ppm"))?;
        let guest = if wsl {
            to_wsl_path(&shot)
        } else {
            shot.display().to_string()
        };
        let _ = std::fs::remove_file(&shot);
        let mut mon = crate::screen::Monitor::connect(monitor_port())?;
        mon.screendump(&guest, &shot)?;
        let img = crate::screen::parse_ppm(&std::fs::read(&shot).map_err(|e| e.to_string())?)?;
        Ok(img.rgb)
    };
    // Polls the screen until it matches (emulated time runs slower than
    // the wall clock on a busy PC: never a fixed sleep).
    let until = |name: &str, want: &[u8]| -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            poll_pause(Duration::from_millis(500));
            let n = today_differ(&dump(name)?, want);
            if n == 0 {
                return Ok(());
            }
            if Instant::now() > deadline {
                // The expected picture beside the screendump, to compare.
                let mut ppm = format!(
                    "P6
{} {}
255
",
                    rp_today::W,
                    rp_today::H
                )
                .into_bytes();
                ppm.extend_from_slice(want);
                let _ = std::fs::write(scratch(root, &format!("today-{name}-want.ppm"))?, ppm);
                return Err(format!(
                    "today: the {name} screen differs from the reference in {n} pixels (target/emulator/today-{name}.ppm, expected today-{name}-want.ppm)"
                ));
            }
        }
    };
    let check = || -> Result<(), String> {
        until("first", &want[0])?;
        // Left alone past the loader's 30 s run limit: an idle image must
        // keep checking in (it slept through it once and the watchdog reset
        // the device). Then it must still be there, unchanged.
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            40000,
            "today",
        )?;
        until("idle", &want[0])?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // Every press is held until the image answers it on screen, never
        // for a fixed time: the image samples the pen in its own time, and
        // a busy host gives it few samples per wall-clock second (with
        // every core busy a 700 ms hold fell short of the align screen's
        // HOLD samples and the menu-aligned check failed by 234960 px).
        let changed = |name: &str, from: &[u8]| -> Result<Vec<u8>, String> {
            let deadline = Instant::now() + PRESS_ANSWER;
            loop {
                let now = dump(name)?;
                if today_differ(&now, from) > 0 {
                    return Ok(now);
                }
                if Instant::now() > deadline {
                    return Err(format!("today: no answer on screen to the {name}"));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        // A press's answer shows where the pen is (a pressed target, a
        // target turning green): only pixels within 32 px of it count, so
        // the clock's areas needn't be masked (the align screen's centre
        // target lies inside them, and a masked answer was never seen).
        let answered = |name: &str, from: &[u8], x: u16, y: u16| -> Result<Vec<u8>, String> {
            let deadline = Instant::now() + PRESS_ANSWER;
            loop {
                let now = dump(name)?;
                if press_answer(&now, from, x, y) > 0 {
                    return Ok(now);
                }
                if Instant::now() > deadline {
                    return Err(format!("today: no answer on screen to the {name}"));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        // Guest time, for presses the image answers only on the lift (the
        // bare wallpaper's depth flip).
        let guest_hold = |ms: u32| {
            guest_hold(
                &mut crate::screen::Monitor::connect(monitor_port())?,
                ms,
                "today",
            )
        };
        // Down until the screen shows the press (a pressed target, the
        // align target turning green), or for `guest_ms` of the image's
        // time when it answers only on the lift; then up; returns the
        // screen while held.
        let press =
            |qmp: &mut crate::screen::Qmp, name: &str, x: u16, y: u16, guest_ms: Option<u32>| {
                let before = dump(name)?;
                touch(qmp, &Action::TouchDown(x, y))?;
                let held = match guest_ms {
                    None => answered(&format!("{name}-down"), &before, x, y),
                    Some(ms) => guest_hold(ms).map(|()| before),
                };
                touch(qmp, &Action::TouchUp)?;
                held
            };
        press(&mut qmp, "start", sx, sy, None)?;
        until("menu", &want[2])?;
        // The align screen (the test image's second-to-last entry): hold
        // each target, then the check dot, as the owner would.
        let entries = rp_shell::Shell::menu_entries(true, true);
        let align = rp_shell::Shell::menu_entry(entries - 2);
        let held = press(
            &mut qmp,
            "align",
            align.x + align.w / 2,
            align.y + align.h / 2,
            None,
        )?;
        changed("align-up", &held)?;
        for (i, &(x, y)) in rp_shell::align::TARGETS
            .iter()
            .chain([&rp_shell::align::CHECK])
            .enumerate()
        {
            // The lift moves on (the next target, or the Today screen).
            let held = press(&mut qmp, &format!("target{i}"), x, y, None)?;
            changed(&format!("target{i}-up"), &held)?;
        }
        // Calibrated: Start must open the same menu, pixel for pixel (the
        // taps land where they should through the new calibration).
        press(&mut qmp, "start-aligned", sx, sy, None)?;
        until("menu-aligned", &want[2])?;
        // The wallpaper comparison (the 16-bit check, the fourth entry
        // from the end): the wallpaper alone, pixel-exact dithered and
        // plain once each notice has gone; a tap flips it, Home goes
        // back. Ends dithered, so the menu below matches as before.
        let compare = rp_shell::Shell::menu_entry(entries - 4);
        press(
            &mut qmp,
            "compare",
            compare.x + compare.w / 2,
            compare.y + compare.h / 2,
            None,
        )?;
        until("bare-dithered", &bare[0])?;
        press(&mut qmp, "flip-plain", 240, 320, Some(TAP_GUEST_MS))?;
        until("bare-plain", &bare[1])?;
        press(&mut qmp, "flip-dithered", 240, 320, Some(TAP_GUEST_MS))?;
        until("bare-dithered-again", &bare[0])?;
        // Home, held in the image's own time (a `sendkey` hold is wall
        // clock, and under load the image never sampled it).
        qmp.key("f4", true)?;
        guest_hold(TAP_GUEST_MS)?;
        qmp.key("f4", false)?;
        // Home leaves the wallpaper alone: wait for the Today screen (its
        // depth notice gone), not for a time (under load 500 ms wasn't
        // enough and Start was pressed on the bare wallpaper).
        until("today-after-compare", &want[0])?;
        // The plane path (sheet weather-gpu-movement.md; ADR-0034 C4 as
        // changed, L2): the hero card opens Weather by Reveal; each page
        // shows on the video plane over screen 0 as the 2D path draws it
        // (ARGB4444 + dither against 8 bits: near, not exact); a drag moves
        // the page and leaves the header and tabs byte for byte; Home hands
        // the screen back pixel-exact.
        let page_near = |name: &str, want: &[u8]| -> Result<Vec<u8>, String> {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                poll_pause(Duration::from_millis(500));
                let got = dump(name)?;
                let (far, _) = page_differ(&got, want);
                if far == 0 {
                    return Ok(got);
                }
                if Instant::now() > deadline {
                    let mut ppm = format!(
                        "P6
{} {}
255
",
                        rp_today::W,
                        rp_today::H
                    )
                    .into_bytes();
                    ppm.extend_from_slice(want);
                    let _ = std::fs::write(scratch(root, &format!("today-{name}-want.ppm"))?, ppm);
                    return Err(format!(
                        "today: the {name} page is far from the 2D path's in {far} pixels (target/emulator/today-{name}.ppm, expected today-{name}-want.ppm)"
                    ));
                }
            }
        };
        press(&mut qmp, "hero", 240, 150, Some(TAP_GUEST_MS))?;
        // Diagnostics on request (`RETROPANE_TODAY_OPEN_FRAMES=n`): the
        // opening's screens, as fast as the monitor dumps them
        // (target/emulator/today-open-NN.ppm), to see each step.
        let frames: u32 = std::env::var("RETROPANE_TODAY_OPEN_FRAMES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        for k in 0..frames {
            dump(&format!("open-{k:02}"))?;
        }
        page_near("weather-now", &weather[0])?;
        press(&mut qmp, "hourly", 180, 578, Some(TAP_GUEST_MS))?;
        let still = page_near("weather-hourly", &weather[1])?;
        today_drag(&mut qmp, 240, &[500, 470, 430, 390, 350, 310], &guest_hold)?;
        guest_hold(2000)?;
        let moved = dump("weather-dragged")?;
        let (_, changed) = page_differ(&moved, &still);
        if changed == 0 {
            return Err("today: the Hourly page didn't move under a drag".into());
        }
        let chrome = |s: &[u8]| {
            let w = rp_today::W * 3;
            let (head, tabs) = (rp_shell::weather_app::HEAD, rp_shell::weather_app::TABS);
            (
                s[usize::from(head.y) * w..usize::from(head.bottom()) * w].to_vec(),
                s[usize::from(tabs.y) * w..rp_today::H * w].to_vec(),
            )
        };
        if chrome(&moved) != chrome(&still) {
            return Err(
                "today: a drag changed the header or tabs (screen 0 must stay still)".into(),
            );
        }
        qmp.key("f4", true)?;
        guest_hold(TAP_GUEST_MS)?;
        qmp.key("f4", false)?;
        until("today-after-weather", &want[0])?;
        press(&mut qmp, "start-after-compare", sx, sy, None)?;
        until("menu-after-compare", &want[2])?;
        // The last menu entry is "Back to loader" (test images only).
        let back = rp_shell::Shell::menu_entry(entries - 1);
        press(
            &mut qmp,
            "back",
            back.x + back.w / 2,
            back.y + back.h / 2,
            None,
        )?;
        // Back at the loader: the wallpaper between the clock and weather
        // panels (rows 210-217, nothing drawn over it) is gone. Polled, so
        // the run log has been sent when the emulator stops.
        let strip = |s: &[u8]| s[210 * rp_today::W * 3..218 * rp_today::W * 3].to_vec();
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            poll_pause(Duration::from_millis(500));
            if strip(&dump("after")?) != strip(&want[2]) {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err("today: still showing after Back to loader".into());
            }
        }
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            // Guest time from instructions, not the host clock: with every
            // core busy the starved guest saw its time jump past the
            // loader's 30 s run limit mid-hold ("FAULT RunLimit", checking
            // in every 5 ms of its own time; 2026-10-15). The idle wait
            // stays in real time, which a mostly sleeping guest follows.
            extra: &["-icount", "shift=0"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&check),
            then: Some("RPL END"),
            // (the PC's clock for a guest counted in instructions: with other
            // sessions' builds and runs on every core, ten minutes went by
            // before the image had started, twice, R990; a hang still ends)
            timeout: Duration::from_secs(1800),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("today: never came back to the loader")?;
    // The whole run log on request (a slow answer's line, a counter).
    if std::env::var_os("RETROPANE_TODAY_LOG").is_some() {
        eprintln!("{log}");
    }
    if crashed(log) || log.contains("did not return") {
        return Err(format!("today: didn't return cleanly:{log}"));
    }
    let line = log
        .lines()
        .find(|l| l.contains("touch to flush:"))
        .ok_or_else(|| format!("today: no latency line in the run log:{log}"))?;
    let answered: u32 = line
        .split("flush: ")
        .nth(1)
        .and_then(|t| t.split(' ').next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("today: unreadable latency line {line:?}"))?;
    if answered < 2 {
        return Err(format!("today: the taps weren't answered: {line:?}"));
    }
    // The frame budget (R171, 2026-11-01): no frame of the replay may take
    // longer to prepare than a refresh at 30 fps, in the emulator's own
    // time (instructions, `-icount`): a change that makes a screen's frame
    // heavier fails here before it reaches the X51v.
    const FRAME_BUDGET_US: u32 = 33_000;
    let worst: u32 = line
        .split("worst draw ")
        .nth(1)
        .and_then(|t| t.split(' ').next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("today: no worst draw in {line:?}"))?;
    if worst > FRAME_BUDGET_US {
        return Err(format!(
            "today: a frame took {worst} us to prepare, over the {FRAME_BUDGET_US} us budget (30 fps, R171): {line:?}"
        ));
    }
    let calibrated = log
        .lines()
        .find(|l| l.contains("calibrated:"))
        .ok_or_else(|| format!("today: the align screen never finished:{log}"))?;
    // The kept forecast's start path ran on the card (R155): this card
    // holds none (a kept one would change the hero the references draw).
    if !log.contains("forecast: the card's not used (none kept)") {
        return Err(format!("today: no kept-forecast line at start:{log}"));
    }
    if pack != 0 {
        let want = format!("icons: pack {pack} chosen: its table read");
        if !log.contains(&want) {
            return Err(format!("today: no {want:?} in the run log:{log}"));
        }
        for l in log.lines().filter(|l| l.contains("icons: ")) {
            eprintln!("    today, pack {pack}: {}", l.trim());
        }
    }
    let stack =
        check_stack(log)?.ok_or_else(|| format!("today: no stack line in the run log:{log}"))?;
    eprintln!(
        "    today OK: Today screen pixel-exact (clocks masked) and still up after 40 s idle, Start opened the menu pixel-exact, no kept forecast on the card said, the align screen calibrated ({}) and the menu opened pixel-exact again, the wallpaper alone pixel-exact dithered and plain (16 bits), Weather on the plane path (Now and Hourly near the plane path model's, a drag moved the page and not the header or tabs, Home pixel-exact; {}), Back to loader returned; {}; stack {} of {} bytes",
        calibrated.trim(),
        log.lines()
            .find(|l| l.contains("plane path:") && l.contains("commits"))
            .map_or("no commit line", str::trim),
        line.trim(),
        stack.0,
        stack.1
    );
    memo.passed();
    Ok(())
}

/// The touch replay (`RP_TODAY_REPLAY`, the ratchet's touch row,
/// docs/design/perf-ratchet.md): the recorded taps through the image's
/// filter, shell and drawing, no stylus. It must take all 28 presses,
/// answer them, write its `TR` line and return to the loader by itself.
/// Its times are the emulator's, not the device's: not compared.
pub fn today_replay(root: &Path) -> Result<(), String> {
    today_replay_with(root, false)?;
    // The profile (`RP_TODAY_PROFILE`, R81 item 1): the same replay with
    // the performance monitor around four zones, a `PROFILE` line each
    // (the fork's event counters read 0: the plumbing only).
    today_replay_with(root, true)
}

/// `cargo xtask emu-today-steps`: the report of the option C run
/// (2026-10-31) as taps on the image in the emulator, the SD card holding
/// the default pack, the screen saved after each (`target/emulator/
/// steps-NN-<name>.ppm`): open Weather, the place menu, a place, Home,
/// Weather again, Hourly, Now, Home.
pub fn today_steps(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let sd = today_card(root, &release)?;
    let wsl = matches!(emulator(root)?, Emulator::Wsl);
    let steps = || -> Result<(), String> {
        let hold = |ms: u32| {
            guest_hold(
                &mut crate::screen::Monitor::connect(monitor_port())?,
                ms,
                "steps",
            )
        };
        let dump = |k: usize, name: &str| -> Result<(), String> {
            let shot = scratch(root, &format!("steps-{k:02}-{name}.ppm"))?;
            let guest = if wsl {
                to_wsl_path(&shot)
            } else {
                shot.display().to_string()
            };
            crate::screen::Monitor::connect(monitor_port())?.screendump(&guest, &shot)
        };
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // The default pack read and its pictures made.
        hold(8000)?;
        dump(0, "today")?;
        let list: [(&str, Option<(u16, u16)>); 10] = [
            ("weather", Some((240, 150))),
            ("place-menu", Some((100, 53))),
            ("place-picked", Some((100, 91))),
            ("home", None),
            ("weather-again", Some((240, 150))),
            ("hourly", Some((180, 580))),
            ("now", Some((60, 580))),
            ("place-menu-2", Some((100, 53))),
            ("place-closed", Some((400, 400))),
            ("home-2", None),
        ];
        for (k, (name, at)) in list.into_iter().enumerate() {
            match at {
                Some((x, y)) => {
                    touch(&mut qmp, &Action::TouchDown(x, y))?;
                    hold(150)?;
                    touch(&mut qmp, &Action::TouchUp)?;
                }
                None => {
                    qmp.key("f4", true)?;
                    hold(150)?;
                    qmp.key("f4", false)?;
                }
            }
            hold(2500)?;
            dump(k + 1, name)?;
        }
        // Back to the loader: Start, its last entry.
        Ok(())
    };
    let _ = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&steps),
            then: None,
            timeout: Duration::from_secs(600),
        },
    );
    eprintln!("    steps: screens in target/emulator/steps-*.ppm");
    Ok(())
}

/// `cargo xtask emu-today-watch <recording>`: the taps from a device run (its
/// run log's `R` lines, a file under the repo) replayed on the image in the
/// emulator, with the SD card holding the default icon pack, the screen saved
/// every second (`target/emulator/watch-NNN.ppm`) to see what the panel
/// showed (the run log says only what the image believed it did).
///
/// `RETROPANE_WATCH_STEADY=1` is for its frame rates: the card holds the
/// whole OS build (its apps open), and the emulator's clock no longer
/// follows the PC's while the image sleeps (`sleep=off`, R793), so a busy
/// PC doesn't show as slow frames; two runs of one recording still differ
/// by a few frames a movement (17% at most of 36, 2026-12-25).
/// The screens saved are then few: an idle second passes at once.
pub fn today_watch(root: &Path, recording: &str) -> Result<(), String> {
    let release = crate::arm_release(root);
    let envs = [
        ("RP_TODAY_REPLAY", "1"),
        ("RP_TODAY_REPLAY_FILE", recording),
        ("RP_TODAY_REPLAY_GAP_MS", "3000"),
    ];
    let bin = variant_image_envs(root, "rp-today", &envs)?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let steady = std::env::var_os("RETROPANE_WATCH_STEADY").is_some();
    let sd = if steady {
        let sd = scratch(root, "watch-card.img")?;
        super::happy::card(root, &sd, &[])?;
        Some(sd)
    } else {
        today_card(root, &release)?
    };
    let wsl = matches!(emulator(root)?, Emulator::Wsl);
    let shots = || -> Result<(), String> {
        for k in 0..240 {
            poll_pause(Duration::from_millis(1000));
            let shot = scratch(root, &format!("watch-{k:03}.ppm"))?;
            let guest = if wsl {
                to_wsl_path(&shot)
            } else {
                shot.display().to_string()
            };
            let Ok(mut mon) = crate::screen::Monitor::connect(monitor_port()) else {
                return Ok(());
            };
            if mon.screendump(&guest, &shot).is_err() {
                return Ok(());
            }
        }
        Ok(())
    };
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: if steady {
                &["-icount", "shift=0,sleep=off"]
            } else {
                &["-icount", "shift=0"]
            },
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&shots),
            then: Some("RPL END"),
            // steady: a full PC took 497 s of it to start the image alone
            timeout: Duration::from_secs(if steady { 5400 } else { 600 }),
        },
    )?;
    if let Some((_, log)) = output.rsplit_once("RPL LOG") {
        let path = scratch(root, "watch-log.txt")?;
        std::fs::write(&path, log).map_err(|e| e.to_string())?;
        eprintln!("    watch: run log in {}", path.display());
        eprint!("{}", crate::motion::verdict(log).0);
    }
    Ok(())
}

pub(crate) fn today_replay_with(root: &Path, profile: bool) -> Result<(), String> {
    let mut envs = vec![("RP_TODAY_REPLAY", "1")];
    if profile {
        envs.push(("RP_TODAY_PROFILE", "1"));
    }
    let bin = variant_image_envs(root, "rp-today", &envs)?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: None,
            then: Some("RPL END"),
            // as emu-today's own boot: a full PC, not a hang (R990)
            timeout: Duration::from_secs(1800),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("today replay: never came back to the loader")?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!("today replay: didn't return cleanly:{log}"));
    }
    let Some(tr) = log.lines().find(|l| l.starts_with("TR touch replay: ")) else {
        return Err(format!("today replay: no `TR touch replay:` line:{log}"));
    };
    if !tr.contains(" 28 presses, ") {
        return Err(format!(
            "today replay: not the recording's 28 presses: {tr}"
        ));
    }
    if log.lines().any(|l| l.starts_with("R ")) {
        return Err(format!(
            "today replay: the recorder logged samples (it is off in the replay):{log}"
        ));
    }
    if profile {
        let zones = [
            "PROFILE touch sample (SPI): ",
            "PROFILE touch filter: ",
            "PROFILE shell frame (layout and draw list): ",
            "PROFILE compositor (2D queueing): ",
        ];
        for z in zones {
            let Some(line) = log.lines().find(|l| l.starts_with(z)) else {
                return Err(format!("today profile: no `{z}` line:{log}"));
            };
            if line.starts_with(&format!("{z}0 spans")) {
                return Err(format!("today profile: a zone never ran: {line}"));
            }
            eprintln!("      {}", line.trim_end());
        }
        eprintln!("    today profile OK: four zones counted over the replay");
        return Ok(());
    }
    if log.lines().any(|l| l.starts_with("PROFILE ")) {
        return Err(format!(
            "today replay: PROFILE lines without the profile:{log}"
        ));
    }
    eprintln!("      {}", tr.trim_end());
    eprintln!(
        "    today replay OK: 28 presses replayed and answered, back at the loader by itself (times are the emulator's)"
    );
    Ok(())
}
