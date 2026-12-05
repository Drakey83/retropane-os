//! `cargo xtask os-build`: RetroPane as one build for the card
//! (docs/design/os-build.md, step O1), in `target/os/card/`, laid out as
//! the card holds it:
//!
//! - `RetroPane/os/os.bin`: the OS image (today `rp-today`, the kit's quiet
//!   build: the owner's test level; later the kernel with the shell, O5).
//! - `<stem>A.PAK`, `B`, ... in the root: what the OS reads from the card
//!   (the icon packs, the Weather settings, the five app programs), split
//!   as the image joins them (`crate::usb::parts`).
//! - Half-Life, when `cargo xtask xash-os` has built it (O4c-8): the
//!   runner's user build as `GMHLF*.PAK` (the desktop icon's Game Mode
//!   program) and `rp-xash/` with the modules linked for Game Mode's pool,
//!   the play command line and the game's prepared files.
//! - `RetroPane/os/manifest.txt`: every other file's SHA-256, size and
//!   path, the manifest's own format line first. The loader checks the OS
//!   image against it before starting it from the card (O2), and
//!   `--check <drive>` compares a card's copy with it file by file.
//!
//! Iterate, don't imitate (rule 0). Windows Mobile shipped as one ROM image
//! from Platform Builder, checked once at the factory; Linux handheld
//! builds (Batocera and the like) are one card image written whole, so a
//! changed file means writing the card again. Ours is a folder of files
//! with a manifest of hashes: a new build copies only what changed, the
//! card is still a plain card the owner's own files share, and nothing on
//! it is trusted until its hash matches, on the PC (`--check`) and on the
//! device (the loader, O2), the class of fault behind the 2026-11-25 runs
//! that played a stale engine.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The manifest's first line: its format.
pub const MANIFEST_MAGIC: &str = "RPOS1";
const _: () = assert!(MANIFEST_MAGIC.len() == rp_loadproto::OS_MANIFEST_MAGIC.len());
/// The OS image's and the manifest's paths on the card: the loader's own
/// (one source for both sides).
pub use rp_loadproto::{OS_IMAGE, OS_MANIFEST as MANIFEST};

/// Where the build is laid out.
pub fn dir(root: &Path) -> PathBuf {
    root.join("target").join("os").join("card")
}

/// One manifest line's parts.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub sha256: String,
    pub size: u64,
    pub path: String,
}

/// The manifest for `files` (each a card path and its bytes), sorted by
/// path so two builds of the same files give the same manifest.
pub fn manifest(files: &[(String, Vec<u8>)]) -> String {
    let mut lines: Vec<String> = files
        .iter()
        .map(|(path, bytes)| {
            format!(
                "{} {} {path}",
                String::from_utf8_lossy(&rp_crypto::hex(&rp_crypto::Sha256::digest(bytes))),
                bytes.len()
            )
        })
        .collect();
    lines.sort_by(|a, b| a.split(' ').nth(2).cmp(&b.split(' ').nth(2)));
    let mut out = format!("{MANIFEST_MAGIC}\n");
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
    out
}

/// Reads a manifest: every line checked (a 64-digit lowercase hex hash, a
/// decimal size, a card path of plain parts with no `..`, no backslash and
/// no leading `/`), any bad line an error naming it.
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let mut lines = text.lines();
    if lines.next() != Some(MANIFEST_MAGIC) {
        return Err(format!(
            "not a manifest (its first line isn't {MANIFEST_MAGIC})"
        ));
    }
    lines
        .enumerate()
        .map(|(n, l)| {
            let bad = || format!("manifest line {}: {l:?}", n + 2);
            let mut w = l.splitn(3, ' ');
            let (Some(h), Some(sz), Some(path)) = (w.next(), w.next(), w.next()) else {
                return Err(bad());
            };
            let hex = h.len() == 64
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            let size = sz.parse::<u64>().map_err(|_| bad())?;
            let path_ok = !path.is_empty()
                && !path.starts_with('/')
                && !path.contains('\\')
                && path
                    .split('/')
                    .all(|p| !p.is_empty() && p != "." && p != "..");
            if !hex || !path_ok {
                return Err(bad());
            }
            Ok(Entry {
                sha256: h.to_string(),
                size,
                path: path.to_string(),
            })
        })
        .collect()
}

