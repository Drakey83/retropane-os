//! File Explorer's icons made into its program's file from the drawn set
//! (`tools/mockups/files_art.py` draws them on the PC first).
//!
//!     python tools/mockups/files_art.py
//!     RP_BAKE=1 cargo test -p xtask file_explorer_s_icons -- --ignored

use rp_app_files::art::{EACH, PIECES, SIDE};

/// The file as `apps/files/src/art.rs` reads it: the ends of the packed
/// icons, then the icons, each pixel its edge and its 16-bit color.
fn made() -> Vec<u8> {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/files-look");
    let (mut ends, mut out) = (Vec::new(), Vec::new());
    let head = 4 * (PIECES.len() + 1);
    for name in PIECES {
        let name = format!("{}-{SIDE}x{SIDE}.argb", name.replace(" / ", " "));
        let px = std::fs::read(from.join(&name))
            .unwrap_or_else(|e| panic!("{name}: {e} (tools/mockups/files_art.py)"));
        let raw: Vec<u8> = px
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&p| {
                let p = u32::from_le_bytes(p);
                // (to the nearest of the screen's colors; nothing of a
                // pixel that isn't there, so it packs to nothing)
                let of = |s: u32, top: u32| ((p >> s & 255) * top + 127) / 255;
                let c = if p >> 24 == 0 {
                    0
                } else {
                    of(16, 31) << 11 | of(8, 63) << 5 | of(0, 31)
                };
                let [lo, hi, ..] = c.to_le_bytes();
                [(p >> 24) as u8, lo, hi]
            })
            .collect();
        assert_eq!(raw.len(), usize::from(SIDE).pow(2) * EACH);
        let mut packed = vec![0; rp_lz4::max_compressed(raw.len())];
        let n = rp_lz4::compress(&raw, &mut packed).unwrap_or_else(|_| panic!("it packs"));
        ends.push((head + out.len()) as u32);
        out.extend_from_slice(&packed[..n]);
    }
    ends.push((head + out.len()) as u32);
    ends.iter()
        .flat_map(|e| e.to_le_bytes())
        .chain(out)
        .collect()
}

#[test]
#[ignore = "needs the drawn set in target/files-look (tools/mockups/files_art.py)"]
fn file_explorer_s_icons_are_the_drawn_set() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/files/data/art.bin");
    let made = made();
    if std::env::var_os("RP_BAKE").is_some() {
        std::fs::write(file, &made).unwrap();
        println!("{} bytes", made.len());
    }
    assert!(
        std::fs::read(file).unwrap() == made,
        "bake it again: RP_BAKE=1"
    );
}

/// Every icon unpacks, and has something in it.
#[test]
fn every_icon_unpacks() {
    for (k, name) in PIECES.iter().enumerate() {
        let mut px = vec![0u32; usize::from(SIDE).pow(2)];
        assert!(rp_app_files::art::unpack(k, &mut px).is_some(), "{name}");
        assert!(px.iter().filter(|p| **p >> 24 > 200).count() > 60, "{name}");
    }
}
