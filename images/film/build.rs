//! Links the image with `boot/link.x`, packs its films in (`RP_FILM`), and
//! works out here, on the PC, what each picture must come to: the device
//! judges itself against these numbers.
//!
//! `RP_FILM=full`: `target/clips/film-*` (`tools/video/clips.py film`).
//! `RP_FILM=clip`: the clip `rp-wmrest` times Dell's decoder with.
//! `RP_FILM=small`: the engine's two test films, for the emulator, drawn
//! by the decoder's twin; `chip`: the same two sent to the chip itself (in
//! the emulator, which has none: that it gives up cleanly). Unset: no films (what CI builds, no ffmpeg
//! needed). `widths`: `target/clips/film-wide*` turned the other way, as the
//! player's full screen has it, then the display's widths (`widths.rs`).
//! `widths-small`: one of the engine's test films instead, for the emulator.

use std::{env, fmt::Write, fs, path::Path};

use rp_drv_mved::{twin::Twin, unit::Unit};
use rp_video::parse::Decoder;
use rp_video::{
    clip::{Clip, ROOM},
    draw::{Turn, shown_sum},
    play::{Player, through},
};

const SMALL: [&str; 2] = ["small.avi", "small.mp4"];
/// Of the owner's film's size, and of the next multiple of 16.
const WIDTHS: [&str; 2] = ["film-wide.avi", "film-wide144.avi"];
const FULL: [&str; 3] = ["film-qvga.avi", "film-vga.mp4", "film-vga30.avi"];
/// The clip Windows Mobile's decoder is timed with too, silent
/// (`tools/wmbench/make-clip.ps1`; docs/drivers/video.toml `decode`).
const CLIP: [&str; 1] = ["clip-mute.avi"];
/// As the image's.
const EACH: usize = 0x0009_0000;
const FRAMES: usize = 6;

/// Every picture's number, the film turned.
fn pictures(film: &[u8], turn: Turn) -> Vec<u32> {
    let mut file = film;
    let mut room = vec![0; ROOM];
    let clip = Clip::open(&mut file, &mut room).expect("a film");
    let mut decoder = Box::new(Decoder::new());
    let mut ring = vec![0; 512 * 1024];
    let bases: Vec<usize> = (0..FRAMES).map(|k| k * EACH).collect();
    let mut player = Player::new(clip, &mut decoder, &mut ring, &bases, EACH, turn)
        .expect("a film the decoder takes");
    let mut unit = Unit::new(Twin::new(vec![0; FRAMES * EACH]));
    let mut sums = Vec::new();
    through(
        &mut player,
        &mut decoder,
        &mut unit,
        FRAMES * EACH,
        &mut file,
        |unit, f, s| {
            let m = &unit.port().memory[s.at..];
            sums.push(shown_sum(f, |at| {
                u32::from_le_bytes(m[at..at + 4].try_into().expect("four bytes"))
            }));
        },
    )
    .expect("the film draws");
    sums
}

fn main() {
    println!("cargo:rerun-if-changed=../../boot/link.x");
    println!("cargo:rerun-if-env-changed=RP_FILM");
    let dir = env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        println!("cargo:rustc-link-arg-bins=-T{dir}/../../boot/link.x");
    }
    let which = env::var("RP_FILM").unwrap_or_default();
    let (from, names) = match which.as_str() {
        "" => ("", &[][..]),
        "small" | "chip" => ("../../services/video/testdata", &SMALL[..]),
        "clip" => ("../../target/wmbench", &CLIP[..]),
        // (one: the widths have a pattern of their own)
        "widths-small" => ("../../services/video/testdata", &SMALL[..1]),
        "widths" => ("../../target/clips", &WIDTHS[..]),
        _ => ("../../target/clips", &FULL[..]),
    };
    let widths = which.starts_with("widths");
    let turn = if widths { Turn::Left } else { Turn::Right };
    let mut list = format!(
        "/// The emulator's build: the twin draws, straight into the 2700G's memory.\nconst TWIN: bool = {};\n/// The display's widths are asked about, in place of the switch-on.\nconst WIDTHS: bool = {widths};\n/// How the films' pictures were turned for their sums.\nconst SUMMED: Turn = Turn::{turn:?};\nstatic FILMS: &[Film] = &[",
        which.ends_with("small")
    );
    for name in names {
        let path = Path::new(&dir).join(from).join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let path = fs::canonicalize(&path).unwrap_or_else(|e| {
            panic!("{}: {e} (python tools/video/clips.py film)", path.display())
        });
        let sums = pictures(&fs::read(&path).expect("read above"), turn);
        let _ = write!(
            list,
            "Film {{ name: {name:?}, bytes: include_bytes!({path:?}), sums: &{sums:?} }},"
        );
    }
    list.push_str("];");
    let out = env::var("OUT_DIR").expect("set by cargo");
    fs::write(Path::new(&out).join("films.rs"), list).expect("OUT_DIR is written to");
}
