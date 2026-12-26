//! `cargo xtask emu-videos` (R1111, ADR-0042): the Videos app on the image
//! in the emulator, a film opened from its list, sought, shown full and
//! left again, minimized and closed, as the owner would do it.
//!
//! The emulator's 2700G models the video plane and not the decoder or the
//! chip's register list, so the image is the check's own build
//! (`RP_TODAY_FILM_TWIN`): the driver's twin draws each picture in RAM and
//! it is copied to the frame the plane shows. The engine's program, its
//! wall, the cards, the threads, the sound's road, the planes and the app
//! are the shipped ones. How fast it is only the X51v says.

use super::apps::{Hands, card_parts, tap};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app_videos::bar::Key as BarKey;
use rp_app_videos::{BAR, FILM, FULL_AT, ROW, VIEW, bar};
use rp_draw::Rect;
use rp_shell::{Input, Shell};

/// The films on the card: 24 s of ffmpeg's test pattern, two of 2 s, and
/// one that is no film.
const LONG: &[u8] = include_bytes!("../../../services/video/testdata/long.avi");
const AVI: &[u8] = include_bytes!("../../../services/video/testdata/small.avi");
const MP4: &[u8] = include_bytes!("../../../services/video/testdata/small.mp4");
const W: usize = rp_today::W;

/// Pixels of `r` that differ between two screens.
fn differ(a: &[u8], b: &[u8], r: Rect) -> usize {
    (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| 3 * (usize::from(y) * W + usize::from(x))))
        .filter(|&i| a[i..i + 3] != b[i..i + 3])
        .count()
}

/// Different colors in `r`, up to 65.
fn colors(a: &[u8], r: Rect) -> usize {
    let mut seen = std::collections::HashSet::new();
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let i = 3 * (usize::from(y) * W + usize::from(x));
            seen.insert([a[i], a[i + 1], a[i + 2]]);
            if seen.len() > 64 {
                return seen.len();
            }
        }
    }
    seen.len()
}

/// Where a tap opens the shade: beside Start, on the bar. (The bar's middle
/// is the speaker's while the clock is wide: 12:02 PM opened the volume,
/// 2026-12-26.)
const SHADE: Rect = Rect::new(rp_shell::shade::BAR.x + 4, 8, 4, 4);

/// How many of the 24 s film's six color bars stand where they do in `like`
/// (the film on the page, right): the color most of a bar has there is on a
/// fifth of it here too. What moves over them leaves that much. In kit 20's
/// garbled picture made here one bar did; in ten right ones five or six.
fn bars(like: &[u8], a: &[u8]) -> usize {
    let bar = |s: &[u8], k: usize| {
        let mut seen = std::collections::HashMap::new();
        let x0 = 60 + (2 * k + 1) * 160 / 12 - 5;
        for y in 152..232 {
            for x in x0..x0 + 10 {
                let i = 3 * (y * W + x);
                *seen
                    .entry([s[i] >> 5, s[i + 1] >> 5, s[i + 2] >> 5])
                    .or_insert(0usize) += 1;
            }
        }
        seen
    };
    (0..6)
        .filter(|&k| {
            let most = bar(like, k).into_iter().max_by_key(|c| (c.1, c.0));
            most.is_some_and(|(c, _)| bar(a, k).get(&c).is_some_and(|&n| n >= 160))
        })
        .count()
}

