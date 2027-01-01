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
//! - the screen after the game is the screen before it (every pixel within
//!   one RGB565 step: the 3D compose and the 2D path round apart)
//!   (but the top bar's clock): the shell came back whole.
//!
//! The run log is read out of the guest's RAM as the run goes (every line
//! at once): the run isn't taken back to the loader (Classic has no
//! developer entries; the O7 happy path's check goes back through Modern).

use super::apps::{Hands, card_parts};
#[allow(clippy::wildcard_imports)]
use super::*;
use std::fmt::Write as _;

use super::apps::NOON;
/// The card: room for the loader's card log (32 files of 256 KiB, which
/// the 8 MiB card of the other checks can't hold) beside the files.
const CARD_BYTES: usize = 64 * 1024 * 1024;
/// The run's name for the card log.
const NAME: &str = "game";
/// The middle of the icon named `label` on Classic's default desktop, asked
/// of Classic itself: the numbers kept here went stale when the music line
/// moved the icons (R810), and the press landed on Inbox.
pub(super) fn classic_icon(label: &str) -> Result<(u16, u16), String> {
    rp_app_classic::Classic::new(rp_app::system::System::DEFAULT)
        .icon_at(label)
        .map(|r| (r.x + r.w / 2, r.y + r.h / 2))
        .ok_or_else(|| format!("game: no {label} on Classic's desktop"))
}
/// Games run, one after the other (os-build.md O4c-6c: the second uses
/// the swap file the shell kept and the card as the kernel started it
/// again).
const GAMES: usize = 2;
/// The top bar's rows (its clock moves; nothing else may).
const BAR: usize = 36;
/// The kernel stacks' least margin (words never written of 1024), as the
/// test kernel's G7a check wants.
const STACK_MARGIN: usize = 128;

/// How long the probe stays open for `--swap`, in seconds.
const SWAP_HOLD: u8 = 10;
/// The probe's `HANG`: it stops answering (`--hang`).
const HANG: u8 = 0x80;

/// The game Half-Life's icon starts in a run.
enum Which {
    /// `rp-game-probe`: every grant and call a game has, each checked;
    /// `cf` (`--cf`, R788): a CF card in too, the swap file on it; `old`
    /// (`--ce-other`): an old program named on the card, which a game that
    /// isn't its host must get nothing of.
    Probe { cf: bool, old: bool },
    /// The probe with a CF card in, the SD card changed (`--swap`, R1168).
    Swap,
    /// The probe stopping answering (`--hang`, R482).
    Hang,
    /// `rp-ce` (`--ce`, ADR-0043): the Windows Mobile personality, which
    /// loads our own Windows CE program and starts it; `crash`
    /// (`--ce-crash`): the program told to write to address 4.
    /// (`--ce-window`: `window.c`, which draws and is tapped.)
    Ce { crash: bool, window: bool },
    /// `rp-ce` with an old program of the (`--ce-old`): its folder's files
    /// on this PC, read only, never into the repository.
    Old(OldProgram),
    /// `rp-ce` (`--ce-threads`, R1151): `rp-wmthreads`, the program file that
    /// times the same threads and sleeps under Windows Mobile.
    CeThreads,
    /// The runner's user build (`cargo xtask xash-os`, os-build.md O4c-8)
    /// with its folder (`folder`: path on the card, bytes) and the user's
    /// `valve` (`valve`: path on the card, file on this PC; read only).
    Runner {
        folder: Vec<(String, Vec<u8>)>,
        valve: Vec<(String, std::path::PathBuf)>,
        /// R570's check (`--rec`): the screen recorder on before the game,
        /// the game left by Power held 3 s, the recording stopped after.
        rec: bool,
        /// R570 (b): the game plays a demo for the video's frames
        /// (`-rpdemoshots`), each read off the screen as it is drawn.
        render: bool,
        /// M7b (`--headset`): the emulator's headset paired and playing
        /// first, the game's sound handed to it and back.
        headset: bool,
    },
}

/// An old program and what is done with it.
pub struct OldProgram {
    /// Its folder on this PC, and the program in it.
    pub folder: PathBuf,
    /// The program's file name.
    pub program: String,
    /// How long it runs each time, seconds.
    pub secs: u32,
    /// What is pressed, and when: seconds, then a tap or a key.
    pub does: Vec<(u32, rp_shell::Input)>,
    /// Once, with the screen recorder on around it (R1351); the recording
    /// and the program's tape are kept in `target/capture/old`.
    pub rec: bool,
}

impl OldProgram {
    /// Its folder on the test's card.
    const AT: &str = "Old games";

    fn at(&self) -> String {
        let own = self.folder.file_name().unwrap_or_default();
        format!("{}/{}", Self::AT, own.to_string_lossy())
    }

    /// Its files: the path on the card, the file here.
    fn files(&self) -> Vec<(String, PathBuf)> {
        let mut all = Vec::new();
        files_under(&self.folder, &format!("{}/", self.at()), &mut all);
        // (more games for the page's rows, `;` between their folders)
        for more in std::env::var("RP_OLD_ALSO")
            .iter()
            .flat_map(|m| m.split(';'))
        {
            let more = PathBuf::from(more);
            let own = more.file_name().unwrap_or_default().to_string_lossy();
            files_under(&more, &format!("{}/{own}/", Self::AT), &mut all);
        }
        all
    }

    /// The presses in `text`: `12:tap 240 320,20:enter`.
    ///
    /// # Errors
    /// One that isn't such.
    pub fn presses(text: &str) -> Result<Vec<(u32, rp_shell::Input)>, String> {
        use rp_shell::{Input, Key};
        let mut all = Vec::new();
        for p in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let bad = || format!("--ce-old: `{p}` is no press (`12:tap 240 320`, `20:enter`)");
            let (at, what) = p.split_once(':').ok_or_else(bad)?;
            let at = at.trim().parse().map_err(|_| bad())?;
            let mut words = what.split_whitespace();
            let key = match words.next() {
                Some("tap") => {
                    let mut n = || words.next()?.parse::<u16>().ok();
                    let (x, y) = (n().ok_or_else(bad)?, n().ok_or_else(bad)?);
                    all.push((at, Input::PenDown { x, y }));
                    all.push((at, Input::PenUp { x, y }));
                    continue;
                }
                Some("enter") => Key::Enter,
                Some("up") => Key::Up,
                Some("down") => Key::Down,
                Some("left") => Key::Left,
                Some("right") => Key::Right,
                Some("calendar") => Key::Calendar,
                Some("contacts") => Key::Contacts,
                Some("home") => Key::Home,
                // (the shell has no name for it: Record's stands for it here)
                Some("mail") => Key::Record,
                _ => return Err(bad()),
            };
            all.push((at, Input::Key(key)));
        }
        Ok(all)
    }

    /// The emulator's key for a button's press.
    const fn button(i: rp_shell::Input) -> Option<&'static str> {
        use rp_shell::{Input, Key};
        let Input::Key(k) = i else { return None };
        Some(match k {
            Key::Enter => "ret",
            Key::Up => "up",
            Key::Down => "down",
            Key::Left => "left",
            Key::Right => "right",
            Key::Calendar => "f1",
            Key::Contacts => "f2",
            Key::Record => "f3",
            Key::Home => "f4",
            _ => return None,
        })
    }

    /// Watched while it runs: a picture every five seconds
    /// (`target/emulator/apps-old-<round>-<seconds>.ppm`), its presses, then
    /// Power held as a person leaves. Whether it ended by itself before.
    fn watched(
        &self,
        hands: &Hands<'_>,
        qmp: &mut crate::screen::Qmp,
        round: usize,
    ) -> Result<String, String> {
        let out = |l: &str| l.matches("game: Game Mode out").count() >= round;
        until_log(hands, 120, "the old program loaded", &|l| {
            let ended = ["loaded in ", "refused: "]
                .map(|w| l.matches(&format!("ce: the program {w}")).count());
            out(l) || ended.iter().sum::<usize>() >= round
        })
        .inspect_err(|_| {
            let _ = hands.dump(&format!("old-{round}-not-loaded"));
        })?;
        let from = Instant::now();
        let mut does = self.does.iter().peekable();
        let mut next = 0;
        loop {
            let log = ram_log(hands.root, hands.wsl)?;
            if out(&log) {
                eprintln!("    old: round {round}: it ended by itself");
                return Ok(log);
            }
            let s = from.elapsed().as_secs() as u32;
            while let Some((_, i)) = does.next_if(|d| d.0 <= s) {
                // (a key isn't answered on the screen while a program loads:
                // the shell's own way to press waits for that, and ended a
                // run, 2026-12-28)
                match Self::button(*i) {
                    Some(code) => qmp.tap_key(code, 300)?,
                    None => hands.play(qmp, core::slice::from_ref(i))?,
                }
            }
            if s >= next {
                hands.dump(&format!("old-{round}-{s:03}"))?;
                next = s + 5;
            }
            if s >= self.secs {
                break;
            }
            hands.hold(500)?;
        }
        // Held until the OS says it asked the program to end, 15 s at most,
        // and both told: how long that took, and what the emulator answered
        // (a press it refuses was taken for one made, 2026-12-28).
        let power = |on: bool| {
            let said = crate::screen::Monitor::connect(monitor_port())?
                .query(&format!("qom-set /machine/peripheral/power pressed {on}"))?;
            if said.trim().is_empty() {
                Ok(())
            } else {
                Err(format!("old: Power pressed {on}: the emulator says {said}"))
            }
        };
        let asked = |l: &str| out(l) || l.matches("Game Mode: Power held 3 s").count() >= round;
        power(true)?;
        let from = Instant::now();
        let mut log = ram_log(hands.root, hands.wsl)?;
        while !asked(&log) && from.elapsed().as_secs() < 15 {
            hands.hold(250)?;
            log = ram_log(hands.root, hands.wsl)?;
        }
        power(false)?;
        let took = from.elapsed().as_millis();
        if !asked(&log) {
            // (where it is, twice, and its last picture: a hang says nothing
            // of itself)
            let mut at = String::new();
            for _ in 0..2 {
                let said = crate::screen::Monitor::connect(monitor_port())?;
                at += &{ said }.query("info registers")?;
                // (the timer's matches, count, status and enables; what
                // waits for the processor and what it lets in; the buttons)
                for from in ["0x40a00000", "0x40d00000", "0x40e00000"] {
                    let said = crate::screen::Monitor::connect(monitor_port())?;
                    at += &{ said }.query(&format!("xp /8xw {from}"))?;
                }
                hands.hold(200)?;
            }
            let _ = hands.dump(&format!("old-{round}-stuck"));
            eprintln!("    old: round {round}: the processor, twice:\n{at}");
            return Err(format!(
                "old: round {round}: Power held {took} ms on this PC's clock and the OS never took it"
            ));
        }
        eprintln!("    old: round {round}: Power taken after {took} ms on this PC's clock");
        Ok(log)
    }
}

/// `cargo xtask emu-game --ce-old-build`: all that `--ce-old` runs, built,
/// so that the run itself builds nothing.
///
/// # Errors
/// The build's.
pub fn game_ce_old_build(root: &Path) -> Result<(), String> {
    old_programs_build(root).map(drop)
}

/// `cargo xtask emu-game --ce-old <folder> <program> <seconds> [presses]`:
/// an old program from this PC started twice, watched, and closed.
///
/// # Errors
/// What went wrong.
pub fn game_ce_old(root: &Path, old: OldProgram) -> Result<(), String> {
    if !old.folder.join(&old.program).is_file() {
        return Err(format!(
            "--ce-old: no {} in {}",
            old.program,
            old.folder.display()
        ));
    }
    let secs = old.secs + 60;
    let limit = u64::from(2 * secs + 240);
    let once = old.rec || old_page().is_some();
    // (more of them tell what is kept once from what is kept each time)
    let more = std::env::var("RP_OLD_ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok());
    let (rec, rounds) = (old.rec, more.unwrap_or(if once { 1 } else { 2 }));
    let got = check(root, &Which::Old(old), rounds, secs, limit);
    let log = match &got {
        Ok((log, _)) => log,
        Err(e) => e,
    };
    let kept = root.join("target").join("emulator").join("old-run.log");
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    got?;
    old_scene(root)?;
    if rec {
        old_recording(
            &scratch(root, "game-card.img")?,
            &super::slice_dir(root.join("target/capture/old")),
        )?;
    }
    eprintln!(
        "    game --ce-old: started and closed {rounds} time(s), the shell back as it was each time (emulator); its log: target/emulator/old-run.log"
    );
    Ok(())
}

/// The last scene the program left, off the card image: kept beside the log
/// to be looked at.
fn old_scene(root: &Path) -> Result<(), String> {
    let sd = scratch(root, "game-card.img")?;
    let data = std::fs::read(&sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("game --ce-old: the card image: {}", e.name()))?;
    let mut b = Vec::new();
    // (named by the program's number: there is one at most)
    let mut at = String::from("RetroPane/scenes/none");
    let _ = vol.list("RetroPane/scenes", &mut |n, is_dir, _| {
        if !is_dir {
            at = format!("RetroPane/scenes/{}", String::from_utf8_lossy(n));
        }
    });
    let read = vol.read_range(&at, 0, u64::MAX, &mut [0u8; 4096], &mut |p| {
        b.extend_from_slice(p);
    });
    let to = root.join("target").join("emulator").join("old-scene.565");
    let _ = std::fs::remove_file(&to);
    match read {
        Ok(_) => {
            std::fs::write(&to, &b).map_err(|e| format!("{}: {e}", to.display()))?;
            eprintln!(
                "    game --ce-old: its last scene, {} bytes: {}",
                b.len(),
                to.display()
            );
        }
        Err(e) => eprintln!("    game --ce-old: no last scene kept ({})", e.name()),
    }
    Ok(())
}

/// The one recording on the card image `sd` and the old program's tape
/// beside it, kept in `to` as LegacySync finds them on a card.
fn old_recording(sd: &Path, to: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut files = super::rec::recordings(sd)?;
    // (the program's tape lies beside it)
    files.retain(|(n, _)| n.ends_with(".rpcap"));
    let [(name, file)] = files.as_slice() else {
        return Err(format!(
            "game --ce-old: {} recordings on the card, not one",
            files.len()
        ));
    };
    let base = name.rsplit('/').next().unwrap_or(name);
    std::fs::write(to.join(base), file).map_err(|e| e.to_string())?;
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("game --ce-old: the card image: {}", e.name()))?;
    let mut dirs = vec![String::new()];
    let mut tapes = 0;
    while let Some(dir) = dirs.pop() {
        let mut found = Vec::new();
        vol.list(&dir, &mut |n, is_dir, _| {
            found.push((String::from_utf8_lossy(n).into_owned(), is_dir));
        })
        .map_err(|e| format!("game --ce-old: listing `{dir}`: {}", e.name()))?;
        for (n, is_dir) in found {
            let path = if dir.is_empty() {
                n.clone()
            } else {
                format!("{dir}/{n}")
            };
            if n == "." || n == ".." {
            } else if is_dir {
                dirs.push(path);
            } else if n.to_ascii_lowercase().ends_with(".rpop") {
                let mut b = Vec::new();
                vol.read_range(&path, 0, u64::MAX, &mut [0u8; 4096], &mut |p| {
                    b.extend_from_slice(p)
                })
                .map_err(|e| format!("game --ce-old: {path}: {}", e.name()))?;
                eprintln!("    game --ce-old: {path}: {} bytes", b.len());
                std::fs::write(to.join(&n), &b).map_err(|e| e.to_string())?;
                tapes += 1;
            }
        }
    }
    if tapes != 1 {
        return Err(format!("game --ce-old: {tapes} tapes on the card, not one"));
    }
    eprintln!(
        "    game --ce-old: {base} ({} bytes) and its tape: {}",
        file.len(),
        to.display()
    );
    Ok(())
}

