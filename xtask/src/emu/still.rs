//! `cargo xtask emu-still` (R659, ADR-0031): the OS with the 2700G put to
//! sleep on every still screen, in the check's own build
//! (`RP_STILL_SLEEP=2`): Today still, a song with its lyrics rolling, the
//! page paused, a touch after a sleep, an alarm due while it sleeps, then the Radar and Videos walks
//! ([`super::radar_loop`], [`super::videos`]: the rain's loop, a film, its
//! full-screen bar) on the same build.
//!
//! Iterate: the textbook check compares screenshots before and after a
//! sleep, which this emulator would pass whatever happened: its chip
//! answers asleep, where the X51v's freezes. Ours closes the chip's window
//! to the processor while it sleeps, so any code that touches it stops with
//! its address, sums the memory before and after, and first proves the
//! fence bites by touching the memory on purpose.

use super::apps::{Hands, tap};
use super::game::{below_bar_differ, ram_log};
use super::happy::{at_rest, card, music_opened, song_long};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app_music::Target;
use rp_shell::{Input, Key};

/// The build switch, and its value for the check's build.
const VAR: &str = "RP_STILL_SLEEP";
const CHECK: &str = "2";
const COVER: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");

/// What `log` says of the sleeps: how many, and the milliseconds in all.
fn naps(log: &str) -> (u64, u64) {
    log.lines()
        .filter_map(|l| {
            let r = l.split("still: the 2700G asleep ").nth(1)?;
            let (n, r) = r.split_once(" times, ")?;
            Some((
                n.parse::<u64>().ok()?,
                r.split(' ').next()?.parse::<u64>().ok()?,
            ))
        })
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// A run log with a sleep gone wrong, or a crash.
fn wrong(what: &str, log: &str) -> Result<(), String> {
    match log.lines().find(|l| l.contains("still: BAD") || crashed(l)) {
        Some(l) => Err(format!("still: {what}: {}", l.trim())),
        None => Ok(()),
    }
}

/// Whether the touch on purpose was stopped: a data abort is the very next
/// line after it is said.
fn stopped(log: &str) -> bool {
    let mut after = log
        .lines()
        .skip_while(|l| !l.contains("still: the touch on purpose"))
        .skip(1);
    after.next().is_some_and(|l| l.contains("FAULT DataAbort"))
}

/// A line of lyrics a second, `n` of them.
fn lrc(n: usize) -> Vec<u8> {
    let words = [
        "short",
        "a longer line of made up words here",
        "middling words",
    ];
    (0..n)
        .map(|i| {
            format!(
                "[{:02}:{:02}.00]{} {i}\n",
                i / 60,
                i % 60,
                words[i % words.len()]
            )
        })
        .collect::<String>()
        .into_bytes()
}

/// The fence shown to bite: a build that reads the chip's memory asleep
/// must stop there, with nothing logged between the touch and the fault.
fn bites(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image_envs(root, "rp-today", &[(VAR, CHECK), ("RP_STILL_TOUCH", "1")])?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let sd = today_card(root, &release)?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen = std::cell::RefCell::new(String::new());
    let run = || -> Result<(), String> {
        for _ in 0..120 {
            hands.hold(500)?;
            let log = ram_log(root, hands.wsl)?;
            let done = crashed(&log);
            *seen.borrow_mut() = log;
            if done {
                break;
            }
        }
        Ok(())
    };
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1200),
        },
    );
    let log = seen.into_inner();
    let kept = scratch(root, "still-bites-runlog.txt")?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    if !stopped(&log) {
        return Err(format!(
            "still: a touch of the sleeping memory was not stopped at its address ({})",
            kept.display()
        ));
    }
    eprintln!("    still: a touch on purpose stopped at its address, so the fence holds");
    Ok(())
}

