//! R663's guard (the community's feedback the owner passed on, 2026-12-09:
//! no taglines under titles): every title in the apps and the shell
//! (`kit::large_title`, `kit::large_title_at`) gets either a live summary
//! (a variable: a count, a state, an error) or a fixed line passed through
//! `kit::tagline`, which the plain look (the default) drops. A fixed byte
//! string passed straight would draw a tagline in every look, so the
//! check fails on one. The mock-ups (`xtask/src/*_mockups.rs`) draw the
//! "before" for the owner's sheets and are not scanned.

use std::path::Path;

/// Fixed lines kept on purpose, each with why (Claude's call, the owner's
/// delegation 2026-11-30): not a tagline, a fact the page needs.
pub const KEPT: [(&str, &str); 2] = [
    // About: which system the app belongs to, beside its version
    ("b\"RetroPane OS\"", "the About page names the OS"),
    // Your own picture: where the file must be for the list to find it
    (
        "b\"A JPEG from the card's root or RetroPane folder\"",
        "where to put the file",
    ),
];

/// Each call's place (`file:line`) whose summary is a fixed byte string
/// that skips `kit::tagline`, under `dirs`.
pub fn fixed_taglines(root: &Path, dirs: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for d in dirs {
        walk(&root.join(d), &mut |p| {
            let Ok(src) = std::fs::read_to_string(p) else {
                return;
            };
            for (at, _) in src.match_indices("large_title") {
                let rest = &src[at..];
                // the call, not the definition or a doc's mention
                let Some(open) = rest.find('(') else { continue };
                let name = &rest[..open];
                if !(name == "large_title" || name == "large_title_at") {
                    continue;
                }
                if src[..at].ends_with("fn ") {
                    continue;
                }
                let Some(args) = args_of(&rest[open + 1..]) else {
                    continue;
                };
                // (f, cx, top, title, summary, tint)
                if let Some(sum) = args.get(4) {
                    let sum = sum.trim();
                    if sum.starts_with("b\"")
                        && sum != "b\"\""
                        && !KEPT.iter().any(|(k, _)| *k == sum)
                    {
                        let line = src[..at].matches('\n').count() + 1;
                        out.push(format!("{}:{line} {sum}", p.display()));
                    }
                }
            }
        });
    }
    out
}

/// The top-level arguments of a call whose text starts after its `(`.
fn args_of(s: &str) -> Option<Vec<String>> {
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut args = Vec::new();
    let mut in_str = false;
    let mut prev = ' ';
    for c in s.chars() {
        if in_str {
            cur.push(c);
            if c == '"' && prev != '\\' {
                in_str = false;
            }
            prev = if prev == '\\' && c == '\\' { ' ' } else { c };
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                cur.push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' if depth == 0 => {
                if !cur.trim().is_empty() {
                    args.push(cur);
                }
                return Some(args);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => args.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
        prev = c;
    }
    None
}

fn walk(dir: &Path, each: &mut dyn FnMut(&Path)) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            walk(&p, each);
        } else if p.extension().is_some_and(|x| x == "rs")
            && !p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with("_mockups.rs"))
        {
            each(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_fixed_tagline_skips_the_plain_look() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let found = fixed_taglines(root, &["apps", "shell"]);
        assert!(
            found.is_empty(),
            "fixed taglines under titles (pass them through kit::tagline, R663):\n{}",
            found.join("\n")
        );
    }

    #[test]
    fn the_scan_sees_a_fixed_one_and_passes_a_live_or_wrapped_one() {
        let a = args_of("f, cx, 36, b\"T\", b\"Everything, in one place\", tint) + 1").unwrap();
        assert_eq!(a[4].trim(), "b\"Everything, in one place\"");
        let b = args_of("f, cx, 36, b\"T\", kit::tagline(b\"x, y\"), t)").unwrap();
        assert_eq!(b.len(), 6);
        assert!(b[4].trim().starts_with("kit::tagline"));
    }
}
