//! `cargo xtask emu-game`: Game Mode from the shell (os-build.md O4b) on
//! the image in the emulator.
//!
//! The card holds what the X51v's does for the Classic desktop (its
//! program and its icons, the six app programs), Half-Life's file as the
//! G7a probe game (`rp-game-probe`, until O4c's runner), and the system's
//! settings with Classic as home. The run taps the Half-Life icon; the
//! image reads the game's file, freezes its own RAM, runs the probe as the
//! one user process (every grant and call a game has, each checked by the
//! probe, which reports), takes everything back and thaws. Checked:
//!
//! - the run log names the game read, Game Mode in and out, the probe's
//!   own line (its `SYS_LOG`), its report with no failed check, and the
//!   kernel stacks' margin;
//! - the screen after the game is the screen before it, pixel for pixel
//!   (but the top bar's clock): the shell came back whole.
//!
//! The run log is read out of the guest's RAM as the run goes (every line
//! at once): the run isn't taken back to the loader (Classic has no
//! developer entries; the O7 happy path's check goes back through Modern).

use super::apps::{Hands, card_parts};
#[allow(clippy::wildcard_imports)]
use super::*;
use std::fmt::Write as _;

/// The previews' clock (noon, Monday 1 January 2024), as `emu-apps`.
const NOON: i64 = 19_723 * 24 * 60 + 12 * 60;
/// The card: room for the loader's card log (32 files of 256 KiB, which
/// the 8 MiB card of the other checks can't hold) beside the files.
const CARD_BYTES: usize = 64 * 1024 * 1024;
/// The run's name for the card log.
const NAME: &str = "game";
/// The probe's place on Classic's default desktop (Half-Life, the eighth
/// icon: four columns of 120 x 94 under the 36-pixel bar and the 222-pixel
/// widget, `shell/core/src/desktop_tests.rs`).
const HALF_LIFE: (u16, u16) = (3 * 120 + 60, 36 + 222 + 94 + 47);
/// Games run, one after the other (os-build.md O4c-6c: the second uses
/// the swap file the shell kept and the card as the kernel started it
/// again).
const GAMES: usize = 2;
/// The top bar's rows (its clock moves; nothing else may).
const BAR: usize = 36;
/// The kernel stacks' least margin (words never written of 1024), as the
/// test kernel's G7a check wants.
const STACK_MARGIN: usize = 128;

/// The card: Classic's files, the programs, the probe as Half-Life, the
/// clock, the organiser's store, the system's settings with Classic home.
fn card(root: &Path, release: &Path) -> Result<Disk, String> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let pack = today_output(release, "rp-icons0.pak").unwrap_or_default();
    if !pack.is_empty() {
        files.extend(card_parts("RPIC0", &pack));
    }
    files.extend(card_parts("RPTIM", &rp_today::clock::card_time(NOON, 0)));
    for (bytes, stem, _) in crate::usb::card_files(root)? {
        if stem.starts_with("AP") || stem.starts_with("DK") {
            files.extend(card_parts(&stem, &bytes));
        }
    }
    let probe = release.join("rp-game-probe.pe");
    let bytes = std::fs::read(&probe).map_err(|e| format!("{}: {e}", probe.display()))?;
    let stem = rp_today::program::GAMES[0].stem;
    files.extend(card_parts(&String::from_utf8_lossy(&stem), &bytes));
    let entries: Vec<rp_fat::format::Entry> = files
        .iter()
        .map(|(name, data)| rp_fat::format::Entry { name, data })
        .collect();
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (CARD_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &entries,
        blocked_clusters: &[],
        ballast: 0,
    });
    let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
    let mut disk = Disk(img);
    let mut scratch = vec![0u8; 32 * 1024];
    // The game's own icon files when the owner's are on this PC
    // (`RETROPANE_HL_FILES`; read only, never into the repository), in
    // their folder: the desktop shows them in place of the generic icon.
    {
        let mut vol = rp_fat::AnyVolume::mount(&mut disk, start)
            .map_err(|e| format!("game: the card: {}", e.name()))?;
        for (name, path) in own_icon_files() {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            vol.put(name, &bytes, &mut scratch)
                .map_err(|e| format!("game: {name} onto the card: {}", e.name()))?;
        }
    }
    rp_today::organiser::find(&mut disk, start, &mut scratch)
        .map_err(|e| format!("game: the card's organiser files: {e}"))?;
    let (mut kept, _) = rp_today::syscard::open(&mut disk, start, &mut scratch, 0)
        .map_err(|e| format!("game: the card's settings file: {e}"))?;
    let sys = rp_app::system::System {
        desktop: rp_app::system::Desktop::Classic,
        ..rp_app::system::System::DEFAULT
    };
    rp_today::syscard::save(&mut disk, &mut kept, &sys, &rp_today::syscard::Desk::NONE)
        .map_err(|e| format!("game: the card's settings: {e}"))?;
    Ok(disk)
}

