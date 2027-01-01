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
/// The cable played out, half a battery left: the lower voltages are for that
/// alone, and the emulator always has a PC on its cable (2026-12-28).
const OUT: &str = "RP_TODAY_WAKE_LOG";
/// [`OUT`] with the standby clock coming as ever, and with it kept away from
/// the pages looked at: what rests low there is the lit screen.
const CLOCK: &str = "4";
const LIT: &str = "5";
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

/// The panel in its 8 colors with the clock, and in every color again as the
/// alarm wakes it: once each, in that order, a minute's new frame between
/// (R136). A board not as expected says `BAD` and fails it.
fn clock_colors(log: &str) -> Result<(), String> {
    let said: Vec<&str> = log
        .lines()
        .filter_map(|l| {
            l.strip_prefix("panel: ")
                .or(l.strip_prefix("standby: "))
                .map(str::trim)
        })
        .collect();
    let of = |w: &str| said.iter().position(|l| l.starts_with(w));
    let panel = said.iter().filter(|l| l.contains("color")).count();
    match (of("up at"), of("8 colors"), of("every color")) {
        (Some(up), Some(eight), Some(all))
            if up < eight && eight < all && panel == 2 && !log.contains("panel: BAD") =>
        {
            Ok(())
        }
        _ => Err(format!("still: the clock's colors: {said:?}")),
    }
}

/// The clock's rests at the low voltage: down and up again, each step in
/// Dell's order. How many, and their ms.
fn clock_low(log: &str) -> Result<(usize, u32), String> {
    for l in log.lines().filter(|l| l.contains("volts: order: ")) {
        super::volts::order(l)?;
    }
    if let Some(l) = log.lines().find(|l| l.contains("volts: BAD")) {
        return Err(format!("still: {}", l.trim()));
    }
    let (n, ms, _) = super::volts::rests(log);
    Ok((n, ms))
}

/// What the alarm's clock must be low of its minute (ms). A rest of 15 ms
/// passed as one, the check's own log keeping the voltage up (2026-12-28).
const CLOCK_LOW_MS: u32 = 30_000;

/// The lit screen's rests at the low voltage: how many, and their ms.
fn lit_low(log: &str) -> Option<(u32, u32)> {
    let l = log
        .lines()
        .rfind(|l| l.contains("wakes: the lit screen rested at the low voltage "))?;
    let r = l.split("low voltage ").nth(1)?;
    let (n, r) = r.split_once(" times, ")?;
    Some((n.parse().ok()?, r.split(' ').next()?.parse().ok()?))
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
    let image = variant_image_envs(root, "rp-today", &[(VAR, CHECK), (OUT, CLOCK)])?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let (mut disk, start) = super::apps::card(&release, 64 << 20)?;
    super::volts::with_alarm(&mut disk, start, 2)?;
    let sd = scratch(root, "still-alarm-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    use super::rings::RANG;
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
        super::rings::grows(&log)?;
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
    // (the board as Windows Mobile leaves it: its panel is looked for there)
    let mut args = super::draws::wm_board_args();
    args.extend(["-icount".into(), "shift=0".into()]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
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
    wrong("the alarm", &log)?;
    clock_colors(&log)?;
    match clock_low(&log)? {
        (n, ms) if ms < CLOCK_LOW_MS => Err(format!(
            "still: the clock before the alarm was at the low voltage {n} times, for {ms} ms of its minute, not {CLOCK_LOW_MS} ({})",
            kept.display()
        )),
        (n, ms) => {
            eprintln!(
                "    still: the alarm: the voltage low for {}% of the clock's minute, {ms} ms in {n} rests",
                ms / 600
            );
            Ok(())
        }
    }
}

/// The line a check's build counts the lit screen's rests in.
const LOW: &str = "wakes: the lit screen rested at the low voltage ";

/// `log` from its line after the `n`th [`LOW`]'s own window on.
fn since_line(log: &str, n: usize) -> String {
    let mut seen = 0;
    log.lines()
        .filter(|l| {
            seen += usize::from(l.contains(LOW));
            seen > n
        })
        .flat_map(|l| [l, "\n"])
        .collect()
}

/// One page's rest: ms looked at, ms of them at the low voltage, and the
/// passes the card and the sound held it up.
#[derive(Debug, PartialEq)]
struct Rested {
    ms: u64,
    low: u32,
    held: [u32; 2],
    by: String,
}

/// The rest of the page whose lines `log` holds alone, its first line left
/// out: that one began on the page before.
fn rested(log: &str) -> Option<Rested> {
    let lit = |l: &str| -> Option<(u32, [u32; 2])> {
        let r = l.split(LOW).nth(1)?;
        let n: Vec<u32> = r
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|w| w.parse().ok())
            .collect();
        let [_, ms, card, sound] = n[..] else {
            return None;
        };
        Some((ms, [card, sound]))
    };
    let at: Vec<_> = log.lines().filter_map(lit).collect();
    let on: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("wakes: the screen on: in "))
        .collect();
    let (first, last) = (at.first()?, at.last()?);
    if at.len() < 2 || on.len() != at.len() {
        return None;
    }
    Some(Rested {
        ms: on[1..]
            .iter()
            .filter_map(|l| Some(super::wakes::read(l)?.1[0]))
            .sum(),
        low: last.0 - first.0,
        held: [last.1[0] - first.1[0], last.1[1] - first.1[1]],
        by: on.last()?.split("; asked by ").nth(1)?.trim().into(),
    })
}

