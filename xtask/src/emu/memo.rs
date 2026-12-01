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
}
