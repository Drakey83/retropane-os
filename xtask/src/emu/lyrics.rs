//! `cargo xtask emu-lyrics` (R1062, R1064): the synced lyrics rolling as a
//! song plays, on the OS from its card, and what the user does over them.

use super::apps::Hands;
use super::game::{below_bar_differ, ram_log};
use super::happy::{at_rest, card, music_opened, song_long, tap, tap_at, until};
use super::spots::spot_in;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app_music::{MusicApp, Tab, Target};
use rp_shell::{Input, Key, Shell};
use std::sync::atomic::{AtomicBool, Ordering};

/// Each song's length: `lib/mp3`'s 3 s tone, 40 times.
const SECS: u32 = 120;
/// A line every this many seconds.
const EVERY: u32 = 4;
/// The seek's place, of 100.
const SEEK: u32 = 70;

/// A song's words: a line every [`EVERY`] seconds to its end.
fn words(song: &str) -> Vec<u8> {
    (0..SECS / EVERY)
        .map(|k| {
            let s = k * EVERY;
            format!(
                "[{:02}:{:02}.00]{song}, line {} of the words\n",
                s / 60,
                s % 60,
                k + 1
            )
        })
        .collect::<String>()
        .into_bytes()
}

/// Where the Music app draws `t` with a song that has lyrics playing: on
/// its deck, or (`page`) on the lyrics' own page.
fn place(t: Target, page: bool) -> Result<rp_app::Rect, String> {
    let mut m = MusicApp::new(rp_app::system::System::DEFAULT);
    m.show_music_app(
        Tab::Now,
        b"0|Blue Hour 1|Northwind|Blue Hour|1|120\n",
        b"P 0 4 120 0 0 0 33\nQ 0 0\n",
    );
    let song = b"Blue Hour 1\nNorthwind\nBlue Hour\n0 - -\n";
    m.show_music_lyrics(song, &words("Blue Hour"), page);
    spot_in(m, t)
}

/// The song's place, in ms, as each line came up: the log's own words.
fn sung(log: &str) -> Vec<u32> {
    log.lines()
        .filter_map(|l| {
            l.split_once("lyrics: line ")?;
            l.rsplit_once("the song at ")?.1.trim().parse().ok()
        })
        .collect()
}

