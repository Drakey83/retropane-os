//! The compatibility corpus scanner's model: which modules import which
//! functions from which DLLs, resolved and ranked (ROADMAP Phase 3, "import-
//! table scanner produces a ranked API backlog").
//!
//! Windows CE programs import `coredll` mostly *by ordinal*; ordinals are
//! resolved to names through the export tables of the DLLs found in the same
//! corpus. Only interface facts are kept (DLL names, function names,
//! ordinals, counts): nothing from the code.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

/// One imported function, as the importer names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Symbol {
    /// By name.
    Name(String),
    /// By ordinal (resolved later when the exporter is known).
    Ordinal(u16),
}

/// What one module needs.
#[derive(Clone, Debug, Default)]
pub struct Module {
    /// File name, lower case.
    pub name: String,
    /// A DLL (else a program).
    pub dll: bool,
    /// (DLL lower case, symbol).
    pub imports: Vec<(String, Symbol)>,
    /// Ordinal -> name for the functions this module exports.
    pub exports: BTreeMap<u16, String>,
}

/// One ranked API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Api {
    /// The exporting DLL.
    pub dll: String,
    /// Its name, or `#ordinal` when no export table in the corpus names it.
    pub function: String,
    /// The ordinal, when imported by one.
    pub ordinal: Option<u16>,
    /// How many modules import it.
    pub importers: usize,
    /// How many of those are programs (not DLLs).
    pub programs: usize,
}

/// The ranked backlog.
#[derive(Debug, Default)]
pub struct Backlog {
    /// Modules scanned.
    pub modules: usize,
    /// Of which programs.
    pub programs: usize,
    /// Every API, most needed first.
    pub apis: Vec<Api>,
    /// Per DLL: (importing modules, distinct functions used), most needed
    /// first.
    pub dlls: Vec<(String, usize, usize)>,
    /// Ordinal imports that no export table in the corpus names.
    pub unresolved: usize,
}

/// One function's use across the corpus: its ordinal, the modules that
/// import it, and how many of those are programs.
type Use<'a> = (Option<u16>, BTreeSet<&'a str>, usize);

/// Resolves and ranks the modules' imports.
#[must_use]
pub fn rank(modules: &[Module]) -> Backlog {
    let exports: BTreeMap<&str, &BTreeMap<u16, String>> = modules
        .iter()
        .filter(|m| !m.exports.is_empty())
        .map(|m| (m.name.as_str(), &m.exports))
        .collect();
    let mut uses: BTreeMap<(String, String), Use<'_>> = BTreeMap::new();
    let mut unresolved = 0;
    for m in modules {
        let mut seen = BTreeSet::new();
        for (dll, sym) in &m.imports {
            let (function, ordinal) = match sym {
                Symbol::Name(n) => (n.clone(), None),
                Symbol::Ordinal(o) => match exports.get(dll.as_str()).and_then(|e| e.get(o)) {
                    Some(n) => (n.clone(), Some(*o)),
                    None => {
                        unresolved += 1;
                        (format!("#{o}"), Some(*o))
                    }
                },
            };
            if !seen.insert((dll.clone(), function.clone())) {
                continue; // imported twice by the same module
            }
            let e = uses
                .entry((dll.clone(), function))
                .or_insert((ordinal, BTreeSet::new(), 0));
            if e.1.insert(m.name.as_str()) && !m.dll {
                e.2 += 1;
            }
            if e.0.is_none() {
                e.0 = ordinal;
            }
        }
    }
    let mut apis: Vec<Api> = uses
        .into_iter()
        .map(|((dll, function), (ordinal, who, programs))| Api {
            dll,
            function,
            ordinal,
            importers: who.len(),
            programs,
        })
        .collect();
    apis.sort_by(|a, b| {
        b.importers
            .cmp(&a.importers)
            .then(b.programs.cmp(&a.programs))
            .then(a.dll.cmp(&b.dll))
            .then(a.function.cmp(&b.function))
    });
    let mut per_dll: BTreeMap<&str, (BTreeSet<&str>, usize)> = BTreeMap::new();
    for m in modules {
        for (dll, _) in &m.imports {
            per_dll
                .entry(dll.as_str())
                .or_default()
                .0
                .insert(m.name.as_str());
        }
    }
    for a in &apis {
        if let Some(e) = per_dll.get_mut(a.dll.as_str()) {
            e.1 += 1;
        }
    }
    let mut dlls: Vec<(String, usize, usize)> = per_dll
        .into_iter()
        .map(|(d, (who, n))| (d.to_string(), who.len(), n))
        .collect();
    dlls.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Backlog {
        modules: modules.len(),
        programs: modules.iter().filter(|m| !m.dll).count(),
        apis,
        dlls,
        unresolved,
    }
}

