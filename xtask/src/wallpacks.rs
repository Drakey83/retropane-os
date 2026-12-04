//! The wallpaper pack (O3b, ui.md 2026-10-13: the ten approved wallpapers
//! on the card, the base carrying one) and Settings' tiles of them.
//!
//! Iterate, don't imitate (rule 0):
//! - **Windows Mobile 5:** the Today picture was a JPEG decoded and
//!   stretched on every Today redraw; its picker's thumbnails were decoded
//!   from the full files as the list was drawn.
//! - **Android:** the gallery's picture is re-decoded and scaled at each
//!   boot; launchers' pickers decode the full file for every tile.
//! - **Ours:** each wallpaper is packed here, on the PC, as the exact
//!   planes the 2700G scans (4:2:0, `rp_inflate::plane`: the X51v unpacks,
//!   never decodes or scales), and each tile is made here too at the tile's
//!   exact size (132 x 176) by an area-weighted average in linear light,
//!   so a 3.6x reduction keeps the picture's brightness (a plain average
//!   of gamma-coded values darkens fine bright detail such as stars and
//!   ripples) and Settings reads ~30 KB a tile, not ~400 KB a wallpaper.

use std::path::Path;

use rp_drv_mbx_display::scanout::yuv_to_rgb;

/// The ten approved wallpapers' files in `local/wallpapers/c6`, in
/// Settings' tile order (Aurora ... Delong Mountains).
pub const WALLS: [&str; 10] = ["04", "05", "07", "18", "23", "29", "37", "39", "42", "45"];

const W: usize = 480;
const H: usize = 640;
/// A tile (`rp_app::kit::THUMB`).
const TW: usize = rp_app::kit::THUMB.0 as usize;
const TH: usize = rp_app::kit::THUMB.1 as usize;

/// The card stems of wallpaper `n`'s pack and tile (Settings' `thumb_stem`
/// and the shell's `Wallpaper::Pack(n)`).
pub fn stems(n: usize) -> (String, String) {
    (format!("WPF0{n}"), format!("WPT0{n}"))
}

/// The pack's files the card takes (`(bytes, stem, what)`, as
/// `usb::card_files`): the built-in's tile always, each wallpaper found in
/// `local/wallpapers/c6` with its tile. The pack's wallpapers are the
/// owner's local copies (their sources in SOURCES.txt there), so a
/// checkout without them builds a card with the built-in only, and
/// Settings offers only it and the user's own (the shell counts the
/// packs on the card).
pub fn card_files(root: &Path) -> Result<Vec<crate::usb::CardFile>, String> {
    let walls = root.join("local").join("wallpapers");
    let mut out = Vec::new();
    let sunset = walls.join("sunset").join("sunset.yuv");
    if let Ok(yuv) = std::fs::read(&sunset) {
        out.push((
            thumb(&yuv)?,
            "WPTBI".to_string(),
            "Wallpaper tile: built-in",
        ));
    }
    for (n, file) in WALLS.iter().enumerate() {
        let Ok(yuv) = std::fs::read(walls.join("c6").join(format!("{file}.yuv"))) else {
            // The pack is the first n present: a gap would shift the rest.
            break;
        };
        let (full, tile) = stems(n);
        out.push((pack(&yuv)?, full, "Wallpaper"));
        out.push((thumb(&yuv)?, tile, "Wallpaper tile"));
    }
    Ok(out)
}

fn check(yuv: &[u8]) -> Result<(), String> {
    if yuv.len() == W * H * 3 / 2 {
        Ok(())
    } else {
        Err(format!(
            "a wallpaper is {} bytes, not 480 x 640 4:2:0",
            yuv.len()
        ))
    }
}

/// A wallpaper's planes packed as the image's built-in one is
/// (shell/today/build.rs `pack_wallpaper`).
pub fn pack(yuv: &[u8]) -> Result<Vec<u8>, String> {
    check(yuv)?;
    let (y, uv) = yuv.split_at(W * H);
    let (u, v) = uv.split_at(W * H / 4);
    Ok(rp_inflate::plane::pack::pack_planes(&[
        (y, W, H),
        (u, W / 2, H / 2),
        (v, W / 2, H / 2),
    ]))
}