/// `cargo xtask emu-lyrics`: a song with an `.lrc` beside it played and its
/// lyrics opened; paused and played on; Calendar over them and back; a
/// seek; the next song, whose album has no cover kept yet (its small copy
/// is made while its words roll); then Back to loader, which has the log
/// say every step. `cargo xtask motion`'s verdict on that log is the
/// check's: the roll late, doubled, moving while paused, or not judged
/// fails it. The log and each step's screen are kept.
///
/// Iterate: a player's test looks at screenshots and hopes the words moved
/// between them; ours holds each pixel of the roll to the moment the song
/// had it due, by the image's own clock, through everything that can come
/// over it.
pub fn lyrics(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "lyrics-card.img")?;
    let arts: [&[u8]; 2] = [
        include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg"),
        // (past Music's 32 KiB, so its small copy is made and kept)
        include_bytes!("../../../shell/pim/src/jpeg_fixtures/base444.jpg"),
    ];
    let times = (SECS / 3) as usize;
    card(
        root,
        &sd,
        &[
            ("Music/A1.mp3", song_long("Blue Hour", 1, arts[0], times)),
            ("Music/A1.lrc", words("Blue Hour")),
            ("Music/B1.mp3", song_long("Harbor", 1, arts[1], times)),
            ("Music/B1.lrc", words("Harbor")),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let log = std::cell::RefCell::new(String::new());
    let walk = || -> Result<(), String> {
        at_rest(&hands, "lyrics-0-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let shot = |name: &str| hands.dump(&format!("lyrics-{name}"));
        let lines = || ram_log(root, hands.wsl).map(|l| sung(&l));
        music_opened(&hands, &mut qmp)?;
        shot("1-app")?;
        hands.play(&mut qmp, &tap(place(Target::Player(1), false)?))?;
        hands.hold(6000)?;
        // the roll
        hands.play(&mut qmp, &tap(place(Target::Lyrics, false)?))?;
        until(&hands, 20, "the lyrics", &|l| !sung(l).is_empty())?;
        hands.hold(20_000)?;
        shot("2-rolling")?;
        // paused: the page stands still
        let key = tap(place(Target::Player(1), true)?);
        hands.play(&mut qmp, &key)?;
        hands.hold(3000)?;
        let still = shot("3-paused")?;
        hands.hold(3000)?;
        let moved = below_bar_differ(&still, &shot("3b-paused-3-s-on")?);
        if moved > 0 {
            return Err(format!("lyrics: paused, {moved} pixels moved in 3 s"));
        }
        hands.play(&mut qmp, &key)?;
        hands.hold(8000)?;
        shot("4-on")?;
        // another screen over them, and back by Start
        hands.play(&mut qmp, &[Input::Key(Key::Calendar)])?;
        hands.hold(6000)?;
        shot("5-calendar")?;
        let before = lines()?.len();
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.play(&mut qmp, &tap(Shell::menu_entry(Shell::menu_row("Music"))))?;
        until(&hands, 20, "the lyrics after Calendar", &|l| {
            sung(l).len() > before
        })?;
        hands.hold(8000)?;
        shot("6-back")?;
        // a seek: the deck by the player at the foot, its bar, the lyrics
        hands.play(&mut qmp, &tap_at(mid_left(place(Target::Tab(0), true)?)))?;
        hands.hold(2000)?;
        let bar = place(Target::Seek, false)?;
        let g = rp_app_music::shared::seek_groove();
        let x = g.x + (u32::from(g.w) * SEEK / 100) as u16;
        hands.play(&mut qmp, &tap_at((x, bar.y + bar.h / 2)))?;
        hands.hold(1500)?;
        shot("7-sought")?;
        let before = lines()?.len();
        hands.play(&mut qmp, &tap(place(Target::Lyrics, false)?))?;
        let l = until(&hands, 20, "the lyrics after the seek", &|l| {
            sung(l).len() > before
        })?;
        let (at, want) = (sung(&l)[before], SECS * 1000 * SEEK / 100);
        if at.abs_diff(want) > 10_000 {
            return Err(format!(
                "lyrics: sought to {want} ms, and the words went on from {at} ms"
            ));
        }
        hands.hold(8000)?;
        shot("8-rolling-after-the-seek")?;
        // the next song, its album's cover not kept yet
        let before = lines()?.len();
        hands.play(&mut qmp, &tap(place(Target::Player(2), true)?))?;
        until(&hands, 20, "the next song's lyrics", &|l| {
            sung(l)
                .get(before..)
                .is_some_and(|new| new.iter().any(|&ms| ms < 20_000))
        })?;
        hands.hold(20_000)?;
        shot("9-next-song")?;
        // Music closed, Contacts opened new (which gives Music's memory
        // back), then Tasks: the OS must hold nothing of the app that
        // rolled (R1238: "Tasks" compared with "Music" in memory that had
        // gone, a data abort on the X51v).
        hands.play(&mut qmp, &tap(rp_shell::CAPTION_X))?;
        hands.hold(3000)?;
        hands.play(&mut qmp, &[Input::Key(Key::Contacts)])?;
        until(&hands, 20, "Contacts opened new", &|l| {
            l.contains("program: Contacts started")
        })?;
        hands.hold(3000)?;
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.play(&mut qmp, &tap(Shell::menu_entry(Shell::menu_row("Tasks"))))?;
        until(&hands, 20, "Tasks after Music's memory went", &|l| {
            l.contains("program: Tasks started")
        })?;
        hands.hold(5000)?;
        shot("10-tasks")?;
        // Back to loader, Start's last row: the log says the last steps
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(2000)?;
        // (down to the list's end, where Down changes nothing: how long it
        // is depends on what the kit has)
        for _ in 0..40 {
            if hands.play(&mut qmp, &[Input::Key(Key::Down)]).is_err() {
                break;
            }
        }
        hands.play(&mut qmp, &[Input::Key(Key::Enter)])?;
        *log.borrow_mut() = until(&hands, 60, "the run's closing lines", &|l| {
            l.lines()
                .any(|l| l.starts_with("movement: ") && l.contains("more at"))
        })?;
        Ok(())
    };
    let run = || -> Result<(), String> {
        let done = walk();
        if log.borrow().is_empty()
            && let Ok(l) = ram_log(root, hands.wsl)
        {
            *log.borrow_mut() = l;
        }
        done
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1800),
        },
    );
    let log = log.into_inner();
    let kept = dir.join("lyrics-runlog.txt");
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    for l in log.lines().filter(|l| {
        ["lyrics roll", "lyrics: line ", "CARDARTPUT"]
            .iter()
            .any(|w| l.contains(w))
    }) {
        eprintln!("    lyrics: {}", l.trim());
    }
    eprint!("{}", crate::motion::verdict_emulated(&log).0);
    if crashed(&log) {
        return Err(format!("lyrics: the image crashed:{log}"));
    }
    ran.map_err(|e| format!("{e}\n(the log: {})", kept.display()))?;
    crate::motion::rolled_even(&log)
        .map_err(|e| format!("lyrics: {e}\n(the log: {})", kept.display()))?;
    eprintln!(
        "    lyrics OK: even through a pause, Calendar over them and back, a seek and a new song whose cover was being kept (screens target/emulator/apps-lyrics-*.ppm, {})",
        kept.display()
    );
    Ok(())
}

