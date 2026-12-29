//! `cargo xtask emu-draws` (R659): the whole OS's battery run
//! (`rp_today::draws`, `RP_DRAW_RUN=2`) through all its states, on a played
//! battery and a played cable: the figures mean nothing here, what is shown
//! is that each state came with its own savings on and no other's, by the
//! voltage pins, the clock and the 2700G's sleep as they read meanwhile.

use super::apps::Hands;
#[allow(clippy::wildcard_imports)]
use super::*;

/// How many states the run has.
const STATES: usize = 9;

/// What the run's log must say.
fn judge(log: &str, volts: bool) -> Result<String, String> {
    if let Some(l) = log.lines().find(|l| {
        ["draw: ", "volts: ", "still: "]
            .iter()
            .any(|w| l.split(w).nth(1).is_some_and(|r| r.contains("BAD")))
            || crashed(l)
    }) {
        return Err(l.trim().into());
    }
    // the state of the voltage alone is passed by without it
    let by = log.contains("draw: state 5 passed by: the lower voltage was not allowed");
    if by == volts {
        return Err("the voltage's state was not taken as asked".into());
    }
    if !volts && log.contains("volts: down to Dell") {
        return Err("the voltage went down though it was not allowed".into());
    }
    for k in (1..=STATES).filter(|&k| volts || k != 5) {
        let read = format!("draw: state {k} read: 200 mA (200 to 200, ");
        if log.lines().filter(|l| l.contains(&read)).count() != 1 {
            return Err(format!("state {k} not read once"));
        }
    }
    if !log.contains("draw: the light on: out of the dock now") {
        return Err("never asked for the cable to come out".into());
    }
    if !log.contains("draw: over, every state had its turn") {
        return Err("it did not come to its end".into());
    }
    Ok(format!("{STATES} states, each with its own savings on"))
}

/// The check; `build`: its image only; `no-volts`: the run not allowed to
/// lower the voltage.
pub fn draws(root: &Path, only: Option<&str>) -> Result<(), String> {
    let volts = only != Some("no-volts");
    let image = variant_image_envs(
        root,
        "rp-today",
        &[
            ("RP_DRAW_RUN", "2"),
            ("RP_LOW_VOLTS", "1"),
            ("RP_STILL_SLEEP", "1"),
            ("RP_DRAW_NO_VOLTS", "1"),
        ][..if volts { 3 } else { 4 }],
    )?;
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
    let ran = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: sd.as_deref(),
            steps: &[],
            extra: &["-icount", "shift=0"],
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
    let said = judge(&log, volts).map_err(|e| format!("draws: {e} ({})", kept.display()))?;
    eprintln!("    draws OK: {said}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saving_that_never_came_on_is_no_pass() {
        let mut log = String::from("draw: the light on: out of the dock now\n");
        for k in 1..=STATES {
            log += &format!("draw: state {k} read: 200 mA (200 to 200, 11 readings); the pins\n");
        }
        assert!(judge(&log, true).is_err(), "no end");
        log += "draw: over, every state had its turn\n";
        assert!(judge(&log, true).is_ok());
        // a run without it has to say so, and never go down
        assert!(judge(&log, false).is_err());
        let by = log.replace(
            "draw: state 5 read:",
            "draw: state 5 passed by: the lower voltage was not allowed",
        );
        assert!(judge(&by, false).is_ok());
        assert!(judge(&by, true).is_err());
        let bad = log.replace("state 5 read:", "state 5 BAD, not as asked:");
        assert!(judge(&bad, true).is_err());
        assert!(judge(&log.replace("draw: state 9 read", ""), true).is_err());
        assert!(judge(&log.replace("the light on", ""), true).is_err());
        assert!(
            judge(
                &format!("{log}still: BAD the 2700G's memory would not sleep"),
                true
            )
            .is_err()
        );
    }
}