/// Every file of `dir`, with its path under it (`/`-separated).
fn tree(dir: &Path, under: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in rd {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = e.file_name().to_string_lossy().into_owned();
        let path = if under.is_empty() {
            name
        } else {
            format!("{under}/{name}")
        };
        if e.path().is_dir() {
            tree(&e.path(), &path, out)?;
        } else {
            out.push((path, e.path()));
        }
    }
    Ok(())
}

/// Builds the OS into [`dir`].
pub fn build(root: &Path) -> Result<(), String> {
    crate::appskit::quiet_cross()?;
    let release = crate::arm_release(root);
    if !crate::appskit::built_quiet(&release)? {
        return Err("rp-today isn't the quiet build: not packaged".into());
    }
    if crate::appskit::built_auto_game(&release)? {
        return Err(
            "rp-today holds the unattended game test (RP_TODAY_AUTO_GAME): not packaged".into(),
        );
    }
    let out = dir(root);
    let _ = std::fs::remove_dir_all(&out);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    // The OS image.
    let bin = root.join("target/os/rp-today.bin");
    std::fs::create_dir_all(root.join("target/os")).map_err(|e| e.to_string())?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    files.push((
        OS_IMAGE.to_string(),
        std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?,
    ));
    // What it reads from the card.
    for (pack, stem, _) in crate::usb::card_files(root)? {
        for (name, part) in crate::usb::parts(&stem, &pack) {
            files.push((name, part));
        }
    }
    // Half-Life, when built (`cargo xtask xash-os`, O4c-8): the runner's
    // user build as the desktop icon's game file, and its folder with the
    // modules linked for Game Mode's pool. Never the bare kit's folder: its
    // modules name the bare runner and Game Mode's would refuse them.
    let xash = root.join("target").join(crate::xash::OS_CARD);
    let pe = root
        .join("target")
        .join(crate::xash::OS_MODULES)
        .join(crate::xash::OS_RUNNER_PE);
    let mut hl = Vec::new();
    if xash.join(crate::xashkit::FOLDER).is_dir() && pe.is_file() {
        tree(&xash, "", &mut hl)?;
        let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        let stem = String::from_utf8_lossy(&rp_today::program::GAMES[0].stem).into_owned();
        files.extend(crate::usb::parts(&stem, &bytes));
    }
    for (path, at) in &hl {
        files.push((
            path.clone(),
            std::fs::read(at).map_err(|e| format!("{}: {e}", at.display()))?,
        ));
    }
    for (path, bytes) in &files {
        let at = out.join(path);
        if let Some(d) = at.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    }
    let m = manifest(&files);
    // Read back as the loader will: a manifest that doesn't parse is never written.
    let entries = parse(&m)?;
    let at = out.join(MANIFEST);
    std::fs::write(&at, &m).map_err(|e| format!("{}: {e}", at.display()))?;
    let total: u64 = entries.iter().map(|e| e.size).sum();
    eprintln!(
        "    the OS build: {} files, {total} bytes, in {}{}",
        entries.len(),
        out.display(),
        if hl.is_empty() {
            " (no Half-Life: run `cargo xtask xash-os` first, with RETROPANE_HL_FILES set)"
        } else {
            ""
        }
    );
    Ok(())
}

