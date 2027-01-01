//! `cargo xtask emu-runout` (R707, ADR-0031): the battery running out under
//! a song with its lyrics rolling, in the check's own build
//! (`RP_TODAY_PLAY_DRAIN=1`, which plays the battery: the emulator's X51v is
//! always on power).
//!
//! Iterate: the textbook check sets the level to 0 and looks for the notice.
//! Ours plays readings through the OS's own gauge: a sag to nothing that
//! recovers first, which must end nothing, then the real way down, in its
//! order, and the dock; and a change made as the battery got low must reach
//! the card while the lyrics still move.

use super::apps::{Hands, tap};
use super::game::ram_log;
use super::happy::{at_rest, card, music_opened, song_long};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app_music::Target;

const VAR: &str = "RP_TODAY_PLAY_DRAIN";
const COVER: &[u8] = include_bytes!("../../../shell/pim/src/jpeg_fixtures/base420.jpg");

/// What the log must hold, in this order.
const STEPS: [&str; 8] = [
    "says empty: read again in 5 s, nothing ended",
    "battery: low (",
    "battery: the check's change made: true",
    "battery: a change on the card, all still false",
    "says empty: read again in 5 s, nothing ended",
    "battery: empty at ",
    "battery: empty: song held true",
    "battery: on power again: song goes on true",
];

/// The first of [`STEPS`] that `log` lacks after the ones before it.
fn missing(log: &str) -> Option<&'static str> {
    let mut rest = log;
    STEPS.into_iter().find(|s| match rest.split_once(s) {
        Some((_, after)) => {
            rest = after;
            false
        }
        None => true,
    })
}

/// The last reading's time, s since the start.
fn read_at(log: &str) -> Option<u32> {
    log.lines()
        .filter(|l| l.contains("battery: ") && l.contains(" mV (about "))
        .filter_map(|l| {
            l.rsplit(", at ")
                .next()?
                .trim()
                .strip_suffix(" s")?
                .parse()
                .ok()
        })
        .next_back()
}

/// The check, started again by itself with its build switch set.
pub fn runout(root: &Path) -> Result<(), String> {
    if std::env::var(VAR).is_err() {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let ok = Command::new(me)
            .arg("emu-runout")
            .current_dir(root)
            .env(VAR, "1")
            .status()
            .map_err(|e| format!("runout: {e}"))?
            .success();
        return ok.then_some(()).ok_or_else(|| "runout: failed".into());
    }
    crate::cross()?;
    crate::osbuild::build(root)?;
    let loader = raw_image(root, "rp-loader")?;
    let sd = scratch(root, "runout-card.img")?;
    let words: String = (0..400)
        .map(|i| format!("[{:02}:{:02}.00]line {i}\n", i / 60, i % 60))
        .collect();
    card(
        root,
        &sd,
        &[
            ("Music/A1.mp3", song_long("Blue Hour", 1, COVER, 130)),
            ("Music/A1.lrc", words.into_bytes()),
        ],
    )?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let kept = std::cell::RefCell::new(String::new());
    let steps = || -> Result<(), String> {
        at_rest(&hands, "runout-today")?;
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        music_opened(&hands, &mut qmp)?;
        hands.play(
            &mut qmp,
            &tap(super::spots::place(Target::Player(1), false)?),
        )?;
        // The lyrics opened late, so that they still roll at the sag (123 s):
        // a minute after the last touch the standby clock is over them, and
        // nothing moves (2026-12-28: a change went to the card then, and this
        // waited in vain for one written while they rolled).
        for _ in 0..90 {
            if read_at(&ram_log(root, hands.wsl)?) >= Some(60) {
                break;
            }
            hands.hold(1000)?;
        }
        hands.hold(25_000)?;
        hands.play(&mut qmp, &tap(super::spots::place(Target::Lyrics, false)?))?;
        for _ in 0..300 {
            hands.hold(1000)?;
            let log = ram_log(root, hands.wsl)?;
            if log.lines().any(crashed) {
                return Err("runout: a crash".into());
            }
            if missing(&log).is_none() {
                // played on after the dock: nothing crashes behind it
                hands.hold(5000)?;
                return Ok(());
            }
        }
        Err("runout: not over in 300 s".into())
    };
    let run = || -> Result<(), String> {
        let done = steps();
        if let Ok(text) = ram_log(root, hands.wsl) {
            *kept.borrow_mut() = text;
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
            timeout: Duration::from_secs(2400),
        },
    );
    let log = kept.into_inner();
    let to = scratch(root, "runout-runlog.txt")?;
    std::fs::write(&to, &log).map_err(|e| format!("{}: {e}", to.display()))?;
    for l in log.lines().filter(|l| l.contains("battery: ")) {
        eprintln!("    {l}");
    }
    if let Some(s) = missing(&log) {
        return Err(format!("runout: no {s:?} in its order ({})", to.display()));
    }
    ran.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_s_time_is_read() {
        let l = "battery: 3690 mV (about 25%), 300 mA from the battery, 3760 mV at rest, 235 mohm (0 learned), at 63 s\n";
        assert_eq!(read_at(l), Some(63));
        assert_eq!(
            read_at(&format!("{l}battery: 14.0 C (raw 2000)\n")),
            Some(63)
        );
        assert_eq!(read_at("battery: a change on the card\n"), None);
    }

    #[test]
    fn the_steps_count_only_in_their_order() {
        let all = STEPS.join("\n");
        assert_eq!(missing(&all), None);
        let mut turned = STEPS;
        turned.swap(1, 6);
        assert!(missing(&turned.join("\n")).is_some());
        assert_eq!(missing(""), Some(STEPS[0]));
    }
}
