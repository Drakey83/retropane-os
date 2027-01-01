//! `cargo xtask emu` / `cargo xtask qemu`: the x51v emulator.
//!
//! Which emulator `emu` uses, in order:
//!
//! 1. `RETROPANE_QEMU=<path>`: that binary. `RETROPANE_QEMU=wsl` forces the WSL build.
//! 2. On Windows, a local build made by `cargo xtask qemu` inside WSL, if present.
//!    This is the fast loop for emulator development.
//! 3. Otherwise the pinned retropane-qemu GitHub release, downloaded on first use,
//!    so contributors never have to build QEMU.
//!
//! `cargo xtask qemu` syncs the retropane-qemu checkout next to this repository
//! (`RETROPANE_QEMU_SRC` overrides) into WSL (`RETROPANE_WSL_DISTRO`, default
//! `Ubuntu`) and builds it there in under a minute.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The recording voice's buffer (in us) on every `-audiodev wav`: the link
/// pushes samples at its own rate (rp-v0.28.0, `i2s-link-clock`) and the
/// host's audio timer takes them when it runs, every ~30 ms on a Windows
/// PC (2026-10-19), so the voice holds a quarter second rather than the
/// default's few periods, and nothing recorded is dropped.
const WAV_VOICE: &str = ",out.buffer-length=250000";

/// Emulator release this checkout is tested against. Bump deliberately.
// rp-v0.40.0 (2026-12-08): the ACX100 bring-up model and RetroPane-AP's
// beacons (emu-wifistart), the BRF6150 chardev and `bt-on` (emu-btstart).
// rp-v0.41.0 (2026-12-09): transmit chains in Windows Mobile's format
// (R627) and RetroPane-AP's JOIN, authentication and association.
// rp-v0.42.0 (2026-12-09): the radio's air, a chardev to a host program
// (xtask's RetroPane-WPA2 in emu/air.rs).
// rp-v0.43.0 (2026-12-09): the BRF6150's inquiry with signal, three
// devices in range and their names (emu-btstart step 7, rp-bt).
// rp-v0.44.0 (2026-12-09): the BRF6150 sleeps by TI's HCILL after
// 200 ms idle once set up (emu-btstart's idle before step 7).
// rp-v0.45.0 (2026-12-09, R649): the radios as the X51v showed them:
// GPIO89 the ACX100's active-high reset, the chip's memory map, received
// frames chained in blocks, the level byte; the BRF6150 silent until its
// reset line is pulsed, Hardware Error 0x06 after 0xFF36.
// rp-v0.46.0 (2026-12-09, ADR-0033 P-S3, P-S4): the BRF6150's connections:
// one link to a keyboard, a game controller (chardev id `btpad`) or an A2DP
// headset; legacy pairing, encryption, L2CAP, SDP, HIDP, echo, an AVDTP
// sink checking every SBC frame (emu-bthid, emu-bta2dp).
// rp-v0.47.0 (2026-12-09, R669): HCILL across a send: the radio never
// sleeps with output pending, a command after its 0x30 calls the sleep
// off, a wake while awake is answered.
// rp-v0.48.0 (2026-12-10, R667): a bonded keyboard (chardev id btbond)
// that pages the host once page scan is on, is authenticated with its kept
// key, opens HID's channels itself and types (emu-today-bt).
// rp-v0.53.0 (2026-12-11, R684): OS timer channels 4-11 by the X51v's rule
// (no P: stop at the match; a channel starts at an OSCRx write after its
// OMCRx write) in place of rp-v0.14.0's table (emu-noise); the BTUART's
// IER UUE/DMAE bits and its transmit DMA request (M7a).
// rp-v0.54.0 (2026-12-15, R718, R790): an XScale LDRD or STRD off an
// 8-byte boundary takes an alignment data abort, as the PXA27x does (the
// class behind os-0031's crash; emu-crash, emu-happy, emu-apps passed on it).
// rp-v0.55.0 (2026-12-22, R834): the BRF6150 model's bonded controller and
// headset at once (chardev id `bthspad`), both calling in, and a headset
// with absolute volume (R804, R812). Written 2026-12-15 (dd5e32d06e) and
// never released, so `emu-today-two-links` met a radio that knew neither
// bond: every authentication failed, and the OS rightly dropped the link.
pub const QEMU_RELEASE: &str = "rp-v0.55.0";
const RELEASE_URL: &str = "https://github.com/Drakey83/retropane-qemu/releases/download";

/// How long an image gets to print its success marker. 60 s since
/// 2026-12-25 (was 20; as R990): with four other sessions' emulators on the
/// PC the loader alone took 17-22 s to say it was ready (551 ms by its own
/// clock, with and without that day's change), and `emu-crash` stopped at
/// another image each run. A hang still ends here; how fast an image starts
/// is judged by its budget, not by this.
const BOOT_TIMEOUT: Duration = Duration::from_secs(60);

/// Must match `rp_hello::MARKER`.
const HELLO_MARKER: &str = "RETROPANE-HELLO-OK";

/// Where `cargo xtask qemu` builds inside WSL.
const WSL_QEMU_DEFAULT: &str = "$HOME/retropane-qemu/build/qemu-system-arm";

/// Whether a run log shows a crash: any of `rp-image`'s crash lines (a
/// fault, a panic, a failed setup step) or the loader's mark for a run
/// that came back crashed (quality audit C38: one test for every check, so
/// a new kind of crash line can't slip past some of them).
fn crashed(log: &str) -> bool {
    CRASH_MARKS.iter().any(|m| log.contains(m))
}

/// What a crash leaves in a run log. Plain substrings: an image's own
/// text must never hold one (P9e's label "DEFAULT" read as a crash,
/// 2026-10-25; [`labels_hold_no_crash_mark`] checks the step tables).
const CRASH_MARKS: [&str; 4] = ["FAULT", "PANIC", "SETUP-FAIL", "[the image crashed"];

#[test]
fn labels_hold_no_crash_mark() {
    use rp_drv_mbx_display::blendtest::{FILTER_STEPS, FILTER2_STEPS};
    for s in FILTER_STEPS.iter().chain(&FILTER2_STEPS) {
        for text in [s.name, s.expect] {
            assert!(!crashed(text), "{text:?} reads as a crash");
        }
    }
}

/// The WSL emulator binary: `RETROPANE_WSL_QEMU` (a fork branch built in
/// its own directory, without replacing the shared build other sessions
/// use), else the pinned release's own build (`cargo xtask qemu-pinned`,
/// R445) when there is one, else `cargo xtask qemu`'s.
fn wsl_qemu() -> String {
    static PICKED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PICKED
        .get_or_init(|| {
            if let Ok(v) = std::env::var("RETROPANE_WSL_QEMU") {
                return v;
            }
            let pinned = wsl_qemu_pinned();
            let built = cfg!(windows)
                && wsl_bash(&format!("test -x {pinned}"))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
            if built {
                pinned
            } else {
                WSL_QEMU_DEFAULT.into()
            }
        })
        .clone()
}

/// Where `cargo xtask qemu-pinned` builds [`QEMU_RELEASE`] in WSL: a folder
/// of its own, holding exactly the tag (R445).
fn wsl_qemu_pinned() -> String {
    format!("$HOME/retropane-qemu-{QEMU_RELEASE}/build/qemu-system-arm")
}

/// Set to show the emulated screen in a window while a check runs (SDL; in
/// WSL through Windows 11's own Linux windows), for a person to watch what
/// the check looks for. Off by default: checks run without a window.
const SHOW_ENV: &str = "RETROPANE_EMU_SHOW";

/// The machine and its display: none, or a window with [`SHOW_ENV`].
fn emu_args() -> &'static str {
    if std::env::var_os(SHOW_ENV).is_some() {
        "-M x51v -display sdl"
    } else {
        "-M x51v -display none"
    }
}

/// The guest's serial port, on a local TCP socket for every platform (item
/// 61: Windows QEMU never read a stdin pipe). QEMU waits for the harness to
/// connect before the guest starts (`wait=on`), so no early output is lost.
fn serial_port() -> u16 {
    monitor_port() - 1
}

// R194: emulator runs remembered by what they ran.
mod drive;
mod memo;
mod mtp;
// R443: the emulator's Windows package checked for every DLL it needs.
mod package;
#[allow(unused_imports)]
pub(crate) use drive::*;
mod card;
#[allow(unused_imports)]
pub(crate) use card::*;
mod usblink;
// The ACX100 model's air: a WPA2 access point in Rust (emu-wifistart).
mod air;
#[allow(unused_imports)]
pub(crate) use usblink::*;
mod audio;
#[allow(unused_imports)]
pub(crate) use audio::*;
mod loader;
#[allow(unused_imports)]
pub(crate) use loader::*;
mod display;
#[allow(unused_imports)]
pub(crate) use display::*;
mod gpu;
#[allow(unused_imports)]
pub(crate) use gpu::*;
mod gpubench;
#[allow(unused_imports)]
pub(crate) use gpubench::*;
mod today;
#[allow(unused_imports)]
pub(crate) use today::*;
mod apps;
pub use apps::apps;
mod videos;
pub use videos::videos;
mod cards_lifted;
pub use cards_lifted::cards_lifted;
mod drivertest;
pub use drivertest::drivertest;
mod game;
pub use game::{
    OldProgram, game, game_ce, game_ce_crash, game_ce_old, game_ce_old_build, game_ce_other,
    game_ce_threads, game_ce_window, game_cf, game_hang, game_swap, game_xash, old_programs_build,
    rec_slice, rec_video,
};
mod happy;
mod switches;
mod usbin;
pub use happy::{btpair, btsound, covers, happy, music_headset, wifijoin};
pub use switches::switches;
pub use usbin::boot_loader_today_usb;
mod radar_loop;
pub use radar_loop::radar_loop;
mod typing;
pub use typing::typing;
mod runout;
pub use runout::runout;
mod still;
pub use still::still;
mod clocksoak;
mod colors8;
mod draws;
mod savings;
pub use clocksoak::clocksoak;
pub use colors8::colors8;
pub use draws::draws;
pub use savings::savings;
mod volts;
pub use volts::volts;
mod wakes;
pub use wakes::wakes;
// (a station and a desk's song over LegacySync's server: Windows alone)
#[cfg(windows)]
mod clock;
#[cfg(windows)]
pub use clock::clock;
mod dark;
mod rings;
mod spots;
pub use dark::dark;
mod buttons;
pub use buttons::{buttons, slow as buttons_slow};
#[cfg(windows)]
mod lyrics;
#[cfg(windows)]
pub use lyrics::{lyrics, lyrics_online};
mod files;
pub use files::{
    files, files_box, files_place, files_row, files_test_folder, files_tool, files_walk,
};
mod press;
pub use press::press;
// (LegacySync's own server runs in it, built on Windows alone)
#[cfg(windows)]
mod legacysync;
#[cfg(windows)]
mod linkspeed;
#[cfg(windows)]
pub use legacysync::legacysync;
#[cfg(windows)]
mod radio;
#[cfg(windows)]
pub use linkspeed::link_speed;
#[cfg(windows)]
mod radiolists;
#[cfg(windows)]
pub use radio::radio;
#[cfg(windows)]
pub use radio::walk as radio_walk;
#[cfg(windows)]
pub use radiolists::radio_lists;
mod rec;
pub use rec::{rec, replay};
mod dock;
pub use dock::boot_loader_dock_clock;
mod perf;
#[allow(unused_imports)]
pub(crate) use perf::*;
mod stacks;
#[allow(unused_imports)]
pub(crate) use stacks::*;
mod radar;
#[allow(unused_imports)]
pub(crate) use radar::*;
mod lists;
mod look;
pub use lists::lists;
#[allow(unused_imports)]
pub(crate) use look::*;
mod gamemode;
pub use gamemode::heap_ratio;
pub use mtp::{boot_loader_mtp, boot_os_cards};

/// Local TCP port for QEMU's monitor (screenshots). `RETROPANE_MONITOR_PORT` overrides.
///
/// Every port a run uses is an offset from this one, inside a block of
/// [`PORT_BLOCK`] this process reserved (`devlock::reserve_ports`): serial
/// one below, QMP one above, the USB chardevs after that. Two `emu` runs at
/// once (two sessions) once shared fixed ports and failed.
fn monitor_port() -> u16 {
    // The block's lock lives here until the process ends; the OS frees
    // the block then.
    static BASE: std::sync::OnceLock<(u16, Option<std::fs::File>)> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        if let Some(p) = std::env::var("RETROPANE_MONITOR_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
        {
            return (p, None);
        }
        let (start, lock) = crate::devlock::reserve_ports(
            &crate::devlock::dir(),
            PORT_FIRST,
            PORT_BLOCK,
            PORT_BLOCKS,
            &crate::devlock::port_is_free,
        )
        .unwrap_or_else(|e| panic!("emulator ports: {e}"));
        *PORTS.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(crate::devlock::PortsHeld::new(start, PORT_BLOCK));
        (start + 1, Some(lock))
    })
    .0
}

/// This run's own block, held but while its emulator runs (R1187).
static PORTS: std::sync::Mutex<Option<crate::devlock::PortsHeld>> = std::sync::Mutex::new(None);

/// The block let go for one emulator; held again as this is dropped, on
/// every way out of `boot`.
struct PortsLent;

impl PortsLent {
    fn new() -> Self {
        if let Some(p) = &mut *PORTS.lock().unwrap_or_else(|e| e.into_inner()) {
            p.free();
        }
        Self
    }
}

impl Drop for PortsLent {
    fn drop(&mut self) {
        if let Some(p) = &mut *PORTS.lock().unwrap_or_else(|e| e.into_inner()) {
            p.take();
        }
    }
}

/// The emulator's port blocks: `PORT_BLOCKS` blocks of `PORT_BLOCK` ports
/// from `PORT_FIRST`. A block holds serial, monitor, QMP and
/// [`USB_PORTS`] USB chardevs.
const PORT_FIRST: u16 = 45_440;
const PORT_BLOCK: u16 = 24;
const PORT_BLOCKS: u16 = 64;
const USB_PORTS: u16 = PORT_BLOCK - 3;

struct Platform {
    asset: &'static str,
    dir: &'static str,
    exe: &'static str,
}

const fn platform() -> Platform {
    if cfg!(windows) {
        Platform {
            asset: "retropane-qemu-windows-x86_64.zip",
            dir: "retropane-qemu-windows-x86_64",
            exe: "qemu-system-arm.exe",
        }
    } else {
        Platform {
            asset: "retropane-qemu-linux-x86_64.tar.gz",
            dir: "retropane-qemu-linux-x86_64",
            exe: "qemu-system-arm",
        }
    }
}

/// The emulator to run.
enum Emulator {
    /// A native executable.
    Native(PathBuf),
    /// The local build inside WSL.
    Wsl,
}

pub(crate) fn wsl_distro() -> String {
    std::env::var("RETROPANE_WSL_DISTRO").unwrap_or_else(|_| "Ubuntu".into())
}

/// `C:\x\y` (or `\\?\C:\x\y`) -> `/mnt/c/x/y`.
pub(crate) fn to_wsl_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.trim_start_matches(r"\\?\").replace('\\', "/");
    match s.as_bytes() {
        [d, b':', ..] => format!("/mnt/{}{}", (*d as char).to_ascii_lowercase(), &s[2..]),
        _ => s,
    }
}

/// Runs a script in WSL, failing if it fails.
pub(crate) fn wsl_run(script: &str) -> Result<(), String> {
    run(&mut wsl_bash(script))
}

fn wsl_bash(script: &str) -> Command {
    // `wsl.exe` hands its command line through a shell that breaks `$(...)`
    // (bash then refuses the whole script and nothing runs: the clean-up
    // killed no emulator for a night, 2026-10-19). Such a script goes on
    // stdin instead (as `start_load`'s does).
    assert!(
        !script.contains("$("),
        "a `$(...)` in a script for wsl: send it on stdin (see start_load)"
    );
    let mut c = Command::new("wsl");
    c.args(["-d", &wsl_distro(), "--", "bash", "-lc", script]);
    c
}

fn wsl_build_exists() -> bool {
    cfg!(windows)
        && wsl_bash(&format!("test -x {}", wsl_qemu()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

/// The fork's source folder for a WSL build's binary (`<src>/build/
/// qemu-system-arm`), or `None` if it isn't laid out so.
fn wsl_source_dir(bin: &str) -> Option<&str> {
    bin.strip_suffix("/build/qemu-system-arm")
        .filter(|d| !d.is_empty())
}

/// Set to run the checks on a local build that isn't [`QEMU_RELEASE`]
/// (developing the fork itself): its results then say nothing about the
/// release (quality audit C41).
const ANY_EMU_ENV: &str = "RETROPANE_QEMU_ANY";

/// Quality audit C41: a WSL build is used only if its source is exactly
/// [`QEMU_RELEASE`] (`git describe --tags --dirty`, so a build a commit
/// past the tag, or with local changes, is refused too). Checked once a
/// run.
fn check_wsl_release() -> Result<(), String> {
    static CHECKED: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    CHECKED
        .get_or_init(|| {
            let bin = wsl_qemu();
            let Some(dir) = wsl_source_dir(&bin) else {
                let msg = format!(
                    "the WSL emulator {bin} isn't at <source>/build/qemu-system-arm: its release can't be read (quality audit C41)"
                );
                // the switch the message offers is honoured here too (a
                // copy kept for a bisection has no source tree)
                if std::env::var_os(ANY_EMU_ENV).is_some() {
                    eprintln!("    WARNING: {msg}; running anyway ({ANY_EMU_ENV})");
                    return Ok(());
                }
                return Err(format!("{msg}; set {ANY_EMU_ENV}=1 to run on it anyway"));
            };
            let out = wsl_bash(&format!("git -C {dir} describe --tags --dirty"))
                .output()
                .map_err(|e| format!("wsl: {e}"))?;
            let described = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if described == QEMU_RELEASE {
                eprintln!("    emulator: local WSL build {bin}, {described}");
                return Ok(());
            }
            let msg = format!(
                "the WSL emulator {bin} is {described:?}, not {QEMU_RELEASE}, the release these checks are written for (quality audit C41): point RETROPANE_WSL_QEMU at a build of exactly {QEMU_RELEASE}, or RETROPANE_QEMU=release to download it"
            );
            if std::env::var_os(ANY_EMU_ENV).is_some() {
                eprintln!("    WARNING: {msg}; running anyway ({ANY_EMU_ENV})");
                Ok(())
            } else {
                Err(format!("{msg}; or {ANY_EMU_ENV}=1 to run anyway (fork work)"))
            }
        })
        .clone()
}

/// The emulator made ready once, before many processes start on it
/// (rec-video's slices): fetched here once, not by each.
pub(crate) fn emulator_ready(root: &Path) -> Result<(), String> {
    emulator(root).map(|_| ())
}

fn emulator(root: &Path) -> Result<Emulator, String> {
    let e = pick_emulator(root)?;
    // R443: a package missing a DLL is refused here, with its name, instead
    // of stopping on a Windows error box once started.
    if let Emulator::Native(exe) = &e {
        package::check(exe)?;
    }
    Ok(e)
}

fn pick_emulator(root: &Path) -> Result<Emulator, String> {
    match std::env::var("RETROPANE_QEMU") {
        Ok(v) if v.eq_ignore_ascii_case("wsl") => {
            check_wsl_release()?;
            return Ok(Emulator::Wsl);
        }
        // The published release for this platform (the release check: the
        // build contributors download, not the local one).
        Ok(v) if v.eq_ignore_ascii_case("release") => {
            return download_release(root).map(Emulator::Native);
        }
        Ok(v) => return Ok(Emulator::Native(PathBuf::from(v))),
        Err(_) => {}
    }
    if wsl_build_exists() {
        // A WSL build of another release is passed over for the downloaded
        // one (R445: every check stopped on it, 2026-12-01), unless the load
        // knob needs WSL's; then the guard's words say what to build.
        match check_wsl_release() {
            Ok(()) => return Ok(Emulator::Wsl),
            Err(e) if std::env::var_os(LOAD_ENV).is_some() => {
                return Err(format!(
                    "{e}; the load knob needs it in WSL: `cargo xtask qemu-pinned` builds it"
                ));
            }
            // Not a quiet note (R965, 2026-12-22: a morning went into
            // emu-bthid's generator stopping on the Windows build, while
            // the Linux build, GitHub's, passed it): the Windows build's
            // answers can differ from CI's.
            Err(_) => eprintln!(
                "    emulator: WARNING: the WSL build isn't {QEMU_RELEASE}, so the downloaded Windows release runs this check; its answers can differ from GitHub's Linux build (R965: emu-bthid fails on it and passes on Linux). Run `cargo xtask qemu-pinned` (about 10 minutes, once a pin) before trusting a failure"
            ),
        }
    }
    download_release(root).map(Emulator::Native)
}

/// `cargo xtask qemu`: syncs the retropane-qemu checkout into WSL and builds it.
pub fn build_wsl(root: &Path) -> Result<(), String> {
    let src = std::env::var_os("RETROPANE_QEMU_SRC")
        .map_or_else(|| root.join("..").join("retropane-qemu"), PathBuf::from);
    let src = src
        .canonicalize()
        .map_err(|e| format!("{}: {e}", src.display()))?;
    let script = root.join("xtask").join("scripts").join("qemu-wsl-build.sh");
    run(Command::new("wsl")
        .args(["-d", &wsl_distro(), "--", "bash"])
        .arg(to_wsl_path(&script))
        .arg(to_wsl_path(&src)))
}

/// `cargo xtask qemu-pinned` (R445): builds [`QEMU_RELEASE`] in WSL in a
/// folder of its own (`~/retropane-qemu-<tag>`), from the fork's checkout's
/// tags, leaving the checkout and the shared build alone; the checks then
/// use it in WSL, the load knob with them.
pub fn build_wsl_pinned(root: &Path) -> Result<(), String> {
    let src = std::env::var_os("RETROPANE_QEMU_SRC")
        .map_or_else(|| root.join("..").join("retropane-qemu"), PathBuf::from);
    let src = src
        .canonicalize()
        .map_err(|e| format!("{}: {e}", src.display()))?;
    let script = root
        .join("xtask")
        .join("scripts")
        .join("qemu-wsl-pinned.sh");
    run(Command::new("wsl")
        .args(["-d", &wsl_distro(), "--", "bash"])
        .arg(to_wsl_path(&script))
        .arg(to_wsl_path(&src))
        .arg(QEMU_RELEASE))
}

/// Downloads the pinned emulator release if necessary.
///
/// Safe for many callers at once (R626, 2026-12-09: rec-video's fifteen
/// slices each found rp-v0.44.0 missing and unpacked it into one folder
/// together; bsdtar could not replace a DLL another had open, and every
/// slice but a few failed): each process downloads and unpacks into a
/// folder of its own, then renames the platform's folder into place in
/// one step. The first rename wins; a later one finds it there and uses
/// it, so a half-unpacked emulator is never seen.
fn download_release(root: &Path) -> Result<PathBuf, String> {
    let p = platform();
    let cache = emulator_dir(root).join(QEMU_RELEASE);
    let dir = cache.join(p.dir);
    let exe = dir.join(p.exe);
    if exe.exists() {
        return Ok(exe);
    }
    let own = cache.join(format!(".part-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&own);
    std::fs::create_dir_all(&own).map_err(|e| format!("{}: {e}", own.display()))?;
    let got = (|| {
        let archive = own.join(p.asset);
        let url = format!("{RELEASE_URL}/{QEMU_RELEASE}/{}", p.asset);
        eprintln!("    downloading emulator {QEMU_RELEASE} ...");
        run(Command::new("curl")
            .args(["-fsSL", "-o"])
            .arg(&archive)
            .arg(&url))?;
        // bsdtar (Windows 10+) and GNU tar both handle .zip / .tar.gz here.
        run(Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&own))?;
        if !own.join(p.dir).join(p.exe).exists() {
            return Err(format!(
                "emulator archive did not contain {}",
                exe.display()
            ));
        }
        match std::fs::rename(own.join(p.dir), &dir) {
            Ok(()) => Ok(()),
            // another process put it there first
            Err(_) if exe.exists() => Ok(()),
            Err(e) => Err(format!("{}: {e}", dir.display())),
        }
    })();
    let _ = std::fs::remove_dir_all(&own);
    got.map(|()| exe)
}

pub(crate) fn run(cmd: &mut Command) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("{cmd:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{cmd:?} failed"))
    }
}

/// What a step does.
enum Action {
    /// A QEMU human-monitor command.
    Hmp(&'static str),
    /// Put the stylus down at screen pixel `(x, y)`.
    TouchDown(u16, u16),
    /// Lift the stylus.
    TouchUp,
}

/// What a step expects on serial afterwards.
enum Expect {
    /// This exact text.
    Text(&'static str),
    /// A `TOUCH x y` line within 2 pixels of `(x, y)`.
    TouchNear(u16, u16),
}

/// A scripted interaction after boot.
struct Step {
    action: Action,
    expect: &'static [Expect],
}

/// Interactions checked after the hello image boots: button presses (QEMU
/// `sendkey` names, see docs/hw/keypad.md) and stylus taps (docs/hw/touch.md).
const HELLO_STEPS: &[Step] = &[
    Step {
        action: Action::Hmp("sendkey up"),
        expect: &[Expect::Text("KEY Up down vk 26"), Expect::Text("KEY Up up")],
    },
    Step {
        action: Action::Hmp("sendkey ret"),
        expect: &[Expect::Text("KEY Enter down"), Expect::Text("KEY Enter up")],
    },
    Step {
        action: Action::Hmp("sendkey f1"),
        expect: &[
            Expect::Text("KEY Calendar down"),
            Expect::Text("KEY Calendar up"),
        ],
    },
    Step {
        action: Action::Hmp("sendkey f4"),
        expect: &[
            Expect::Text("KEY Home down vk c4"),
            Expect::Text("KEY Home up vk c4"),
        ],
    },
    // Held: the D-pad repeats; a program button gets its press-and-hold.
    Step {
        action: Action::Hmp("sendkey down 900"),
        expect: &[
            Expect::Text("KEY Down repeat vk 28"),
            Expect::Text("KEY Down up"),
        ],
    },
    Step {
        action: Action::Hmp("sendkey f2 1500"),
        expect: &[
            Expect::Text("KEY Contacts hold vk c2"),
            Expect::Text("KEY Contacts up after hold"),
        ],
    },
    Step {
        action: Action::TouchDown(120, 160),
        expect: &[Expect::TouchNear(120, 160)],
    },
    Step {
        action: Action::TouchUp,
        expect: &[Expect::Text("TOUCH up")],
    },
    Step {
        action: Action::TouchDown(400, 600),
        expect: &[Expect::TouchNear(400, 600)],
    },
    Step {
        action: Action::TouchUp,
        expect: &[Expect::Text("TOUCH up")],
    },
];

/// The test SD image: 8 MiB (QEMU wants a power of two) with one FAT32 (LBA)
/// partition entry, which the hello image must report.
const SD_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const SD_EXPECT_CARD: &str = "SD: SD card, RCA";
const SD_EXPECT_PARTITION: &str = "SD: partition 1 type 0x0c start 2048 blocks 14336";

/// What the probe reports about its test card's file system: exFAT (an
/// SDXC card's), so the probe covers the exFAT reader on the target; the
/// FAT32 path is covered by the loader's card tests.
const SD_EXPECT_FAT: &str = "exFAT 4096 B/cluster";

/// Writes the test SD image: a FAT32 volume (4 KiB clusters, as on the
/// card) holding a small `retropane.bin`, so the probe's root listing
/// has something to show.
fn write_sd_test_image(path: &Path) -> Result<PathBuf, String> {
    let bin: Vec<u8> = (0..1500u32).map(|i| i as u8).collect();
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (SD_IMAGE_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &[rp_fat::format::Entry {
            name: "retropane.bin",
            data: &bin,
        }],
        blocked_clusters: &[],
        ballast: 0,
    });
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, img).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

/// The checks' scratch folder (screenshots, card images, recordings) and
/// the emulator release's cache.
fn emulator_dir(root: &Path) -> PathBuf {
    root.join("target").join("emulator")
}

/// `name` in the scratch folder, which is created here: QEMU writes some of
/// these files itself and can't make the folder, and a fresh checkout has
/// none (only downloading the release made one, which hid this from the
/// release path). Every check's scratch file goes through here; a test
/// keeps it that way.
fn scratch(root: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = slice_dir(emulator_dir(root));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir.join(name))
}

/// R620: a slice of a demo's render runs as its own process beside the
/// others (`RETROPANE_EMU_SLICE`, set by `rec-video` for each): its
/// scratch files and raw binaries in a folder of its own under `dir`, so
/// two emulators never write one file. Ports are each process's already
/// (`monitor_port`'s reserved block).
pub(crate) const SLICE_ENV: &str = "RETROPANE_EMU_SLICE";

fn slice_dir(dir: PathBuf) -> PathBuf {
    match std::env::var(SLICE_ENV) {
        Ok(k) if !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()) => {
            dir.join(format!("slice-{k}"))
        }
        _ => dir,
    }
}

