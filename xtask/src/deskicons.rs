//! The Classic desktop's icon files on the card (`rp_app_classic::PACKS`):
//! the stand-in set (ruled to ship, 2026-10-30, icons.md) cut from
//! `docs/design/mockups/classic/icon-atlas.png` (made by
//! `tools/mockups/classic_icon_atlas.py`: each SVG master rendered by
//! Chrome and scaled with a Lanczos filter to 64, 48, 32 and 24 px).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile kept each icon in its
//! program's resources, read and scaled by the shell from every file as
//! the Today screen and Start drew; XP's icon cache was a file of every
//! icon at every size, rebuilt when damaged. Ours renders each size once,
//! here on the PC, as the store's own pixels (straight ARGB words, no
//! unpack), one file a size in one fixed order, so the desktop reads one
//! file and cuts only the icons it shows into pictures; the 48s (249 KB)
//! fit the shell's 256 KiB card answer.

use std::path::Path;

use rp_app_classic::{ATLAS_ICONS, BIG, ICONS, PACKS, WX_PACK, WX_SIDE};

/// The atlas's sizes, stacked from the top, each icon in a 64 px column.
const SIZES: [u16; 4] = [64, 48, 32, 24];

/// The card's icon files (`(bytes, stem, what)`, as `usb::card_files`).
pub fn card_files(root: &Path) -> Result<Vec<crate::usb::CardFile>, String> {
    let png_path = root.join("docs/design/mockups/classic/icon-atlas.png");
    let png = std::fs::read(&png_path).map_err(|e| format!("{}: {e}", png_path.display()))?;
    let (w, h) = (
        ATLAS_ICONS * 64,
        SIZES.iter().map(|&s| usize::from(s)).sum::<usize>(),
    );
    let mut px = vec![0u32; w * h];
    let mut data = vec![0u8; png.len()];
    let mut raw = vec![0u8; h * (1 + w * 4)];
    match rp_weather::png::decode(&png, &mut px, &mut data, &mut raw) {
        Ok((pw, ph)) if (pw as usize, ph as usize) == (w, h) => {}
        r => return Err(format!("the Classic icon atlas: {r:?}, not {w} x {h}")),
    }
    let cut = |icon: usize, side: u16| -> Vec<u8> {
        let k = SIZES
            .iter()
            .position(|&s| s == side)
            .expect("an atlas size");
        let y0: usize = SIZES[..k].iter().map(|&s| usize::from(s)).sum();
        let s = usize::from(side);
        let mut out = Vec::with_capacity(s * s * 4);
        for y in 0..s {
            let row = (y0 + y) * w + icon * 64;
            for &p in &px[row..row + s] {
                out.extend_from_slice(&p.to_le_bytes());
            }
        }
        out
    };
    // The games' slots past the atlas: the Games icon until the shell
    // puts each game's own in.
    let games = ICONS
        .iter()
        .position(|n| *n == "Games")
        .expect("in the set");
    let mut files = Vec::new();
    for (stem, side) in PACKS {
        let mut f = Vec::new();
        for i in 0..ICONS.len() {
            f.extend(cut(if i < ATLAS_ICONS { i } else { games }, side));
        }
        files.push((
            f,
            String::from_utf8_lossy(&stem).into_owned(),
            "Classic icons",
        ));
    }
    let weather = ICONS
        .iter()
        .position(|n| *n == "Weather")
        .expect("in the set");
    let mut big = cut(weather, WX_SIDE);
    for _ in 1..BIG {
        big.extend(cut(games, WX_SIDE));
    }
    files.push((
        big,
        String::from_utf8_lossy(&WX_PACK).into_owned(),
        "Classic widgets' icons",
    ));
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_file_is_whole_and_fits_the_shell_s_answer() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let files = card_files(&root).unwrap();
        assert_eq!(files.len(), 4);
        for (bytes, stem, _) in &files {
            assert!(bytes.len() <= 256 * 1024, "{stem}: {}", bytes.len());
            // Something drawn in each (not a transparent file).
            assert!(bytes.chunks(4).any(|p| p[3] > 0), "{stem}");
        }
        assert_eq!(files[0].0.len(), 28 * 48 * 48 * 4);
        assert_eq!(files[3].0.len(), BIG * 64 * 64 * 4);
        // The atlas's order is the program's: the mock-ups' names.
        assert_eq!(ATLAS_ICONS, 27);
        let legacysync = usize::from(rp_app_music::shared::I_LEGACYSYNC);
        assert_eq!(ICONS[legacysync], "LegacySync");
        assert_eq!(ICONS.len(), 28);
    }
}
