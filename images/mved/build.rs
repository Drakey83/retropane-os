//! Links the image with the shared `boot/link.x` when building for the
//! X51v, and packs the generated clips into S10's build (`RP_MVED_S10`:
//! `target/clips`, made by `tools/video/clips.py`); any other build has
//! none.

use std::{env, fmt::Write, fs, path::Path};

/// The emulator's (`RP_MVED_S10=small`): its serial line takes minutes for
/// the others. In the repository, so CI needs no ffmpeg.
const SMALL: [&str; 2] = ["small.avi", "small.mp4"];

/// S10's clips: each kind of picture, both quantisers, both file kinds.
const CLIPS: [&str; 10] = [
    "i-h263.avi",
    "p-4mv.avi",
    "p-aic.avi",
    "p-mpeg.avi",
    "packets.avi",
    "odd-size.avi",
    "b-2.avi",
    "b-fractal.mp4",
    "vga.avi",
    "vga-card.mp4",
];

fn main() {
    println!("cargo:rerun-if-changed=../../boot/link.x");
    println!("cargo:rerun-if-env-changed=RP_MVED_S10");
    let dir = env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        println!("cargo:rustc-link-arg-bins=-T{dir}/../../boot/link.x");
    }
    let mut list = String::from("pub static CLIPS: &[(&str, &[u8])] = &[");
    if let Ok(which) = env::var("RP_MVED_S10") {
        let (from, names) = if which == "small" {
            ("../../services/video/testdata", &SMALL[..])
        } else {
            ("../../target/clips", &CLIPS[..])
        };
        let from = Path::new(&dir).join(from);
        for name in names {
            let film = from.join(name);
            println!("cargo:rerun-if-changed={}", film.display());
            let film = fs::canonicalize(&film).unwrap_or_else(|e| {
                panic!("{}: {e} (python tools/video/clips.py)", film.display())
            });
            let _ = write!(list, "({name:?}, include_bytes!({film:?})),");
        }
    }
    list.push_str("];");
    let out = env::var("OUT_DIR").expect("set by cargo");
    fs::write(Path::new(&out).join("clips.rs"), list).expect("OUT_DIR is written to");
}