/// Where the raw-binary folders are, one a slice.
fn emu_base(root: &Path) -> PathBuf {
    root.join("target").join("emu")
}

/// The raw-binary folder (`target/emu`), created here.
pub(crate) fn emu_dir(root: &Path) -> Result<PathBuf, String> {
    let dir = slice_dir(emu_base(root));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// The folder of one variant's build; `RP_VARIANTS` (a folder in `target`)
/// keeps a second build, made with other switches, apart from the first.
fn variants_dir(folder: &str) -> String {
    let apart = std::env::var("RP_VARIANTS").unwrap_or_default();
    let base = if apart.is_empty() { "variants" } else { &apart };
    format!("target/{base}/{folder}")
}

/// Where a build left its images: one of slice N's if `RP_EMU_BUILT` is
/// `slice-N`, else one's that ran with no slice.
fn emu_dir_built(root: &Path) -> PathBuf {
    let emu = emu_base(root);
    match std::env::var("RP_EMU_BUILT") {
        Ok(s) if s.starts_with("slice-") => emu.join(s),
        _ => emu,
    }
}

/// The release build's `image` as a raw binary in `target/emu`, made here:
/// every check stands alone, never relying on a file an earlier check left.
fn raw_image(root: &Path, image: &str) -> Result<PathBuf, String> {
    let out = emu_dir(root)?.join(format!("{image}.bin"));
    crate::sdkit::raw_binary(&crate::arm_release(root).join(image), &out)?;
    Ok(out)
}

/// Screen size of the emulated X51v, for converting taps to absolute pointer units.
const SCREEN: (u32, u32) = (480, 640);

/// Boots the bring-up image, checks it reports success over the UART,
/// screenshots the emulated display and verifies the test pattern, then
/// presses buttons and checks the image reports them.
pub fn boot_hello(root: &Path) -> Result<(), String> {
    let image = crate::arm_release(root).join("rp-hello");
    let shot = scratch(root, "hello-screen.ppm")?;
    let sd = write_sd_test_image(&scratch(root, "sd-test.img")?)?;
    let output = boot(
        root,
        &Boot {
            image: &image,
            marker: HELLO_MARKER,
            screenshot: Some((&shot, crate::screen::check_boot_screen)),
            sd_image: Some(&sd),
            steps: HELLO_STEPS,
            extra: &[],
            input: None,
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    for want in [SD_EXPECT_CARD, SD_EXPECT_PARTITION] {
        if !output.contains(want) {
            return Err(format!("SD check failed: no `{want}` on serial"));
        }
    }
    eprint!("{output}");
    if !output.ends_with('\n') {
        eprintln!();
    }
    eprintln!("    emulator boot OK");
    let ppm = std::fs::read(&shot).map_err(|e| format!("{}: {e}", shot.display()))?;
    crate::screen::check_boot_screen(&ppm)?;
    eprintln!(
        "    display OK: test pattern and boot log verified ({})",
        shot.display()
    );
    eprintln!("    SD OK: card identified and partition table read");
    eprintln!(
        "    input OK: {} button/stylus interactions reported",
        HELLO_STEPS.len()
    );
    Ok(())
}

/// Must match `rp_kernel::MARKER`.
const KERNEL_MARKER: &str = "RETROPANE-KERNEL-OK";
/// Every VM step the kernel image must pass.
const KERNEL_EXPECT: &[&str] = &[
    "VM tables OK",
    "VM device map OK",
    "VM zero page OK",
    "VM file page OK",
    "VM copy-on-write OK",
    "VM FCSE OK",
    "VM domains OK",
    "VM fault loop OK",
    "VM compressed RAM OK",
    "VM reclaim OK",
    "VM pinned OK",
    "VM freeze OK",
    "GAMEMODE return record OK",
    "GAMEMODE large region OK",
    "GAMEMODE full tier OK",
    "VM kernel touch of an unloaded image page OK",
    "VM many regions OK",
    "VM unmap OK",
    // IPC (ADR-0016): two user processes, a migrating call and back 1000
    // times, a faulting server unwound to its caller, a forged handle
    // refused, and each process's memory its own.
    // Game Mode G2: the clients' process frozen at the scheduler, no call
    // made while frozen, all going on after the thaw.
    "THREADS freeze OK",
    "IPC call OK",
    "IPC server fault OK",
    "IPC foreign handle OK",
    "IPC nested OK",
    "IPC too deep OK",
    "IPC isolation OK",
    "IPC preempted in calls OK",
    "IPC PE image relocated OK",
    "IPC PE pages loaded on demand OK",
    "IPC service manager OK",
    "IPC supervised restart OK",
    "IPC spawn and exit OK",
    "IPC native slots OK",
    "IPC handle pages OK",
    // A real driver in a host (item 46): the compiled display host runs the
    // backlight on its granted PWM window, restarts after a fault in a
    // call and in its own thread, and keeps the level the hardware shows.
    "IPC driver host served OK",
    "IPC driver host restarted OK",
    "TRACE ring OK",
    // Game Mode G7a: the test game in user mode with its large region in
    // sections, its cache and DMA calls (a copy across a megabyte edge by
    // its channel, the chain in its own addresses), four refusals, and
    // everything it held taken back.
    "GAMEMODE game program OK",
    // Every kernel thread stack kept a margin never written (an overflow
    // corrupts a neighbour silently: G7a, 2026-11-23).
    "VM kernel stacks OK",
];

/// After the kernel's marker: the emulator presses the power button and the
/// display host (its granted interrupt) turns the light off and on again.
const KERNEL_STEPS: &[Step] = &[
    Step {
        action: Action::Hmp("qom-set /machine/peripheral/power pressed true"),
        expect: &[],
    },
    Step {
        action: Action::Hmp("qom-set /machine/peripheral/power pressed false"),
        expect: &[Expect::Text("DISPLAY button: light off")],
    },
    Step {
        action: Action::Hmp("qom-set /machine/peripheral/power pressed true"),
        expect: &[],
    },
    Step {
        action: Action::Hmp("qom-set /machine/peripheral/power pressed false"),
        expect: &[Expect::Text("DISPLAY button: light back on")],
    },
];

/// Boots the kernel image: the VM layer live on the CPU, with real page
/// faults resolved by demand paging and copy-on-write.
pub fn boot_kernel(root: &Path) -> Result<(), String> {
    let image = crate::arm_release(root).join("rp-kernel");
    let output = boot(
        root,
        &Boot {
            image: &image,
            marker: KERNEL_MARKER,
            screenshot: None,
            sd_image: None,
            steps: KERNEL_STEPS,
            extra: &[],
            input: None,
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    eprint!("{output}");
    if !output.ends_with('\n') {
        eprintln!();
    }
    for want in KERNEL_EXPECT {
        if !output.contains(want) {
            return Err(format!("kernel check failed: no `{want}` on serial"));
        }
    }
    check_boot(&output, &["boot_kernel_tables"])?;
    eprintln!("    kernel VM OK: page tables, demand paging, copy-on-write, FCSE, unmap");
    eprintln!("    kernel IPC OK: migrating calls between processes, fault unwind, handles");
    eprintln!(
        "    kernel driver host OK: backlight driver in a compiled user process, granted PWM window and power-button interrupt, restarted twice"
    );
    Ok(())
}

/// The kernel's device build for G5 (K1, Game Mode): `rp-kernel` built
/// with `RP_KERNEL_RETURN` under the resident loader, as the X51v will run
/// it. Every check's line reaches the run log, the kernel passes, and it
/// hands the Axim back to the loader (the run log after `RPL LOG`) instead
/// of halting into the watchdog.
pub fn boot_loader_kernel(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    let image = variant_image(root, "rp-kernel", ("RP_KERNEL_RETURN", "1"))?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    // An SD and a CF card, as the X51v had: the kernel's lines go to both
    // cards' logs through its own device map (its first X51v run panicked
    // there: the CF window wasn't mapped, and no card was in this check).
    let sd = scratch(root, "sd-kernel.img")?;
    let cf = scratch(root, "cf-kernel.img")?;
    cardlog_card(&sd, b"kept", 0)?;
    cardlog_card(&cf, b"kept", 0)?;
    let cf_drive = drive_arg(root, "ide", &cf)?;
    let mut frame = rp_loadproto::control_frame("name kernel");
    frame.extend(rp_loadproto::frame(&payload));
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &["-drive", &cf_drive],
            input: Some((&frame, "RPL END")),
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT + Duration::from_secs(40),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("kernel under the loader: no run log after the image returned")?;
    for want in KERNEL_EXPECT
        .iter()
        .chain(&[KERNEL_MARKER, "stack: deepest "])
    {
        if !log.contains(want) {
            return Err(format!(
                "kernel under the loader: no `{want}` in the run log:{log}"
            ));
        }
    }
    if log.contains("DISPLAY waiting for the power button") {
        return Err("kernel under the loader: the device build waited for the button".into());
    }
    for (which, img) in [("SD", &sd), ("CF", &cf)] {
        slot_file(img, "kernel", 1).map_err(|e| {
            format!("kernel under the loader: no card log on the {which} card: {e}")
        })?;
    }
    let card = joined_card_log(&sd, &cf, "kernel", 1)
        .map_err(|e| format!("kernel under the loader: the card log: {e}"))?;
    for want in [
        "GAMEMODE full tier OK",
        "GAMEMODE game program OK",
        KERNEL_MARKER,
    ] {
        if !card.contains(want) {
            return Err(format!(
                "kernel under the loader: no `{want}` in the card log:{card}"
            ));
        }
    }
    eprintln!(
        "    kernel under the loader OK: every check in the run log and both cards' logs, back at the loader (the G5 device build)"
    );
    Ok(())
}

/// Must match `rp_threads::MARKER`.
const THREADS_MARKER: &str = "RETROPANE-THREADS-OK";
/// What the threads image must report.
const THREADS_EXPECT: &[&str] = &[
    "THREADS ping-pong OK",
    "THREADS sleep OK",
    "THREADS mutex inheritance OK",
    "THREADS interrupt thread OK",
    "USER mode OK",
    "USER yield OK",
    "USER preempted OK",
    "USER preempted after a system call OK",
    "USER fault contained OK",
    "USER iWMMXt lazy switch OK",
    "USER KData OK",
    "THREADS FCSE native slot OK",
];

/// Boots the threads image: scheduler, context switch, events, sleeping and
/// the tickless idle alarm, live on the CPU.
pub fn boot_threads(root: &Path) -> Result<(), String> {
    let image = crate::arm_release(root).join("rp-threads");
    let output = boot(
        root,
        &Boot {
            image: &image,
            marker: THREADS_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            // Guest time from instructions: its quanta and sleeps are timer
            // deadlines, and on host time a busy PC let a 5 ms quantum end
            // before the first thread reached its system call (the order
            // check saw `BS`).
            extra: &["-icount", "shift=0"],
            input: None,
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    eprint!("{output}");
    if !output.ends_with('\n') {
        eprintln!();
    }
    for want in THREADS_EXPECT {
        if !output.contains(want) {
            return Err(format!("threads check failed: no `{want}` on serial"));
        }
    }
    eprintln!(
        "    threads OK: context switches, events, sleeps, tickless idle, user mode, syscalls, preemption, KData, FCSE in a native slot"
    );
    Ok(())
}

/// Must match `rp_quantum::MARKER`.
const QUANTUM_MARKER: &str = "RETROPANE-QUANTUM-OK";

/// Boots the quantum image (ADR-0010 amendment): every time-slice policy
/// runs its touch, frame, busy-loop and switch-cost tests. The emulator's
/// timing isn't the device's, so only that each ran is checked; the numbers
/// are printed (the device's come from `cargo xtask load rp-quantum`).
pub fn boot_quantum(root: &Path) -> Result<(), String> {
    let image = crate::arm_release(root).join("rp-quantum");
    let output = boot(
        root,
        &Boot {
            image: &image,
            marker: QUANTUM_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: None,
            during: None,
            then: None,
            // Eight policies of ~2.5 s each, in real time (~21 s), with
            // room for a loaded host.
            timeout: Duration::from_secs(120),
        },
    )?;
    eprint!("{output}");
    if !output.ends_with('\n') {
        eprintln!();
    }
    for test in ["touch", "anim", "busy", "hogs"] {
        let runs = output
            .lines()
            .filter(|l| l.starts_with("QT q") && l.contains(&format!(" {test} ")))
            .count();
        if runs != 8 {
            return Err(format!(
                "quantum check failed: {runs} `{test}` results, not 8"
            ));
        }
    }
    eprintln!("    quantum OK: eight time-slice policies measured");
    Ok(())
}

/// Must match `rp_light::MARKER`.
const LIGHT_MARKER: &str = "RETROPANE-LIGHT-OK";

/// Boots the first-light image: every startup step must pass.
pub fn boot_light(root: &Path) -> Result<(), String> {
    let image = crate::arm_release(root).join("rp-light");
    let output = boot(
        root,
        &Boot {
            image: &image,
            marker: LIGHT_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: None,
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    eprint!("{output}");
    if !output.contains("all steps OK") {
        return Err("first light: `all steps OK` missing on serial".into());
    }
    eprintln!("    first light OK");
    Ok(())
}

/// What `emu-chello` does once the C program asks for input (it holds the
/// screen in landscape, the device's top at the player's left): the D-pad's
/// Up is the player's Left (`RP_KEY_LEFT`, 3) and Right is Up (1), a program
/// button keeps its code (Home, 9), a tap at upright (120, 160) arrives at
/// (160, 359) and one at (400, 600) at (600, 79), each lifted where it
/// was, and the D-pad's centre (5) ends it: the program finishes and the
/// image reports its stack.
const CHELLO_STEPS: &[Step] = &[
    Step {
        action: Action::Hmp("sendkey up"),
        expect: &[Expect::Text("KEY 3 1"), Expect::Text("KEY 3 0")],
    },
    Step {
        action: Action::Hmp("sendkey right"),
        expect: &[Expect::Text("KEY 1 1"), Expect::Text("KEY 1 0")],
    },
    Step {
        action: Action::Hmp("sendkey f4"),
        expect: &[Expect::Text("KEY 9 1"), Expect::Text("KEY 9 0")],
    },
    Step {
        action: Action::TouchDown(120, 160),
        expect: &[Expect::TouchNear(160, 359)],
    },
    Step {
        action: Action::TouchUp,
        expect: &[Expect::Text("PEN up")],
    },
    Step {
        action: Action::TouchDown(400, 600),
        expect: &[Expect::TouchNear(600, 79)],
    },
    Step {
        action: Action::TouchUp,
        expect: &[Expect::Text("PEN up")],
    },
    Step {
        action: Action::Hmp("sendkey ret"),
        expect: &[
            Expect::Text("KEY 5 1"),
            Expect::Text("KEY 5 0"),
            Expect::Text("input: ok"),
            // The end of the image's last line (`rp_image::finish`'s stack
            // report, whole), after the C program came back: its stack is
            // ports/hello/build.rs's 128 KiB.
            Expect::Text("of 131072 bytes"),
        ],
    },
];

/// Must match `rp_port_hello::MARKER` (ports/hello): printed by the C
/// program itself, after its last check.
const C_HELLO_MARKER: &str = "RETROPANE-C-HELLO-OK";

/// Boots the first C program (`cargo xtask emu-chello`): every check it
/// makes of the C library must pass, and it must come back to Rust.
pub fn boot_chello(root: &Path) -> Result<(), String> {
    let image = crate::arm_release(root).join("rp-port-hello");
    // A card with a file made here: the C program reads it through
    // `fopen`, and writes, reads back and removes one of its own.
    let sd = scratch(root, "sd-chello.img")?;
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (SD_IMAGE_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &[rp_fat::format::Entry {
            name: "chello.txt",
            data: b"written by the PC\n",
        }],
        blocked_clusters: &[],
        ballast: 0,
    });
    std::fs::write(&sd, img).map_err(|e| format!("{}: {e}", sd.display()))?;
    // What the codec plays is recorded: the C program's tone is checked in
    // it (the headphones are out, so it goes to the speaker).
    let wav = scratch(root, "chello.wav")?;
    let _ = std::fs::remove_file(&wav);
    let wav_path = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&wav),
        Emulator::Native(_) => wav.display().to_string(),
    };
    let audiodev = format!("wav,id=snd,path={wav_path}{WAV_VOICE}");
    let output = boot(
        root,
        &Boot {
            image: &image,
            // The C program's own line once everything else is checked and
            // it waits for buttons and taps: the steps then press them.
            marker: "input: press and tap",
            screenshot: None,
            sd_image: Some(&sd),
            steps: CHELLO_STEPS,
            extra: &["-audiodev", &audiodev, "-machine", "audiodev=snd"],
            input: None,
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    eprint!("{output}");
    if output.contains("FAILED") || !output.contains(C_HELLO_MARKER) {
        return Err(format!(
            "C hello: `{C_HELLO_MARKER}` missing on serial, or a check failed"
        ));
    }
    for want in [
        "card: mounted",
        "a file from the PC: ok",
        "files: ok",
        "clock: ok",
        "sound: the codec is up, to the speaker",
        "sound: ok",
        "input: ok",
        "sound: the codec is down (true), the board as found",
    ] {
        if !output.contains(want) {
            return Err(format!(
                "C hello: `{want}` missing on serial (the port layer: the card's files through fopen, the clock, sound, input)"
            ));
        }
    }
    if !output.contains("the C program returned 0") {
        return Err("C hello: the C program did not return 0 to Rust".into());
    }
    let (hz, seconds) = audio::c_tone(&wav)?;
    eprintln!(
        "    C hello OK: Clang, picolibc, the C boundary, the clock, the card's files through fopen, button presses and stylus taps turned for landscape, and the C program's tone recorded at {hz:.1} Hz over {seconds:.3} s with no gap"
    );
    Ok(())
}

/// Must match `rp_port_runner::FOLDER` (ports/runner): the runner's folder
/// on the card, where its module files are.
const XASH_FOLDER: &str = "rp-xash";
/// Must match `rp_port_runner::BANNER`.
const XASH_BANNER: &str = "RetroPane: the module runner (a test image: ADR-0039)";
/// The test card for the Half-Life check: room for the three modules
/// (3.5 MiB) and what the engine may write.
const XASH_CARD_BYTES: usize = 32 * 1024 * 1024;

/// The engine's own lines the check looks for, in the order it says them:
/// its console up, its file system loaded (a part inside its module,
/// answered by `lib_rp.c` from the build's table), and its own plain stop
/// for a card without the game's folder (`Ports`, where its files are).
const XASH_LINES: [&str; 3] = [
    "Console initialized.",
    "FS_LoadProgs: filesystem_stdio successfully loaded",
    "Xash Error: Changing directory to /Ports failed",
];

/// How long a module took to be read and checked, from the runner's own
/// line for it (`rp_port::sys`): milliseconds on the emulated clock.
fn xash_load_ms(output: &str, module: &str) -> Option<u32> {
    output
        .lines()
        .find(|l| l.starts_with(&format!("module {module}: ")))?
        .rsplit_once("read and checked in ")?
        .1
        .trim()
        .strip_suffix(" ms")?
        .parse()
        .ok()
}

/// What the runner and the engine said (`output`), checked: the runner's
/// own lines, each library module's whole-table check, the engine's own
/// start-up lines in order, and its end. The lines to report.
fn check_xash(output: &str, modules: &[(String, Vec<u8>)]) -> Result<Vec<String>, String> {
    if !output.contains(XASH_BANNER) {
        return Err("emu-xash: the runner's first line is missing on serial".into());
    }
    if output.contains("FAILED") || output.contains("not loaded") {
        return Err(
            "emu-xash: a module was refused or a check failed (see the lines above)".into(),
        );
    }
    let mut lines = Vec::new();
    for (name, _) in modules {
        let ms = xash_load_ms(output, name).ok_or_else(|| {
            format!("emu-xash: `module {name}: ...` missing on serial: it was not loaded")
        })?;
        lines.push(format!(
            "{name}: read, checked and zeroed in {ms} ms of the emulated clock"
        ));
    }
    let program = modules.last().map_or("", |m| m.0.as_str());
    for (name, _) in modules.iter().filter(|m| m.0 != program) {
        if !output
            .lines()
            .any(|l| l.starts_with(&format!("check: {name}: ")) && l.ends_with(": ok"))
        {
            return Err(format!(
                "emu-xash: `check: {name}: ... ok` missing on serial (every exported name looked up and every function named)"
            ));
        }
    }
    let mut from = 0;
    for want in XASH_LINES {
        match output[from..].find(want) {
            Some(at) => from += at + want.len(),
            None => {
                return Err(format!(
                    "emu-xash: the engine's own line `{want}` is missing on serial, or out of order"
                ));
            }
        }
    }
    if !output[from..].contains("runner: the program returned 1") {
        return Err("emu-xash: the engine did not come back to the runner with its error".into());
    }
    lines.push(
        "the engine said its own start-up lines, loaded its file system from the table in its module, and stopped with its own message: no game folder on this card".into(),
    );
    Ok(lines)
}

/// Every file under `dir`, with its path from `dir` (forward slashes).
fn files_under(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let rel = format!("{prefix}{name}");
        if p.is_dir() {
            files_under(&p, &format!("{rel}/"), out);
        } else {
            out.push((rel, p));
        }
    }
}

/// The frame the engine wrote to the card (`-rpshot`, vid_rp.c): where,
/// and its size in pixels.
const XASH_FRAME: (&str, u32, u32) = ("rp-xash/frame.565", 640, 480);

/// RGB 5-6-5 words (low byte first) as red, green, blue bytes, each
/// colour's bits repeated into its low bits (so white is 255, 255, 255).
fn rgb565_to_rgb(words: &[u8]) -> Vec<u8> {
    words
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|w| {
            let v = u16::from_le_bytes([w[0], w[1]]);
            let (r, g, b) = ((v >> 11) as u8, ((v >> 5) & 63) as u8, (v & 31) as u8);
            [
                (r << 3) | (r >> 2),
                (g << 2) | (g >> 4),
                (b << 3) | (b >> 2),
            ]
        })
        .collect()
}

/// A whole frame's RGB 5-6-5 bytes from the file `path` on the emulated
/// card `sd` ([`XASH_FRAME`]'s size), or `None` if there is no such file.
fn xash_frame_words(sd: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let vol = rp_fat::AnyVolume::mount(card::Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let (mut work, mut room) = (vec![0u8; 64 * 1024], vec![0u8; 16]);
    let mut files: rp_port::files::Files<'_, card::Disk, 2> =
        rp_port::files::Files::new(vol, &mut work, &mut room);
    let Ok(fd) = files.open(path.as_bytes()) else {
        return Ok(None);
    };
    let mut words = vec![0u8; (XASH_FRAME.1 * XASH_FRAME.2 * 2) as usize];
    let mut got = 0;
    while got < words.len() {
        match files.read(fd, &mut words[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    if got != words.len() {
        return Err(format!(
            "{path}: {got} bytes on the card, not a whole frame's {}",
            words.len()
        ));
    }
    Ok(Some(words))
}

/// The frame the engine wrote to the emulated card `sd`, as a PNG at
/// `png`; whether there was one.
fn xash_frame(sd: &Path, png: &Path) -> Result<bool, String> {
    let Some(words) = xash_frame_words(sd, XASH_FRAME.0)? else {
        return Ok(false);
    };
    let picture = crate::ui_preview::png_rgb(XASH_FRAME.1, XASH_FRAME.2, &rgb565_to_rgb(&words));
    std::fs::write(png, picture).map_err(|e| format!("{}: {e}", png.display()))?;
    Ok(true)
}

/// The 2700G's picture of the frame ref_rp drew both ways (`+rp_emit 2`,
/// docs/design/ref-rp.md step 3), beside the software renderer's.
const XASH_GPU_FRAME: &str = "rp-xash/frame-gpu.565";

/// How alike two RGB 5-6-5 frames are, counted where `gpu` drew something
/// (not the background's black): `(drawn, close)`, close meaning each
/// colour within 2 of 31 (green 4 of 63) of `soft`'s, about 6%: the two
/// renderers' texel choices differ at a face's edges (the software
/// renderer's spans are affine over 16 pixels, the 2700G's exact) and the
/// 2700G does not draw the models, sky, water and HUD yet (step 4).
fn frames_alike(soft: &[u8], gpu: &[u8]) -> (usize, usize) {
    let px = |w: &[u8]| {
        let v = u16::from_le_bytes([w[0], w[1]]);
        ((v >> 11) as i32, ((v >> 5) & 63) as i32, (v & 31) as i32)
    };
    let mut drawn = 0;
    let mut close = 0;
    for (a, b) in soft.as_chunks::<2>().0.iter().zip(gpu.as_chunks::<2>().0) {
        if b == &[0, 0] {
            continue;
        }
        drawn += 1;
        let ((r1, g1, b1), (r2, g2, b2)) = (px(a), px(b));
        if (r1 - r2).abs() <= 2 && (g1 - g2).abs() <= 4 && (b1 - b2).abs() <= 2 {
            close += 1;
        }
    }
    (drawn, close)
}

/// Checks that the run left the game's own folder on the card `sd` as the
/// PC put it: the files at its top (where the engine writes its settings
/// when nothing tells it otherwise) are the byte for byte, and there is
/// no name there that was not put there. What was checked, said.
fn xash_game_untouched(sd: &Path, game: &Path) -> Result<String, String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(card::Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let mut on_card = Vec::new();
    vol.list("Ports/valve", &mut |n, _, _| {
        on_card.push(String::from_utf8_lossy(n).to_lowercase());
    })
    .map_err(|e| format!("Ports/valve on the card: {}", e.name()))?;
    let mut ours = vec!["retropane".to_string()];
    let mut files = Vec::new();
    let top = game.join("valve");
    for entry in std::fs::read_dir(&top).map_err(|e| format!("{}: {e}", top.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        ours.push(name.to_lowercase());
        if path.is_file() {
            files.push((name, path));
        }
    }
    if let Some(new) = on_card.iter().find(|n| !ours.contains(n)) {
        return Err(format!(
            "the run made `{new}` in the game's own folder on the card"
        ));
    }
    let (mut work, mut room) = (vec![0u8; 64 * 1024], vec![0u8; 16]);
    let mut card: rp_port::files::Files<'_, card::Disk, 2> =
        rp_port::files::Files::new(vol, &mut work, &mut room);
    for (name, path) in &files {
        let want = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let fd = card
            .open(format!("Ports/valve/{name}").as_bytes())
            .map_err(|_| format!("{name} is gone from the game's folder on the card"))?;
        let mut got = vec![0u8; want.len() + 1];
        let mut n = 0;
        while n < got.len() {
            match card.read(fd, &mut got[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        let _ = card.close(fd);
        if got[..n] != want[..] {
            return Err(format!(
                "the run changed {name} in the game's own folder on the card"
            ));
        }
    }
    Ok(format!(
        "the game's own folder is as the PC put it: {} files at its top the same byte for byte, no new name",
        files.len()
    ))
}

/// Whether the file at `path` is left off the card: `skip` names parts of
/// paths, lower case, with commas between.
fn left_off(path: &str, skip: &str) -> bool {
    let path = path.to_lowercase();
    skip.split(',')
        .map(str::trim)
        .any(|part| !part.is_empty() && path.contains(part))
}

/// The owner's own copy of the game for the emulator (never in the
/// repository, never changed): the folder that holds `valve`.
pub const XASH_GAME_ENV: &str = "RETROPANE_HL_FILES";
/// The PC's own copy of the game, under the checkout's `local/`
/// (git-ignored: never in the repository), taken when [`XASH_GAME_ENV`] is
/// not set: a check never waits on the card being in the PC's reader
/// (2026-12-04: the card left the reader in the middle of `emu-game
/// --xash`'s copy). Made once from the card, read only there: `robocopy
/// I:\Ports\valve local\hl\valve /E`.
pub const XASH_GAME_COPY: &str = "local/hl";

/// The folder holding the owner's `valve`: [`XASH_GAME_ENV`]'s when set,
/// else [`XASH_GAME_COPY`] when it holds one.
#[must_use]
pub fn hl_folder() -> Option<PathBuf> {
    if let Some(g) = std::env::var_os(XASH_GAME_ENV).filter(|g| !g.is_empty()) {
        return Some(PathBuf::from(g));
    }
    let copy = crate::workspace_root().join(XASH_GAME_COPY);
    copy.join("valve").is_dir().then_some(copy)
}
/// With [`XASH_GAME_ENV`]: the serial text to run until (the engine does
/// not stop by itself once it has a game), and for how many seconds.
const XASH_UNTIL_ENV: &str = "RETROPANE_XASH_UNTIL";
const XASH_SECS_ENV: &str = "RETROPANE_XASH_SECS";
/// With [`XASH_GAME_ENV`]: files left off the card, by a part of their
/// path (several with commas, any case): to see what the engine does
/// without one, the copy untouched.
const XASH_SKIP_ENV: &str = "RETROPANE_XASH_SKIP";
/// With [`XASH_GAME_ENV`]: more of the engine's command line (`+map
/// c1a0`), which the runner reads from `args.txt` in its folder.
const XASH_ARGS_ENV: &str = "RETROPANE_XASH_ARGS";

/// What the emulator's runs ask of the engine beyond its name, ahead of
/// a run's own words: the engine's (`-dev 2`), its memory pools listed
/// every five seconds (`-rpmemlist`, ports/xash/platform/in_rp.c) and a
/// frame written to the card for the PC to look at (`-rpshot`,
/// vid_rp.c). The runner's built-in command line is the program's name
/// alone: a run on the X51v says less (its run log holds 64 KiB) with
/// an `args.txt` of its own.
const XASH_SAY_ALL: &str = "-dev 2 -rpmemlist -rpshot";

/// The text of `rp-xash/args.txt` for an emulator run: [`XASH_SAY_ALL`],
/// then the run's own words (`more`).
fn xash_args(more: &str) -> String {
    format!("{XASH_SAY_ALL} {}", more.trim()).trim().to_string()
}

/// `cargo xtask emu-xash` with the game's files (`RETROPANE_HL_FILES`):
/// the modules and the user's `valve` folder (under `Ports`, as on the
/// card) on an emulated card, the runner booted, and what it said over
/// serial shown. An exploration, not a check: it passes when the text
/// asked for (`RETROPANE_XASH_UNTIL`) appears, and shows the serial text
/// either way.
///
/// # Errors
/// The folder holds no `valve`, a file did not fit the card, or the text
/// never appeared.
pub fn boot_xash_game(
    root: &Path,
    modules: &[(String, Vec<u8>)],
    game: &Path,
) -> Result<String, String> {
    let mut files = Vec::new();
    files_under(&game.join("valve"), "Ports/valve/", &mut files);
    let skip = std::env::var(XASH_SKIP_ENV)
        .unwrap_or_default()
        .to_lowercase();
    let before = files.len();
    files.retain(|f| !left_off(&f.0, &skip));
    if files.len() != before {
        eprintln!(
            "    {} files left off the card ({XASH_SKIP_ENV})",
            before - files.len()
        );
    }
    if files.is_empty() {
        return Err(format!(
            "{}: no `valve` folder with files in it",
            game.display()
        ));
    }
    let bytes: u64 = files
        .iter()
        .map(|f| std::fs::metadata(&f.1).map_or(0, |m| m.len()))
        .sum();
    // Room for the files, a cluster's slack each, the modules and what
    // the engine writes.
    // The emulator's card is a power of two in size.
    let card_bytes = (bytes + files.len() as u64 * 4096 + (64 << 20)).next_power_of_two();
    eprintln!(
        "    a {} MiB card with {} game files ({} MiB) ...",
        card_bytes >> 20,
        files.len(),
        bytes >> 20
    );
    let card = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (card_bytes / 512) as u32,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut vol = rp_fat::AnyVolume::mount(card::Disk(card), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let mut work = vec![0u8; 64 * 1024];
    for (name, bytes) in modules {
        vol.put(&format!("{XASH_FOLDER}/{name}"), bytes, &mut work)
            .map_err(|e| format!("{name} onto the card: {}", e.name()))?;
    }
    let args = xash_args(&std::env::var(XASH_ARGS_ENV).unwrap_or_default());
    vol.put(
        &format!("{XASH_FOLDER}/args.txt"),
        args.as_bytes(),
        &mut work,
    )
    .map_err(|e| format!("args.txt onto the card: {}", e.name()))?;
    // The PC's preparation of the game's files (xtask/src/hlprep.rs): the
    // menu's background made for the screen, beside the files.
    match crate::hlprep::background(&game.join("valve"))? {
        Some((file, layout)) => {
            eprintln!(
                "    the menu's background made for the screen from {layout}: {} KiB",
                file.len() / 1024
            );
            let shown = root
                .join("target")
                .join("xash-modules")
                .join("background.png");
            if let Some(p) = crate::hlprep::decode_piece(&file) {
                let _ = std::fs::write(&shown, crate::ui_preview::png_rgb(p.w, p.h, &p.rgb));
            }
            vol.put(
                &format!("Ports/valve/{}", crate::hlprep::BACKGROUND),
                &file,
                &mut work,
            )
            .map_err(|e| format!("the background onto the card: {}", e.name()))?;
        }
        None => eprintln!("    the game has no menu background in pieces"),
    }
    for (rel, path) in &files {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        vol.put(rel, &data, &mut work)
            .map_err(|e| format!("{rel} onto the card: {}", e.name()))?;
    }
    let sd = scratch(root, "sd-xash-game.img")?;
    std::fs::write(&sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let until = std::env::var(XASH_UNTIL_ENV).unwrap_or_else(|_| "of 2097152 bytes".into());
    let secs = std::env::var(XASH_SECS_ENV)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let image = crate::arm_release(root).join("rp-port-runner");
    let shot = scratch(root, "xash-game-screen.ppm")?;
    let _ = std::fs::remove_file(&shot);
    let ran = boot(
        root,
        &Boot {
            image: &image,
            marker: &until,
            screenshot: Some((&shot, crate::screen::check_panel_screen)),
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            input: None,
            during: None,
            then: None,
            timeout: Duration::from_secs(secs),
        },
    );
    // The runner's screen as the text asked for appeared.
    match xash_screen(root, &shot) {
        Ok(png) => eprintln!(
            "    the runner's screen, its panel checked: {}",
            png.display()
        ),
        Err(e) => eprintln!("    THE RUNNER'S SCREEN: {e}"),
    }
    // The frame the engine wrote, whether or not the text asked for came.
    let png = root.join("target").join("xash-modules").join("frame.png");
    let _ = std::fs::remove_file(&png);
    match xash_frame(&sd, &png) {
        Ok(true) => eprintln!("    the engine's 30th frame: {}", png.display()),
        Ok(false) => eprintln!("    the engine wrote no frame to the card"),
        Err(e) => eprintln!("    the engine's frame was not read: {e}"),
    }
    match xash_game_untouched(&sd, game) {
        Ok(said) => eprintln!("    {said}"),
        Err(e) => eprintln!("    NOT LEFT ALONE: {e}"),
    }
    // A run with `-rpsample`: where its time went, named.
    if let Ok(Some(samples)) = xash_card_file(&sd, "/rp-xash/samples.bin") {
        let modules = root.join("target").join("xash-modules");
        let file = modules.join("samples.bin");
        let _ = std::fs::write(&file, &samples);
        let runner = crate::arm_release(root).join("rp-port-runner");
        match crate::sampled::run(&file, &modules, &runner) {
            Ok(report) => {
                let text = modules.join("profile.txt");
                let _ = std::fs::write(&text, &report);
                eprintln!("    the samples, named: {}", text.display());
            }
            Err(e) => eprintln!("    the samples were not named: {e}"),
        }
    }
    ran
}

/// Every file under `dir` on the card `vol`, folders gone into: each
/// one's path from the card's root (lower case) and size.
fn card_tree(
    vol: &mut rp_fat::AnyVolume<card::Disk>,
    dir: &str,
    out: &mut Vec<(String, u64)>,
) -> Result<(), String> {
    let mut here = Vec::new();
    vol.list(dir, &mut |n, folder, size| {
        here.push((String::from_utf8_lossy(n).into_owned(), folder, size));
    })
    .map_err(|e| format!("{dir} on the card: {}", e.name()))?;
    for (name, folder, size) in here {
        if name == "." || name == ".." {
            continue;
        }
        let path = if dir.is_empty() {
            name
        } else {
            format!("{dir}/{name}")
        };
        if folder {
            card_tree(vol, &path, out)?;
        } else {
            out.push((path.to_lowercase(), size));
        }
    }
    Ok(())
}

/// After a run of the kit: the card `sd` holds the game (`game`'s
/// `valve`, under `Ports/valve`) exactly as the PC put it, every file
/// byte for byte and no file more or fewer, and nothing at the card's
/// root but `Ports`, the run's own folder, the loader's `rplog` and
/// its kit file. What was compared, in a line.
fn xash_card_untouched(sd: &Path, game: &Path) -> Result<String, String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let mut vol = rp_fat::AnyVolume::mount(card::Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let mut root_names = Vec::new();
    vol.list("", &mut |n, _, _| {
        root_names.push(String::from_utf8_lossy(n).to_lowercase());
    })
    .map_err(|e| format!("the card's root: {}", e.name()))?;
    let ours = ["ports", XASH_FOLDER, "rplog", "retropane.bin"];
    if let Some(new) = root_names.iter().find(|n| !ours.contains(&n.as_str())) {
        return Err(format!("the run made `{new}` at the card's root"));
    }
    let mut on_card = Vec::new();
    card_tree(&mut vol, "Ports", &mut on_card)?;
    on_card.sort();
    let mut files = Vec::new();
    files_under(&game.join("valve"), "Ports/valve/", &mut files);
    let mut want: Vec<String> = files.iter().map(|f| f.0.to_lowercase()).collect();
    want.sort();
    let names: Vec<&String> = on_card.iter().map(|f| &f.0).collect();
    if names != want.iter().collect::<Vec<_>>() {
        let new = names.iter().find(|n| !want.contains(n));
        let gone = want.iter().find(|n| !names.contains(n));
        return Err(format!(
            "the game's folder on the card has other files than the PC put there (new: {new:?}, gone: {gone:?})"
        ));
    }
    let (mut work, mut room) = (vec![0u8; 64 * 1024], vec![0u8; 16]);
    let mut card: rp_port::files::Files<'_, card::Disk, 2> =
        rp_port::files::Files::new(vol, &mut work, &mut room);
    let mut bytes = 0u64;
    for (rel, path) in &files {
        let want = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let fd = card
            .open(rel.as_bytes())
            .map_err(|_| format!("{rel} could not be opened on the card"))?;
        let mut got = vec![0u8; want.len() + 1];
        let mut n = 0;
        while n < got.len() {
            match card.read(fd, &mut got[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        let _ = card.close(fd);
        if got[..n] != want[..] {
            return Err(format!("the run changed {rel} on the card"));
        }
        bytes += want.len() as u64;
    }
    Ok(format!(
        "the game on the card is as the PC put it: all {} files ({} MiB) the same byte for byte, none new, none gone; nothing new at the card's root",
        files.len(),
        bytes >> 20
    ))
}

/// What the kit's run must say, in this order (the loader's copy of the
/// run log): the runner's banner, its five steps, the program's clean
/// return.
const XASH_KIT_LINES: [&str; 8] = [
    XASH_BANNER,
    "runner: step 1 of 5",
    "runner: step 2 of 5",
    "runner: step 3 of 5",
    "runner: step 4 of 5",
    "runner: step 5 of 5",
    "sound: the codec is down (true), the board as found",
    "runner: the program returned 0",
];

/// The loader's run limit (`boot/loader`'s `RUN_LIMIT`): a run that gives
/// no sign of life for this long is ended as hung.
const XASH_RUN_LIMIT_MS: u32 = 30_000;

/// The frame rates a run's log holds after its step 4 began (`rp-note:
/// frame rate:|12.3 a second|...`), in tenths of a frame a second.
fn xash_frame_rates(log: &str) -> Vec<u32> {
    let played = log
        .split_once("runner: step 4 of 5")
        .map_or("", |(_, after)| after);
    played
        .lines()
        .filter_map(|l| l.split_once("rp-note: frame rate:|"))
        .filter_map(|(_, rest)| {
            let (whole, tenth) = rest.split_once(" a second")?.0.split_once('.')?;
            Some(whole.parse::<u32>().ok()? * 10 + tenth.parse::<u32>().ok()?)
        })
        .collect()
}

/// Checks the run log of the kit's run (as the loader sent it): what was
/// found, in lines.
fn check_xash_kit(log: &str) -> Result<Vec<String>, String> {
    if crashed(log) {
        return Err("emu-xash-kit: the run crashed".into());
    }
    for bad in [
        "[run log full",
        "[the image did not return",
        "out of memory",
        "Xash Error",
    ] {
        if log.contains(bad) {
            return Err(format!("emu-xash-kit: `{bad}` in the run log"));
        }
    }
    let mut from = 0;
    for want in XASH_KIT_LINES {
        match log[from..].find(want) {
            Some(at) => from += at + want.len(),
            None => {
                return Err(format!(
                    "emu-xash-kit: `{want}` is missing from the run log, or out of order"
                ));
            }
        }
    }
    let rates = xash_frame_rates(log);
    // Five seconds a line: the play's time (the run's own, `PLAY`'s when
    // set) gives its count, less the one a line's own start can cost.
    let play = crate::xashkit::play_secs();
    let least = (play / 5).saturating_sub(2) as usize;
    if rates.len() < least {
        return Err(format!(
            "emu-xash-kit: {} frame-rate lines after the map began to play, at least {least} expected in {} s",
            rates.len(),
            play
        ));
    }
    if !log.contains("the last, written to /rp-xash/frame.565") {
        return Err("emu-xash-kit: the last frame was not written".into());
    }
    // The longest stretch without a sign of life, against the loader's
    // run limit: the run must not have come near being ended as hung.
    let quiet = log
        .split_once("printed line) was ")
        .and_then(|(_, r)| r.split(' ').next()?.parse::<u32>().ok())
        .ok_or("emu-xash-kit: the runner did not say its longest stretch without a sign of life")?;
    if quiet >= XASH_RUN_LIMIT_MS / 2 {
        return Err(format!(
            "emu-xash-kit: {quiet} ms without a sign of life: more than half the loader's run limit ({XASH_RUN_LIMIT_MS} ms)"
        ));
    }
    // The float routines (`-rpfloat`): each of ours said, and every result
    // the same as the compiler's (R282; the fused dot product against C's
    // expression of them, R316). The emulator's cycles are not
    // the X51v's; the comparison is the same on both.
    let floats: Vec<&str> = log.lines().filter(|l| l.starts_with("float: ")).collect();
    for op in ["add", "sub", "mul", "div", "dot", "cmp"] {
        let Some(line) = floats
            .iter()
            .find(|l| l.starts_with(&format!("float: {op}: the generic")))
        else {
            return Err(format!("emu-xash-kit: no float line for {op} (-rpfloat)"));
        };
        if !line.ends_with(" 0 differ") {
            return Err(format!(
                "emu-xash-kit: ours differ from the compiler's: {}",
                floats.join(" / ")
            ));
        }
    }
    let at = |step: u32| {
        log.split_once(&format!("runner: step {step} of 5 at "))
            .and_then(|(_, r)| r.split(' ').next()?.parse::<u32>().ok())
            .unwrap_or(0)
    };
    Ok(vec![
        format!(
            "the run's five steps in order, its own end and a clean return; the run log is {} bytes of its 65536",
            log.len()
        ),
        format!(
            "on the emulated clock: the engine up at {} s, the map playing at {} s, the end at {} s",
            at(3),
            at(4),
            at(5)
        ),
        format!(
            "{} frame-rate lines while the map played (the emulator's frame rate is the PC's and says nothing of the X51v)",
            rates.len()
        ),
        format!(
            "the longest stretch without a sign of life: {quiet} ms on the emulated clock, of the loader's {XASH_RUN_LIMIT_MS} ms run limit"
        ),
        format!(
            "the float routines, every result the same as the compiler's (cycles are the emulator's): {}",
            floats.join(" / ")
        ),
    ])
}

/// The emulated SD card for a kit's run: the game as `Ports/valve` and the
/// kit's own files, as the X51v's card holds them, in the scratch image
/// `name` (each kind of run its own: two may run at once). Its path.
fn xash_kit_card(
    root: &Path,
    kit: &crate::xashkit::Kit,
    game: &Path,
    name: &str,
    room: u64,
) -> Result<PathBuf, String> {
    let mut files = Vec::new();
    files_under(&game.join("valve"), "Ports/valve/", &mut files);
    if files.is_empty() {
        return Err(format!(
            "{}: no `valve` folder with files in it",
            game.display()
        ));
    }
    let bytes: u64 = files
        .iter()
        .map(|f| std::fs::metadata(&f.1).map_or(0, |m| m.len()))
        .sum();
    // the kit's own files too: R429's tex-pvrtc.bin alone is ~20 MiB
    let kit_bytes: u64 = kit.card.iter().map(|(_, b)| b.len() as u64 + 4096).sum();
    let card_bytes =
        (bytes + kit_bytes + files.len() as u64 * 4096 + (64 << 20) + room).next_power_of_two();
    eprintln!(
        "    a {} MiB card with {} game files ({} MiB) and the kit's {} ...",
        card_bytes >> 20,
        files.len(),
        bytes >> 20,
        kit.card.len()
    );
    let card = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (card_bytes / 512) as u32,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut vol = rp_fat::AnyVolume::mount(card::Disk(card), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let mut work = vec![0u8; 64 * 1024];
    // The loader's kit file, as every card it runs from has one.
    vol.put("retropane.bin", b"kit stand-in", &mut work)
        .map_err(|e| format!("retropane.bin onto the card: {}", e.name()))?;
    for (rel, path) in &files {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        vol.put(rel, &data, &mut work)
            .map_err(|e| format!("{rel} onto the card: {}", e.name()))?;
    }
    for (name, bytes) in &kit.card {
        vol.put(name, bytes, &mut work)
            .map_err(|e| format!("{name} onto the card: {}", e.name()))?;
    }
    let sd = scratch(root, name)?;
    std::fs::write(&sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))?;
    drop(vol);
    Ok(sd)
}

/// `cargo xtask emu-xash-kit`: the kit's own bytes run as the X51v runs
/// them. The game and the kit's `rp-xash` folder on an emulated SD card,
/// the loader booted, the kit's image sent to it as `cargo xtask load`
/// sends it, and the run left to its own end; then the run log the
/// loader sent back is checked (the steps, the frame-rate lines, the
/// clean return, no overflow), the last frame the engine wrote is turned
/// into a picture, and the card is compared with what the PC put on it.
/// With `cf`, a CompactFlash card is in as well (where the card log goes
/// while the runner holds the SD controller). What was found.
///
/// # Errors
/// The card could not be made, the run did not come back, or a check
/// failed (the run log is in the error).
pub fn boot_xash_kit(
    root: &Path,
    kit: &crate::xashkit::Kit,
    game: &Path,
    cf: bool,
) -> Result<Vec<String>, String> {
    let sd = xash_kit_card(root, kit, game, "sd-xash-kit.img", 0)?;

    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&kit.image).map_err(|e| format!("{}: {e}", kit.image.display()))?;
    // As `cargo xtask load` sends it: the run's name for its card log,
    // then the image.
    let mut input = rp_loadproto::control_frame("name port-runner");
    input.extend(rp_loadproto::frame(&payload));
    let cf_image = scratch(root, "cf-xash-kit.img")?;
    let cf_drive = drive_arg(root, "ide", &cf_image)?;
    let mut extra: Vec<&str> = Vec::new();
    if cf {
        let data = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 64 * 1024,
            sectors_per_cluster: 8,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        });
        std::fs::write(&cf_image, data).map_err(|e| format!("{}: {e}", cf_image.display()))?;
        extra.extend(["-drive", &cf_drive]);
    }
    let shots = kit_shots(root)?;
    let taps = kit_taps();
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &extra,
            input: Some((&input, "RPL END")),
            during: None,
            then: None,
            timeout: Duration::from_secs(u64::from(crate::xashkit::LIMIT_SECS) + 300),
        },
    )?;
    let mut shots = shots
        .map(|h| h.join().unwrap_or_default())
        .unwrap_or_default();
    shots.extend(
        taps.map(|h| h.join().unwrap_or_default())
            .unwrap_or_default(),
    );
    let (_, log) = output
        .rsplit_once("RPL LOG")
        .ok_or("emu-xash-kit: the loader sent no run log")?;
    let log = log.split("RPL END").next().unwrap_or(log);
    let kept = root.join("target").join("xash-kit").join(if cf {
        "emu-run-log-cf.txt"
    } else {
        "emu-run-log.txt"
    });
    std::fs::write(&kept, log).map_err(|e| format!("{}: {e}", kept.display()))?;
    eprint!("{log}");
    for line in &shots {
        eprintln!("    {line}");
    }
    // The 2700G's last frame kept even when a check below fails (a short
    // play's few frame-rate lines: R309's look at a map is still wanted).
    if let Ok(Some(gpu)) = xash_frame_words(&sd, XASH_GPU_FRAME) {
        let gpu_png = root
            .join("target")
            .join("xash-kit")
            .join("emu-gpu-frame.png");
        let picture = crate::ui_preview::png_rgb(XASH_FRAME.1, XASH_FRAME.2, &rgb565_to_rgb(&gpu));
        let _ = std::fs::write(&gpu_png, picture);
        eprintln!("    the 2700G's last frame: {}", gpu_png.display());
    }
    let mut found = check_xash_kit(log).map_err(|e| format!("{e}:{log}"))?;
    found.extend(shots);
    found.push(format!("the run log: {}", kept.display()));
    // Where the card log went while the runner held the SD controller.
    found.push(
        if log.contains("continuing on the CF card") {
            "the card log moved to the CF card when the runner took the SD controller: every line of the run is on a card as it ends"
        } else if log.contains("[card log paused") {
            "the card log paused when the runner took the SD controller (no CF card): the loader added the rest when the run came back; a reset mid-run would have lost it"
        } else {
            "the card log said nothing of moving or pausing"
        }
        .to_string(),
    );
    let png = root
        .join("target")
        .join("xash-kit")
        .join("emu-last-frame.png");
    match xash_frame(&sd, &png)? {
        true => found.push(format!(
            "the engine's last frame, from the card: {}",
            png.display()
        )),
        false => return Err("emu-xash-kit: no frame on the card".into()),
    }
    // ref_rp step 3: the 2700G's picture of the same frame, and how alike.
    if let Some(gpu) = xash_frame_words(&sd, XASH_GPU_FRAME)? {
        let soft = xash_frame_words(&sd, XASH_FRAME.0)?.unwrap_or_default();
        let gpu_png = png.with_file_name("emu-gpu-frame.png");
        let picture = crate::ui_preview::png_rgb(XASH_FRAME.1, XASH_FRAME.2, &rgb565_to_rgb(&gpu));
        std::fs::write(&gpu_png, picture).map_err(|e| format!("{}: {e}", gpu_png.display()))?;
        let (drawn, close) = frames_alike(&soft, &gpu);
        let total = (XASH_FRAME.1 * XASH_FRAME.2) as usize;
        found.push(format!(
            "the 2700G's picture of the same frame: {}; it drew {drawn} of {total} pixels ({}%), {close} of them ({}%) within a few levels of the software renderer's",
            gpu_png.display(),
            drawn * 100 / total.max(1),
            close * 100 / drawn.max(1)
        ));
    }
    // Where the program spent its time (`-rpsample`), named against the
    // kit's own ELFs: the tool a device run's samples go through.
    let kit_dir = root.join("target").join("xash-kit");
    let samples = xash_card_file(&sd, "/rp-xash/samples.bin")?
        .ok_or("emu-xash-kit: the run wrote no samples (-rpsample)")?;
    let file = kit_dir.join("emu-samples.bin");
    std::fs::write(&file, &samples).map_err(|e| format!("{}: {e}", file.display()))?;
    let elf = kit_dir.join("elf");
    let report = crate::sampled::run(&file, &elf, &elf.join("rp-port-runner"))?;
    let named = report.lines().filter(|l| l.contains("engine: ")).count();
    if named == 0 {
        return Err(format!(
            "emu-xash-kit: no sample named in the engine:\n{report}"
        ));
    }
    let text = kit_dir.join("emu-profile.txt");
    std::fs::write(&text, &report).map_err(|e| format!("{}: {e}", text.display()))?;
    found.push(format!(
        "{}; named: {}",
        report.lines().next().unwrap_or(""),
        text.display()
    ));
    found.push(xash_card_untouched(&sd, game)?);
    Ok(found)
}

/// `cargo xtask hl-tape emu` (K13): a kit whose line replays tapes made on
/// the PC, run as the X51v runs it (the ARM's code, its software floats),
/// to its own end; the engine's log read back from the card. Whether a
/// tape replays exactly on the X51v's arithmetic, before the X51v is free.
///
/// # Errors
/// The card could not be made or the run did not come back.
pub fn boot_xash_tape(
    root: &Path,
    kit: &crate::xashkit::Kit,
    game: &Path,
) -> Result<String, String> {
    boot_xash_card(
        root,
        kit,
        game,
        "sd-xash-tape.img",
        0,
        crate::xashkit::LIMIT_SECS,
    )
    .map(|(text, _)| text)
}

/// A taped recording on the emulated X51v (K13: tapes made on the PC's
/// hardware floats drifted on the X51v's soft floats from c1a1 on; made
/// here, by the ARM build on the emulated CPU, they are the X51v's own):
/// as [`boot_xash_tape`] with `room` more card for the run's tapes and
/// saves and `secs` of play before the boot gives up. Its lines and the
/// card image, for the tapes to be read back ([`xash_card_read`]).
///
/// # Errors
/// As [`boot_xash_tape`].
pub fn record_xash_tape(
    root: &Path,
    kit: &crate::xashkit::Kit,
    game: &Path,
    room: u64,
    secs: u32,
) -> Result<(String, PathBuf), String> {
    boot_xash_card(root, kit, game, "sd-xash-record.img", room, secs)
}

/// A file on an emulated card image left by a run, if it is there.
///
/// # Errors
/// The image can't be read or mounted.
pub fn xash_card_read(sd: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    xash_card_file(sd, path)
}

fn boot_xash_card(
    root: &Path,
    kit: &crate::xashkit::Kit,
    game: &Path,
    name: &str,
    room: u64,
    secs: u32,
) -> Result<(String, PathBuf), String> {
    let sd = xash_kit_card(root, kit, game, name, room)?;
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&kit.image).map_err(|e| format!("{}: {e}", kit.image.display()))?;
    let mut input = rp_loadproto::control_frame("name port-runner");
    input.extend(rp_loadproto::frame(&payload));
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            input: Some((&input, "RPL END")),
            during: None,
            then: None,
            timeout: Duration::from_secs(u64::from(secs) + 300),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map_or("", |(_, l)| l.split("RPL END").next().unwrap_or(l));
    let engine = xash_card_file(&sd, &format!("/{}/game/engine.log", crate::xashkit::FOLDER))?
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    Ok((format!("{log}\n{engine}"), sd))
}

/// `cargo xtask card-check <image>`: the image's first partition (or the
/// whole image) checked read-only by the OS's own checker (K13: a tape on
/// the emulator's card read back as corrupt after a run ended by its time
/// limit with the tape still open).
pub fn card_check(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("card-check <image>".into());
    }
    let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let start = if data.len() > 512 && data[510] == 0x55 && data[511] == 0xAA && data[450] != 0 {
        u32::from_le_bytes([data[454], data[455], data[456], data[457]])
    } else {
        0
    };
    let mut v = rp_fat::AnyVolume::mount(card::Disk(data), start)
        .map_err(|e| format!("{path}: {}", e.name()))?;
    let h = v
        .check(&mut vec![0u8; 4 << 20], &mut vec![0u8; 64 * 1024])
        .map_err(|e| e.name().to_string())?;
    println!(
        "    card-check {path}: {}: {h:?}",
        if h.clean() { "clean" } else { "NOT clean" }
    );
    Ok(())
}

/// The file at `path` on the card image `sd`, if it is there.
fn xash_card_file(sd: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    let data = std::fs::read(sd).map_err(|e| format!("{}: {e}", sd.display()))?;
    let vol = rp_fat::AnyVolume::mount(card::Disk(data), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let (mut work, mut room) = (vec![0u8; 64 * 1024], vec![0u8; 16]);
    let mut files: rp_port::files::Files<'_, card::Disk, 2> =
        rp_port::files::Files::new(vol, &mut work, &mut room);
    let Ok(fd) = files.open(path.as_bytes()) else {
        return Ok(None);
    };
    let mut out = Vec::new();
    let mut piece = vec![0u8; 64 * 1024];
    loop {
        match files.read(fd, &mut piece) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&piece[..n]),
            Err(e) => return Err(format!("{path} on the card image: {e:?}")),
        }
    }
    Ok(Some(out))
}

/// Boots the module runner with the Half-Life port's modules on its card
/// (`cargo xtask emu-xash`) and checks what it said over serial. There
/// are no game files on the card: the engine is expected to start, say
/// its own start-up lines and stop with its own message. `modules` in the
/// order they were placed (the program last). What was found, in lines.
///
/// # Errors
/// The card could not be made, the image never reached its end, or a
/// line the check looks for is missing.
pub fn boot_xash(root: &Path, modules: &[(String, Vec<u8>)]) -> Result<Vec<String>, String> {
    let image = crate::arm_release(root).join("rp-port-runner");
    let card = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (XASH_CARD_BYTES / 512) as u32,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut vol = rp_fat::AnyVolume::mount(card::Disk(card), rp_fat::format::PARTITION_START)
        .map_err(|e| format!("card image: {}", e.name()))?;
    let mut work = vec![0u8; 64 * 1024];
    for (name, bytes) in modules {
        vol.put(&format!("{XASH_FOLDER}/{name}"), bytes, &mut work)
            .map_err(|e| format!("{name} onto the card: {}", e.name()))?;
    }
    vol.put(
        &format!("{XASH_FOLDER}/args.txt"),
        xash_args("").as_bytes(),
        &mut work,
    )
    .map_err(|e| format!("args.txt onto the card: {}", e.name()))?;
    let sd = scratch(root, "sd-xash.img")?;
    std::fs::write(&sd, &vol.device().0).map_err(|e| format!("{}: {e}", sd.display()))?;
    let shot = scratch(root, "xash-screen.ppm")?;
    let _ = std::fs::remove_file(&shot);
    let output = boot(
        root,
        &Boot {
            image: &image,
            // The end of the image's last line (`rp_image::finish`'s stack
            // report), after the engine stopped: the runner's stack is
            // ports/runner/build.rs's 2 MiB.
            marker: "of 2097152 bytes",
            screenshot: Some((&shot, crate::screen::check_panel_screen)),
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            input: None,
            during: None,
            then: None,
            timeout: Duration::from_secs(180),
        },
    )?;
    eprint!("{output}");
    let mut found = check_xash(&output, modules)?;
    // The screen at the end: the runner's panel, saying the run is over.
    let png = xash_screen(root, &shot).map_err(|e| format!("emu-xash: {e}"))?;
    found.push(format!(
        "the screen is the runner's panel (its title, its step line, its clock; nothing else drawn): {}",
        png.display()
    ));
    Ok(found)
}

/// The emulator's screenshot of the runner (`shot`, a PPM) checked as the
/// runner's panel ([`crate::screen::check_panel_screen`]) and written as
/// a picture to look at: where.
fn xash_screen(root: &Path, shot: &Path) -> Result<std::path::PathBuf, String> {
    let ppm = std::fs::read(shot).map_err(|_| "no screenshot was taken".to_string())?;
    let img = crate::screen::parse_ppm(&ppm)?;
    let png = root.join("target").join("xash-modules").join("screen.png");
    std::fs::write(
        &png,
        crate::ui_preview::png_rgb(img.width, img.height, &img.rgb),
    )
    .map_err(|e| format!("{}: {e}", png.display()))?;
    crate::screen::check_panel_screen(&ppm).map_err(|e| format!("{e} ({})", png.display()))?;
    Ok(png)
}

/// Must match `rp_loader::MARKER`.
const LOADER_MARKER: &str = "RPLOAD1 READY";

/// Boot-time budgets (docs/design-brief.md), in milliseconds from an
/// image's entry. The emulator runs in real time on a shared host, so these
/// are loose: they catch a regression of many times, not 10%. The device's
/// numbers are what count, and go in docs/perf.md.
const BOOT_BUDGETS_MS: &[(&str, f64)] = &[
    // The loader: 200 ms of it is the USB detach (the PC must see the
    // device leave); GPIO, the card and the DMA self-test run inside it.
    // Was 742 ms (a 16 MiB beacon fill, then everything in turn), then
    // 504 ms (a fixed 500 ms 2700G settle, replaced by waiting for the
    // hand-off's DMA to stop: `devices::take_mbx`): 204 ms in the emulator.
    ("boot_loader_ready", 260.0),
    // The kernel's frame allocator, page tables and device map.
    ("boot_kernel_tables", 100.0),
];

/// Checks the `BENCH boot_*` lines in `output` against [`BOOT_BUDGETS_MS`]:
/// each named one must be present and within budget.
fn check_boot(output: &str, names: &[&str]) -> Result<(), String> {
    let measured = parse_bench(output);
    for name in names {
        let budget = BOOT_BUDGETS_MS
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| *b)
            .ok_or_else(|| format!("no boot budget for {name}"))?;
        let ms = measured
            .iter()
            .find(|r| r.name == *name)
            .map(|r| r.ns / 1e6)
            .ok_or_else(|| format!("boot time: no `BENCH {name}` line"))?;
        if ms > budget {
            return Err(format!(
                "boot time: {name} took {ms:.1} ms, over its {budget} ms budget"
            ));
        }
        eprintln!("    boot time {name}: {ms:.1} ms (budget {budget} ms)");
    }
    Ok(())
}

/// How long rp-blend holds each stage (kept in step with the image).
const RP_BLEND_STAGE_SECONDS: u32 = 15;

/// The noise-source measurement (rp-noise, ADR-0029): under the loader it
/// must read the clocks, collect every source, save each to the card
/// whole (1,000,000 16-bit samples), append its restart row to the rows
/// already there, and return. The emulator's timing comes from the PC, so
/// its numbers say nothing about the Axim's noise (docs/hw/emulator.md):
/// this checks the plumbing only.
/// The ways rp-noise tries to run an OS timer channel must count as they
/// did on the X51v with the probe's match at 10 (the card log of
/// 2026-12-11 06:15, R684): without `OMCRx` bit 6 (P) a channel counts to
/// its match and stops there; with the count written before the mode it
/// never starts; `0x01` (no channel counter of its own) doesn't count;
/// `0xC1` counts on at 32,768 Hz (~65 in 2 ms); `0x82` (1 kHz) counts ~2,
/// short of its match. An emulator that counts every way past its match
/// (rp-v0.13.0 and older), or that stops `0x81` before it starts (the table
/// it modelled from 2026-10-15 to R684), fails here.
fn noise_timer_ways(log: &str) -> Result<(), String> {
    #[derive(Clone, Copy)]
    enum Want {
        /// Counted to the probe's match (10) and stopped.
        AtMatch,
        /// Never moved.
        Still,
        /// Counted on at the 32 kHz clock.
        Runs,
        /// The 1 kHz clock's 2 ms (a tick either side for the PC's timing).
        Slow,
    }
    const WAYS: &[(&str, Want)] = &[
        ("channel 5 OMCR 0x81 mode first", Want::AtMatch),
        ("channel 5 OMCR 0x81 counter first", Want::Still),
        ("channel 5 OMCR 0x01 mode first", Want::Still),
        ("channel 5 OMCR 0xc1 mode first", Want::Runs),
        ("channel 5 OMCR 0x82 mode first", Want::Slow),
        ("channel 5 OMCR 0x84 mode first", Want::AtMatch),
        ("channel 6 OMCR 0x81 mode first", Want::AtMatch),
        ("channel 8 OMCR 0x81 mode first", Want::AtMatch),
        ("channel 11 OMCR 0x81 mode first", Want::AtMatch),
    ];
    for &(way, want) in WAYS {
        let prefix = format!("timer: {way}:");
        let line = log
            .lines()
            .find(|l| l.trim_start().starts_with(&prefix))
            .ok_or_else(|| format!("noise: the run log has no `{prefix}`:{log}"))?;
        // "... count {c0} -> {c1} in 2 ms ..."
        let (c0, c1) = line
            .split_once(", count ")
            .and_then(|(_, r)| r.split_once(" in "))
            .and_then(|(r, _)| r.split_once(" -> "))
            .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
            .ok_or_else(|| format!("noise: can't read the counts in `{line}`"))?;
        let counted = c1.wrapping_sub(c0);
        let (ok, x51v) = match want {
            Want::AtMatch => (c1 == 10, "counted to its match, 10, and stopped"),
            Want::Still => (counted == 0, "never counted"),
            Want::Runs => ((40..=100).contains(&counted), "counted ~65"),
            Want::Slow => ((1..=4).contains(&counted), "counted ~2"),
        };
        if !ok {
            return Err(format!(
                "noise: {way} counted {c0} -> {c1} in 2 ms; on the X51v it {x51v} (2026-12-11, R684): `{line}`"
            ));
        }
    }
    Ok(())
}

pub fn boot_loader_noise(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-noise.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-noise"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    // Two restart rows from "earlier runs": the run must keep them and add
    // its own after them.
    let earlier: Vec<u8> = (0..2000u32).map(|i| (i * 7) as u8).collect();
    let image = noise_card(&[("rpnoise/noise-ri.bin", &earlier)])?;
    let sd = scratch(root, "sd-noise.img")?;
    std::fs::write(&sd, &image).map_err(|e| format!("{}: {e}", sd.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RETROPANE-NOISE: done")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("noise: never came back to the loader")?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!("noise: didn't return cleanly:{log}"));
    }
    for want in [
        "clocks: OSCC",
        "clocks: core measured",
        "card: ready",
        "timer: sampling with channel 5, OMCR 0xc1",
        "A interrupt (cycles between 32 kHz tick interrupts): 1000000 samples",
        "A spaced (cycles across 16 tick interrupts, low 16 bits): 100000 samples",
        "ticks missed and resynchronised:",
        "B one-clock (cycles for 64 SDRAM reads): 1000000 samples",
        "T TEMP0: 1000000 samples",
        "T VBAT: 1000000 samples",
        "T AUX: 1000000 samples",
        "T TEMP1: 1000000 samples",
        // The emulator's ticks follow the PC's clock: never a healthy run,
        // so the restart test must refuse the row (ADR-0029 R6); the
        // append itself is host-tested (`append_row`).
        "noise-ri.bin: row REFUSED (unhealthy run",
        "noise.txt: saved",
        "RETROPANE-NOISE: done",
    ] {
        if !log.contains(want) {
            return Err(format!("noise: the run log has no `{want}`:{log}"));
        }
    }
    noise_timer_ways(log)?;
    let spaced = card_file(&sd, "rpnoise/noise-as.bin")?;
    if spaced.len() != 200_000 {
        return Err(format!(
            "noise: noise-as.bin is {} bytes, want 200,000",
            spaced.len()
        ));
    }
    for name in [
        "noise-ai.bin",
        "noise-b.bin",
        "noise-t0.bin",
        "noise-vb.bin",
        "noise-ax.bin",
        "noise-t1.bin",
    ] {
        let data = card_file(&sd, &format!("rpnoise/{name}"))?;
        if data.len() != 2_000_000 {
            return Err(format!(
                "noise: {name} is {} bytes, want 2,000,000",
                data.len()
            ));
        }
    }
    let rows = card_file(&sd, "rpnoise/noise-ri.bin")?;
    if rows[..] != earlier[..] {
        return Err(format!(
            "noise: noise-ri.bin is {} bytes, want the 2 earlier rows untouched (row refused)",
            rows.len()
        ));
    }
    // Everything in its own folder (the card is shared): nothing in the root.
    for name in ["noise-ri.bin", "noise-ai.bin", "noise.txt"] {
        if card_file(&sd, name).is_ok() {
            return Err(format!(
                "noise: wrote {name} in the card's root, outside rpnoise/"
            ));
        }
    }
    let text = card_file(&sd, "rpnoise/noise.txt")?;
    if !String::from_utf8_lossy(&text).contains("MCV min-entropy") {
        return Err("noise: noise.txt has no summaries".into());
    }
    // Quick mode: with `rpnoise/noise-quick.txt` on the card, only the restart row.
    let image = noise_card(&[
        ("rpnoise/noise-quick.txt", b"restart rows only"),
        ("rpnoise/noise-ri.bin", &earlier[..1000]),
    ])?;
    std::fs::write(&sd, &image).map_err(|e| format!("{}: {e}", sd.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RETROPANE-NOISE: done")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(120),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("noise quick: never came back to the loader")?;
    for want in [
        "quick mode (noise-quick.txt)",
        "noise-ri.bin: row REFUSED (unhealthy run",
    ] {
        if !log.contains(want) {
            return Err(format!("noise quick: the run log has no `{want}`:{log}"));
        }
    }
    if log.contains("B one-clock") || crashed(log) {
        return Err(format!(
            "noise quick: did more than the restart row, or crashed:{log}"
        ));
    }
    let rows = card_file(&sd, "rpnoise/noise-ri.bin")?;
    if rows[..] != earlier[..1000] {
        return Err(format!(
            "noise quick: noise-ri.bin is {} bytes, want it untouched (row refused)",
            rows.len()
        ));
    }
    eprintln!(
        "    noise OK: clocks read, the 32 kHz ticks taken as interrupts (every tick and spaced), the other sources collected and saved whole, the restart row refused as unhealthy (the emulator's ticks are the PC's) and the file untouched, quick mode does only that, back at the loader"
    );
    Ok(())
}

/// The USB disconnect hunt (rp-unplug, docs/hw/udc.md T4): every candidate
/// tried and undone, the host controller's port 2 reached, the run back at
/// the loader with no fault. The emulator can't say which candidate
/// disconnects on the device (its pull-up isn't modelled): this only proves
/// the image is safe to send.
pub fn boot_loader_unplug(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-unplug.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-unplug"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((
                &rp_loadproto::frame(&payload),
                "RetroPane 26 USB disconnect hunt",
            )),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(240),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("unplug: never came back to the loader")?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!("unplug: didn't return cleanly:{log}"));
    }
    for want in [
        "UDC on, UP2OCR",
        "UP2OCR was",
        "host controller SE0 on port 2 at",
        "UP2OCR 0 with the UDC off at",
        "RETROPANE-UNPLUG-DONE",
    ] {
        if !log.contains(want) {
            return Err(format!("unplug: the run log has no `{want}`:{log}"));
        }
    }
    eprintln!("    unplug OK: every candidate tried and undone, back at the loader");
    Ok(())
}

/// The clocks test image (rp-clocks, ADR-0031): runs under the loader and
/// returns by itself. Every operating point is visited and the starting
/// clocks and voltage code put back; the image must come back without a
/// fault and print its verdict. Which checks the emulator can pass depends
/// on what the fork models (docs/hw/emulator.md, "PXA270 clocks"): the
/// log is shown for reading, and a fault, a panic or no verdict fail.
pub fn boot_loader_clocks(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-clocks.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-clocks"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RETROPANE-CLOCKS: ")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(300),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("clocks: never came back to the loader")?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!("clocks: didn't return cleanly:{log}"));
    }
    for want in ["C1 as found", "C2 624 MHz", "end: CCCR", " checks, "] {
        if !log.contains(want) {
            return Err(format!("clocks: the run log has no `{want}`:{log}"));
        }
    }
    // A fork that models the clocks (the cycle counter at the core clock,
    // CCSR latched at F, WM's voltage pins: branch pxa-clocks) must pass
    // every check, with every point visited.
    let modelled = log.contains("ok  cycle counter agrees");
    if modelled {
        if !log.contains(" checks, 0 BAD") || log.contains("skipped") {
            return Err(format!(
                "clocks: the modelled clocks must pass every check:{log}"
            ));
        }
        eprintln!("    clocks OK: every point visited, every check passed on the modelled clocks");
    } else {
        eprintln!("    clocks: returned cleanly; run log:{log}");
    }
    clocks_fault_path(root, &loader, modelled)?;
    clocks_past_rating(root, &loader, modelled)
}

/// `rp-clocks` stage C2b (`RP_CLOCKS_OC`, C2's test past 624 MHz, one
/// second of checks a step here): it returns cleanly with every step
/// logged and the clocks put back; on a fork that models the clocks, every
/// check passes.
fn clocks_past_rating(root: &Path, loader: &Path, modelled: bool) -> Result<(), String> {
    let bin = variant_image_envs(
        root,
        "rp-clocks",
        &[("RP_CLOCKS_OC", "1"), ("RP_CLOCKS_OC_SHORT", "1")],
    )?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RETROPANE-CLOCKS: ")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(300),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("clocks C2b: never came back to the loader")?;
    if crashed(log) || log.contains("did not return") {
        return Err(format!("clocks C2b: didn't return cleanly:{log}"));
    }
    for want in [
        "C2b (approval 2026-10-30)",
        "C2b 624 (the control) MHz",
        "end: CCCR",
        " checks, ",
    ] {
        if !log.contains(want) {
            return Err(format!("clocks C2b: the run log has no `{want}`:{log}"));
        }
    }
    if log.contains("C2 624 MHz") {
        return Err(format!("clocks C2b: C2 ran too:{log}"));
    }
    if modelled && !log.contains(" checks, 0 BAD") {
        return Err(format!(
            "clocks C2b: the modelled clocks must pass every check:{log}"
        ));
    }
    eprintln!("    clocks C2b OK: the stage ran, returned cleanly, the clocks put back");
    Ok(())
}

/// `rp-clocks` run F (quality audit C31): `CCCR` asking for another point,
/// the clocks saved so, then a data abort; the crash path's put-back must
/// keep the point running and log its checks before the crash report.
fn clocks_fault_path(root: &Path, loader: &Path, modelled: bool) -> Result<(), String> {
    let bin = variant_image(root, "rp-clocks", ("RP_CLOCKS_FAULT", "1"))?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RETROPANE-CLOCKS: run F")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(120),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("clocks run F: never came back to the loader")?;
    // The order the crash path promises: the put-back's lines, then the
    // fault's.
    let put_back = log.find("F5 put back by the crash path");
    let fault = log.find("FAULT DataAbort");
    match (put_back, fault) {
        (Some(p), Some(f)) if p < f => {}
        _ => {
            return Err(format!(
                "clocks run F: wanted the put-back's lines, then the data abort's report:{log}"
            ));
        }
    }
    for want in [
        "F2 CCCR asks for 2N 2",
        "F3 saved with CCCR",
        "F6 end",
        "run F: ",
    ] {
        if !log.contains(want) {
            return Err(format!("clocks run F: the run log has no `{want}`:{log}"));
        }
    }
    if modelled && !log.contains("run F: 13 checks, 0 BAD") {
        return Err(format!(
            "clocks run F: the modelled clocks must pass every check:{log}"
        ));
    }
    eprintln!("    clocks run F OK: the fault path put the running point back and CCCR as found");
    Ok(())
}

/// Takes a screendump each guest second until `check` passes (the step
/// it looks for is up), `secs` at most; the last one is kept beside `shot`
/// as `<shot>-<tag>.ppm` for a person to look at. The image's steps start
/// after work whose length depends on the emulator's speed, so the check
/// waits for the picture instead of a time.
/// A gpubench run that refused cleanly because the clocks start at 0 (the
/// release fork: Windows Mobile's COREPLL never modelled), with nothing
/// else run: no render measured, so no other part's checks are skipped.
fn gpubench_refused_clocks(log: &str) -> bool {
    log.contains("  as found: COREPLL 0x0,")
        && log.contains("not Windows Mobile's clock and bus timing: nothing changed")
        && log.contains("RETROPANE-GPUBENCH: done, 0 renders measured")
}

fn gpubench_until(
    mon: &mut crate::screen::Monitor,
    guest: &str,
    shot: &Path,
    secs: u32,
    tag: &str,
    check: &dyn Fn(&crate::screen::Image) -> Result<(), String>,
) -> Result<(), String> {
    let mut last = String::from("no screendump");
    for _ in 0..secs {
        guest_hold(mon, 1000, "gpubench: waiting for the picture")?;
        let _ = std::fs::remove_file(shot);
        mon.screendump(guest, shot)?;
        let data = std::fs::read(shot).map_err(|e| e.to_string())?;
        let img = crate::screen::parse_ppm(&data)?;
        let _ = std::fs::write(shot.with_extension(format!("{tag}.ppm")), &data);
        match check(&img) {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(format!("{last} (after {secs} s of screendumps)"))
}

/// Pixel `(x, y)` is the colour `want` names channel by channel (1 bright,
/// 0 dark): what a test card or a flat fill shows, with room for the
/// colour conversion.
fn gpubench_expect(
    img: &crate::screen::Image,
    what: &str,
    x: u32,
    y: u32,
    want: (u8, u8, u8),
) -> Result<(), String> {
    let i = ((y * img.width + x) * 3) as usize;
    let got = (img.rgb[i], img.rgb[i + 1], img.rgb[i + 2]);
    let ok = |c: u8, on: u8| if on == 1 { c >= 150 } else { c <= 110 };
    if ok(got.0, want.0) && ok(got.1, want.1) && ok(got.2, want.2) {
        Ok(())
    } else {
        Err(format!(
            "gpubench: {what} at ({x},{y}) is {got:?}, should be {want:?} (1 bright, 0 dark)"
        ))
    }
}

/// The 2700G bus-timing experiment (rp-cs3bus, docs/research/memory-
/// timing.md §7): runs under the loader and returns. The emulator doesn't
/// model bus timing (every step reads right), so this checks the plumbing:
/// with `MSC1` as Windows Mobile leaves it, every step runs with its 2D
/// fill, the soak runs at two steps looser than the tightest, and `MSC1`
/// is put back; with any other `MSC1` it refuses and changes nothing.
/// R71's bus check (`rp-cs3bus` built with `RP_CS3BUS_SELFTEST`, two
/// seconds of warm traffic): the fork models no bus timing, so every check
/// passes and 7/2/0 is picked; the run's shape and the restore are checked.
///
/// Then the negative control (`RP_CS3BUS_CANDIDATE=420`, the ruling packet of
/// 2026-10-29): the same check with 4/2/0 tried in place of 7/2/0. The fork
/// reads right at any timing, so here it passes too: only its shape (the
/// candidate named in every step and the pick) is checked; the X51v must
/// show the misses.
fn cs3bus_selftest(root: &Path, dir: &Path, loader: &Path) -> Result<(), String> {
    cs3bus_selftest_one(root, dir, loader, None)?;
    cs3bus_selftest_one(root, dir, loader, Some("420"))
}

fn cs3bus_selftest_one(
    root: &Path,
    dir: &Path,
    loader: &Path,
    candidate: Option<&str>,
) -> Result<(), String> {
    let mut envs = vec![("RP_CS3BUS_SELFTEST", "1"), ("RP_CS3BUS_WARM_SECS", "2")];
    if let Some(c) = candidate {
        envs.push(("RP_CS3BUS_CANDIDATE", c));
    }
    let img = variant_image_envs(root, "rp-cs3bus", &envs)?;
    let _ = dir;
    let payload = std::fs::read(&img).map_err(|e| format!("{}: {e}", img.display()))?;
    let output = boot(
        root,
        &Boot {
            image: loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RPL OK sha256")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("cs3bus self-test: never came back to the loader")?;
    if log.contains("MSC1 not as expected: nothing changed") {
        eprintln!("    cs3bus self-test OK: MSC1 isn't Windows Mobile's here, nothing changed");
        return Ok(());
    }
    let (cold, warm, pick) = if candidate.is_some() {
        (
            "4/2/0 cold (MSC1 ",
            "warm traffic at 4/2/0: ",
            "self-test pick: (4, 2, 0) (4/2/0 passed cold and warm); the default passed",
        )
    } else {
        (
            "7/2/0 cold (MSC1 ",
            "warm traffic at 7/2/0: ",
            "self-test pick: (7, 2, 0) (7/2/0 passed cold and warm); the default passed",
        )
    };
    for want in [
        "cs3bus self-test (R71): six patterns over 512 KiB",
        "default 7/3/1 (MSC1 ",
        cold,
        warm,
        pick,
        "MSC1 restored 24842481",
        "RETROPANE-CS3BUS-DONE",
    ] {
        if crashed(log) || !log.contains(want) {
            return Err(format!("cs3bus self-test: the log has no `{want}`:{log}"));
        }
    }
    eprintln!(
        "    cs3bus self-test OK ({}): both checks clean (no bus timing modelled), the candidate picked, MSC1 put back",
        candidate.unwrap_or("720")
    );
    Ok(())
}

pub fn boot_loader_cs3bus(root: &Path) -> Result<(), String> {
    if !device_has(root, "intel-2700g", "mbx-2d") {
        eprintln!("    cs3bus: skipped (this emulator release doesn't model the MBX 2D engine)");
        return Ok(());
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-cs3bus.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-cs3bus"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RPL OK sha256")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("cs3bus: never came back to the loader")?;
    if crashed(log) || !log.contains("RETROPANE-CS3BUS-DONE") {
        return Err(format!("cs3bus: didn't finish cleanly:{log}"));
    }
    cs3bus_selftest(root, &dir, &loader)?;
    if log.contains("MSC1 not as expected: nothing changed") {
        eprintln!(
            "    cs3bus OK: the emulator's MSC1 isn't Windows Mobile's, and it refused to change anything"
        );
        return Ok(());
    }
    // The fork doesn't model bus timing, so every point passes and has the
    // margin; the soak's point is the fastest flush, which the host's
    // timing picks, so any point past Windows Mobile's is accepted.
    for want in [
        "every point ran",
        "grid: 54 of 54 points passed, 54 with the margin",
        "soak at point ",
        " 0 misses",
        "MSC1 restored 24842481",
    ] {
        if !log.contains(want) {
            return Err(format!("cs3bus: the run log has no `{want}`:{log}"));
        }
    }
    eprintln!("    cs3bus OK: every point of the grid and the soak ran, MSC1 put back");
    Ok(())
}

/// The CPLD bus-timing test (rp-cpldbus, reminder R8): started by the
/// loader, it must walk every read step to the PXA27x's VLIO minimum (the
/// emulator's CPLD is never misread: timing isn't modelled), every step
/// clean, and put Windows Mobile's `MSC2` back; with any other `MSC2` it
/// refuses and changes nothing.
pub fn boot_loader_cpldbus(root: &Path) -> Result<(), String> {
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-cpldbus.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-cpldbus"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RPL OK sha256")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let log = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l)
        .ok_or("cpldbus: never came back to the loader")?;
    if crashed(log) || !log.contains("RETROPANE-CPLDBUS-DONE") {
        return Err(format!("cpldbus: didn't finish cleanly:{log}"));
    }
    if log.contains("MSC2 not as expected: nothing changed") {
        eprintln!(
            "    cpldbus OK: the emulator's MSC2 isn't Windows Mobile's, and it refused to change anything"
        );
        return Ok(());
    }
    let steps = log
        .lines()
        .filter(|l| l.starts_with('A') && l.contains(" RRR ") && l.contains(" wrong of "))
        .count();
    if steps != 32 {
        return Err(format!("cpldbus: {steps} read steps, not 32:{log}"));
    }
    for line in log.lines().filter(|l| l.contains(" wrong of ")) {
        if !line.contains(", 0 wrong of ") {
            return Err(format!("cpldbus: {line}"));
        }
    }
    for want in [
        "A done: the shortest clean RDF 3 RDN 2 RRR 0 (9 clocks against 106)",
        "cpldbus done; MSC2 restored 7FF47FFC",
    ] {
        if !log.contains(want) {
            return Err(format!("cpldbus: the run log has no `{want}`:{log}"));
        }
    }
    eprintln!("    cpldbus OK: all 32 read steps clean, MSC2 put back");
    Ok(())
}

/// One `rp-gpubench` run for [`boot_loader_gpubench`]: its name, image,
/// wanted log lines, whether they need the 3D model, and its key presses
/// (guest ms before the first, between them, how many).
type GpubenchRun<'a> = (&'a str, &'a PathBuf, &'a [&'a str], bool, (u32, u32, u32));

/// Registers as plain storage: the emulator's 2700G from reset.
#[derive(Default)]
struct RegFile(std::collections::HashMap<usize, u32>);

impl rp_hal_api::RegisterBus for RegFile {
    fn read32(&mut self, offset: usize) -> u32 {
        self.0.get(&offset).copied().unwrap_or(0)
    }

    fn write32(&mut self, offset: usize, value: u32) {
        self.0.insert(offset, value);
    }
}

/// How long rp-picture shows its picture (kept in step with the image).
const fn rp_picture_seconds() -> u32 {
    20
}

/// What rp-picture shows: `local/concept/picture.rgb565`, or the generated
/// gradient its build uses when that's absent.
fn expected_picture(root: &Path) -> Result<Vec<u8>, String> {
    const BYTES: usize = 480 * 640 * 2;
    match std::fs::read(root.join("local/concept/picture.rgb565")) {
        Ok(p) if p.len() == BYTES => Ok(p),
        Ok(p) => Err(format!("local/concept/picture.rgb565: {} bytes", p.len())),
        Err(_) => {
            let mut v = Vec::with_capacity(BYTES);
            for y in 0..640u32 {
                for x in 0..480u32 {
                    let px = ((x * 31 / 479) << 11) | ((y * 63 / 639) << 5) | (31 - y * 31 / 639);
                    v.extend_from_slice(&(px as u16).to_le_bytes());
                }
            }
            Ok(v)
        }
    }
}

/// Windows Mobile's shared CPLD shadow table as it is in RAM at HaRET's
/// hand-off (docs/hw/cpld.md "Shadow at hand-over"; slots in Windows
/// Mobile's order: 0x02, 0x10, 0x12, 0x14, 0x16, 0x18, 0x1A, 0x1C, 0x1E,
/// 0x08), as QEMU arguments that put it there before the loader starts:
/// the emulator otherwise starts from reset, with nothing in RAM. The
/// values measured on the X51v (`rp-handover`, 2026-10-16), the same the
/// emulated CPLD's latches start with: backlight on, the SD and CF slots
/// powered.
fn wm_cpld_table_args() -> Vec<String> {
    wm_cpld_table_args_wifi(false)
}

/// [`wm_cpld_table_args`] with Windows Mobile's Wi-Fi on or off. Off is the
/// measured hand-over (the power-down's state: `0x02` bit 6 set, the other
/// four power bits clear; the X51v's `rp-wifiprobe`, 2026-12-07). On sets
/// the five power-sequence bits (cpld.md "Wi-Fi (ACX100) power-up"), as the
/// emulated CPLD's `wifi-on` does: a Claim until a run with the radio on
/// reads it (R444).
fn wm_cpld_table_args_wifi(wifi: bool) -> Vec<String> {
    wm_cpld_table_args_radios(wifi, false)
}

/// [`wm_cpld_table_args_wifi`] with Bluetooth on as well: its two power
/// stages (`0x16` bit 3, `0x10` bit 2) and its reset released (`0x18` bit
/// 0), as Dell's power-up leaves them (bluetooth.md), as the emulated
/// CPLD's `bt-on` does.
fn wm_cpld_table_args_radios(wifi: bool, bt: bool) -> Vec<String> {
    const TABLE: u32 = 0xA800_1320;
    let mut slots: [u32; 10] = [
        0x00FD, 0x1000, 0x000F, 0x0008, 0x0003, 0x0004, 0x0006, 0x000C, 0, 0,
    ];
    if wifi {
        slots[0] |= 0x0040; // 0x02
        slots[1] |= 0x2008; // 0x10
        slots[4] |= 0x0004; // 0x16
        slots[7] |= 0x0001; // 0x1C
    }
    if bt {
        slots[1] |= 0x0004; // 0x10
        slots[4] |= 0x0008; // 0x16
        slots[5] |= 0x0001; // 0x18
    }
    slots
        .iter()
        .enumerate()
        .filter(|(_, v)| **v != 0)
        .flat_map(|(i, v)| {
            [
                "-device".to_string(),
                format!(
                    "loader,addr={:#x},data={v:#x},data-len=4",
                    TABLE + 4 * i as u32
                ),
            ]
        })
        .collect()
}

/// An image built with one of its build-time switches set (`env` = `(name,
/// value)`), in its own target folder so the plain build stays as it is;
/// the raw file to load.
fn variant_image(root: &Path, image: &str, env: (&str, &str)) -> Result<PathBuf, String> {
    variant_image_with(root, image, env, None)
}

/// [`variant_image`] with a second switch `also` set (its own folder too).
fn variant_image_with(
    root: &Path,
    image: &str,
    env: (&str, &str),
    also: Option<(&str, &str)>,
) -> Result<PathBuf, String> {
    match also {
        Some(a) => variant_image_envs(root, image, &[env, a]),
        None => variant_image_envs(root, image, &[env]),
    }
}

/// [`variant_image`] built with every one of `envs` (named by their keys,
/// joined: one or two keys name it as [`variant_image_with`] always did).
/// A variant image whose build waits until a check needs it: its image
/// and build variables, by the binary's path.
type Deferred = std::collections::HashMap<PathBuf, (String, Vec<(String, String)>)>;

std::thread_local! {
    /// While `Some`, [`variant_image_envs`] only names the binary and
    /// records its build here ([`variant_built`] builds it): `emu-gpubench`
    /// with `RETROPANE_GPUBENCH_RUNS` builds only the runs it runs (all
    /// ~127 variants rebuilt one by one took most of a one-run check).
    static DEFERRED: std::cell::RefCell<Option<Deferred>> = const { std::cell::RefCell::new(None) };
}

/// The binary at `bin` built now if its build was deferred (a no-op
/// otherwise).
fn variant_built(root: &Path, bin: &Path) -> Result<(), String> {
    let job = DEFERRED.with(|d| d.borrow_mut().as_mut().and_then(|m| m.remove(bin)));
    let Some((image, envs)) = job else {
        return Ok(());
    };
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let built = variant_image_build(root, &image, &envs)?;
    if built != bin {
        return Err(format!("{}: built as {}", bin.display(), built.display()));
    }
    Ok(())
}

fn variant_image_envs(root: &Path, image: &str, envs: &[(&str, &str)]) -> Result<PathBuf, String> {
    let deferred = DEFERRED.with(|d| {
        d.borrow_mut().as_mut().map(|m| {
            let out =
                emu_dir(root).map(|dir| dir.join(format!("{image}-{}.bin", variant_name(envs))));
            if let Ok(out) = &out {
                let job = envs
                    .iter()
                    .map(|&(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                m.insert(out.clone(), (image.to_string(), job));
            }
            out
        })
    });
    match deferred {
        Some(out) => out,
        None => variant_image_build(root, image, envs),
    }
}

/// A variant's name: its variables' names, joined.
fn variant_name(envs: &[(&str, &str)]) -> String {
    // (four names or more without their common start: the folders cargo
    // makes under one pass Windows' 260 characters in a deep worktree)
    let short = envs.len() > 3;
    envs.iter()
        .map(|e| match e.0.strip_prefix("RP_TODAY_") {
            Some(n) if short => n,
            _ => e.0,
        })
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase()
}

/// [`variant_image_envs`]'s build: the image with `envs` set, its size
/// checked, its binary and ELF beside the other images.
fn variant_image_build(root: &Path, image: &str, envs: &[(&str, &str)]) -> Result<PathBuf, String> {
    let name = variant_name(envs);
    // (as `cargo xtask emu`'s own: a run by hand of the image as built,
    // while the code is worked on)
    let ready = emu_dir_built(root).join(format!("{image}-{name}.bin"));
    if std::env::var_os("RP_EMU_BUILT").is_some() && ready.exists() {
        eprintln!("    {}: as already built (RP_EMU_BUILT)", ready.display());
        // (its ELF has the run log's words: looked for beside this run's)
        let here = emu_dir(root)?.join(format!("{image}-{name}.elf"));
        let elf = ready.with_extension("elf");
        if here != elf {
            std::fs::copy(&elf, &here).map_err(|e| format!("{}: {e}", elf.display()))?;
        }
        return Ok(ready);
    }
    let mut cmd = Command::new("cargo");
    // A long name's folder is cut short, its check sum in place of the rest:
    // the linker on Windows opens no path past 260 characters.
    let folder = if name.len() > 64 {
        let sum = name
            .bytes()
            .fold(5381_u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
        format!("{}-{sum:08x}", &name[..40])
    } else {
        name.clone()
    };
    let dir = crate::frame_pointer_build(&mut cmd, image, &variants_dir(&folder));
    crate::with_local_inputs(&mut cmd);
    cmd.current_dir(root);
    for &(k, v) in envs {
        cmd.env(k, v);
    }
    // The user programs `cargo xtask` packaged beside the main build
    // (`<name>.pe`, embedded by images such as the kernel at build time):
    // the variant's own folder gets them too, or it embeds them empty.
    let variant_release = root.join(&dir).join("armv5te-x51v-none-eabi/release");
    std::fs::create_dir_all(&variant_release)
        .map_err(|e| format!("{}: {e}", variant_release.display()))?;
    for name in crate::userimg::IMAGES {
        let pe = crate::arm_release(root).join(format!("{name}.pe"));
        if pe.exists() {
            let to = variant_release.join(format!("{name}.pe"));
            std::fs::copy(&pe, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    // The code that ships (ADR-0015), Thumb or ARM.
    let (spec, folder) = crate::target_of(image);
    run(cmd.args([
        "build",
        "--release",
        "--target",
        spec,
        "-Zbuild-std=core,alloc,compiler_builtins",
        "-Zjson-target-spec",
        "-q",
        "-p",
        image,
        "--target-dir",
        &dir,
    ]))?;
    let elf = root.join(&dir).join(folder).join("release").join(image);
    crate::size::check_variant(&elf, image)?;
    crate::stacks::check_variant(&elf, image)?;
    let out = emu_dir(root)?.join(format!("{image}-{name}.bin"));
    crate::sdkit::raw_binary(&elf, &out)?;
    // The ELF beside it, for its addresses (`check_chain`, `symbols`).
    let kept = out.with_extension("elf");
    std::fs::copy(&elf, &kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    Ok(out)
}

/// The backlight through the loader: `backlight 30` must fade PWM0 to the
/// perceptual 30% (9% duty: 38 of RetroPane's 432 counts, prescale 0: the
/// same 30.09 kHz as Windows Mobile's 216 at prescale 1) and `backlight 100` to full
/// duty, checked in the emulator's PWM registers through the monitor.
pub fn boot_loader_backlight(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) || !device_has(root, "pxa27x-pwm", "dcr0") {
        eprintln!("    backlight: skipped (no USB or PWM model)");
        return Ok(());
    }
    let loader = raw_image(root, "rp-loader")?;
    let args = usb_args(9);
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let port = monitor_port();
    let check = || -> Result<(), String> {
        let mut s = usb_connect(9)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 10)?;
        // An idle loader sleeps between polls, and still answers at once.
        guest_hold(
            &mut crate::screen::Monitor::connect(monitor_port())?,
            2000,
            "backlight",
        )?;
        let asked = Instant::now();
        s.write_all(&rp_loadproto::control_frame("drive status"))
            .map_err(|e| e.to_string())?;
        let reply = usb_read_until(&mut s, "%\r\n", 10)?;
        let took = asked.elapsed();
        let idle: u32 = reply
            .rsplit("idle ")
            .next()
            .and_then(|t| t.split('%').next())
            .and_then(|n| n.trim().parse().ok())
            .ok_or_else(|| format!("no idle share in {reply:?}"))?;
        if idle < 80 || took > Duration::from_millis(500) {
            return Err(format!("idle loader: {idle}% asleep, answered in {took:?}"));
        }
        eprintln!(
            "    idle OK: the waiting loader was {idle}% asleep and answered in {} ms",
            took.as_millis()
        );
        // Boot time by stage (`handoff`): each stage ends after the one
        // before it, and all before the 2700G is taken and the loader ready.
        s.write_all(&rp_loadproto::control_frame("handoff"))
            .map_err(|e| e.to_string())?;
        let reply = usb_read_until(
            &mut s, " ms
", 10,
        )?;
        let after = |key: &str| -> Option<u32> {
            reply
                .split(key)
                .nth(1)?
                .split(" ms")
                .next()?
                .trim()
                .parse()
                .ok()
        };
        let times = [
            after("card "),
            after("dma+fat "),
            after("cf "),
            after("2700G at "),
            after("ready at "),
        ];
        if times.iter().any(Option::is_none) || !times.windows(2).all(|w| w[0] <= w[1]) {
            return Err(format!(
                "handoff: stages missing or out of order in {reply:?}"
            ));
        }
        eprintln!("    boot stages OK: {}", reply.trim());
        s.write_all(&rp_loadproto::control_frame("backlight 30"))
            .map_err(|e| e.to_string())?;
        usb_read_until(&mut s, "RPL OK backlight 30% (duty 38/432)", 10)?;
        let mut mon = crate::screen::Monitor::connect(port)?;
        let dcr = mon.query("qom-get /machine/peripheral/pwm dcr0")?;
        let pcr = mon.query("qom-get /machine/peripheral/pwm pcr0")?;
        let cr = mon.query("qom-get /machine/peripheral/pwm cr0")?;
        if dcr != "38" || pcr != "431" || cr != "0" {
            return Err(format!(
                "backlight: PWM0 duty {dcr}, period {pcr}, prescale {cr}; wanted 38, 431, 0"
            ));
        }
        s.write_all(&rp_loadproto::control_frame("backlight 100"))
            .map_err(|e| e.to_string())?;
        usb_read_until(&mut s, "RPL OK backlight 100% (duty 432/432)", 10)?;
        let dcr = mon.query("qom-get /machine/peripheral/pwm dcr0")?;
        if dcr != "1024" {
            return Err(format!("backlight: 100% isn't full duty (DCR {dcr})"));
        }
        // The power button, if this emulator has it: a press turns the
        // screen off, the next brings it back at the level it had.
        if device_has_runtime(&mut mon, "/machine/peripheral/power", "pressed") {
            s.write_all(&rp_loadproto::control_frame("backlight 60"))
                .map_err(|e| e.to_string())?;
            usb_read_until(&mut s, "RPL OK backlight 60%", 10)?;
            // Held until the duty reads `want` (the loader fades on the
            // press), never for a fixed time: a busy host gives the loader
            // few polls per second, as emu-today's taps showed. The gap
            // after the release is the loader's to see it (no debounce on
            // a release; nothing to watch for).
            let press = |mon: &mut crate::screen::Monitor, want: &str| -> Result<String, String> {
                mon.query("qom-set /machine/peripheral/power pressed true")?;
                let deadline = Instant::now() + Duration::from_secs(20);
                let got = loop {
                    let got = mon.query("qom-get /machine/peripheral/pwm dcr0")?;
                    if got == want || Instant::now() > deadline {
                        break got;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                };
                mon.query("qom-set /machine/peripheral/power pressed false")?;
                guest_hold(mon, 800, "backlight")?;
                Ok(got)
            };
            let off = press(&mut mon, "0")?;
            let on = press(&mut mon, "155")?;
            // 60% -> 0.36 of 432 counts = 155.
            if off != "0" || on != "155" {
                return Err(format!(
                    "power button: screen off/on gave DCR {off} then {on}; wanted 0, 155"
                ));
            }
            eprintln!("    power button OK: press turned the screen off, the next back on at 60%");
        }
        // `reboot wm`: the emulator doesn't model GPIO99 as a reset (not yet
        // confirmed on the device), so the loader must say so and carry on.
        s.write_all(&rp_loadproto::control_frame("reboot wm"))
            .map_err(|e| e.to_string())?;
        usb_read_until(&mut s, "RPL OK reboot wm", 10)?;
        usb_read_until(&mut s, "RPL ERR reboot wm: no reset after 1 s", 10)?;
        s.write_all(&rp_loadproto::control_frame("backlight 100"))
            .map_err(|e| e.to_string())?;
        usb_read_until(&mut s, "RPL OK backlight 100%", 10)?;
        eprintln!("    reboot wm OK: GPIO99 driven, no reset modelled, the loader carried on");
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&check),
            then: None,
            timeout: Duration::from_secs(60),
        },
    )?;
    eprintln!("    backlight OK: faded to 30% and 100% through the loader, checked in PWM0");
    Ok(())
}

/// Must match `rp_usb::MARKER`.
const USB_MARKER: &str = "RETROPANE-USB-READY";

/// Boots the USB link test. The emulator has no UDC model yet (ADR-0012),
/// so this only proves the image starts, enables the controller and connects
/// without faulting; the driver itself is tested against a simulated host.
pub fn boot_usb(root: &Path) -> Result<(), String> {
    let image = crate::arm_release(root).join("rp-usb");
    let output = boot(
        root,
        &Boot {
            image: &image,
            marker: USB_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: None,
            during: None,
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    eprint!("{output}");
    if !output.contains("UDC enabled") {
        return Err("usb: `UDC enabled` missing on serial".into());
    }
    eprintln!("    usb image OK (starts and connects; no UDC model to enumerate against)");
    Ok(())
}

/// Must match `rp_probe::MARKER`.
const PROBE_MARKER: &str = "RETROPANE-PROBE-DONE";
/// Text every probe report must contain.
const PROBE_EXPECT: &[&str] = &[
    "1 SYSTEM",
    "2 WM STATE",
    "3 2700G",
    "4 BENCH",
    "check mem OK",
    "Sharp VGA",
    "SD SD RCA",
    "-bit",
    "chase_sram_256k",
    "tlb_spill_60_l1sram",
    "check wmmx_copy OK",
    "check wmmx_avg OK",
    "check wmmx_dot OK",
    "check dma_shapes OK",
    // rp-v0.30.0: iWMMXt adds saturate, WALIGNR at offset 0 returns wRn.
    "check wmmx_mix OK",
    "check wmmx_align OK",
];

/// Probe checks the emulator is known to fail, each with why (they pass on
/// the X51v): any other failed check fails `emu-probe` (a failed check was
/// never looked at before 2026-10-22).
/// Run FI's 3D render-done status words, one per enables setting
/// (`3D started true: busy 0x..., done 0x...,`).
fn fi_render_done(log: &str) -> Vec<u32> {
    log.lines()
        .filter_map(|l| l.split_once("3D started true: ")?.1.split_once("done 0x"))
        .filter_map(|(_, rest)| u32::from_str_radix(rest.get(..8)?, 16).ok())
        .collect()
}

/// (rp-v0.30.0's iWMMXt fixes moved `wmmx_mix` and `wmmx_align` into
/// `PROBE_EXPECT`.)
const PROBE_EMULATOR_LIMITS: &[(&str, &str)] = &[
    (
        "pmu_insns",
        "the fork's event counters read 0 (cache, TLB and instruction counts not modellable: docs/hw/emulator.md)",
    ),
    (
        "pmu_branches",
        "the fork's event counters read 0 (docs/hw/emulator.md)",
    ),
    (
        "pmu_dmiss",
        "the fork's event counters read 0 (docs/hw/emulator.md)",
    ),
];

/// Boots the probe image (the real-device report), then checks every page
/// line's checksum, that the report is complete, and that it's on screen.
///
/// `RETROPANE_PROBE=mem` checks the memory lines' variant alone.
pub fn boot_probe(root: &Path) -> Result<(), String> {
    if std::env::var("RETROPANE_PROBE").is_ok_and(|v| v == "mem") {
        return probe_mem(root);
    }
    let image = crate::arm_release(root).join("rp-probe");
    let shot = scratch(root, "probe-screen.ppm")?;
    let bin: Vec<u8> = (0..1500u32).map(|i| i as u8).collect();
    let exfat = rp_fat::exfat::format::build(
        (SD_IMAGE_BYTES / 512) as u32,
        3, // 4 KiB clusters
        &[rp_fat::exfat::format::Entry {
            name: "retropane.bin",
            data: &bin,
            fragment: false,
        }],
    );
    let sd = scratch(root, "sd-probe-exfat.img")?;
    std::fs::write(&sd, exfat).map_err(|e| format!("{}: {e}", sd.display()))?;
    // The report may still be drawing when its last serial line goes out
    // (seen on a busy CI runner): screenshot until it is complete, for up
    // to 10 s.
    let guest = match emulator(root)? {
        Emulator::Wsl => to_wsl_path(&shot),
        Emulator::Native(_) => shot.display().to_string(),
    };
    let screen = || -> Result<(), String> {
        let mut mon = crate::screen::Monitor::connect(monitor_port())?;
        screen_until(&mut mon, &guest, &shot, crate::screen::check_text_screen)?
    };
    let output = boot(
        root,
        &Boot {
            image: &image,
            marker: PROBE_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            input: None,
            during: Some(&screen),
            then: None,
            timeout: BOOT_TIMEOUT,
        },
    )?;
    eprint!("{output}");
    if !output.ends_with('\n') {
        eprintln!();
    }
    let lines = check_probe_report(&output)?;
    if !output.contains(SD_EXPECT_FAT) || !output.contains("retropane.bin 1500 B") {
        return Err(format!(
            "probe: no `{SD_EXPECT_FAT}` / `retropane.bin 1500 B` line in the report"
        ));
    }
    eprintln!("    probe OK: {lines} report lines, all checksums valid, report on screen");
    probe_pages(root)?;
    probe_mini(root)?;
    probe_mem(root)?;
    probe_wmhop(root)
}

/// The probe's `RP_PROBE_MEM` variant (the backlog's memory lines:
/// `rp_bench_suite::memlines`) through the loader, a card in: every check
/// right (the copies beside each other, the card's reads beside a copy,
/// the reorder against the plain one), every row there, nothing cut. The
/// emulator models no cache, no counters and no DMA priorities: the
/// numbers are the device's.
fn probe_mem(root: &Path) -> Result<(), String> {
    let image = variant_image(root, "rp-probe", ("RP_PROBE_MEM", "1"))?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let sd = scratch(root, "sd-probe-mem.img")?;
    std::fs::write(
        &sd,
        rp_fat::exfat::format::build((SD_IMAGE_BYTES / 512) as u32, 3, &[]),
    )
    .map_err(|e| format!("{}: {e}", sd.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: Some(&sd),
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RPL OK sha256")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let output = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l.to_string())
        .ok_or("probe mem: never came back to the loader")?;
    let mut text = Vec::new();
    for l in output
        .lines()
        .filter(|l| l.starts_with('P') && l.contains('|'))
    {
        check_report_line(l)?;
        text.push(l);
    }
    let named = |n: &str| {
        text.iter().any(|t| {
            t.split_whitespace()
                .any(|w| w == n || w.ends_with(&format!("|{n}")))
        })
    };
    for n in [
        "iwalk_4k",
        "iwalk_64k",
        "wall_vga_smooth",
        "wall_vga_noise",
        "frost_vga_streaks",
        "frost_vga_plain",
        "reorder16_table_512k",
        "dma2_beside_4",
        "dma4_beside_2",
        "sd_dma_beside_2",
        "sd_dma_beside_4",
        "iwalk_64k_imiss",
        "blend64_fetchstall",
        "frostrow_fetchstall",
    ] {
        if !named(n) {
            return Err(format!("probe mem: `{n}` missing:\n{output}"));
        }
    }
    let bad = |l: &&&str| l.contains("FAIL") || l.contains("DROPPED") || l.contains("OVERFLOW");
    if crashed(&output) || text.iter().any(|l| bad(&l)) {
        return Err(format!(
            "probe mem: a check failed or a line was lost:\n{output}"
        ));
    }
    eprintln!("    probe mem OK: every row and count reported, every check right");
    Ok(())
}

/// The probe's `RP_PROBE_MINI` variant (the CPU gate's V1 and C5): the
/// window mapped as sections and into the mini data cache; the emulator
/// models no cache (times are the device's: emulator.md), so this checks
/// both windows map `backing`'s frames and every row is reported.
fn probe_mini(root: &Path) -> Result<(), String> {
    let image = variant_image(root, "rp-probe", ("RP_PROBE_MINI", "1"))?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RPL OK sha256")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let output = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l.to_string())
        .ok_or("probe mini: never came back to the loader")?;
    for l in output
        .lines()
        .filter(|l| l.starts_with('P') && l.contains('|'))
    {
        check_report_line(l)?;
    }
    for n in [
        "walk_normal_512",
        "walk_mini_512",
        "walk_normal_2k",
        "walk_mini_2k",
        "walk_mini_8k",
        "hot_after_stream_normal",
        "hot_after_stream_mini",
    ] {
        let named = output
            .lines()
            .filter_map(|l| l.split_once('|').map(|(_, t)| t))
            .any(|t| t.split_whitespace().any(|w| w == n));
        if !named {
            return Err(format!("probe mini: `{n}` missing:\n{output}"));
        }
    }
    if crashed(&output) || !output.contains("check mini_mapping OK") {
        return Err(format!(
            "probe mini: crashed, or a window wasn't the backing's frames:\n{output}"
        ));
    }
    eprintln!("    probe mini OK: both windows mapped, every row reported");
    Ok(())
}

/// The probe's `RP_PROBE_WMHOP` variant (the CPU gate's V7): Windows
/// Mobile's hop programs (`suite::wm_hops`) in the 8 MiB window under each
/// mapping. The emulator models no cache or TLB timing (emulator.md), so
/// this checks the chains run under every mapping (no fault, no failed
/// check) and every row is in the checksummed report.
fn probe_wmhop(root: &Path) -> Result<(), String> {
    let image = variant_image(root, "rp-probe", ("RP_PROBE_WMHOP", "1"))?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RPL OK sha256")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let output = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l.to_string())
        .ok_or("probe wmhop: never came back to the loader")?;
    for l in output
        .lines()
        .filter(|l| l.starts_with('P') && l.contains('|'))
    {
        check_report_line(l)?;
        let text = l.split_once('|').map_or("", |(_, t)| t);
        let mut words = text.split_whitespace();
        if words.next() == Some("check") && words.nth(1) == Some("FAIL") {
            return Err(format!("probe wmhop: a check failed: {}", text.trim()));
        }
    }
    let named = |n: &str| {
        output
            .lines()
            .filter_map(|l| l.split_once('|').map(|(_, t)| t))
            .any(|t| t.split_whitespace().any(|w| w == n))
    };
    for map in ["sections", "64k", "4k", "4k_l2sram"] {
        for n in [
            format!("wm_chase_{map}"),
            format!("wm_walk8m_{map}"),
            format!("wm_walk256k_{map}"),
            format!("wm_walk32k_{map}"),
            format!("wm_walk8m_{map}_dtlb"),
            format!("wm_chase_{map}_dcache"),
        ] {
            if !named(&n) {
                return Err(format!(
                    "probe wmhop: `{n}` missing:
{output}"
                ));
            }
        }
    }
    if crashed(&output) {
        return Err(format!(
            "probe wmhop: crashed:
{output}"
        ));
    }
    eprintln!(
        "    probe wmhop OK: Windows Mobile's hop programs under all four mappings, every row reported"
    );
    Ok(())
}

/// The probe's `RP_PROBE_PAGES` variant (the CPU gate's C4 and V7): the
/// same 8 MiB window mapped as sections, 64 KiB and 4 KiB pages, its
/// tables in SDRAM and the internal SRAM, then the first-level table moved
/// into the SRAM. The emulator's MMU walks every one (the times and TLB
/// counts are the device's: emulator.md), so this checks each mapping
/// reads the chain back (no fault, no failed check) and every row is in
/// the checksummed report.
fn probe_pages(root: &Path) -> Result<(), String> {
    let image = variant_image(root, "rp-probe", ("RP_PROBE_PAGES", "1"))?;
    let loader = emu_dir(root)?.join("rp-loader.bin");
    crate::sdkit::raw_binary(&crate::arm_release(root).join("rp-loader"), &loader)?;
    let payload = std::fs::read(&image).map_err(|e| format!("{}: {e}", image.display()))?;
    // Under the loader, as on the device (`cargo xtask load`).
    let output = boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &[],
            input: Some((&rp_loadproto::frame(&payload), "RPL OK sha256")),
            during: None,
            then: Some("RPL END"),
            timeout: Duration::from_secs(600),
        },
    )?;
    let output = output
        .rsplit_once("RPL LOG")
        .map(|(_, l)| l.to_string())
        .ok_or("probe pages: never came back to the loader")?;
    let mut lines = 0;
    for l in output
        .lines()
        .filter(|l| l.starts_with('P') && l.contains('|'))
    {
        check_report_line(l)?;
        lines += 1;
        let text = l.split_once('|').map_or("", |(_, t)| t);
        let mut words = text.split_whitespace();
        if words.next() == Some("check") && words.nth(1) == Some("FAIL") {
            return Err(format!("probe pages: a check failed: {}", text.trim()));
        }
    }
    for row in [
        "pages_8m_sections",
        "pages_8m_64k",
        "pages_8m_4k",
        "pages_8m_4k_l2sram",
        "pages_8m_64k_l2sram",
        "pages_8m_sections_l1sram",
        "pages_8m_4k_l1sram",
        "pages_8m_4k_l1l2sram",
    ] {
        // Each row's chase, its page-hopping twin (`suite::far_chase`) and
        // both miss counts.
        let far = row.replace("pages_8m", "far");
        let names = [
            row.to_string(),
            format!("{row}_dtlb"),
            far.clone(),
            format!("{far}_dtlb"),
        ];
        let named = |n: &str| {
            output
                .lines()
                .filter_map(|l| l.split_once('|').map(|(_, t)| t))
                .any(|t| t.split_whitespace().any(|w| w == n))
        };
        if let Some(n) = names.iter().find(|n| !named(n)) {
            return Err(format!("probe pages: `{n}` missing:\n{output}"));
        }
    }
    // TLB lock-down (C4), with the tables in SDRAM and in the SRAM: rows
    // and counts (the fork's lock is a no-op or modelled: the counts are
    // the device's).
    for n in [
        "tlblock_none",
        "tlblock_16",
        "tlblock_none_dtlb",
        "tlblock_16_dtlb",
        "tlblock_none_sram",
        "tlblock_16_sram",
        "tlblock_none_sram_dtlb",
        "tlblock_16_sram_dtlb",
    ] {
        let named = output
            .lines()
            .filter_map(|l| l.split_once('|').map(|(_, t)| t))
            .any(|t| t.split_whitespace().any(|w| w == n));
        if !named {
            return Err(format!("probe pages: `{n}` missing:\n{output}"));
        }
    }
    if crashed(&output) || output.matches("check pages_mapping OK").count() != 2 {
        return Err(format!(
            "probe pages: crashed, or a window wasn't the backing's frames:\n{output}"
        ));
    }
    eprintln!("    probe pages OK: {lines} report lines, every mapping chased");
    Ok(())
}

/// The probe report's line checksum: the content's bytes (trailing spaces
/// trimmed) summed modulo 256. Must match `rp_probe::report::checksum`.
pub fn probe_checksum(content: &str) -> u8 {
    content
        .trim_end()
        .bytes()
        .fold(0u8, |a, b| a.wrapping_add(b))
}

/// Verifies one `P<page>|<line>` report line; returns its page (1-4).
pub fn check_report_line(l: &str) -> Result<usize, String> {
    let (page, text) = l
        .strip_prefix('P')
        .and_then(|r| r.split_once('|'))
        .ok_or_else(|| format!("not a report line: `{l}`"))?;
    let page: usize = page.parse().map_err(|_| format!("bad page in `{l}`"))?;
    if !(1..=PROBE_PAGES_MAX).contains(&page) || text.len() != 40 {
        return Err(format!("malformed report line `{l}`"));
    }
    let (content, sum) = text.split_at(37);
    let want = u8::from_str_radix(sum.trim(), 16).map_err(|_| format!("bad checksum in `{l}`"))?;
    if probe_checksum(content) != want {
        return Err(format!("checksum mismatch in `{l}`"));
    }
    Ok(page)
}

/// The most report pages a probe line may name (the probe's `PAGES` is 5
/// since the performance gate's benchmarks; the check takes as many as the
/// report has, so the two can't drift into a silent mismatch).
const PROBE_PAGES_MAX: usize = 9;

/// Verifies the `P<page>|<line>` copy of the report on serial: every page
/// from 1 to the highest named non-empty, at least 4. Returns the number
/// of lines.
pub fn check_probe_report(output: &str) -> Result<usize, String> {
    check_probe_report_with(output, PROBE_EMULATOR_LIMITS)
}

/// [`check_probe_report`] with the emulator's known limits given (a
/// failed check named in `limits` is let through).
fn check_probe_report_with(output: &str, limits: &[(&str, &str)]) -> Result<usize, String> {
    let mut pages = [0usize; PROBE_PAGES_MAX];
    for l in output.lines() {
        if !l.starts_with('P') || !l.contains('|') {
            continue;
        }
        pages[check_report_line(l)? - 1] += 1;
    }
    let last = pages.iter().rposition(|&n| n > 0).map_or(0, |p| p + 1);
    if last < 4 {
        return Err(format!("probe report has {last} pages, 4 at least"));
    }
    if let Some(p) = pages[..last].iter().position(|&n| n == 0) {
        return Err(format!("probe report page {} is empty", p + 1));
    }
    if output.contains("DROPPED") {
        return Err("probe report dropped results (its table is full)".into());
    }
    for want in PROBE_EXPECT {
        if !output.contains(want) {
            return Err(format!("probe report lacks `{want}`"));
        }
    }
    if output.contains("OVERFLOW") {
        return Err("probe report overflowed a page".into());
    }
    for l in output.lines() {
        let Some((_, text)) = l.split_once('|') else {
            continue;
        };
        let mut words = text.split_whitespace();
        if words.next() != Some("check") {
            continue;
        }
        let (name, verdict) = (words.next().unwrap_or(""), words.next());
        if verdict == Some("FAIL") && !limits.iter().any(|(n, _)| *n == name) {
            return Err(format!("probe check `{name}` failed: {}", text.trim()));
        }
    }
    Ok(pages.iter().sum())
}

/// Must match `rp_bench::DONE`.
const BENCH_DONE: &str = "BENCH-DONE";
/// The bench image's deliberate read of unmapped memory must be reported so.
const FAULT_EXPECT: &str = "FAULT DataAbort at ";
/// OS timer frequency the bench image counts in.
const TICK_HZ: f64 = 3_250_000.0;
/// A slowdown beyond this fails `cargo xtask bench`. Results are deterministic
/// under `-icount`, so any real change in work shows up; the margin only
/// absorbs timer granularity.
const REGRESSION_LIMIT: f64 = 0.02;

/// One benchmark result in nanoseconds per iteration (emulated time).
#[derive(Debug, Clone, PartialEq)]
pub struct BenchResult {
    /// Benchmark name.
    pub name: String,
    /// Nanoseconds per iteration.
    pub ns: f64,
}

/// Serial output collected from the emulator, with a deadline.
struct Serial {
    rx: mpsc::Receiver<Vec<u8>>,
    output: String,
    deadline: Instant,
}

impl Serial {
    /// Waits until the output (from byte `from` onwards) contains `text`.
    fn wait_for(&mut self, text: &str, from: usize) -> bool {
        self.wait_until(from, |o| o.contains(text))
    }

    /// Waits until `pred` holds for the output from byte `from` onwards.
    fn wait_until(&mut self, from: usize, pred: impl Fn(&str) -> bool) -> bool {
        loop {
            if self.output.get(from..).is_some_and(&pred) {
                return true;
            }
            let Some(left) = self.deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            match self.rx.recv_timeout(left) {
                Ok(chunk) => self.output.push_str(&String::from_utf8_lossy(&chunk)),
                Err(_) => return false,
            }
        }
    }
}

/// Boots `image`, waits until its serial output contains `marker`, optionally
/// takes a screenshot, then runs `steps`. Returns the serial output.
/// How to boot an image in the emulator.
/// `RETROPANE_EMU_SHOTS` (seconds after the emulator starts, by commas):
/// the 2700G's screen at each, as `target/xash-kit/emu-shot-<s>.png`, while
/// the kit runs (R309: the sky and water seen without a device run; the
/// end shot is the software renderer's picture, not the chip's). A thread
/// waits beside the boot; a shot the emulator could not give is said, not
/// a failure.
/// `RETROPANE_EMU_TAPS` (R351: the game's menu worked by the stylus with no
/// device run): stylus taps and drags while the kit runs, by semicolons,
/// each `S:x,y` (a tap at guest second S, held six seconds of the PC's) or
/// `S:x,y>x2,y2` (a drag, eight moves on the way), in the game's own
/// landscape pixels (640 x 480, the device's top edge at the player's
/// right, as `in_rp.c` opens the pad). Timed in the guest's seconds, as
/// the shots are; a thread beside the boot.
fn kit_taps() -> Option<std::thread::JoinHandle<Vec<String>>> {
    let list = std::env::var("RETROPANE_EMU_TAPS").ok()?;
    let point = |v: &str| -> Option<(u32, u32)> {
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    // A tap: its guest second, where it lands, and a drag's end.
    type Tap = (u64, (u32, u32), Option<(u32, u32)>);
    let mut at: Vec<Tap> = list
        .split(';')
        .filter_map(|item| {
            let (s, rest) = item.trim().split_once(':')?;
            let (from, to) = match rest.split_once('>') {
                Some((a, b)) => (point(a)?, Some(point(b)?)),
                None => (point(rest)?, None),
            };
            Some((s.trim().parse().ok()?, from, to))
        })
        .collect();
    at.sort_by_key(|t| t.0);
    let port = monitor_port();
    Some(std::thread::spawn(move || {
        let mut said = Vec::new();
        let mut last: Option<u32> = None;
        let mut ticks: u64 = 0;
        let mut misses = 0u32;
        let mut guest_ms = || -> Option<u64> {
            let mut m = crate::screen::Monitor::connect(port).ok()?;
            let now = audio::GuestClock::start(&mut m, "kit taps").ok()?.last;
            if let Some(l) = last {
                ticks += u64::from(now.wrapping_sub(l));
            }
            last = Some(now);
            Some(ticks / 3_250)
        };
        // the game's landscape pixel as the panel's absolute pointer units
        // (portrait 480 x 640, the game's turn `RP_TURN_RIGHT`: x = game
        // y, y = 639 - game x; measured 2026-11-21 against `in_rp.c`'s own
        // log of where each tap arrived)
        let abs = |(gx, gy): (u32, u32)| {
            (
                gy.min(479) * 0x7FFF / (SCREEN.0 - 1),
                (639 - gx.min(639)) * 0x7FFF / (SCREEN.1 - 1),
            )
        };
        for (s, from, to) in at {
            let mut ok = true;
            loop {
                match guest_ms() {
                    Some(ms) if ms >= s * 1000 => break,
                    Some(_) => misses = 0,
                    None if misses >= 240 => {
                        ok = false;
                        break;
                    }
                    None => misses += 1,
                }
                audio::poll_pause(Duration::from_millis(250));
            }
            if !ok {
                said.push(format!("no tap at {s} s: the monitor did not answer"));
                continue;
            }
            let r = crate::screen::Qmp::connect(port + 1).and_then(|mut q| {
                q.touch(Some(abs(from)))?;
                if let Some(to) = to {
                    for k in 1..=8u32 {
                        audio::poll_pause(Duration::from_millis(1500));
                        let mid = (
                            (from.0 * (8 - k) + to.0 * k) / 8,
                            (from.1 * (8 - k) + to.1 * k) / 8,
                        );
                        q.touch(Some(abs(mid)))?;
                    }
                }
                // (held long: the pad is read at the game's clock reads, and
                // an emulated frame can take half a second)
                audio::poll_pause(Duration::from_millis(6000));
                q.touch(None)
            });
            said.push(match (r, to) {
                (Ok(()), None) => format!("a tap at {s} s at {},{}", from.0, from.1),
                (Ok(()), Some(t)) => {
                    format!(
                        "a drag at {s} s from {},{} to {},{}",
                        from.0, from.1, t.0, t.1
                    )
                }
                (Err(e), _) => format!("no tap at {s} s: {e}"),
            });
        }
        said
    }))
}

fn kit_shots(root: &Path) -> Result<Option<std::thread::JoinHandle<Vec<String>>>, String> {
    let Ok(list) = std::env::var("RETROPANE_EMU_SHOTS") else {
        return Ok(None);
    };
    let mut at: Vec<u64> = list
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .filter(|&v| v > 0 && v < 7200)
        .collect();
    at.sort_unstable();
    let wsl = matches!(emulator(root)?, Emulator::Wsl);
    let dir = root.join("target").join("xash-kit");
    let ppm = scratch(root, "emu-kit-shot.ppm")?;
    let port = monitor_port();
    Ok(Some(std::thread::spawn(move || {
        // The shots are timed in the guest's own seconds (its OS timer,
        // OSCR0 at 3.25 MHz, read through the monitor), not the PC's: a
        // busy PC slows the guest, and a PC-clock shot lands on another
        // scene (quality audit C2). The monitor is opened for each reading
        // only, so the run's other monitor users are never kept out.
        let mut said = Vec::new();
        let mut last: Option<u32> = None;
        let mut ticks: u64 = 0;
        // Readings in a row the monitor did not answer: 240 (a minute of
        // polls) means the emulator is gone, not slow.
        let mut misses = 0u32;
        let mut guest_ms = || -> Option<u64> {
            let mut m = crate::screen::Monitor::connect(port).ok()?;
            let now = audio::GuestClock::start(&mut m, "kit shots").ok()?.last;
            if let Some(l) = last {
                ticks += u64::from(now.wrapping_sub(l));
            }
            last = Some(now);
            Some(ticks / 3_250)
        };
        for s in at {
            let mut ok = true;
            loop {
                match guest_ms() {
                    Some(ms) if ms >= s * 1000 => break,
                    Some(_) => misses = 0,
                    None if misses >= 240 => {
                        ok = false;
                        break;
                    }
                    None => misses += 1,
                }
                audio::poll_pause(Duration::from_millis(250));
            }
            if !ok {
                said.push(format!(
                    "no screen at {s} s: the monitor did not answer 240 readings in a row"
                ));
                continue;
            }
            let guest = if wsl {
                to_wsl_path(&ppm)
            } else {
                ppm.display().to_string()
            };
            let _ = std::fs::remove_file(&ppm);
            let png = dir.join(format!("emu-shot-{s}.png"));
            let r = crate::screen::Monitor::connect(port)
                .and_then(|mut m| m.screendump(&guest, &ppm))
                .and_then(|()| std::fs::read(&ppm).map_err(|e| e.to_string()))
                .and_then(|b| crate::screen::parse_ppm(&b))
                .and_then(|img| {
                    let bytes = crate::ui_preview::png_rgb(img.width, img.height, &img.rgb);
                    std::fs::write(&png, bytes).map_err(|e| format!("{}: {e}", png.display()))
                });
            said.push(match r {
                Ok(()) => format!("the 2700G's screen at {s} s: {}", png.display()),
                Err(e) => format!("no screen at {s} s: {e}"),
            });
        }
        said
    })))
}

struct Boot<'a> {
    image: &'a Path,
    /// Serial text that means the image is up (or done).
    marker: &'a str,
    /// Where the screen goes once `marker` is seen, and what it must show.
    /// The emulated display reaches the screendump at its next refresh, not
    /// when the guest writes it, so a screen is taken until the check
    /// passes (up to 10 s), never once ([`screen_until`]).
    screenshot: Option<(&'a Path, ScreenCheck)>,
    sd_image: Option<&'a Path>,
    steps: &'a [Step],
    /// Extra QEMU arguments.
    extra: &'a [&'a str],
    /// Bytes to send to the serial port once `marker` appears, and the text
    /// that must follow.
    input: Option<(&'a [u8], &'a str)>,
    /// Run while the emulator is still up, after `input` (e.g. talk to the
    /// emulated USB serial port).
    during: Option<&'a dyn Fn() -> Result<(), String>>,
    /// Serial text to wait for after `during`, before the emulator stops:
    /// the run log's end, for checks that read it (`during` returns on what
    /// it sees on screen, and the log can still be on its way).
    then: Option<&'a str>,
    timeout: Duration,
}

/// A check's extra emulator arguments, with the sound recorded to
/// `throwaway` (a wav backend) unless the check records it itself
/// (`-audiodev`): without an audio backend QEMU plays the guest's sound on
/// the PC's speakers (it beeped at 2026-10-19). Not QEMU's `none` backend:
/// on Windows it stalled the machine protocol (QMP) mid-run.
fn silent_unless_recorded<'a>(extra: &[&'a str], throwaway: &'a str) -> Vec<&'a str> {
    let mut v = extra.to_vec();
    if !extra.contains(&"-audiodev") {
        v.extend(["-audiodev", throwaway, "-machine", "audiodev=rpsilent"]);
    }
    v
}

fn boot(root: &Path, cfg: &Boot<'_>) -> Result<String, String> {
    let Boot {
        image,
        marker,
        screenshot,
        sd_image,
        steps,
        extra,
        input,
        during,
        then,
        timeout,
    } = *cfg;
    let port = monitor_port();
    let monitor = format!("tcp:127.0.0.1:{port},server,nowait");
    let serial_arg = format!("tcp:127.0.0.1:{},server=on,wait=on", serial_port());
    let qmp = format!("tcp:127.0.0.1:{},server,nowait", port + 1);
    let emu = emulator(root)?;
    let wsl = matches!(emu, Emulator::Wsl);
    let silent = scratch(root, "silent.wav")?;
    let throwaway = format!(
        "wav,id=rpsilent,path={}",
        if wsl {
            to_wsl_path(&silent)
        } else {
            silent.display().to_string()
        }
    );
    let mut extra = silent_unless_recorded(extra, &throwaway);
    // `RP_EMU_ASM=<file>` on any run (emu-happy reads it itself): QEMU's
    // log there, `RP_EMU_D` its `-d` flags (default `int`: every exception
    // entry with its address, the first undefined instruction or abort of
    // a run that faults; os-slim F12 needed it for emu-today)
    let asm_log = std::env::var("RP_EMU_ASM").ok();
    let asm_flags = std::env::var("RP_EMU_D").unwrap_or_else(|_| "int".into());
    if let Some(file) = asm_log.as_deref()
        && !extra.contains(&"-D")
    {
        extra.extend(["-d", asm_flags.as_str(), "-D", file]);
    }
    let extra = &extra;
    let _load = match std::env::var_os(LOAD_ENV) {
        Some(_) if wsl => Some(start_load(port, timeout + Duration::from_secs(30))?),
        Some(_) => {
            return Err(format!(
                "{LOAD_ENV}: the load runs in WSL, with the WSL emulator"
            ));
        }
        None => None,
    };
    let mut cmd = match emu {
        Emulator::Native(exe) => {
            eprintln!("    emulator: {}", exe.display());
            let mut c = Command::new(exe);
            c.args(emu_args().split(' '))
                .args(["-serial", &serial_arg, "-monitor", &monitor, "-qmp", &qmp])
                .args(extra)
                .arg("-kernel")
                .arg(image);
            if let Some(sd) = sd_image {
                c.arg("-drive")
                    .arg(format!("if=sd,format=raw,file={}", sd.display()));
            }
            c
        }
        Emulator::Wsl => {
            eprintln!("    emulator: local WSL build");
            // `timeout` guarantees the Linux process exits even if killing
            // wsl.exe doesn't reach it.
            let sd = sd_image
                .map(|p| format!(" -drive 'if=sd,format=raw,file={}'", to_wsl_path(p)))
                .unwrap_or_default();
            let wsl_qemu = wsl_qemu();
            wsl_bash(&format!(
                // The extras after the harness's own port, as the Windows
                // command has them: a second `-serial` (the BTUART's radio,
                // emu-btstart) must be serial port 1, never port 0.
                "exec timeout {} {wsl_qemu} {} -serial {serial_arg} -monitor {monitor} -qmp {qmp} {} -kernel '{}'{sd}",
                timeout.as_secs() + 10,
                emu_args(),
                extra.join(" "),
                to_wsl_path(image)
            ))
        }
    };
    // (from here the ports are the emulator's)
    let _ports = PortsLent::new();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("failed to start emulator: {e}"))?;

    // The serial socket: QEMU listens and holds the guest until we connect.
    let link = connect_serial(&mut child);
    let link = match link {
        Ok(l) => l,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    // Stream the guest's output through a channel so we can enforce a
    // timeout; the same socket carries what we send.
    let mut reader = link.try_clone().map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 256];
        // a run log's `rp_log!` records as their lines (os-slim F10)
        let mut words = crate::rplog::Stream::new(
            crate::rplog::Words::default(),
            Some(crate::workspace_root()),
        );
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || tx.send(words.push(&buf[..n])).is_err() {
                break;
            }
        }
    });

    let mut serial = Serial {
        rx,
        output: String::new(),
        deadline: Instant::now() + timeout,
    };
    let mut sent_at = 0;
    let result = run_session(&mut serial, marker, port, wsl, screenshot, steps)
        .and_then(|()| {
            sent_at = serial.output.len();
            send_input(&mut serial, &link, input)
        })
        .and_then(|()| {
            // The time limit is the run's, from here: the upload before it
            // grows with the image (rp-picture's 630 KiB takes ~55 s over
            // the emulated serial line, and a 4.8 KiB larger build ran out
            // of its 90 s, 2026-10-20). A hang still ends at the limit.
            serial.deadline = Instant::now() + timeout;
            during.map_or(Ok(()), |f| f())
        })
        .and_then(|()| match then {
            Some(text) if !serial.wait_for(text, sent_at) => {
                Err(format!("no `{text}` on serial after the check"))
            }
            _ => Ok(()),
        });
    let _ = child.kill();
    let _ = child.wait();
    if wsl {
        // Killing wsl.exe may not reach the Linux process at once; make sure
        // it's gone before the next test binds the same ports.
        let _ = wsl_bash(&stop_own_qemu(port)).status();
    }
    // Whatever the guest printed while `during` ran is still queued: keep it,
    // so a test can check what happened after its own waiting.
    for chunk in serial.rx.try_iter() {
        serial.output.push_str(&String::from_utf8_lossy(&chunk));
    }
    match result.and_then(|()| check_stack(&serial.output).map(|_| ())) {
        Ok(()) => Ok(serial.output),
        Err(e) => Err(format!("{e}. Serial output so far:\n{}", serial.output)),
    }
}

/// `RETROPANE_EMU_LOAD=1`: every check runs with all of WSL's cores busy,
/// to prove it waits on the image and not on the wall clock (emu-today
/// passed on an idle PC and failed on a busy one, 2026-10-15).
const LOAD_ENV: &str = "RETROPANE_EMU_LOAD";

/// Marks the load's processes, with the run's monitor port after it, for
/// [`Load`]'s drop to end this run's load and no other.
const LOAD_TAG: &str = "rp-emu-load";

/// Ends this run's emulator and no other: its command line names this
/// run's monitor port. Two sessions' runs share WSL (each in its own port
/// block), and a `pkill -x qemu-system-arm` here once ended the other
/// run's emulator mid-check (rp-blend under load, 2026-10-15: "terminating
/// on signal 15"). The `[,]` keeps the pattern from matching its own
/// shell's command line. Then it waits (up to 10 s) until that emulator
/// has gone: a check started while the last one lingered found the monitor
/// port answered by the old emulator and its WAV file still open (no sound
/// voice, the DMA never drained; 2026-10-19). One that ignores the TERM is
/// killed outright after the 10 s and waited for again: one lived on for
/// minutes past both this TERM and its `timeout 100`'s, writing the same
/// WAV, and the next checks' codec never asked for a sample (`emu-tone`
/// stalled, `emu-audio-s2` read the link 0.9% slow; 2026-10-19).
fn stop_own_qemu(monitor_port: u16) -> String {
    // No `$(...)` in a script for `wsl`: it reaches bash broken (a syntax
    // error, and then nothing in the script runs at all).
    let tries = vec!["t"; 100].join(" ");
    let mine = format!("'qemu-system-arm .*-monitor tcp:127.0.0.1:{monitor_port}[,]'");
    let wait = format!("for i in {tries}; do pgrep -f {mine} >/dev/null || break; sleep 0.1; done");
    format!("pkill -f {mine}; {wait}; pkill -KILL -f {mine}; {wait}; true")
}

/// The load script: one spinner per core, a fixed count, each ended by
/// `timeout` after `secs` even if nothing stops it (an unbounded spawn
/// loop once froze WSL). It waits for them: WSL ends them with it. Each
/// spinner carries `LOAD_TAG-port;`, the run's own mark.
fn load_script(monitor_port: u16, secs: u64) -> String {
    format!(
        "for i in $(seq $(nproc)); do timeout {secs} bash -c ': {LOAD_TAG}-{monitor_port}; while :; do :; done' & done; wait
"
    )
}

/// Ends this run's load and no other's (see [`stop_own_qemu`]); the `[;]`
/// keeps the pattern from matching its own shell's command line.
fn stop_own_load(monitor_port: u16) -> String {
    format!("pkill -f '{LOAD_TAG}-{monitor_port}[;]'; true")
}

/// Starts the load in WSL (see [`LOAD_ENV`]); it lasts until the returned
/// guard drops (or its limit). The script goes on stdin: `wsl.exe` passes a command line
/// through a shell, which would expand its `$(...)` early.
fn start_load(monitor_port: u16, limit: Duration) -> Result<Load, String> {
    eprintln!(
        "    load: one spinner per WSL core for at most {} s",
        limit.as_secs()
    );
    let mut child = Command::new("wsl")
        .args(["-d", &wsl_distro(), "--", "bash", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("starting the load: {e}"))?;
    child
        .stdin
        .take()
        .expect("piped")
        .write_all(load_script(monitor_port, limit.as_secs()).as_bytes())
        .map_err(|e| format!("starting the load: {e}"))?;
    Ok(Load(child, monitor_port))
}

/// The running load (and its run's monitor port); dropping it ends it, on
/// every way out of `boot`.
struct Load(std::process::Child, u16);

impl Drop for Load {
    fn drop(&mut self) {
        let _ = wsl_bash(&stop_own_load(self.1)).status();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Connects to the guest's serial socket once QEMU listens (it holds the
/// guest until then); fails if QEMU exits first or never listens.
fn connect_serial(child: &mut std::process::Child) -> Result<std::net::TcpStream, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(s) = std::net::TcpStream::connect(("127.0.0.1", serial_port())) {
            // WSL's localhost relay accepts at once, even before QEMU
            // listens inside WSL, then drops the connection: a socket that
            // is already closed (a peek reads end-of-stream) is that, so
            // try again. Silence (a timeout) is a live QEMU holding the
            // guest for us.
            s.set_read_timeout(Some(Duration::from_millis(300)))
                .map_err(|e| e.to_string())?;
            let mut probe = [0u8; 1];
            let live = match s.peek(&mut probe) {
                Ok(n) => n > 0,
                Err(e) => matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ),
            };
            if live {
                s.set_read_timeout(None).map_err(|e| e.to_string())?;
                s.set_nodelay(true).map_err(|e| e.to_string())?;
                return Ok(s);
            }
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "the emulator exited before its serial port opened ({status})"
            ));
        }
        if Instant::now() > deadline {
            return Err("the emulator's serial port never opened".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Sends `input`'s bytes to the guest's serial port and waits for its text.
fn send_input(
    serial: &mut Serial,
    link: &std::net::TcpStream,
    input: Option<(&[u8], &str)>,
) -> Result<(), String> {
    let Some((bytes, expect)) = input else {
        return Ok(());
    };
    let mut link = link;
    let from = serial.output.len();
    let sent = Instant::now();
    link.write_all(bytes)
        .and_then(|()| link.flush())
        .map_err(|e| format!("writing to the serial port: {e}"))?;
    // How long it took, either way: a slow PC told from a hang (R990)
    if serial.wait_for(expect, from) {
        eprintln!(
            "    emulator: up {} s after it was sent",
            sent.elapsed().as_secs()
        );
        Ok(())
    } else {
        Err(format!(
            "after sending {} bytes: no `{expect}` on serial in {} s",
            bytes.len(),
            sent.elapsed().as_secs()
        ))
    }
}

/// What a screenshot must show (`crate::screen`'s checks).
type ScreenCheck = fn(&[u8]) -> Result<(), String>;

/// Screendumps to `path` every half second until `check` passes, for up to
/// 10 s: the emulated display reaches a screendump at its next refresh,
/// not when the guest draws, so one taken the moment a serial line says
/// done can show the screen before it (boot_hello on GitHub, 2026-12-05:
/// its top 160 rows black once the monitor stopped waiting 300 ms before
/// each command). `Err` is a screendump QEMU refused; `Ok(Err)` is the
/// check's last complaint, the last screen kept at `path`.
fn screen_until(
    mon: &mut crate::screen::Monitor,
    guest: &str,
    path: &Path,
    check: ScreenCheck,
) -> Result<Result<(), String>, String> {
    let mut last = String::from("no screendump");
    for _ in 0..20 {
        let _ = std::fs::remove_file(path);
        mon.screendump(guest, path)?;
        let ppm = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        match check(&ppm) {
            Ok(()) => return Ok(Ok(())),
            Err(e) => last = e,
        }
        poll_pause(Duration::from_millis(500));
    }
    Ok(Err(last))
}

fn run_session(
    serial: &mut Serial,
    marker: &str,
    port: u16,
    wsl: bool,
    screenshot: Option<(&Path, ScreenCheck)>,
    steps: &[Step],
) -> Result<(), String> {
    if !serial.wait_for(marker, 0) {
        return Err(format!("no `{marker}` before the deadline"));
    }
    if screenshot.is_none() && steps.is_empty() {
        return Ok(());
    }
    let mut mon = crate::screen::Monitor::connect(port)?;
    if let Some((path, check)) = screenshot {
        let guest = if wsl {
            to_wsl_path(path)
        } else {
            path.display().to_string()
        };
        // A check that never passes leaves the last screen for the
        // caller's check to report; a screendump QEMU refused is the error.
        let _ = screen_until(&mut mon, &guest, path, check)?;
    }
    let mut qmp: Option<crate::screen::Qmp> = None;
    for step in steps {
        let from = serial.output.len();
        let what = match step.action {
            Action::Hmp(cmd) => {
                mon.command(cmd)?;
                cmd.to_string()
            }
            Action::TouchDown(..) | Action::TouchUp => {
                if qmp.is_none() {
                    qmp = Some(crate::screen::Qmp::connect(port + 1)?);
                }
                touch(qmp.as_mut().expect("connected above"), &step.action)?
            }
        };
        for want in step.expect {
            let ok = match *want {
                Expect::Text(t) => serial.wait_for(t, from),
                Expect::TouchNear(x, y) => serial.wait_until(from, |o| touch_near(o, x, y)),
            };
            if !ok {
                let desc = match *want {
                    Expect::Text(t) => t.to_string(),
                    Expect::TouchNear(x, y) => format!("TOUCH near {x},{y}"),
                };
                return Err(format!("after `{what}`: no `{desc}` on serial"));
            }
        }
    }
    Ok(())
}

/// Sends a stylus action over QMP; returns a description for error messages.
fn touch(qmp: &mut crate::screen::Qmp, action: &Action) -> Result<String, String> {
    match *action {
        Action::TouchDown(x, y) => {
            let ax = u32::from(x) * 0x7FFF / (SCREEN.0 - 1);
            let ay = u32::from(y) * 0x7FFF / (SCREEN.1 - 1);
            qmp.touch(Some((ax, ay)))?;
            Ok(format!("touch down at {x},{y}"))
        }
        Action::TouchUp => {
            qmp.touch(None)?;
            Ok("touch up".into())
        }
        Action::Hmp(_) => unreachable!("not a touch"),
    }
}

/// Whether `output` has a `TOUCH x y` line within 2 pixels of `(x, y)`.
fn touch_near(output: &str, x: u16, y: u16) -> bool {
    output.lines().any(|line| {
        let mut it = line.trim().strip_prefix("TOUCH ").unwrap_or("").split(' ');
        match (
            it.next().and_then(|v| v.parse::<u16>().ok()),
            it.next().and_then(|v| v.parse::<u16>().ok()),
        ) {
            (Some(lx), Some(ly)) => lx.abs_diff(x) <= 2 && ly.abs_diff(y) <= 2,
            _ => false,
        }
    })
}

/// A FAT32 card image for rp-noise's checks holding `files` (paths inside
/// folders allowed: rp-noise keeps everything in `rpnoise/`, the card
/// being shared).
fn noise_card(files: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let img = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: 64 * 1024,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    struct Mem(Vec<u8>);
    impl rp_hal_api::BlockDevice for Mem {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), rp_hal_api::BlockError> {
            let o = lba as usize * 512;
            let src = self
                .0
                .get(o..o + buf.len())
                .ok_or(rp_hal_api::BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(rp_hal_api::BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }
    let mut disk = Mem(img);
    {
        let mut vol = rp_fat::Volume::mount(&mut disk, rp_fat::format::PARTITION_START)
            .map_err(|e| format!("noise card: mount: {}", e.name()))?;
        let mut scratch = vec![0u8; 64 * 1024];
        for (name, data) in files {
            vol.put(name, data, &mut scratch)
                .map_err(|e| format!("noise card: {name}: {}", e.name()))?;
        }
    }
    Ok(disk.0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn two_frames_are_compared_only_where_the_2700g_drew() {
        use super::frames_alike;
        let bytes = |v: &[u16]| v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        // Black (not drawn), green and blue one level off (close), red 16
        // off (not), the same (close).
        let soft = bytes(&[0xFFFF, 0x0841, 0x1234, 0xF800]);
        let gpu = bytes(&[0x0000, 0x0841 + 0x0021, 0x1234 ^ 0x8000, 0xF800]);
        assert_eq!(frames_alike(&soft, &gpu), (3, 2));
        assert_eq!(frames_alike(&soft, &bytes(&[0; 4])), (0, 0));
    }

    /// Every file of the emulator harness (emu/), for the tests that read
    /// its source.
    fn sources() -> &'static str {
        static ALL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        ALL.get_or_init(|| {
            [
                include_str!("mtp.rs"),
                include_str!("drive.rs"),
                include_str!("card.rs"),
                include_str!("usblink.rs"),
                include_str!("audio.rs"),
                include_str!("loader.rs"),
                include_str!("display.rs"),
                include_str!("gpu.rs"),
                include_str!("gpubench.rs"),
                include_str!("look.rs"),
                include_str!("radar.rs"),
                include_str!("stacks.rs"),
                include_str!("perf.rs"),
                include_str!("today.rs"),
                // Last: its tests quote the names the others define.
                include_str!("mod.rs"),
            ]
            .concat()
        })
    }

    /// R186: a run refusing on a fork whose clocks start at 0 is clean
    /// only if nothing else ran; a refusal beside measured renders, or at
    /// Windows Mobile's own COREPLL, is not.
    #[test]
    fn a_gpubench_clock_refusal_counts_only_when_nothing_else_ran() {
        let refused = "  as found: COREPLL 0x0, MBXCLK 0x0, MSC1 0x24842481
  not Windows Mobile's clock and bus timing: nothing changed
RETROPANE-GPUBENCH: done, 0 renders measured, 0 hung renders recovered
";
        assert!(gpubench_refused_clocks(refused));
        assert!(!gpubench_refused_clocks(
            &refused.replace("0 renders measured", "12 renders measured")
        ));
        assert!(!gpubench_refused_clocks(
            &refused.replace("COREPLL 0x0,", "COREPLL 0xbb1,")
        ));
    }

    /// A reference without its quad passes only where the fork can't draw
    /// the way's object forms (or G4's way 2); a modelled way losing its
    /// quad fails, and an unmodelled way showing one fails too (R58).
    #[test]
    fn glesfeat_no_quad_is_judged_way_by_way() {
        let modelled = "\nG2 way 1 (ours):\n    list word 0x40800000 (layout 4), object: e0000000; background: list word 0x40800000, 17 words\n  reference at Windows Mobile's clock: rendered true then true\n";
        // G3's way 2: a four-corner background, modelled since rp-v0.31.1
        // (R186): drawn, not refused; refused, a lost quad.
        let quad_bg = "\nG3 way 2 (Dell's clear (a flat quad)):\n    list word 0x40800000 (layout 4), object: e0000000; background: list word 0x60a00000, 22 words\n  reference at Windows Mobile's clock: rendered true then true\n";
        assert_eq!(
            super::glesfeat_no_quad(&format!("test G3{quad_bg}"), "G3", 3),
            Ok(0)
        );
        let quad_bg_lost = quad_bg.replace(
            "  reference at",
            "  the reference holds no quad\n  reference at",
        );
        assert!(super::glesfeat_no_quad(&format!("test G3{quad_bg_lost}"), "G3", 3).is_err());
        // The four-corner object, flat (layout 5) and textured (layout 9):
        // modelled, so drawn; refused, a lost quad.
        let corner = "\nG2 way 2 (one 4-corner object):\n    list word 0x60a00000 (layout 5), object: e0000000; background: list word 0x40800000, 17 words\n  reference at Windows Mobile's clock: rendered true then true\n";
        let textured = corner
            .replace("way 2", "way 3")
            .replace("0x60a00000 (layout 5)", "0x61200000 (layout 9)");
        let clear = "\nG2 way 4 (the clear underneath):\n    list word 0x40800000 (layout 4), object: e0000000; background: list word 0x40000000, 10 words\n  the reference holds no quad (its background alone)\n  reference at Windows Mobile's clock: rendered true then true\n";
        let log = format!("test G2{modelled}{corner}{textured}{clear}");
        assert_eq!(super::glesfeat_no_quad(&log, "G2", 2), Ok(1));
        for way in [corner.to_string(), textured] {
            let lost = way.replace(
                "  reference at",
                "  the reference holds no quad (its background alone)\n  reference at",
            );
            assert!(super::glesfeat_no_quad(&format!("test G2{lost}"), "G2", 2).is_err());
        }
        // A modelled way that lost its quad.
        let lost = modelled.replace(
            "  reference at",
            "  the reference holds no quad\n  reference at",
        );
        assert!(super::glesfeat_no_quad(&format!("test G2{lost}"), "G2", 2).is_err());
        // An unmodelled way that showed one (the fork drew it after all).
        let shown = clear.replace("  the reference holds no quad (its background alone)\n", "");
        assert!(super::glesfeat_no_quad(&format!("test G2{shown}"), "G2", 2).is_err());
        // An unmodelled way that never rendered (the TA silent): no refusal.
        let silent = clear
            .replace("  the reference holds no quad (its background alone)\n", "")
            .replace("rendered true then true", "rendered false then false");
        assert_eq!(
            super::glesfeat_no_quad(&format!("test G2{silent}"), "G2", 2),
            Ok(0)
        );
        // G4's way 2 on any form.
        let g4 = modelled.replace("G2 way 1", "G4 way 2").replace(
            "  reference at",
            "  the reference holds no quad\n  reference at",
        );
        assert_eq!(
            super::glesfeat_no_quad(&format!("test G4{g4}"), "G4", 4),
            Ok(1)
        );
    }

    /// Every scratch file and raw binary goes through the helpers that
    /// create their folders: a check that built a path by hand failed in
    /// any fresh checkout ("no screenshot at ...ppm", QEMU can't make the
    /// folder), or relied on a file an earlier check left in target/emu.
    #[test]
    fn emulator_files_go_through_the_helpers() {
        let src = sources();
        let code = src.split("#[cfg(test)]\nmod tests").next().expect("code");
        let code: String = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for (needle, allowed) in [
            ("\"target/emu", 0),
            ("join(\"emulator\")", 1), // emulator_dir
            ("join(\"emu\")", 1),      // emu_dir
        ] {
            assert_eq!(
                code.matches(needle).count(),
                allowed,
                "`{needle}` outside emulator_dir/emu_dir: use scratch(), emu_dir() or raw_image()"
            );
        }
    }

    /// The load is bounded twice over: a fixed number of spinners, each
    /// ended by `timeout`.
    #[test]
    fn the_load_is_bounded() {
        let s = super::load_script(45_441, 90);
        assert!(s.starts_with("for i in $(seq $(nproc)); do "), "{s}");
        assert!(s.contains("timeout 90 bash"), "{s}");
        assert!(s.contains(&format!("{}-45441;", super::LOAD_TAG)), "{s}");
        assert_eq!(s.matches("while").count(), 1, "{s}");
    }

    /// Whether `pkill -f`'s pattern (ERE; only the `.`, `.*` and `[c]`
    /// these patterns use) matches somewhere in `line`.
    fn ere_finds(pat: &str, line: &str) -> bool {
        fn here(p: &[u8], t: &[u8]) -> bool {
            match p {
                [] => true,
                [b'.', b'*', rest @ ..] => (0..=t.len()).any(|i| here(rest, &t[i..])),
                [b'[', c, b']', rest @ ..] => t.first() == Some(c) && here(rest, &t[1..]),
                [b'.', rest @ ..] => !t.is_empty() && here(rest, &t[1..]),
                [c, rest @ ..] => t.first() == Some(c) && here(rest, &t[1..]),
            }
        }
        (0..=line.len()).any(|i| here(pat.as_bytes(), &line.as_bytes()[i..]))
    }

    /// The `pkill -f '...'` pattern in a cleanup command.
    fn pattern(cmd: &str) -> &str {
        cmd.split('\'').nth(1).expect("quoted pattern")
    }

    /// A run's cleanup ends its own emulator and load, never another
    /// session's run (one ended rp-blend mid-check), nor the shell running
    /// the pkill.
    #[test]
    fn cleanup_ends_only_this_runs_processes() {
        let qemu = |port: u16| {
            format!(
                "timeout 70 /home/u/retropane-qemu/build/qemu-system-arm -M x51v -display none -serial tcp:127.0.0.1:{},server=on,wait=on -monitor tcp:127.0.0.1:{port},server,nowait -qmp tcp:127.0.0.1:{},server,nowait -kernel '/mnt/c/x/rp-loader.bin'",
                port - 1,
                port + 1
            )
        };
        let stop = super::stop_own_qemu(45_441);
        assert!(!stop.contains("$("), "it goes through wsl_bash: {stop}");
        let p = pattern(&stop);
        assert!(ere_finds(p, &qemu(45_441)), "{p}");
        assert!(!ere_finds(p, &qemu(45_461)), "another run's emulator");
        assert!(!ere_finds(p, &qemu(4_544)), "a port that is a prefix");
        assert!(!ere_finds(p, &format!("bash -c {stop}")), "its own shell");
        // One deaf to the TERM is killed (it outlived TERM for minutes).
        assert!(stop.contains("pkill -KILL -f "), "{stop}");
        assert!(
            stop.split("pkill").skip(1).all(|k| pattern(k) == p),
            "every kill is this run's: {stop}"
        );

        let spinner = |port: u16| {
            let s = super::load_script(port, 90);
            let body = s.split("bash -c '").nth(1).expect("spinner");
            format!("bash -c {}", body.split('\'').next().expect("body"))
        };
        let stop = super::stop_own_load(45_441);
        let p = pattern(&stop);
        assert!(ere_finds(p, &spinner(45_441)), "{p}");
        assert!(!ere_finds(p, &spinner(45_461)), "another run's load");
        assert!(!ere_finds(p, &format!("bash -c {stop}")), "its own shell");

        // No other pkill: every kill goes through these two.
        let src = sources();
        let code = src.split("#[cfg(test)]\nmod tests").next().expect("code");
        let kills = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//") && l.contains("pkill"))
            .count();
        assert_eq!(kills, 2, "pkill outside stop_own_qemu / stop_own_load");
    }

    /// The body of `pub fn name` in this file.
    fn body(name: &str) -> &'static str {
        let src = sources();
        let start = src.find(&format!("pub fn {name}(")).expect(name);
        let body = &src[start..];
        &body[..body.find("\n}\n").expect("end")]
    }

    /// The threads image's checks are timer deadlines in its own time (a
    /// 5 ms quantum): on host time a busy PC ended a quantum before the
    /// first thread reached its system call.
    #[test]
    fn threads_keep_instruction_time() {
        assert!(body("boot_threads").contains("\"-icount\""));
    }

    /// No check bounds the guest's work by the PC's wall clock: a busy PC
    /// made the drive's 1 MiB read take 8.7 s against an 8 s limit. The
    /// drive check reads the loader's own count of naps mid-command (what
    /// the limit was there to catch), which the loader must report. The
    /// one wall-clock bound left is the idle loader's answer (500 ms; 26 ms
    /// with every core busy), which is about the PC's round trip.
    /// No check waits by a fixed sleep of half a second or more on the PC's
    /// clock (quality audit C2): a wait is on the image (a serial marker,
    /// the screen, a register), in the guest's time (`guest_hold`,
    /// `GuestClock`), or a short pause inside a wait loop (`poll_pause`).
    #[test]
    fn no_fixed_sleeps_of_half_a_second_or_more() {
        let src = sources();
        let code = src
            .split(
                "#[cfg(test)]
mod tests",
            )
            .next()
            .expect("code");
        let mut bad = Vec::new();
        let mut in_poll = false;
        for (i, line) in code.lines().enumerate() {
            // Moved whole into audio.rs, it reads as pub(crate) there.
            if line.starts_with("fn poll_pause") || line.starts_with("pub(crate) fn poll_pause") {
                in_poll = true;
            } else if line.starts_with('}') {
                in_poll = false;
            }
            let Some(at) = line.find("thread::sleep(") else {
                continue;
            };
            let arg = &line[at + "thread::sleep(".len()..];
            let ms = if let Some(v) = arg.strip_prefix("Duration::from_millis(") {
                v.split(')')
                    .next()
                    .and_then(|n| n.replace('_', "").parse::<u64>().ok())
            } else if let Some(v) = arg.strip_prefix("Duration::from_secs(") {
                v.split(')')
                    .next()
                    .and_then(|n| n.replace('_', "").parse::<u64>().ok())
                    .map(|s| s * 1000)
            } else {
                None
            };
            match ms {
                Some(ms) if ms < 500 => {}
                _ if in_poll => {}
                _ => bad.push(format!("line {}: {}", i + 1, line.trim())),
            }
        }
        assert!(
            bad.is_empty(),
            "fixed sleeps (wait on the guest instead): {bad:#?}"
        );
    }

    #[test]
    fn guest_work_is_not_timed_on_the_wall_clock() {
        let drive = body("boot_loader_drive");
        assert!(
            drive.contains("naps mid-command 0,"),
            "drive checks the count"
        );
        assert!(!drive.contains("elapsed() >"), "drive: no wall-clock bound");
        let loader = include_str!("../../../boot/loader/src/main.rs");
        assert!(
            loader.contains("naps mid-command {}"),
            "the loader reports it"
        );
        let src = sources();
        let code = src.split("#[cfg(test)]\nmod tests").next().expect("code");
        let bounds = code.matches("elapsed() >").count() + code.matches("took >").count();
        assert_eq!(
            bounds, 1,
            "a new wall-clock bound: wait on the guest instead"
        );
    }

    /// emu-today holds every press until the screen answers it: no stylus
    /// action with a fixed sleep (a busy host starved the align screen of
    /// samples in a 700 ms hold); and its guest keeps instruction time, so
    /// a starved guest can't overrun the run limit.
    #[test]
    fn a_press_answer_counts_only_near_the_pen() {
        let w = rp_today::W;
        let blank = vec![0u8; w * rp_today::H * 3];
        let mut green = blank.clone();
        // The centre target turning green (inside the masked clock areas
        // of the Today screen, 2026-10-18), and a clock tick far away.
        green[(320 * w + 240) * 3 + 1] = 0xFF;
        assert_eq!(super::press_answer(&green, &blank, 240, 320), 1);
        let mut tick = blank.clone();
        tick[(10 * w + 460) * 3] = 0xFF;
        assert_eq!(super::press_answer(&tick, &blank, 240, 320), 0);
    }

    #[test]
    fn today_presses_wait_for_the_screen() {
        let src = sources();
        let start = src.find("fn boot_loader_today_in(").expect("today");
        let body = &src[start..];
        let body = &body[..body.find("\n}\n").expect("end")];
        assert_eq!(
            body.matches("Action::TouchDown").count(),
            1,
            "only in press"
        );
        assert_eq!(body.matches("Action::TouchUp").count(), 1, "only in press");
        let press = &body[body.find("let press =").expect("press")..];
        let press = &press[..press.find("};").expect("press end")];
        assert!(!press.contains("sleep"), "press must wait on the screen");
        assert!(body.contains("\"-icount\""), "guest time from instructions");
    }

    #[test]
    fn a_frame_s_words_become_red_green_blue() {
        // Black, white, pure red, green and blue, and a mid grey: low
        // byte first.
        let words = [
            0x00, 0x00, 0xFF, 0xFF, 0x00, 0xF8, 0xE0, 0x07, 0x1F, 0x00, 0x10, 0x84,
        ];
        assert_eq!(
            rgb565_to_rgb(&words),
            [
                0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 132, 130, 132
            ]
        );
        // Half a word at the end is not a pixel.
        assert_eq!(rgb565_to_rgb(&[0xFF, 0xFF, 0xFF]).len(), 3);
    }

    #[test]
    fn a_game_file_is_left_off_the_card_only_when_named() {
        let hd = "Ports/valve/resource/HD_BackgroundLayout.txt";
        // Nothing named: nothing left off, whatever the commas.
        for none in ["", ",", " , "] {
            assert!(!left_off(hd, none), "{none:?}");
        }
        assert!(left_off(hd, "hd_backgroundlayout"));
        assert!(left_off(hd, "maps/,hd_background"));
        assert!(left_off(hd, " resource/hd_ "));
        // The plain layout is another file.
        assert!(!left_off(
            "Ports/valve/resource/BackgroundLayout.txt",
            "hd_backgroundlayout"
        ));
        assert!(!left_off(hd, "maps/,sound/"));
    }

    #[test]
    fn the_half_life_check_reads_the_runner_s_and_the_engine_s_lines() {
        let modules = [
            ("server.rpm".to_string(), Vec::new()),
            ("engine.rpm".to_string(), Vec::new()),
        ];
        let good = format!(
            "{XASH_BANNER}\ncard: mounted\nmodule server.rpm: 983 KiB at 0xA9000000 and 99 KiB zeroed, read and checked in 285 ms\ncheck: server.rpm: 499 names, each found by name and named by address: ok\nmodule engine.rpm: 1943 KiB at 0xA91D1000 and 20868 KiB zeroed, read and checked in 572 ms\n[00:00:00] Console initialized.\n[00:00:00] FS_LoadProgs: filesystem_stdio successfully loaded\nXash Error: Changing directory to /Ports failed: No such file or directory\nrunner: the program returned 1\nstack: deepest 68632 of 2097152 bytes\n"
        );
        assert_eq!(xash_args(""), "-dev 2 -rpmemlist -rpshot");
        // The kit's run log: the steps in order, the frame rates after
        // step 4 only, the clean end.
        let notes: String = (0..24)
            .map(|i| {
                format!(
                    "rp-note: frame rate:|{}.{} a second|8.1 ms a frame|(61 frames in 5000 ms)\n",
                    12 + i,
                    i % 10
                )
            })
            .collect();
        let kit = format!(
            "{XASH_BANNER}\nrunner: step 1 of 5 at 0 s on the screen's clock\nrunner: step 2 of 5 at 1 s on the screen's clock\nfloat: add: the generic 23.2 cycles, ours in Rust 16.2, in assembly 13.8; 136320 results compared, 0 differ\nfloat: sub: the generic 23.0 cycles, ours in Rust 16.6, in assembly 13.7; 136320 results compared, 0 differ\nfloat: mul: the generic 21.2 cycles, ours in Rust 9.0, in assembly 6.2; 136320 results compared, 0 differ\nfloat: div: the generic 60.0 cycles, ours in Rust 30.0, in assembly 20.0; 136320 results compared, 0 differ\nfloat: dot: the generic five calls 553.6 cycles, ours five calls 267.9, ours fused 208.5; 12582912 results compared, 0 differ\nfloat: cmp: the generic and ours in assembly; 2098752 results compared, 0 differ\nrp-note: frame rate:|99.9 a second|x\nrunner: step 3 of 5 at 70 s on the screen's clock\nrunner: step 4 of 5 at 150 s on the screen's clock\n{notes}runner: step 5 of 5 at 270 s on the screen's clock\nframe 3000, the last, written to /rp-xash/frame.565\nsound: the codec is down (true), the board as found\nrunner: the longest stretch without a sign of life (a card transfer, a clock read, a printed line) was 4100 ms; the loader's run limit is 30000 ms (0: none armed)\nrunner: the program returned 0\n"
        );
        let rates = xash_frame_rates(&kit);
        assert_eq!(rates.len(), 24, "the one before step 4 is not the map's");
        assert_eq!((rates[0], rates[23]), (120, 353));
        let lines = check_xash_kit(&kit).expect("a good run of the kit");
        assert!(lines[1].contains("up at 70 s") && lines[1].contains("playing at 150 s"));
        assert!(lines[3].contains("4100 ms"));
        for (bad, why) in [
            (
                kit.replace("runner: step 4 of 5", "runner: step 4 of 6"),
                "a step missing",
            ),
            (kit.replace("returned 0", "returned 1"), "an error's return"),
            (
                kit.replace("the last, written", "not written"),
                "no last frame",
            ),
            (kit.replace(&notes, ""), "no frame rate"),
            (
                format!("{kit}[run log full: later output dropped]"),
                "an overflow",
            ),
            (format!("{kit}_Mem_Alloc: out of memory"), "out of memory"),
            (format!("{kit}SETUP-FAIL x"), "a crash"),
            (
                kit.replace("codec is down (true)", "codec is down (false)"),
                "the sound left up",
            ),
            (
                kit.replace("was 4100 ms", "was 15000 ms"),
                "half the run limit without a sign of life",
            ),
            (
                kit.replace(
                    "compared, 0 differ\nfloat: sub",
                    "compared, 3 differ\nfloat: sub",
                ),
                "ours differ from the compiler's",
            ),
            (
                kit.replace("float: mul:", "float: div:"),
                "a float routine not said",
            ),
            (
                kit.replace("printed line) was", "printed line) is"),
                "no longest stretch said",
            ),
        ] {
            assert!(check_xash_kit(&bad).is_err(), "{why}");
        }
        assert_eq!(
            xash_args(" +map c1a0 -rpfps\n"),
            "-dev 2 -rpmemlist -rpshot +map c1a0 -rpfps"
        );
        assert_eq!(xash_load_ms(&good, "engine.rpm"), Some(572));
        assert_eq!(xash_load_ms(&good, "server.rpm"), Some(285));
        assert_eq!(xash_load_ms(&good, "client.rpm"), None);
        let lines = check_xash(&good, &modules).expect("a good run");
        assert_eq!(lines.len(), 3);
        assert!(lines[1].starts_with("engine.rpm: read, checked and zeroed in 572 ms"));
        // Each thing the check looks for, taken away or spoiled.
        let without = |what: &str| good.replace(what, "");
        for (bad, why) in [
            (without(XASH_BANNER), "first line"),
            (without("module engine.rpm: 1943 KiB"), "`module engine.rpm"),
            (
                without("check: server.rpm: 499 names"),
                "`check: server.rpm",
            ),
            (without("Console initialized."), "Console initialized"),
            (
                without("FS_LoadProgs: filesystem_stdio successfully loaded"),
                "FS_LoadProgs",
            ),
            (
                without("Xash Error: Changing directory to /Ports failed"),
                "Xash Error",
            ),
            (
                without("runner: the program returned 1"),
                "did not come back",
            ),
            (
                good.replace("address: ok", "address: FAILED"),
                "refused or a check failed",
            ),
            (
                format!("{good}module client.rpm not loaded: it is damaged\n"),
                "refused or a check failed",
            ),
        ] {
            let err = check_xash(&bad, &modules).expect_err(why);
            assert!(err.contains(why), "{why}: {err}");
        }
        // The engine's lines in another order are not its start-up.
        let swapped = good
            .replace("FS_LoadProgs: filesystem_stdio successfully loaded", "@")
            .replace(
                "Console initialized.",
                "FS_LoadProgs: filesystem_stdio successfully loaded",
            )
            .replace('@', "Console initialized.");
        assert!(check_xash(&swapped, &modules).is_err());
        // A time that is not a number is not a time.
        assert_eq!(
            xash_load_ms(
                "module engine.rpm: read and checked in soon ms\n",
                "engine.rpm"
            ),
            None
        );
    }

    #[test]
    fn the_stack_check_passes_80_percent_and_fails_above() {
        use super::check_stack;
        assert_eq!(check_stack("no report").unwrap(), None);
        // The guard words written (quality audit C27, C90): a failure
        // whatever the depth says.
        assert!(check_stack("stack: deepest 100 of 16384 bytes - OVERFLOWED: the guard words at its bottom were written").is_err());
        assert_eq!(
            check_stack("stack: deepest 6108 of 12288 bytes\n").unwrap(),
            Some((6108, 12288))
        );
        assert!(check_stack("stack: deepest 8192 of 10240 bytes").is_ok());
        assert!(check_stack("stack: deepest 23480 of 24576 bytes").is_err());
        // Two runs in one output: either over 80% fails.
        assert!(
            check_stack("stack: deepest 100 of 16384 bytes\nstack: deepest 15000 of 16384 bytes")
                .is_err()
        );
        assert!(check_stack("stack: deepest lots of room").is_err());
    }

    /// Quality audit C40: the folder watched for a `local/` file is the
    /// nearest that exists, so a file (or folder, or link) arriving with
    /// an old time still changes something cargo watches.
    #[test]
    fn a_local_file_is_watched_through_the_nearest_existing_folder() {
        mod local_input {
            include!("../../../tools/build/local_input.rs");
            pub fn nearest(p: &std::path::Path) -> Option<std::path::PathBuf> {
                nearest_existing_dir(p)
            }
        }
        let root = std::env::temp_dir().join(format!("rp-c40-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("local/concept/picture.rgb565");
        // No local/: the root itself.
        assert_eq!(local_input::nearest(&file), Some(root.clone()));
        std::fs::create_dir_all(root.join("local")).unwrap();
        assert_eq!(local_input::nearest(&file), Some(root.join("local")));
        std::fs::create_dir_all(root.join("local/concept")).unwrap();
        assert_eq!(
            local_input::nearest(&file),
            Some(root.join("local/concept"))
        );
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            local_input::nearest(&file),
            Some(root.join("local/concept"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Quality audit C40's last case: a picture overwritten in place by an
    /// older-dated copy changes the fingerprint the build scripts watch;
    /// a file outside their folders doesn't.
    #[test]
    fn an_older_copy_over_a_local_picture_changes_the_fingerprint() {
        let root = std::env::temp_dir().join(format!("rp-c40b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let none = crate::local_inputs(&root);
        std::fs::create_dir_all(root.join("local/concept")).unwrap();
        let file = root.join("local/concept/picture.rgb565");
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        let write = |bytes: &[u8], time: std::time::SystemTime| {
            std::fs::write(&file, bytes).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        write(b"first", old);
        let first = crate::local_inputs(&root);
        assert_ne!(first, none);
        assert_eq!(
            crate::local_inputs(&root),
            first,
            "steady when nothing changes"
        );
        // Same length, an even older time: cargo's time check misses this.
        write(b"other", old - std::time::Duration::from_secs(86_400));
        let second = crate::local_inputs(&root);
        assert_ne!(second, first);
        // A run log in local/ isn't an input.
        std::fs::write(root.join("local/rp-today-run.txt"), b"log").unwrap();
        assert_eq!(crate::local_inputs(&root), second);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Quality audit C22: a scale's first window read too high (part B's
    /// onset, 2026-10-22: one window of note 4, then note 1) is not a
    /// replay; a quarter second of earlier notes still is.
    #[test]
    fn e3_rising_ignores_one_wrong_window_and_catches_a_replay() {
        use super::Rising;
        let run = |notes: &[Option<usize>]| -> Option<(usize, usize)> {
            let mut r = Rising::default();
            for (k, n) in notes.iter().enumerate() {
                match n {
                    Some(n) => {
                        if let Some(high) = r.note(*n) {
                            return Some((k, high));
                        }
                    }
                    None => r.other(),
                }
            }
            None
        };
        // Five windows a note (100 ms of 20 ms windows), notes from `from`.
        let scale = |from: usize, to: usize| -> Vec<Option<usize>> {
            (from..to).flat_map(|n| [Some(n); 5]).collect()
        };
        // The failing run's onset: silence, note 4 once, then the scale.
        let mut onset = vec![None, None, Some(3)];
        onset.extend(scale(0, 24));
        assert_eq!(run(&onset), None);
        // A join window between notes, read high or low.
        let mut joins = scale(0, 6);
        joins.insert(10, Some(9));
        joins.insert(20, Some(0));
        assert_eq!(run(&joins), None);
        // A replay: the ring's last quarter second again after note 12.
        let mut replay = scale(0, 12);
        replay.extend(scale(7, 12));
        assert_eq!(run(&replay), Some((61, 11)));
    }

    /// Run FI's check reads the X51v's own lines (local/rp-gpubench-runFI.txt).
    #[test]
    fn run_fi_reads_the_render_done_words() {
        let device = "  FI enables as found (0x00000000): idle 0x00000000; 2D busy 0x00820000, done (true) 0x00000000, cleared 0x00000000; 3D started true: busy 0x00000000, done 0x0000000c, after the renderer's poll 0x00000048, cleared 0x00000000
  FI enables 0 (0x00000000): idle 0x00000000; 2D busy 0x00820000, done (true) 0x00000000, cleared 0x00000000; 3D started true: busy 0x00000000, done 0x0000004c, after the renderer's poll 0x00000048, cleared 0x00000000
  FI enables 3D false";
        assert_eq!(super::fi_render_done(device), vec![0x0c, 0x4c]);
        assert!(super::fi_render_done("3D started true: busy 0x0, done 0xzz").is_empty());
    }

    #[test]
    fn a_wsl_build_is_found_by_its_source_folder() {
        use super::wsl_source_dir;
        assert_eq!(
            wsl_source_dir("$HOME/retropane-qemu-029/build/qemu-system-arm"),
            Some("$HOME/retropane-qemu-029")
        );
        assert_eq!(wsl_source_dir("/usr/bin/qemu-system-arm"), None);
        assert_eq!(wsl_source_dir("/build/qemu-system-arm"), None);
    }

    #[test]
    fn mbx_blend_b7_compares_all_but_bit_21() {
        use super::{MBX_BLEND_B7_DEVICE, MBX_BLEND_B7_UNMODELLED, mbx_blend_b7_mismatches};
        let lines: Vec<&str> = MBX_BLEND_B7_DEVICE
            .lines()
            .filter(|l| !l.starts_with('#'))
            .collect();
        // 3 conversion lines, 6 blend lines, 30 tries.
        assert_eq!(lines.len(), 3 + 6 + 30);
        let log = lines.join("\n");
        assert!(mbx_blend_b7_mismatches(&log, MBX_BLEND_B7_DEVICE).is_empty());
        // One channel's count off: caught.
        let off = log.replacen("truncates 256", "truncates 255", 1);
        assert_eq!(mbx_blend_b7_mismatches(&off, MBX_BLEND_B7_DEVICE).len(), 1);
        // A try missing: caught.
        let short: String = lines
            .iter()
            .filter(|l| !l.starts_with("B7c blend word 0x02000001:"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(
            mbx_blend_b7_mismatches(&short, MBX_BLEND_B7_DEVICE).len(),
            1
        );
        // Bit 21's line differing (the emulator writes the copy): not counted.
        let bit21: String = lines
            .iter()
            .filter(|l| !l.starts_with(MBX_BLEND_B7_UNMODELLED))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(mbx_blend_b7_mismatches(&bit21, MBX_BLEND_B7_DEVICE).is_empty());
    }

    #[test]
    fn mbx_blend_device_matches_itself_and_catches_a_pixel() {
        use super::{MBX_BLEND_DEVICE, mbx_blend_mismatches};
        let log: String = MBX_BLEND_DEVICE
            .lines()
            .map(|l| format!("      {l}\n"))
            .collect();
        assert_eq!(
            mbx_blend_mismatches(&log, MBX_BLEND_DEVICE),
            Vec::<String>::new()
        );
        // An unblended (untouched) row, as an emulator without the model gives.
        let off = log.replace(
            "B2 0x09100000: 009d 0217 05a8 0722",
            "B2 0x09100000: 001f 001f 001f 001f",
        );
        assert_eq!(mbx_blend_mismatches(&off, MBX_BLEND_DEVICE).len(), 1);
        // The unknown pixels are not compared.
        let free = log.replace(
            "B3 code 12 src16 plain: 0060 0460 946d dc76",
            "B3 code 12 src16 plain: 0060 0460 0000 0000",
        );
        assert!(mbx_blend_mismatches(&free, MBX_BLEND_DEVICE).is_empty());
        // The frame within 0.2% (device run 2), but not a line short.
        let run2 = log.replace(
            "17712 us a frame (56458 mHz), 27460 ns",
            "17710 us a frame (56465 mHz), 27457 ns",
        );
        assert!(mbx_blend_mismatches(&run2, MBX_BLEND_DEVICE).is_empty());
        let short = log.replace("lines 0..644 (645)", "lines 0..643 (644)");
        assert_eq!(mbx_blend_mismatches(&short, MBX_BLEND_DEVICE).len(), 1);
        // A VEVENT on the wrong line.
        let late = log.replace(
            "first at lines [400, 400, 400]",
            "first at lines [403, 403, 405]",
        );
        assert_eq!(mbx_blend_mismatches(&late, MBX_BLEND_DEVICE).len(), 1);
    }

    use super::*;

    #[test]
    fn probe_checksum_matches_the_image() {
        // Same vector as rp-probe's report test.
        let sum: u32 = b"CPU ID 69054117".iter().map(|&b| u32::from(b)).sum();
        assert_eq!(
            u32::from(probe_checksum("CPU ID 69054117      ")),
            sum % 256
        );
    }

    /// Every USB chardev a test names fits in the run's port block, so no
    /// test reaches past it into another run's ports.
    #[test]
    fn usb_ports_fit_the_port_block() {
        let src = sources();
        let mut seen = 0;
        for call in [
            "usb_connect(",
            "usb_args(",
            "msc_args(",
            "mtp_args(",
            "usb_port(",
            "Initiator::connect(",
        ] {
            for rest in src.split(call).skip(1) {
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if let Ok(n) = digits.parse::<u16>() {
                    assert!(n < USB_PORTS, "{call}{n}): past the port block");
                    seen += 1;
                }
            }
        }
        assert!(seen > 10, "the scan found the calls");
        assert!(PORT_FIRST as u32 + PORT_BLOCK as u32 * PORT_BLOCKS as u32 <= 49_152);
    }

    #[test]
    fn probe_report_checks() {
        let line = |p: u8, t: &str| format!("P{p}|{t:<37} {:02X}", probe_checksum(t));
        let mut out = String::new();
        for (p, t) in [
            (1, "1 SYSTEM"),
            (2, "2 WM STATE"),
            (3, "3 2700G"),
            (4, "4 BENCH"),
        ] {
            out += &line(p, t);
            out.push('\n');
        }
        for t in PROBE_EXPECT {
            out += &line(4, t);
            out.push('\n');
        }
        assert_eq!(check_probe_report(&out), Ok(4 + PROBE_EXPECT.len()));
        let bad = out.replacen("1 SYSTEM", "1 SYST3M", 1);
        assert!(check_probe_report(&bad).unwrap_err().contains("checksum"));
        // A failed check fails the report, unless it's a listed emulator
        // limit.
        let failed = out.clone()
            + &line(4, "check mem FAIL short")
            + "
";
        assert!(
            check_probe_report(&failed)
                .unwrap_err()
                .contains("`mem` failed")
        );
        let known = out
            + &line(4, "check wmmx_mix FAIL differs from")
            + "
";
        // rp-v0.30.0 models it: no longer a limit.
        assert!(check_probe_report(&known).is_err());
        assert_eq!(
            check_probe_report_with(&known, &[("wmmx_mix", "a known limit")]),
            Ok(5 + PROBE_EXPECT.len())
        );
    }

    #[test]
    fn parses_bench_lines() {
        let r = parse_bench("noise\nBENCH memcpy_64k 3250 10\nBENCH bad x 1\nBENCH-DONE\n");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "memcpy_64k");
        assert!((r[0].ns - 100_000.0).abs() < 1e-6); // 3250 ticks = 1 ms, / 10
    }

    #[test]
    fn the_emulator_never_plays_sound_out_loud() {
        let file = "wav,id=rpsilent,path=t.wav";
        let silent = silent_unless_recorded(&["-usb"], file);
        assert_eq!(
            silent,
            ["-usb", "-audiodev", file, "-machine", "audiodev=rpsilent"]
        );
        // A check that records keeps its own backend.
        let recorded = [
            "-audiodev",
            "wav,id=snd,path=x.wav",
            "-machine",
            "audiodev=snd",
        ];
        assert_eq!(silent_unless_recorded(&recorded, file), recorded);
    }

    #[test]
    fn touch_lines_match_within_tolerance() {
        assert!(touch_near("KEY Up up\nTOUCH 119 161\n", 120, 160));
        assert!(!touch_near("TOUCH 110 160\n", 120, 160));
        assert!(!touch_near("TOUCH up\n", 120, 160));
    }

    #[test]
    fn windows_paths_map_to_wsl_mounts() {
        assert_eq!(
            to_wsl_path(Path::new(r"C:\Users\x\a b")),
            "/mnt/c/Users/x/a b"
        );
        assert_eq!(to_wsl_path(Path::new(r"\\?\D:\r")), "/mnt/d/r");
        assert_eq!(to_wsl_path(Path::new("/already/unix")), "/already/unix");
    }
}
