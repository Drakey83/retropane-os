//! R443: the emulator's Windows package checked for every DLL it needs
//! before it is started.
//!
//! Windows' way: start the program and let a missing DLL show an error box
//! (the loader's "was not found", or a DLL's own: rp-v0.35.1's SDL2.dll is
//! sdl2-compat, which loads SDL3.dll at start and, without it, waits on a
//! "Failed loading SDL3 library" box that the owner had to click, twice, a
//! check hung behind it meanwhile). Ours: read the package's own files on
//! the PC first, each program's import and delay-import tables (every DLL
//! named there, the bundled ones followed in turn) and the one DLL known to
//! load another by name (sdl2-compat's SDL3.dll), and refuse a package with
//! a plain error naming the missing file, before anything is started: no
//! box, no hung check, and any future missing DLL is caught the same way,
//! not only SDL3's.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// The data directories this check reads: imports and delay imports.
const DIR_IMPORT: usize = 1;
const DIR_DELAY: usize = 13;

/// Bounds against a malformed file (the package is downloaded): at most
/// this many DLLs named by one file, and names this long.
const MAX_DLLS: usize = 256;
const MAX_NAME: usize = 260;

/// The DLL names a PE file (PE32 or PE32+) imports, at load time or delayed,
/// lower-cased. `None` if the file isn't a PE this reader understands.
pub(crate) fn imported_dlls(file: &[u8]) -> Option<Vec<String>> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(file.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(file.get(o..o + 4)?.try_into().ok()?));
    if file.get(0..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3C)? as usize;
    if file.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let coff = pe + 4;
    let nsec = usize::from(u16_at(coff + 2)?);
    let opt_size = usize::from(u16_at(coff + 16)?);
    let opt = coff + 20;
    let dirs = match u16_at(opt)? {
        0x10B => opt + 96,
        0x20B => opt + 112,
        _ => return None,
    };
    let ndirs = u32_at(dirs - 4)? as usize;
    let table = opt + opt_size;
    let sections: Vec<(u32, u32, u32)> = (0..nsec)
        .map(|i| {
            let s = table + i * 40;
            // (rva, size in memory or on disk, the larger; file offset)
            let vsize = u32_at(s + 8)?;
            let rva = u32_at(s + 12)?;
            let raw = u32_at(s + 16)?;
            Some((rva, vsize.max(raw), u32_at(s + 20)?))
        })
        .collect::<Option<_>>()?;
    let offset = |rva: u32| -> Option<usize> {
        sections.iter().find_map(|&(at, size, raw)| {
            (rva >= at && rva - at < size)
                .then(|| (raw as usize).checked_add((rva - at) as usize))?
        })
    };
    let name_at = |rva: u32| -> Option<String> {
        let o = offset(rva)?;
        let bytes = file.get(o..file.len().min(o + MAX_NAME))?;
        let end = bytes.iter().position(|&b| b == 0)?;
        let s = std::str::from_utf8(&bytes[..end]).ok()?;
        Some(s.to_ascii_lowercase())
    };
    let mut out = Vec::new();
    // (directory, descriptor size, where its name RVA sits)
    for (dir, size, name_off) in [(DIR_IMPORT, 20usize, 12usize), (DIR_DELAY, 32, 4)] {
        if dir >= ndirs {
            continue;
        }
        let rva = u32_at(dirs + dir * 8)?;
        if rva == 0 {
            continue;
        }
        let at = offset(rva)?;
        for i in 0..MAX_DLLS {
            let d = at + i * size;
            let desc = file.get(d..d + size)?;
            if desc.iter().all(|&b| b == 0) {
                break;
            }
            let name = u32::from_le_bytes(desc[name_off..name_off + 4].try_into().ok()?);
            out.push(name_at(name)?);
        }
    }
    Some(out)
}

/// DLLs a bundled DLL loads by name at start, not through its tables: the
/// file (lower-case) and the bytes that mark the build that does it. One
/// entry today, sdl2-compat (an SDL2.dll that names "SDL3.dll").
const LOADS_BY_NAME: &[(&str, &[u8], &str)] = &[("sdl2.dll", b"SDL3.dll", "sdl3.dll")];

/// Windows' API sets resolve inside the system, never to a file.
fn api_set(dll: &str) -> bool {
    dll.starts_with("api-ms-") || dll.starts_with("ext-ms-")
}

