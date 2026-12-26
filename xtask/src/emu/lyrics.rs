//! `cargo xtask emu-lyrics` (R1062, R1064): the synced lyrics rolling as a
//! song plays, on the OS from its card, and what the owner does over them.

use super::apps::Hands;
use super::game::{below_bar_differ, ram_log};
use super::happy::{at_rest, card, music_opened, song_long, tap, tap_at, until};
use super::radio::spot_in;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app_music::{MusicApp, Tab, Target};
use rp_shell::{Input, Key, Shell};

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
        // Back to loader, Start's last row: the log says the last steps
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(2000)?;
        hands.play(&mut qmp, &[Input::Key(Key::Down); 24])?;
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
    eprint!("{}", crate::motion::verdict(&log).0);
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
