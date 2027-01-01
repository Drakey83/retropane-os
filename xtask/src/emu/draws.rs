//! `cargo xtask emu-draws` (R659): the whole OS's battery run
//! (`rp_today::draws`, `RP_DRAW_RUN=2`) through all its states, on a played
//! battery and a played cable: the figures mean nothing here, what is shown
//! is that each state came with its own savings on and no other's, by the
//! voltage pins, the clock and the 2700G's sleep as they read meanwhile.

use super::apps::Hands;
#[allow(clippy::wildcard_imports)]
use super::*;

/// How many states the run has, each at the lower voltage; the short run
/// beside Windows Mobile (`RP_DRAW_SHORT`) has [`SHORT`].
const STATES: usize = 12;
const SHORT: usize = 6;
/// The moving sky's (`RP_DRAW_SKY`, R1435).
const SKIES: usize = 4;

/// The state that puts the memory on the 2700G's chip to sleep, the last. The emulator can't
/// show it: its `ODFBSTAT` gives back what was last asked (0 awake) where
/// the X51v's says 4 (docs/hw/2700g.md), so the driver rightly refuses there,
/// [`REFUSED`], and the state is `BAD`. All else of it is still asked for.
const REFUSED: &str = "still: BAD the memory on the chip: Status(0)";

/// Whether `l` is what the emulator alone makes of the last state, `k`: its
/// panel off at every reading, and nothing wrong but that memory.
fn on_chip(l: &str, k: usize) -> bool {
    let bad = format!("draw: state {k} BAD, not as asked: 200 mA (200 to 200, ");
    l.contains(&bad) && missing_that_alone(l) == Some(true)
}

/// [`on_chip`]'s figures; none where a line has not got them.
fn missing_that_alone(l: &str) -> Option<bool> {
    let n = |key: &str| after(l, key);
    let all = l
        .split(" readings)")
        .next()?
        .rsplit(' ')
        .next()?
        .parse()
        .ok()?;
    let every = |key: &str| n(key) == Some(all);
    Some(
        all > 0
            && every("the panel off in ")
            && every("104 MHz at 000 in ")
            && every("the sound's lines low in ")
            && every("the Wi-Fi reset low in ")
            && n("the picture white in ") == Some(0)
            && n("the extras ") == Some(7)
            && n("the memory on the chip asleep ") == Some(0),
    )
}

/// The radios' own run. No radio answers in the emulator, so its three states
/// must be `BAD` (one that read would be a figure for a radio that isn't
/// there); the two without one read, and the run comes to its end by itself.
fn judge_radios(log: &str) -> Result<String, String> {
    for (k, word) in [(1, "read"), (2, "BAD"), (3, "BAD"), (4, "BAD"), (5, "read")] {
        let want = format!("draw: state {k} {word}");
        if log.matches(&want).count() != 1 {
            return Err(format!("draws: {want:?} not once in the log"));
        }
    }
    if !log.contains("draw: over, every state had its turn") {
        return Err("draws: the run did not come to its end".into());
    }
    Ok("the radios' run in its order; none is said to be on where none is".into())
}

/// The number after `key` in `l`.
fn after(l: &str, key: &str) -> Option<u32> {
    let r = l.split(key).nth(1)?;
    r[..r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len())]
        .parse()
        .ok()
}