/// Compares a card (a drive's root, e.g. `I:`) with the build's manifest,
/// file by file: missing, wrong size and wrong hash each named.
pub fn check(root: &Path, card: &Path) -> Result<(), String> {
    let m = std::fs::read_to_string(dir(root).join(MANIFEST))
        .map_err(|e| format!("no OS build ({e}): run `cargo xtask os-build`"))?;
    let mut bad = Vec::new();
    let entries = parse(&m)?;
    for e in &entries {
        let at = card.join(&e.path);
        match std::fs::read(&at) {
            Err(_) => bad.push(format!("missing: {}", e.path)),
            Ok(b) if b.len() as u64 != e.size => bad.push(format!(
                "wrong size: {} ({} bytes, {} built)",
                e.path,
                b.len(),
                e.size
            )),
            Ok(b) if rp_crypto::hex(&rp_crypto::Sha256::digest(&b)) != e.sha256.as_bytes() => {
                bad.push(format!("different bytes: {}", e.path));
            }
            Ok(_) => {}
        }
    }
    let boot = boot_files(&root.join("target/sdkit"), card, &crate::usb::KIT_FILES);
    if !boot.is_empty() {
        bad.extend(boot);
        bad.push(
            "the boot files are read only on the card: `cargo xtask install` writes them through the X51v's loader (USB, the loader up)"
                .into(),
        );
    }
    if bad.is_empty() {
        eprintln!(
            "    the card matches the OS build: {} files, and the boot files ({}) are this build's",
            entries.len(),
            crate::usb::KIT_FILES.len()
        );
        Ok(())
    } else {
        Err(format!(
            "the card differs from the OS build:\n    {}",
            bad.join("\n    ")
        ))
    }
}

/// Copies the build onto a card in the PC's reader (`card`, a drive's
/// root such as `I:`), every file of the manifest and the manifest, then
/// has Windows write the drive's cache out (a card pulled with the copy
/// still cached loses it: two of the owner's climbs ran a stale engine,
/// 2026-11-25) and compares the card with the build ([`check`]). Only the
/// build's own paths are written; nothing else on the card is touched.
/// The X51v's loader checks the OS image against the manifest again
/// before it starts it (O2).
///
/// # Errors
/// No build, a copy that failed, the flush refused, or a file that differs.
pub fn stage(root: &Path, card: &Path) -> Result<(), String> {
    let built = dir(root);
    let m = std::fs::read_to_string(built.join(MANIFEST))
        .map_err(|e| format!("no OS build ({e}): run `cargo xtask os-build`"))?;
    let entries = parse(&m)?;
    let mut bytes = 0u64;
    for path in entries.iter().map(|e| e.path.as_str()).chain([MANIFEST]) {
        let (from, to) = (built.join(path), card.join(path));
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        bytes += std::fs::copy(&from, &to).map_err(|e| format!("{path}: {e}"))?;
    }
    let letter = card
        .to_string_lossy()
        .chars()
        .next()
        .filter(char::is_ascii_alphabetic)
        .ok_or_else(|| format!("{}: not a drive", card.display()))?;
    // The PC's own card reader, never the Axim (no lock: devlock's test
    // names this one call), and no window over the owner's work
    // (2026-10-26).
    let mut ps = std::process::Command::new("powershell");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        ps.creation_flags(crate::usb::CREATE_NO_WINDOW);
    }
    let out = ps
        .args([
            "-NoProfile",
            "-Command",
            &format!("Write-VolumeCache -DriveLetter {letter}"),
        ])
        .output()
        .map_err(|e| format!("Write-VolumeCache: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Write-VolumeCache {letter}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    eprintln!(
        "    staged {} files, {} MiB, onto {}; the drive's cache written out",
        entries.len() + 1,
        bytes >> 20,
        card.display()
    );
    check(root, card)
}