/// `cargo xtask emu-lyrics --online`: a song with no words on the card, its
/// lyrics looked for at the real service over the dock, shown, and kept on
/// the card. The one check that leaves the PC: by hand, never in ci. The
/// words themselves are not printed.
///
/// Iterate: a saved answer replayed (`lyricload`'s own tests) is the textbook
/// way and stays; it can't show that the service still answers so, nor that
/// its certificate is taken. This one runs the whole way once, with every
/// other host refused.
pub fn lyrics_online(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        return Err("lyrics: this emulator has no USB controller model".into());
    }
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "lyrics-online-card.img")?;
    let art = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");
    // (244 s by the service; 81 of the 3 s tone)
    let song = super::happy::song_by("Glistening", "Midlake", "Tone", art, 81);
    card(root, &sd, &[("Music/A1.mp3", song)])?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let args: Vec<String> = usb_args(18).into();
    let mut extra: Vec<&str> = args.iter().map(String::as_str).collect();
    extra.extend(["-icount", "shift=0"]);
    let (stop, seen) = (AtomicBool::new(false), std::sync::Mutex::new(Vec::new()));
    super::radio::LYRICS_OUT.store(true, Ordering::SeqCst);
    let log = std::cell::RefCell::new(String::new());
    let walk = || -> Result<(), String> {
        at_rest(&hands, "lyrics-online-0-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        music_opened(&hands, &mut qmp)?;
        hands.play(&mut qmp, &tap(place(Target::Player(1), false)?))?;
        until(&hands, 90, "the service's answer", &|l| {
            l.contains("lyrics: found online") || l.contains("lyrics: nobody has them")
        })?;
        hands.hold(3000)?;
        hands.dump("lyrics-online-1-found")?;
        hands.play(&mut qmp, &tap(place(Target::Lyrics, false)?))?;
        until(&hands, 60, "the found words", &|l| !sung(l).is_empty())?;
        hands.hold(4000)?;
        hands.dump("lyrics-online-2-rolling").map(|_| ())
    };
    let run = || -> Result<(), String> {
        std::thread::scope(|t| {
            let r = t.spawn(|| super::radio::relay(18, &stop, &seen, None));
            let done = walk();
            if let Ok(l) = ram_log(root, hands.wsl) {
                *log.borrow_mut() = l;
            }
            stop.store(true, Ordering::Relaxed);
            done.and(r.join().map_err(|_| "lyrics: the relay fell".to_string())?)
        })
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: "OS: starting from the card",
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1800),
        },
    );
    let log = log.into_inner();
    let kept = dir.join("lyrics-online-runlog.txt");
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    for s in seen.into_inner().map_err(|e| e.to_string())? {
        eprintln!("    lyrics: asked for {s}");
    }
    for l in log.lines().filter(|l| l.contains("lyrics: ")) {
        eprintln!("    {}", l.trim());
    }
    if crashed(&log) {
        return Err(format!("lyrics: the image crashed:{log}"));
    }
    ran.map_err(|e| format!("{e}\n(the log: {})", kept.display()))?;
    if !log.contains("kept on the card") || log.contains("NOT kept on the card") {
        return Err(format!("lyrics: not kept on the card ({})", kept.display()));
    }
    eprintln!("    lyrics --online OK ({})", kept.display());
    Ok(())
}

/// The left part of the player at the foot (its keys are at the right).
fn mid_left(r: rp_app::Rect) -> (u16, u16) {
    (r.x + r.w / 3, r.y + r.h / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key the walk taps is on its page, and the seek lands on a line
    /// the check can know by its time.
    #[test]
    fn the_walks_keys_are_drawn() {
        for (t, page) in [
            (Target::Player(1), false),
            (Target::Lyrics, false),
            (Target::Seek, false),
            (Target::Player(1), true),
            (Target::Player(2), true),
            (Target::Tab(0), true),
        ] {
            let r = place(t, page);
            assert!(r.is_ok(), "{t:?} on the lyrics' page {page}: {r:?}");
        }
        assert!(Shell::menu_entry(Shell::menu_row("Music")).h > 0);
        let log = "x: lyrics: line 3, its time 8000 ms, the song at 8004\nlyrics roll: 64 steps\n";
        assert_eq!(sung(log), [8004]);
        assert_eq!(words("A").iter().filter(|&&c| c == b'\n').count(), 30);
    }
}
