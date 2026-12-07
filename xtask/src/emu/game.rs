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
pub(super) const HALF_LIFE: (u16, u16) = (3 * 120 + 60, 36 + 222 + 94 + 47);
/// Games run, one after the other (os-build.md O4c-6c: the second uses
/// the swap file the shell kept and the card as the kernel started it
/// again).
const GAMES: usize = 2;
/// The top bar's rows (its clock moves; nothing else may).
const BAR: usize = 36;
/// The kernel stacks' least margin (words never written of 1024), as the
/// test kernel's G7a check wants.
const STACK_MARGIN: usize = 128;

/// The game Half-Life's icon starts in a run.
enum Which {
    /// `rp-game-probe`: every grant and call a game has, each checked.
    Probe,
    /// The runner's user build (`cargo xtask xash-os`, os-build.md O4c-8)
    /// with its folder (`folder`: path on the card, bytes) and the owner's
    /// `valve` (`valve`: path on the card, file on this PC; read only).
    Runner {
        folder: Vec<(String, Vec<u8>)>,
        valve: Vec<(String, std::path::PathBuf)>,
        /// R570's check (`--rec`): the screen recorder on before the game,
        /// the game left by Power held 3 s, the recording stopped after.
        rec: bool,
    },
}

impl Which {
    /// The game's file on the card and the card's size: the runner's card
    /// holds the game, the folder, the shell's files and the loader's card
    /// log, a cluster's slack a file (a power of two, as the emulator's
    /// cards are).
    fn file_and_card(&self, root: &Path, release: &Path) -> Result<(Vec<u8>, usize), String> {
        let (pe, bytes) = match self {
            Self::Probe => (release.join("rp-game-probe.pe"), CARD_BYTES),
            Self::Runner { folder, valve, .. } => {
                let game: u64 = valve
                    .iter()
                    .map(|f| std::fs::metadata(&f.1).map_or(0, |m| m.len()))
                    .sum::<u64>()
                    + folder.iter().map(|f| f.1.len() as u64).sum::<u64>();
                let n = (valve.len() + folder.len()) as u64;
                let pe = root
                    .join("target")
                    .join(crate::xash::OS_MODULES)
                    .join(crate::xash::OS_RUNNER_PE);
                let size = (game + n * 4096 + CARD_BYTES as u64).next_power_of_two();
                (pe, usize::try_from(size).map_err(|e| e.to_string())?)
            }
        };
        let file = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        Ok((file, bytes))
    }
}

