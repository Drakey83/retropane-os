//! The owner's art in a git worktree (R553).
//!
//! `local/` is never committed, so a worktree (`git worktree add`, the
//! side folders sessions work in) has none: `rp-today` was built there
//! with a 523-byte stand-in wallpaper for the real one's 97,794 bytes and
//! with no icon pack, and for four commits its size read ~97 KB small
//! (past its budget unseen) while `emu-today` ran with no SD card.
//!
//! Rule 0. The usual answers are a setup step someone must remember, or a
//! copy of the art in every worktree (the icon packs alone are megabytes
//! each, and a copy goes stale). Ours: every `cargo xtask` in a worktree
//! links the folders the build scripts read (`LOCAL_INPUT_DIRS`) to the
//! main checkout's, where one is missing here and present there: nothing
//! to remember, no bytes copied, always the art the owner has now. It
//! links only those folders (never `local/` whole: the device lock and
//! the logs there are the main checkout's own) and never replaces a
//! folder that exists.

use std::path::{Path, PathBuf};

/// The main checkout's root, from a worktree's `.git` file (its text:
/// `gitdir: <main>/.git/worktrees/<name>`); `None` for anything else.
pub(crate) fn main_checkout(git_file: &str) -> Option<PathBuf> {
    let dir = git_file.lines().next()?.strip_prefix("gitdir:")?.trim();
    let mut up = Path::new(dir).ancestors();
    // <main>/.git/worktrees/<name>: the name, "worktrees", ".git", main.
    let (_name, worktrees, git, main) = (up.next()?, up.next()?, up.next()?, up.next()?);
    (worktrees.file_name()? == "worktrees" && git.file_name()? == ".git")
        .then(|| main.to_path_buf())
}

/// A directory link at `link` to `target`: a junction on Windows (no
/// rights needed, unlike a symbolic link there), a symbolic link elsewhere.
fn link_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // `mklink` reads a forward slash as a switch, and git writes a
        // worktree's `gitdir` with them.
        let native = |p: &Path| p.to_string_lossy().replace('/', "\\");
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(native(link))
            .arg(native(target))
            .output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ))
        }
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link)
    }
}

/// The `local/` folders the PC's tools read while the OS runs, not the
/// build (not fingerprinted): the relay's map drawer opens its font there
/// (xtask/src/usb.rs, `radar_layers.py`). Missing in a worktree, every
/// place the map cache lacked was refused "no map drawn" (R1009).
pub const RUN_DIRS: &[&str] = &["local/fonts"];

/// In a worktree, links each of `dirs` (paths under the root, as
/// `local/icons`) that is missing here and present in the main checkout.
/// The folders linked; a failure is said and is not an error (the build
/// then uses its stand-ins, as before).
pub fn link(root: &Path, dirs: &[&str]) -> Vec<String> {
    let Ok(git_file) = std::fs::read_to_string(root.join(".git")) else {
        // A folder: the main checkout itself.
        return Vec::new();
    };
    let Some(main) = main_checkout(&git_file) else {
        return Vec::new();
    };
    let mut linked = Vec::new();
    for dir in dirs {
        let (here, there) = (root.join(dir), main.join(dir));
        if here.exists() || !there.is_dir() {
            continue;
        }
        let made = here
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| link_dir(&there, &here));
        match made {
            Ok(()) => linked.push((*dir).to_string()),
            Err(e) => eprintln!(
                "xtask: {dir} not linked to the main checkout's ({e}): built from stand-in art"
            ),
        }
    }
    if !linked.is_empty() {
        eprintln!(
            "xtask: this worktree's {} linked to {} (R553: the owner's art, never committed)",
            linked.join(", "),
            main.join("local").display()
        );
    }
    linked
}