/// The card's boot files (HaRET, its script, the loader and the drive's
/// icons) unlike the SD kit's in `kit`, one line each. The OS starts from
/// the card only through a loader that knows it (O2), and a stage can't
/// write them (read only and system on the card): 2026-12-04's stage said
/// "the card matches" over a loader older than O2, which would have waited
/// for the PC instead of starting the OS.
fn boot_files(kit: &Path, card: &Path, files: &[(&str, &str)]) -> Vec<String> {
    files
        .iter()
        .filter_map(|(local, name)| {
            let Ok(want) = std::fs::read(kit.join(local)) else {
                return Some(format!("no SD kit file {local}: run `cargo xtask sdkit`"));
            };
            match std::fs::read(card.join(name)) {
                Err(_) => Some(format!("missing boot file: {name}")),
                Ok(b) if b != want => Some(format!("boot file not this build's: {name}")),
                Ok(_) => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<(String, Vec<u8>)> {
        vec![
            ("RetroPane/os/os.bin".into(), vec![1, 2, 3]),
            ("APCALA.PAK".into(), b"cal".to_vec()),
            ("APCALB.PAK".into(), Vec::new()),
        ]
    }

    #[test]
    fn a_manifest_reads_back_whole_and_sorted() {
        let m = manifest(&files());
        let e = parse(&m).unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].path, "APCALA.PAK");
        assert_eq!(e[2].path, "RetroPane/os/os.bin");
        assert_eq!(e[2].size, 3);
        assert_eq!(
            e[1].sha256, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "the empty part's SHA-256"
        );
        // The same files in another order: the same manifest.
        let mut f = files();
        f.reverse();
        assert_eq!(manifest(&f), m);
    }

    #[test]
    fn a_bad_manifest_line_is_refused_and_named() {
        let good = manifest(&files());
        assert!(parse("RPOS0\n").is_err(), "another format");
        let h = "a".repeat(64);
        for bad in [
            format!("{h} 3"),
            format!("{} 3 x", "A".repeat(64)),
            format!("{} 3 x", "a".repeat(63)),
            format!("{h} -3 x"),
            format!("{h} 3 ../x"),
            format!("{h} 3 /x"),
            format!("{h} 3 a\\b"),
            format!("{h} 3 a//b"),
            format!("{h} 3 a/./b"),
        ] {
            let e = parse(&format!("{good}{bad}\n")).unwrap_err();
            assert!(e.contains("line 5"), "{bad}: {e}");
        }
        assert_eq!(
            parse(&format!("{good}{h} 3 a/b c\n")).unwrap()[3].path,
            "a/b c"
        );
    }

    #[test]
    fn a_boot_file_unlike_the_kit_s_is_named_and_a_matching_card_passes() {
        let at = std::env::temp_dir().join(format!("rp-osbuild-boot-{}", std::process::id()));
        let (kit, card) = (at.join("kit"), at.join("card"));
        std::fs::create_dir_all(kit.join("loader")).unwrap();
        std::fs::create_dir_all(&card).unwrap();
        let files = [
            ("loader/retropane.bin", "retropane.bin"),
            ("haret.exe", "haret.exe"),
        ];
        std::fs::write(kit.join("loader/retropane.bin"), b"new loader").unwrap();
        std::fs::write(kit.join("haret.exe"), b"haret").unwrap();
        std::fs::write(card.join("haret.exe"), b"haret").unwrap();
        // Missing, then older, then this build's.
        assert_eq!(
            boot_files(&kit, &card, &files),
            ["missing boot file: retropane.bin"]
        );
        std::fs::write(card.join("retropane.bin"), b"old loader").unwrap();
        assert_eq!(
            boot_files(&kit, &card, &files),
            ["boot file not this build's: retropane.bin"]
        );
        std::fs::write(card.join("retropane.bin"), b"new loader").unwrap();
        assert!(boot_files(&kit, &card, &files).is_empty());
        // A kit without the file is said, never passed.
        std::fs::remove_file(kit.join("haret.exe")).unwrap();
        assert_eq!(
            boot_files(&kit, &card, &files),
            ["no SD kit file haret.exe: run `cargo xtask sdkit`"]
        );
        let _ = std::fs::remove_dir_all(&at);
    }
}