impl Which {
    /// Whether the shell is the build that runs old programs (ADR-0043).
    fn old_programs(&self) -> bool {
        matches!(
            self,
            Self::Ce { .. } | Self::CeThreads | Self::Old(_) | Self::Probe { old: true, .. }
        )
    }

    /// The game's file on the card and the card's size: the runner's card
    /// holds the game, the folder, the shell's files and the loader's card
    /// log, a cluster's slack a file (a power of two, as the emulator's
    /// cards are).
    fn file_and_card(&self, root: &Path, release: &Path) -> Result<(Vec<u8>, usize), String> {
        let (pe, bytes) = match self {
            Self::Probe { .. } | Self::Swap | Self::Hang => {
                (release.join("rp-game-probe.pe"), CARD_BYTES)
            }
            Self::Ce { .. } | Self::CeThreads => (release.join("rp-ce.pe"), CARD_BYTES),
            Self::Old(old) => {
                let len = |f: &(String, PathBuf)| std::fs::metadata(&f.1).map_or(0, |m| m.len());
                let all: u64 = old.files().iter().map(len).sum();
                // Room for a whole game's recording (`RP_REC_ROOM`, MiB: 0
                // to see one run into a full card).
                let room = std::env::var("RP_REC_ROOM").ok();
                let room = room.and_then(|r| r.parse().ok()).unwrap_or(300u64);
                let room = if old.rec { room << 20 } else { 0 };
                let size = (all + room + CARD_BYTES as u64).next_power_of_two();
                let size = usize::try_from(size).map_err(|e| e.to_string())?;
                (release.join("rp-ce.pe"), size)
            }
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
        let mut file = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        if matches!(self, Self::Swap | Self::Hang) {
            // The probe held open while its card is changed, or hung (its
            // `HOLD`).
            let mark = b"HOLD-S:\0";
            let mut at = file.windows(8).enumerate().filter(|w| w.1 == mark);
            match (at.next().map(|w| w.0), at.next()) {
                (Some(k), None) => {
                    file[k + 7] = if matches!(self, Self::Hang) {
                        HANG
                    } else {
                        SWAP_HOLD
                    }
                }
                _ => return Err("game: the probe's HOLD isn't in it once".into()),
            }
        }
        Ok((file, bytes))
    }
}

/// The card: Classic's files, the programs, the game as Half-Life (and
/// the runner's folder and the user's `valve`), the clock, the
/// organiser's store, the system's settings with Classic home.
fn card(root: &Path, release: &Path, which: &Which, os: &[u8]) -> Result<Disk, String> {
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
    if matches!(which, Which::Old(_)) && (old_on_cf().is_some() || old_page().is_some()) {
        let stem = rp_today::program::OLD_STEM;
        files.extend(card_parts(&String::from_utf8_lossy(&stem), &bytes));
    }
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
    // The game's own icon files when the are on this PC
    // (`RETROPANE_HL_FILES`; read only, never into the repository), in
    // their folder: the desktop shows them in place of the generic icon.
    {
        let mut vol = rp_fat::AnyVolume::mount(&mut disk, start)
            .map_err(|e| format!("game: the card: {}", e.name()))?;
        let own: Vec<(String, std::path::PathBuf)> = match which {
            Which::Probe { .. }
            | Which::Swap
            | Which::Hang
            | Which::Ce { .. }
            | Which::CeThreads => own_icon_files()
                .into_iter()
                .map(|(n, p)| (n.to_string(), p))
                .collect(),
            Which::Runner { valve, .. } => valve.clone(),
            Which::Old(old) => old.files(),
        };
        if let Which::Runner {
            folder, headset, ..
        } = which
        {
            if *headset {
                // TI's script for the radio (M7b's walk)
                vol.put(
                    "RetroPane/bt/TIInit_3_3_48.bts",
                    &super::loader::ti_script(),
                    &mut scratch,
                )
                .map_err(|e| format!("game: TI's script onto the card: {}", e.name()))?;
            }
            for (name, bytes) in folder {
                vol.put(name, bytes, &mut scratch)
                    .map_err(|e| format!("game: {name} onto the card: {}", e.name()))?;
            }
        }
        if which.old_programs() {
            // The OS as an install has it, started by the loader: over the
            // serial line its 2.7 MB took four and a half minutes a run.
            let os = [(crate::osbuild::OS_IMAGE.to_string(), os.to_vec())];
            let list = crate::osbuild::manifest(&os).into_bytes();
            let [(at, os)] = os;
            for (name, bytes) in [(at.as_str(), &os), (crate::osbuild::MANIFEST, &list)] {
                vol.put(name, bytes, &mut scratch)
                    .map_err(|e| format!("game: {name} onto the card: {}", e.name()))?;
            }
        }
        if let Which::Old(old) = which {
            // (with its frame counter: a run's pictures show it works)
            let cf = if old_on_cf().is_some() { "cf\r\n" } else { "" };
            let left = std::env::var_os("RP_OLD_FPS_LEFT").map_or("", |_| "left\r\n");
            let named =
                format!("{}/{}\r\nfps\r\n{left}{cf}", old.at(), old.program).replace('/', "\\");
            vol.put(rp_today::oldfiles::NAMED_BY, named.as_bytes(), &mut scratch)
                .map_err(|e| format!("game: the program's name onto the card: {}", e.name()))?;
            // `RP_OLD_NO_SAVES`: a folder where the space to save in would
            // be, so there is none, as for a program on a card that is only
            // read (R1445)
            if std::env::var_os("RP_OLD_NO_SAVES").is_some() {
                let taken = format!("{}/taken", rp_today::oldsaves::PATH);
                vol.put(&taken, b"no space", &mut scratch)
                    .map_err(|e| format!("game: {taken} onto the card: {}", e.name()))?;
            }
        } else if which.old_programs() {
            let crash = matches!(which, Which::Ce { crash: true, .. });
            let window = matches!(which, Which::Ce { window: true, .. });
            for (name, bytes) in ce_files(root, crash, window)? {
                vol.put(name, &bytes, &mut scratch)
                    .map_err(|e| format!("game: {name} onto the card: {}", e.name()))?;
            }
        }
        if matches!(which, Which::CeThreads) {
            let pe = root.join("personality/ce/testprog/rp-wmthreads.wmexe");
            let program = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
            for (name, bytes) in [
                (CE_THREADS, program.as_slice()),
                (
                    rp_today::oldfiles::NAMED_BY,
                    br"\Old games\Threads\rp-wmthreads.exe".as_slice(),
                ),
            ] {
                vol.put(name, bytes, &mut scratch)
                    .map_err(|e| format!("game: {name} onto the card: {}", e.name()))?;
            }
        }
        for (name, path) in own
            .iter()
            .filter(|_| !matches!(which, Which::Old(_)) || old_on_cf().is_none())
        {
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
        desktop: if starts_itself() || old_page().is_some() && !old_classic() {
            rp_app::system::Desktop::Modern
        } else {
            rp_app::system::Desktop::Classic
        },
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
pub(super) fn guest_ram(
    root: &Path,
    wsl: bool,
    at: usize,
    len: usize,
    name: &str,
) -> Result<Vec<u8>, String> {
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
            // QEMU's monitor answers `pmemsave` with the file written:
            // tried again soon (R620: 100 ms here was paid twice a demo
            // frame).
            _ => poll_pause(Duration::from_millis(2)),
        }
    }
}

/// `RP_OLD_ON_CF`, the old program's name without `.exe`: its folder is on
/// the CF card alone, and it is started as the Games page starts one
/// (`--ce-old`).
fn old_on_cf() -> Option<String> {
    std::env::var("RP_OLD_ON_CF").ok()
}

/// `RP_OLD_PAGE`, presses as `--ce-old`'s: the program is started from the
/// Games page as a person does, once, from RetroPane's own Today; the last
/// press is Play's (`--ce-old`).
fn old_page() -> Option<String> {
    std::env::var("RP_OLD_PAGE").ok()
}

/// `RP_OLD_CLASSIC`: `RP_OLD_PAGE`'s presses are made on Classic's desktop,
/// where Start is, with no Games button before them.
fn old_classic() -> bool {
    std::env::var_os("RP_OLD_CLASSIC").is_some()
}

/// Today's Games button (not in Classic), then `presses`, the screen taken after each
/// (`apps-page-<n>.ppm`).
fn by_the_page(
    hands: &Hands<'_>,
    qmp: &mut crate::screen::Qmp,
    presses: &str,
) -> Result<(), String> {
    use rp_shell::Input;
    let games = [
        Input::PenDown { x: 422, y: 559 },
        Input::PenUp { x: 422, y: 559 },
    ];
    if !old_classic() {
        hands.play(qmp, &games)?;
        hands.hold(6000)?;
    }
    hands.dump("page-00")?;
    let from = Instant::now();
    let all = OldProgram::presses(presses)?;
    for (k, (at, i)) in all.iter().enumerate() {
        while from.elapsed().as_secs() < u64::from(*at) {
            hands.hold(200)?;
        }
        match OldProgram::button(*i) {
            Some(code) => qmp.tap_key(code, 150)?,
            None => hands.play(qmp, core::slice::from_ref(i))?,
        }
        if !matches!(i, Input::PenDown { .. }) {
            hands.hold(1200)?;
            hands.dump(&format!("page-{:02}", k + 1))?;
        }
    }
    Ok(())
}

pub(super) fn ram_log(root: &Path, wsl: bool) -> Result<String, String> {
    // `rp_hal_x51v::devices::LOG_BASE` and `LOG_SIZE` (target-only there).
    const LOG_BASE: usize = 0xA850_0000;
    const LOG_SIZE: usize = 64 * 1024;
    // `rp_hal_x51v::cardsink`'s stream past the run log (R563): its
    // length, dropped count and tail length at `EXTRA`, the ring at
    // `CARDLOG_MORE`, the tail's ring (R615) at `TAIL_AT`.
    const EXTRA: usize = 0xA851_1400;
    const MORE: usize = 0xA852_0000;
    const MORE_SIZE: usize = 128 * 1024;
    const TAIL_AT: usize = MORE + MORE_SIZE;
    const TAIL_SIZE: usize = 32 * 1024;
    let bytes = guest_ram(root, wsl, LOG_BASE, LOG_SIZE, "game-log.bin")?;
    let used = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    // Its `rp_log!` records as their lines (os-slim F10), every part read as
    // one log: a record's words come from the build line at its start, and
    // the stream past the 64 KiB, read by itself, had none, so every line in
    // it was `[rplog ?]` (2026-12-24: emu-happy's, its line there at 78 s);
    // a record may lie across the two.
    let mut log = bytes[16..(16 + used).min(LOG_SIZE)].to_vec();
    // The header's overflow flag (bit 0): past the 64 KiB the image's lines
    // go to the stream past it for the card (2026-12-05: emu-happy's "the
    // map playing never came" was a full log). The ring keeps the newest
    // 128 KiB of it; what fitted in neither is said as the loader says it
    // on the device.
    let flags = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if flags & 1 != 0 {
        let extra = guest_ram(root, wsl, EXTRA, 12, "game-log-extra.bin")?;
        let more = u32::from_le_bytes([extra[0], extra[1], extra[2], extra[3]]) as usize;
        let dropped = u32::from_le_bytes([extra[4], extra[5], extra[6], extra[7]]);
        let tail_len = u32::from_le_bytes([extra[8], extra[9], extra[10], extra[11]]) as usize;
        let ring = guest_ram(root, wsl, MORE, MORE_SIZE, "game-log-more.bin")?;
        let from = more.saturating_sub(MORE_SIZE);
        if from > 0 {
            log.extend(format!("\n[{from} bytes past the run log no longer held]\n").bytes());
        }
        log.extend((from..more).map(|k| ring[k & (MORE_SIZE - 1)]));
        if dropped > 0 {
            log.extend(b"\n[run log full: later output dropped]\n");
            // R615: the newest of what was dropped, as the loader puts it
            // after the stream at the run's close (a render sees its
            // newest frame lines through it)
            if tail_len > 0 {
                let ring = guest_ram(root, wsl, TAIL_AT, TAIL_SIZE, "game-log-tail.bin")?;
                let from = tail_len.saturating_sub(TAIL_SIZE);
                log.extend(
                    b"[the log's newest bytes, kept past the dropped ones (from mid-line):]\n",
                );
                log.extend((from..tail_len).map(|k| ring[k & (TAIL_SIZE - 1)]));
            }
        }
    }
    let log = crate::rplog::text_lossy(&log).replace("\r\n", "\n");
    // (the checks here know a game by the one icon they tap)
    // (`RP_OLD_NAME`: the one started from the Games page off the SD card)
    let named = old_on_cf().or_else(|| std::env::var("RP_OLD_NAME").ok());
    Ok(match named {
        Some(name) => log.replace(&format!("game: {name}"), "game: Half-Life"),
        None => log,
    })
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

/// Pixels a screen may be off by more than one RGB565 step and still be
/// the same screen: a glass panel's corners, where the 3D core and the 2D
/// engine parted by a few pixels (emu-happy's Classic, 2026-12-07: 6) and
/// share one line since R1172 (`rp_draw::corner_line`; `rp-graphics`'
/// `every_real_corner_is_the_same_moving_and_at_rest` allows none). A
/// picture or a glyph put back wrong is hundreds.
pub(super) const CORNER_PX: usize = 32;

/// The same screen drawn by another path, below the top bar: (pixels
/// more than one RGB565 step apart, pixels one step apart). The shell
/// draws a still screen by whichever path drew its last change: the 3D
/// compose for a list or the wallpaper's glass (R594), the 2D path for a
/// frame drawn whole (after a game); the two round and dither one step
/// apart by design (`rp-graphics`' `near565`), so a check that the shell
/// came back as it was holds them to that, not to the bits (emu-happy,
/// 2026-12-07: Classic before Half-Life by the compose, after it by 2D,
/// 18,022 pixels one step apart over the glass, icons and words, 6 at
/// the card's corners).
pub(super) fn same_screen_differ(got: &[u8], want: &[u8]) -> (usize, usize) {
    let mut far = 0;
    let mut step = 0;
    for (i, (a, b)) in got.chunks(3).zip(want.chunks(3)).enumerate() {
        if a == b || i / rp_today::W < BAR {
            continue;
        }
        // RGB565's steps: red and blue 8 levels, green 4.
        let near = a
            .iter()
            .zip(b)
            .zip([3, 2, 3])
            .all(|((&x, &y), k)| (x >> k).abs_diff(y >> k) <= 1);
        if near {
            step += 1;
        } else {
            far += 1;
        }
    }
    (far, step)
}

pub fn game(root: &Path) -> Result<(), String> {
    probe_games(root, false)
}

/// `cargo xtask emu-game --cf` (R788): [`game`] with a CF card in too, the
/// swap file made on it (CF first) and the store out to it and back.
pub fn game_cf(root: &Path) -> Result<(), String> {
    probe_games(root, true)
}

/// `cargo xtask emu-game --ce` (ADR-0043): our own Windows CE program
/// (`personality/ce/testprog`) loaded and run by the personality, twice,
/// every check of its own passed.
///
/// # Errors
/// What went wrong.
pub fn game_ce(root: &Path) -> Result<(), String> {
    check(
        root,
        &Which::Ce {
            crash: false,
            window: false,
        },
        4,
        180,
        1200,
    )?;
    eprintln!(
        "    game --ce OK: a Windows CE program built with an ordinary CE toolchain ran four times in user mode on our own loader and coredll (emulator)"
    );
    Ok(())
}

/// `cargo xtask emu-game --ce-crash` (ADR-0043 rule 6): the same program
/// with a real fault in it: given to the personality once, not served, and
/// the program's end, named by the shell; the shell back as it was.
///
/// # Errors
/// What went wrong.
pub fn game_ce_crash(root: &Path) -> Result<(), String> {
    check(
        root,
        &Which::Ce {
            crash: true,
            window: false,
        },
        1,
        180,
        1200,
    )?;
    eprintln!(
        "    game --ce-crash OK: a Windows CE program's own fault ended it alone, named by its address, and the shell came back (emulator)"
    );
    Ok(())
}

/// The OS as built with old programs in (ADR-0043): its size and its stacks
/// checked, its raw image.
///
/// # Errors
/// The build's, or a limit passed.
pub fn old_programs_build(root: &Path) -> Result<std::path::PathBuf, String> {
    variant_image(root, "rp-today", ("RP_TODAY_OLD_PROGRAMS", "1"))
}

/// `cargo xtask emu-game --ce-window` (ADR-0043): a Windows CE program's
/// window (`window.c`): its picture on the glass to the pixel, a tap and a
/// button at its function, and what a frame and a call cost it.
///
/// # Errors
/// What went wrong.
pub fn game_ce_window(root: &Path) -> Result<(), String> {
    let which = Which::Ce {
        crash: false,
        window: true,
    };
    check(root, &which, 1, 180, 1200)?;
    eprintln!(
        "    game --ce-window OK: a Windows CE program's window was drawn, tapped and closed (emulator)"
    );
    Ok(())
}

/// Where the thread test is on the card.
const CE_THREADS: &str = "Old games/Threads/rp-wmthreads.exe";

/// `cargo xtask emu-game --ce-threads` (R1151): `rp-wmthreads` run four times on
/// the whole OS as an old program. The emulator's times say nothing: what
/// passes here is that every switch and sleep came, none early, and that the
/// figures are in the run log and in the program's own file on the card.
///
/// # Errors
/// What went wrong.
pub fn game_ce_threads(root: &Path) -> Result<(), String> {
    if starts_itself() {
        // The very file that goes to the X51v, nobody's hand in it (R1505).
        check(root, &Which::CeThreads, 1, 180, 900)?;
        eprintln!(
            "    game --ce-threads OK: the image started rp-wmthreads by itself in the modern look and came back (emulator)"
        );
        return Ok(());
    }
    // (four starts: whether memory is kept once or by each shows only then)
    check(root, &Which::CeThreads, 4, 180, 1500)?;
    eprintln!(
        "    game --ce-threads OK: rp-wmthreads ran four times as an ordinary program, its figures in the log and on the card (emulator: its times mean nothing)"
    );
    Ok(())
}

/// An image that starts its game by itself (`RP_TODAY_AUTO_GAME`) is run as it
/// goes to the X51v: in the modern look, no tap, watched to its way back. One
/// that had only been built and never run stopped the X51v dead (R1505).
fn starts_itself() -> bool {
    std::env::var_os("RP_TODAY_AUTO_GAME").is_some()
}

/// Where the program is tapped.
const WINDOW_TAP: (u16, u16) = (120, 200);

/// The window looked at once it is at rest, then tapped, and a button
/// pressed.
fn window_used(hands: &Hands<'_>, qmp: &mut crate::screen::Qmp) -> Result<String, String> {
    until_log(hands, 120, "the window at rest", &|l| {
        l.contains("ns a call of a window function") || l.contains("game: Game Mode out")
    })?;
    hands.hold(500)?;
    let shot = hands.dump("game-window")?;
    let (w, h) = (rp_today::W, rp_today::H);
    let mut off = 0;
    // (`draw(0)`'s own sum; the words are above, a frame's line at the edge)
    for y in h / 8..h - 5 {
        for x in (5..w - 5).filter(|_| y != h / 2) {
            let want = [(x & 0xF8) as u8, (y & 0xFC) as u8, ((x ^ y) & 0xF8) as u8];
            let at = 3 * (y * w + x);
            let got = shot
                .get(at..at + 3)
                .ok_or("game: the window's picture is short")?;
            let same = |g: u8, w: u8, m: u8| g & m == w;
            off += usize::from(
                !(same(got[0], want[0], 0xF8)
                    && same(got[1], want[1], 0xFC)
                    && same(got[2], want[2], 0xF8)),
            );
        }
    }
    if off != 0 {
        return Err(format!(
            "game: the window's picture is wrong in {off} pixels (target/emulator/apps-game-window.ppm)"
        ));
    }
    let (x, y) = WINDOW_TAP;
    hands.play(
        qmp,
        &[
            rp_shell::Input::PenDown { x, y },
            rp_shell::Input::PenUp { x, y },
            rp_shell::Input::Key(rp_shell::Key::Up),
        ],
    )?;
    ram_log(hands.root, hands.wsl)
}

/// What the window program said it saw.
fn window_ran(log: &str) -> Result<(), String> {
    for l in log
        .lines()
        .filter(|l| l.contains("window: ") || l.contains("ce: "))
    {
        eprintln!("    {}", l.trim());
    }
    let number = |what: &str| {
        log.lines()
            .find_map(|l| l.split(what).nth(1)?.trim().parse::<u16>().ok())
            .ok_or_else(|| format!("game: the window program never said `{what}`:{log}"))
    };
    let (x, y) = (number("window: tap at x ")?, number("window: tap at y ")?);
    if x.abs_diff(WINDOW_TAP.0) > 8 || y.abs_diff(WINDOW_TAP.1) > 8 {
        return Err(format!(
            "game: the tap at {WINDOW_TAP:?} reached it at ({x}, {y})"
        ));
    }
    if (number("window: taps ")?, number("window: keys ")?) != (1, 1) {
        return Err(format!("game: not one tap and one button reached it:{log}"));
    }
    if !log.contains("report 0x600d0000") {
        return Err(format!("game: checks of the window program's failed:{log}"));
    }
    Ok(())
}

/// `cargo xtask emu-game --ce-other` (ADR-0043): another game started with
/// an old program named on the card: it gets none of that one's files, and
/// no space to save in is made.
///
/// # Errors
/// What went wrong.
pub fn game_ce_other(root: &Path) -> Result<(), String> {
    let which = Which::Probe {
        cf: false,
        old: true,
    };
    let (log, _) = check(root, &which, 1, 180, 1200)?;
    if let Some(l) = log.lines().find(|l| l.contains("the old program")) {
        return Err(format!(
            "game --ce-other: a game that isn't their host touched an old program's files: {l}"
        ));
    }
    let sd = scratch(root, "game-card.img")?;
    let img = std::fs::read(&sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut disk = Disk(img);
    let mut vol = rp_fat::AnyVolume::mount(&mut disk, rp_fat::format::PARTITION_START)
        .map_err(|e| format!("game: the card after it: {}", e.name()))?;
    match vol.extent(rp_today::oldsaves::PATH) {
        Err(rp_fat::Error::NotFound) => {}
        r => {
            return Err(format!(
                "game --ce-other: a space for saves on the card: {r:?}"
            ));
        }
    }
    eprintln!(
        "    game --ce-other OK: with an old program named on the card, another game got none of its files and no space for saves was made (emulator)"
    );
    Ok(())
}

/// The look for waiting saves, at the start and after each of `rounds`
/// games, each on a card already open: one line each, its time in it.
fn saves_asked(log: &str, rounds: usize) -> Result<(), String> {
    let asked: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("old programs' saves waiting: "))
        .collect();
    for l in &asked {
        eprintln!("    {}", l.trim());
    }
    if asked.len() == rounds + 1 {
        Ok(())
    } else {
        Err(format!(
            "game: waiting saves looked for {} times, not once at the start and once after each of {rounds} games:{log}",
            asked.len()
        ))
    }
}

/// `rp-wmthreads.txt` on the card after `rounds` starts: a full set each.
fn ce_threads_saved(sd: &Path, rounds: usize) -> Result<(), String> {
    let img = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut disk = Disk(img);
    let mut vol = rp_fat::AnyVolume::mount(&mut disk, rp_fat::format::PARTITION_START)
        .map_err(|e| format!("game: the card after it: {}", e.name()))?;
    let mut all = Vec::new();
    let name = CE_THREADS.replace(".exe", ".txt");
    vol.read_range(&name, 0, u64::MAX, &mut [0; 4096], &mut |b| {
        all.extend_from_slice(b);
    })
    .map_err(|e| format!("game: {name}: {}", e.name()))?;
    let text = String::from_utf8_lossy(&all);
    for (row, each) in [
        ("BENCH thread_switch ", 5),
        ("BENCH sleep_lateness_max ", 5),
        ("BENCH thread_switch_median ", 1),
        ("BENCH sleep_lateness_worst_of_100 ", 1),
        ("rp-wmthreads: done, 0 faults", 1),
    ] {
        let n = text.lines().filter(|l| l.starts_with(row)).count();
        if n != each * rounds {
            return Err(format!(
                "game: {name} has {n} of the {} `{row}` lines:\n{text}",
                each * rounds
            ));
        }
    }
    // Not the X51v's figure, but far past any work the OS has while a game
    // sleeps: Windows Mobile's own worst of 20 was 1,921 us.
    for l in text.lines() {
        let late = l
            .strip_prefix("BENCH sleep_lateness_worst_of_100 ")
            .and_then(|r| r.split(' ').next()?.parse::<u32>().ok());
        if late.is_some_and(|us| us > 1_900) {
            return Err(format!("game: a 10 ms sleep came back late: {l}"));
        }
    }
    eprintln!("    game: its figures are in {name} on the card, {rounds} sets");
    Ok(())
}

/// What `hello.c` saved, in its folder on the card after `rounds` starts of
/// it. After a crash: each file it had closed, and not the one it hadn't.
fn ce_saved(sd: &Path, crash: bool, rounds: usize, log: &str) -> Result<(), String> {
    let put: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("game: the old program's saves put in place"))
        .collect();
    for l in &put {
        eprintln!("    {}", l.trim());
    }
    if put.len() != rounds || put.iter().any(|l| !l.contains(" 0 refused")) {
        return Err(format!(
            "game: the CE program's saves weren't all put in place after each of its {rounds} starts:{log}"
        ));
    }
    let img = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut disk = Disk(img);
    let mut vol = rp_fat::AnyVolume::mount(&mut disk, rp_fat::format::PARTITION_START)
        .map_err(|e| format!("game: the card after it: {}", e.name()))?;
    let mut read = |name: &str| {
        let mut all = Vec::new();
        vol.read_range(
            &format!("Old games/{name}"),
            0,
            u64::MAX,
            &mut [0; 4096],
            &mut |b| all.extend_from_slice(b),
        )
        .ok()
        .map(|_| all)
    };
    let big: Vec<u8> = (0..100_003u32).map(|i| (i * 7 + (i >> 8)) as u8).collect();
    let mut slot = big[..6000].to_vec();
    slot[5000..5003].copy_from_slice(b"new");
    slot.resize(9000, 0);
    let want = [
        ("Hello/saves/slot.sav", Some(slot)),
        ("Hello/saves/turn", Some(b"ab".to_vec())),
        ("Hello/saves/log.txt", Some(b"line\r\n".repeat(rounds))),
        ("Hello/saves/open.sav", (!crash).then(|| b"still".to_vec())),
        ("Hello/saves/turn.tmp", None),
        ("Hello/saves/big.bin", None),
        ("Hello/Data/big.bin", Some(big)),
        ("secret.txt", Some(b"not the program's".to_vec())),
    ];
    for (name, want) in want {
        let got = read(name);
        if got != want {
            return Err(format!(
                "game: {name} on the card after the CE program: {:?} bytes, not the {:?} it should have",
                got.map(|b| b.len()),
                want.map(|b| b.len())
            ));
        }
    }
    eprintln!("    game: its saves are in its folder on the card, as it left them");
    Ok(())
}

/// The card's files for the Windows CE program: itself, what `hello.c` reads
/// (and what it must not find), and the file that names it.
fn ce_files(
    root: &Path,
    crash: bool,
    window: bool,
) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let name = if window { "window" } else { "hello-n" };
    let pe = root.join(format!("personality/ce/testprog/{name}.wmexe"));
    let mut program = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
    if crash {
        told_to_crash(&mut program)?;
    }
    let big = (0..100_003u32).map(|i| (i * 7 + (i >> 8)) as u8).collect();
    Ok(vec![
        ("Old games/Hello/hello.exe", program),
        ("Old games/Hello/Data/big.bin", big),
        (
            "Old games/Hello/Data/lines.txt",
            b"one\r\ntwo\r\n3".to_vec(),
        ),
        ("Old games/Hello/Data/empty", Vec::new()),
        ("Old games/secret.txt", b"not the program's".to_vec()),
        (
            rp_today::oldfiles::NAMED_BY,
            br"\Old games\Hello\hello.exe".to_vec(),
        ),
    ])
}

/// The letter `hello.c` crashes by, written over in the file.
fn told_to_crash(file: &mut [u8]) -> Result<(), String> {
    const MARK: &[u8] = b"hello: crash n";
    let mut at = file
        .windows(MARK.len())
        .enumerate()
        .filter(|(_, w)| *w == MARK)
        .map(|(i, _)| i);
    let (Some(i), None) = (at.next(), at.next()) else {
        return Err("game: hello.c's crash letter isn't in its file once".into());
    };
    file[i + MARK.len() - 1] = b'y';
    Ok(())
}

/// `cargo xtask emu-game --swap` (R1168): the SD card taken out and another
/// put in, with the desktop up and then during a game (the swap file on a
/// CF card, so the shell comes back without the SD card). The shell must
/// let it go, leave the other card alone to the byte, and go on with its
/// own when that is back, a second game started from it.
///
/// # Errors
/// What went wrong.
pub fn game_swap(root: &Path) -> Result<(), String> {
    let other = scratch(root, "game-other.img")?;
    super::card::cardlog_card(&other, b"another card", 7)?;
    let before = std::fs::read(&other).map_err(|e| format!("{}: {e}", other.display()))?;
    let (log, _) = check(root, &Which::Swap, 2, 180, 1200)?;
    let after = std::fs::read(&other).map_err(|e| format!("{}: {e}", other.display()))?;
    if before != after {
        let n = before
            .chunks(512)
            .zip(after.chunks(512))
            .filter(|(a, b)| a != b)
            .count();
        return Err(format!(
            "game --swap: {n} sectors of the other card were written:\n{log}"
        ));
    }
    for l in log.lines().filter(|l| l.contains("SD slot: ")) {
        eprintln!("    {l}");
    }
    eprintln!(
        "    game --swap OK: the SD card changed for another with the desktop up and during a game: the other left as it was to the byte, the first taken up again each time (emulator)"
    );
    Ok(())
}

/// `cargo xtask emu-game --hang` (R482): a game that stops answering. The
/// question comes over its picture; Wait by the D-pad's Enter leaves the game
/// be until it comes again; then the light moves by the D-pad and the stylus
/// closes the game, and the shell is back as after any game.
///
/// # Errors
/// What went wrong.
pub fn game_hang(root: &Path) -> Result<(), String> {
    let (log, _) = check(root, &Which::Hang, 1, 180, 900)?;
    for l in log.lines().filter(|l| l.contains("game: Half-Life")) {
        eprintln!("    {}", l.trim());
    }
    eprintln!(
        "    game --hang OK: the question shown over the frozen picture, waited once, then closed; the shell came back as it was (emulator)"
    );
    Ok(())
}

/// The question answered ([`game_hang`]). Its keys as the upright screen has
/// them: Wait round (297, 320), Close game round (359, 320).
fn answer_question(hands: &Hands<'_>, qmp: &mut crate::screen::Qmp) -> Result<String, String> {
    use rp_shell::{Input, Key};
    let asked = |n: usize| {
        until_log(hands, 60, "the question", &move |l| {
            l.matches("asked, its last save on the card").count() >= n
        })
    };
    // Blue glass between a key's edge and its word.
    let lit = |name: &str, x: usize| -> Result<bool, String> {
        let px = hands.dump(name)?;
        let at = 3 * (200 * 480 + x);
        let p = px.get(at..at + 3).ok_or("game --hang: a short picture")?;
        Ok(i32::from(p[2]) > i32::from(p[0]) + 60)
    };
    asked(1)?;
    hands.hold(500)?;
    if !lit("game-question", 285)? || lit("game-question", 347)? {
        return Err("game --hang: Wait isn't lit (apps-game-question.ppm)".into());
    }
    hands.play(qmp, &[Input::Key(Key::Enter)])?;
    until_log(hands, 30, "Wait", &|l| l.contains("the answer is Wait"))?;
    asked(2)?;
    hands.hold(500)?;
    hands.play(qmp, &[Input::Key(Key::Right)])?;
    hands.hold(500)?;
    if lit("game-question-close", 285)? || !lit("game-question-close", 347)? {
        return Err("game --hang: Close game isn't lit (apps-game-question-close.ppm)".into());
    }
    let (x, y) = (359, 320);
    hands.play(qmp, &[Input::PenDown { x, y }, Input::PenUp { x, y }])?;
    until_log(hands, 60, "Close game", &|l| {
        l.contains("closed: it had stopped answering")
    })
}

/// The card changed for the other one and back ([`game_swap`]), `during` a
/// game until it is out: each step waited for in the run log.
///
/// # Errors
/// A step that never came, or the game over before the card was changed.
fn swap_card(
    root: &Path,
    hands: &Hands<'_>,
    turn: usize,
    other: bool,
    during: bool,
) -> Result<String, String> {
    let sd = |cmd: &str| {
        crate::screen::Monitor::connect(monitor_port())?
            .query(cmd)
            .and_then(|a| {
                if a.contains("rror") {
                    Err(format!("monitor: `{cmd}`: {a}"))
                } else {
                    Ok(())
                }
            })
    };
    let file = scratch(
        root,
        if other {
            "game-other.img"
        } else {
            "game-card.img"
        },
    )?;
    let arg = super::card::drive_arg(root, "sd", &file)?;
    let path = arg.split("file=").nth(1).unwrap_or("").replace('\\', "/");
    sd("eject -f sd0")?;
    hands.hold(700)?;
    sd(&format!("change sd0 \"{path}\" raw"))?;
    if during {
        let log = ram_log(root, hands.wsl)?;
        if !log.contains("probe: held open") || log.contains("game: Half-Life ended") {
            return Err(format!(
                "game --swap: the card wasn't changed during the game:\n{log}"
            ));
        }
        eprintln!("    the card changed while the game was running");
    }
    let want = if other {
        "SD slot: the card another card"
    } else {
        "SD slot: the card is the same, and goes on"
    };
    // (during a game the shell looks once it is out)
    until_log(hands, 180, want, &|l| l.matches(want).count() >= turn)
}

fn probe_games(root: &Path, cf: bool) -> Result<(), String> {
    check(root, &Which::Probe { cf, old: false }, GAMES, 180, 1200)?;
    eprintln!(
        "    game OK: Half-Life's icon ran the probe in Game Mode twice (every check passed), {}, the shell came back as it was (within one RGB565 step)",
        if cf {
            "the shell's store out to the CF card and back encrypted each time"
        } else {
            "no CF card, so no swap file was made and the shell stayed in RAM each time"
        }
    );
    Ok(())
}

/// `cargo xtask emu-game --xash` (os-build.md O4c-8): Half-Life's icon
/// starts the real game, the runner's user build with its modules linked
/// for Game Mode's pool (`cargo xtask xash-os`), on a card with the
/// user's `valve` (`RETROPANE_HL_FILES`, read only). The game plays its
/// first map for [`XASH_PLAY`] seconds and ends itself (`-rpend`); then
/// everything `emu-game` checks of the shell's way back, and of the run:
/// the runner's banner and clean end, frame rates while it played, and no
/// error, memory refusal or full run log.
pub fn game_xash(
    root: &Path,
    modules: &[(String, Vec<u8>)],
    rec: bool,
    headset: bool,
    map: &str,
) -> Result<HeapFit, String> {
    if headset && !super::usblink::device_has(root, "x51v-cpld", "bt-on") {
        return Err(format!(
            "emu-game --xash --headset: the emulator has no BRF6150 (fork release {QEMU_RELEASE} and later)"
        ));
    }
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
            format!("+map {map} -rplimit {XASH_LIMIT}")
        } else {
            format!("+map {map} -rpend {XASH_PLAY} -rplimit {XASH_LIMIT}")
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
    let (log, _) = check(
        root,
        &Which::Runner {
            folder,
            valve,
            rec,
            render: false,
            headset,
        },
        1,
        XASH_LIMIT + 300,
        u64::from(XASH_LIMIT) + 900,
    )?;
    // R995: the heap the X51v's Game Mode gives the game, the same build
    // and allocator: a map that runs out there runs out here
    let fit = heap_fit(&log).ok_or_else(|| {
        format!("emu-game --xash {map}: no `the C heap is` line in the run log:{log}")
    })?;
    eprintln!("    {map}: {fit}");
    // R1043: the map's edict peak against the limit (each 25 said)
    if let Some(l) = log.lines().rfind(|l| l.contains("rp-edicts: ")) {
        eprintln!("      {}", &l[l.find("rp-edicts: ").unwrap_or(0)..]);
    }
    // R1043: the whole run log kept, for the order of the heap's growth
    let kept = root.join("target").join(format!("emu-game-{map}.log"));
    let _ = std::fs::write(&kept, &log);
    // R1043: the map's largest engine requests, named by the engine
    let mut big: Vec<(u64, &str)> = log
        .lines()
        .filter_map(|l| {
            let at = l.find("rp-mem: ")?;
            let rest = &l[at + 8..];
            Some((rest.split(' ').next()?.parse().ok()?, rest.trim()))
        })
        .collect();
    big.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, l) in big.iter().take(12) {
        eprintln!("      {l}");
    }
    if let Some(by) = fit.refused {
        // R1043: what asked, from the engine's own words around it
        let why: Vec<&str> = log
            .lines()
            .filter(|l| {
                l.contains("heap:")
                    || l.contains("Mem_")
                    || l.contains("out of memory")
                    || l.contains("Xash Error")
                    || l.contains("Error:")
                    || l.contains("Loading")
            })
            .collect();
        return Err(format!(
            "emu-game --xash {map}: the heap refused a request for {by} bytes ({fit}); the log's words:\n{}",
            why.join("\n")
        ));
    }
    for bad in [
        "[run log full",
        "out of memory",
        "Xash Error",
        "runner: the program returned 1",
        // The model refusing the game's scenes (2026-12-07: the strip
        // word's bit 21 unmodelled, every frame refused and the check
        // still passed on its frame rates, the map never drawn).
        "the TA never said done",
        "the 2700G's full reset and rebuild",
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
    if headset {
        // M7b: the stream handed over, the game's mix sent to the headset
        // by DMA, every send credited, and the stream taken back
        for want in [
            "game: the headset's stream handed to the game",
            "sound: the OS handed over the headset's stream",
            "sound: to the headset (sends by DMA)",
            "game: the headset's stream back from the game (taken",
        ] {
            if !log.contains(want) {
                return Err(format!(
                    "emu-game --xash --headset: no `{want}` in the run log:{log}"
                ));
            }
        }
        let line = log
            .lines()
            .rfind(|l| l.contains("sound: to the headset: "))
            .ok_or_else(|| format!("emu-game --xash --headset: no headset counts:{log}"))?;
        let num = |after: &str| -> u64 {
            line.split(after)
                .next()
                .and_then(|h| h.rsplit(|c: char| !c.is_ascii_digit()).next())
                .and_then(|n| n.parse().ok())
                .unwrap_or(0)
        };
        let (frames, sent) = (num(" frames encoded"), num(" packets sent"));
        // the game played XASH_PLAY seconds: most of them encoded
        if frames < u64::from(XASH_PLAY) / 2 * 44_100 || sent == 0 {
            return Err(format!(
                "emu-game --xash --headset: too little sent ({line})"
            ));
        }
        if let Some(l) = log
            .lines()
            .rfind(|l| l.contains("sound: the headset's line: "))
        {
            eprintln!("    {}", l.trim());
        }
        eprintln!("    {}", line.trim());
        // (shown, not judged: the game's speed here is the PC's)
        let cuts = log
            .lines()
            .rfind(|l| l.contains("sound: the headset's cuts: "))
            .ok_or_else(|| format!("emu-game --xash --headset: its cuts not counted:{log}"))?;
        eprintln!("    {}", cuts.trim());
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
        "    game --xash OK ({map}): Half-Life's icon ran the game under Game Mode (the map played, a clean end), the shell's store out to the card and back, the 2700G given back, the shell came back as it was (within one RGB565 step)"
    );
    Ok(fit)
}

/// R995: a map's use of Game Mode's C heap, from a run's log (the
/// runner's `the C heap is the N KiB after` and the port layer's `heap:`
/// lines, which pass each MiB and say every refusal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeapFit {
    /// The heap the game had (KiB).
    pub cap_kib: u64,
    /// The most in use, to the MiB the log says (the use was below the
    /// next MiB).
    pub peak_mib: u64,
    /// The first request refused, in bytes.
    pub refused: Option<u64>,
    /// R1043: the peak to the KiB, when the run said it at its end.
    pub peak_kib: Option<u64>,
}