/// The backlog as Markdown: a summary, the DLLs, then the top functions of
/// each of the `top_dlls` most-needed DLLs (at most `per_dll` each).
#[must_use]
pub fn markdown(b: &Backlog, corpus: &str, top_dlls: usize, per_dll: usize) -> String {
    let mut s = String::new();
    s.push_str("# CE API backlog\n\n");
    s.push_str(
        "> Interface facts only (DLL and function names, ordinals, how many modules \
         import each), gathered for interoperability from binaries on the owner's own \
         device, which stay local (docs/CLEANROOM.md). Regenerate: `cargo run -p \
         rp-apiscan -- <dirs> --out docs/research/api-backlog.md`.\n\n",
    );
    s.push_str(&format!(
        "Generated by `tools/apiscan` from {corpus}: {} modules ({} programs, {} DLLs), \
         {} distinct functions imported, {} ordinal imports unresolved (no export table \
         in the corpus names them). Ranked by how many modules import each function: the \
         order the CE personality should provide them.\n\n",
        b.modules,
        b.programs,
        b.modules - b.programs,
        b.apis.len(),
        b.unresolved
    ));
    s.push_str("## DLLs\n\n| DLL | Importing modules | Functions used |\n|---|---|---|\n");
    for (d, who, n) in b.dlls.iter().take(40) {
        s.push_str(&format!("| `{d}` | {who} | {n} |\n"));
    }
    for (d, _, _) in b.dlls.iter().take(top_dlls) {
        s.push_str(&format!(
            "\n## `{d}`\n\n| Function | Ordinal | Importers | Programs |\n|---|---|---|---|\n"
        ));
        for a in b.apis.iter().filter(|a| &a.dll == d).take(per_dll) {
            let ord = a.ordinal.map_or(String::from("—"), |o| o.to_string());
            s.push_str(&format!(
                "| `{}` | {ord} | {} | {} |\n",
                a.function, a.importers, a.programs
            ));
        }
    }
    s
}

/// One title of the games' corpus: its name and every module it ships.
#[derive(Clone, Debug, Default)]
pub struct Title {
    /// Its name, as the report shows it.
    pub name: String,
    /// Its program and its own DLLs.
    pub modules: Vec<Module>,
}

/// One function the titles need from the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    /// The exporting DLL.
    pub dll: String,
    /// Its name, or `#ordinal` when no export table names it.
    pub function: String,
    /// The titles that import it, as indexes into the titles given.
    pub titles: BTreeSet<usize>,
}

