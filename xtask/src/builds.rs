//! Every OS build kept, so any two can be compared function by function
//! (2026-12-18, after an image ran 2 KB over the Game Mode limit and the
//! last kit's binary had been overwritten by the next build).
//!
//! Iterate: the usual way is `cargo bloat` or `size` on the one build in
//! `target/`, which says what is big but never what grew, and a rebuild of
//! the old commit (15 minutes) to find out. Ours: each `rp-today` built is
//! copied, symbols and all, to `local/builds/` under its commit (and a hash
//! of the uncommitted diff), the newest 40 kept, and `cargo xtask
//! size-diff [<old> [<new>]]` lists what grew and shrank between any two in
//! a second.

use std::path::{Path, PathBuf};
use std::process::Command;

/// How many builds are kept.
const KEEP: usize = 40;

fn dir(root: &Path) -> PathBuf {
    root.join("local").join("builds")
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let o = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    o.status.success().then_some(o.stdout)
}

/// The build's name: the commit, then `-d` and a hash of the uncommitted
/// diff when the tree isn't clean.
fn name(root: &Path) -> String {
    let sha = git(root, &["rev-parse", "--short=9", "HEAD"])
        .map(|s| String::from_utf8_lossy(&s).trim().to_owned())
        .unwrap_or_else(|| "nogit".into());
    let diff = git(root, &["diff", "HEAD"]).unwrap_or_default();
    if diff.is_empty() {
        return sha;
    }
    // FNV-1a: only told apart, never trusted
    let mut h: u32 = 0x811c_9dc5;
    for b in diff {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    format!("{sha}-d{h:08x}")
}

/// Keeps `elf` (the OS image just measured): the OS's own build only,
/// never a test variant's (an `RP_TODAY_*` setting). A failure to keep it
/// is said and never fails the build.
pub fn keep(root: &Path, elf: &Path) {
    if std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("RP_TODAY_")) {
        return;
    }
    crate::rplog::keep_words(root, elf);
    let d = dir(root);
    let to = d.join(format!("rp-today-{}.elf", name(root)));
    let kept = std::fs::create_dir_all(&d).and_then(|()| std::fs::copy(elf, &to));
    match kept {
        Ok(_) => eprintln!("    kept as {} (cargo xtask size-diff)", to.display()),
        Err(e) => eprintln!("    not kept for size-diff: {e}"),
    }
    let mut all = list(root);
    while all.len() > KEEP {
        let _ = std::fs::remove_file(all.remove(0));
    }
}

/// The card's file system is in the image once. Lent a loan of the card
/// (`&mut &mut Card`), generic code is made all over again for that type:
/// 17,296 B in kit 22's merge, which nothing but a look at the symbols
/// showed.
///
/// # Errors
/// It is there twice, or the symbols can't be read.
pub fn one_file_system(elf: &Path) -> Result<(), String> {
    second_file_system(&symbols(&nm()?, elf)?)
}

fn second_file_system(symbols: &std::collections::BTreeMap<String, i64>) -> Result<(), String> {
    let twice = symbols
        .iter()
        .filter(|(k, _)| k.contains("rp_fat::") && k.contains("&mut &mut "));
    let (n, bytes) = twice.fold((0, 0), |(n, b), (_, s)| (n + 1, b + s));
    if n == 0 {
        return Ok(());
    }
    Err(format!(
        "the card's file system is in the image twice ({n} functions, {bytes} B): \
         something mounts a `&mut &mut` card; lend the card itself (`card: &mut D`)"
    ))
}

/// The kept builds, oldest first.
fn list(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".elf"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort();
    v.into_iter().map(|(_, p)| p).collect()
}

/// A kept build by its name (a commit), else the newest whose name
/// starts so, or a path.
fn find(root: &Path, what: &str) -> Result<PathBuf, String> {
    let p = Path::new(what);
    if p.is_file() {
        return Ok(p.to_path_buf());
    }
    let exact = dir(root).join(format!("rp-today-{what}.elf"));
    if exact.is_file() {
        return Ok(exact);
    }
    list(root)
        .into_iter()
        .rev()
        .find(|b| {
            b.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&format!("rp-today-{what}")))
        })
        .ok_or_else(|| format!("no kept build named {what} in {}", dir(root).display()))
}

