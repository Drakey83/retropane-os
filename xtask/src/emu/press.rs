//! `cargo xtask emu-press` (R1189): a program read on the press straight
//! into its own memory, through every way a press can go.

use super::apps::Hands;
use super::game::ram_log;
use super::happy::{at_rest, card, tap, until};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_shell::{Input, Key, Shell};

/// What the log says of one opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Opened {
    /// Its file's bytes, and those a press had read.
    bytes: u32,
    ahead: u32,
    /// The rest read and the program loaded (us).
    read: u32,
    load: u32,
}

/// Every opening of `name` in the log, first to last.
fn opened(log: &str, name: &str) -> Vec<Opened> {
    let line = |l: &str| {
        let (_, l) = l.split_once(&format!("program: {name} read in "))?;
        let n: Vec<u32> = l
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|w| w.parse().ok())
            .collect();
        let &[read, bytes, ahead, load, ..] = &n[..] else {
            return None;
        };
        Some(Opened {
            bytes,
            ahead,
            read,
            load,
        })
    };
    log.lines().filter_map(line).collect()
}

/// The free pages as `name`'s last press began and as what it read was
/// given back, and the bytes that were.
fn given_back(log: &str, name: &str) -> Option<(u32, u32, u32)> {
    let last = |what: &str| log.lines().rfind(|l| l.contains(what));
    let pages = |l: &str| -> Option<u32> {
        l.rsplit_once("; ")?
            .1
            .trim()
            .strip_suffix(" pages free")?
            .parse()
            .ok()
    };
    let began = last(&format!("program: {name} read ahead on the press"))?;
    let back = last(&format!("program: {name}'s read ahead given back"))?;
    let had = back
        .rsplit_once('(')?
        .1
        .split_once(" bytes")?
        .0
        .parse()
        .ok()?;
    Some((pages(began)?, pages(back)?, had))
}