/// The check.
pub fn videos(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image(root, "rp-today", ("RP_TODAY_FILM_TWIN", "1"))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (disk, _) = super::apps::card(&release, 64 * 1024 * 1024)?;
    let sd = scratch(root, "videos-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    for (krate, stem) in [
        ("rp-film-program", crate::usb::FILMS),
        ("rp-decode", crate::usb::DECODERS),
    ] {
        let pe = release.join(format!("{krate}.pe"));
        let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        for (part, data) in card_parts(stem, &bytes) {
            super::loader::card_put(&sd, &part, &data, "videos")?;
        }
    }
    for (path, data) in [
        ("Films/Alpha pattern.avi", LONG),
        ("Films/Trips/Beta small.mp4", MP4),
        ("Gamma small.avi", AVI),
        ("Not a film.avi", &[7; 5000][..]),
    ] {
        super::loader::card_put(&sd, path, data, "videos")?;
    }
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let shots = root.join("target").join("emu-videos");
    std::fs::create_dir_all(&shots).map_err(|e| e.to_string())?;
    let keep = |name: &str, rgb: &[u8]| -> Result<(), String> {
        let png = crate::ui_preview::png_rgb(W as u32, rp_today::H as u32, rgb);
        std::fs::write(shots.join(format!("{name}.png")), png).map_err(|e| e.to_string())
    };
    let failed: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
    let log = || super::game::ram_log(hands.root, hands.wsl);
    // Until the run log has `n` of `what`, 90 s of the image's time.
    let logged = |what: &str, n: usize| -> Result<(), String> {
        for _ in 0..180 {
            if log()?.matches(what).count() >= n {
                return Ok(());
            }
            hands.hold(500)?;
        }
        Err(format!("videos: {n} of {what:?} never in the run log"))
    };
    let walk = |qmp: &mut crate::screen::Qmp| -> Result<(), String> {
        let shot = |name: &str| -> Result<Vec<u8>, String> {
            let rgb = hands.dump(name)?;
            keep(name, &rgb)?;
            Ok(rgb)
        };
        // The screen by `ok`, 60 s of the image's time at most.
        let until = |name: &str, ok: &dyn Fn(&[u8]) -> bool| -> Result<Vec<u8>, String> {
            for _ in 0..120 {
                if ok(&hands.dump(name)?) {
                    return shot(name);
                }
                hands.hold(500)?;
            }
            shot(name)?;
            Err(format!("videos: {name} never came"))
        };
        hands.hold(3000)?;
        // The owner's case on kit 20: apps open already, each with its
        // picture for the switcher in the 2700G's memory.
        for app in [
            "Music",
            "Contacts",
            "Calculator",
            "Notes",
            "Calendar",
            "Tasks",
        ] {
            hands.play(qmp, &tap(rp_shell::START))?;
            hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row(app))))?;
            hands.hold(2500)?;
            shot(app)?;
            hands.press_key(qmp, "f4")?;
            hands.hold(1500)?;
        }
        // Settings' list under a finger, as it is before any film: from its
        // top, the same way each time.
        let list = |qmp: &mut crate::screen::Qmp, name: &str| -> Result<Vec<u8>, String> {
            let drag = |a: i32, b: i32| {
                let mut steps = vec![Input::PenDown {
                    x: 100,
                    y: a as u16,
                }];
                steps.extend((1..=8).map(|k| Input::PenMove {
                    x: 100,
                    y: (a + (b - a) * k / 8) as u16,
                }));
                steps
            };
            hands.play(qmp, &tap(rp_shell::START))?;
            hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Settings"))))?;
            hands.hold(3_000)?;
            // (at the labels: from the sliders' own column it moved Shade.
            // Twice: the page is kept where it was left the last time)
            for _ in 0..2 {
                let mut up = drag(200, 520);
                up.push(Input::PenUp { x: 100, y: 520 });
                hands.play(qmp, &up)?;
                hands.hold(2_000)?;
            }
            hands.play(qmp, &drag(500, 260))?;
            hands.hold(1_000)?;
            let s = shot(name)?;
            hands.play(qmp, &[Input::PenUp { x: 100, y: 260 }])?;
            hands.hold(1_500)?;
            hands.press_key(qmp, "f4")?;
            hands.hold(1_500)?;
            Ok(s)
        };
        let list_before = list(qmp, "list-before")?;
        // Start, Videos: it opens on a film, held up, the rest learned.
        hands.play(qmp, &tap(rp_shell::START))?;
        hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
        until("page", &|s| colors(s, FILM) > 16)?;
        hands.hold(6000)?;
        let page = shot("page")?;
        let lent = log()?;
        if lent.contains("films: no room") || !lent.contains("films: 6 frames of 184320 bytes") {
            return Err("videos: with seven apps open a small film has no six frames".into());
        }
        // Both rows on the page have their film's picture.
        let pictures = (0..VIEW.h / ROW)
            .map(|k| Rect::new(VIEW.x + 8, VIEW.y + k * ROW + 5, 96, 54))
            .filter(|&r| colors(&page, r) > 16)
            .count();
        if pictures != 2 {
            return Err(format!(
                "videos: {pictures} of the list's 2 rows have their film's picture"
            ));
        }
        // Still: held up, nothing on it moves.
        hands.hold(1500)?;
        let again = hands.dump("again")?;
        if differ(&page, &again, FILM) > 0 {
            return Err("videos: the film opened moves, held up".into());
        }
        // The first row's film: it opens and plays (its pictures move).
        let row = Rect::new(VIEW.x, VIEW.y, VIEW.w, ROW);
        hands.play(qmp, &tap(row))?;
        until("other", &|s| {
            // (the emulator doesn't enlarge a plane: 160 x 120 against 96 x 80)
            differ(s, &page, FILM) > 5_000
        })?;
        hands.hold(3000)?;
        // The long one again: the bar's previous (the list goes on from the
        // film that is up, so it is its last row now).
        let long = |s: &str| s.contains("(160 x 120)");
        let last = |l: &str| -> String {
            l.lines()
                .rfind(|l| l.contains("films: the picture at"))
                .unwrap_or("")
                .to_string()
        };
        if !long(&last(&log()?)) {
            let k = bar::PAGE.rect(BarKey::Back);
            hands.play(qmp, &tap(Rect::new(BAR.x + k.x, BAR.y + k.y, k.w, k.h)))?;
        }
        let playing = until("plays", &|s| colors(s, FILM) > 16)?;
        hands.hold(4000)?;
        if !long(&last(&log()?)) {
            return Err(format!(
                "videos: the 24 s film never opened: {}",
                last(&log()?)
            ));
        }
        let moved = shot("moved")?;
        if differ(&playing, &moved, FILM) < 500 {
            return Err("videos: it doesn't play: 4 s later the same picture".into());
        }
        // A tap at three quarters of the seek bar.
        let n = log()?.matches("films: the picture at").count();
        let (sx, sw) = {
            let r = bar::PAGE.rect(BarKey::Seek);
            (BAR.x + r.x, r.w)
        };
        let y = BAR.y + bar::PAGE.rect(BarKey::Seek).y + 8;
        let x = sx + sw * 3 / 4;
        hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
        logged("films: the picture at", n + 1)?;
        let place = |l: &str| -> u32 {
            l.split("the picture at ")
                .nth(1)
                .and_then(|r| r.split(' ').next()?.parse().ok())
                .unwrap_or(0)
        };
        let at = place(&last(&log()?));
        if !(15_000..=21_000).contains(&at) {
            return Err(format!(
                "videos: sought to 3/4 of 24 s, it stands at {at} ms"
            ));
        }
        shot("sought")?;
        let whole = bar::PAGE.rect(BarKey::Whole);
        let whole = Rect::new(BAR.x + whole.x, BAR.y + whole.y, whole.w, whole.h);
        // Its frames came with the pool filled to the last 64 KB (this
        // build's first time): the open apps' pictures gave way, and the
        // full screen's bar asks the pool for nothing.
        logged("films: the check fills the pool", 1)?;
        let text = log()?;
        let line = text
            .lines()
            .find(|l| l.contains("films: 6 frames of 184320 bytes lent; given way:"))
            .ok_or("videos: no six frames with the pool filled")?;
        eprintln!("    {line}");
        if line.contains(" 0 pages, 0 open apps' pictures") {
            return Err("videos: the pool was full, yet nothing gave way".into());
        }
        // Back near its start (room to play on), held up, then full:
        // turned, over the whole panel.
        let n = log()?.matches("films: the picture at").count();
        let x = sx + sw / 8;
        hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
        logged("films: the picture at", n + 1)?;
        let go = bar::PAGE.rect(BarKey::Go);
        hands.play(qmp, &tap(Rect::new(BAR.x + go.x, BAR.y + go.y, go.w, go.h)))?;
        // (past the sound chip's 5 s, in the window)
        hands.hold(6500)?;
        let held = shot("held")?;
        hands.play(qmp, &tap(whole))?;
        let foot = Rect::new(60, 590, 300, 40);
        until("full", &|s| {
            differ(s, &held, foot) > usize::from(foot.w) * 20
        })?;
        // Held up, the bar stays; played on, it goes by itself.
        let bar_at = Rect::new(FULL_AT.0, FULL_AT.1, 84, 616);
        let go_full = bar::FULL.rect(BarKey::Go);
        let turned = |r: Rect| Rect::new(FULL_AT.0 + r.y, FULL_AT.1 + 616 - r.x - r.w, r.h, r.w);
        hands.hold(4500)?;
        if colors(&shot("full-held")?, bar_at) < 16 {
            return Err("videos: the bar left a film held up".into());
        }
        hands.play(qmp, &tap(turned(go_full)))?;
        until("full-bare", &|s| colors(s, bar_at) < 4)?;
        // A tap: the bar in again, and out.
        hands.play(qmp, &tap(Rect::new(180, 300, 40, 40)))?;
        until("full-bar", &|s| colors(s, bar_at) > 16)?;
        until("full-plays", &|s| colors(s, bar_at) < 4)?;
        // Back leaves full screen first, the page as it was.
        hands.press_key(qmp, "f4")?;
        let page_part = Rect::new(VIEW.x + 110, VIEW.y + 4, 200, 120);
        until("back", &|s| differ(s, &held, page_part) == 0)?;
        // Again, and again: up every time, on the memory it has.
        for k in 2..=3 {
            hands.play(qmp, &tap(whole))?;
            logged("films: full screen up", k)?;
            hands.hold(2500)?;
            shot(&format!("full-{k}"))?;
            if k == 2 {
                // The volume over it, from the film's own bar, and away.
                // (a tap while the bar is up puts it away: it stays 3 s,
                // and the hold above is shorter on some runs)
                let sound = turned(bar::FULL.rect(BarKey::Sound));
                until("full-sound-bare", &|s| colors(s, bar_at) < 4)?;
                hands.play(qmp, &tap(Rect::new(180, 300, 40, 40)))?;
                let bare = until("full-sound-bar", &|s| colors(s, bar_at) > 16)?;
                hands.play(qmp, &tap(sound))?;
                hands.hold(500)?;
                if differ(&bare, &shot("full-sound")?, bar_at) < 200 {
                    return Err("videos: no volume over the full screen".into());
                }
                hands.play(qmp, &tap(sound))?;
                hands.hold(500)?;
            }
            hands.press_key(qmp, "f4")?;
            until("back-again", &|s| differ(s, &held, page_part) == 0)?;
        }
        if bars(&playing, &hands.dump("after-full")?) < 4 {
            return Err("videos: back from the full screen, the film is garbled".into());
        }
        // Near its start again, playing; then Home: minimized, it is heard
        // on (the owner 2026-12-25) with none of the 2700G.
        let n = log()?.matches("films: the picture at").count();
        let x = sx + sw / 8;
        hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
        logged("films: the picture at", n + 1)?;
        let from = place(&last(&log()?));
        let early = shot("early")?;
        hands.hold(1500)?;
        if differ(&early, &hands.dump("early-on")?, FILM) < 200 {
            hands.play(qmp, &tap(Rect::new(BAR.x + go.x, BAR.y + go.y, go.w, go.h)))?;
        }
        hands.press_key(qmp, "f4")?;
        logged("films: seen for", 1)?;
        hands.hold(5000)?;
        shot("home")?;
        if log()?.contains("films: shut at") {
            return Err("videos: minimized, its film was shut".into());
        }
        // Back: on from what is heard.
        let n = log()?.matches("films: the picture at").count();
        hands.play(qmp, &tap(rp_shell::START))?;
        hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
        logged("films: heard alone for", 1)?;
        logged("films: the picture at", n + 1)?;
        let on = place(&last(&log()?));
        if !(from + 4_000..from + 20_000).contains(&on) {
            return Err(format!(
                "videos: minimized at {from} ms for 5 s and more, it came back at {on} ms"
            ));
        }
        until("returned", &|s| colors(s, FILM) > 16)?;
        // Sought, and Home the moment its picture is there: its sound is
        // still on its way (kit 20's closing at 5.7 fps on the X51v). The
        // glide's line says what the closing waited for.
        hands.hold(1500)?;
        let n = log()?.matches("films: the picture at").count();
        let glides = log()?.matches("glide at").count();
        let x = sx + sw / 4;
        hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
        for _ in 0..200 {
            if log()?.matches("films: the picture at").count() > n {
                break;
            }
            hands.hold(50)?;
        }
        hands.press_key(qmp, "f4")?;
        logged("films: the picture at", n + 1)?;
        logged("films: seen for", 2)?;
        logged("glide at", glides + 1)?;
        hands.hold(2000)?;
        hands.play(qmp, &tap(rp_shell::START))?;
        hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
        logged("films: heard alone for", 2)?;
        logged("films: the picture at", n + 2)?;
        until("returned-again", &|s| colors(s, FILM) > 16)?;
        // What the shell draws over a film that plays: the shade, Start and
        // the volume come and go, the film right after each; then the open apps from
        // the shade, the 3D core's scene straight from the film, and back.
        let mut torn = 0;
        for (name, key) in [
            ("shade", SHADE),
            ("start", rp_shell::START),
            // (the title bar's speaker: the volume)
            ("volume", Rect::new(258, 6, 24, 24)),
        ] {
            hands.play(qmp, &tap(key))?;
            hands.hold(1_500)?;
            let over = shot(&format!("film-{name}"))?;
            if differ(&playing, &over, Rect::new(0, 40, 480, 72)) < 5_000 {
                return Err(format!("videos: {name} never came over the film"));
            }
            // Nothing under the volume changes but the film and its bar: the
            // list below stands still at any moment it is looked at.
            let mut under = Vec::new();
            for _ in 0..if name == "volume" { 12 } else { 0 } {
                hands.hold(130)?;
                under.push(hands.dump(&format!("under-{}", under.len()))?);
            }
            // (the same tap again: Home closes it too, and goes on to Today)
            hands.play(qmp, &tap(key))?;
            hands.hold(1_500)?;
            let after = shot(&format!("film-after-{name}"))?;
            if bars(&playing, &after) < 4 {
                return Err(format!("videos: after {name} the film is garbled"));
            }
            let list = Rect::new(8, 470, 464, 126);
            for (k, u) in under.iter().enumerate() {
                let n = differ(&after, u, list);
                println!("    videos: under the volume, look {k}: {n} pixels of the list differ");
                torn += u32::from(n > 0);
            }
        }
        // (near its start again: it would end under the switcher)
        let shown = log()?.matches("films: the picture at").count();
        hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
        logged("films: the picture at", shown + 1)?;
        hands.hold(1_000)?;
        let shown = log()?.matches("films: the picture at").count();
        hands.play(qmp, &tap(SHADE))?;
        hands.hold(1_000)?;
        hands.play(qmp, &tap(rp_shell::shade::apps_key(true)))?;
        logged("switcher: opened, ", 1)?;
        hands.hold(1_500)?;
        shot("film-switcher")?;
        // (the film's card is in front: Home would leave for Today)
        hands.press_key(qmp, "ret")?;
        logged("films: the picture at", shown + 1)?;
        hands.hold(2_000)?;
        if bars(&playing, &shot("film-after-switcher")?) < 4 {
            return Err("videos: after the switcher the film is garbled".into());
        }
        // Its X: the film ends, and all is given back.
        hands.play(qmp, &tap(rp_shell::CAPTION_X))?;
        logged("films: shut at", 1)?;
        hands.hold(1500)?;
        shot("closed")?;
        // Home: what gave way is drawn again before anyone looks, then the
        // switcher has them all; and a list dragged, the 3D core's first
        // scene over what the film left in its memory.
        hands.hold(20_000)?;
        shot("today")?;
        hands.play(qmp, &tap(SHADE))?;
        hands.hold(1_000)?;
        hands.play(qmp, &tap(rp_shell::shade::apps_key(true)))?;
        logged("switcher: opened, 7 pictures held", 1)?;
        hands.hold(1_500)?;
        shot("switcher")?;
        hands.press_key(qmp, "f4")?;
        hands.hold(1_500)?;
        let n = log()?.matches("3d list: ").count();
        let after = list(qmp, "list-after")?;
        let text = log()?;
        for l in text.lines().filter(|l| l.contains("3d list: ")).skip(n) {
            eprintln!("    {}", l.trim());
        }
        // (under the title bar, whose clock has gone on)
        let under = Rect::new(0, 36, 480, 604);
        let off = differ(&list_before, &after, under);
        eprintln!("    a dragged list before any film and after: {off} pixels differ");
        if off > 0 {
            return Err(format!(
                "videos: the same list dragged after the films differs in {off} pixels"
            ));
        }
        if torn > 0 {
            return Err(format!(
                "videos: the list under the open volume was wrong at {torn} of 12 looks"
            ));
        }
        Ok(())
    };
    let run = || -> Result<(), String> {
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        if let Err(e) = walk(&mut qmp) {
            *failed.borrow_mut() = Some(e);
            for _ in 0..2 {
                hands.press_key(&mut qmp, "f4").ok();
            }
        }
        hands.hold(1500)?;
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
            // (the image alone took 13 minutes to go over with two other
            // emulators at work)
            timeout: Duration::from_secs(3000),
        },
    )?;
    let log = out
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("videos: the image never came back to the loader")?;
    let kept = scratch(root, "videos-runlog.txt")?;
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    for l in log.lines().filter(|l| l.contains("films: ")) {
        eprintln!("    {}", l.trim());
    }
    if let Some(e) = failed.borrow().clone() {
        return Err(format!("{e} ({}, {})", kept.display(), shots.display()));
    }
    if crashed(log) || log.contains("did not return") || log.contains("LAYER STUCK") {
        return Err(format!("videos: not a clean run ({})", kept.display()));
    }
    let (used, size) = check_stack(log)?.ok_or("videos: no stack depth in the log")?;
    eprintln!(
        "    videos OK: a film opened from the list, sought, full and back, minimized and back, closed; the stack's deepest {used} of {size}"
    );
    Ok(())
}