impl HeapFit {
    /// The room left at the peak, the least it can be (KiB).
    #[must_use]
    pub fn spare_kib(&self) -> i64 {
        match self.peak_kib {
            Some(k) => self.cap_kib as i64 - k as i64,
            None => self.cap_kib as i64 - ((self.peak_mib as i64 + 1) << 10),
        }
    }
}

impl std::fmt::Display for HeapFit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.peak_kib {
            Some(k) => write!(
                f,
                "the heap's peak {k} KiB of {} KiB, {} KiB spare",
                self.cap_kib,
                self.spare_kib().max(0)
            )?,
            None => write!(
                f,
                "the heap at most {} MiB in use of {} KiB, at least {} KiB spare",
                self.peak_mib,
                self.cap_kib,
                self.spare_kib().max(0)
            )?,
        }
        if let Some(by) = self.refused {
            write!(f, "; a request for {by} bytes refused")?;
        }
        Ok(())
    }
}

/// The fit read from a run's log (`None`: no heap line).
#[must_use]
pub fn heap_fit(log: &str) -> Option<HeapFit> {
    let num = |s: &str| -> Option<u64> {
        s.trim_start()
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    };
    let cap_kib = log
        .lines()
        .find_map(|l| l.split("the C heap is the ").nth(1).and_then(num))?;
    let mut peak_mib = 0;
    let mut refused = None;
    let mut peak_kib = None;
    for l in log.lines() {
        if let Some(r) = l.split("heap: the peak ").nth(1) {
            peak_kib = num(r);
            continue;
        }
        if let Some(r) = l.split("heap: a request for ").nth(1) {
            refused = refused.or_else(|| num(r));
            if let Some(k) = r.split(" refused with ").nth(1).and_then(num) {
                peak_mib = peak_mib.max(k >> 10);
            }
        } else if let Some(r) = l.split("heap: ").nth(1)
            && r.contains(" MiB in use")
            && let Some(m) = num(r)
        {
            peak_mib = peak_mib.max(m);
        }
    }
    Some(HeapFit {
        cap_kib,
        peak_mib,
        refused,
        peak_kib,
    })
}

