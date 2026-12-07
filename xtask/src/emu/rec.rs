//! `cargo xtask emu-rec` (R554, docs/design/screen-capture.md): the screen
//! recorder on the image in the emulator, end to end. The shade's RECORD
//! SCREEN key is tapped, the image is walked through Today, Weather's
//! pages (on the page layer), the Start menu and Calendar, the carousel
//! (R576: lifted, turned, a page opened from it), then STOP and
//! the banner's OK. The recording is read off the card image afterwards
//! and played by LegacySync's capture job (`rp_legacysync::capture`):
//! every screen the emulator showed at rest while recording must be one
//! of the screens the replay makes, pixel for pixel (the title bar left
//! out: its clock moves and it holds the recorder's own mark, which is
//! never recorded).

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_shell::{Input, Key, Shell};

/// The card: emu-apps' (the icon pack, the clock at noon on Monday 1
/// January 2024, the seven programs and the organiser's files), 64 MiB:
/// the image keeps its carousel faces, settings and pages on it, and on
/// 16 MiB that left 1.3 MiB free, too little for a recording.
const CARD_BYTES: usize = 64 * 1024 * 1024;

/// A stroke across the screen at row `y`, from `x0` to `x1`.
fn swipe(y: u16, x0: u16, x1: u16) -> [Input; 4] {
    let mid = (x0 + x1) / 2;
    [
        Input::PenDown { x: x0, y },
        Input::PenMove { x: mid, y },
        Input::PenMove { x: x1, y },
        Input::PenUp { x: x1, y },
    ]
}

fn tap(r: rp_draw::Rect) -> [Input; 2] {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    [Input::PenDown { x, y }, Input::PenUp { x, y }]
}

/// The title bar's rows, left out of the comparison.
const BAR_ROWS: usize = 36;

/// Pixels that differ below the title bar.
fn below_bar_differ(a: &[u8], b: &[u8]) -> usize {
    let skip = BAR_ROWS * rp_today::W * 3;
    a[skip..]
        .chunks(3)
        .zip(b[skip..].chunks(3))
        .filter(|(x, y)| x != y)
        .count()
}

/// The moving lists' 3D scenes in `file` (R414: a scene the carousel
/// never drew in): from, to (ms) and the area (x, y, w, h).
fn list_scenes(file: &[u8]) -> Vec<(u64, u64, [usize; 4])> {
    use rp_capture::player::{Item, Player};
    let mut out = Vec::new();
    let Ok(mut p) = Player::new(file) else {
        return out;
    };
    // The scene open: since, its area, whether the ring drew in it.
    let mut open: Option<(u64, [usize; 4], bool)> = None;
    while let Ok(Some(i)) = p.read() {
        let t = match i {
            Item::Event { t, kind, data } if kind == rp_capture::event::SCENE => {
                if let Some((t0, a, false)) = open.take() {
                    out.push((t0, t, a));
                }
                open = data.get(..8).map(|d| {
                    let u = |k: usize| usize::from(u16::from_le_bytes([d[2 * k], d[2 * k + 1]]));
                    (t, [u(0), u(1), u(2), u(3)], false)
                });
                continue;
            }
            Item::Event { kind, .. } if kind == rp_capture::event::RING => {
                if let Some(o) = open.as_mut() {
                    o.2 = true;
                }
                continue;
            }
            Item::End { t } => t,
            _ => continue,
        };
        if let Some((t0, a, false)) = open.take() {
            out.push((t0, t, a));
        }
    }
    out
}

/// Pixels of `a` against `b` below the bar past the slack: a pixel in
/// `slack` (a moving list's 3D area) may be one step of RGB565 off in
/// each channel (the 3D core and the 2D engine round a step apart under
/// lit Aero glass: `docs/design/list-3d-compose.md`, "The glass
/// streaks"; emu-apps allows the same), any other must be exact.
fn past_slack(a: &[u8], b: &[u8], slack: &[[usize; 4]]) -> usize {
    let w = rp_today::W;
    (BAR_ROWS * w..a.len() / 3)
        .filter(|&i| {
            let (x, y) = (i % w, i / w);
            let (p, q) = (&a[3 * i..3 * i + 3], &b[3 * i..3 * i + 3]);
            if p == q {
                return false;
            }
            let inside = slack
                .iter()
                .any(|s| x >= s[0] && x < s[0] + s[2] && y >= s[1] && y < s[1] + s[3]);
            let step = [8, 4, 8];
            !inside || (0..3).any(|k| i32::from(p[k]).abs_diff(i32::from(q[k])) > step[k])
        })
        .count()
}