/// The middle of Start's row `name`.
fn row(name: &str) -> (u16, u16) {
    let r = Shell::menu_entry(Shell::menu_row(name));
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// `cargo xtask emu-press`: Music by a long press (most of it read by the
/// release), Tasks by a short tap, Calendar by its button (no press), a
/// press on Notes slid off Start (every page given back), a press on
/// Calculator with the card pulled out under it (refused, nothing lost,
/// and opened once the card is back).
///
/// Its times say nothing of the X51v (the emulator's card is as fast as
/// the PC): they are printed, never judged.
pub fn press(root: &Path) -> Result<(), String> {
    crate::osbuild::build(root)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let sd = scratch(root, "press-card.img")?;
    card(root, &sd, &[])?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let monitor = |cmd: &str| -> Result<(), String> {
        let a = crate::screen::Monitor::connect(monitor_port())?.query(cmd)?;
        if a.contains("rror") {
            return Err(format!("monitor: `{cmd}`: {a}"));
        }
        Ok(())
    };
    let log = std::cell::RefCell::new(String::new());
    let walk = || -> Result<(), String> {
        at_rest(&hands, "press-0-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let start = tap(rp_shell::START);
        let home = |qmp: &mut crate::screen::Qmp| {
            hands.play(qmp, &[Input::Key(Key::Home)])?;
            hands.hold(1500)
        };
        // the one opening of `name`, once the log has it
        let one = |name: &str| -> Result<Opened, String> {
            let l = until(&hands, 20, &format!("{name} opened"), &|l| {
                !opened(l, name).is_empty()
            })?;
            Ok(opened(&l, name)[0])
        };
        // a long press
        hands.play(&mut qmp, &start)?;
        let (x, y) = row("Music");
        hands.play(&mut qmp, &[Input::PenDown { x, y }])?;
        hands.hold(2500)?;
        hands.play(&mut qmp, &[Input::PenUp { x, y }])?;
        let got = one("Music")?;
        if got.ahead < got.bytes / 2 {
            return Err(format!(
                "press: Music held 2.5 s, and only this read: {got:?}"
            ));
        }
        hands.hold(3000)?;
        hands.dump("press-1-music")?;
        home(&mut qmp)?;
        // a short tap
        hands.play(&mut qmp, &start)?;
        let (x, y) = row("Tasks");
        touch(&mut qmp, &Action::TouchDown(x, y))?;
        hands.hold(40)?;
        touch(&mut qmp, &Action::TouchUp)?;
        one("Tasks")?;
        hands.hold(1500)?;
        hands.dump("press-2-tasks")?;
        home(&mut qmp)?;
        // no press
        hands.play(&mut qmp, &[Input::Key(Key::Calendar)])?;
        let got = one("Calendar")?;
        if got.ahead != 0 {
            return Err(format!("press: a button has no press to read in: {got:?}"));
        }
        home(&mut qmp)?;
        // slid off
        hands.play(&mut qmp, &start)?;
        let (x, y) = row("Notes");
        hands.play(&mut qmp, &[Input::PenDown { x, y }])?;
        hands.hold(1500)?;
        let off = (rp_today::W as u16 - 20, y);
        hands.play(&mut qmp, &[Input::PenMove { x: off.0, y: off.1 }])?;
        hands.play(&mut qmp, &[Input::PenUp { x: off.0, y: off.1 }])?;
        let l = until(&hands, 20, "Notes given back", &|l| {
            given_back(l, "Notes").is_some()
        })?;
        match given_back(&l, "Notes") {
            Some((before, after, had)) if had > 0 && after >= before => {}
            got => {
                return Err(format!(
                    "press: slid off Notes, its pages before and after and its bytes: {got:?}"
                ));
            }
        }
        if !opened(&l, "Notes").is_empty() {
            return Err("press: slid off Notes, and it opened".into());
        }
        hands.dump("press-3-slid-off")?;
        home(&mut qmp)?;
        // the card pulled out under a press
        hands.play(&mut qmp, &start)?;
        let (x, y) = row("Calculator");
        hands.play(&mut qmp, &[Input::PenDown { x, y }])?;
        monitor("eject -f sd0")?;
        hands.hold(1000)?;
        hands.play(&mut qmp, &[Input::PenUp { x, y }])?;
        hands.hold(2000)?;
        hands.dump("press-4-no-card")?;
        let arg = super::card::drive_arg(root, "sd", &sd)?;
        let path = arg.split("file=").nth(1).unwrap_or("").replace('\\', "/");
        monitor(&format!("change sd0 \"{path}\" raw"))?;
        until(&hands, 60, "the card back", &|l| {
            l.contains("SD slot: the card is")
        })?;
        hands.hold(2000)?;
        home(&mut qmp)?;
        let l = ram_log(root, hands.wsl)?;
        // (all of it may have been read before the card went)
        if opened(&l, "Calculator").is_empty() {
            hands.play(&mut qmp, &start)?;
            hands.play(
                &mut qmp,
                &tap(Shell::menu_entry(Shell::menu_row("Calculator"))),
            )?;
        }
        one("Calculator")?;
        hands.hold(1500)?;
        hands.dump("press-5-calculator")?;
        *log.borrow_mut() = ram_log(root, hands.wsl)?;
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
    let kept = dir.join("press-runlog.txt");
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    for l in log.lines().filter(|l| {
        ["program: ", "carousel: card", "storage: the loop waited"]
            .iter()
            .any(|w| l.contains(w))
    }) {
        eprintln!("    press: {}", l.trim());
    }
    if crashed(&log) {
        return Err(format!("press: the image crashed:{log}"));
    }
    ran.map_err(|e| format!("{e}\n(the log: {})", kept.display()))?;
    eprintln!(
        "    press OK: held, tapped, by its button, slid off and with the card pulled (screens target/emulator/apps-press-*.ppm, {})",
        kept.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log's own words, as `image/input.rs` and `press_ahead` write
    /// them.
    #[test]
    fn the_logs_lines_are_read() {
        let log = "1: program: Music read ahead on the press at 900 ms; 7000 pages free\n\
            2: program: Music read in 41200 us (359424 bytes, 212992 of them read ahead on the press), loaded in 9100 us; its place on the card in one run\n\
            3: program: Notes read ahead on the press at 5000 ms; 6800 pages free\n\
            4: program: Notes's read ahead given back at 6000 ms (81920 bytes); 6800 pages free\n";
        let want = Opened {
            bytes: 359_424,
            ahead: 212_992,
            read: 41_200,
            load: 9100,
        };
        assert_eq!(opened(log, "Music"), [want]);
        assert!(opened(log, "Notes").is_empty());
        assert_eq!(given_back(log, "Notes"), Some((6800, 6800, 81_920)));
        assert_eq!(given_back(log, "Music"), None);
    }

    /// Each row pressed is in Start, and sliding off lands beside it.
    #[test]
    fn the_rows_pressed_are_there() {
        for name in ["Music", "Tasks", "Notes", "Calculator"] {
            let r = Shell::menu_entry(Shell::menu_row(name));
            assert!(r.h > 0 && r.right() < rp_today::W as u16 - 20, "{name}");
        }
    }
}