/// An alarm due while the chip sleeps between the loop's looks: it sounds on
/// time and is seen, and the chip sleeps on after it.
fn alarm(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let loader = raw_image(root, "rp-loader")?;
    let image = variant_image_envs(root, "rp-today", &[(VAR, CHECK)])?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (mut disk, start) = super::apps::card(&release, 64 << 20)?;
    super::volts::with_alarm(&mut disk, start, 2)?;
    let sd = scratch(root, "still-alarm-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    const RANG: &str = "% played from";
    let seen = std::cell::RefCell::new(String::new());
    let steps = || -> Result<(), String> {
        let before = at_rest(&hands, "still-alarm-today")?;
        let asleep = naps(&ram_log(root, hands.wsl)?);
        let mut rang = None;
        for _ in 0..180 {
            hands.hold(1000)?;
            let log = ram_log(root, hands.wsl)?;
            wrong("the alarm", &log)?;
            if log.contains(RANG) {
                rang = Some(naps(&log));
                break;
            }
        }
        let rang = rang.ok_or("still: the alarm never sounded")?;
        if rang.0 <= asleep.0 {
            return Err("still: the chip never slept before the alarm".into());
        }
        if below_bar_differ(&before, &hands.dump("still-alarm")?) == 0 {
            return Err("still: the alarm sounded and was not seen".into());
        }
        // it rings on, the chip asleep between the rings
        hands.hold(12_000)?;
        let log = ram_log(root, hands.wsl)?;
        let (rings, after) = (log.matches(RANG).count(), naps(&log));
        if rings < 3 || after.0 <= rang.0 {
            return Err(format!(
                "still: {rings} rings in 12 s, {} sleeps between them",
                after.0 - rang.0
            ));
        }
        eprintln!(
            "    still: an alarm: {} sleeps before it, seen, {rings} rings with {} sleeps between",
            rang.0,
            after.0 - rang.0
        );
        Ok(())
    };
    let run = || -> Result<(), String> {
        let done = steps();
        if let Ok(log) = ram_log(root, hands.wsl) {
            *seen.borrow_mut() = log;
        }
        done
    };
    let ran = boot(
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
            then: None,
            timeout: Duration::from_secs(1200),
        },
    );
    let log = seen.into_inner();
    let kept = scratch(root, "still-alarm-runlog.txt")?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran.map_err(|e| format!("{e} ({})", kept.display()))?;
    wrong("the alarm", &log)
}