/// The card: Classic's files, the programs, the game as Half-Life (and
/// the runner's folder and the owner's `valve`), the clock, the
/// organiser's store, the system's settings with Classic home.
fn card(root: &Path, release: &Path, which: &Which) -> Result<Disk, String> {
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
    let (bytes, card_bytes) = which.file_and_card(root, release)?;
    let stem = rp_today::program::GAMES[0].stem;
    files.extend(card_parts(&String::from_utf8_lossy(&stem), &bytes));
    let entries: Vec<rp_fat::format::Entry> = files
        .iter()
        .map(|(name, data)| rp_fat::format::Entry { name, data })
        .collect();
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (card_bytes / 512) as u32,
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
        let own: Vec<(String, std::path::PathBuf)> = match which {
            Which::Probe => own_icon_files()
                .into_iter()
                .map(|(n, p)| (n.to_string(), p))
                .collect(),
            Which::Runner { valve, .. } => valve.clone(),
        };
        if let Which::Runner { folder, .. } = which {
            for (name, bytes) in folder {
                vol.put(name, bytes, &mut scratch)
                    .map_err(|e| format!("game: {name} onto the card: {}", e.name()))?;
            }
        }
        for (name, path) in &own {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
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
    super::hl_folder()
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
/// `len` bytes of the guest's RAM at `at` (QEMU's `pmemsave`), through
/// the scratch file `name`.
fn guest_ram(root: &Path, wsl: bool, at: usize, len: usize, name: &str) -> Result<Vec<u8>, String> {
    let dump = scratch(root, name)?;
    let _ = std::fs::remove_file(&dump);
    // QEMU's monitor reads a quoted path's backslashes as escapes.
    let guest = if wsl {
        to_wsl_path(&dump)
    } else {
        dump.display().to_string().replace('\\', "/")
    };
    crate::screen::Monitor::connect(monitor_port())?
        .query(&format!("pmemsave 0x{at:08X} 0x{len:X} \"{guest}\""))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match std::fs::read(&dump) {
            Ok(b) if b.len() >= len => return Ok(b),
            _ if Instant::now() > deadline => {
                return Err(format!("game: no RAM dump at {}", dump.display()));
            }
            _ => poll_pause(Duration::from_millis(100)),
        }
    }
}

pub(super) fn ram_log(root: &Path, wsl: bool) -> Result<String, String> {
    // `rp_hal_x51v::devices::LOG_BASE` and `LOG_SIZE` (target-only there).
    const LOG_BASE: usize = 0xA850_0000;
    const LOG_SIZE: usize = 64 * 1024;
    // `rp_hal_x51v::cardsink`'s stream past the run log (R563): its
    // length and dropped count at `EXTRA`, the ring at `CARDLOG_MORE`.
    const EXTRA: usize = 0xA851_1400;
    const MORE: usize = 0xA852_0000;
    const MORE_SIZE: usize = 128 * 1024;
    let bytes = guest_ram(root, wsl, LOG_BASE, LOG_SIZE, "game-log.bin")?;
    let used = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let text = &bytes[16..(16 + used).min(LOG_SIZE)];
    let mut log = String::from_utf8_lossy(text).replace("\r\n", "\n");
    // The header's overflow flag (bit 0): past the 64 KiB the image's lines
    // go to the stream past it for the card (2026-12-05: emu-happy's "the
    // map playing never came" was a full log). The ring keeps the newest
    // 128 KiB of it; what fitted in neither is said as the loader says it
    // on the device.
    let flags = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if flags & 1 != 0 {
        let extra = guest_ram(root, wsl, EXTRA, 8, "game-log-extra.bin")?;
        let more = u32::from_le_bytes([extra[0], extra[1], extra[2], extra[3]]) as usize;
        let dropped = u32::from_le_bytes([extra[4], extra[5], extra[6], extra[7]]);
        let ring = guest_ram(root, wsl, MORE, MORE_SIZE, "game-log-more.bin")?;
        let from = more.saturating_sub(MORE_SIZE);
        if from > 0 {
            log.push_str(&format!(
                "\n[{from} bytes past the run log no longer held]\n"
            ));
        }
        let tail: Vec<u8> = (from..more).map(|k| ring[k & (MORE_SIZE - 1)]).collect();
        log.push_str(&String::from_utf8_lossy(&tail).replace("\r\n", "\n"));
        if dropped > 0 {
            log.push_str("\n[run log full: later output dropped]\n");
        }
    }
    Ok(log)
}

/// Polls the run log (from the guest's RAM) until `done` says so, for up
/// to `secs`; the log.
fn until_log(
    hands: &Hands,
    secs: u32,
    what: &str,
    done: &dyn Fn(&str) -> bool,
) -> Result<String, String> {
    for _ in 0..secs {
        let log = ram_log(hands.root, hands.wsl)?;
        if done(&log) {
            return Ok(log);
        }
        hands.hold(1000)?;
    }
    let log = ram_log(hands.root, hands.wsl)?;
    Err(format!("game: {what} never came ({secs} s):\n{log}"))
}

/// Pixels that differ below the top bar.
pub(super) fn below_bar_differ(got: &[u8], want: &[u8]) -> usize {
    got.chunks(3)
        .zip(want.chunks(3))
        .enumerate()
        .filter(|(i, (a, b))| a != b && i / rp_today::W >= BAR)
        .count()
}

pub fn game(root: &Path) -> Result<(), String> {
    check(root, &Which::Probe, GAMES, 180, 1200)?;
    eprintln!(
        "    game OK: Half-Life's icon ran the probe in Game Mode twice (every check passed), the shell's store out to the card and back encrypted each time, the shell came back pixel for pixel"
    );
    Ok(())
}

/// `cargo xtask emu-game --xash` (os-build.md O4c-8): Half-Life's icon
/// starts the real game, the runner's user build with its modules linked
/// for Game Mode's pool (`cargo xtask xash-os`), on a card with the
/// owner's `valve` (`RETROPANE_HL_FILES`, read only). The game plays its
/// first map for [`XASH_PLAY`] seconds and ends itself (`-rpend`); then
/// everything `emu-game` checks of the shell's way back, and of the run:
/// the runner's banner and clean end, frame rates while it played, and no
/// error, memory refusal or full run log.
pub fn game_xash(root: &Path, modules: &[(String, Vec<u8>)], rec: bool) -> Result<(), String> {
    let game = own_files().ok_or_else(|| {
        format!(
            "emu-game --xash: set {} to the folder that holds the game's `valve`, or copy it to {}",
            super::XASH_GAME_ENV,
            super::XASH_GAME_COPY
        )
    })?;
    let mut folder = crate::xashkit::os_card(
        root,
        modules,
        &game,
        &if rec {
            // No end of its own: Power held ends it, as the owner does.
            format!("+map {} -rplimit {XASH_LIMIT}", crate::xashkit::MAP)
        } else {
            format!(
                "+map {} -rpend {XASH_PLAY} -rplimit {XASH_LIMIT}",
                crate::xashkit::MAP
            )
        },
    )?;
    folder.sort();
    let mut valve = Vec::new();
    files_under(&game.join("valve"), "Ports/valve/", &mut valve);
    if valve.is_empty() {
        return Err(format!(
            "{}: no `valve` folder with files in it",
            game.display()
        ));
    }
    let log = check(
        root,
        &Which::Runner { folder, valve, rec },
        1,
        XASH_LIMIT + 300,
        u64::from(XASH_LIMIT) + 900,
    )?;
    for bad in [
        "[run log full",
        "out of memory",
        "Xash Error",
        "runner: the program returned 1",
    ] {
        if log.contains(bad) {
            return Err(format!("emu-game --xash: `{bad}` in the run log:{log}"));
        }
    }
    for want in [XASH_BANNER, "runner: the program returned 0"] {
        if !log.contains(want) {
            return Err(format!("emu-game --xash: no `{want}` in the run log:{log}"));
        }
    }
    let rates: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("rp-note: frame rate:|"))
        .collect();
    if rates.is_empty() {
        return Err(format!(
            "emu-game --xash: no frame rate while it played:{log}"
        ));
    }
    for l in log.lines().filter(|l| l.contains("heap:")).take(3) {
        eprintln!("    {}", l.trim());
    }
    eprintln!(
        "    {} ({} frame-rate lines)",
        rates[rates.len() - 1].trim(),
        rates.len()
    );
    eprintln!(
        "    game --xash OK: Half-Life's icon ran the game under Game Mode (its first map played, a clean end), the shell's store out to the card and back, the 2700G given back, the shell came back pixel for pixel"
    );
    Ok(())
}