/// The DLLs `exe` needs that neither its folder nor the system holds, each
/// with the file that needs it. `read` gives a bundled file's bytes;
/// `bundled` and `system` are the lower-case names present.
pub(crate) fn missing(
    exe: &str,
    bundled: &BTreeSet<String>,
    system: &dyn Fn(&str) -> bool,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<(String, String)>, String> {
    let mut todo = vec![exe.to_ascii_lowercase()];
    let mut seen: BTreeSet<String> = todo.iter().cloned().collect();
    let mut gone = Vec::new();
    while let Some(file) = todo.pop() {
        let bytes = read(&file).ok_or_else(|| format!("{file}: could not be read"))?;
        let mut needs = imported_dlls(&bytes)
            .ok_or_else(|| format!("{file}: not a Windows program this check can read"))?;
        for &(dll, mark, loads) in LOADS_BY_NAME {
            if file == dll && bytes.windows(mark.len()).any(|w| w == mark) {
                needs.push(loads.to_string());
            }
        }
        for need in needs {
            if api_set(&need) {
                continue;
            }
            if bundled.contains(&need) {
                if seen.insert(need.clone()) {
                    todo.push(need);
                }
            } else if !system(&need) {
                gone.push((need, file.clone()));
            }
        }
    }
    gone.sort();
    gone.dedup();
    Ok(gone)
}

/// Checks the package beside `exe` once a run; the error names each missing
/// DLL and what needs it.
pub(crate) fn check(exe: &Path) -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    static CHECKED: std::sync::OnceLock<std::sync::Mutex<HashMap<PathBuf, Result<(), String>>>> =
        std::sync::OnceLock::new();
    let map = CHECKED.get_or_init(Default::default);
    let mut map = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.entry(exe.to_path_buf())
        .or_insert_with(|| check_now(exe))
        .clone()
}