#[cfg(test)]
mod heap_fit_tests {
    use super::*;

    #[test]
    fn c2a5fs_run_today_0225_is_read_as_refused() {
        let log = "runner: modules to 0x79629000, the C heap is the 32604 KiB after\n\
                   heap: 29 MiB in use at 20742 ms (large blocks 372 KiB free in their holes)\n\
                   heap: 30 MiB in use at 21044 ms\n\
                   heap: a request for 1048608 bytes refused with 31624 KiB in use at 22338 ms\n";
        let f = heap_fit(log).unwrap();
        assert_eq!(f.cap_kib, 32_604);
        assert_eq!(f.peak_mib, 30);
        assert_eq!(f.refused, Some(1_048_608));
    }

    #[test]
    fn a_map_that_fits_says_its_spare_room() {
        let log = "runner: modules to 0x79629000, the C heap is the 32604 KiB after\n\
                   heap: 28 MiB in use at 1 ms\nheap: 29 MiB in use at 2 ms\n";
        let f = heap_fit(log).unwrap();
        assert_eq!((f.peak_mib, f.refused), (29, None));
        assert_eq!(f.spare_kib(), 32_604 - 30 * 1024);
    }

    #[test]
    fn no_heap_line_is_no_fit() {
        assert_eq!(heap_fit("heap: 3 MiB in use at 0 ms\n"), None);
    }
}

