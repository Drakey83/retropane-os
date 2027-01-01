//! `cargo xtask emu-videos` (R1111, ADR-0042): the Videos app on the image
//! in the emulator, a film opened from its list, sought, shown full and
//! left again, minimized and closed, as the user would do it.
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

/// The films on the card: 24 s of ffmpeg's test pattern, two of 2 s, 6 s of
/// MPEG-2 with AC-3 sound as a recorder keeps it, 7 s of Windows Media 9, and
/// one that is no film.
pub(super) const LONG: &[u8] = include_bytes!("../../../services/video/testdata/long.avi");
pub(super) const AVI: &[u8] = include_bytes!("../../../services/video/testdata/small.avi");
const MP4: &[u8] = include_bytes!("../../../services/video/testdata/small.mp4");
const TS: &[u8] = include_bytes!("../../../services/video/testdata/tape.ts");
pub(super) const WMV: &[u8] = include_bytes!("../../../services/video/testdata/echo.wmv");
const FLV: &[u8] = include_bytes!("../../../services/video/testdata/page.flv");
const MOV: &[u8] = include_bytes!("../../../services/video/testdata/shoot.mov");
const MKV: &[u8] = include_bytes!("../../../services/video/testdata/anime.mkv");
const VGA: &[u8] = include_bytes!("../../../services/video/testdata/vga.avi");
const W: usize = rp_today::W;

/// Whether this line says a small film was lent frames enough: the player
/// starts none on fewer than five.
fn small_lent(line: &str) -> bool {
    (5..=6).any(|n| {
        line.contains(&format!(
            "films: {n} frames of 184320 bytes lent; given way:"
        ))
    })
}

/// Pixels of `r` that differ between two screens.
pub(super) fn differ(a: &[u8], b: &[u8], r: Rect) -> usize {
    (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| 3 * (usize::from(y) * W + usize::from(x))))
        .filter(|&i| a[i..i + 3] != b[i..i + 3])
        .count()
}

