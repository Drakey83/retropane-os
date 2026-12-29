//! `cargo xtask ui-preview`: the shell's screens drawn on the PC through the
//! same shell, set-up and 2D renderer code as the image (the model of the
//! 2D engine that `emu-today` holds the emulator to, pixel for pixel), saved
//! as PNGs with an index page. A UI change is seen in seconds, with no
//! emulator and no device run; the device still proves it (the
//! proven-on-hardware rule). A developer tool: nothing here ships.

use std::path::Path;

use rp_shell::{Input, Key};

/// One preview: a file name, what it shows, and the inputs after the
/// previous one that lead to it.
struct Shot {
    name: &'static str,
    what: &'static str,
    steps: Vec<Input>,
}

/// The screens previewed: the Today screen, the D-pad's focus moving, the
/// Start menu opened by a tap, Home back, then the Weather app's pages.
fn shots() -> Vec<Shot> {
    let start = rp_shell::START;
    let (sx, sy) = (start.x + start.w / 2, start.y + start.h / 2);
    // The weather hero's middle (it opens the Weather app).
    let (hx, hy) = (240, 150);
    let tap = |x, y| vec![Input::PenDown { x, y }, Input::PenUp { x, y }];
    // A tap on row `k` of Weather's band menu (three actions with the
    // previews' station: Refresh, Places, Station; then Settings, About).
    let more_row = |k: u8| {
        let r = rp_app::menu::Menu::row(3, k);
        tap(r.x + r.w / 2, r.y + r.h / 2)
    };
    vec![
        Shot {
            name: "01-today",
            what: "The Today screen as it starts",
            steps: vec![],
        },
        Shot {
            name: "02-focus-down",
            what: "D-pad down: the focus moves",
            steps: vec![Input::Key(Key::Down)],
        },
        Shot {
            name: "03-focus-down-right",
            what: "D-pad down then right",
            steps: vec![Input::Key(Key::Down), Input::Key(Key::Right)],
        },
        Shot {
            name: "04-start-menu",
            what: "A tap on Start: the Start menu",
            steps: vec![
                Input::PenDown { x: sx, y: sy },
                Input::PenUp { x: sx, y: sy },
            ],
        },
        Shot {
            name: "05-home",
            what: "Home: back to Today",
            steps: vec![Input::Key(Key::Home)],
        },
        Shot {
            name: "06-weather-now",
            what: "A tap on the weather hero: the Weather app, Now",
            steps: tap(hx, hy),
        },
        Shot {
            name: "07-weather-hourly",
            what: "D-pad right: Hourly",
            steps: vec![Input::Key(Key::Right)],
        },
        Shot {
            name: "08-weather-hourly-scrolled",
            what: "Hourly, dragged up: later hours",
            steps: vec![
                Input::PenDown { x: 240, y: 420 },
                Input::PenUp { x: 240, y: 150 },
            ],
        },
        Shot {
            name: "09-weather-10day",
            what: "A swipe left: 10 Day",
            steps: vec![
                Input::PenDown { x: 400, y: 300 },
                Input::PenUp { x: 260, y: 300 },
            ],
        },
        Shot {
            name: "10-weather-menu",
            what: "The Start menu over the Weather app",
            steps: tap(sx, sy),
        },
        Shot {
            name: "10b-weather-band-menu",
            what: "Start closed, Menu (right softkey): the band's menu, as every app's (R469)",
            steps: [tap(sx, sy), tap(400, 620)].concat(),
        },
        Shot {
            name: "11-weather-settings",
            what: "The band menu's Settings: Weather settings (T1)",
            steps: more_row(3),
        },
        Shot {
            name: "12-weather-units",
            what: "Units tapped: the next region (Canada) and its units",
            steps: tap(240, 452),
        },
        Shot {
            name: "13-weather-add-place",
            what: "Add a place (T2): the field, Near your dock PC, K1 compact",
            steps: tap(240, 178),
        },
        Shot {
            name: "14-weather-add-typed",
            what: "Seat typed on K1 compact (no dock here: the search waits)",
            steps: [
                tap(36, 541),
                tap(97, 507),
                tap(122, 473),
                tap(50, 507),
                tap(216, 473),
            ]
            .concat(),
        },
        Shot {
            name: "15-weather-from",
            what: "Back, then Forecast: where the weather comes from (T3)",
            steps: [tap(32, 65), tap(240, 239)].concat(),
        },
        Shot {
            name: "16-weather-metno",
            what: "MET Norway picked",
            steps: tap(240, 259),
        },
        Shot {
            name: "17-weather-key",
            what: "Tempest: the key typed on K1 compact (masked, last four shown)",
            steps: [
                tap(240, 387),
                tap(50, 507),
                tap(289, 541),
                tap(27, 439),
                tap(75, 439),
            ]
            .concat(),
        },
        Shot {
            name: "18-weather-key-kept",
            what: "Done: the key kept, the Tempest connected",
            steps: tap(400, 620),
        },
        Shot {
            name: "19-weather-back",
            what: "Back twice: the app again, in Canada's units",
            steps: [tap(80, 620), tap(80, 620)].concat(),
        },
        Shot {
            name: "20-weather-radar",
            what: "Radar: the sample's rain over our Night map, the loop at its start",
            steps: tap(420, 578),
        },
        Shot {
            name: "21-weather-radar-now",
            what: "The timeline tapped at now: paused there",
            steps: tap(96 + 176, 512),
        },
        Shot {
            name: "22-weather-alert",
            what: "The band's alert tapped: the alert in full (the relay's canned NWS answer)",
            // On the band's title row, after "Weather" (R469).
            steps: tap(220, rp_app::kit::BAND_TOP + 24),
        },
        Shot {
            name: "23-weather-station",
            what: "Back, then the band menu's Station: your station's screen (a canned Tempest reading)",
            steps: [
                tap(80, 620),
                tap(
                    rp_app::menu::MORE.x + rp_app::menu::MORE.w / 2,
                    rp_app::menu::MORE.y + rp_app::menu::MORE.h / 2,
                ),
                more_row(2),
            ]
            .concat(),
        },
        Shot {
            name: "24-station-chart-wind",
            what: "The station's WIND tile tapped: its chart (N3, N4), the station's day solid, the forecast dashed",
            steps: tap(126, 290),
        },
        Shot {
            name: "25-chart-scrubbed",
            what: "The D-pad's left six times: the marker three hours back, read large",
            steps: vec![Input::Key(Key::Left); 6],
        },
        Shot {
            name: "25b-chart-rain",
            what: "Close, then the RAIN tile: the half-hours' rain as bars",
            steps: [tap(80, 620), tap(240, 428)].concat(),
        },
        Shot {
            name: "25c-chart-sunlight",
            what: "Down twice (lightning, sunlight): the day's sunlight",
            steps: vec![Input::Key(Key::Down); 2],
        },
        Shot {
            name: "26-weather-now-station",
            what: "Close, Back, Now: your station live on the Now page (N1, N2)",
            steps: [tap(80, 620), tap(80, 620), tap(60, 578)].concat(),
        },
        Shot {
            name: "27-now-chart-2-days",
            what: "The big temperature tapped, then 2 days: the temperature's chart",
            steps: [tap(240, 180), tap(400, 620)].concat(),
        },
    ]
}

