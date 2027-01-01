//! `cargo xtask emu-clocksoak` (R1495, ADR-0031): the very image that cycles
//! the standby clock on the docked X51v by itself (`RP_CLOCK_SOAK`), run to
//! its end on the board as Windows Mobile leaves it. The emulator has no
//! timing chip: what is shown is that each way in and out sends its word, that
//! the last one left is every color, and that the page after it all is the
//! page before.

use super::apps::Hands;
use super::game::{below_bar_differ, ram_log};
use super::happy::at_rest;
#[allow(clippy::wildcard_imports)]
use super::*;

/// The image's minutes: what the X51v runs too.
const MINUTES: &str = "12";
/// Rounds it has time for, one of them lost to a slow start.
const ROUNDS: usize = 6;
const BACK: &str = "auto: back to the loader";
/// The line the OS ends with about the board, and how it must begin: `0x14`
/// bit 3, a supply of the panel's, on. Off (`14=0000`) it was in the first
/// run's log and nobody looked: the X51v stayed dark (2026-12-31).
const BITS: &str = "board bits put back as found: ";
const LIT: &str = "14=0008";

/// What the whole run's log must say: how many times the clock wore its 8
/// colors.
fn judge(log: &str) -> Result<usize, String> {
    if let Some(l) = log.lines().find(|l| {
        crashed(l)
            || l.contains("savings: off")
            || ["volts: ", "still: ", "panel: "]
                .iter()
                .any(|w| l.contains(w) && l.contains("BAD"))
    }) {
        return Err(l.trim().into());
    }
    if !log.contains("savings: on (0xff)") {
        return Err("not every saving was on".into());
    }
    let rounds = log.matches("soak: round ").count();
    if rounds < ROUNDS {
        return Err(format!("{rounds} rounds, {ROUNDS} at least"));
    }
    if !log.contains(BACK) {
        return Err("never on its way back to the loader".into());
    }
    match log.split_once(BITS) {
        Some((_, l)) if l.starts_with(LIT) => {}
        _ => return Err(format!("the panel's supplies not left on ({BITS}{LIT})")),
    }
    let words: Vec<&str> = log
        .lines()
        .filter_map(|l| l.strip_prefix("panel: ").map(str::trim))
        .filter(|l| l.contains("color"))
        .collect();
    let eight = words.iter().filter(|w| **w == "8 colors").count();
    // (in and out by turns: twice the same is a word lost or sent for nothing)
    if words.windows(2).any(|w| w[0] == w[1]) || words.last() != Some(&"every color") {
        return Err(format!("the panel's words out of turn: {words:?}"));
    }
    // (a round has three clocks that stay long enough to be drawn)
    if eight < 3 * rounds {
        return Err(format!("8 colors {eight} times in {rounds} rounds"));
    }
    Ok(eight)
}

/// The check; `build`: its image only.
pub fn clocksoak(root: &Path, only: Option<&str>) -> Result<(), String> {
    let image = variant_image_envs(
        root,
        "rp-today",
        &[("RP_CLOCK_SOAK", MINUTES), ("RP_CF_READ_ONLY", "1")],
    )?;
    if only == Some("build") {
        eprintln!("    clocksoak: {}", image.display());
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
        let before = at_rest(&hands, "clocksoak-before")?;
        for _ in 0..1_800 {
            hands.hold(1_000)?;
            let log = ram_log(root, hands.wsl)?;
            // (the loader, back, has a log of its own)
            if log.len() < seen.borrow().len() {
                break;
            }
            let bad = log.lines().any(crashed);
            let over = log.contains(BACK) && log.contains(BITS);
            *seen.borrow_mut() = log;
            if over || bad {
                break;
            }
        }
        // (the shutdown draws nothing in an unattended build: Today, or the
        // loader's own page if it was quicker)
        let after = hands.dump_now("clocksoak-after")?;
        eprintln!(
            "    clocksoak: {} pixels from the page before",
            below_bar_differ(&before, &after)
        );
        Ok(())
    };
    let args = super::draws::wm_board_args();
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
    let kept = scratch(root, "clocksoak-runlog.txt")?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    let n = judge(&log).map_err(|e| format!("clocksoak: {e} ({})", kept.display()))?;
    eprintln!(
        "    clocksoak OK: 8 colors {n} times, every color again after each and at the end; {}",
        image.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_left_in_eight_colors_or_a_run_cut_short_is_no_pass() {
        let mut good = String::from("savings: on (0xff) from 8000 ms\n");
        for r in 1..=ROUNDS {
            good += &"panel: 8 colors\npanel: every color\n".repeat(3);
            good += &format!("soak: round {r} done at 9 ms\n");
        }
        assert!(judge(&good).is_err(), "no way back");
        good += "auto: back to the loader\n";
        assert!(judge(&good).is_err(), "nothing said of the panel");
        good += "board bits put back as found: 14=0008 1C=000C\n";
        assert!(judge(&good.replace("14=0008", "14=0000")).is_err());
        assert_eq!(judge(&good), Ok(3 * ROUNDS));
        assert!(judge(&format!("{good}panel: 8 colors\n")).is_err());
        assert!(judge(&format!("{good}panel: every color\n")).is_err());
        assert!(judge(&format!("{good}still: BAD the memory\n")).is_err());
        assert!(judge(&good.replace("0xff", "0x7f")).is_err());
        assert!(judge(&good.replacen("soak: round 1 ", "", 1)).is_err());
    }
}
