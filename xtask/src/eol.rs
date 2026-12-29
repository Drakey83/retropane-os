//! Line endings in the working tree: every tracked text file as git keeps
//! it (LF, `.gitattributes` `* text=auto eol=lf`). A tool on Windows that
//! writes CRLF (Python's text mode without `newline='\n'`, PowerShell's
//! `Set-Content`) leaves `git status` clean, since git normalises on commit,
//! but the line-matching checks see `\r\n`: on 2026-10-24 ten such files
//! failed `cargo test --workspace` as a "stale mutant" (the mutant's text
//! was there, with LF). `cargo xtask eol`, CI's first step, names them.
//!
//! The same step names every ignored file inside a source folder: git
//! leaves it out of the commit without a word, and the build passes here
//! alone. `.gitignore` skips each `*.bin`, so on 2026-12-25 the Videos
//! app's own pictures were missing from a commit that CI had passed.

use std::path::Path;
use std::process::Command;

/// The tracked files whose working copy holds a CRLF line ending (all CRLF
/// or mixed), from `git ls-files --eol -z`: entries `i/<index> w/<working>
/// attr/<attributes>\t<path>`, NUL-separated. Binary files (`w/-text`) and
/// files missing from the working tree (`w/`) aren't text with endings, and
/// one `.gitattributes` calls binary (`attr/-text`) is kept to the byte,
/// whatever its endings: LegacySync's driver package, whose signed catalog
/// holds each file's hash.
fn crlf_files(listing: &str) -> Vec<&str> {
    listing
        .split('\0')
        .filter_map(|entry| {
            let (info, path) = entry.split_once('\t')?;
            let is = |what: &str| info.split_whitespace().any(|field| field == what);
            ((is("w/crlf") || is("w/mixed")) && !is("attr/-text")).then_some(path)
        })
        .collect()
}

/// The error for `files`: each named, and how to put them back.
fn report(files: &[&str]) -> String {
    let mut s = format!(
        "{} tracked file(s) have CRLF line endings in the working tree (git keeps LF; \
         a Windows tool rewrote them):\n",
        files.len()
    );
    for f in files {
        s.push_str("    ");
        s.push_str(f);
        s.push('\n');
    }
    s.push_str(
        "  with `git status` clean, delete them and `git checkout -- <file>` each; \
         a script that writes repo files opens them with newline='\\n'",
    );
    s
}

/// CI's step: fails naming every tracked file with a CRLF working copy.
pub fn check(root: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .args(["ls-files", "--eol", "-z"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git ls-files --eol: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git ls-files --eol: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let listing = String::from_utf8_lossy(&out.stdout);
    let files = crlf_files(&listing);
    if !files.is_empty() {
        return Err(report(&files));
    }
    let out = Command::new("git")
        .args(["ls-files", "-oi", "--exclude-standard", "--directory", "-z"])
        .arg("--")
        .args(SOURCES)
        .current_dir(root)
        .output()
        .map_err(|e| format!("git ls-files -oi: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git ls-files -oi: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let listing = String::from_utf8_lossy(&out.stdout);
    let files = left_out(&listing);
    if files.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} file(s) in source folders are ignored by git, so a commit leaves them out and \
         only this folder builds:\n    {}\n  `git add -f` each that is ours and the build \
         needs; move anything else out (docs/CLEANROOM.md: nothing from a device is committed)",
        files.len(),
        files.join("\n    ")
    ))
}

/// The folders a build reads.
const SOURCES: [&str; 15] = [
    "apps",
    "assets",
    "bench",
    "boot",
    "drivers",
    "gwes",
    "hal",
    "images",
    "kernel",
    "lib",
    "personality",
    "services",
    "shell",
    "targets",
    "xtask",
];

/// Of ignored files (NUL-separated, a folder ignored whole ending in `/`),
/// those that are not a tool's own droppings.
fn left_out(listing: &str) -> Vec<&str> {
    listing
        .split('\0')
        .filter(|f| {
            !(f.is_empty()
                || f.ends_with("__pycache__/")
                || f.ends_with("target/")
                || f.ends_with(".rs.bk")
                || f.ends_with(".profraw"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LF: &str = "i/lf    w/lf    attr/text=auto eol=lf \tdocs/ROADMAP.md";
    const CRLF: &str = "i/lf    w/crlf  attr/text=auto eol=lf \tboot/glesfeat/src/main.rs";
    const MIXED: &str = "i/lf    w/mixed attr/text=auto eol=lf \tassets/Read Me (a).txt";

    #[test]
    fn a_clean_tree_passes() {
        let listing = [LF, "i/-text w/-text attr/binary \tdocs/a.png", ""].join("\0");
        assert!(crlf_files(&listing).is_empty());
        assert!(crlf_files("").is_empty());
    }

    #[test]
    fn crlf_and_mixed_files_are_named_with_their_whole_paths() {
        let listing = [LF, CRLF, MIXED, ""].join("\0");
        assert_eq!(
            crlf_files(&listing),
            ["boot/glesfeat/src/main.rs", "assets/Read Me (a).txt"]
        );
    }

    #[test]
    fn only_the_working_copy_counts() {
        // CRLF kept in the index but LF on disk: git's business, not this
        // check's; a path that merely contains the words isn't matched.
        let listing = [
            "i/crlf  w/lf    attr/text=auto eol=lf \tx.rs",
            "i/lf    w/lf    attr/text=auto eol=lf \tw/crlf notes.md",
            "i/lf    w/      attr/text=auto eol=lf \tdeleted.rs",
        ]
        .join("\0");
        assert!(crlf_files(&listing).is_empty());
    }

    #[test]
    fn a_file_kept_to_the_byte_may_have_any_endings() {
        let listing = [
            "i/crlf  w/crlf  attr/-text            \tpc/legacysync/a.inf",
            CRLF,
            "",
        ]
        .join("\0");
        assert_eq!(crlf_files(&listing), ["boot/glesfeat/src/main.rs"]);
    }

    #[test]
    fn a_file_git_leaves_out_is_named_and_droppings_are_not() {
        let listing = [
            "apps/videos/data/art.bin",
            "xtask/src/__pycache__/",
            "apps/x/target/",
            "lib/a.rs.bk",
            "",
        ]
        .join("\0");
        assert_eq!(left_out(&listing), ["apps/videos/data/art.bin"]);
        assert!(left_out("").is_empty());
    }

    #[test]
    fn the_report_names_every_file_and_the_fix() {
        let r = report(&["a.rs", "b c.md"]);
        assert!(r.starts_with("2 tracked file(s)"));
        assert!(r.contains("\n    a.rs\n    b c.md\n"));
        assert!(r.contains("git checkout -- <file>"));
        assert!(r.contains("newline='\\n'"));
    }
}