/// What the run's log must say.
fn judge(log: &str, volts: bool, states: usize) -> Result<String, String> {
    if let Some(l) = log.lines().find(|l| {
        ["draw: ", "volts: ", "still: ", "panel: "]
            .iter()
            .any(|w| l.split(w).nth(1).is_some_and(|r| r.contains("BAD")))
            && !l.contains(REFUSED)
            && !on_chip(l, states)
            || crashed(l)
    }) {
        return Err(l.trim().into());
    }
    // the states of the low voltages are passed by without them
    for k in 1..=states {
        if log.contains(&format!("draw: state {k} passed by: ")) == volts {
            return Err(format!("state {k}'s voltage was not taken as asked"));
        }
    }
    if !volts && log.contains("volts: down to Dell") {
        return Err("the voltage went down though it was not allowed".into());
    }
    for k in (1..=states).filter(|_| volts) {
        let read = format!("draw: state {k} read: 200 mA (200 to 200, ");
        let is = |l: &str| l.contains(&read) || k == states && on_chip(l, k);
        if log.lines().filter(|l| is(l)).count() != 1 {
            return Err(format!("state {k} not read once"));
        }
    }
    // (with every state passed by there is nothing to take it out for)
    if log.contains("draw: the light on: out of the dock now") != volts {
        return Err("the cable was asked for wrongly, or never".into());
    }
    if !log.contains("draw: over, every state had its turn") {
        return Err("it did not come to its end".into());
    }
    let left = log.lines().filter(|l| on_chip(l, states)).count();
    Ok(format!(
        "{states} states, each with its own savings on; {left} of them (the last) without the memory on the chip asleep, which only the X51v can show"
    ))
}

/// The board as Windows Mobile leaves it: its copy of the switches, the
/// panel's supplies among them, and the pins' directions (read on the X51v,
/// rp-wmstates, 2026-12-27): without them the panel is rightly left on.
pub(super) fn wm_board_args() -> Vec<String> {
    let mut args = wm_cpld_table_args();
    for (at, dir) in [
        (0x40E0_000C_u32, 0xF3FB_861C_u32),
        (0x40E0_0010, 0xFCEF_BFFF),
        (0x40E0_0014, 0x1207_FFFF),
        (0x40E0_010C, 0x007F_E7C0),
    ] {
        args.extend([
            "-device".into(),
            format!("loader,addr={at:#x},data={dir:#x},data-len=4"),
        ]);
    }
    args
}