/// The emulator check's play, in seconds on the run's clock, and its limit.
const XASH_PLAY: u32 = 15;
const XASH_LIMIT: u32 = 900;

/// All that an old program and its support took given back as it closed: no
/// start finds fewer pages free than the first did. Whether it is lost once
/// or with each start is said too (`RP_OLD_ROUNDS` starts it more often).
/// `first_page`: our own small programs' checks, which may find the one page
/// of R1503; an old program of the owner's may not.
fn given_back(log: &str, first_page: bool) -> Result<(), String> {
    let free: Vec<u32> = log
        .lines()
        .filter(|l| l.contains("game: the warm programs let go for it"))
        .filter_map(|l| {
            l.strip_suffix(" pages free")?
                .rsplit(' ')
                .next()?
                .parse()
                .ok()
        })
        .collect();
    eprintln!("    game: pages free before each start: {free:?}");
    // (what the shell keeps packed while a game has its memory: its size
    // changes with what was on it)
    for l in log.lines().filter(|l| l.contains(" put away in ")) {
        eprintln!("    {}", l.trim());
    }
    match free.first() {
        None => Err("game: the run log doesn't say how much memory was free".into()),
        // (R1503: the shell keeps one page at its first game, which one isn't
        // known; four starts show it is kept once. Two can't, and don't pass)
        Some(first)
            if first_page && free.len() >= 4 && free.iter().skip(1).all(|n| *n + 1 == *first) =>
        {
            eprintln!("    game: one page kept at the first start and none after (R1503)");
            Ok(())
        }
        Some(first) if free.iter().any(|n| n < first) => {
            let later = free.get(1..).unwrap_or_default();
            let how = match later {
                [_, _, ..] if later.is_sorted() => "once, not more with each start",
                [_, _, ..] => "more with each start",
                _ => "two starts don't tell if once or each time",
            };
            Err(format!(
                "game: a closed program kept memory: {free:?} pages free before each start ({how})"
            ))
        }
        Some(_) => Ok(()),
    }
}

#[cfg(test)]
mod given_back_tests {
    use super::given_back;

    #[test]
    fn a_program_that_kept_memory_is_found() {
        let line = |n: u32| {
            format!(
                "[1] game: the warm programs let go for it (2 of them, bits 0x3), the open one and the desktop put away (bits 0x1), the pictures' free room zeroed, {n} pages free\n"
            )
        };
        let strict = |l: &str| given_back(l, false);
        let log = |n: &[u32]| n.iter().map(|&n| line(n)).collect::<String>();
        assert!(strict(&log(&[900, 900])).is_ok());
        assert!(strict(&log(&[900, 903])).is_ok());
        assert!(strict(&log(&[900, 899])).is_err());
        // (kept once, or each time: refused both, and told apart)
        let said = |n: &[u32]| strict(&log(n)).unwrap_err();
        assert!(said(&[900, 899, 899, 899]).contains("once, not more"));
        assert!(said(&[900, 899, 898]).contains("more with each start"));
        assert!(strict("").is_err());
        let own = |l: &str| given_back(l, true);
        // one page, once, seen over four starts: allowed our own programs, and nothing past it
        assert!(own(&log(&[900, 899, 899, 899])).is_ok());
        assert!(own(&log(&[900, 899, 899])).is_err());
        assert!(own(&log(&[900, 898, 898, 898])).is_err());
        assert!(own(&log(&[900, 899, 898, 898])).is_err());
    }
}

