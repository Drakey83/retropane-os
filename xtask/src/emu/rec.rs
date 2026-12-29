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

/// The recordings on the card image: each file's name and bytes.
pub(super) fn recordings(sd: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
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
const SHOTS: [&str; 14] = [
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
    "today-after-film",
    "banner",
];

pub fn rec(root: &Path) -> Result<(), String> {
    // The last run's recording replayed again against its kept screens, no
    // emulator (`RP_REC_REPLAY=1`): a replay change checked in seconds,
    // not a 15-minute tour (the no-hour-long-gates rule).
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
    // (the chip's film half is stood in for: the emulator hasn't it)
    let bin = variant_image(root, "rp-today", ("RP_TODAY_FILM_TWIN", "1"))?;
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let sd = scratch(root, "rec-card.img")?;
    std::fs::write(&sd, super::apps::card(&release, CARD_BYTES)?.0.0)
        .map_err(|e| format!("{}: {e}", sd.display()))?;
    for (krate, stem) in [
        ("rp-film-program", crate::usb::FILMS),
        ("rp-decode", crate::usb::DECODERS),
    ] {
        let pe = release.join(format!("{krate}.pe"));
        let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        for (part, data) in super::apps::card_parts(stem, &bytes) {
            super::loader::card_put(&sd, &part, &data, "rec")?;
        }
    }
    for (path, data) in &films()? {
        super::loader::card_put(&sd, path, data, "rec")?;
    }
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
        hands.play(
            &mut qmp,
            &tap(Shell::menu_entry(Shell::menu_row("Calendar"))),
        )?;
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
        play_a_film(&hands, &mut qmp)?;
        // The screens after a film come out of the replay as before it.
        shot("today-after-film")?;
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
        let entries = Shell::menu_entries(true, false);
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
    film_events(file)?;
    compare(root, name, file, &shots.borrow())
}

/// The films on the card: 24 s of ffmpeg's test pattern, and 7 s of Windows
/// Media 9 or a film of the PC's (`RP_REC_FILM`, its path), the one played.
fn films() -> Result<[(&'static str, Vec<u8>); 2], String> {
    let (name, film) = match std::env::var_os("RP_REC_FILM") {
        None => ("Echo nine.wmv", super::videos::WMV.to_vec()),
        Some(p) => {
            let p = Path::new(&p);
            let film = std::fs::read(p).map_err(|e| format!("rec: {}: {e}", p.display()))?;
            match p.extension().and_then(|e| e.to_str()) {
                Some("wmv") => ("Echo.wmv", film),
                Some("avi") => ("Echo.avi", film),
                Some("mkv") => ("Echo.mkv", film),
                Some("mp4") => ("Echo.mp4", film),
                _ => return Err(format!("rec: {}: a .wmv, .avi, .mkv or .mp4", p.display())),
            }
        }
    };
    Ok([
        ("Films/Alpha pattern.avi", super::videos::LONG.to_vec()),
        (name, film),
    ])
}

/// A film while the screen is recorded: opened, held up, played on, sought,
/// shown full and back, left by Home.
fn play_a_film(hands: &super::apps::Hands<'_>, qmp: &mut crate::screen::Qmp) -> Result<(), String> {
    use rp_app_videos::{BAR, ROW, VIEW, bar, bar::Key as BarKey};
    use rp_draw::Rect;
    let on_bar = |k: BarKey| {
        let r = bar::PAGE.rect(k);
        Rect::new(BAR.x + r.x, BAR.y + r.y, r.w, r.h)
    };
    // The nth `line` of the log, up to 60 s.
    let logged = |line: &str, n: usize| -> Result<(), String> {
        for _ in 0..60 {
            if super::game::ram_log(hands.root, hands.wsl)?
                .matches(line)
                .count()
                >= n
            {
                return Ok(());
            }
            hands.hold(1000)?;
        }
        Err(format!("rec: {n} of \"{line}\" never came in the log"))
    };
    let count = |line: &str| -> Result<usize, String> {
        Ok(super::game::ram_log(hands.root, hands.wsl)?
            .matches(line)
            .count())
    };
    const PICTURE: &str = "films: the picture at";
    hands.play(qmp, &tap(rp_shell::START))?;
    hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
    hands.hold(6000)?;
    hands.play(qmp, &tap(Rect::new(VIEW.x, VIEW.y, VIEW.w, ROW)))?;
    hands.hold(4000)?;
    // Held up, and on.
    hands.play(qmp, &tap(on_bar(BarKey::Go)))?;
    hands.hold(1500)?;
    hands.play(qmp, &tap(on_bar(BarKey::Go)))?;
    // A jump back along the bar.
    let seek = on_bar(BarKey::Seek);
    let n = count(PICTURE)?;
    hands.play(qmp, &tap(Rect::new(seek.x + seek.w / 8, seek.y + 8, 2, 2)))?;
    logged(PICTURE, n + 1)?;
    hands.play(qmp, &tap(on_bar(BarKey::Whole)))?;
    logged("films: full screen up", 1)?;
    hands.hold(2500)?;
    hands.press_key(qmp, "f4")?;
    hands.hold(1500)?;
    hands.play(qmp, &[Input::Key(Key::Home)])
}

/// The recording says which film played, and what became of it: every step
/// of [`play_a_film`], in its order, naming a film of the card by its path
/// and size (`event::FILM`: 18 bytes, then the path).
fn film_events(file: &[u8]) -> Result<(), String> {
    const FILM: u8 = 26;
    const HEAD: usize = 18;
    let (closed, playing, paused, whole) = (0u8, 1u8, 2u8, 1u8);
    let films = films()?;
    let mut p =
        rp_capture::player::Player::new(file).map_err(|e| format!("rec: the recording: {e:?}"))?;
    let mut seen: Vec<(u64, u8, u8, u32, u16)> = Vec::new();
    while let Ok(Some(i)) = p.read() {
        let rp_capture::player::Item::Event {
            kind: FILM,
            data,
            t,
        } = i
        else {
            continue;
        };
        let Some((head, path)) = data.split_at_checked(HEAD) else {
            return Err(format!("rec: a film event of {} bytes", data.len()));
        };
        let word =
            |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let half = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
        let path = String::from_utf8_lossy(path).into_owned();
        eprintln!(
            "    rec: {t} ms: film state {} flags {} at {},{} {} x {}, {} ms in, {} bytes, {path:?}",
            head[0],
            head[1],
            half(2),
            half(4),
            half(6),
            half(8),
            word(10),
            word(14)
        );
        if head[0] != closed {
            let known = films.iter().any(|(name, data)| {
                path.trim_start_matches(['/', '\\']).replace('\\', "/") == *name
                    && usize::try_from(word(14)) == Ok(data.len())
            });
            if !known {
                return Err(format!(
                    "rec: no film of the card: {path:?}, {} bytes",
                    word(14)
                ));
            }
        }
        seen.push((t, head[0], head[1], word(10), half(6)));
    }
    // Each step after the one before it.
    let mut from = 0;
    // (state and flags, a jump back, its width on the panel)
    type Is<'a> = &'a dyn Fn((u8, u8), bool, u16) -> bool;
    let steps: [(&str, Is<'_>); 7] = [
        ("plays", &|e, _, w| e == (playing, 0) && w > 0),
        ("is held up", &|e, _, w| e == (paused, 0) && w > 0),
        ("plays on", &|e, _, _| e == (playing, 0)),
        ("jumps back", &|(state, _), back, _| state != closed && back),
        ("is full", &|(state, flags), _, w| {
            state != closed && flags & whole != 0 && w > 0
        }),
        ("is on the page again", &|(state, flags), _, w| {
            state != closed && flags & whole == 0 && w > 0
        }),
        // (Home puts it away: it plays on, heard)
        ("is off the screen after Home", &|(state, _), _, w| {
            state == closed || w == 0
        }),
    ];
    for (what, is) in steps {
        let next = (from..seen.len()).find(|&k| {
            let (t, state, flags, ms, wide) = seen[k];
            // (its place in time runs on by itself while it plays)
            let back = k > 0 && {
                let (t0, before, _, ms0, _) = seen[k - 1];
                let on = if before == playing { t - t0 } else { 0 };
                u64::from(ms) + 500 < u64::from(ms0) + on
            };
            is((state, flags & whole), back, wide)
        });
        let Some(k) = next else {
            return Err(format!("rec: no event where the film {what}: {seen:?}"));
        };
        from = k + 1;
    }
    // A change is an event, not every frame.
    if seen.len() > 60 {
        return Err(format!("rec: {} events for one short film", seen.len()));
    }
    Ok(())
}

/// `file` (the recording `name`) replayed, each of `shots` matched to the
/// replayed screen nearest it: every one exact below the bar, or the
/// nearest written beside it.
/// `cargo xtask rec-replay <file.rpcap>`: a kept recording replayed on
/// the PC, every screen it shows written with its time to
/// `target/emulator/rec-dump/` (what an emulator check's replay saw,
/// looked at without running it again).
pub fn replay(root: &Path, file: &Path) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    // SAFETY-free: the dump is asked of `compare` by its own switch.
    unsafe_free_dump();
    compare(root, &file.display().to_string(), &bytes, &[])
}

/// Turns `compare`'s dump on for this process.
fn unsafe_free_dump() {
    // Edition 2024 makes `set_var` unsafe; the dump's switch is read once,
    // so the replay asks for it by name instead.
    DUMP.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// `compare`'s dump asked for by `replay` (else `RP_REC_DUMP`).
static DUMP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn compare(
    root: &Path,
    name: &str,
    file: &[u8],
    shots: &[(String, Vec<u8>)],
) -> Result<(), String> {
    // `RP_REC_DUMP=1`: every screen the replay shows written with its time
    // (target/emulator/rec-dump/<ms>-<n>.ppm), to see what it drew.
    // `RP_REC_WINDOWS=from-to,...` (ms of the recording): those times only
    // (a long recording whole is gigabytes).
    let windows: Vec<(u64, u64)> = std::env::var("RP_REC_WINDOWS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|w| {
            let (a, b) = w.split_once('-')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .collect();
    let dump = (std::env::var_os("RP_REC_DUMP").is_some()
        || DUMP.load(std::sync::atomic::Ordering::Relaxed))
    .then(|| {
        let d = root.join("target/emulator/rec-dump");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::create_dir_all(&d);
        d
    });
    let mut played: Vec<Vec<u8>> = Vec::new();
    let end = rp_legacysync::capture::play(
        file,
        None,
        rp_legacysync::capture::new_pics(),
        &mut |t, s| {
            let wanted = windows.is_empty() || windows.iter().any(|&(a, b)| (a..=b).contains(&t));
            if let Some(dir) = dump.as_ref().filter(|_| wanted) {
                let mut ppm = format!("P6\n{} {}\n255\n", rp_today::W, rp_today::H).into_bytes();
                ppm.extend_from_slice(&s);
                let _ = std::fs::write(dir.join(format!("{t:06}-{:03}.ppm", played.len())), ppm);
            }
            // Each different screen once.
            if played.last() != Some(&s) {
                played.push(s);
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
            .map(|(i, p)| (below_bar_differ(got, p), i))
            .min();
        match best {
            Some((0, i)) => eprintln!("    rec: {shot}: replayed exactly (screen {i})"),
            Some((n, i)) => {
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
