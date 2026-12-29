//! What earlier runs left in the PC's temp folder (R897): each game played
//! copied the 2700G's model, one a drawing thread, into a folder named by
//! its process, and took it away only if it reached its end with every copy
//! let go (244 were left on the PC, 2026-12-25); a make stopped halfway
//! left its `.mp4`.
//!
//! Iterate: the usual temp folder is made for each run and cleaned as the
//! run ends, which a loaded DLL refuses and a stopped program never
//! reaches. Ours names the folder by what is in it, so every run shares the
//! one set, copied once; and what no run can still want goes at the next.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The models' folders' names begin so.
const MODELS: &str = "legacysync-models-";

/// How long a leftover is let be: no make runs a day.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);

/// `n` copies of `dll` (each loaded as a chip of its own), in a folder in
/// `temp` named by its bytes: those already there are used as they are.
///
/// # Errors
/// The file can't be read, or a copy written.
pub fn models(temp: &Path, dll: &Path, n: usize) -> Result<Vec<PathBuf>, String> {
    let said = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let bytes = std::fs::read(dll).map_err(|e| said(dll, e))?;
    let hex = rp_crypto::hex(&rp_crypto::Sha256::digest(&bytes));
    let dir = temp.join(format!("{MODELS}{}", String::from_utf8_lossy(&hex[..16])));
    std::fs::create_dir_all(&dir).map_err(|e| said(&dir, e))?;
    let whole = |p: &Path| std::fs::read(p).is_ok_and(|b| b == bytes);
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let to = dir.join(format!("rp-2700g-{k}.dll"));
        if !whole(&to) {
            // written beside it and moved in, so another run never loads
            // half of one; it may have put the same one there first
            let part = dir.join(format!("{k}-{}.part", std::process::id()));
            std::fs::write(&part, &bytes).map_err(|e| said(&part, e))?;
            let moved = std::fs::rename(&part, &to);
            if moved.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            if !whole(&to) {
                return Err(moved.map_or_else(|e| said(&to, e), |()| "a copy changed".into()));
            }
        }
        out.push(to);
    }
    sweep(temp, &dir, SystemTime::now());
    Ok(out)
}

/// Whether `name` is LegacySync's own to take away: a models' folder, or a
/// video being made (`legacysync-<process>-<n>.mp4`, and FFmpeg's three).
fn ours(name: &str, folder: bool) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if folder {
        return name
            .strip_prefix(MODELS)
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    // (FFmpeg's have `ff` before the number: `super::capture::video`)
    name.strip_prefix("legacysync-")
        .and_then(|s| {
            ["-whole.mp4", ".mp4", ".pcm"]
                .iter()
                .find_map(|e| s.strip_suffix(e))
        })
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(a, b)| number(a) && number(b.strip_prefix("ff").unwrap_or(b)))
}

/// Takes away what earlier runs left in `temp`, all but `keep` and what is
/// less than a day old. A folder goes only if it holds nothing but the
/// models' copies, and one still loaded stays (Windows refuses).
fn sweep(temp: &Path, keep: &Path, now: SystemTime) {
    for e in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name());
        // (`DirEntry`'s own: a link is never followed)
        let Ok(meta) = e.metadata() else { continue };
        let aged = meta
            .modified()
            .is_ok_and(|m| now.duration_since(m).is_ok_and(|d| d > OLD));
        if path == keep
            || !aged
            || !(meta.is_dir() || meta.is_file())
            || !name.to_str().is_some_and(|n| ours(n, meta.is_dir()))
        {
            continue;
        }
        if meta.is_file() {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        for f in std::fs::read_dir(&path).into_iter().flatten().flatten() {
            if f.file_name().to_str().is_some_and(|n| {
                n.ends_with(".part") || (n.starts_with("rp-2700g-") && n.ends_with(".dll"))
            }) {
                let _ = std::fs::remove_file(f.path());
            }
        }
        // only an empty one goes
        let _ = std::fs::remove_dir(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_run_shares_one_set_of_models_and_old_ones_go() {
        let temp = std::env::temp_dir().join(format!("rp-leftovers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        let put = |p: &str| {
            let p = temp.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        };
        put("legacysync-models-1234/rp-2700g-0.dll");
        put("legacysync-models-5678/rp-2700g-0.dll");
        put("legacysync-models-5678/someone's.txt");
        put("legacysync-models-notes/a.txt");
        put("legacysync-77-0.mp4");
        put("legacysync-77-ff1.mp4");
        put("legacysync-77-ff1.pcm");
        put("legacysync-77-ff1-whole.mp4");
        put("legacysync-holiday.mp4");
        let dll = temp.join("model.dll");
        std::fs::write(&dll, b"one").unwrap();
        let a = models(&temp, &dll, 3).unwrap();
        assert!(a.len() == 3 && a.iter().all(|p| std::fs::read(p).unwrap() == b"one"));
        let made = std::fs::metadata(&a[2]).unwrap().modified().unwrap();
        // the next run: the same files, not written again; a damaged one is
        std::fs::write(&a[0], b"half").unwrap();
        assert_eq!(models(&temp, &dll, 3).unwrap(), a);
        assert_eq!(std::fs::read(&a[0]).unwrap(), b"one");
        assert_eq!(std::fs::metadata(&a[2]).unwrap().modified().unwrap(), made);
        // another model: a folder of its own, the first left (it is new)
        std::fs::write(&dll, b"two").unwrap();
        let b = models(&temp, &dll, 1).unwrap();
        assert!(b[0] != a[0] && a[0].exists() && temp.join("legacysync-models-1234").exists());
        // two days on: only what is ours and no longer wanted goes
        let keep = b[0].parent().unwrap();
        sweep(&temp, keep, SystemTime::now() + 2 * OLD);
        let mut left: Vec<String> = std::fs::read_dir(&temp)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let kept = keep.file_name().unwrap().to_str().unwrap();
        let mut want = vec![
            kept,
            "legacysync-holiday.mp4",
            "legacysync-models-5678",
            "legacysync-models-notes",
            "model.dll",
        ];
        want.sort_unstable();
        assert_eq!(left, want);
        assert!(temp.join("legacysync-models-5678/someone's.txt").exists());
        let _ = std::fs::remove_dir_all(&temp);
    }
}