/// sRGB-ish (gamma 2.2) to linear, 16 bits.
fn lin(c: u8) -> f32 {
    (f32::from(c) / 255.0).powf(2.2)
}

fn unlin(l: f32) -> u8 {
    (l.max(0.0).powf(1.0 / 2.2) * 255.0 + 0.5).min(255.0) as u8
}

/// The tile: the wallpaper as RGB, each tile pixel the area-weighted mean
/// (in linear light) of the screen pixels it covers, packed as three
/// planes.
pub fn thumb(yuv: &[u8]) -> Result<Vec<u8>, String> {
    check(yuv)?;
    let (luma, chroma) = yuv.split_at(W * H);
    let (u, v) = chroma.split_at(W * H / 4);
    let mut rgb = vec![[0f32; 3]; W * H];
    for y in 0..H {
        for x in 0..W {
            let c = (y / 2) * (W / 2) + x / 2;
            let (r, g, b) = yuv_to_rgb(luma[y * W + x], u[c], v[c]);
            rgb[y * W + x] = [lin(r), lin(g), lin(b)];
        }
    }
    let mut planes = vec![0u8; TW * TH * 3];
    // Each tile pixel covers sx x sy screen pixels (3.64 x 3.64).
    let (sx, sy) = (W as f32 / TW as f32, H as f32 / TH as f32);
    for ty in 0..TH {
        let (y0, y1) = (ty as f32 * sy, (ty + 1) as f32 * sy);
        for tx in 0..TW {
            let (x0, x1) = (tx as f32 * sx, (tx + 1) as f32 * sx);
            let mut sum = [0f32; 3];
            let mut area = 0f32;
            for y in y0.floor() as usize..(y1.ceil() as usize).min(H) {
                let wy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).max(0.0);
                for x in x0.floor() as usize..(x1.ceil() as usize).min(W) {
                    let w = wy * (x1.min(x as f32 + 1.0) - x0.max(x as f32)).max(0.0);
                    let p = rgb[y * W + x];
                    for k in 0..3 {
                        sum[k] += p[k] * w;
                    }
                    area += w;
                }
            }
            for k in 0..3 {
                planes[k * TW * TH + ty * TW + tx] = unlin(sum[k] / area);
            }
        }
    }
    let (r, gb) = planes.split_at(TW * TH);
    let (g, b) = gb.split_at(TW * TH);
    Ok(rp_inflate::plane::pack::pack_planes(&[
        (r, TW, TH),
        (g, TW, TH),
        (b, TW, TH),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_unpacks_to_settings_size_and_keeps_a_flat_colour() {
        // Flat mid grey: Y 126, U = V = 128.
        let mut yuv = vec![126u8; W * H];
        yuv.extend(vec![128u8; W * H / 2]);
        let t = thumb(&yuv).unwrap();
        let mut out = vec![0u8; TW * TH * 3];
        rp_inflate::unpack_planes(&t, &[(TW, TH), (TW, TH), (TW, TH)], &mut out).unwrap();
        let (r, _, _) = yuv_to_rgb(126, 128, 128);
        assert!(out.iter().all(|&c| c.abs_diff(r) <= 1), "flat stays flat");
    }

    #[test]
    fn a_wallpaper_pack_unpacks_to_the_screen_s_planes() {
        let yuv: Vec<u8> = (0..W * H * 3 / 2).map(|i| (i * 7 % 251) as u8).collect();
        let p = pack(&yuv).unwrap();
        let mut out = vec![0u8; yuv.len()];
        rp_inflate::unpack_planes(&p, &[(W, H), (W / 2, H / 2), (W / 2, H / 2)], &mut out).unwrap();
        assert_eq!(out, yuv);
    }

    #[test]
    fn a_wrong_size_is_refused() {
        assert!(pack(&[0; 10]).is_err());
        assert!(thumb(&[0; 10]).is_err());
    }

    /// The pack's sizes from the owner's local copies (skipped without
    /// them): the shell's read buffer is sized by these.
    #[test]
    fn the_local_pack_s_sizes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let files = card_files(&root).unwrap();
        for (bytes, stem, _) in &files {
            std::println!("{stem}: {} bytes", bytes.len());
        }
    }
}