fn check_now(exe: &Path) -> Result<(), String> {
    let dir = exe.parent().ok_or("the emulator has no folder")?;
    let bundled: BTreeSet<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| Some(e.ok()?.file_name().to_str()?.to_ascii_lowercase()))
        .collect();
    let system_dir =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32");
    let system = |dll: &str| system_dir.join(dll).exists();
    let read = |f: &str| std::fs::read(dir.join(f)).ok();
    let name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the emulator's name")?;
    let gone = missing(name, &bundled, &system, &read)?;
    if gone.is_empty() {
        return Ok(());
    }
    let list: Vec<String> = gone
        .iter()
        .map(|(dll, by)| format!("{dll} (needed by {by})"))
        .collect();
    Err(format!(
        "the emulator in {} lacks {}: it would stop on a Windows error box, so it is not started (R443). Delete that folder for a fresh download, or use an xtask built at today's pin",
        dir.display(),
        list.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PE32+ file with one section at RVA 0x1000 (file offset 0x200)
    /// holding an import directory naming `imports` and a delay-import one
    /// naming `delayed`, plus `extra` bytes.
    fn pe(imports: &[&str], delayed: &[&str], extra: &[u8]) -> Vec<u8> {
        let mut f = vec![0u8; 0x200];
        f[0..2].copy_from_slice(b"MZ");
        f[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        let coff = 0x84;
        f[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes());
        let opt_size: u16 = 112 + 16 * 8;
        f[coff + 16..coff + 18].copy_from_slice(&opt_size.to_le_bytes());
        let opt = coff + 20;
        f[opt..opt + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
        f[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
        // The section: names first, then the two descriptor tables.
        let mut sec = Vec::new();
        let name_rva = |sec: &mut Vec<u8>, n: &str| {
            let rva = 0x1000 + sec.len() as u32;
            sec.extend_from_slice(n.as_bytes());
            sec.push(0);
            rva
        };
        let imp: Vec<u32> = imports.iter().map(|n| name_rva(&mut sec, n)).collect();
        let del: Vec<u32> = delayed.iter().map(|n| name_rva(&mut sec, n)).collect();
        while sec.len() % 4 != 0 {
            sec.push(0);
        }
        let imp_at = 0x1000 + sec.len() as u32;
        for r in &imp {
            let mut d = [0u8; 20];
            d[12..16].copy_from_slice(&r.to_le_bytes());
            d[16..20].copy_from_slice(&1u32.to_le_bytes());
            sec.extend_from_slice(&d);
        }
        sec.extend_from_slice(&[0u8; 20]);
        let del_at = 0x1000 + sec.len() as u32;
        for r in &del {
            let mut d = [0u8; 32];
            d[0..4].copy_from_slice(&1u32.to_le_bytes());
            d[4..8].copy_from_slice(&r.to_le_bytes());
            sec.extend_from_slice(&d);
        }
        sec.extend_from_slice(&[0u8; 32]);
        sec.extend_from_slice(extra);
        let dirs = opt + 112;
        f[dirs + 8..dirs + 12].copy_from_slice(&imp_at.to_le_bytes());
        if !delayed.is_empty() {
            f[dirs + 13 * 8..dirs + 13 * 8 + 4].copy_from_slice(&del_at.to_le_bytes());
        }
        let s = opt + usize::from(opt_size);
        f[s..s + 8].copy_from_slice(b".idata\0\0");
        f[s + 8..s + 12].copy_from_slice(&(sec.len() as u32).to_le_bytes());
        f[s + 12..s + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        f[s + 16..s + 20].copy_from_slice(&(sec.len() as u32).to_le_bytes());
        f[s + 20..s + 24].copy_from_slice(&0x200u32.to_le_bytes());
        f.extend_from_slice(&sec);
        f
    }

    fn run(files: &[(&str, Vec<u8>)], system: &[&str]) -> Vec<(String, String)> {
        let bundled: BTreeSet<String> = files.iter().map(|(n, _)| n.to_string()).collect();
        let sys = |d: &str| system.contains(&d);
        let read = |f: &str| files.iter().find(|(n, _)| *n == f).map(|(_, b)| b.clone());
        missing("qemu.exe", &bundled, &sys, &read).unwrap()
    }

    #[test]
    fn reads_load_time_and_delayed_imports() {
        let f = pe(&["SDL2.dll", "KERNEL32.dll"], &["libslirp-0.dll"], &[]);
        assert_eq!(
            imported_dlls(&f).unwrap(),
            ["sdl2.dll", "kernel32.dll", "libslirp-0.dll"]
        );
    }

    #[test]
    fn a_complete_package_passes() {
        let files = [
            (
                "qemu.exe",
                pe(
                    &[
                        "SDL2.dll",
                        "KERNEL32.dll",
                        "api-ms-win-crt-runtime-l1-1-0.dll",
                    ],
                    &[],
                    &[],
                ),
            ),
            ("sdl2.dll", pe(&["KERNEL32.dll"], &[], &[])),
        ];
        assert!(run(&files, &["kernel32.dll"]).is_empty());
    }

    #[test]
    fn sdl2_compat_without_sdl3_is_refused_and_with_it_passes() {
        // rp-v0.35.1's package: an SDL2.dll naming SDL3.dll, no SDL3.dll.
        let compat = pe(&["KERNEL32.dll"], &[], b"SDL3.dll\0");
        let mut files = vec![
            ("qemu.exe", pe(&["SDL2.dll"], &[], &[])),
            ("sdl2.dll", compat),
        ];
        assert_eq!(
            run(&files, &["kernel32.dll"]),
            [("sdl3.dll".to_string(), "sdl2.dll".to_string())]
        );
        // rp-v0.35.3's: the same with SDL3.dll beside it.
        files.push(("sdl3.dll", pe(&["KERNEL32.dll"], &[], &[])));
        assert!(run(&files, &["kernel32.dll"]).is_empty());
    }

    #[test]
    fn a_missing_dll_deep_in_the_chain_is_named_with_what_needs_it() {
        let files = [
            ("qemu.exe", pe(&["libglib-2.0-0.dll"], &[], &[])),
            ("libglib-2.0-0.dll", pe(&["libintl-8.dll"], &[], &[])),
        ];
        assert_eq!(
            run(&files, &[]),
            [("libintl-8.dll".to_string(), "libglib-2.0-0.dll".to_string())]
        );
        // A delayed import is needed as much as a load-time one.
        let files = [("qemu.exe", pe(&[], &["libslirp-0.dll"], &[]))];
        assert_eq!(
            run(&files, &[]),
            [("libslirp-0.dll".to_string(), "qemu.exe".to_string())]
        );
    }

    #[test]
    fn a_file_that_is_not_a_program_is_an_error_not_a_pass() {
        let bundled: BTreeSet<String> = ["qemu.exe".to_string()].into();
        let read = |_: &str| Some(b"MZ but nothing".to_vec());
        assert!(missing("qemu.exe", &bundled, &|_| true, &read).is_err());
        // Truncated tables: no panic, an error.
        let mut f = pe(&["SDL2.dll"], &[], &[]);
        f.truncate(0x210);
        assert!(imported_dlls(&f).is_none());
    }

    /// The real packages on this PC, when downloaded: today's pin passes;
    /// rp-v0.35.1 as published (no SDL3.dll) would be refused.
    #[test]
    fn the_pinned_package_on_this_pc_passes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let p = super::super::platform();
        let exe = root
            .join("target/emulator")
            .join(super::super::QEMU_RELEASE)
            .join(p.dir)
            .join(p.exe);
        if cfg!(windows) && exe.exists() {
            check_now(&exe).unwrap();
        }
    }
}