/// The toolchain's `llvm-nm`.
pub(crate) fn nm() -> Result<PathBuf, String> {
    let o = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .map_err(|e| format!("rustc: {e}"))?;
    let sysroot = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
    let rustlib = sysroot.join("lib").join("rustlib");
    for e in std::fs::read_dir(&rustlib).map_err(|e| format!("{}: {e}", rustlib.display()))? {
        let bin = e.map_err(|e| e.to_string())?.path().join("bin");
        for n in ["llvm-nm.exe", "llvm-nm"] {
            if bin.join(n).is_file() {
                return Ok(bin.join(n));
            }
        }
    }
    Err("llvm-nm not found: rustup component add llvm-tools".into())
}

/// Each function's and datum's size in `elf`, by its demangled name (a
/// name met twice adds up).
fn symbols(nm: &Path, elf: &Path) -> Result<std::collections::BTreeMap<String, i64>, String> {
    let o = Command::new(nm)
        .args(["-S", "-C", "--size-sort"])
        .arg(elf)
        .output()
        .map_err(|e| format!("llvm-nm: {e}"))?;
    let mut m = std::collections::BTreeMap::new();
    for l in String::from_utf8_lossy(&o.stdout).lines() {
        let mut it = l.splitn(4, ' ');
        let (_, Some(size), _, Some(name)) = (it.next(), it.next(), it.next(), it.next()) else {
            continue;
        };
        if let Ok(s) = i64::from_str_radix(size, 16) {
            *m.entry(name.to_owned()).or_insert(0) += s;
        }
    }
    Ok(m)
}

/// `cargo xtask size-diff [<old> [<new>]]`: what grew and shrank between
/// two kept builds (default: the two newest), by function, largest change
/// first, with the loaded bytes of each.
pub fn diff(root: &Path, old: Option<&str>, new: Option<&str>) -> Result<(), String> {
    let all = list(root);
    let pick = |w: Option<&str>, back: usize| match w {
        Some(w) => find(root, w),
        None => all
            .len()
            .checked_sub(back)
            .map(|i| all[i].clone())
            .ok_or_else(|| "fewer than two builds kept yet".to_owned()),
    };
    let (a, b) = (pick(old, 2)?, pick(new, 1)?);
    let nm = nm()?;
    let (sa, sb) = (symbols(&nm, &a)?, symbols(&nm, &b)?);
    let mut ch: Vec<(i64, &str)> = sa
        .keys()
        .chain(sb.keys())
        .filter_map(|k| {
            let d = sb.get(k).copied().unwrap_or(0) - sa.get(k).copied().unwrap_or(0);
            (d != 0).then_some((d, k.as_str()))
        })
        .collect();
    ch.sort_by_key(|&(d, k)| (-d.abs(), k));
    ch.dedup();
    let load = |p: &Path| {
        std::fs::read(p)
            .ok()
            .and_then(|e| crate::size::measure(&e).ok())
            .map_or(0, |s| s.load as i64)
    };
    let (la, lb) = (load(&a), load(&b));
    println!("old {}: {la} B loaded", a.display());
    println!("new {}: {lb} B loaded ({:+} B)", b.display(), lb - la);
    let (up, down): (i64, i64) =
        ch.iter().fold(
            (0, 0),
            |(u, d), &(x, _)| {
                if x > 0 { (u + x, d) } else { (u, d + x) }
            },
        );
    println!("symbols: {up:+} B grown, {down:+} B shrunk; the largest changes:");
    for (d, k) in ch.iter().take(40) {
        println!("  {d:+7}  {k}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::second_file_system;

    #[test]
    fn a_second_file_system_is_refused() {
        let of = |k: &str| [(k.to_owned(), 720i64)].into_iter().collect();
        let once = "<rp_fat::Volume<&mut rp_today::image::Card>>::mount";
        let twice = "<rp_fat::Volume<&mut &mut rp_today::image::Card>>::mount";
        assert_eq!(second_file_system(&of(once)), Ok(()));
        assert!(
            second_file_system(&of(twice))
                .unwrap_err()
                .contains("720 B")
        );
        let other = "core::iter::fold::<&mut &mut rp_shell::Target>";
        assert_eq!(second_file_system(&of(other)), Ok(()));
    }
}