/// What the titles need from the system, most shared first: the ranking the
/// CE personality is built by. A title counts once however many of its
/// modules import a function (three of Quake 3's are its own game code), and
/// a DLL the title ships is its own, not the system's.
///
/// `system` names the ordinals (the ROM's DLLs); nothing in it is counted.
#[must_use]
pub fn needs(titles: &[Title], system: &[Module]) -> Vec<Need> {
    let exports: BTreeMap<&str, &BTreeMap<u16, String>> = system
        .iter()
        .filter(|m| !m.exports.is_empty())
        .map(|m| (m.name.as_str(), &m.exports))
        .collect();
    let mut uses: BTreeMap<(&str, String), BTreeSet<usize>> = BTreeMap::new();
    for (i, t) in titles.iter().enumerate() {
        let own: BTreeSet<&str> = t.modules.iter().map(|m| m.name.as_str()).collect();
        for (dll, sym) in t.modules.iter().flat_map(|m| &m.imports) {
            if own.contains(dll.as_str()) {
                continue;
            }
            let function = match sym {
                Symbol::Name(n) => n.clone(),
                Symbol::Ordinal(o) => exports
                    .get(dll.as_str())
                    .and_then(|e| e.get(o))
                    .cloned()
                    .unwrap_or_else(|| format!("#{o}")),
            };
            uses.entry((dll, function)).or_default().insert(i);
        }
    }
    let mut out: Vec<Need> = uses
        .into_iter()
        .map(|((dll, function), titles)| Need {
            dll: dll.to_string(),
            function,
            titles,
        })
        .collect();
    // (stable: the map's order, by DLL then name, is kept among equals)
    out.sort_by_key(|n| std::cmp::Reverse(n.titles.len()));
    out
}

