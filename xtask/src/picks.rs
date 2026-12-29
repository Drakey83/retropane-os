//! The design picks (`docs/design/picks.md`): each with the commit that
//! holds it, so a kit can't be staged with one missing unsaid (kit 21 went
//! to the X51v without several, 2026-12-26). `cargo xtask picks` prints
//! where each stands; `os-build --stage` refuses before the build.
//!
//! Iterate: a release checklist is ticked by hand and says what someone
//! remembered; here git answers for each line whether this code contains
//! the pick, and what waits has to say why, ready for the test card.

use std::path::Path;

/// The list, from the workspace root.
const LIST: &str = "docs/design/picks.md";

/// One pick's line.
#[derive(Debug, PartialEq, Eq)]
struct Pick {
    name: String,
    row: String,
    at: At,
}

/// Where a pick is.
#[derive(Debug, PartialEq, Eq)]
enum At {
    /// In every kit from here on: the commits that hold it, and the tests
    /// that fail without it (none: the eyes only).
    In(Vec<String>, Vec<String>),
    /// Not in this kit, and why.
    Waits(String),
}

/// The list's lines, every one checked: a line that doesn't read would be a
/// pick nobody holds a kit to.
fn parse(text: &str) -> Result<Vec<Pick>, String> {
    let mut out: Vec<Pick> = Vec::new();
    for (n, l) in text.lines().enumerate() {
        let l = l.trim();
        if !l.starts_with('|') || l.starts_with("| Pick |") || l.starts_with("|---") {
            continue;
        }
        let at = |e: &str| format!("{LIST}:{}: {e}", n + 1);
        let cells: Vec<&str> = l.trim_matches('|').split('|').map(str::trim).collect();
        let &[name, row, place, tests] = &cells[..] else {
            return Err(at("want four cells: Pick, Row, Where, Test"));
        };
        if name.is_empty() || row.is_empty() {
            return Err(at("Pick and Row can't be empty"));
        }
        if out.iter().any(|p| p.name == name) {
            return Err(at(&format!("{name} is here twice")));
        }
        let place = if let Some(why) = place.strip_prefix("waits: ") {
            At::Waits(why.to_string())
        } else {
            let all: Vec<String> = place
                .strip_prefix("in ")
                .unwrap_or("")
                .split(", ")
                .map(String::from)
                .collect();
            let hash = |h: &String| {
                (7..=40).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit())
            };
            if !all.iter().all(hash) {
                return Err(at(&format!(
                    "`{place}`: `in <commit>[, <commit>]` or `waits: <why>`"
                )));
            }
            let names: Vec<String> = tests.split(", ").map(String::from).collect();
            let word = |t: &String| {
                t.contains('_') && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            };
            if tests == "none" {
                At::In(all, Vec::new())
            } else if names.iter().all(word) {
                At::In(all, names)
            } else {
                return Err(at(&format!("`{tests}`: the tests' names, or `none`")));
            }
        };
        out.push(Pick {
            name: name.to_string(),
            row: row.to_string(),
            at: place,
        });
    }
    if out.is_empty() {
        return Err(format!("{LIST}: no picks found"));
    }
    Ok(out)
}

/// The picks a kit should have and this code doesn't, each with the commits
/// missing, or the tests gone; `has` says whether a commit is in it, `tested`
/// whether it has a test.
fn missing(
    picks: &[Pick],
    has: &dyn Fn(&str) -> bool,
    tested: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let lack = |all: &[String], ok: &dyn Fn(&str) -> bool| -> String {
        let gone: Vec<&str> = all.iter().map(String::as_str).filter(|h| !ok(h)).collect();
        gone.join(", ")
    };
    picks
        .iter()
        .filter_map(|p| {
            let At::In(all, tests) = &p.at else {
                return None;
            };
            let (commits, tests) = (lack(all, has), lack(tests, tested));
            let what = match (commits.is_empty(), tests.is_empty()) {
                (false, _) => format!("not joined, {commits}"),
                (true, false) => format!("joined, but its test is gone: {tests}"),
                (true, true) => return None,
            };
            Some(format!("{} ({}): {what}", p.name, p.row))
        })
        .collect()
}

/// The names in `log` (the list's own history, as `git log -p` prints it)
/// that `picks` no longer has: a line left out would silence the refusal.
fn dropped(log: &str, picks: &[Pick]) -> Vec<String> {
    let mut gone: Vec<String> = log
        .lines()
        .filter_map(|l| l.strip_prefix("-| ")?.split(" | ").next())
        .filter(|n| *n != "Pick" && picks.iter().all(|p| p.name != *n))
        .map(String::from)
        .collect();
    gone.sort();
    gone.dedup();
    gone
}