/// The recordings on the card image: each file's name and bytes.
fn recordings(sd: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("rec: the card image: {}", e.name()))?;
    let mut names = Vec::new();
    vol.list(rp_today::rec::FOLDER, &mut |n, dir, _| {
        if !dir {
            names.push(String::from_utf8_lossy(n).into_owned());
        }
    })
    .map_err(|e| {
        format!(
            "rec: no {} folder on the card ({})",
            rp_today::rec::FOLDER,
            e.name()
        )
    })?;
    let mut out = Vec::new();
    for n in names {
        let path = format!("{}/{n}", rp_today::rec::FOLDER);
        let mut bytes = Vec::new();
        vol.read_range(&path, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
            bytes.extend_from_slice(b)
        })
        .map_err(|e| format!("rec: {path}: {}", e.name()))?;
        out.push((n, bytes));
    }
    Ok(out)
}

/// The screens the tour takes, in order (the banner's left out: it is
/// the recorder's own, after the stop).
const SHOTS: [&str; 13] = [
    "today",
    "weather-now",
    "weather-hourly",
    "weather-days",
    "today-again",
    "start",
    "calendar",
    "today-last",
    "carousel",
    "carousel-turned",
    "carousel-page",
    "today-after-carousel",
    "banner",
];

pub fn rec(root: &Path) -> Result<(), String> {
    // The last run's recording replayed again against its kept screens,
    // no emulator (`RP_REC_REPLAY=1`): a replay change checked in
    // seconds, not a 15-minute tour (the owner's no-hour-long-gates rule).
    if std::env::var_os("RP_REC_REPLAY").is_some() {
        let file = std::fs::read(root.join("target/capture/emu-rec.rpcap"))
            .map_err(|e| format!("rec: the last run's recording: {e}"))?;
        let mut shots = Vec::new();
        for n in SHOTS {
            let p = scratch(root, &format!("apps-rec-{n}.ppm"))?;
            let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            shots.push((n.to_owned(), crate::screen::parse_ppm(&b)?.rgb));
        }
        return compare(root, "emu-rec.rpcap", &file, &shots);
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let sd = scratch(root, "rec-card.img")?;
    std::fs::write(&sd, super::apps::card(&release, CARD_BYTES)?.0.0)
        .map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = super::apps::Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let shots: std::cell::RefCell<Vec<(String, Vec<u8>)>> = std::cell::RefCell::new(Vec::new());
    let run = || -> Result<(), String> {
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // Today up and still.
        hands.hold(6000)?;
        let shot = |name: &str| -> Result<(), String> {
            hands.hold(2500)?;
            let s = hands.dump(&format!("rec-{name}"))?;
            shots.borrow_mut().push((name.to_owned(), s));
            Ok(())
        };
        // The shade, RECORD SCREEN.
        hands.play(&mut qmp, &tap(rp_shell::shade::BAR))?;
        hands.hold(1000)?;
        hands.play(&mut qmp, &tap(rp_shell::recorder::KEY))?;
        shot("today")?;
        // Weather by the hero; its pages on the layer by the D-pad.
        hands.play(
            &mut qmp,
            &[
                Input::PenDown { x: 240, y: 150 },
                Input::PenUp { x: 240, y: 150 },
            ],
        )?;
        shot("weather-now")?;
        hands.play(&mut qmp, &[Input::Key(Key::Right)])?;
        shot("weather-hourly")?;
        hands.play(&mut qmp, &[Input::Key(Key::Right)])?;
        shot("weather-days")?;
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        shot("today-again")?;
        // The Start menu, then Calendar from it.
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        shot("start")?;
        hands.play(&mut qmp, &tap(Shell::menu_entry(1)))?;
        shot("calendar")?;
        // Home over Today would lift the carousel and the tour would hang:
        // stop here if Calendar never opened.
        {
            let s = shots.borrow();
            let at = |n: &str| s.iter().find(|(m, _)| m == n).map(|(_, p)| p);
            if let (Some(a), Some(b)) = (at("calendar"), at("today-again"))
                && below_bar_differ(a, b) == 0
            {
                return Err("rec: Calendar never opened from the Start menu".into());
            }
        }
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        shot("today-last")?;
        // The carousel (R576: the 3D core's drawing recorded): the pages'
        // faces drawn behind Today while it is still (each a face the
        // replay gets as pixels), then a swipe lifts the ring (Today's
        // face taken from the shown screen, made by the replay itself),
        // the D-pad turns it, Enter swoops into the page in front, Home.
        let behind = |l: &str| l.matches("face drawn behind Today").count();
        let mut faces = 0;
        for _ in 0..120 {
            faces = behind(&super::game::ram_log(root, hands.wsl)?);
            if faces >= rp_app_home::PAGES.len() {
                break;
            }
            hands.hold(1000)?;
        }
        if faces == 0 {
            return Err("rec: no page's face was drawn behind Today in 120 s".into());
        }
        eprintln!("    rec: {faces} pages' faces drawn behind Today before the carousel");
        hands.play(&mut qmp, &swipe(470, 400, 140))?;
        shot("carousel")?;
        hands.play(&mut qmp, &[Input::Key(Key::Right)])?;
        shot("carousel-turned")?;
        hands.play(&mut qmp, &[Input::Key(Key::Enter)])?;
        shot("carousel-page")?;
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        shot("today-after-carousel")?;
        // STOP from the shade, the banner, OK.
        hands.play(&mut qmp, &tap(rp_shell::shade::BAR))?;
        hands.hold(1000)?;
        hands.play(&mut qmp, &tap(rp_shell::recorder::KEY))?;
        hands.hold(3000)?;
        let banner = hands.dump("rec-banner")?;
        shots.borrow_mut().push(("banner".into(), banner));
        hands.play(&mut qmp, &tap(rp_shell::recorder::banner_key(1)))?;
        hands.hold(1000)?;
        // Back to the loader through Start.
        let entries = Shell::menu_entries(true);
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(1000)?;
        hands.play(&mut qmp, &tap(Shell::menu_entry(entries - 1)))?;
        hands.hold(3000)
    };
    let out = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&run),
            then: Some("RPL END"),
            timeout: Duration::from_secs(1800),
        },
    )?;
    let log = out
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("rec: the image never came back to the loader")?;
    for l in log.lines().filter(|l| l.contains("recorder:")) {
        eprintln!("    {}", l.trim());
    }
    if crashed(log) {
        return Err(format!("rec: the image didn't return cleanly:{log}"));
    }
    let files = recordings(&sd)?;
    let [(name, file)] = &files[..] else {
        return Err(format!(
            "rec: {} recordings on the card, not one: {:?}",
            files.len(),
            files.iter().map(|f| &f.0).collect::<Vec<_>>()
        ));
    };
    let kept = root.join("target").join("capture");
    std::fs::create_dir_all(&kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    let copy = kept.join("emu-rec.rpcap");
    std::fs::write(&copy, file).map_err(|e| format!("{}: {e}", copy.display()))?;
    compare(root, name, file, &shots.borrow())
}

