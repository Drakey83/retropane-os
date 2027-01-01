//! `cargo xtask emu-colors8` (R136): the search for the panel's 8-color mode
//! (`rp_today::colors8`, `RP_EIGHT_COLORS`) run through, on the board as
//! Windows Mobile leaves it. The emulator has no timing chip: what is shown is
//! that every word goes out in its turn, with the panel off and on at the end,
//! and that the OS is whole.

use super::apps::Hands;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_today::colors8::{TURNS, WORDS, dot, number, word as word_of};

/// Turn `k`'s word, as the log says it.
fn word(k: usize) -> String {
    let (r, v) = WORDS[word_of(k)];
    format!("word {r}:{v:02x} sent")
}

/// What the run's log must say.
fn judge(log: &str) -> Result<String, String> {
    if let Some(l) = log.lines().find(|l| {
        l.contains("BAD") && (l.contains("colors: ") || l.contains("panel: ")) || crashed(l)
    }) {
        return Err(l.trim().into());
    }
    let mut want = Vec::new();
    for k in 0..TURNS {
        want.push(format!("step {} of {TURNS}", k + 1));
        want.push(word(k));
    }
    want.push("panel off".into());
    want.push("over".into());
    want.push("panel on".into());
    let said: Vec<&str> = log
        .lines()
        .filter_map(|l| l.split("colors: ").nth(1).map(str::trim))
        .collect();
    if let Some(k) = (0..want.len().max(said.len()))
        .find(|&k| said.get(k).copied() != want.get(k).map(String::as_str))
    {
        return Err(format!(
            "line {k}: {:?}, not {:?}",
            said.get(k),
            want.get(k)
        ));
    }
    Ok(format!("{TURNS} words, each in its turn"))
}

/// The step the log says is on.
fn step(log: &str) -> Option<usize> {
    let (_, l) = log.rsplit_once("colors: step ")?;
    l.split(' ').next()?.parse().ok()
}

/// Whether the screen shows picture `n`, to the dot.
fn shows(rgb: &[u8], n: usize) -> bool {
    rgb.len() == rp_today::W * rp_today::H * 3
        && rgb.as_chunks::<3>().0.iter().enumerate().all(|(i, c)| {
            let is = u16::from(c[0] >> 3) << 11 | u16::from(c[1] >> 2) << 5 | u16::from(c[2] >> 3);
            is == dot(n, i % rp_today::W, i / rp_today::W)
        })
}

/// The check; `build`: its image only.
pub fn colors8(root: &Path, only: Option<&str>) -> Result<(), String> {
    let image = variant_image_envs(root, "rp-today", &[("RP_EIGHT_COLORS", "1")])?;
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
    let shown = std::cell::RefCell::new(std::collections::BTreeSet::new());
    let watch = || -> Result<(), String> {
        for _ in 0..1_800 {
            hands.hold(500)?;
            *seen.borrow_mut() = super::game::ram_log(root, hands.wsl)?;
            let log = seen.borrow();
            if log.contains("colors: panel on") {
                break;
            }
            // (a step may end between the log and the screen: tried each time)
            if let Some(n) = step(&log).filter(|n| !shown.borrow().contains(n))
                && !log.contains("colors: over")
                && shows(&hands.dump_now("colors8")?, number(n - 1))
            {
                shown.borrow_mut().insert(n);
            }
        }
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
            timeout: Duration::from_secs(1_300),
        },
    );
    let log = seen.into_inner();
    let kept = scratch(root, "colors8.txt")?;
    std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
    ran?;
    let said = judge(&log).map_err(|e| format!("colors8: {e} ({})", kept.display()))?;
    let shown = shown.into_inner().len();
    if shown != TURNS {
        return Err(format!(
            "colors8: the picture right in {shown} steps of {TURNS}"
        ));
    }
    eprintln!("    colors8 OK: {said}, the panel off and on at the end, the picture right in all");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_lost_or_out_of_its_order_is_no_pass() {
        let mut log = String::new();
        for k in 0..TURNS {
            log += &format!("colors: step {} of {TURNS}\ncolors: {}\n", k + 1, word(k));
        }
        log += "colors: panel off\n";
        assert!(judge(&log).is_err(), "no end");
        assert_eq!(step(&log), Some(TURNS));
        assert_eq!(step("nothing"), None);
        log += "colors: over\ncolors: panel on\n";
        assert!(judge(&log).is_ok());
        assert!(judge(&log.replacen("word 0:0d sent", "word 0:0d BAD not sent", 1)).is_err());
        assert!(judge(&log.replacen("colors: word 0:0f sent\n", "", 1)).is_err());
        assert!(judge(&log.replace("panel off", "")).is_err());
        assert!(judge(&log.replace("word 0:0d", "word 3:0d")).is_err());
    }
}
