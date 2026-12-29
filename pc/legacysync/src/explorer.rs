//! The Axim in Windows Explorer (ADR-0037 L-A, R66): "Axim X51v" in This PC
//! with the PDA icon, opening onto the SD card, the CF card and Internal,
//! each with its own icon. Windows' own MTP driver shows every storage as
//! the same gray drive; a small filter above it answers the one question
//! Explorer asks and that driver doesn't (`explorer-icons/icons.h`).
//!
//! The filter is a driver package, so Windows asks for an administrator
//! once. The package travels inside this program; the administrator's half
//! writes it where only an administrator can, then runs `setup.ps1` on it.

use std::path::{Path, PathBuf};
use std::process::Command;

const SETUP: &[u8] = include_bytes!("../explorer-icons/setup.ps1");
const INF: &[u8] = include_bytes!("../explorer-icons/pkg/legacysyncicons.inf");
const PACKAGE: [(&str, &[u8]); 4] = [
    ("legacysyncicons.inf", INF),
    (
        "legacysyncicons.cat",
        include_bytes!("../explorer-icons/pkg/legacysyncicons.cat"),
    ),
    (
        "LegacySyncIcons.dll",
        include_bytes!("../explorer-icons/pkg/LegacySyncIcons.dll"),
    ),
    ("pda.ico", include_bytes!("../explorer-icons/pkg/pda.ico")),
];

/// The icons' credits, shown wherever LegacySync lists its own.
pub const CREDITS: [&str; 2] = [
    "PDA icon by Icons-Land, http://www.icons-land.com",
    "SD and CF card icons by Juanje, puntodepartida.com",
];

/// What Windows has of ours now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    /// No package of ours.
    Absent,
    /// A package of ours, not this program's own.
    Other,
    /// This program's package.
    Current,
}

/// What `infs` (the `oem*.inf` files Windows keeps of added packages) say.
fn state_of<'a>(infs: impl Iterator<Item = &'a [u8]>) -> State {
    let ours: &[u8] = br#"ServiceBinary="%12%\UMDF\LegacySyncIcons.dll""#;
    let mut state = State::Absent;
    for inf in infs {
        if inf == INF {
            return State::Current;
        }
        if inf.windows(ours.len()).any(|w| w == ours) {
            state = State::Other;
        }
    }
    state
}

fn windows() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
}

/// What Windows has now; no administrator needed.
#[must_use]
pub fn state() -> State {
    let mut infs = Vec::new();
    for e in std::fs::read_dir(windows().join("INF"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("oem") && name.ends_with(".inf") {
            infs.extend(std::fs::read(e.path()));
        }
    }
    state_of(infs.iter().map(Vec::as_slice))
}

fn powershell() -> Command {
    let mut c = Command::new(windows().join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    c.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
    ]);
    c
}

/// This program run again as administrator (Windows asks), waited for.
fn as_administrator(what: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().replace('\'', "''");
    let ask = format!(
        "try {{ $p = Start-Process -FilePath '{exe}' -ArgumentList 'explorer-icons','{what}' -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ErrorAction Stop; exit $p.ExitCode }} catch {{ exit 5 }}"
    );
    let status = powershell()
        .args(["-Command", &ask])
        .status()
        .map_err(|e| format!("Windows PowerShell: {e}"))?;
    match status.code() {
        Some(0) => Ok(()),
        Some(5) => Err("Windows' question was answered No: nothing was changed".into()),
        _ => Err(format!("it didn't work; {} says why", log().display())),
    }
}

fn own_folder() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from)
        .join("LegacySync")
}

fn log() -> PathBuf {
    own_folder().join("explorer-icons.log")
}