/// Prints the picks that wait (the test card's first part), and refuses when
/// one that should be in this checkout isn't, lost its test, or left the list.
///
/// # Errors
/// The list doesn't read, or picks are missing (each named).
pub fn check(root: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(root.join(LIST)).map_err(|e| format!("{LIST}: {e}"))?;
    let picks = parse(&text)?;
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
    };
    let said = |args: &[&str]| git(args).is_ok_and(|o| o.status.success());
    // (a commit this clone never saw is not in it either)
    let has = |h: &str| said(&["merge-base", "--is-ancestor", h, "HEAD"]);
    let tested = |t: &str| said(&["grep", "-qE", &format!("fn {t}\\("), "--", "*.rs"]);
    let mut gone = missing(&picks, &has, &tested);
    let log = git(&["log", "-p", "--format=", "--", LIST]).map_err(|e| format!("git log: {e}"))?;
    if !log.status.success() {
        return Err(format!("{LIST}: its history doesn't read"));
    }
    for name in dropped(&String::from_utf8_lossy(&log.stdout), &picks) {
        gone.push(format!("{name}: its line left the list"));
    }
    let (mut waits, mut eyes) = (0, Vec::new());
    for p in &picks {
        match &p.at {
            At::Waits(why) => {
                waits += 1;
                eprintln!("    not in this kit: {} ({}): {why}", p.name, p.row);
            }
            At::In(_, tests) if tests.is_empty() => eyes.push(p.name.as_str()),
            At::In(..) => {}
        }
    }
    eprintln!("    no test holds: {}", eyes.join("; "));
    if gone.is_empty() {
        eprintln!(
            "    his design picks: {} in this code, {waits} wait",
            picks.len() - waits
        );
        return Ok(());
    }
    Err(format!(
        "{} of his design picks aren't right in this code:\n    {}\n    join them, or write in {LIST} why one waits (`waits: <why>`; it goes on his test card)",
        gone.len(),
        gone.join("\n    ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_this_code_lacks_is_named_and_one_that_waits_is_not() {
        let text = "# x\n| Pick | Row | Where | Test |\n|---|---|---|---|\n\
            | Clear glass B | R901 | in 89cd2f220 | just_enough |\n\
            | Both parts | R1 | in 1111111, 2222222 | none |\n\
            | The Map | R843 | waits: not built | - |\n";
        let picks = parse(text).unwrap();
        assert_eq!(picks.len(), 3);
        assert!(missing(&picks, &|_| true, &|_| true).is_empty());
        assert_eq!(
            missing(&picks, &|h| h == "1111111", &|_| true),
            [
                "Clear glass B (R901): not joined, 89cd2f220",
                "Both parts (R1): not joined, 2222222"
            ]
        );
        // joined, and lost again by a later change
        assert_eq!(
            missing(&picks, &|_| true, &|_| false),
            ["Clear glass B (R901): joined, but its test is gone: just_enough"]
        );
        // a line changed is no line left out
        let log = "-| Pick | Row | Where |\n-| The Map | R843 | waits: soon | - |\n\
            +| The Map | R843 | waits: not built | - |\n-| Lock B | lock | in 1f97d9aec | none |\n";
        assert_eq!(dropped(log, &picks), ["Lock B"]);
    }

    #[test]
    fn a_line_that_does_not_read_is_refused() {
        for bad in [
            "| A | R1 | in 89cd2f220 |",
            "| A | R1 | | none |",
            "| A | R1 | in | none |",
            "| A | R1 | in soon | none |",
            "| A | R1 | in 89cd2f220, | none |",
            "| A | R1 | 89cd2f220 | none |",
            "| A | R1 | in 89cd2f220 | |",
            "| A | R1 | in 89cd2f220 | by eye |",
            "| A | R1 | waits: | - |",
            "|  | R1 | in 89cd2f220 | none |",
            "| A | R1 | in 89cd2f220 | none |\n| A | R2 | in 89cd2f220 | none |",
            "no table",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    /// The list itself reads, whatever this checkout holds of it.
    #[test]
    fn his_list_reads() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let picks = parse(&std::fs::read_to_string(root.join(LIST)).unwrap()).unwrap();
        assert!(picks.len() > 30, "{}", picks.len());
    }
}
