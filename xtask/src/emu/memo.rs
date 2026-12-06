//! Emulator runs remembered by what they ran (R194: the suite's hour,
//! measured: `rp-gpubench`'s ~300 runs took 2,958 s of the first 4,133).
//!
//! Rule 0. The textbook speed-up is running checks in parallel; it doesn't
//! touch the cost (every run still boots), and the wall-clock checks (C25,
//! C49) fail under that load. A build system's way is better here: a run
//! is a pure function of what it boots (its image's bytes, the loader's,
//! the emulator release) and of the check that judges it (its source), so
//! a run whose key passed before proves nothing new by running again. It is
//! skipped and says so; any change to any part runs it again.
//! `RETROPANE_EMU_NO_MEMO=1` runs everything, and an emulator other than
//! the pinned release (`RETROPANE_QEMU_ANY`) never uses the memo.

use std::collections::HashSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The passes one check remembers, in `target/emulator/passes/<check>.txt`.
pub struct Memo {
    path: PathBuf,
    keys: HashSet<String>,
    enabled: bool,
}

impl Memo {
    /// The memo of `check` (its passes read from disk), off when asked or
    /// when the emulator isn't the pinned release.
    pub fn open(root: &Path, check: &str) -> Self {
        let path = root
            .join("target")
            .join("emulator")
            .join("passes")
            .join(format!("{check}.txt"));
        let enabled = std::env::var_os("RETROPANE_EMU_NO_MEMO").is_none()
            && std::env::var_os("RETROPANE_QEMU_ANY").is_none();
        let keys = if enabled {
            std::fs::read_to_string(&path)
                .map(|t| t.lines().map(str::to_string).collect())
                .unwrap_or_default()
        } else {
            HashSet::new()
        };
        Self {
            path,
            keys,
            enabled,
        }
    }

    /// A run's key: every part, length-prefixed (so no two different
    /// lists of parts hash alike), with the pinned emulator release and how
    /// the emulator was chosen.
    pub fn key(parts: &[&[u8]]) -> String {
        let mut h = rp_crypto::Sha256::new();
        let qemu = std::env::var("RETROPANE_QEMU").unwrap_or_default();
        for p in [super::QEMU_RELEASE.as_bytes(), qemu.as_bytes()]
            .into_iter()
            .chain(parts.iter().copied())
        {
            h.update(&(p.len() as u64).to_le_bytes());
            h.update(p);
        }
        String::from_utf8_lossy(&rp_crypto::hex(&h.finish())).into_owned()
    }

    /// Whether `key` passed before (never, with the memo off).
    pub fn passed(&self, key: &str) -> bool {
        self.enabled && self.keys.contains(key)
    }

    /// `key` passed: remembered (appended, so a later failure keeps it).
    pub fn record(&mut self, key: &str) {
        if !self.enabled || !self.keys.insert(key.to_string()) {
            return;
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(f, "{key}");
        }
    }
}

/// One remembered run of a whole check (R194, C102): `run` keys it by
/// `name`, the bytes of every file it boots or reads (`files`, read now,
/// after the check built them) and `parts` (in-memory inputs, sources).
/// `None` when that exact run passed before (said, so a skip is never
/// silent); else a [`Run`] whose [`Run::passed`] the check calls at its end.
pub fn run(
    root: &Path,
    name: &str,
    files: &[&Path],
    parts: &[&[u8]],
) -> Result<Option<Run>, String> {
    let mut bytes = Vec::with_capacity(files.len());
    for f in files {
        bytes.push(std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?);
    }
    let all: Vec<&[u8]> = std::iter::once(name.as_bytes())
        .chain(bytes.iter().map(Vec::as_slice))
        .chain(parts.iter().copied())
        .collect();
    let key = Memo::key(&all);
    let memo = Memo::open(root, name);
    if memo.passed(&key) {
        eprintln!(
            "    {name}: passed before with these exact bytes (R194's memo; RETROPANE_EMU_NO_MEMO=1 runs it)"
        );
        return Ok(None);
    }
    Ok(Some(Run { memo, key }))
}

/// The host side of a check that judges against pictures drawn on the PC
/// (Today's and the apps' references): xtask's own executable, so any
/// change to the drawing code it links runs the check again.
pub fn host_exe() -> Result<Vec<u8>, String> {
    let exe = std::env::current_exe().map_err(|e| format!("xtask's own path: {e}"))?;
    std::fs::read(&exe).map_err(|e| format!("{}: {e}", exe.display()))
}

/// A check's run not yet remembered: [`Run::passed`] records it.
pub struct Run {
    memo: Memo,
    key: String,
}

impl Run {
    /// The check passed: its key is remembered.
    pub fn passed(mut self) {
        self.memo.record(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::Memo;

    /// A key changes with any part, and with how the parts split.
    #[test]
    fn a_key_follows_every_part_and_their_bounds() {
        let a = Memo::key(&[b"run A", b"image"]);
        assert_eq!(a, Memo::key(&[b"run A", b"image"]));
        assert_ne!(a, Memo::key(&[b"run A", b"imagf"]));
        assert_ne!(a, Memo::key(&[b"run B", b"image"]));
        assert_ne!(Memo::key(&[b"ab", b"c"]), Memo::key(&[b"a", b"bc"]));
    }

    /// A remembered pass is found again from the file; the memo off finds
    /// nothing.
    #[test]
    fn a_pass_is_kept_on_disk_and_found_again() {
        let root = std::env::temp_dir().join(format!("rp-memo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let k = Memo::key(&[b"x"]);
        let mut m = Memo::open(&root, "check");
        if !m.enabled {
            return; // RETROPANE_EMU_NO_MEMO set for this test run
        }
        assert!(!m.passed(&k));
        m.record(&k);
        assert!(Memo::open(&root, "check").passed(&k));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A whole check's run: unknown, then remembered once passed, and run
    /// again when a file it reads changes.
    #[test]
    fn a_check_run_is_skipped_only_with_the_same_files() {
        let root = std::env::temp_dir().join(format!("rp-memo-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        if !Memo::open(&root, "c").enabled {
            return;
        }
        let f = root.join("image.bin");
        std::fs::write(&f, b"one").unwrap();
        let first = super::run(&root, "c", &[&f], &[b"src"]).unwrap();
        first.expect("never ran").passed();
        assert!(super::run(&root, "c", &[&f], &[b"src"]).unwrap().is_none());
        assert!(super::run(&root, "c", &[&f], &[b"src2"]).unwrap().is_some());
        std::fs::write(&f, b"two").unwrap();
        assert!(super::run(&root, "c", &[&f], &[b"src"]).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}