/// The run: the desktop up, `rounds` taps on Half-Life (each waited for up
/// to `round_secs`), the screen after each against the one before, then
/// the checks every game shares. The run log, and the demo's frames read
/// (`render`: in [`DEMO_FRAMES`]).
fn check(
    root: &Path,
    which: &Which,
    rounds: usize,
    round_secs: u32,
    timeout: u64,
) -> Result<(String, usize), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let bin = if which.old_programs() {
        old_programs_build(root)?
    } else {
        crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
        bin
    };
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let disk = card(root, &release, which, &payload)?;
    let sd = scratch(root, "game-card.img")?;
    std::fs::write(&sd, &disk.0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let headset = matches!(which, Which::Runner { headset: true, .. });
    let hands = Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    let seen: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let rec = matches!(which, Which::Runner { rec: true, .. });
    let taped = rec || matches!(which, Which::Old(OldProgram { rec: true, .. }));
    let render = matches!(which, Which::Runner { render: true, .. });
    let rendered = std::cell::Cell::new(0usize);
    // `--rec`: the screens taken while recording, for the replay.
    let shots: std::cell::RefCell<Vec<(String, Vec<u8>)>> = std::cell::RefCell::new(Vec::new());
    let run = || -> Result<(), String> {
        if matches!(which, Which::CeThreads) && starts_itself() {
            *seen.borrow_mut() = until_log(&hands, 240, "the image's own start and end", &|l| {
                l.contains("auto: the game test starts")
                    && l.contains("game: Game Mode out")
                    && l.contains("saves put in place")
            })?;
            hands.hold(3000)?;
            hands.dump("game-after")?;
            return Ok(());
        }
        if which.old_programs() && old_page().is_none() {
            until_log(&hands, 120, "the desktop", &|l| {
                l.contains("desktop: Classic loaded in")
            })?;
        }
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
        if headset {
            // M7b: the headset paired and its chime played, then OK twice
            // (the Wireless page, Settings) back to the desktop, at rest
            super::happy::pair_and_chime(
                &hands,
                &mut qmp,
                &seen,
                super::happy::classic_settings()?,
            )?;
            // Home: back to the desktop from Wireless (as emu-happy leaves an
            // app). Not an OK box: Wireless closes by its Done soft key and
            // Settings by Close, and two taps where an OK box would be did
            // nothing, so Half-Life's press landed on Wireless's Bluetooth
            // switch (R686, run emu-game-headset-6: "asked Power(false)").
            hands.play(&mut qmp, &[rp_shell::Input::Key(rp_shell::Key::Home)])?;
            hands.hold(2000)?;
            let mut still = 0;
            for _ in 0..60 {
                hands.hold(1000)?;
                let now = hands.dump("game-up")?;
                still = if below_bar_differ(&now, &before) == 0 {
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
                return Err(
                    "game --headset: the desktop never came to rest after the pairing".into(),
                );
            }
        }
        let tap = |r: rp_draw::Rect| {
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            [
                rp_shell::Input::PenDown { x, y },
                rp_shell::Input::PenUp { x, y },
            ]
        };
        if taped {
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
        let swap = matches!(which, Which::Swap);
        if swap {
            super::cards_lifted::none_moved(&ram_log(root, hands.wsl)?)?;
            *seen.borrow_mut() = swap_card(root, &hands, 1, true, false)?;
            *seen.borrow_mut() = swap_card(root, &hands, 1, false, false)?;
            // (its notice, "SD card back", off the screen again)
            hands.hold(4000)?;
            before = hands.dump("game-up")?;
        }
        let (x, y) = classic_icon("Half-Life")?;
        // Twice: the second run reads its game and writes the swap through
        // the card as the kernel started it again after the first game, and
        // the tier goes out under a new key.
        for round in 1..=rounds {
            // The shell's "game: " lines before the press: a press that
            // starts nothing is said in two minutes, not after the game's
            // whole limit (R686: a press that missed waited it out).
            let games_before = ram_log(root, hands.wsl)?.matches("game: ").count();
            // The key pressed, seen once (its label on the key's glass, no
            // pill: 2026-12-04), well before a hold's menu.
            let page = old_page().filter(|_| matches!(which, Which::Old(_)));
            if page.is_none() {
                hands.play(&mut qmp, &[rp_shell::Input::PenDown { x, y }])?;
            }
            if round == 1 && page.is_none() {
                // The guest stopped while the screen is read (a read
                // outlasts a hold, which would open the icon's menu).
                qmp.execute(&serde_json::json!({ "execute": "stop" }))?;
                let shot = hands.dump("game-pressed");
                qmp.execute(&serde_json::json!({ "execute": "cont" }))?;
                shot?;
            }
            match &page {
                Some(presses) => by_the_page(&hands, &mut qmp, presses)?,
                None => hands.play(&mut qmp, &[rp_shell::Input::PenUp { x, y }])?,
            }
            if render {
                rendered.set(demo_frames(&hands, &mut qmp, &demo_frames_dir(root))?);
            }
            if rec {
                // The map playing with its demo recording (R570: the
                // port's `record` at the client's first live frame), a
                // while of play, then Power held 3 s as the user leaves.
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
            if swap && round == 1 {
                until_log(&hands, 120, "the game held open", &|l| {
                    l.contains("probe: held open")
                })?;
                *seen.borrow_mut() = swap_card(root, &hands, 2, true, true)?;
                *seen.borrow_mut() = swap_card(root, &hands, 2, false, false)?;
            }
            if matches!(which, Which::Ce { window: true, .. }) {
                *seen.borrow_mut() = window_used(&hands, &mut qmp)?;
            }
            if let Which::Old(old) = which {
                *seen.borrow_mut() = old.watched(&hands, &mut qmp, round)?;
            }
            if matches!(which, Which::Hang) {
                *seen.borrow_mut() = answer_question(&hands, &mut qmp)?;
            }
            // The game's run: the run log says when Game Mode is out.
            let mut out = false;
            for s in 0..round_secs {
                hands.hold(1000)?;
                let log = ram_log(root, hands.wsl)?;
                out = log.matches("game: Game Mode out").count() >= round;
                let started = log.matches("game: ").count() > games_before;
                *seen.borrow_mut() = log;
                if out {
                    break;
                }
                if !started && s >= 120 {
                    let _ = hands.dump("game-not-started");
                    return Err(format!(
                        "game: round {round}: Half-Life's press started nothing in 120 s (no new `game: ` line; the screen in apps-game-not-started.ppm):\n{}",
                        seen.borrow()
                    ));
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
            let (far, step) = same_screen_differ(&after, &before);
            // (the Games page is the one after it, its picture the last scene)
            if far > CORNER_PX && page.is_none() {
                return Err(format!(
                    "game: the screen after game {round} differs from the one before in {far} pixels below the bar ({step} more one RGB565 step apart) (target/emulator/apps-game-up.ppm, apps-game-after.ppm)"
                ));
            }
            if rec {
                shots.borrow_mut().push(("after-game".into(), after));
            }
        }
        if taped {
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
    // M7b: the radio and the emulator's headset on the BTUART
    let mut extra: Vec<String> = if headset {
        let mut a = super::wm_cpld_table_args_radios(false, false);
        a.extend(["-chardev", "x51v-brf6150,id=bt", "-serial", "chardev:bt"].map(String::from));
        a
    } else {
        Vec::new()
    };
    // (an old program of the in the PC's time: counted time leaves QEMU's
    // monitor unanswered while a program is busy, so no picture and no log of
    // it came, 2026-12-28)
    if matches!(which, Which::Old(_)) {
        // A monitor of its own for who watches the run: the check's takes one
        // caller at a time, and a second one ended a run (2026-12-28).
        let watch = format!(
            "socket,id=watch,host=127.0.0.1,port={},server=on,wait=off",
            monitor_port() + 2
        );
        extra.extend(["-chardev", &watch, "-mon", "chardev=watch"].map(String::from));
    } else {
        // (a sleep's end must not wait for this PC's clock: with `sleep=off` the
        // image's time jumps to it, so a late wake is the image's own)
        let icount = match which {
            Which::CeThreads => "shift=0,sleep=off",
            _ => "shift=0",
        };
        extra.extend(["-icount", icount].map(String::from));
    }
    // R788: a CF card beside the SD card (FAT, the loader attaches it for
    // its card log): the swap file goes on it
    let cf = matches!(which, Which::Probe { cf: true, .. } | Which::Swap);
    if cf {
        let img = scratch(root, "game-cf.img")?;
        super::card::cardlog_card(&img, b"the CF card", 0)?;
        extra.extend([
            "-drive".to_string(),
            super::card::drive_arg(root, "ide", &img)?,
        ]);
    }
    if let Which::Old(old) = which
        && old_on_cf().is_some()
    {
        let (_, bytes) = which.file_and_card(root, &release)?;
        let mut disk = Disk(rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: (bytes / 512) as u32,
            sectors_per_cluster: 8,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        }));
        let mut scratch_room = vec![0u8; 32 * 1024];
        let mut vol = rp_fat::AnyVolume::mount(&mut disk, rp_fat::format::PARTITION_START)
            .map_err(|e| format!("game: the CF card: {}", e.name()))?;
        for (name, path) in &old.files() {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            vol.put(name, &bytes, &mut scratch_room)
                .map_err(|e| format!("game: {name} onto the CF card: {}", e.name()))?;
        }
        let img = scratch(root, "game-cf.img")?;
        std::fs::write(&img, &disk.0).map_err(|e| format!("{}: {e}", img.display()))?;
        std::fs::write(img.with_extension("before"), &disk.0).map_err(|e| e.to_string())?;
        extra.extend([
            "-drive".to_string(),
            super::card::drive_arg(root, "ide", &img)?,
        ]);
    }
    if render {
        extra.extend(["-d", "guest_errors"].map(String::from));
    }
    let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
    let mut input = rp_loadproto::control_frame(&format!("name {NAME}"));
    input.extend(rp_loadproto::frame(&payload));
    boot(
        root,
        &Boot {
            image: &loader,
            marker: if which.old_programs() {
                "OS: starting from the card"
            } else {
                LOADER_MARKER
            },
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            // A render reports the 2700G model's refusals (a TA scene
            // refused never says done: the first renders' blank frames).
            extra: &extra,
            input: (!which.old_programs()).then_some((&input, rp_today::MARKER)),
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
    if which.old_programs() {
        saves_asked(&log, rounds)?;
        given_back(&log, !matches!(which, Which::Old(_)))?;
    }
    if matches!(which, Which::Old(_)) {
        for l in log.lines() {
            if l.contains("ce: ") || l.contains("game: ") || l.contains("old program") {
                eprintln!("    {}", l.trim());
            }
        }
        return Ok((log.clone(), 0));
    }
    if matches!(which, Which::Ce { window: true, .. }) {
        return window_ran(&log).map(|()| (log.clone(), 0));
    }
    if matches!(which, Which::Ce { crash: true, .. }) {
        // (the address it wrote, by code in its own pages)
        for l in [
            want("hello from a Windows CE program")?,
            want("game: Half-Life faulted at 0x00000004 (pc 0x0001")?,
        ] {
            eprintln!("    {}", l.trim());
        }
        ce_saved(&sd, true, 1, &log)?;
        return Ok((log.clone(), rendered.get()));
    }
    let read = want("game: Half-Life read in")?;
    let kernel = want("kernel: map live")?;
    // `--rec` leaves by Power held (R570): the game asked, and closing
    // itself.
    let end_line = if rec {
        "game: Half-Life ended by Power held 3 s: it closed itself when asked, report "
    } else if matches!(which, Which::Hang) {
        "game: Half-Life closed: it had stopped answering"
    } else {
        "game: Half-Life ended: report "
    };
    let ended = want(end_line)?;
    let costs = want("game: Game Mode out")?;
    // R995: where the frozen shell's whole pages lie, MiB by MiB
    for l in log.lines().filter(|l| l.contains("game: R995")) {
        eprintln!("    {}", l.trim());
    }
    // The game's own lines through `SYS_LOG` (ports/game-probe LOG_LINE;
    // the runner's banner).
    let logged = want(match which {
        Which::Probe { .. } | Which::Swap | Which::Hang => "probe: the run log takes a game's line",
        Which::Ce { .. } | Which::Old(_) => "hello from a Windows CE program",
        Which::CeThreads => "rp-wmthreads: 5000 round trips",
        Which::Runner { .. } => XASH_BANNER,
    })?;
    // What only an old program's host may ask, asked by a game that is none:
    // the OS without old programs refuses it all.
    if matches!(which, Which::Probe { .. } | Which::Swap) {
        let said = want(if which.old_programs() {
            "probe: every old-program call refused but the first"
        } else {
            "probe: every old-program call refused, the first too"
        })?;
        eprintln!("    {}", said.trim());
    }
    // Game Mode's full tier (O4c-6c): the swap file made at the first game
    // (a fresh card) and kept by the shell for the second, the store out and
    // back both times, the card started again after each and the second
    // game read through it.
    // With no CF card there is none (R1272: a game's swap stays off the SD
    // card), and each game must say the shell stayed in RAM instead.
    let made = if cf {
        want("game: Game Mode's swap file made at block")?
    } else {
        want("game: no card for Game Mode's swap file (on SD: false): the shell stays in RAM")?
    };
    if cf && !made.contains("on the CF card") {
        return Err(format!(
            "game: the swap file wasn't made on the CF card: {}",
            made.trim()
        ));
    }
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
    // ADR-0043's costs: the load, the pages, a call
    for l in log
        .lines()
        .filter(|l| l.contains("ce: ") || l.contains("hello: ") || l.contains("BENCH "))
    {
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
    let used = |l: &&str| store_frames(l).is_some_and(|n| n > 0);
    let kept = |l: &&str| l.contains("full tier not used: no swap file");
    if !cf && (tiers.len() != rounds || !tiers.iter().all(kept)) {
        return Err(format!(
            "game: with no CF card the shell didn't stay in RAM for each of the {rounds} games:{log}"
        ));
    }
    if cf && (tiers.len() != rounds || !tiers.iter().all(used)) {
        return Err(format!(
            "game: the full tier didn't go out and back for each of the {rounds} games:{log}"
        ));
    }
    // (on the CF card the SD card isn't the tier's: started again only if
    // the game held it)
    if restarts != rounds && !cf {
        return Err(format!(
            "game: the card wasn't started again after each game ({restarts} of {rounds})"
        ));
    }
    if swap_opens != usize::from(cf) {
        return Err(format!(
            "game: the swap file was made or opened {swap_opens} times (once with a CF card, never without)"
        ));
    }
    // Half-Life's own icon on the desktop when its files were given, the
    // generic one said when not (2026-12-04).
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
    // (closed by the person: it reported nothing)
    if matches!(which, Which::Hang) {
        return Ok((log, 0));
    }
    // (the personality's program answers 0x600D and its failed checks)
    let good = if matches!(which, Which::Ce { .. } | Which::CeThreads) {
        "0x600d0000"
    } else {
        "0x0"
    };
    let report_lines = log
        .lines()
        .filter(|l| l.contains(&format!("{end_line}{good} ")))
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
        Some(0) if !matches!(which, Which::Ce { .. } | Which::CeThreads) => {}
        // (its WinMain's answer: 0x600D, and how many checks failed)
        Some(0x600D_0000) if matches!(which, Which::Ce { .. } | Which::CeThreads) => {}
        Some(code) if matches!(which, Which::Ce { .. } | Which::CeThreads) => {
            return Err(format!("game: the CE program ended with {code:#x}:{log}"));
        }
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
    if matches!(which, Which::Ce { .. }) {
        ce_saved(&sd, false, rounds, &log)?;
    }
    if matches!(which, Which::CeThreads) {
        ce_threads_saved(&sd, rounds)?;
    }
    Ok((log, rendered.get()))
}

/// Where a rendered demo's frames go (one file each, `NNNNN.f`).
const DEMO_FRAMES: &str = "demo-frames";

fn demo_frames_dir(root: &Path) -> PathBuf {
    super::slice_dir(root.join("target").join("capture").join(DEMO_FRAMES))
}

/// R620: the first frame a slice reads (`-rpdemofrom`), told to the
/// slice's process by the parent; 1 for a whole render.
const SLICE_FROM_ENV: &str = "RETROPANE_DEMO_FROM";

/// R570 (b): the demo playing (`-rpdemoshots`): after each frame the game
/// logs `rp-demoshot: N` and waits for a key; the screen is read (QEMU's
/// screendump, as the panel shows it), kept, and the key pressed. Until
/// `rp-demoshot: end`. The frames read.
/// Frames of one colour in a row from the demo's start that stop a render
/// (a second of the demo at its 1/30 s step).
const FLAT_STOP: usize = 30;

fn demo_frames(hands: &Hands, qmp: &mut crate::screen::Qmp, dir: &Path) -> Result<usize, String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // A slice's frames are numbered as the whole demo's (R620).
    let first = std::env::var(SLICE_FROM_ENV)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&f| f >= 1)
        .unwrap_or(1);
    let mut n = first - 1;
    let mut since = Instant::now();
    let mut pressed = Instant::now();
    let mut again = 0u32;
    let mut flat = 0usize;
    let started = Instant::now();
    // R620: the key is pressed and left down until the game shows it took
    // it (the next frame's line, or the end); the game acts on the press
    // (in_rp.c's wait) and drains the release with the next frame's
    // leftovers, so no fixed hold. Where the time goes, said with the
    // counts: waiting for the game, reading the screen, keeping the frame.
    let mut down = false;
    let (mut t_game, mut t_screen, mut t_keep) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut t_mark = Instant::now();
    loop {
        let log = ram_log(hands.root, hands.wsl)?;
        let last = log
            .lines()
            .rev()
            .find_map(|l| l.split("rp-demoshot: ").nth(1).map(str::trim))
            .filter(|w| w.starts_with("end") || w.parse::<usize>().is_ok());
        let moved = last.is_some_and(|w| w.starts_with("end") || w.parse::<usize>() == Ok(n + 1));
        if moved && down {
            qmp.key("ret", false)?;
            down = false;
        }
        match last {
            Some(w) if w.starts_with("end") => {
                eprintln!(
                    "    demo: {n} frames read in {:.0} s ({w}; waiting for the game {:.0} s, reading the screen {:.0} s, keeping the frames {:.0} s)",
                    started.elapsed().as_secs_f32(),
                    t_game.as_secs_f32(),
                    t_screen.as_secs_f32(),
                    t_keep.as_secs_f32()
                );
                return Ok(n + 1 - first);
            }
            Some(w) if w.parse::<usize>() == Ok(n + 1) => {
                t_game += t_mark.elapsed();
                let t0 = Instant::now();
                let rgb = hands.dump_now("demo")?;
                // R620's lead: the texture memory at frame N (the 2700G's
                // memory at CS3, its texture part as the runner lays it)
                // beside LegacySync's own (`LEGACYSYNC_TEXDUMP`)
                if std::env::var("RETROPANE_DEMO_TEXDUMP")
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    == Some(n + 1)
                {
                    let tex = guest_ram(hands.root, hands.wsl, 0x0C80_0000, 0x70_0000, "demo-tex")?;
                    let to = hands
                        .root
                        .join("target")
                        .join("capture")
                        .join(format!("tex-emu-{}.bin", n + 1));
                    std::fs::write(&to, &tex[..0x70_0000])
                        .map_err(|e| format!("{}: {e}", to.display()))?;
                }
                t_screen += t0.elapsed();
                let t0 = Instant::now();
                if rgb.len() != rp_today::W * rp_today::H * 3 {
                    return Err(format!(
                        "demo: the screen read was {} bytes, not {} x {}",
                        rgb.len(),
                        rp_today::W,
                        rp_today::H
                    ));
                }
                n += 1;
                // A frame of one colour is a frame the 3D core never drew
                // (the first renders, 2026-12-07: every frame flat, the
                // TA hung): a whole second of them stops the render, never
                // a blank video (a demo may open on a dark frame or two).
                if n + 1 - first <= FLAT_STOP
                    && rgb.as_chunks::<3>().0.iter().all(|p| *p == rgb[..3])
                {
                    flat += 1;
                    if flat == FLAT_STOP {
                        return Err(format!(
                            "demo: frames 1 to {FLAT_STOP} each one colour: the game draws nothing in the emulator:{log}"
                        ));
                    }
                }
                let f = dir.join(format!("{n:05}.f"));
                std::fs::write(&f, pack_frame(&rgb))
                    .map_err(|e| format!("{}: {e}", f.display()))?;
                // R626: the frame's light state beside it (`rp-demostate`),
                // so a slice's first frames can be set against slice 0's
                let tag = format!("rp-demostate: {n} ");
                if let Some(line) = log.lines().rev().find(|l| l.contains(&tag)) {
                    use std::io::Write as _;
                    let _ = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(dir.join("state.txt"))
                        .and_then(|mut o| writeln!(o, "{}", line.trim()));
                }
                if n.is_multiple_of(300) {
                    eprintln!(
                        "    demo: {n} frames ({:.0} s; waiting for the game {:.0} s, reading the screen {:.0} s, keeping the frames {:.0} s)",
                        started.elapsed().as_secs_f32(),
                        t_game.as_secs_f32(),
                        t_screen.as_secs_f32(),
                        t_keep.as_secs_f32()
                    );
                }
                t_keep += t0.elapsed();
                // Down until the game shows it took it (above): never let
                // go before the pad's scan saw it (the first try,
                // 2026-12-07, pressed and let go at once: no frame 2).
                qmp.key("ret", true)?;
                down = true;
                t_mark = Instant::now();
                since = Instant::now();
                pressed = Instant::now();
                continue;
            }
            _ => {}
        }
        // A press the keypad missed (none in the checks' runs, but a
        // 2,000-frame demo never stalls on one): pressed again; the game
        // clears a late one before its next wait.
        if n >= first && pressed.elapsed() > Duration::from_secs(8) {
            again += 1;
            eprintln!(
                "    demo: frame {} not drawn 8 s after the key: pressed again ({again})",
                n + 1
            );
            if down {
                qmp.key("ret", false)?;
            }
            press_ret(qmp)?;
            qmp.key("ret", true)?;
            down = true;
            pressed = Instant::now();
        }
        // The map's load before the first (and a slice's frames played
        // undrawn before its own, R620: a second each at most); a frame
        // after that.
        let limit = if n + 1 == first {
            u64::from(XASH_LIMIT) + first as u64
        } else {
            120
        };
        if since.elapsed() > Duration::from_secs(limit) {
            return Err(format!(
                "demo: no frame {} in {limit} s (last line {last:?}{}):{log}",
                n + 1,
                if log.contains("[run log full") {
                    "; the run log filled and its newest lines aren't there: an image before R615's tail?"
                } else {
                    ""
                }
            ));
        }
        poll_pause(Duration::from_millis(3));
    }
}

/// The key a demo frame waits for, held 120 ms (`apps::press_key`'s).
fn press_ret(qmp: &mut crate::screen::Qmp) -> Result<(), String> {
    qmp.key("ret", true)?;
    poll_pause(Duration::from_millis(120));
    qmp.key("ret", false)
}

/// A screen kept small: LegacySync's own packing (one copy for both).
pub(crate) fn pack_frame(rgb: &[u8]) -> Vec<u8> {
    rp_legacysync::game::pack_frame(rgb)
}

/// [`pack_frame`] undone.
pub(crate) fn unpack_frame(packed: &[u8]) -> Result<Vec<u8>, String> {
    rp_legacysync::game::unpack_frame(packed)
}

/// `cargo xtask rec-video <recording.rpcap> [--dems <folder>] [--out
/// <video.avi or .mp4>] [--fps <n>]` (R570 (b), recording to be
/// made whole): the recording made a video with each game's
/// span played, not held. Each `GAME` mark names its demo (`<name>.dem`,
/// `<name>-1.dem` and on, from the card's `rp-xash/game/valve`, found in
/// `dems`, the recording's own folder unless told); each is played in the
/// emulator through this X51v image frame by frame ([`demo_frames`]) and
/// LegacySync puts its frames in at the mark.
pub fn rec_video(
    root: &Path,
    modules: &[(String, Vec<u8>)],
    rpcap: &Path,
    dems: &Path,
    out: &Path,
    fps: u32,
) -> Result<(), String> {
    let file = std::fs::read(rpcap).map_err(|e| format!("{}: {e}", rpcap.display()))?;
    let games = rp_legacysync::capture::games(&file)?;
    eprintln!(
        "    rec-video: {} game span(s) in {}",
        games.len(),
        rpcap.display()
    );
    let mut spans: Vec<(String, PathBuf, usize)> = Vec::new();
    for (k, (t, name)) in games.iter().enumerate() {
        let mut parts = Vec::new();
        let mut part = 0;
        loop {
            let file_name = if part == 0 {
                format!("{name}.dem")
            } else {
                format!("{name}-{part}.dem")
            };
            let Ok(bytes) = std::fs::read(dems.join(&file_name)) else {
                break;
            };
            parts.push((
                format!("{}/game/valve/{file_name}", crate::xashkit::FOLDER),
                bytes,
            ));
            part += 1;
        }
        if parts.is_empty() {
            eprintln!(
                "    rec-video: the game at {t} ms: no {name}.dem in {}: its span holds the screen before it",
                dems.display()
            );
            continue;
        }
        eprintln!(
            "    rec-video: the game at {t} ms: {} part(s) of {name}, played in the emulator frame by frame",
            parts.len()
        );
        let play: f64 = parts
            .iter()
            .map(|(_, bytes)| demo_play_seconds(bytes))
            .sum::<Option<f64>>()
            .ok_or_else(|| format!("rec-video: {name}: a part is not an Xash demo"))?;
        let kept = root
            .join("target")
            .join("capture")
            .join(format!("{DEMO_FRAMES}-{k}"));
        let n = render_split(root, modules, name, parts, play, &kept)?;
        // every second of the demo's play is 30 frames (the port's clock
        // steps 1/30 s a frame, sys_rp.c); os-0012's first render gave
        // 685 for 61.6 s, the first map rushed through
        check_span_frames(name, n, play)?;
        spans.push((name.clone(), kept, n));
    }
    let pics = rp_legacysync::capture::new_pics();
    let format = rp_legacysync::capture::Format::for_path(out, 92);
    let video = rp_legacysync::capture::video_as(
        &file,
        None,
        pics,
        fps,
        format,
        &mut |name| {
            let (_, dir, n) = spans.iter().find(|s| s.0 == name)?;
            let dir = dir.clone();
            Some(rp_legacysync::capture::GameSpan {
                frames: *n,
                frame: Box::new(move |k| {
                    let f = dir.join(format!("{:05}.f", k + 1));
                    unpack_frame(&std::fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?)
                }),
                // the emulator plays the game without its sound
                sound: None,
                timed: false,
            })
        },
        &|p| rp_legacysync::recordings::song_file(None, p),
    )?;
    std::fs::write(out, &video).map_err(|e| format!("{}: {e}", out.display()))?;
    eprintln!(
        "    rec-video: {} ({} KB), {} game span(s) played in",
        out.display(),
        video.len() / 1024,
        spans.len()
    );
    Ok(())
}

/// The game time an Xash demo (`IDEM`, protocol 3: `cl_demo.c`) holds:
/// its normal entries' messages read in order, each section between
/// level jumps (`dem_jumptime`) counted to its highest message stamp
/// (the stamps after a level change but before its jump fall below
/// zero: os-0012). The directory's own `playback_time` can't be used:
/// the engine takes it from the server's clock at the stop minus the
/// start, which a level change resets (os-0012's says 23.1 s for 61.6 s of play). `None` for
/// a file that isn't a whole demo.
pub(super) fn demo_play_seconds(d: &[u8]) -> Option<f64> {
    let i32_at =
        |p: usize| -> Option<i32> { Some(i32::from_le_bytes(d.get(p..p + 4)?.try_into().ok()?)) };
    let f32_at =
        |p: usize| -> Option<f32> { Some(f32::from_le_bytes(d.get(p..p + 4)?.try_into().ok()?)) };
    // header: id, protocol, net protocol, host fps (a double), map,
    // comment and game folder (64 each), then the directory's offset
    if d.get(0..4)? != b"IDEM" || i32_at(4)? != 3 {
        return None;
    }
    let dir = usize::try_from(i32_at(12 + 8 + 192)?).ok()?;
    let entries = usize::try_from(i32_at(dir)?).ok()?;
    let mut total = 0.0f64;
    for e in 0..entries.min(64) {
        // entry: type, playback time, frames, offset, length, flags, text
        let at = dir + 4 + e * 88;
        if i32_at(at)? != 1 {
            continue; // the startup entry takes no time
        }
        let start = usize::try_from(i32_at(at + 12)?).ok()?;
        let end = start.checked_add(usize::try_from(i32_at(at + 16)?).ok()?)?;
        let (mut p, mut last) = (start, 0.0f64);
        while p < end {
            let cmd = *d.get(p)?;
            p += 1;
            if cmd == 0 {
                continue; // a no-op the reader skips
            }
            let stamp = f64::from(f32_at(p)?);
            p += 4;
            match cmd {
                // a network message: seven sequence words, its length, it
                1 | 2 => {
                    let len = usize::try_from(i32_at(p + 28)?).ok()?;
                    p += 32 + len;
                    last = last.max(stamp);
                }
                3 => {
                    total += last;
                    last = 0.0;
                }
                4 => p += 4 + usize::try_from(i32_at(p)?).ok()?,
                5 => {
                    let bytes = u16::from_le_bytes(d.get(p + 8..p + 10)?.try_into().ok()?);
                    p += 10 + usize::from(bytes);
                }
                6 => break,
                _ => return None,
            }
        }
        total += last;
    }
    Some(total)
}

/// A game span's frames against its demo's play time at 30 frames a
/// second: one second and 3% of slack (the frames before the first
/// message, a level's load), never fewer.
fn check_span_frames(name: &str, frames: usize, play: f64) -> Result<(), String> {
    let want = play * 30.0;
    let got = frames as f64;
    if got < want * 0.97 - 30.0 || got > want * 1.03 + 30.0 {
        return Err(format!(
            "rec-video: {name}: {frames} frames for the demo's {play:.1} s of play (want about {want:.0} at 30 a second)"
        ));
    }
    eprintln!(
        "    rec-video: {name}: {frames} frames for the demo's {play:.1} s of play (30 a second)"
    );
    Ok(())
}

/// One demo (its parts, card path and bytes) played in the emulator for
/// its frames ([`demo_frames`]): the frames read.
fn render_demo(
    root: &Path,
    modules: &[(String, Vec<u8>)],
    name: &str,
    parts: Vec<(String, Vec<u8>)>,
) -> Result<usize, String> {
    let game = own_files().ok_or_else(|| {
        format!(
            "rec-video: set {} to the folder that holds the game's `valve`, or copy it to {}",
            super::XASH_GAME_ENV,
            super::XASH_GAME_COPY
        )
    })?;
    // The CPU feeds the TA (`-rpnochain`): the emulator doesn't carry the
    // PXA27x's DMA chain into the 2700G (docs/hw/emulator.md, R340), so
    // every chained frame ended "the TA never said done" and drew nothing
    // (the first renders, 2026-12-07: every frame one flat colour). The
    // pictures are the same either way; a frame's time doesn't matter here.
    // `-rpquiet`: the 2700G's report a minute apart, not every 5 s. The
    // harness sees each frame by its `rp-demoshot: N` line, and Game Mode
    // holds the log off the card, so the 64 KiB log and the 128 KiB ring
    // past it are all a render has: os-0012's second render (1,848 frames
    // at 1/30 s) filled them at frame 1,845 with the report's ~70 bytes a
    // frame, and the harness lost the frames' lines.
    let mut folder = crate::xashkit::os_card(
        root,
        modules,
        &game,
        &format!(
            "-rpnochain {}-rpdemoshots {name}",
            // R615's check: `RETROPANE_REC_LOUD=1` leaves the reports at
            // 5 s and adds the engine's developer lines (`-dev 2`), so a
            // render of a minute's play overflows the log and its frames
            // are seen only through the card log's tail (the reports
            // alone fitted: 113,163 of the ring's 131,072 bytes)
            if std::env::var_os("RETROPANE_REC_LOUD").is_some() {
                "-dev 2 "
            } else {
                "-rpquiet "
            }
        ),
    )?;
    folder.extend(parts);
    folder.sort();
    run_card(root, folder, &game, name)
}

/// A demo's card (as [`render_demo`] lays it out) played for its frames.
fn run_card(
    root: &Path,
    folder: Vec<(String, Vec<u8>)>,
    game: &Path,
    name: &str,
) -> Result<usize, String> {
    let mut valve = Vec::new();
    files_under(&game.join("valve"), "Ports/valve/", &mut valve);
    let (log, n) = check(
        root,
        &Which::Runner {
            folder,
            valve,
            rec: false,
            render: true,
            headset: false,
        },
        1,
        XASH_LIMIT + 300,
        // No end of the run's own: the demo's length decides (a minute of
        // play, 1,800 frames, about a second each).
        u64::from(XASH_LIMIT) + 6 * 3600,
    )?;
    if n == 0 {
        return Err(format!("rec-video: {name} gave no frames:{log}"));
    }
    Ok(n)
}

/// R624: a tape read through: its command line (which must carry the
/// hand-over's `-rpdemo`), then every record a known call with a whole
/// answer to the end. What it held, for the log.
fn tape_calls(t: &[u8]) -> Result<String, String> {
    use rp_port::tape::{Call, Replay};
    let mut r = Replay::new(t).ok_or("no tape header")?;
    let words: Vec<String> = r
        .args()
        .ok_or("no command line first")?
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    if !words.iter().any(|w| w == "-rpdemo") {
        return Err(format!("its command line has no -rpdemo: {words:?}"));
    }
    let (mut times, mut polls, mut events, mut other) = (0u64, 0u64, 0u64, 0u64);
    while let Some((c, event)) = r.next_any() {
        match c {
            Call::Time => times += 1,
            Call::Poll => {
                polls += 1;
                events += u64::from(event);
            }
            _ => other += 1,
        }
    }
    if !r.done() {
        return Err(format!("a damaged record at {:?}", r.left()));
    }
    Ok(format!(
        "{} words, {times} clock reads, {polls} polls ({events} events), {other} other calls",
        words.len()
    ))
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
        // R624: the game's inputs taped beside its demo, whole
        "tape: R624: the program's inputs taped into",
        " bytes, kept",
    ] {
        if !log.contains(want) {
            return Err(format!("game --rec: no `{want}` in the run log:{log}"));
        }
    }
    for l in log.lines().filter(|l| {
        l.contains("recorder:")
            || l.contains("Game Mode: ")
            || l.contains("in_rp: the OS asks")
            || l.contains("tape: R624")
    }) {
        eprintln!("    {}", l.trim());
    }
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("game --rec: the card image: {}", e.name()))?;
    // Every `.dem` on the card, wherever the engine put it.
    let mut dirs = vec![String::new()];
    let mut dems = Vec::new();
    let mut tapes = Vec::new();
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
            } else if n.to_ascii_lowercase().ends_with(".rpin") {
                tapes.push(path);
            }
        }
    }
    // R624: one tape, its command line first (with the hand-over's
    // `-rpdemo`), read to its end as whole records of the calls.
    let [tape] = &tapes[..] else {
        return Err(format!(
            "game --rec: {} tapes on the card, not one: {tapes:?}",
            tapes.len()
        ));
    };
    let mut tb = Vec::new();
    vol.read_range(tape, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
        tb.extend_from_slice(b)
    })
    .map_err(|e| format!("game --rec: {tape}: {}", e.name()))?;
    let calls = tape_calls(&tb).map_err(|e| format!("game --rec: {tape}: {e}"))?;
    eprintln!("    game --rec: {tape}: {} bytes, {calls}", tb.len());
    let kept_dir = root.join("target").join("capture");
    std::fs::create_dir_all(&kept_dir).map_err(|e| format!("{}: {e}", kept_dir.display()))?;
    std::fs::write(kept_dir.join(tape.rsplit('/').next().unwrap_or(tape)), &tb)
        .map_err(|e| e.to_string())?;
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
    // Under its card name too: the recording's `GAME` mark names it, so
    // `cargo xtask rec-video target/capture/emu-game-rec.rpcap` finds it.
    let card_name = dem.rsplit('/').next().unwrap_or(dem);
    std::fs::write(kept.join(card_name), &bytes).map_err(|e| e.to_string())?;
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

#[cfg(test)]
mod tests {
    use super::{
        BAR, check_span_frames, demo_play_seconds, pack_frame, same_screen_differ, unpack_frame,
    };

    /// An Xash demo as `cl_demo.c` writes one: a startup entry, then a
    /// normal entry whose messages are stamped by `stamps`, a level jump
    /// (`dem_jumptime`) wherever a stamp is `None`, and a user command and
    /// user data between them; the directory's own time `dir_time`.
    fn demo(stamps: &[Option<f32>], dir_time: f32) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(b"IDEM");
        d.extend_from_slice(&3i32.to_le_bytes());
        d.extend_from_slice(&49i32.to_le_bytes());
        d.extend_from_slice(&100f64.to_le_bytes());
        d.extend_from_slice(&[0u8; 192]);
        d.extend_from_slice(&0i32.to_le_bytes()); // the directory, later
        let msg = |d: &mut Vec<u8>, cmd: u8, t: f32| {
            d.push(cmd);
            d.extend_from_slice(&t.to_le_bytes());
            d.extend_from_slice(&[7u8; 28]);
            d.extend_from_slice(&3i32.to_le_bytes());
            d.extend_from_slice(b"abc");
        };
        let s0 = d.len();
        msg(&mut d, 1, 0.0);
        d.push(6);
        d.extend_from_slice(&0f32.to_le_bytes());
        let s1 = d.len();
        for s in stamps {
            match s {
                Some(t) => {
                    msg(&mut d, 2, *t);
                    d.push(0); // a no-op
                    d.push(5); // a user command: sequence, number, 2 bytes
                    d.extend_from_slice(&t.to_le_bytes());
                    d.extend_from_slice(&[1u8; 8]);
                    d.extend_from_slice(&2u16.to_le_bytes());
                    d.extend_from_slice(&[9, 9]);
                    d.push(4); // user data: 1 byte
                    d.extend_from_slice(&t.to_le_bytes());
                    d.extend_from_slice(&1i32.to_le_bytes());
                    d.push(8);
                }
                None => {
                    d.push(3);
                    d.extend_from_slice(&0f32.to_le_bytes());
                }
            }
        }
        d.push(6);
        d.extend_from_slice(&0f32.to_le_bytes());
        let dir = d.len();
        d.extend_from_slice(&2i32.to_le_bytes());
        for (kind, t, start, end) in [(0i32, 0f32, s0, s1), (1, dir_time, s1, dir)] {
            d.extend_from_slice(&kind.to_le_bytes());
            d.extend_from_slice(&t.to_le_bytes());
            d.extend_from_slice(&0i32.to_le_bytes());
            d.extend_from_slice(&(start as i32).to_le_bytes());
            d.extend_from_slice(&((end - start) as i32).to_le_bytes());
            d.extend_from_slice(&0i32.to_le_bytes());
            d.extend_from_slice(&[0u8; 64]);
        }
        d[212..216].copy_from_slice(&(dir as i32).to_le_bytes());
        d
    }

    /// A demo's play time is its sections' last stamps summed across a
    /// level jump (os-0012's shape: 38.4 s, a jump, 23.2 s; the stamps
    /// after the change but before the jump are below the section's
    /// start), never the directory's time (23.1 s there); a span of
    /// frames must cover it at 30 a second: os-0012's first render (685
    /// frames for 61.6 s) fails, 1,848 passes; something not a demo is
    /// `None`.
    #[test]
    fn a_demo_s_play_is_its_maps_summed_and_the_span_must_cover_it() {
        let os0012 = demo(
            &[
                Some(0.0),
                Some(20.0),
                Some(38.4),
                Some(-0.1),
                None,
                Some(0.0),
                Some(23.2),
            ],
            23.1,
        );
        let play = demo_play_seconds(&os0012).unwrap();
        assert!((play - 61.6).abs() < 0.01, "{play}");
        assert!(check_span_frames("os-0012", 685, play).is_err());
        assert!(check_span_frames("os-0012", 1848, play).is_ok());
        assert!(check_span_frames("os-0012", 1848 * 2, play).is_err());
        let one = demo(&[Some(0.0), Some(10.0)], 10.0);
        assert!((demo_play_seconds(&one).unwrap() - 10.0).abs() < 1e-6);
        assert_eq!(demo_play_seconds(b"HLDEMO\0\0 not ours"), None);
        let mut cut = os0012.clone();
        cut.truncate(300);
        assert_eq!(demo_play_seconds(&cut), None);
    }

    /// The same screen by another path: one RGB565 step apart (red and
    /// blue 8 levels, green 4, as the screendump widens them) counts as
    /// the same, two steps in any channel doesn't, either way round; the
    /// top bar (the clock) is never compared; equal screens are 0 and 0.
    #[test]
    fn a_screen_one_step_apart_is_the_same_screen_two_is_not() {
        let (w, h) = (rp_today::W, rp_today::H);
        let base = vec![0x40u8; w * h * 3];
        assert_eq!(same_screen_differ(&base, &base), (0, 0));
        let at = |x: usize, y: usize| 3 * (y * w + x);
        let mut got = base.clone();
        // In the bar: not compared, however far.
        got[at(5, BAR - 1)] = 0xFF;
        // One step: red +8, green -4, blue +8 (three pixels).
        got[at(0, BAR)] += 8;
        got[at(1, BAR) + 1] -= 4;
        got[at(2, h - 1) + 2] += 8;
        // Two steps: green +8; red -16; both ways round (two pixels).
        got[at(3, 300) + 1] += 8;
        got[at(4, 300)] -= 16;
        assert_eq!(same_screen_differ(&got, &base), (2, 3));
        assert_eq!(same_screen_differ(&base, &got), (2, 3));
    }

    /// A screen-sized frame kept and read back is the screendump's own
    /// pixels: each channel's top bits (5-6-5) kept and widened again as
    /// the screendump widens them; a cut-short or damaged kept frame is an
    /// error, never a picture.
    #[test]
    fn a_kept_frame_reads_back_as_the_screen_showed_it() {
        let widen = |v: u8, bits: u32| {
            let top = v >> (8 - bits);
            (top << (8 - bits)) | (top >> (2 * bits - 8))
        };
        let (w, h) = (rp_today::W, rp_today::H);
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = ((i % w) as u32, (i / w) as u32);
                [
                    widen((x * 7 + y) as u8, 5),
                    widen((y * 3) as u8, 6),
                    widen((x ^ y) as u8, 5),
                ]
            })
            .collect();
        let kept = pack_frame(&rgb);
        assert!(kept.len() < rgb.len(), "{} bytes kept", kept.len());
        assert_eq!(unpack_frame(&kept).unwrap(), rgb);
        assert!(unpack_frame(&kept[..kept.len() - 1]).is_err());
        let mut bad = kept.clone();
        bad[0] = bad[0].wrapping_add(1);
        assert!(unpack_frame(&bad).is_err());
    }
}