/// `file` (the recording `name`) replayed, each of `shots` matched to the
/// replayed screen nearest it: every one exact below the bar, or the
/// nearest written beside it.
fn compare(
    root: &Path,
    name: &str,
    file: &[u8],
    shots: &[(String, Vec<u8>)],
) -> Result<(), String> {
    // Each different screen with the moving lists' 3D areas open as it
    // was shown.
    let lists = list_scenes(file);
    let mut played: Vec<Vec<u8>> = Vec::new();
    let mut slack: Vec<Vec<[usize; 4]>> = Vec::new();
    let end = rp_legacysync::capture::play(
        file,
        None,
        rp_legacysync::capture::new_pics(),
        &mut |t, s| {
            if played.last() != Some(&s) {
                played.push(s);
                slack.push(
                    lists
                        .iter()
                        .filter(|l| l.0 <= t && t <= l.1)
                        .map(|l| l.2)
                        .collect(),
                );
            }
        },
    )
    .map_err(|e| format!("rec: {name}: {e}"))?;
    eprintln!(
        "    rec: {name}: {} bytes, {:.1} s, {} different screens replayed",
        file.len(),
        end as f64 / 1000.0,
        played.len()
    );
    let mut bad = Vec::new();
    for (shot, got) in shots.iter().filter(|(n, _)| n != "banner") {
        let best = played
            .iter()
            .enumerate()
            .map(|(i, p)| (past_slack(got, p, &slack[i]), below_bar_differ(got, p), i))
            .min();
        match best {
            Some((0, 0, i)) => eprintln!("    rec: {shot}: replayed exactly (screen {i})"),
            Some((0, n, i)) => eprintln!(
                "    rec: {shot}: replayed (screen {i}), {n} pixels a step of RGB565 off in a moving list's 3D area (the compose's own rounding), every other exact"
            ),
            Some((_, n, i)) => {
                let p = scratch(root, &format!("rec-{shot}-replayed.ppm"))?;
                let mut ppm = format!("P6\n{} {}\n255\n", rp_today::W, rp_today::H).into_bytes();
                ppm.extend_from_slice(&played[i]);
                std::fs::write(&p, ppm).map_err(|e| e.to_string())?;
                bad.push(format!(
                    "{shot}: the nearest replayed screen ({i}) differs in {n} pixels below the bar (target/emulator/rec-{shot}.ppm against {})",
                    p.display()
                ));
            }
            None => bad.push(format!("{shot}: nothing replayed")),
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("rec: {}", bad.join("; ")))
    }
}