/// Unlinks each of `dirs` under `root` that is a link (a junction or a
/// symbolic link): only the link goes, never what it points at.
/// The folders unlinked; an error if one stays a link.
pub fn unlink(root: &Path, dirs: &[&str]) -> Result<Vec<String>, String> {
    let mut gone = Vec::new();
    for dir in dirs {
        let here = root.join(dir);
        let Ok(meta) = std::fs::symlink_metadata(&here) else {
            continue;
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        // A junction or a directory link is a directory entry: removing
        // it as a directory removes the link alone.
        std::fs::remove_dir(&here)
            .or_else(|_| std::fs::remove_file(&here))
            .map_err(|e| format!("{} not unlinked ({e}): nothing removed", here.display()))?;
        gone.push((*dir).to_string());
    }
    Ok(gone)
}

/// `cargo xtask worktree-remove <path>` (R591): a worktree's art links
/// unlinked, then git's forced worktree removal. Windows' forced remove
/// deletes through a junction, so git's plain command emptied the owner's
/// art in the main checkout twice (2026-12-06 and 2026-12-07); the gate
/// refuses the plain command.
pub fn remove_worktree(path: &Path, dirs: &[&str]) -> Result<(), String> {
    let git_file = std::fs::read_to_string(path.join(".git")).map_err(|e| {
        format!(
            "worktree-remove: {} has no .git file ({e}): not a worktree",
            path.display()
        )
    })?;
    if main_checkout(&git_file).is_none() {
        return Err(format!(
            "worktree-remove: {} is not a git worktree",
            path.display()
        ));
    }
    let gone = unlink(path, dirs)?;
    if !gone.is_empty() {
        eprintln!("    worktree-remove: unlinked {}", gone.join(", "));
    }
    let st = std::process::Command::new("git")
        .args(["worktree", "remove", "--force"])
        .arg(path)
        .status()
        .map_err(|e| format!("worktree-remove: git: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!(
            "worktree-remove: git's worktree removal failed ({st})"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `local/` folder the relay reads (xtask/src/usb.rs, which runs
    /// while the OS does) is linked into a worktree: a folder added there
    /// and to neither list fails here, not as a refused map on the X51v
    /// (R1009: `local/fonts`).
    #[test]
    fn every_local_folder_the_relay_reads_is_linked_into_a_worktree() {
        let usb = include_str!("usb.rs");
        let mut read = Vec::new();
        let mut rest = usb;
        while let Some(i) = rest.find("join(\"local\")") {
            rest = &rest[i + "join(\"local\")".len()..];
            let next = rest.trim_start().trim_start_matches('.');
            if let Some(name) = next
                .strip_prefix("join(\"")
                .and_then(|n| n.split('"').next())
                // (a folder: a file such as `weather-settings.bin` is the
                // relay's own state, kept for each checkout)
                && !name.contains('.')
            {
                read.push(format!("local/{name}"));
            }
        }
        assert!(read.iter().any(|d| d == "local/fonts"), "{read:?}");
        let linked: Vec<&str> = crate::local_input::DIRS
            .iter()
            .chain(RUN_DIRS)
            .copied()
            .collect();
        for d in &read {
            assert!(
                linked.contains(&d.as_str()),
                "{d} is read by the relay but not linked"
            );
        }
    }

    #[test]
    fn unlinking_a_worktree_s_art_leaves_the_main_checkout_s_files() {
        let base = std::env::temp_dir().join(format!("rp-unlink-{}", std::process::id()));
        let (main, side) = (base.join("main/local/icons"), base.join("side"));
        std::fs::create_dir_all(&main).unwrap();
        std::fs::write(main.join("pack.bin"), b"art").unwrap();
        std::fs::create_dir_all(side.join("local")).unwrap();
        // A real folder beside the link: never touched.
        std::fs::create_dir_all(side.join("local/maps")).unwrap();
        link_dir(&main, &side.join("local/icons")).unwrap();
        let gone = unlink(&side, &["local/icons", "local/maps", "local/none"]).unwrap();
        assert_eq!(gone, ["local/icons"]);
        assert!(!side.join("local/icons").exists());
        assert!(side.join("local/maps").is_dir());
        // The point: deleting the worktree now cannot reach the art.
        std::fs::remove_dir_all(&side).unwrap();
        assert_eq!(std::fs::read(main.join("pack.bin")).unwrap(), b"art");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_main_checkout_is_read_from_a_worktree_s_git_file_only() {
        assert_eq!(
            main_checkout("gitdir: C:/Users/x/repo/.git/worktrees/side-1\n"),
            Some(PathBuf::from("C:/Users/x/repo"))
        );
        assert_eq!(
            main_checkout("gitdir: /home/x/repo/.git/worktrees/a b"),
            Some(PathBuf::from("/home/x/repo"))
        );
        // A submodule's file, junk, an empty file: not a worktree.
        for not in [
            "gitdir: ../.git/modules/sub",
            "gitdir: /repo/.git",
            "gitdir:",
            "",
            "ref: refs/heads/main",
        ] {
            assert_eq!(main_checkout(not), None, "{not:?}");
        }
    }

    #[test]
    fn a_worktree_gets_the_missing_folders_linked_and_nothing_else_touched() {
        let base = std::env::temp_dir().join(format!("rp-localart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (main, side) = (base.join("main"), base.join("main/.wt/side"));
        for d in ["local/icons", "local/maps", ".git/worktrees/side"] {
            std::fs::create_dir_all(main.join(d)).unwrap();
        }
        std::fs::write(main.join("local/icons/a.rs"), b"art").unwrap();
        std::fs::write(main.join("local/maps/m.bin"), b"main's").unwrap();
        // The worktree has its own maps folder already, and no icons.
        std::fs::create_dir_all(side.join("local/maps")).unwrap();
        std::fs::write(side.join("local/maps/m.bin"), b"side's").unwrap();
        let git = format!("gitdir: {}\n", main.join(".git/worktrees/side").display());
        std::fs::write(side.join(".git"), git).unwrap();
        let dirs = ["local/icons", "local/maps", "local/wallpapers"];
        // Icons linked; maps kept as they are; wallpapers (in neither) left.
        assert_eq!(link(&side, &dirs), ["local/icons"]);
        assert_eq!(
            std::fs::read(side.join("local/icons/a.rs")).unwrap(),
            b"art"
        );
        assert_eq!(
            std::fs::read(side.join("local/maps/m.bin")).unwrap(),
            b"side's"
        );
        assert!(!side.join("local/wallpapers").exists());
        // Again: nothing more to do. In the main checkout: nothing at all.
        assert!(link(&side, &dirs).is_empty());
        assert!(link(&main, &dirs).is_empty());
        // The link taken away takes none of the main checkout's art.
        #[cfg(windows)]
        std::fs::remove_dir(side.join("local/icons")).unwrap();
        #[cfg(not(windows))]
        std::fs::remove_file(side.join("local/icons")).unwrap();
        assert_eq!(
            std::fs::read(main.join("local/icons/a.rs")).unwrap(),
            b"art"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