fn unpack(dir: &Path) -> Result<(), String> {
    // (what an interrupted run left)
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, bytes) in PACKAGE.into_iter().chain([("setup.ps1", SETUP)]) {
        std::fs::write(dir.join(name), bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// The administrator's half: `what` is `install` or `remove`.
fn elevated(what: &str) -> Result<(), String> {
    let dir = own_folder().join("explorer-icons");
    unpack(&dir)?;
    let out = powershell()
        .arg("-File")
        .arg(dir.join("setup.ps1"))
        .args(["-Do", what, "-Package"])
        .arg(&dir)
        .output()
        .map_err(|e| format!("Windows PowerShell: {e}"))?;
    let mut text = out.stdout;
    text.extend_from_slice(&out.stderr);
    // The log is for a person to read: the work is done either way.
    let _ = std::fs::write(log(), &text);
    let _ = std::fs::remove_dir_all(&dir);
    if out.status.success() {
        if what == "remove" {
            let _ = std::fs::remove_dir_all(own_folder());
        }
        return Ok(());
    }
    Err(String::from_utf8_lossy(&text).into_owned())
}

/// Puts the icons on this PC; asks for the administrator only when Windows
/// hasn't this program's own package already.
///
/// # Errors
/// The question refused, or what Windows said.
pub fn install() -> Result<(), String> {
    #[cfg(windows)]
    crate::tiles::set_now();
    if state() == State::Current {
        println!("legacysync: the Axim's icons are in Explorer already");
        return Ok(());
    }
    println!(
        "legacysync: Windows will ask for permission once, for the Axim's icons in Explorer (signed on this PC, trusted by this PC only)"
    );
    as_administrator("install-as-administrator")?;
    if state() != State::Current {
        return Err("Windows has no trace of the package".into());
    }
    println!("legacysync: the Axim's icons are in Explorer; plug the X51v in again to see them");
    Ok(())
}

/// Takes the icons, and the PC's trust in them, off this PC.
///
/// # Errors
/// The question refused, or what Windows said.
pub fn remove() -> Result<(), String> {
    if state() == State::Absent {
        println!("legacysync: the Axim's icons aren't on this PC");
        return Ok(());
    }
    as_administrator("remove-as-administrator")?;
    if state() != State::Absent {
        return Err("Windows still has the package".into());
    }
    println!("legacysync: the Axim's icons are off this PC; it shows as Windows alone shows it");
    Ok(())
}

/// `legacysync explorer-icons <install|remove|status>`.
///
/// # Errors
/// As [`install`] and [`remove`]; an unknown word.
pub fn command(args: &[String]) -> Result<(), String> {
    match args {
        [a] if a == "install" => install(),
        [a] if a == "remove" => remove(),
        [a] if a == "install-as-administrator" => elevated("install"),
        [a] if a == "remove-as-administrator" => elevated("remove"),
        // The test Windows' pretend Axim, by its path.
        #[cfg(windows)]
        [a, path] if a == "tiles" => crate::tiles::set_for(path).map(|new| {
            println!(
                "legacysync: Tiles {}",
                if new { "set" } else { "set before" }
            );
        }),
        [a] if a == "status" => {
            println!(
                "legacysync: {}",
                match state() {
                    State::Absent => "the Axim's icons aren't on this PC",
                    State::Other => "an older set of the Axim's icons is on this PC",
                    State::Current => "the Axim's icons are in Explorer",
                }
            );
            for c in CREDITS {
                println!("  {c}");
            }
            Ok(())
        }
        _ => Err("usage: legacysync explorer-icons <install|remove|status>".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inf() -> String {
        String::from_utf8(INF.to_vec()).unwrap()
    }

    #[test]
    fn what_windows_has_is_told_from_its_copies() {
        let old = inf().replace("DriverVer=", "DriverVer=01/01/2020,0.0.0.1 ;");
        let other = b"[Version]\r\nProvider=Someone".as_slice();
        assert_eq!(state_of([].into_iter()), State::Absent);
        assert_eq!(state_of([other].into_iter()), State::Absent);
        assert_eq!(state_of([other, old.as_bytes()].into_iter()), State::Other);
        assert_eq!(state_of([old.as_bytes(), INF].into_iter()), State::Current);
    }

    /// In drive mode (`bcdDevice` 26.01) the Axim has the same vendor,
    /// product and interface: matched without its revision, the filter
    /// would take its drives away.
    #[test]
    fn only_the_portable_device_layouts_are_matched() {
        let inf = inf();
        let ids: Vec<&str> = inf
            .lines()
            .filter_map(|l| l.split_once("Axim_Install,USB\\").map(|(_, id)| id.trim()))
            .collect();
        assert_eq!(
            ids,
            [
                "VID_1209&PID_0001&REV_2602&MI_02",
                "VID_1209&PID_0001&REV_2603&MI_03"
            ]
        );
    }

    /// The package is built apart (its driver needs Microsoft's kit): these
    /// hold it to its sources.
    #[test]
    fn the_package_is_its_sources_and_the_icons_are_as_made() {
        assert_eq!(
            inf().replace("\r\n", "\n"),
            include_str!("../explorer-icons/legacysyncicons.inf").replace("\r\n", "\n")
        );
        let file = |n: &str| PACKAGE.iter().find(|p| p.0 == n).unwrap().1;
        // Icons-Land's licence: never changed in any way.
        assert_eq!(
            file("pda.ico"),
            include_bytes!("../../../assets/device/pda.ico")
        );
        let dll = file("LegacySyncIcons.dll");
        for icon in [
            include_bytes!("../../../assets/cards/card-sd.ico").as_slice(),
            include_bytes!("../../../assets/cards/card-compact-flash.ico"),
            include_bytes!("../explorer-icons/flash.ico"),
        ] {
            assert!(dll.windows(icon.len()).any(|w| w == icon));
        }
    }
}