/// The walk through Today and Music on the OS from its card.
fn walk(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let loader = raw_image(root, "rp-loader")?;
    let sd = scratch(root, "still-card.img")?;
    card(
        root,
        &sd,
        &[
            ("Music/A1.mp3", song_long("Blue Hour", 1, COVER, 40)),
            ("Music/A1.lrc", lrc(120)),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let log = std::cell::RefCell::new(String::new());
    let steps = || -> Result<(), String> {
        // The sleeps since the last look, and nothing wrong so far.
        let mut before = (0, 0);
        let mut since = |what: &str, least: u64| -> Result<(), String> {
            let text = ram_log(root, hands.wsl)?;
            wrong(what, &text)?;
            let now = naps(&text);
            let (n, ms) = (now.0 - before.0, now.1 - before.1);
            before = now;
            eprintln!("    still: {what}: {n} sleeps, {ms} ms");
            if n < least {
                return Err(format!("still: {what}: {n} sleeps, {least} wanted"));
            }
            Ok(())
        };
        let same = |what: &str, a: &[u8], b: &[u8]| match below_bar_differ(a, b) {
            0 => Ok(()),
            n => Err(format!("still: {what}: {n} pixels not as before")),
        };
        let today = at_rest(&hands, "still-today")?;
        hands.hold(8000)?;
        same(
            "Today, asleep and awake",
            &today,
            &hands.dump("still-today-8s")?,
        )?;
        since("Today left alone", 1)?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // A touch wakes it: Start opened and left, the page as it was.
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(1500)?;
        if below_bar_differ(&today, &hands.dump("still-start")?) == 0 {
            return Err("still: a touch after a sleep opened nothing".into());
        }
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        let again = at_rest(&hands, "still-today-again")?;
        same("Today after a touch", &today, &again)?;
        since("Start opened and left", 1)?;
        // A song, its lyrics rolling.
        music_opened(&hands, &mut qmp)?;
        hands.play(
            &mut qmp,
            &tap(super::radio::place(Target::Player(1), false)?),
        )?;
        hands.hold(4000)?;
        hands.dump("still-now")?;
        hands.play(&mut qmp, &tap(super::radio::place(Target::Lyrics, false)?))?;
        hands.hold(2500)?;
        let mut last = hands.dump("still-lyrics-0")?;
        for k in 1..=4 {
            hands.hold(2300)?;
            let now = hands.dump(&format!("still-lyrics-{k}"))?;
            if below_bar_differ(&last, &now) < 200 {
                return Err(format!("still: the lyrics stood still at look {k}"));
            }
            last = now;
        }
        since("a song, its lyrics rolling", 0)?;
        // Home with the song on, then every kind of page drawn again from
        // what the memory kept.
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        hands.hold(8000)?;
        hands.dump("still-home-song")?;
        since("Today over the song", 0)?;
        for (key, name) in [(Key::Calendar, "calendar"), (Key::Contacts, "contacts")] {
            hands.play(&mut qmp, &[Input::Key(key)])?;
            let one = at_rest(&hands, &format!("still-{name}"))?;
            hands.hold(6000)?;
            let two = hands.dump(&format!("still-{name}-6s"))?;
            same(name, &one, &two)?;
            // (the song still on: it kept the chip awake until R659's
            // `naps::song_rides`)
            since(name, 20)?;
        }
        Ok(())
    };
    let run = || -> Result<(), String> {
        let done = steps();
        if let Ok(text) = ram_log(root, hands.wsl) {
            *log.borrow_mut() = text;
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
    let kept = scratch(root, "still-runlog.txt")?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    wrong("the walk", &log)
}

/// The check: with the build switch set for everything it builds, itself
/// started again with it if need be. `only`: one part of it (`bites`,
/// `alarm`, `walk`, `radar`, `videos`), so a failed part runs again alone.
pub fn still(root: &Path, only: Option<&str>) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let with = |args: &[&str]| -> Result<(), String> {
        let done = Command::new(&me)
            .args(args)
            .current_dir(root)
            .env(VAR, CHECK)
            .status()
            .map_err(|e| format!("still: {args:?}: {e}"))?;
        if done.success() {
            Ok(())
        } else {
            Err(format!("still: {args:?} failed with the chip put to sleep"))
        }
    };
    if std::env::var(VAR).as_deref() != Ok(CHECK) {
        return with(&[&["emu-still"], only.as_slice()].concat());
    }
    const PARTS: [&str; 5] = ["bites", "alarm", "walk", "radar", "videos"];
    if let Some(o) = only
        && !PARTS.contains(&o)
    {
        return Err(format!("still: no part {o:?}, only {PARTS:?}"));
    }
    let asked = |p: &str| only.is_none_or(|o| o == p);
    if ["bites", "alarm", "walk"].into_iter().any(asked) {
        crate::cross()?;
    }
    if asked("bites") {
        bites(root)?;
    }
    if asked("alarm") {
        alarm(root)?;
    }
    if asked("walk") {
        walk(root)?;
    }
    for (part, name, kept) in [
        ("radar", "emu-radar-loop", "radar-loop-log.txt"),
        ("videos", "emu-videos", "videos-runlog.txt"),
    ] {
        if !asked(part) {
            continue;
        }
        with(&[name])?;
        let kept = scratch(root, kept)?;
        let log = std::fs::read_to_string(&kept).map_err(|e| format!("{}: {e}", kept.display()))?;
        wrong(name, &log)?;
        let (n, ms) = naps(&log);
        eprintln!("    still: {name}: {n} sleeps, {ms} ms");
        if n == 0 {
            return Err(format!("still: {name}: the chip never slept"));
        }
    }
    eprintln!("    still OK: {}", only.unwrap_or("every part"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_s_sleeps_are_counted_and_its_faults_found() {
        let line = "still: the 2700G asleep 12 times, 900 ms in all; both ways at most 40 us; writes made again 0; left awake: picture 1, film or cursor 0";
        let log = format!("a\n{line}\nb\n{line}\n");
        assert_eq!(naps(&log), (24, 1800));
        assert!(wrong("x", &log).is_ok());
        let touch = "still: the touch on purpose, at 0xb0000\n";
        assert!(stopped(&format!(
            "a\n{touch}FAULT DataAbort at 0x1 word 0x2\n"
        )));
        assert!(!stopped(&format!(
            "{touch}still: BAD\nFAULT DataAbort at 0x1\n"
        )));
        assert!(
            !stopped("FAULT DataAbort at 0x1 word 0x2\n"),
            "another fault"
        );
        assert!(wrong("x", "1 still: BAD the memory at 0xb0000 is not").is_err());
        assert_eq!(lrc(62).split(|&b| b == b'\n').count(), 63);
        assert!(lrc(62).windows(10).any(|w| w == b"[01:01.00]"));
    }
}