/// The check; `build`: its image only; `no-volts`: the run not allowed to
/// lower the voltage; `short`: the five states beside Windows Mobile's, the
/// log's lines gathered while the voltage is low; `judge`: the last run's kept log once more, no emulator.
pub fn draws(root: &Path, only: Option<&str>) -> Result<(), String> {
    if only == Some("judge") {
        let kept = scratch(root, "draws.txt")?;
        let log = std::fs::read_to_string(&kept).map_err(|e| format!("{}: {e}", kept.display()))?;
        eprintln!(
            "    draws OK, by its kept log: {}",
            judge(&log, true, STATES)?
        );
        return Ok(());
    }
    let volts = only != Some("no-volts");
    let short = only == Some("short");
    let radios = only == Some("radios");
    let sky = only == Some("sky");
    let states = match (short, sky) {
        (true, _) => SHORT,
        (_, true) => SKIES,
        _ => STATES,
    };
    let mut envs = vec![
        ("RP_DRAW_RUN", "2"),
        ("RP_LOW_VOLTS", "1"),
        ("RP_STILL_SLEEP", "1"),
        ("RP_LOW_VOLTS_104", "1"),
        ("RP_OWNER_PRESENT", "1"),
    ];
    if !volts {
        envs.push(("RP_DRAW_NO_VOLTS", "1"));
    }
    if short {
        envs.extend([("RP_DRAW_SHORT", "1"), ("RP_LOG_GATHER", "1")]);
    }
    if sky {
        envs.extend([("RP_DRAW_SKY", "1"), ("RP_LOG_GATHER", "1")]);
    }
    if radios {
        envs.extend([
            ("RP_DRAW_RADIOS", "1"),
            ("RP_BT_SLEEP", "2000"),
            ("RP_LOG_GATHER", "1"),
        ]);
    }
    let image = variant_image_envs(root, "rp-today", &envs)?;
    if only == Some("build") {
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let sd = today_card(root, &crate::arm_release(root))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let input = rp_loadproto::frame(&payload);
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen = std::cell::RefCell::new(String::new());
    let watch = || -> Result<(), String> {
        for _ in 0..3_000 {
            hands.hold(500)?;
            *seen.borrow_mut() = super::game::ram_log(root, hands.wsl)?;
            if seen.borrow().contains("draw: over, ") {
                break;
            }
        }
        Ok(())
    };
    let mut args = wm_board_args();
    args.extend(["-icount".into(), "shift=0".into()]);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: &extra,
            input: Some((&input, rp_today::MARKER)),
            during: Some(&watch),
            then: None,
            timeout: Duration::from_secs(2_400),
        },
    );
    let log = seen.into_inner();
    let kept = scratch(root, "draws.txt")?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    if radios {
        eprintln!("    draws OK: {}", judge_radios(&log)?);
        return Ok(());
    }
    let said =
        judge(&log, volts, states).map_err(|e| format!("draws: {e} ({})", kept.display()))?;
    eprintln!("    draws OK: {said}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_radio_that_is_not_there_never_reads() {
        let mut log = String::new();
        for (k, w) in [(1, "read"), (2, "BAD"), (3, "BAD"), (4, "BAD"), (5, "read")] {
            log += &format!("draw: state {k} {w}: 90 mA\n");
        }
        assert!(judge_radios(&log).is_err(), "no end");
        log += "draw: over, every state had its turn\n";
        assert!(judge_radios(&log).is_ok());
        assert!(judge_radios(&log.replace("state 3 BAD", "state 3 read")).is_err());
    }

    #[test]
    fn only_the_chip_s_own_memory_may_be_missing() {
        let l = "draw: state 11 BAD, not as asked: 200 mA (200 to 200, 9 readings); the pins at 100 in 0, 104 MHz at 000 in 9, 208 MHz or less in 9, the USB power off in 9, the sound's lines low in 9, the Wi-Fi reset low in 9, the picture white in 0, the extras 7 (PLL lock 0 us at most, PLLSTAT 0 while off), the 2700G asleep 0 ms, the panel off in 9, the memory on the chip asleep 0 ms";
        assert!(on_chip(l, 11));
        // the panel left on, a line up, another state: each is still BAD
        assert!(!on_chip(&l.replace("panel off in 9", "panel off in 0"), 11));
        assert!(!on_chip(&l.replace("lines low in 9", "lines low in 8"), 11));
        assert!(!on_chip(&l.replace("state 11", "state 9"), 11));
    }

    #[test]
    fn a_saving_that_never_came_on_is_no_pass() {
        let mut log = String::from("draw: the light on: out of the dock now\n");
        for k in 1..=STATES {
            log += &format!("draw: state {k} read: 200 mA (200 to 200, 11 readings); the pins\n");
        }
        assert!(judge(&log, true, STATES).is_err(), "no end");
        log += "draw: over, every state had its turn\n";
        assert!(judge(&log, true, STATES).is_ok());
        // a run without it has to say so, and never go down
        assert!(judge(&log, false, STATES).is_err());
        let mut by = log.clone();
        for k in 1..=STATES {
            by = by.replace(
                &format!("draw: state {k} read:"),
                &format!("draw: state {k} passed by: its"),
            );
        }
        assert!(
            judge(&by, false, STATES).is_err(),
            "asked for the cable for nothing"
        );
        by = by.replace("the light on", "");
        assert!(judge(&by, false, STATES).is_ok());
        assert!(judge(&by, true, STATES).is_err());
        let bad = log.replace("state 5 read:", "state 5 BAD, not as asked:");
        assert!(judge(&bad, true, STATES).is_err());
        assert!(judge(&log.replace("draw: state 8 read", ""), true, STATES).is_err());
        assert!(judge(&log.replace("the light on", ""), true, STATES).is_err());
        assert!(
            judge(
                &format!("{log}still: BAD the 2700G's memory would not sleep"),
                true,
                STATES
            )
            .is_err()
        );
    }
}
