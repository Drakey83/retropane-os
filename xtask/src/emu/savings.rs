//! `cargo xtask emu-savings` (R659, ADR-0031's amendment "The savings in a
//! kit"): five starts of the everyday OS on one card. The first is cut off
//! right after the savings come on; the second must come up without them and
//! say so; the third has them again and is left until it counts as good; the
//! fourth is cut off in its turn, and the fifth finds the file
//! that turns them all off, sent to the card through the loader (`put`).
//!
//! Iterate: the textbook check plays the kept bytes to the logic (the PC's
//! tests do that already); this one pulls the plug on a whole start, so the
//! order of the card's write and the first saving is what is tried.

use super::apps::Hands;
use super::game::ram_log;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_today::savings::OFF_PATH;

/// What each start must say, and must not have said by then.
const STARTS: [(&str, &str); 5] = [
    ("savings: on (0x", "savings: off"),
    (
        "savings: off for this start: the last one ended within its first minutes with them on, kept true",
        "savings: on (",
    ),
    ("savings: the start is good, kept true", "savings: off"),
    ("savings: on (0x", "savings: off"),
    (
        "savings: off, RetroPane/no-savings.txt is on the card",
        "savings: on (",
    ),
];

/// The check; `build`: its image only.
pub fn savings(root: &Path, only: Option<&str>) -> Result<(), String> {
    let release = crate::arm_release(root);
    let loader = raw_image(root, "rp-loader")?;
    // (a start is good after 10 s here, not two minutes)
    let image = variant_image_envs(root, "rp-today", &[("RP_SAVINGS_TEST", "1")])?;
    if only == Some("build") {
        return Ok(());
    }
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let sd = scratch(root, "savings-card.img")?;
    let (disk, _) = super::apps::card(&release, 64 << 20)?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    for (n, (want, never)) in STARTS.into_iter().enumerate() {
        // The last one's file comes the way the owner has, a `put` through the
        // loader, and then the same kit again.
        let mut input = if n + 1 == STARTS.len() {
            rp_loadproto::file_frame(OFF_PATH, b"off")
        } else {
            Vec::new()
        };
        input.extend(rp_loadproto::frame(&payload));
        let seen = std::cell::RefCell::new(String::new());
        let watch = || -> Result<(), String> {
            for _ in 0..600 {
                hands.hold(500)?;
                let log = ram_log(root, hands.wsl)?;
                let done = log.contains(want) || log.contains(never) || crashed(&log);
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
                sd_image: Some(&sd),
                steps: &[],
                extra: &["-icount", "shift=0"],
                input: Some((&input, rp_today::MARKER)),
                during: Some(&watch),
                then: None,
                timeout: Duration::from_secs(900),
            },
        );
        let log = seen.into_inner();
        let kept = scratch(root, &format!("savings-{}.txt", n + 1))?;
        std::fs::write(&kept, &log).map_err(|e| format!("{}: {e}", kept.display()))?;
        ran?;
        if !log.contains(want) || log.contains(never) || crashed(&log) {
            return Err(format!(
                "savings: start {}: no {want:?}, or {never:?} ({})",
                n + 1,
                kept.display()
            ));
        }
        eprintln!("    savings: start {}: {want}", n + 1);
    }
    eprintln!("    savings OK: five starts, two cut off");
    Ok(())
}