/// The emulator check's play, in seconds on the run's clock, and its limit.
const XASH_PLAY: u32 = 15;
const XASH_LIMIT: u32 = 900;

/// The run: the desktop up, `rounds` taps on Half-Life (each waited for up
/// to `round_secs`), the screen after each against the one before, then
/// the checks every game shares. The run log.
fn check(
    root: &Path,
    which: &Which,
    rounds: usize,
    round_secs: u32,
    timeout: u64,
) -> Result<String, String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let disk = card(root, &release, which)?;
    let sd = scratch(root, "game-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let rec = matches!(which, Which::Runner { rec: true, .. });
    // `--rec`: the screens taken while recording, for the replay.
    let shots: std::cell::RefCell<Vec<(String, Vec<u8>)>> = std::cell::RefCell::new(Vec::new());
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
        let tap = |r: rp_draw::Rect| {
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            [
                rp_shell::Input::PenDown { x, y },
                rp_shell::Input::PenUp { x, y },
            ]
        };
        if rec {
            // The shade, RECORD SCREEN (as emu-rec), then the desktop as
            // recorded.
            hands.play(&mut qmp, &tap(rp_shell::shade::BAR))?;
            hands.hold(1000)?;
            hands.play(&mut qmp, &tap(rp_shell::recorder::KEY))?;
            *seen.borrow_mut() = until_log(&hands, 60, "the recorder's start", &|l| {
                l.contains("recorder: started at")
            })?;
            hands.hold(2500)?;
            before = hands.dump("game-rec-desktop")?;
            shots.borrow_mut().push(("desktop".into(), before.clone()));
        }
        let (x, y) = HALF_LIFE;
        // Twice: the second run reads its game and writes the swap through
        // the card as the kernel started it again after the first game, and
        // the tier goes out under a new key.
        for round in 1..=rounds {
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
            if rec {
                // The map playing with its demo recording (R570: the
                // port's `record` at the client's first live frame), a
                // while of play, then Power held 3 s as the owner leaves.
                *seen.borrow_mut() = until_log(&hands, XASH_LIMIT, "the map playing", &|l| {
                    l.contains("rp-step: 4/5")
                })?;
                hands.hold(15_000)?;
                hands.dump("game-rec-playing")?;
                let power = |on: bool| {
                    crate::screen::Monitor::connect(monitor_port())?
                        .query(&format!("qom-set /machine/peripheral/power pressed {on}"))
                        .map(drop)
                };
                power(true)?;
                hands.hold(3500)?;
                power(false)?;
            }
            // The game's run: the run log says when Game Mode is out.
            let mut out = false;
            for _ in 0..round_secs {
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
            if rec {
                shots.borrow_mut().push(("after-game".into(), after));
            }
        }
        if rec {
            // STOP from the shade, the banner, OK (as emu-rec).
            hands.play(&mut qmp, &tap(rp_shell::shade::BAR))?;
            hands.hold(1000)?;
            hands.play(&mut qmp, &tap(rp_shell::recorder::KEY))?;
            hands.hold(3000)?;
            hands.play(&mut qmp, &tap(rp_shell::recorder::banner_key(1)))?;
            *seen.borrow_mut() = until_log(&hands, 120, "the recording's end", &|l| {
                l.contains("recorder: saved at")
            })?;
            hands.hold(5000)?;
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
            timeout: Duration::from_secs(timeout),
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
    // `--rec` leaves by Power held (R570): the game asked, and closing
    // itself.
    let end_line = if rec {
        "game: Half-Life ended by Power held 3 s: it closed itself when asked, report "
    } else {
        "game: Half-Life ended: report "
    };
    let ended = want(end_line)?;
    let costs = want("game: Game Mode out")?;
    // The game's own lines through `SYS_LOG` (ports/game-probe LOG_LINE;
    // the runner's banner).
    let logged = want(match which {
        Which::Probe => "probe: the run log takes a game's line",
        Which::Runner { .. } => XASH_BANNER,
    })?;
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
    if tiers.len() != rounds || tiers.iter().any(|l| store_frames(l).is_none_or(|n| n == 0)) {
        return Err(format!(
            "game: the full tier didn't go out and back for each of the {rounds} games:{log}"
        ));
    }
    if restarts != rounds {
        return Err(format!(
            "game: the card wasn't started again after each game ({restarts} of {rounds})"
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
    if reads != rounds {
        return Err(format!(
            "game: {reads} of the {rounds} games were read from the card"
        ));
    }
    let report_lines = log
        .lines()
        .filter(|l| l.contains(&format!("{end_line}0x0 ")))
        .count();
    if report_lines != rounds {
        return Err(format!(
            "game: {report_lines} of the {rounds} runs reported every check passed"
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
        Some(code) if matches!(which, Which::Runner { .. }) => {
            return Err(format!("game: the runner ended with {code:#x}:{log}"));
        }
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
    if rec {
        rec_checks(root, &sd, &log, &shots.borrow())?;
    }
    Ok(log)
}

/// R570's check after `--rec`'s run: the game was asked and stopped its
/// demo; the demo on the card is finished (named, its header's directory
/// written); the screen recording replays the desktop before the game and
/// after it (the os-0011 recording broke at the game's hand-over).
fn rec_checks(
    root: &Path,
    sd: &Path,
    log: &str,
    shots: &[(String, Vec<u8>)],
) -> Result<(), String> {
    for want in [
        "Game Mode: Power held 3 s: the game asked to end",
        "in_rp: the OS asks the game to end (Power held): the demo stopped",
        "recorder: through the game at",
        "recorder: on after the game at",
    ] {
        if !log.contains(want) {
            return Err(format!("game --rec: no `{want}` in the run log:{log}"));
        }
    }
    for l in log.lines().filter(|l| {
        l.contains("recorder:") || l.contains("Game Mode: ") || l.contains("in_rp: the OS asks")
    }) {
        eprintln!("    {}", l.trim());
    }
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("game --rec: the card image: {}", e.name()))?;
    // Every `.dem` on the card, wherever the engine put it.
    let mut dirs = vec![String::new()];
    let mut dems = Vec::new();
    while let Some(dir) = dirs.pop() {
        let mut found = Vec::new();
        vol.list(&dir, &mut |n, is_dir, _| {
            found.push((String::from_utf8_lossy(n).into_owned(), is_dir));
        })
        .map_err(|e| format!("game --rec: listing `{dir}`: {}", e.name()))?;
        for (n, is_dir) in found {
            if n == "." || n == ".." {
                continue;
            }
            let path = if dir.is_empty() {
                n.clone()
            } else {
                format!("{dir}/{n}")
            };
            if is_dir {
                dirs.push(path);
            } else if n.to_ascii_lowercase().ends_with(".dem") {
                dems.push(path);
            }
        }
    }
    let [dem] = &dems[..] else {
        return Err(format!(
            "game --rec: {} demos on the card, not one: {dems:?}",
            dems.len()
        ));
    };
    let mut bytes = Vec::new();
    vol.read_range(dem, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
        bytes.extend_from_slice(b)
    })
    .map_err(|e| format!("game --rec: {dem}: {}", e.name()))?;
    let kept = root.join("target").join("capture");
    std::fs::create_dir_all(&kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    std::fs::write(kept.join("emu-game-rec.dem"), &bytes).map_err(|e| e.to_string())?;
    // Xash's own demo (engine/client/cl_demo.c, packed): "IDEM", protocol
    // 3, then at 212 the directory's offset (written only at `stop`): a
    // count, then 88-byte entries, the directory the file's last bytes.
    // (GoldSrc's "HLDEMO" is not what Xash writes: the first run of this
    // check, 2026-12-07, read its offset at 540 and found garbage.)
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize)
    };
    let dir_at = word(212).unwrap_or(0);
    let entries = word(dir_at).unwrap_or(0);
    if !bytes.starts_with(b"IDEM")
        || word(4) != Some(3)
        || dir_at < 216
        || entries == 0
        || dir_at.checked_add(4 + entries.saturating_mul(88)) != Some(bytes.len())
    {
        return Err(format!(
            "game --rec: {dem} ({} bytes) isn't a finished demo: header {:?}, directory at {dir_at} with {entries} entries",
            bytes.len(),
            String::from_utf8_lossy(&bytes[..bytes.len().min(6)])
        ));
    }
    eprintln!(
        "    game --rec: {dem}: {} bytes, finished (its directory at {dir_at}, {entries} entries)",
        bytes.len()
    );
    drop(vol);
    let files = super::rec::recordings(sd)?;
    let [(name, file)] = &files[..] else {
        return Err(format!(
            "game --rec: {} recordings on the card, not one",
            files.len()
        ));
    };
    std::fs::write(kept.join("emu-game-rec.rpcap"), file).map_err(|e| e.to_string())?;
    super::rec::compare(root, name, file, shots)
}