/// Builds the images (for rp-today's wallpaper), draws every [`shots`]
/// screen and writes `target/ui-preview/` (PNGs and `index.html`).
pub fn run(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    // `RP_PREVIEW_WALL=<file>.yuv`: over that wallpaper, not the build's.
    let wall = match std::env::var("RP_PREVIEW_WALL") {
        Ok(file) => std::fs::read(&file).map_err(|e| format!("{file}: {e}"))?,
        Err(_) => crate::emu::today_wallpaper(&release)?,
    };
    let map = crate::emu::today_map(&release);
    // `RP_PREVIEW_ONLY=<text>`: only the app mock-ups whose name holds it
    // (seconds, not minutes: a design pass looks at a few screens at a time).
    if let Ok(only) = std::env::var("RP_PREVIEW_ONLY") {
        let out = root.join("target").join("ui-preview");
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        // `RP_PREVIEW_SCROLL=<px>`: its list dragged up that far first, let go
        // and still; with `RP_PREVIEW_HELD` set, the pen still down.
        let scroll = std::env::var("RP_PREVIEW_SCROLL")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(0);
        let held = std::env::var_os("RP_PREVIEW_HELD").is_some();
        // `RP_PREVIEW_MS=<ms>`: the screen run on that long first with a
        // sound's meters on it, for what moves by itself (R1059: the radio
        // hero looked right in every still and never moved): two times, two
        // files, and what differs between them is what moves.
        let run_on = std::env::var("RP_PREVIEW_MS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let mut n = 0;
        for m in crate::app_mockups::mocks()
            .into_iter()
            .filter(|m| m.name.contains(&only))
        {
            let all = crate::emu::today_screens(&wall, map.as_deref(), &[], true, None, &|s| {
                (m.prepare)(s);
                run_for(s, run_on);
                scrolled(s, scroll, held);
            });
            let rgb = all.first().ok_or("ui-preview: a mock-up missing")?;
            let file = match (scroll, held) {
                (0, _) if run_on > 0 => format!("{}-{run_on}ms.png", m.name),
                (0, _) => format!("{}.png", m.name),
                (_, true) => format!("{}-held.png", m.name),
                _ => format!("{}-scrolled.png", m.name),
            };
            std::fs::write(out.join(&file), png_rgb(480, 640, rgb))
                .map_err(|e| format!("{file}: {e}"))?;
            n += 1;
            for c in crate::emu::CLIPPED.lock().unwrap().drain(..) {
                eprintln!("    clipped in {}: {c}", m.name);
            }
            for c in crate::emu::THROUGH.lock().unwrap().drain(..) {
                eprintln!("    through a panel in {}: {c}", m.name);
            }
        }
        for (name, volume) in [("film-app-full", false), ("film-app-full-volume", true)] {
            if name.contains(&only) {
                let rgb = crate::music_mockups::film::full_app(volume);
                std::fs::write(out.join(format!("{name}.png")), png_rgb(640, 480, &rgb))
                    .map_err(|e| format!("{name}: {e}"))?;
                n += 1;
            }
        }
        // R1111: the player's whole screen is turned, 640 x 480, which the
        // shell's upright screens can't hold.
        for way in 1..=3 {
            let name = format!("film-full-{way}");
            if name.contains(&only) {
                let rgb = crate::music_mockups::film::full(way);
                std::fs::write(out.join(format!("{name}.png")), png_rgb(640, 480, &rgb))
                    .map_err(|e| format!("{name}: {e}"))?;
                n += 1;
            }
        }
        eprintln!(
            "    ui-preview: {n} mock-ups holding `{only}` in {}",
            out.display()
        );
        return Ok(());
    }
    let shots = shots();
    let steps: Vec<Input> = shots.iter().flat_map(|s| s.steps.iter().copied()).collect();
    let all = crate::emu::today_screens(
        &wall,
        map.as_deref(),
        &steps,
        true,
        Some(crate::emu::NWS_ALERTS),
        &crate::emu::empty_organiser,
    );
    for c in crate::emu::THROUGH.lock().unwrap().drain(..) {
        eprintln!("    through a panel in the screens: {c}");
    }
    let out = root.join("target").join("ui-preview");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    // Screen k of `all` is after k inputs; each shot shows the screen after
    // its own inputs.
    let mut at = 0;
    let mut page = String::from(
        "<!doctype html><meta charset=utf-8><title>RetroPane UI preview</title>\
         <style>body{background:#111;color:#ddd;font:14px sans-serif;margin:16px}\
         figure{display:inline-block;margin:8px}img{width:240px;image-rendering:auto;border:1px solid #444}\
         img:hover{width:480px}</style><h1>RetroPane UI preview</h1>\
         <p>Drawn on the PC by the shell and 2D renderer code the X51v runs (the model emu-today checks). \
         Hover a screen for full size (480 x 640).</p>\n",
    );
    for s in &shots {
        at += s.steps.len();
        let rgb = all.get(at).ok_or("ui-preview: a screen missing")?;
        let file = format!("{}.png", s.name);
        std::fs::write(out.join(&file), png_rgb(480, 640, rgb))
            .map_err(|e| format!("{file}: {e}"))?;
        page.push_str(&format!(
            "<figure><img src=\"{file}\" alt=\"{w}\"><figcaption>{w}</figcaption></figure>\n",
            w = s.what
        ));
    }
    // The organiser apps' version 2 (design-language.md version 2): the
    // app programs hosted by the shell, sample records.
    page.push_str(
        "<h2>Organiser apps, version 2</h2>
",
    );
    for m in crate::app_mockups::mocks() {
        let all = crate::emu::today_screens(&wall, map.as_deref(), &[], true, None, &*m.prepare);
        for c in crate::emu::THROUGH.lock().unwrap().drain(..) {
            eprintln!("    through a panel in {}: {c}", m.name);
        }
        let rgb = all.first().ok_or("ui-preview: a mock-up missing")?;
        let file = format!("{}.png", m.name);
        std::fs::write(out.join(&file), png_rgb(480, 640, rgb))
            .map_err(|e| format!("{file}: {e}"))?;
        page.push_str(&format!(
            "<figure><img src=\"{file}\" alt=\"{w}\"><figcaption>{w}</figcaption></figure>
",
            w = m.what
        ));
    }
    // Hourly as the X51v shows it on the plane path: the app's chrome on
    // screen 0 and the page's picture (drawn by the CPU, its line painted
    // per pixel, ARGB4444 dithered) blended over it.
    // With the default icon pack (the 100 px card pictures are the card's)
    // and the relay's canned alert, as the X51v shows it after a refresh.
    let rgb = crate::emu::today_hourly_on_planes(&wall, crate::emu::today_pack(&release, 0));
    std::fs::write(
        out.join("07b-weather-hourly-device.png"),
        png_rgb(480, 640, &rgb),
    )
    .map_err(|e| format!("07b: {e}"))?;
    page.push_str("<figure><img src=\"07b-weather-hourly-device.png\" alt=\"Hourly on the device\"><figcaption>Hourly as the X51v shows it: the page's picture on the layer over the chrome</figcaption></figure>
");
    // `RP_PREVIEW_PACKS=a.pak,b.pak`: a Weather page (`RP_PREVIEW_TAB`, 0
    // Now, 1 Hourly, 2 10 Day; Now by default) as the X51v shows it with
    // each pack (page-<tab>-pack-N.png): pictures compared on the device's
    // own path (the page's picture over the chrome, at its own depth).
    if let Ok(list) = std::env::var("RP_PREVIEW_PACKS") {
        let tab: u8 = std::env::var("RP_PREVIEW_TAB")
            .ok()
            .and_then(|t| t.parse().ok())
            .filter(|t| *t <= 2)
            .unwrap_or(0);
        for (k, file) in list.split(',').filter(|f| !f.is_empty()).enumerate() {
            let pack = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let icons = crate::emu::pack_icons(&pack).ok_or(format!("{file}: not a pack"))?;
            let rgb = crate::emu::today_page_on_planes(
                &wall,
                Some(icons),
                tab,
                Some(crate::emu::NWS_ALERTS),
            );
            let name = format!("page-{tab}-pack-{k}.png");
            std::fs::write(out.join(&name), png_rgb(480, 640, &rgb))
                .map_err(|e| format!("{name}: {e}"))?;
        }
    }
    // `RP_PREVIEW_MAPS=a.rpml,b.rpml`: the Radar page (shot 20's steps)
    // with each layered map (as tools/maps/radar_layers.py writes them; the
    // build's own when the list is empty) in each look, by day (the light
    // look) and by night (the dark one): radar-map-<stem>-<look>-<day|night>.png,
    // through the device's own path (the layers coloured as the image
    // colours them, the 2D engine model). R179, R184.
    if let Ok(list) = std::env::var("RP_PREVIEW_MAPS") {
        let upto = shots
            .iter()
            .position(|s| s.name == "20-weather-radar")
            .ok_or("ui-preview: no radar shot")?;
        let steps: Vec<Input> = shots[..=upto]
            .iter()
            .flat_map(|s| s.steps.iter().copied())
            .collect();
        let mut maps: Vec<(String, Vec<u8>)> = Vec::new();
        if let Some(m) = map.as_deref() {
            maps.push(("built-in".into(), m.to_vec()));
        }
        for file in list.split(',').filter(|f| !f.is_empty()) {
            let packed = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let mut layers = vec![0u8; rp_weather::maplayers::BYTES];
            rp_weather::maplayers::unpack(&packed, &mut layers)
                .map_err(|e| format!("{file}: {e:?}"))?;
            let stem = Path::new(file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("map")
                .to_string();
            maps.push((stem, layers));
        }
        use rp_weather::maplayers::Look;
        // `RP_PREVIEW_RAIN=tile.png`: the real radar's rain (that
        // RainViewer tile in every tile of the view) over each look, through
        // the image's own composing (R184 step 2).
        let rain = std::env::var("RP_PREVIEW_RAIN").ok();
        if let Some(f) = rain.as_deref() {
            crate::emu::set_preview_rain(Some(std::fs::read(f).map_err(|e| format!("{f}: {e}"))?));
        }
        for (when, hour) in [("day", 12), ("night", 22)] {
            crate::emu::set_preview_clock(Some(rp_shell::Time {
                hour,
                minute: 0,
                weekday: 0,
                day: 1,
                month: 1,
            }));
            for (stem, m) in &maps {
                for look in [Look::Paper, Look::Ink, Look::Night] {
                    crate::emu::set_preview_look(Some(look));
                    let all = crate::emu::today_screens(
                        &wall,
                        Some(m),
                        &steps,
                        true,
                        Some(crate::emu::NWS_ALERTS),
                        &crate::emu::empty_organiser,
                    );
                    let rgb = all.last().ok_or("ui-preview: no radar screen")?;
                    let name = format!(
                        "radar-map-{stem}-{}-{when}.png",
                        format!("{look:?}").to_lowercase()
                    );
                    std::fs::write(out.join(&name), png_rgb(480, 640, rgb))
                        .map_err(|e| format!("{name}: {e}"))?;
                }
            }
        }
        crate::emu::set_preview_look(None);
        crate::emu::set_preview_clock(None);
        crate::emu::set_preview_rain(None);
    }
    // The movement: each entrance as frames every 30 ms (motion-<name>-NN.png),
    // which a GIF tool can join; the device draws the same frames.
    let hero = vec![
        Input::PenDown { x: 240, y: 150 },
        Input::PenUp { x: 240, y: 150 },
    ];
    let swipe = vec![
        Input::PenDown { x: 400, y: 300 },
        Input::PenUp { x: 260, y: 300 },
    ];
    for (name, steps) in [
        ("open", hero.clone()),
        (
            "hourly",
            [hero.clone(), vec![Input::Key(Key::Right)]].concat(),
        ),
        (
            "10day",
            [hero.clone(), vec![Input::Key(Key::Right)], swipe].concat(),
        ),
    ] {
        let frames = crate::emu::today_motion(&wall, map.as_deref(), &steps, 30, 20);
        for (k, rgb) in frames.iter().enumerate() {
            let file = format!("motion-{name}-{k:02}.png");
            std::fs::write(out.join(&file), png_rgb(480, 640, rgb))
                .map_err(|e| format!("{file}: {e}"))?;
        }
    }
    // The pick (step 2 of build-ui-foundation.md): each way a page can
    // arrive, opened from the hero then turned to Hourly, every 30 ms
    // (choice-<way>-NN.png); and a live drag with its fling and rebound
    // (drag-NN.png: the pen's samples 7 ms apart, as on the X51v).
    let right = Input::Key(Key::Right);
    for (name, m) in [
        ("stagger", rp_shell::Motion::Stagger),
        ("rise", rp_shell::Motion::Rise),
        ("expand", rp_shell::Motion::Expand),
        ("none", rp_shell::Motion::None),
        ("cascade", rp_shell::Motion::Cascade),
        ("reveal", rp_shell::Motion::Reveal),
    ] {
        // Reveal's two steps (R469): the window, then the settle.
        let n = if m == rp_shell::Motion::Reveal {
            28
        } else {
            14
        };
        let mut frames = crate::emu::today_live(&wall, map.as_deref(), m, &hero, &[], 30, n);
        frames.extend(crate::emu::today_live(
            &wall,
            map.as_deref(),
            m,
            &[hero.clone(), vec![right]].concat(),
            &[],
            30,
            14,
        ));
        for (k, rgb) in frames.iter().enumerate() {
            let file = format!("choice-{name}-{k:02}.png");
            std::fs::write(out.join(&file), png_rgb(480, 640, rgb))
                .map_err(|e| format!("{file}: {e}"))?;
        }
    }
    let mut pen: Vec<Input> = vec![Input::PenDown { x: 240, y: 520 }];
    pen.extend((1..=14u16).map(|k| Input::PenMove {
        x: 240,
        y: 520 - k * 22,
    }));
    pen.push(Input::PenUp { x: 240, y: 212 });
    // Then pulled down past the top and let go: the rebound.
    pen.push(Input::PenDown { x: 240, y: 150 });
    pen.extend((1..=10u16).map(|k| Input::PenMove {
        x: 240,
        y: 150 + k * 40,
    }));
    pen.push(Input::PenUp { x: 240, y: 550 });
    let frames = crate::emu::today_live(
        &wall,
        map.as_deref(),
        rp_shell::Motion::Stagger,
        &[hero.clone(), vec![right]].concat(),
        &pen,
        7,
        60,
    );
    for (k, rgb) in frames.iter().enumerate().step_by(2) {
        let file = format!("drag-{:02}.png", k / 2);
        std::fs::write(out.join(&file), png_rgb(480, 640, rgb))
            .map_err(|e| format!("{file}: {e}"))?;
    }
    // The living sky (W6): rain, snow, a storm and cloud, ten frames 80 ms
    // apart each, by day (the light look) and night (the dark one)
    // (sky-<what>-<day|night>-NN.png), the Today screen as the image draws
    // it with a real forecast of that weather.
    for (name, sky, hour) in [
        ("rain-day", (63u8, 90u8, 240u16, 250u16), 12u8),
        ("rain-night", (63, 90, 240, 250), 22),
        ("snow-day", (73, 90, 120, 300), 12),
        ("snow-night", (73, 90, 120, 300), 22),
        ("storm-night", (95, 100, 380, 230), 22),
        ("cloudy-night", (3, 80, 300, 270), 22),
        ("cloudy-day", (3, 80, 300, 270), 12),
    ] {
        // 24 frames 160 ms apart: long enough to see a cloud fade.
        for (k, rgb) in crate::emu::today_sky(&wall, sky, hour, 2 * rp_shell::sky::STEP_MS, 24)
            .iter()
            .enumerate()
        {
            let file = format!("sky-{name}-{k:02}.png");
            std::fs::write(out.join(&file), png_rgb(480, 640, rgb))
                .map_err(|e| format!("{file}: {e}"))?;
        }
    }
    // The light look's three approaches (the pick, 2026-11-01), and the
    // grey of the runs before: light-<style>-<today|now|settings>.png.
    for (name, style) in [
        ("grey", rp_shell::LightStyle::Grey),
        ("a-frosted", rp_shell::LightStyle::Frosted),
        ("b-tonal", rp_shell::LightStyle::Tonal),
        ("c-washed", rp_shell::LightStyle::Washed),
    ] {
        for (part, rgb) in ["today", "now", "settings"]
            .iter()
            .zip(crate::emu::today_light(&wall, style, 12))
        {
            let file = format!("light-{name}-{part}.png");
            std::fs::write(out.join(&file), png_rgb(480, 640, &rgb))
                .map_err(|e| format!("{file}: {e}"))?;
        }
    }
    // The dark look's glass the same (2026-11-01):
    // dark-<today|now|settings>.png, at 10 PM.
    for (part, rgb) in ["today", "now", "settings"]
        .iter()
        .zip(crate::emu::today_light(
            &wall,
            rp_shell::LightStyle::Frosted,
            22,
        ))
    {
        let file = format!("dark-{part}.png");
        std::fs::write(out.join(&file), png_rgb(480, 640, &rgb))
            .map_err(|e| format!("{file}: {e}"))?;
    }
    // For panel mock-ups (tools/shell-assets/panel_mock.py): the wallpaper
    // alone and the words and pictures alone, light and dark.
    for (name, light) in [("light", true), ("dark", false)] {
        let (wall_rgb, [today, now]) = crate::emu::panel_mock_layers(&wall, light);
        let w = |f: &str, b: &[u8]| std::fs::write(out.join(f), b).map_err(|e| format!("{f}: {e}"));
        w("mock-wall.rgb", &wall_rgb)?;
        w(&format!("mock-{name}-today.rgba"), &today)?;
        w(&format!("mock-{name}-now.rgba"), &now)?;
    }
    std::fs::write(out.join("index.html"), page).map_err(|e| format!("index.html: {e}"))?;
    eprintln!(
        "    ui-preview: {} screens in {}",
        shots.len(),
        out.display()
    );
    Ok(())
}

/// A PNG of `w` x `h` 8-bit RGB pixels, zlib-stored (no compression: a
/// preview, never shipped, needs no encoder dependency).
pub(crate) fn png_rgb(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for row in rgb.chunks(w as usize * 3).take(h as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let n = b.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    b << 16 | a
}

/// `s` run on for `ms`, 16 ms a frame, its meters as a sound's (each bar
/// its own beat).
fn run_for(s: &mut rp_shell::Shell, ms: u32) {
    let mut f = Box::new(rp_draw::Frame::new());
    for k in 1..=ms / 16 {
        let t = k * 16;
        let beat = |b: u32| (t / (90 + 37 * b)) * (7 + 2 * b) % 13 + 2;
        s.set_levels(Some((0..8).fold(0, |v, b| v << 4 | beat(b))));
        s.tick(1_000 + t);
        f.clear();
        s.frame(&mut f);
    }
}

/// The list on screen dragged `px` up, the pen then still (no fling) and,
/// unless `held`, lifted.
fn scrolled(s: &mut rp_shell::Shell, px: u16, held: bool) {
    if px == 0 {
        return;
    }
    let frames = |s: &mut rp_shell::Shell, from: u32, n: u32| {
        for k in 0..n {
            s.tick(from + k * 20);
            s.frame(&mut rp_draw::Frame::new());
        }
    };
    frames(s, 1_000, 30);
    s.input(rp_shell::Input::PenDown { x: 240, y: 470 });
    for k in 1..=10 {
        s.tick(2_000 + u32::from(k) * 20);
        let y = 470 - px.min(400) * k / 10;
        s.input(rp_shell::Input::PenMove { x: 240, y });
        s.frame(&mut rp_draw::Frame::new());
    }
    frames(s, 2_300, 10);
    if !held {
        s.input(rp_shell::Input::PenUp {
            x: 240,
            y: 470 - px.min(400),
        });
        frames(s, 2_600, 30);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_adler_match_their_published_check_values() {
        // The standard check values for "123456789".
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn a_png_has_its_signature_header_and_every_pixel() {
        let rgb: Vec<u8> = (0..2 * 3 * 3).map(|i| i as u8).collect();
        let p = png_rgb(2, 3, &rgb);
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&p[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(p[16..20].try_into().unwrap()), 2);
        assert_eq!(u32::from_be_bytes(p[20..24].try_into().unwrap()), 3);
        // Stored: every pixel byte is in the file, each row after its filter byte.
        let idat = p.windows(4).position(|w| w == b"IDAT").unwrap();
        let raw = &p[idat + 4 + 2 + 5..];
        assert_eq!(&raw[..7], &[0, 0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn the_shots_open_the_start_menu_and_come_home() {
        let s = shots();
        assert!(s.iter().any(|s| s.name.contains("start-menu")));
        assert!(s.iter().any(|s| s.steps == vec![Input::Key(Key::Home)]));
        assert!(s.iter().any(|s| s.name.contains("weather")));
    }
}