/// The folder holding the owner's `valve`, if set.
fn own_files() -> Option<std::path::PathBuf> {
    std::env::var_os(super::XASH_GAME_ENV)
        .filter(|g| !g.is_empty())
        .map(std::path::PathBuf::from)
}

/// Half-Life's own icon files under [`own_files`] that exist
/// (`rp_today::program::GAMES[0].icon`, `Ports/` being that folder).
/// Their card names beside them.
fn own_icon_files() -> Vec<(&'static str, std::path::PathBuf)> {
    let Some(dir) = own_files() else {
        return Vec::new();
    };
    rp_today::program::GAMES[0]
        .icon
        .iter()
        .filter_map(|&p| Some((p, dir.join(p.strip_prefix("Ports/")?))))
        .filter(|(_, p)| p.is_file())
        .collect()
}

/// The run log as the image has written it so far, read out of the
/// guest's RAM (`rp_hal_x51v::devices::LOG_BASE`: a 16-byte header, its
/// second word the bytes used): every line at once, where the card log
/// holds a line back until its sector fills.
fn ram_log(root: &Path, wsl: bool) -> Result<String, String> {
    // `rp_hal_x51v::devices::LOG_BASE` and `LOG_SIZE` (target-only there).
    const LOG_BASE: usize = 0xA850_0000;
    const LOG_SIZE: usize = 64 * 1024;
    let dump = scratch(root, "game-log.bin")?;
    let _ = std::fs::remove_file(&dump);
    // QEMU's monitor reads a quoted path's backslashes as escapes.
    let guest = if wsl {
        to_wsl_path(&dump)
    } else {
        dump.display().to_string().replace('\\', "/")
    };
    crate::screen::Monitor::connect(monitor_port())?.query(&format!(
        "pmemsave 0x{LOG_BASE:08X} 0x{LOG_SIZE:X} \"{guest}\""
    ))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let bytes = loop {
        match std::fs::read(&dump) {
            Ok(b) if b.len() >= LOG_SIZE => break b,
            _ if Instant::now() > deadline => {
                return Err(format!("game: no RAM dump at {}", dump.display()));
            }
            _ => poll_pause(Duration::from_millis(100)),
        }
    };
    let used = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let text = &bytes[16..(16 + used).min(LOG_SIZE)];
    Ok(String::from_utf8_lossy(text).replace("\r\n", "\n"))
}

/// Pixels that differ below the top bar.
fn below_bar_differ(got: &[u8], want: &[u8]) -> usize {
    got.chunks(3)
        .zip(want.chunks(3))
        .enumerate()
        .filter(|(i, (a, b))| a != b && i / rp_today::W >= BAR)
        .count()
}