/// R620 (2026-12-08): the emulated X51v draws a frame of the demo in
/// about 0.53 s of one PC core (os-0013's render: 187 of 199 s for 300
/// frames waiting for the game, 12 s the PC's own), and the PC has many.
/// The frames are split into slices, each played by an emulator of its
/// own at once: frames before its slice played at the same 1/30 s step
/// undrawn (`-rpdemofrom`, the renderer off), [`WARM`] frames before it
/// drawn and compared with the slice before (the seam: the same frames
/// must be the same pixels), its own frames read. Our renderer's own
/// pixels still, never a second renderer's.
const WARM: usize = 45;
/// Frames a slice draws at least (fewer slices for a short demo).
const SLICE_MIN: usize = 120;

/// How many emulators at once: the PC's threads less a few for the PC.
fn slice_count(frames: usize) -> usize {
    // `RETROPANE_REC_SLICES=1`: one emulator, the path that never stalled
    // (os-0013's split render stuck two slices at once, cause not found)
    if let Some(n) = std::env::var("RETROPANE_REC_SLICES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
    {
        return n.clamp(1, 20);
    }
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    (frames / SLICE_MIN).clamp(1, threads.saturating_sub(4).clamp(1, 20))
}

/// The slices over `frames` (1-based) for `n` emulators: each one's first
/// frame read (its warm frames first), its own first, and its own last
/// (`usize::MAX`: to the demo's end). A later slice plays the frames
/// before its own first, undrawn, so it is given fewer of its own:
/// costs balanced with an undrawn frame at a fifth of a drawn one (a
/// first guess; the render's lines say each slice's time).
fn slice_bounds(frames: usize, n: usize) -> Vec<(usize, usize, usize)> {
    const SKIP: f64 = 0.2;
    // Slice k from s_k: cost = SKIP * (s_k - 1) + (s_{k+1} - s_k) + WARM;
    // equal costs C: s_{k+1} = s_k (1 - SKIP) + SKIP + C - WARM, solved for
    // C by bisection so the last ends at frames + 1.
    let end = |c: f64| {
        let mut s = 1.0f64;
        for _ in 0..n {
            s = s * (1.0 - SKIP) + SKIP + (c - WARM as f64).max(1.0);
        }
        s
    };
    let (mut lo, mut hi) = (1.0f64, frames as f64 + WARM as f64 + 1.0);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if end(mid) < frames as f64 + 1.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let mut cuts = vec![1usize];
    let mut s = 1.0f64;
    for _ in 0..n {
        s = s * (1.0 - SKIP) + SKIP + (hi - WARM as f64).max(1.0);
        cuts.push((s.round() as usize).clamp(*cuts.last().unwrap_or(&1) + 1, frames + 1));
    }
    (0..n)
        .map(|k| {
            let own = cuts[k];
            let last = if k + 1 == n {
                usize::MAX
            } else {
                cuts[k + 1] - 1
            };
            (own.saturating_sub(WARM).max(1), own, last)
        })
        .collect()
}

fn render_split(
    root: &Path,
    modules: &[(String, Vec<u8>)],
    name: &str,
    parts: Vec<(String, Vec<u8>)>,
    play: f64,
    kept: &Path,
) -> Result<usize, String> {
    let want = (play * 30.0).round() as usize;
    let n = slice_count(want);
    let _ = std::fs::remove_dir_all(kept);
    std::fs::create_dir_all(kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    if n <= 1 {
        let got = render_demo(root, modules, name, parts)?;
        for k in 1..=got {
            let f = format!("{k:05}.f");
            std::fs::rename(demo_frames_dir(root).join(&f), kept.join(&f))
                .map_err(|e| format!("{f}: {e}"))?;
        }
        return Ok(got);
    }
    // The card once, beside the slices; each reads it back.
    let game = own_files().ok_or("rec-video: the game's files aren't on this PC")?;
    let card_dir = root.join("target").join("capture").join("slice-card");
    let _ = std::fs::remove_dir_all(&card_dir);
    let mut folder = crate::xashkit::os_card(
        root,
        modules,
        &game,
        &format!("-rpnochain -rpquiet -rpdemoshots {name}"),
    )?;
    folder.extend(parts);
    for (path, bytes) in &folder {
        let at = card_dir.join(path);
        if let Some(d) = at.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    }
    let bounds = slice_bounds(want, n);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let t0 = Instant::now();
    eprintln!(
        "    rec-video: {name}: about {want} frames in {} slices at once, each its own emulator: {bounds:?}",
        bounds.len()
    );
    // fetched once here, not by every slice at once (R626)
    super::emulator_ready(root)?;
    let logs = root.join("target").join("capture");
    let mut kids = Vec::new();
    for (k, &(from, own, last)) in bounds.iter().enumerate() {
        let log = logs.join(format!("slice-{k}.log"));
        let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let to = if last == usize::MAX { 0 } else { last };
        let child = std::process::Command::new(&exe)
            .args([
                "rec-slice",
                &card_dir.display().to_string(),
                &from.to_string(),
                &to.to_string(),
            ])
            .env(super::SLICE_ENV, k.to_string())
            .env(SLICE_FROM_ENV, from.to_string())
            .stdout(out.try_clone().map_err(|e| e.to_string())?)
            .stderr(out)
            .spawn()
            .map_err(|e| format!("rec-video: slice {k}: {e}"))?;
        kids.push((k, from, own, last, child, log));
    }
    let mut failed = Vec::new();
    for (k, _, _, _, child, log) in &mut kids {
        let ok = child.wait().is_ok_and(|s| s.success());
        if !ok {
            failed.push(format!("slice {k} (its log: {})", log.display()));
        }
        eprintln!(
            "    rec-video: slice {k} done at {:.0} s",
            t0.elapsed().as_secs_f32()
        );
    }
    if !failed.is_empty() {
        return Err(format!("rec-video: {name}: {} failed", failed.join(", ")));
    }
    // Joined: each slice's own frames, the seam checked on the warm ones.
    let dir_of = |k: usize| {
        let base = root.join("target").join("capture").join(DEMO_FRAMES);
        base.join(format!("slice-{k}"))
    };
    let mut total = 0usize;
    for (k, from, own, last, _, _) in &kids {
        let dir = dir_of(*k);
        if *k > 0 {
            // The slice before's own frames are in `kept` by now (moved
            // there as it was joined): R626 found this read its folder,
            // emptied already, so every seam said.
            let prev = kept;
            let (mut same, mut all) = (0, 0);
            // and how far apart the rest are: the most pixels any warm
            // frame differs in, and the last's (R626: byte-exact alone said
            // for frames 99.97% alike)
            let (mut worst, mut last_px) = (0usize, 0usize);
            for f in *from..*own {
                let name_f = format!("{f:05}.f");
                if let (Ok(a), Ok(b)) = (
                    std::fs::read(dir.join(&name_f)),
                    std::fs::read(prev.join(&name_f)),
                ) {
                    all += 1;
                    let last_same = a == b;
                    same += usize::from(last_same);
                    last_px = if last_same {
                        0
                    } else {
                        match (unpack_frame(&a), unpack_frame(&b)) {
                            (Ok(a), Ok(b)) => a
                                .as_chunks::<3>()
                                .0
                                .iter()
                                .zip(b.as_chunks::<3>().0)
                                .filter(|(p, q)| p != q)
                                .count(),
                            _ => usize::MAX,
                        }
                    };
                    worst = worst.max(last_px);
                }
            }
            if all == 0 {
                return Err(format!(
                    "rec-video: {name}: seam {k} at frame {own}: no warm frame of slice {k} found beside slice {}'s",
                    k - 1
                ));
            }
            eprintln!(
                "    rec-video: seam {k} at frame {own}: {same} of {all} warm frames the same pixels as slice {}'s; the others {worst} pixels apart at most, the last {last_px}{}",
                k - 1,
                if last_px > 1000 {
                    " (the join may show a step)"
                } else {
                    ""
                }
            );
        }
        let mut f = *own;
        while f <= *last {
            let name_f = format!("{f:05}.f");
            let src = dir.join(&name_f);
            if !src.exists() {
                break;
            }
            std::fs::rename(&src, kept.join(&name_f)).map_err(|e| format!("{name_f}: {e}"))?;
            total = f;
            f += 1;
        }
        if *last != usize::MAX && total != *last {
            return Err(format!(
                "rec-video: {name}: slice {k} gave frames to {total}, not to {last}"
            ));
        }
    }
    eprintln!(
        "    rec-video: {name}: {total} frames in {:.0} s from {} emulators",
        t0.elapsed().as_secs_f32(),
        kids.len()
    );
    Ok(total)
}

/// `cargo xtask rec-slice <card> <from> <to>` (R620, run by `rec-video`
/// for each slice): the card [`render_split`] wrote, its command line given
/// the slice's frames, played in this process's own emulator.
pub fn rec_slice(root: &Path, card_dir: &Path, from: usize, to: usize) -> Result<(), String> {
    let game = own_files().ok_or("rec-slice: the game's files aren't on this PC")?;
    let mut files = Vec::new();
    files_under(card_dir, "", &mut files);
    let args_at = format!("{}/args.txt", crate::xashkit::FOLDER);
    let mut folder = Vec::new();
    let mut name = String::new();
    for (rel, path) in files {
        let mut bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if rel == args_at {
            let line = String::from_utf8_lossy(&bytes).into_owned();
            name = line
                .split_whitespace()
                .skip_while(|w| *w != "-rpdemoshots")
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let line = format!("-rpdemofrom {from} -rpdemoto {to} {line}");
            crate::xashkit::args_fit(&line)?;
            bytes = line.into_bytes();
        }
        folder.push((rel, bytes));
    }
    folder.sort();
    let n = run_card(root, folder, &game, &name)?;
    eprintln!("    rec-slice: frames {from} on: {n} read");
    Ok(())
}

#[test]
fn a_demos_slices_cover_every_frame_once_with_warm_frames_before_each() {
    for frames in [300usize, 2040, 5000] {
        for n in [2usize, 8, 16] {
            let b = slice_bounds(frames, n);
            assert_eq!(b.len(), n);
            assert_eq!(b[0].1, 1);
            for w in b.windows(2) {
                assert_eq!(w[1].1, w[0].2 + 1, "{frames} {n}: {b:?}");
                assert!(w[1].0 <= w[1].1 && w[1].1 - w[1].0 <= WARM);
                assert!(w[1].1 > w[0].1);
            }
            assert_eq!(b[n - 1].2, usize::MAX);
            assert!(b[n - 1].1 <= frames, "{frames} {n}: {b:?}");
        }
    }
}
