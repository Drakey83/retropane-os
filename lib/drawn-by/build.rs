//! Sums the sources that draw into `STAMP` (`src/lib.rs`).

use std::path::{Path, PathBuf};

/// Where what draws a page lies. (`local/fonts` is each PC's own copy.)
const DRAWS: [&str; 5] = ["apps", "shell", "drivers", "assets", "local/fonts"];

/// Every file under `dir`, but for what cargo makes and the tests.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let (path, name) = (e.path(), e.file_name());
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name != "target" && name != "tests" {
                files(&path, out);
            }
        } else if !(name.starts_with("tests") && name.ends_with(".rs")) && !name.ends_with(".md") {
            out.push(path);
        }
    }
}

fn main() {
    let root =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("../..");
    // (FNV-1a over each file's path and bytes, in the paths' order)
    let mut sum = 0xCBF2_9CE4_8422_2325u64;
    let mut add = |bytes: &[u8]| {
        for &b in bytes {
            sum = (sum ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    };
    println!("cargo:rerun-if-changed=build.rs");
    for dir in DRAWS {
        let at = root.join(dir);
        if !at.is_dir() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", at.display());
        let mut all = Vec::new();
        files(&at, &mut all);
        let mut named: Vec<(String, PathBuf)> = all
            .into_iter()
            .map(|p| {
                let rel = p.strip_prefix(&root).expect("under the root");
                (rel.to_string_lossy().replace('\\', "/"), p)
            })
            .collect();
        named.sort();
        for (name, path) in named {
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            add(name.as_bytes());
            add(&[0]);
            // (a checkout may have its line ends either way)
            if name.ends_with(".rs") || name.ends_with(".toml") {
                let same: Vec<u8> = bytes.into_iter().filter(|&b| b != b'\r').collect();
                add(&same);
            } else {
                add(&bytes);
            }
            add(&[0]);
        }
    }
    // (never 0: a file from before the stamp has 0 in its place)
    let out = std::env::var("OUT_DIR").expect("set by cargo");
    let text = format!(
        "/// The sum of the sources that draw.\npub const STAMP: u64 = {:#018x};\n",
        sum | 1
    );
    std::fs::write(Path::new(&out).join("stamp.rs"), text).expect("OUT_DIR is ours");
}
