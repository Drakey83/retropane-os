//! `cargo xtask emu-buttons` (R1151): buttons tapped while apps open, on the
//! OS's own image. A tap that begins and ends inside one long pass of the
//! OS's loop was lost until then; every one must arrive.
//!
//! That walk alone proves no cure: on the OS from before the fix it lost
//! none of its 36 taps either (2026-12-26), this emulator's passes being too
//! short to hold a whole tap. `cargo xtask emu-buttons-slow` ([`slow`])
//! makes them long and is the before and after.
//!
//! Iterate: the usual check presses, waits for the screen to settle and
//! presses again, so it never meets the bug; ours taps on through each
//! opening, and the slow one reads how many taps arrived off the screen, so
//! neither OS's own count is taken at its word.

use super::apps::{Hands, card, tap};
use super::happy::at_rest;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_shell::Shell;

/// The program buttons (docs/hw/keypad.md's emulator keys), each opening
/// its app.
const APPS: [&str; 3] = ["f1", "f2", "f5"];
/// Taps through one opening.
const TAPS: usize = 12;

/// The number before or after `mark` in the log's line.
fn after(log: &str, mark: &str) -> Option<u32> {
    let rest = log.rsplit_once(mark)?.1;
    let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
    n.parse().ok()
}

/// The rounds' taps: ms down, ms up (12 down is the shortest the first
/// check took, so none is easier to catch than before).
const BEATS: [(u64, u64); 4] = [(12, 12), (12, 17), (12, 9), (12, 23)];

/// Made-up people for the card, so Contacts opens on a list.
const PEOPLE: [(&[u8], &[u8], &[u8]); 4] = [
    (b"Anna", b"Example", b"+12025550101"),
    (b"Ben", b"Sample", b"+12025550102"),
    (b"Carla", b"Placeholder", b"+12025550103"),
    (b"Dan", b"Testman", b"+12025550104"),
];

/// [`PEOPLE`] put in the card's organiser as the OS itself saves them.
fn with_people(disk: &mut card::Disk, start: u32) -> Result<(), String> {
    use rp_pim::store::{Kind, tag};
    use rp_today::organiser;
    let (files, _) = organiser::find(&mut *disk, start, &mut vec![0u8; 32 * 1024])?;
    let mut memory = vec![0u8; rp_pim::store::MEMORY];
    let mut store = rp_pim::store::Store::new(&mut memory);
    store.load_start(None);
    for (first, last, mobile) in PEOPLE {
        let fields = [
            (tag::FIRST, first),
            (tag::LAST, last),
            (tag::MOBILE, mobile),
        ];
        store
            .put(Kind::Contact, None, &fields)
            .map_err(|e| format!("buttons: {e:?}"))?;
    }
    loop {
        match organiser::save(&mut *disk, &files, &mut store, 64) {
            (_, true) => return Err("buttons: the people not written".into()),
            (0, false) => return Ok(()),
            _ => {}
        }
    }
}

/// Where the image keeps the count of the pen's thread's looks at the
/// buttons (`image::pen::BUSY`); `None`: an image from before it had one.
fn looks_at(root: &Path) -> Result<Option<usize>, String> {
    let o = Command::new(crate::builds::nm()?)
        .arg("-C")
        .arg(crate::arm_release(root).join("rp-today"))
        .output()
        .map_err(|e| format!("llvm-nm: {e}"))?;
    Ok(String::from_utf8_lossy(&o.stdout)
        .lines()
        .find(|l| l.ends_with("rp_today::image::pen::BUSY"))
        .and_then(|l| usize::from_str_radix(l.split(' ').next()?, 16).ok()))
}

