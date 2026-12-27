//! `apiscan <dir>... [--out report.md]`: scans every PE file under the
//! directories (Windows Mobile programs and DLLs, e.g. a `romdump extract`
//! of a ROM, or third-party apps), and writes the ranked CE API backlog.
//!
//! With `--title <name>=<dir>` (one a title), the report is the titles' view
//! instead: what they need from the system, most shared first. The plain
//! directories then only name the ordinals.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rp_apiscan::{Module, Symbol, Title, markdown, needs, needs_markdown, rank};
use rp_kernel_pe::{Exports, Image, Import, MAX_NAME, dir, for_each_import};

fn main() -> ExitCode {
    let mut dirs = Vec::new();
    let mut titles: Vec<(String, PathBuf)> = Vec::new();
    let mut out = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--out" {
            out = args.next();
        } else if a == "--title" {
            let Some((name, dir)) = args.next().and_then(|t| {
                let (n, d) = t.split_once('=')?;
                Some((n.to_string(), PathBuf::from(d)))
            }) else {
                eprintln!("apiscan: --title wants <name>=<dir>");
                return ExitCode::from(2);
            };
            titles.push((name, dir));
        } else {
            dirs.push(PathBuf::from(a));
        }
    }
    if dirs.is_empty() {
        eprintln!("usage: apiscan <dir>... [--title <name>=<dir>]... [--out report.md]");
        return ExitCode::from(2);
    }
    let modules_in = |d: &Path| -> Vec<Module> {
        let mut files = Vec::new();
        walk(d, &mut files);
        files.iter().filter_map(|p| scan(p)).collect()
    };
    let modules: Vec<Module> = dirs.iter().flat_map(|d| modules_in(d)).collect();
    if !titles.is_empty() {
        let titles: Vec<Title> = titles
            .into_iter()
            .map(|(name, dir)| Title {
                modules: modules_in(&dir),
                name,
            })
            .collect();
        // A title with no program in it is a wrong path, not a cheap title.
        if let Some(t) = titles.iter().find(|t| t.modules.is_empty()) {
            eprintln!("apiscan: no PE file for the title {}", t.name);
            return ExitCode::FAILURE;
        }
        let n = needs(&titles, &modules);
        let what = format!("{} titles, {} functions", titles.len(), n.len());
        return report(out, &needs_markdown(&titles, &n), &what);
    }
    let backlog = rank(&modules);
    let corpus = dirs
        .iter()
        .map(|d| format!("`{}`", d.display()))
        .collect::<Vec<_>>()
        .join(", ");
    let md = markdown(&backlog, &corpus, 8, 60);
    let what = format!(
        "{} modules, {} functions ranked",
        backlog.modules,
        backlog.apis.len()
    );
    report(out, &md, &what)
}

/// The report to `out`, or printed.
fn report(out: Option<String>, md: &str, what: &str) -> ExitCode {
    let Some(path) = out else {
        print!("{md}");
        return ExitCode::SUCCESS;
    };
    if let Err(e) = std::fs::write(&path, md) {
        eprintln!("apiscan: {path}: {e}");
        return ExitCode::FAILURE;
    }
    eprintln!("apiscan: {what} -> {path}");
    ExitCode::SUCCESS
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// One file's imports and exports, if it is a PE image.
fn scan(path: &Path) -> Option<Module> {
    let file = std::fs::read(path).ok()?;
    if !file.starts_with(b"MZ") {
        return None;
    }
    // A program our own parser refuses is one the loader would too: said,
    // never dropped in silence (THPS2.exe's 18 sections were, 2026-12-25).
    let img = match Image::parse(&file) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("apiscan: {} refused: {}", path.display(), e.name());
            return None;
        }
    };
    let read = |off: u32, buf: &mut [u8]| -> Result<(), ()> {
        let src = file.get(off as usize..off as usize + buf.len()).ok_or(())?;
        buf.copy_from_slice(src);
        Ok(())
    };
    let mut imports = Vec::new();
    let walked = for_each_import(&img, read, |dll, imp, _| {
        let dll = String::from_utf8_lossy(dll).to_ascii_lowercase();
        let sym = match imp {
            Import::Ordinal(o) => Symbol::Ordinal(o),
            Import::Name { name, .. } => Symbol::Name(String::from_utf8_lossy(name).into_owned()),
        };
        imports.push((dll, sym));
    });
    if walked.is_err() {
        eprintln!(
            "apiscan: {}: its import table can't be read",
            path.display()
        );
    }
    let mut exports = BTreeMap::new();
    if let Ok(Some(e)) = Exports::read(&img, read) {
        for i in 0..e.names.min(8192) {
            let mut buf = [0u8; MAX_NAME];
            if let Ok((n, ordinal)) = e.name_at(&img, i, &mut buf, read)
                && let Ok(o) = u16::try_from(ordinal)
            {
                exports.insert(o, String::from_utf8_lossy(&buf[..n]).into_owned());
            }
        }
    }
    // The name a DLL gives itself, which is what its importers ask for: a
    // CAB's members are kept under made-up names (`00fmodce.003`).
    let own = || {
        let at = img.dirs[dir::EXPORT].rva.checked_add(12)?;
        let mut rva = [0u8; 4];
        img.read_view(at, &mut rva, read).ok()?;
        let mut name = [0u8; MAX_NAME];
        img.read_view(u32::from_le_bytes(rva), &mut name, read)
            .ok()?;
        let n = name.iter().position(|&b| b == 0).filter(|&n| n > 0)?;
        Some(String::from_utf8_lossy(&name[..n]).into_owned())
    };
    let own = (img.dirs[dir::EXPORT].size > 0).then(own).flatten();
    let name = match own {
        Some(n) => n,
        None => path.file_name()?.to_string_lossy().into_owned(),
    }
    .to_ascii_lowercase();
    Some(Module {
        dll: img.is_dll(),
        name,
        imports,
        exports,
    })
}
