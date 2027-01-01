//! A port's last frame made its picture for the Games card
//! ([`rp_last_scene`]): how its screen lies in the 2700G's memory.

use crate::gfx::picture_lane;
pub use rp_last_scene::{BYTES, SIZES};

/// The screen, upright, and a game's picture on it: turned a quarter, its
/// left edge at the screen's foot (`RP_TURN_RIGHT`).
const SCREEN: (usize, usize) = (480, 640);

/// Pixel (`x`, `y`) of the game's 640 x 480 in the screen's memory.
fn at(frame: &[u8], x: usize, y: usize) -> u16 {
    let i = ((SCREEN.1 - 1 - x) * SCREEN.0 + y) * 2;
    frame
        .get(i..i + 2)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

/// The pictures of `frame` (the screen, 16 bits a pixel, rows with nothing
/// between them) into `out`, through the game's tone table `tone` if it had
/// one. `false`, and nothing written, if either is short.
pub fn pictures(frame: &[u8], tone: Option<&[u8; 17]>, out: &mut [u8]) -> bool {
    frame.len() >= SCREEN.0 * SCREEN.1 * 2
        && rp_last_scene::pictures(
            |x, y| at(frame, x, y),
            |v| tone.map_or(v, |t| picture_lane(t, v)),
            out,
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// The screen's memory of a game's picture.
    fn screen(px: impl Fn(usize, usize) -> u16) -> Vec<u8> {
        let mut f = vec![0; 640 * 480 * 2];
        for y in 0..480 {
            for x in 0..640 {
                let i = ((639 - x) * 480 + y) * 2;
                f[i..i + 2].copy_from_slice(&px(x, y).to_le_bytes());
            }
        }
        f
    }

    fn get(out: &[u8], k: usize, x: usize, y: usize) -> u16 {
        let from = if k == 0 { 0 } else { 448 * 280 * 2 };
        let i = from + (y * SIZES[k].0 + x) * 2;
        u16::from_le_bytes([out[i], out[i + 1]])
    }

    #[test]
    fn a_game_s_last_frame_is_upright_whole_and_its_own_colors() {
        // red to the left of the middle, green to the right, a blue band
        // over the top 40 rows (cut from both sizes)
        let f = screen(|x, y| match (x < 320, y < 40) {
            (_, true) => 0x001F,
            (true, _) => 0xF800,
            _ => 0x07E0,
        });
        let mut out = vec![0; BYTES];
        assert!(pictures(&f, None, &mut out));
        for (k, (w, h)) in SIZES.into_iter().enumerate() {
            for y in [0, h / 2, h - 1] {
                assert_eq!(get(&out, k, 0, y), 0xF800);
                assert_eq!(get(&out, k, w / 2 - 1, y), 0xF800, "{k} {y}");
                assert_eq!(get(&out, k, w / 2, y), 0x07E0);
                assert_eq!(get(&out, k, w - 1, y), 0x07E0);
            }
        }
    }

    #[test]
    fn a_flat_color_stays_itself_and_the_game_s_brightness_is_in_it() {
        let f = screen(|_, _| 0x8410);
        let mut out = vec![0; BYTES];
        assert!(pictures(&f, None, &mut out));
        assert!(out.as_chunks::<2>().0.iter().all(|p| *p == [0x10, 0x84]));
        let day = crate::gfx::picture_table(crate::gfx::PICTURE_STEPS);
        assert!(pictures(&f, Some(&day), &mut out));
        let v = get(&out, 0, 100, 100) >> 5 & 0x3F;
        let want = u32::from(picture_lane(&day, 130)) * 63 / 255;
        assert!(u32::from(v).abs_diff(want) <= 1, "{v} for {want}");
    }

    #[test]
    fn a_short_frame_or_room_writes_nothing() {
        let f = screen(|_, _| 0xFFFF);
        let mut out = vec![7; BYTES];
        assert!(!pictures(&f[1..], None, &mut out));
        assert!(!pictures(&f, None, &mut out[1..]));
        assert!(out.iter().all(|&b| b == 7));
    }
}