/// The titles' needs as Markdown: what each title needs in all (the fewest
/// first: the cheapest one to make start), the DLLs, then every function by
/// how many titles share it.
#[must_use]
pub fn needs_markdown(titles: &[Title], needs: &[Need]) -> String {
    let mut s = String::from(
        "# CE API backlog, the games' view\n\n\
         > Interface facts only (DLL and function names, how many titles import each), \
         gathered for interoperability from the owner's own copies, which stay local \
         (docs/CLEANROOM.md). Regenerate: `cargo run -p rp-apiscan -- <ROM dirs> \
         --title <name>=<dir> ... --out docs/research/api-backlog-games.md`.\n\n\
         Imports only: what a program looks up while it runs (`GetProcAddress`) isn't \
         seen here. DLLs a title ships itself are left out.\n\n\
         ## Titles\n\n| Title | Functions it needs | Only it needs |\n|---|---|---|\n",
    );
    let mut rows: Vec<(usize, usize, &str)> = titles
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mine = needs.iter().filter(|n| n.titles.contains(&i));
            let (all, alone) = mine.fold((0, 0), |(a, o), n| {
                (a + 1, o + usize::from(n.titles.len() == 1))
            });
            (all, alone, t.name.as_str())
        })
        .collect();
    rows.sort_unstable();
    for (all, alone, name) in rows {
        s.push_str(&format!("| {name} | {all} | {alone} |\n"));
    }
    let mut dlls: BTreeMap<&str, (BTreeSet<usize>, usize)> = BTreeMap::new();
    for n in needs {
        let d = dlls.entry(n.dll.as_str()).or_default();
        d.0.extend(&n.titles);
        d.1 += 1;
    }
    let mut dlls: Vec<_> = dlls.into_iter().collect();
    dlls.sort_by_key(|(_, (t, n))| std::cmp::Reverse((t.len(), *n)));
    s.push_str("\n## DLLs\n\n| DLL | Titles | Functions used |\n|---|---|---|\n");
    for (d, (t, n)) in &dlls {
        s.push_str(&format!("| `{d}` | {} | {n} |\n", t.len()));
    }
    for (d, _) in &dlls {
        s.push_str(&format!(
            "\n## `{d}`\n\n| Titles | Functions |\n|---|---|\n"
        ));
        for count in (1..=titles.len()).rev() {
            let names: Vec<String> = needs
                .iter()
                .filter(|n| n.dll == *d && n.titles.len() == count)
                .map(|n| format!("`{}`", n.function))
                .collect();
            if !names.is_empty() {
                s.push_str(&format!("| {count} | {} |\n", names.join(" ")));
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(name: &str, dll: bool, imports: &[(&str, Symbol)]) -> Module {
        Module {
            name: name.into(),
            dll,
            imports: imports
                .iter()
                .map(|(d, s)| (d.to_string(), s.clone()))
                .collect(),
            exports: BTreeMap::new(),
        }
    }

    #[test]
    fn ordinals_resolve_through_the_corpus_and_rank_by_importers() {
        let mut coredll = module("coredll.dll", true, &[]);
        coredll.exports.insert(1, "CreateFileW".into());
        coredll.exports.insert(2, "ReadFile".into());
        let a = module(
            "a.exe",
            false,
            &[
                ("coredll.dll", Symbol::Ordinal(1)),
                ("coredll.dll", Symbol::Ordinal(2)),
                ("coredll.dll", Symbol::Ordinal(99)),
            ],
        );
        let b = module(
            "b.exe",
            false,
            &[
                ("coredll.dll", Symbol::Ordinal(1)),
                // The same function twice in one module counts once.
                ("coredll.dll", Symbol::Name("CreateFileW".into())),
                ("aygshell.dll", Symbol::Name("SHInitDialog".into())),
            ],
        );
        let c = module(
            "c.dll",
            true,
            &[("coredll.dll", Symbol::Name("ReadFile".into()))],
        );
        let r = rank(&[coredll, a, b, c]);
        assert_eq!((r.modules, r.programs, r.unresolved), (4, 2, 1));
        assert_eq!(r.apis[0].function, "CreateFileW");
        assert_eq!((r.apis[0].importers, r.apis[0].programs), (2, 2));
        assert_eq!(r.apis[0].ordinal, Some(1));
        let read = r.apis.iter().find(|a| a.function == "ReadFile").unwrap();
        assert_eq!((read.importers, read.programs), (2, 1));
        assert!(r.apis.iter().any(|a| a.function == "#99"));
        assert_eq!(r.dlls[0], ("coredll.dll".into(), 3, 3));
        let md = markdown(&r, "a test corpus", 2, 10);
        assert!(md.contains("| `coredll.dll` | 3 | 3 |"));
        assert!(md.contains("| `CreateFileW` | 1 | 2 | 2 |"));
    }

    #[test]
    fn a_title_counts_once_and_its_own_dlls_are_not_the_systems() {
        let core = |o| ("coredll.dll", Symbol::Ordinal(o));
        let mut coredll = module("coredll.dll", true, &[]);
        coredll.exports.insert(1, "malloc".into());
        coredll.exports.insert(2, "BitBlt".into());
        let quake = Title {
            name: "Quake".into(),
            modules: vec![
                module(
                    "q.exe",
                    false,
                    &[core(1), core(7), ("ui.dll", Symbol::Ordinal(1))],
                ),
                module("ui.dll", true, &[core(1)]),
            ],
        };
        let cards = Title {
            name: "Cards".into(),
            modules: vec![module(
                "cards.exe",
                false,
                &[
                    core(2),
                    ("coredll.dll", Symbol::Name("malloc".into())),
                    // not its own: Quake's DLL of that name serves only Quake
                    ("ui.dll", Symbol::Ordinal(1)),
                    ("gx.dll", Symbol::Name("GXOpenInput".into())),
                ],
            )],
        };
        let titles = [quake, cards];
        let n = needs(&titles, &[coredll]);
        let got: Vec<_> = n
            .iter()
            .map(|n| (n.function.as_str(), n.titles.len()))
            .collect();
        assert_eq!(
            got,
            [
                ("malloc", 2),
                ("#7", 1),
                ("BitBlt", 1),
                ("GXOpenInput", 1),
                ("#1", 1)
            ]
        );
        let md = needs_markdown(&titles, &n);
        assert!(
            md.contains("| Quake | 2 | 1 |\n| Cards | 4 | 3 |\n"),
            "{md}"
        );
        assert!(md.contains("| `coredll.dll` | 2 | 3 |"), "{md}");
        assert!(
            md.contains("| 2 | `malloc` |\n| 1 | `#7` `BitBlt` |\n"),
            "{md}"
        );
    }
}