/// The walk.
pub fn buttons(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let (mut disk, start) = card(&release, 64 << 20)?;
    with_people(&mut disk, start)?;
    let looks_at = looks_at(root)?;
    let sd = scratch(root, "buttons-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let run = || -> Result<(), String> {
        let rest = at_rest(&hands, "buttons-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // A key moved, then `ms` of the image's own time.
        let mut key = |code: &str, down: bool, ms: u64| -> Result<(), String> {
            qmp.key(code, down)?;
            let mut mon = crate::screen::Monitor::connect(monitor_port())?;
            let mut clock = super::audio::GuestClock::start(&mut mon, "buttons")?;
            while clock.ms()? < ms {}
            Ok(())
        };
        // Nothing touched, no music: the pen's thread's looks over 10 s of
        // the image's time, each one its 5 ms run out. Said, not judged (the
        // battery session's): a loop asleep leaves the thread untimed. On
        // Today, whose sky moves, and on a still app below.
        let count = || -> Result<Option<u32>, String> {
            looks_at
                .map(|at| {
                    let b = super::game::guest_ram(root, hands.wsl, at, 4, "buttons-looks.bin")?;
                    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                })
                .transpose()
        };
        let still = |page: &str| -> Result<(), String> {
            // The monitor takes one connection: the clock's is shut before
            // the count opens its own (the two at once hung the run).
            let a = count()?;
            let (from, to) = {
                let mut mon = crate::screen::Monitor::connect(monitor_port())?;
                let mut clock = super::audio::GuestClock::start(&mut mon, "buttons")?;
                let from = clock.ms()?;
                while clock.ms()? < from + 10_000 {
                    poll_pause(Duration::from_millis(50));
                }
                (from, clock.ms()?)
            };
            let b = count()?;
            if let (Some(a), Some(b)) = (a, b) {
                eprintln!(
                    "    buttons: {page}, nothing touched: {} looks by the pen's thread in {} ms",
                    b.wrapping_sub(a),
                    to - from
                );
            }
            Ok(())
        };
        still("Today")?;
        // Each round's taps at a beat of their own, so they fall all through
        // an opening's passes: with one round at one beat, whether any fell
        // in a busy pass was chance (2 of 36 once, none of 36 twice).
        for (app, (down, up)) in BEATS.iter().flat_map(|&r| APPS.map(|a| (a, r))) {
            key(app, true, 15)?;
            key(app, false, 1)?;
            for _ in 0..TAPS {
                key("down", true, down)?;
                key("down", false, up)?;
            }
            hands.hold(3000)?;
            key("f4", true, 60)?;
            key("f4", false, 60)?;
            hands.hold(3000)?;
        }
        // The middle button on an app in Start, once and twice: a second
        // press while it opens reaches the app now. Said, not judged: how
        // that should feel is the user's.
        for (name, row) in [
            ("Contacts", Shell::menu_row("Contacts")),
            ("Calculator", Shell::menu_row("Calculator")),
        ] {
            let mut ends = Vec::new();
            for presses in [1, 1, 2] {
                // Start's key, its menu, the row
                for _ in 0..2 {
                    key("ret", true, 60)?;
                    key("ret", false, 600)?;
                }
                for _ in 0..row {
                    key("down", true, 60)?;
                    key("down", false, 60)?;
                }
                hands.hold(500)?;
                for _ in 0..presses {
                    key("ret", true, 60)?;
                    key("ret", false, 60)?;
                }
                hands.hold(4000)?;
                let n = ends.len();
                if n == 0 {
                    still(name)?;
                }
                ends.push(hands.dump(&format!("buttons-{name}-{n}-{presses}"))?);
                key("f4", true, 60)?;
                key("f4", false, 60)?;
                at_rest(&hands, "buttons-between")?;
            }
            let differ = |a: usize| super::game::below_bar_differ(&ends[a], &ends[2]);
            let opened = super::game::below_bar_differ(&ends[0], &rest);
            eprintln!(
                "    buttons: {name}: opened from Start ({opened} pixels off Today); pressed twice against once: {} pixels, once against once: {}",
                differ(1),
                super::game::below_bar_differ(&ends[0], &ends[1])
            );
            if opened < 10_000 {
                return Err(format!("buttons: {name} never opened from Start's row"));
            }
        }
        at_rest(&hands, "buttons-end")?;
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
    let log = out.rsplit_once("RPL LOG").map_or(&out[..], |(_, l)| l);
    let kept = dir.join("buttons-runlog.txt");
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    if crashed(log) {
        return Err(format!("buttons: the image crashed:{log}"));
    }
    let lost = after(log, "button taps missed between scans ")
        .ok_or_else(|| format!("buttons: no count in the log ({})", kept.display()))?;
    let looks = after(log, "the pen's thread at the buttons: ");
    let seen = after(log, " looks, ");
    eprintln!(
        "    buttons: {} taps while {} apps opened: {lost} lost; the pen's thread's looks {looks:?}, changes seen in a busy pass {seen:?}",
        TAPS * APPS.len() * BEATS.len(),
        APPS.len() * BEATS.len()
    );
    if lost > 0 {
        return Err(format!("buttons: {lost} taps lost while an app opened"));
    }
    if seen.unwrap_or(0) == 0 {
        return Err("buttons: no tap fell in a busy pass, so nothing was checked".into());
    }
    Ok(())
}

/// The guest's nanoseconds an instruction in [`slow`], as a power of two:
/// 16 times the other checks' passes, so a tap fits inside one whole.
const SLOW: &str = "shift=4";
/// Taps down Start's menu in one round: under the 8 the queue holds.
const DOWN: usize = 6;
/// Rounds of them.
const ROUNDS: usize = 5;

/// `cargo xtask emu-buttons-slow`: quick taps down Start's menu on a slowed
/// processor, each menu redraw one long pass. How many arrived is read off
/// the screen: the row lit after a round is matched against the same menu
/// after 0 to [`DOWN`] slow taps, a second apart. An OS that loses a tap
/// inside a pass stops short.
pub fn slow(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let (disk, _) = card(&release, 64 << 20)?;
    let sd = scratch(root, "buttons-slow-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let short = std::cell::Cell::new(0usize);
    let run = || -> Result<(), String> {
        at_rest(&hands, "buttons-slow-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        // A key moved, then `ms` of the image's own time.
        let key =
            |qmp: &mut crate::screen::Qmp, code: &str, down: bool, ms: u64| -> Result<(), String> {
                let mut mon = crate::screen::Monitor::connect(monitor_port())?;
                let mut clock = super::audio::GuestClock::start(&mut mon, "buttons slow")?;
                qmp.key(code, down)?;
                while clock.ms()? < ms {}
                Ok(())
            };
        // Start's menu opened from Today, and closed again.
        let mut rows = Vec::new();
        for taps in 0..=DOWN {
            for _ in 0..2 {
                key(&mut qmp, "ret", true, 100)?;
                key(&mut qmp, "ret", false, 1500)?;
            }
            for _ in 0..taps {
                key(&mut qmp, "down", true, 100)?;
                key(&mut qmp, "down", false, 900)?;
            }
            hands.hold(1500)?;
            rows.push(hands.dump(&format!("buttons-slow-row{taps}"))?);
            key(&mut qmp, "f4", true, 100)?;
            key(&mut qmp, "f4", false, 100)?;
            at_rest(&hands, "buttons-slow-between")?;
        }
        for (i, pair) in rows.windows(2).enumerate() {
            if super::game::below_bar_differ(&pair[0], &pair[1]) == 0 {
                return Err(format!("buttons slow: slow tap {} moved no row", i + 1));
            }
        }
        for round in 0..ROUNDS {
            for _ in 0..2 {
                key(&mut qmp, "ret", true, 100)?;
                key(&mut qmp, "ret", false, 1500)?;
            }
            // The emulator's own timed presses, on the guest's clock: a
            // press and a release sent from here were each about 240 ms of
            // it apart (2026-12-26), longer than a pass.
            for _ in 0..DOWN {
                qmp.tap_key("down", 12)?;
            }
            hands.hold(3000)?;
            let end = hands.dump(&format!("buttons-slow-round{round}"))?;
            let off: Vec<usize> = rows
                .iter()
                .map(|r| super::game::below_bar_differ(r, &end))
                .collect();
            let kept = (0..=DOWN).min_by_key(|&k| off[k]).unwrap_or(0);
            eprintln!(
                "    buttons slow: round {round}: {DOWN} taps, {kept} kept, {} lost (pixels off the menu after 0 to {DOWN} slow taps: {off:?})",
                DOWN - kept
            );
            // no row it stands clearly on: the reading says nothing
            if off.iter().filter(|&&o| o <= off[kept]).count() != 1 {
                return Err(format!("buttons slow: round {round}'s row can't be told"));
            }
            short.set(short.get() + DOWN - kept);
            key(&mut qmp, "f4", true, 100)?;
            key(&mut qmp, "f4", false, 100)?;
            at_rest(&hands, "buttons-slow-between")?;
        }
        let entries = Shell::menu_entries(true, false);
        hands.play(&mut qmp, &tap(rp_shell::START))?;
        hands.hold(2000)?;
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
            extra: &["-icount", SLOW],
            input: Some((&rp_loadproto::frame(&payload), rp_today::MARKER)),
            during: Some(&run),
            then: Some("RPL END"),
            timeout: Duration::from_secs(1800),
        },
    )?;
    let (all, lost) = (DOWN * ROUNDS, short.get());
    eprintln!(
        "    buttons slow: {all} quick taps: {} kept, {lost} lost",
        all - lost
    );
    let log = out.rsplit_once("RPL LOG").map_or(&out[..], |(_, l)| l);
    let kept = dir.join("buttons-slow-runlog.txt");
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    if crashed(log) {
        return Err(format!("buttons slow: the image crashed:{log}"));
    }
    eprintln!(
        "    buttons slow: the OS's own count, one a scan at most before the fix: {:?}; the pen's thread saw {:?} changes",
        after(log, "button taps missed between scans "),
        after(log, " looks, ")
    );
    if lost > 0 {
        return Err(format!("buttons slow: {lost} of {all} taps lost"));
    }
    Ok(())
}