pub fn game(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let disk = card(root, &release)?;
    let sd = scratch(root, "game-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let run = || -> Result<(), String> {
        // Up: the screen still for three looks a second apart (Classic's
        // desktop has no model here; its own checks are the host's).
        let mut before = hands.dump("game-up")?;
        let mut still = 0;
        for _ in 0..120 {
            hands.hold(1000)?;
            let now = hands.dump("game-up")?;
            still = if below_bar_differ(&now, &before) == 0 && now.iter().any(|&b| b != 0) {
                still + 1
            } else {
                0
            };
            before = now;
            if still >= 3 {
                break;
            }
        }
        if still < 3 {
            return Err("game: the desktop never came to rest".into());
        }
        let mut qmp = crate::screen::Qmp::connect(monitor_port() + 1)?;
        let (x, y) = HALF_LIFE;
        // Twice: the second run reads its game and writes the swap through
        // the card as the kernel started it again after the first game, and
        // the tier goes out under a new key.
        for round in 1..=GAMES {
            // The key pressed, seen once (its label on the key's glass, no
            // pill: the owner 2026-12-04), well before a hold's menu.
            hands.play(&mut qmp, &[rp_shell::Input::PenDown { x, y }])?;
            if round == 1 {
                // The guest stopped while the screen is read (a read
                // outlasts a hold, which would open the icon's menu).
                qmp.execute(&serde_json::json!({ "execute": "stop" }))?;
                let shot = hands.dump("game-pressed");
                qmp.execute(&serde_json::json!({ "execute": "cont" }))?;
                shot?;
            }
            hands.play(&mut qmp, &[rp_shell::Input::PenUp { x, y }])?;
            // The game's run: the run log says when Game Mode is out.
            let mut out = false;
            for _ in 0..180 {
                hands.hold(1000)?;
                let log = ram_log(root, hands.wsl)?;
                out = log.matches("game: Game Mode out").count() >= round;
                *seen.borrow_mut() = log;
                if out {
                    break;
                }
            }
            if !out {
                // Where the CPU is: a few samples of its PC and mode, for
                // `cargo xtask symbols rp-today <pc>`.
                let _ = hands.dump("game-stuck");
                let mut pcs = String::new();
                for _ in 0..6 {
                    let regs =
                        crate::screen::Monitor::connect(monitor_port())?.query("info registers")?;
                    let pick = |name: &str| {
                        regs.split_whitespace()
                            .find_map(|w| w.strip_prefix(name))
                            .unwrap_or("?")
                            .to_string()
                    };
                    let psr = regs
                        .split("PSR=")
                        .nth(1)
                        .and_then(|r| r.split_whitespace().next())
                        .unwrap_or("?");
                    let _ = write!(pcs, " pc {} psr {psr} lr {};", pick("R15="), pick("R14="));
                    hands.hold(200)?;
                }
                return Err(format!(
                    "game: Game Mode never came out (no `game: Game Mode out` in the run log); the CPU:{pcs}"
                ));
            }
            // The shell redrawn after it: the same screen.
            hands.hold(3000)?;
            let after = hands.dump("game-after")?;
            let n = below_bar_differ(&after, &before);
            if n != 0 {
                return Err(format!(
                    "game: the screen after game {round} differs from the one before in {n} pixels below the bar (target/emulator/apps-game-up.ppm, apps-game-after.ppm)"
                ));
            }
        }
        *seen.borrow_mut() = ram_log(root, hands.wsl)?;
        Ok(())
    };
    let mut input = rp_loadproto::control_frame(&format!("name {NAME}"));
    input.extend(rp_loadproto::frame(&payload));
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-icount", "shift=0"],
            input: Some((&input, rp_today::MARKER)),
            during: Some(&run),
            then: None,
            timeout: Duration::from_secs(1200),
        },
    )
    .map_err(|e| {
        format!(
            "{e}
game: the run log so far:
{}",
            seen.borrow()
        )
    })?;
    let log = seen.borrow().clone();
    if crashed(&log) {
        return Err(format!("game: the image crashed:{log}"));
    }
    let want = |s: &str| -> Result<&str, String> {
        log.lines()
            .find(|l| l.contains(s))
            .ok_or_else(|| format!("game: no `{s}` in the run log:{log}"))
    };
    let read = want("game: Half-Life read in")?;
    let kernel = want("kernel: map live")?;
    let ended = want("game: Half-Life ended: report ")?;
    let costs = want("game: Game Mode out")?;
    // The probe's own line through `SYS_LOG` (ports/game-probe LOG_LINE).
    let logged = want("probe: the run log takes a game's line")?;
    // Game Mode's full tier (O4c-6c): the swap file made at the first game
    // (a fresh card) and kept by the shell for the second, the store out and
    // back both times, the card started again after each and the second
    // game read through it.
    let made = want("game: Game Mode's swap file made at block")?;
    let swap_opens = log
        .lines()
        .filter(|l| l.contains("game: Game Mode's swap file"))
        .count();
    let reads = log
        .lines()
        .filter(|l| l.contains("game: Half-Life read in"))
        .count();
    let tiers: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("game: full tier"))
        .collect();
    let restarts = log
        .lines()
        .filter(|l| l.contains("game: the card started again after the game"))
        .count();
    for l in [kernel, read, logged, ended, costs, made] {
        eprintln!("    {}", l.trim());
    }
    for l in &tiers {
        eprintln!("    {}", l.trim());
    }
    let store_frames = |l: &str| {
        l.split("full tier: ")
            .nth(1)
            .and_then(|r| r.split(' ').next()?.parse::<u32>().ok())
    };
    if tiers.len() != GAMES || tiers.iter().any(|l| store_frames(l).is_none_or(|n| n == 0)) {
        return Err(format!(
            "game: the full tier didn't go out and back for each of the {GAMES} games:{log}"
        ));
    }
    if restarts != GAMES {
        return Err(format!(
            "game: the card wasn't started again after each game ({restarts} of {GAMES})"
        ));
    }
    if swap_opens != 1 {
        return Err(format!(
            "game: the swap file was looked for {swap_opens} times (once, then kept)"
        ));
    }
    // Half-Life's own icon on the desktop when its files were given, the
    // generic one said when not (the owner 2026-12-04).
    let icon = log
        .lines()
        .find(|l| l.contains("card: Half-Life's icon at"));
    let want_icon = own_icon_files()
        .first()
        .map_or("no file of its own", |f| f.0);
    if !icon.is_some_and(|l| l.contains(want_icon)) {
        return Err(format!(
            "game: Half-Life's icon line {icon:?} doesn't name {want_icon:?}"
        ));
    }
    if reads != GAMES {
        return Err(format!(
            "game: {reads} of the {GAMES} games were read from the card"
        ));
    }
    let report_lines = log
        .lines()
        .filter(|l| l.contains("game: Half-Life ended: report 0x0 "))
        .count();
    if report_lines != GAMES {
        return Err(format!(
            "game: {report_lines} of the {GAMES} runs reported every check passed"
        ));
    }
    let report: Vec<u32> = ended
        .split("report ")
        .nth(1)
        .unwrap_or("")
        .split(' ')
        .filter_map(|w| u32::from_str_radix(w.trim().trim_start_matches("0x"), 16).ok())
        .collect();
    match report.first() {
        Some(0) => {}
        Some(f) => {
            return Err(format!(
                "game: the probe's checks failed: bits {f:#x} (ports/game-probe FAIL_*)"
            ));
        }
        None => return Err(format!("game: the report unreadable: {ended}")),
    }
    let margin = costs
        .rsplit("kernel stack margin ")
        .next()
        .and_then(|r| r.split(' ').next()?.parse::<usize>().ok())
        .ok_or_else(|| format!("game: no stack margin in: {costs}"))?;
    if margin < STACK_MARGIN {
        return Err(format!(
            "game: a game thread's kernel stack had {margin} words never written (at least {STACK_MARGIN})"
        ));
    }
    eprintln!(
        "    game OK: Half-Life's icon ran the probe in Game Mode twice (every check passed), the shell's store out to the card and back encrypted each time, the shell came back pixel for pixel"
    );
    Ok(())
}