/// How much of a page left alone is at the low voltage, and what holds it up
/// where it isn't: each page a check opens and nobody touches for 95 s of its
/// own time, Today under a moving sky among them. A long rest somewhere could
/// pass for a saving that ordinary pages never let come (2026-12-28).
///
/// Today's sky moves for 50 s after a touch and then stands (`skyrest`), so
/// each weather has both: "moving", the ring opened and closed every 40 s to
/// keep it so, and "standing", from a minute after the last touch.
fn idle(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let mut low = idle_under(
        root,
        (63, 16),
        &[
            "Today, rain moving",
            "Today, rain standing",
            "Start open",
            "Calendar",
            "Contacts",
            "Music, no song",
            "Calculator",
            "Videos",
        ],
    )?;
    low += idle_under(
        root,
        (3, 80),
        &["Today, clouds moving", "Today, clouds standing"],
    )?;
    if low == 0 {
        return Err("still: no page left alone was ever at the low voltage".into());
    }
    Ok(())
}

/// [`idle`]'s `names` under one weather (its code and cloud): the ms at the
/// low voltage in all.
fn idle_under(root: &Path, (code, cover): (u8, u8), names: &[&str]) -> Result<u64, String> {
    let loader = raw_image(root, "rp-loader")?;
    let sd = scratch(root, "still-idle-card.img")?;
    card(
        root,
        &sd,
        &[("Music/A1.mp3", song_long("Blue Hour", 1, COVER, 4))],
    )?;
    super::loader::card_put(
        &sd,
        rp_weather::fcard::PATH,
        &super::wakes::sky(code, cover),
        "still-idle",
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen = std::cell::RefCell::new(String::new());
    let low = std::cell::Cell::new(0u64);
    let steps = || -> Result<(), String> {
        hands.hold(20_000)?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let menu = |qmp: &mut crate::screen::Qmp, row: &str| -> Result<(), String> {
            hands.play(qmp, &[Input::Key(Key::Home)])?;
            hands.hold(2000)?;
            hands.play(qmp, &tap(rp_shell::START))?;
            hands.hold(1500)?;
            hands.play(
                qmp,
                &tap(rp_shell::Shell::menu_entry(rp_shell::Shell::menu_row(row))),
            )
        };
        for &name in names {
            match name {
                "Start open" => hands.play(&mut qmp, &tap(rp_shell::START))?,
                "Calendar" => hands.play(&mut qmp, &[Input::Key(Key::Calendar)])?,
                "Contacts" => hands.play(&mut qmp, &[Input::Key(Key::Contacts)])?,
                "Music, no song" => {
                    hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
                    hands.hold(2000)?;
                    music_opened(&hands, &mut qmp)?;
                }
                "Calculator" | "Videos" => menu(&mut qmp, name)?,
                _ if name.ends_with(" standing") => hands.hold(62_000)?,
                _ => {}
            }
            let was = ram_log(root, hands.wsl)?.matches(LOW).count();
            if name.ends_with(" moving") {
                for _ in 0..3 {
                    hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
                    hands.hold(1500)?;
                    hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
                    hands.hold(38_500)?;
                }
            } else {
                hands.hold(95_000)?;
            }
            hands.dump(&format!(
                "still-idle-{}",
                name.replace([' ', ','], "-").to_lowercase()
            ))?;
            let log = ram_log(root, hands.wsl)?;
            wrong(name, &log)?;
            let r = rested(&since_line(&log, was))
                .ok_or_else(|| format!("still: {name}: its rest not in the log"))?;
            eprintln!(
                "    still: idle: {name}: {}% of {} s at the low voltage; held up {} passes by the card, {} by the sound; woken for {}",
                u64::from(r.low) * 100 / r.ms.max(1),
                r.ms / 1000,
                r.held[0],
                r.held[1],
                r.by
            );
            low.set(low.get() + u64::from(r.low));
        }
        Ok(())
    };
    let run = || -> Result<(), String> {
        let done = steps();
        if let Ok(text) = ram_log(root, hands.wsl) {
            *seen.borrow_mut() = text;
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
            timeout: Duration::from_secs(3600),
        },
    );
    let kept = scratch(root, &format!("still-idle-{code}-runlog.txt"))?;
    std::fs::write(&kept, seen.into_inner()).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran.map_err(|e| format!("{e} ({})", kept.display()))?;
    Ok(low.get())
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
        // Left alone long enough for the lower voltage: 2 s with no touch and
        // no frame, 2 s with no use of the card, and a line of the log a check
        // writes every 10 s (the 8 s above were too few, 2026-12-28).
        hands.hold(25_000)?;
        since("Today left alone longer", 1)?;
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(1500)?;
        if below_bar_differ(&again, &hands.dump("still-start-low")?) == 0 {
            return Err("still: a touch after the long rest opened nothing".into());
        }
        hands.play(&mut qmp, &[Input::Key(Key::Home)])?;
        at_rest(&hands, "still-today-third")?;
        // A song, its lyrics rolling.
        music_opened(&hands, &mut qmp)?;
        hands.play(
            &mut qmp,
            &tap(super::spots::place(Target::Player(1), false)?),
        )?;
        hands.hold(4000)?;
        hands.dump("still-now")?;
        hands.play(&mut qmp, &tap(super::spots::place(Target::Lyrics, false)?))?;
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
    wrong("the walk", &log)?;
    match lit_low(&log) {
        Some((n, ms)) if n > 0 => {
            eprintln!("    still: the walk: the lit screen at the low voltage {n} times, {ms} ms");
            Ok(())
        }
        r => Err(format!(
            "still: the lit screen never rested at the low voltage: {r:?} ({})",
            kept.display()
        )),
    }
}

/// The check: with the build switch set for everything it builds, itself
/// started again with it if need be. `only`: one part of it (`bites`,
/// `alarm`, `walk`, `idle`, `radar`, `videos`), so a failed part runs again alone.
pub fn still(root: &Path, only: Option<&str>) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // The pages left alone are the everyday build's, with the cable out alone:
    // the check's own log and fence would be measured with them.
    let lit = std::env::var(OUT).as_deref() == Ok(LIT);
    if only == Some("idle") && lit && std::env::var(VAR).is_err() {
        crate::cross()?;
        return idle(root);
    }
    let with = |args: &[&str], out: bool| -> Result<(), String> {
        let mut c = Command::new(&me);
        c.args(args).current_dir(root).env(VAR, CHECK);
        if args == ["emu-still", "idle"] {
            c.env_remove(VAR);
        }
        if out {
            c.env(OUT, LIT);
        } else {
            c.env_remove(OUT);
        }
        let done = c.status().map_err(|e| format!("still: {args:?}: {e}"))?;
        if done.success() {
            Ok(())
        } else {
            Err(format!("still: {args:?} failed with the chip put to sleep"))
        }
    };
    if only == Some("idle") {
        return with(&["emu-still", "idle"], true);
    }
    if std::env::var(VAR).as_deref() != Ok(CHECK) || !lit {
        return with(&[&["emu-still"], only.as_slice()].concat(), true);
    }
    const PARTS: [&str; 6] = ["bites", "alarm", "walk", "idle", "radar", "videos"];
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
    if asked("idle") {
        with(&["emu-still", "idle"], true)?;
    }
    for (part, name, kept) in [
        ("radar", "emu-radar-loop", "radar-loop-log.txt"),
        ("videos", "emu-videos", "videos-runlog.txt"),
    ] {
        if !asked(part) {
            continue;
        }
        // (both with their PC there: the pages left alone are a build that
        // greets none, and the radar, its pictures the dock's, asked nobody
        // and never played, 2026-12-31)
        with(&[name], false)?;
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
    fn a_clock_left_in_every_color_or_a_page_left_in_eight_is_no_pass() {
        let good = "standby: up at 60010 ms\npanel: 8 colors\npanel: every color\nstandby: awake at 9 ms\n";
        assert!(clock_colors(good).is_ok());
        for (a, b) in [
            ("panel: 8 colors\n", ""),
            ("panel: every color\n", ""),
            (
                "panel: 8 colors\n",
                "panel: 8 colors\npanel: every color\npanel: 8 colors\n",
            ),
            ("panel: 8 colors", "panel: BAD left on"),
        ] {
            assert!(clock_colors(&good.replace(a, b)).is_err(), "{b}");
        }
    }

    #[test]
    fn the_log_s_sleeps_are_counted_and_its_faults_found() {
        let line = "still: the 2700G asleep 12 times, 900 ms in all; both ways at most 40 us; writes made again 0; left awake: picture 1, film or cursor 0";
        let log = format!("a\n{line}\nb\n{line}\n");
        assert_eq!(naps(&log), (24, 1800));
        let lit = "wakes: the lit screen rested at the low voltage 7 times, 912 ms since the start";
        assert_eq!(lit_low(lit), Some((7, 912)));
        assert_eq!(lit_low(&log), None);
        let line = |low: u32, card: u32| {
            format!(
                "wakes: the lit screen rested at the low voltage 3 times, {low} ms since the start; held up {card} passes by the card, 2 by the sound\nwakes: the screen on: in 30000 ms the loop woke 120 times, 0 before its time; asked 29000 ms of sleep, had 28000; the pen's thread 1, interrupts 2; asked by the look 118, a frame 2, sound 0\n"
            )
        };
        let page = [line(900, 4), line(20_900, 9), line(45_900, 9)].concat();
        assert_eq!(
            rested(&page),
            Some(Rested {
                ms: 60_000,
                low: 45_000,
                held: [5, 0],
                by: "the look 118, a frame 2, sound 0".into()
            })
        );
        assert_eq!(rested(&line(900, 4)), None, "no whole window");
        // the page before it left out, all of it
        let log = [line(100, 1), line(500, 2), page.clone()].concat();
        assert_eq!(since_line(&log, 2), page);
        let up = "volts: up at 9 ms, after 60 s of standby: down 3 times, low for 15 ms in all, raised 2 times\nvolts: order: +0 us clock 104 pins 110, +0 us pins 100, +0 us pins 000, +9 us pins 100, +9 us pins 110, +2700 us clock 520 pins 110\n";
        assert_eq!(clock_low(up), Ok((1, 15)));
        assert!(clock_low(&up.replace("clock 104", "clock 208")).is_err());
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