/// Different colors in `r`, up to 65.
pub(super) fn colors(a: &[u8], r: Rect) -> usize {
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

/// The ring's card alone (`RP_FILM_CARD=1`, findings 11, 12 and 21): turned
/// to by the D-pad, a film played on it, held, a row's film, heard on from
/// Today, seen again on the page, then in the app and back by its Back.
fn on_card(
    hands: &Hands,
    qmp: &mut crate::screen::Qmp,
    shot: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    logged: &dyn Fn(&str, usize) -> Result<(), String>,
) -> Result<(), String> {
    const SEEN: &str = "films: the picture at";
    let log = || super::game::ram_log(hands.root, hands.wsl);
    let count = |what: &str| -> Result<usize, String> { Ok(log()?.matches(what).count()) };
    let (x, w, h) = rp_app::system::FILM_CARD;
    let film = Rect::new(x, 52, w, h);
    let plays = |name: &str, want: bool| -> Result<(), String> {
        let a = shot(name)?;
        hands.hold(1_500)?;
        let n = differ(&a, &shot(&format!("{name}-on"))?, film);
        eprintln!("    {name}: {n} pixels of the film moved in 1.5 s");
        if (n >= 500) == want {
            Ok(())
        } else {
            Err(format!("videos: {name}: {n} pixels moved, playing: {want}"))
        }
    };
    // (the soft keys turn the ring whatever has the focus; a page's first
    // D-pad press only puts it on something: Applications kept them)
    let soft = |right: bool| {
        let x = if right { rp_today::W as u16 - 160 } else { 0 };
        tap(Rect::new(x, rp_today::H as u16 - 40, 160, 40))
    };
    for k in 0..4 {
        if k == 0 {
            hands.press_key(qmp, "right")?;
        } else {
            hands.play(qmp, &soft(true))?;
        }
        hands.hold(1_500)?;
        shot(&format!("turn-{k}"))?;
    }
    hands.hold(4_000)?;
    plays("card", false)?;
    hands.play(qmp, &tap(film))?;
    logged(SEEN, 1)?;
    hands.hold(1_000)?;
    plays("card-plays", true)?;
    hands.play(qmp, &tap(film))?;
    logged("films: shut at", 1)?;
    hands.hold(2_000)?;
    plays("card-held", false)?;
    // The second row's film: the large one from then on.
    hands.play(qmp, &tap(Rect::new(200, 380, 20, 10)))?;
    logged(SEEN, 2)?;
    hands.hold(1_000)?;
    shot("card-row")?;
    // Home: heard on; the page again: seen on it.
    hands.play(qmp, &tap(film))?;
    logged("films: shut at", 2)?;
    hands.hold(2_000)?;
    hands.play(qmp, &tap(film))?;
    logged(SEEN, 3)?;
    let (n, unseen) = (count(SEEN)?, count("films: seen for")?);
    hands.play(qmp, &soft(false))?;
    logged("films: seen for", unseen + 1)?;
    hands.hold(500)?;
    shot("card-left")?;
    hands.play(qmp, &soft(true))?;
    logged(SEEN, n + 1)?;
    hands.hold(500)?;
    shot("card-again")?;
    // The app (ALL FILMS), and its Back.
    let n = count(SEEN)?;
    hands.play(qmp, &tap(Rect::new(230, 500, 20, 10)))?;
    hands.hold(3_000)?;
    shot("card-to-app")?;
    // (its left soft key)
    hands.play(qmp, &soft(false))?;
    hands.hold(3_000)?;
    shot("app-to-card")?;
    eprintln!(
        "    pictures shown after the app and back: {}",
        count(SEEN)? - n
    );
    hands.press_key(qmp, "f4")?;
    hands.hold(1_500)
}

/// The check.
pub fn videos(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let loader = raw_image(root, "rp-loader")?;
    // One film by itself (`RP_FILM_ALONE`, a file on the PC): nobody opens it,
    // the image does, says what the processor gave it and goes back.
    let alone = std::env::var_os("RP_FILM_ALONE").map(PathBuf::from);
    let alone = match &alone {
        Some(p) => Some(std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?),
        None => None,
    };
    let said = alone.as_ref().map(|f| format!("clip.wmv:{}", f.len()));
    let mut envs = vec![("RP_TODAY_FILM_TWIN", "1")];
    if let Some(said) = &said {
        envs.extend([("RP_TODAY_AUTO_APP", "9"), ("RP_TODAY_AUTO_FILM", said)]);
        // (`RP_FILM_RACE`: with nothing pacing it, for the decoder's speed)
        if std::env::var_os("RP_FILM_RACE").is_some() {
            envs.push(("RP_TODAY_FILM_RACE", "1"));
        }
    }
    if alone.is_some() {
        // the X51v's own: the same but for the stand-in of the film chip
        let own = variant_image_envs(root, "rp-today", &envs[1..])?;
        eprintln!("    videos: the X51v's: {}", own.display());
    }
    let image = variant_image_envs(root, "rp-today", &envs)?;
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
    // The 24 s film as the owner's that no seek worked in, or
    // (`RP_FILM_NO_INDEX=1`) as one never finished; the other two are plain.
    let long = if std::env::var_os("RP_FILM_NO_INDEX").is_some() {
        let at = LONG.windows(4).rposition(|w| w == b"idx1");
        LONG[..at.unwrap_or(LONG.len())].to_vec()
    } else {
        odd_index(LONG)?
    };
    // The game the card opens: the check's own, which leaves by itself.
    let probe = release.join("rp-game-probe.pe");
    let probe = std::fs::read(&probe).map_err(|e| format!("{}: {e}", probe.display()))?;
    let stem = rp_today::program::GAMES[0].stem;
    for (part, data) in card_parts(&String::from_utf8_lossy(&stem), &probe) {
        super::loader::card_put(&sd, &part, &data, "videos")?;
    }
    for (path, data) in [
        ("Films/Alpha pattern.avi", &long[..]),
        ("Films/Trips/Beta small.mp4", MP4),
        ("Gamma small.avi", AVI),
        ("Delta tape.ts", TS),
        ("Echo nine.wmv", WMV),
        ("Not a film.avi", &[7; 5000][..]),
        ("Papa page.flv", FLV),
        ("Quebec shoot.mov", MOV),
        ("Romeo anime.mkv", MKV),
        ("Sierra large.avi", VGA),
        // (the game's own folder, as the Games card looks for it, R682)
        ("Ports/valve/probe.txt", b"the probe game"),
    ] {
        super::loader::card_put(&sd, path, data, "videos")?;
    }
    if let Some(film) = &alone {
        super::loader::card_put(&sd, "rp-drivers-film/clip.wmv", film, "videos")?;
    }
    // Films too large to keep (`RP_FILM_DISC`, the folder they were made in):
    // a disc's 720 x 480, and Windows Media at 24.09 pictures a second and
    // 512 x 384. Its 720 x 576 lies in the list too and must be passed over:
    // the emulator's build has no room for its frames (`film.rs`'s STEPS), so
    // only the X51v can show one (R1251).
    let disc = std::env::var_os("RP_FILM_DISC").map(std::path::PathBuf::from);
    for (path, file) in [
        ("Tango ntsc.avi", "ntsc.avi"),
        ("Uniform pal.avi", "pal.avi"),
        ("Victor nine.wmv", "nine-2409.wmv"),
        ("Whiskey eight.wmv", "eight-512.wmv"),
    ] {
        if let Some(d) = &disc {
            let film = std::fs::read(d.join(file)).map_err(|e| format!("videos: {file}: {e}"))?;
            super::loader::card_put(&sd, path, &film, "videos")?;
        }
    }
    // A kept list as kit 21 left it (`RP_FILM_KEPT`, a file on the PC): its
    // refused film must be tried again by itself.
    if let Some(kept) = std::env::var_os("RP_FILM_KEPT") {
        let kept = std::fs::read(&kept).map_err(|e| format!("videos: the kept list: {e}"))?;
        super::loader::card_put(&sd, "RPSYS/FILMS.RPC", &kept, "videos")?;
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
        if alone.is_some() {
            // (with nothing pacing it, it is through before its 20 s are)
            let told = if std::env::var_os("RP_FILM_RACE").is_some() {
                "BENCH decode_whole_os"
            } else {
                "films: the whole processor over 20"
            };
            logged(told, 1)?;
            shot("alone")?;
            return logged("auto: back to the loader", 1);
        }
        if std::env::var_os("RP_FILM_CARD").is_some() {
            return on_card(&hands, qmp, &shot, &logged);
        }
        // The case on kit 20: apps open already, each with its picture
        // for the switcher in the 2700G's memory.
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
        // Five frames play a film whole (rp-video's
        // `five_frames_play_every_film_as_six_do`); six come where a page of
        // Today's was being made and gives way, which is a matter of when.
        if lent.contains("films: no room") || !lent.lines().any(small_lent) {
            return Err("videos: with seven apps open a small film has no five frames".into());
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
        // A film heard on from Today while the open apps come up over it (the
        // tape, stopped so by a check that had failed, broke 9 times in
        // 1.6 s): the long one's MP3, then the tape's AC-3, from its start.
        // `RP_FILM_BEHIND` asks for this alone.
        let behind = |qmp: &mut crate::screen::Qmp, mut open: bool| -> Result<(), String> {
            for (size, name) in [("(160 x 120)", "long"), ("(128 x 96)", "tape")] {
                // (the film before leaves Videos open)
                if !open {
                    let n = log()?.matches("films: the picture at").count();
                    hands.play(qmp, &tap(rp_shell::START))?;
                    hands.hold(1_000)?;
                    hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
                    logged("films: the picture at", n + 1)?;
                    open = true;
                }
                let next = bar::PAGE.rect(BarKey::Next);
                for _ in 0..5 {
                    if last(&log()?).contains(size) {
                        break;
                    }
                    let n = log()?.matches("films: the picture at").count();
                    hands.play(
                        qmp,
                        &tap(Rect::new(BAR.x + next.x, BAR.y + next.y, next.w, next.h)),
                    )?;
                    logged("films: the picture at", n + 1)?;
                }
                if !last(&log()?).contains(size) {
                    return Err(format!("videos: the {name} film never opened again"));
                }
                let n = log()?.matches("films: the picture at").count();
                let x = sx + 2;
                hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
                logged("films: the picture at", n + 1)?;
                hands.hold(500)?;
                let before = log()?.matches("breaks in its sound").count();
                hands.press_key(qmp, "f4")?;
                hands.hold(700)?;
                hands.press_key(qmp, "f4")?;
                hands.hold(1_500)?;
                hands.play(qmp, &tap(rp_shell::START))?;
                hands.hold(1_000)?;
                hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
                // (one line as it is put away, one as it is back)
                logged("breaks in its sound", before + 2)?;
                for l in log()?
                    .lines()
                    .filter(|l| l.contains("breaks in its sound"))
                    .skip(before)
                {
                    eprintln!("    {name}, the open apps over it: {l}");
                }
                hands.hold(1_000)?;
            }
            Ok(())
        };
        if std::env::var_os("RP_FILM_BEHIND").is_some() {
            return behind(qmp, true);
        }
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
        // The bar dragged as a hand does it, begun 12 rows over its line and
        // wandering (kit 21, the user; a tap alone was tried here): the
        // film's pictures come while the stylus moves, and it stands where
        // it was let go.
        let n = log()?.matches("films: the picture at").count();
        let line = bar::PAGE.rect(BarKey::Seek);
        let line = BAR.y + line.y + line.h / 2;
        let mut stroke: Vec<Input> = (0..=30u16)
            .map(|k| Input::PenMove {
                x: sx + sw * (6 + k) / 48,
                y: line - 12 + [0, 5, 9, 14, 8, 3][usize::from(k) % 6],
            })
            .collect();
        let end = sx + sw * 36 / 48;
        stroke.push(Input::PenUp { x: end, y: line });
        hands.play(qmp, &stroke)?;
        logged("films: the picture at", n + 1)?;
        let text = log()?;
        let shown = text
            .lines()
            .rfind(|l| l.contains("films: dragged along the bar for "))
            .ok_or("videos: a crooked drag never reached the film")?;
        eprintln!("    {shown}");
        let pictures: u32 = shown
            .split(" ms: ")
            .nth(1)
            .and_then(|r| r.split(' ').next()?.parse().ok())
            .unwrap_or(0);
        if pictures < 8 {
            return Err(format!(
                "videos: a drag of 31 moves showed {pictures} pictures"
            ));
        }
        let at = place(&last(&log()?));
        if !(15_000..=21_000).contains(&at) {
            return Err(format!(
                "videos: let go at 3/4 of 24 s, it stands at {at} ms"
            ));
        }
        shot("dragged")?;
        // The order on kit 21 (2026-12-26): apps open, a film, full screen
        // and back three times, the volume, a game; and then the seek bar
        // did not answer. After each, one tap and one drag.
        let scrub = |qmp: &mut crate::screen::Qmp, after: &str| -> Result<(), String> {
            let mid = line;
            for (what, to, stroke) in [
                (
                    "a tap",
                    3_500..=9_000,
                    vec![Input::PenDown {
                        x: sx + sw / 4,
                        y: mid,
                    }],
                ),
                (
                    "a drag",
                    9_500..=15_000,
                    (0..=12u16)
                        .map(|k| Input::PenMove {
                            x: sx + sw * (12 + k) / 48,
                            y: mid - 6 + k % 5 * 3,
                        })
                        .collect(),
                ),
            ] {
                let n = log()?.matches("films: the picture at").count();
                let drags = log()?.matches("films: dragged along").count();
                let x = match stroke.last() {
                    Some(Input::PenDown { x, .. } | Input::PenMove { x, .. }) => *x,
                    _ => sx,
                };
                hands.play(qmp, &stroke)?;
                hands.play(qmp, &[Input::PenUp { x, y: mid }])?;
                logged("films: the picture at", n + 1)?;
                if what == "a drag" {
                    logged("films: dragged along", drags + 1)?;
                    hands.hold(500)?;
                }
                let at = place(&last(&log()?));
                eprintln!("    videos: after {after}, {what}: the film at {at} ms");
                if !to.contains(&at) {
                    return Err(format!("videos: after {after}, {what} left it at {at} ms"));
                }
            }
            // It goes on from there.
            let a = hands.dump("scrubbed")?;
            hands.hold(1_500)?;
            if differ(&a, &hands.dump("scrubbed-on")?, FILM) < 200 {
                return Err(format!("videos: after {after} and a drag it stands still"));
            }
            Ok(())
        };
        let whole = bar::PAGE.rect(BarKey::Whole);
        let whole = Rect::new(BAR.x + whole.x, BAR.y + whole.y, whole.w, whole.h);
        // Its frames came with the pool filled to the last 64 KB (this
        // build's first time): the open apps' pictures gave way, and the
        // full screen's bar asks the pool for nothing.
        logged("films: the check fills the pool", 1)?;
        let text = log()?;
        let line = text
            .lines()
            .find(|l| small_lent(l))
            .ok_or("videos: no five frames with the pool filled")?;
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
            scrub(
                qmp,
                if k == 2 {
                    "the volume in full screen"
                } else {
                    "full screen three times"
                },
            )?;
        }
        // The bar's way in or out takes 200 ms whatever the film costs (the
        // user on the X51v: very slow).
        for line in log()?.lines().filter(|l| l.contains("films: the bar slid")) {
            eprintln!("    {line}");
            if slid_ms(line).is_none_or(|n| n > 260) {
                return Err(format!("videos: the bar is slow: {line}"));
            }
        }
        if bars(&playing, &hands.dump("after-full")?) < 4 {
            return Err("videos: back from the full screen, the film is garbled".into());
        }
        // Near its start again, playing; then Home: minimized, it is heard
        // on (2026-12-25) with none of the 2700G.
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
        // A game played over the film and left (it closes every app: what the
        // switcher holds is looked at before), then the film again, tapped
        // and dragged.
        let n = log()?.matches("films: the picture at").count();
        hands.play(qmp, &tap(rp_shell::START))?;
        hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
        logged("films: the picture at", n + 1)?;
        hands.hold(1_000)?;
        hands.play(qmp, &tap(Rect::new(BAR.x + go.x, BAR.y + go.y, go.w, go.h)))?;
        hands.hold(1_500)?;
        hands.press_key(qmp, "f4")?;
        hands.hold(3_000)?;
        shot("before-game")?;
        // (the ring's swipe has Games in the glow)
        hands.play(qmp, &super::happy::swipe(470, 400, 140))?;
        hands.hold(3_000)?;
        hands.press_key(qmp, "ret")?;
        hands.hold(4_000)?;
        // (the page with nothing played yet, R682: the game at its foot, then
        // its large picture, which starts it wherever it is touched)
        hands.play(qmp, &tap(Rect::new(30, 500, 70, 56)))?;
        hands.hold(2_000)?;
        shot("games-card")?;
        hands.play(qmp, &tap(Rect::new(40, 150, 400, 160)))?;
        logged("game: Game Mode out", 1)?;
        hands.hold(6_000)?;
        shot("after-game")?;
        let n = log()?.matches("films: the picture at").count();
        hands.play(qmp, &tap(rp_shell::START))?;
        hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
        logged("films: the picture at", n + 1)?;
        until("film-after-game", &|s| colors(s, FILM) > 16)?;
        // (it stands where it was: played on by its key)
        let a = hands.dump("after-game-a")?;
        hands.hold(1_500)?;
        if differ(&a, &hands.dump("after-game-b")?, FILM) < 200 {
            hands.play(qmp, &tap(Rect::new(BAR.x + go.x, BAR.y + go.y, go.w, go.h)))?;
            hands.hold(500)?;
        }
        scrub(qmp, "a game")?;
        // On to the tape: MPEG-2 pictures, its AC-3 sound the clock. Then
        // Windows Media Video 9, its pictures the CPU's and its sound WMA;
        // Flash's H.263 with MP3; a camera's JPEG pictures with plain
        // samples; Matroska with B pictures and AAC.
        for (k, (size, name)) in [
            ("(128 x 96)", "mpeg2"),
            ("(144 x 112)", "wmv9"),
            ("(176 x 144)", "flash"),
            ("(128 x 80)", "camera"),
            ("(112 x 96)", "matroska"),
            // (frames of 552,960 bytes: what is on the card gives way)
            ("(640 x 480)", "large"),
            // (a disc's; PAL's is passed over on the way to the next)
            ("(720 x 480)", "ntsc"),
            ("(320 x 240)", "nine"),
            ("(512 x 384)", "eight"),
        ]
        .into_iter()
        .take(if disc.is_some() { 9 } else { 6 })
        .enumerate()
        {
            if k > 0 {
                let n = log()?.matches("films: the picture at").count();
                hands.play(qmp, &tap(rp_shell::START))?;
                hands.play(qmp, &tap(Shell::menu_entry(Shell::menu_row("Videos"))))?;
                logged("films: the picture at", n + 1)?;
            }
            let next = bar::PAGE.rect(BarKey::Next);
            for _ in 0..5 {
                if last(&log()?).contains(size) {
                    break;
                }
                let n = log()?.matches("films: the picture at").count();
                hands.play(
                    qmp,
                    &tap(Rect::new(BAR.x + next.x, BAR.y + next.y, next.w, next.h)),
                )?;
                logged("films: the picture at", n + 1)?;
            }
            if !last(&log()?).contains(size) {
                return Err(format!("videos: the {name} film never opened"));
            }
            let a = shot(name)?;
            hands.hold(3000)?;
            if differ(&a, &shot(&format!("{name}-on"))?, FILM) < 500 {
                return Err(format!("videos: the {name} film doesn't play"));
            }
            // The large ones sought too, on and back, and played 4 s after
            // each. (Its breaks are the emulator's: they say whether the
            // player is right, not how fast the X51v is.)
            for part in if k < 6 { &[][..] } else { &[6, 2, 5][..] } {
                let n = log()?.matches("films: the picture at").count();
                let x = sx + sw * part / 8;
                hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
                logged("films: the picture at", n + 1)?;
                hands.hold(4_000)?;
            }
            hands.play(qmp, &tap(rp_shell::CAPTION_X))?;
            logged("films: shut at", 3 + k)?;
            let heard = log()?
                .rsplit("its sound heard to ")
                .next()
                .and_then(|r| r.split(' ').next()?.parse::<u32>().ok())
                .unwrap_or(0);
            if let Some(l) = log()?.lines().rfind(|l| l.contains("breaks in its sound")) {
                eprintln!("    {name}: {l}");
            }
            if heard < 1_500 {
                return Err(format!("videos: the {name} film's sound: {heard} ms heard"));
            }
        }
        if log()?.contains("(720 x 576)") {
            return Err("videos: a PAL film opened with no room for its frames".into());
        }
        behind(qmp, false)?;
        if torn > 0 {
            return Err(format!(
                "videos: the list under the open volume was wrong at {torn} of 12 looks"
            ));
        }
        Ok(())
    };
    let live = std::cell::RefCell::new(String::new());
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
        // The log past the loader's 64 KB, as the image leaves (a walk of
        // seven films is longer: its last lines never came home).
        for _ in 0..15 {
            let now = log()?;
            let mut live = live.borrow_mut();
            if now.len() >= live.len() {
                *live = now;
            }
            if live.contains("stack: deepest ") {
                break;
            }
            hands.hold(200)?;
        }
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
    if crashed(log) {
        let kept = scratch(root, "videos-runlog.txt")?;
        std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
        return Err(format!("videos: the image crashed ({})", kept.display()));
    }
    // More films than the log kept in memory holds (its 64 KiB): its end,
    // the stack's depth with it, is in the card's own, which must then be
    // whole and closed by a clean return.
    let whole;
    let log = if log.contains("[run log full") {
        let none = root.join("no-cf-card");
        whole = super::card::joined_card_log(&sd, &none, "run", 1)?;
        let shut = whole
            .lines()
            .rfind(|l| l.contains("[card log closed: "))
            .unwrap_or("no closing line");
        if !shut.contains("the run returned") || !shut.contains(" 0 bytes dropped") {
            return Err(format!(
                "videos: the run's log is full, and the card's isn't whole: {shut}"
            ));
        }
        &whole[..]
    } else {
        log
    };
    let kept = scratch(root, "videos-runlog.txt")?;
    // (what the loader sent says how the run ended)
    let live = live.into_inner();
    let whole = format!("{live}\n=== as the loader sent it ===\n{log}");
    std::fs::write(&kept, &whole).map_err(|e| format!("{}: {e}", kept.display()))?;
    for l in live.lines().filter(|l| l.contains("films: ")) {
        eprintln!("    {}", l.trim());
    }
    if let Some(e) = failed.borrow().clone() {
        return Err(format!("{e} ({}, {})", kept.display(), shots.display()));
    }
    if crashed(&whole) || log.contains("did not return") || whole.contains("LAYER STUCK") {
        return Err(format!("videos: not a clean run ({})", kept.display()));
    }
    let (used, size) = check_stack(&whole)?.ok_or("videos: no stack depth in the log")?;
    eprintln!(
        "    videos OK: a film opened from the list, sought, full and back, minimized and back, closed; the stack's deepest {used} of {size}"
    );
    Ok(())
}

/// The film `whole` with an `ix00` chunk first in its pictures' list, an
/// index that begins with an entry "7Fxx" for it, and places counted from
/// the file's start: the shape of the film no seek worked in on the X51v
/// (kit 21, 2026-12-26). A made-up film, none of the user's.
fn odd_index(whole: &[u8]) -> Result<Vec<u8>, String> {
    let find = |name: &[u8]| whole.windows(4).position(|w| w == name);
    let (Some(movi), Some(index)) = (find(b"movi"), find(b"idx1")) else {
        return Err("videos: the long film has no index".into());
    };
    let more = |b: &mut [u8], at: usize, n: usize| {
        let mut v = [0; 4];
        v.copy_from_slice(&b[at..at + 4]);
        b[at..at + 4].copy_from_slice(&(u32::from_le_bytes(v) + n as u32).to_le_bytes());
    };
    let odd = [&b"ix00"[..], &24u32.to_le_bytes(), &[0; 24]].concat();
    let mut film = whole[..movi + 4].to_vec();
    film.extend(&odd);
    film.extend(&whole[movi + 4..index + 8]);
    more(&mut film, movi - 4, odd.len());
    more(&mut film, index + odd.len() + 4, 16);
    film.extend(b"7Fxx\0\0\0\0");
    film.extend((movi as u32 + 4).to_le_bytes());
    film.extend([0; 4]);
    for e in whole[index + 8..].as_chunks::<16>().0 {
        let mut e = *e;
        more(&mut e, 8, movi + odd.len());
        film.extend(e);
    }
    Ok(film)
}

/// The time in a line of the bar's slide ("slid in in 213 ms, ...").
fn slid_ms(line: &str) -> Option<u32> {
    line.split(" ms,").next()?.rsplit(' ').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bars_time_is_read_both_ways() {
        let line =
            |way: &str| format!("films: the bar slid {way} in 213 ms, 12 steps, 33138 us apart");
        assert_eq!(super::slid_ms(&line("in")), Some(213));
        assert_eq!(super::slid_ms(&line("out")), Some(213));
        assert_eq!(super::slid_ms("films: the bar slid"), None);
    }
}
