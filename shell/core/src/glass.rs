//! The glass's darkness (O3b, board P's "Glass darkness" slider): every
//! glass panel's opacity follows the setting, 50 being the owner's
//! approved art exactly (`panel_art`, untouched).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile had no glass to tune;
//! Windows 7's Aero let the colour's intensity be dragged and its DWM
//! recomposed every window with a shader each frame; Android's blur
//! settings likewise cost GPU time every frame. The 2700G has no shader,
//! so ours makes every level's art once at start-up (eleven levels, 0 to
//! 100 in tens: the slider's steps; ten made, 50 is the approved art):
//! each of the eight glass panels' rows, rims and corners with its alpha
//! scaled (from half to one and a half times the approved art's, clamped
//! opaque). A change only picks another set: nothing is rewritten, so no
//! frame, kept draw list or uploaded picture can ever show a stale panel
//! (the renderer keys pictures by address, and each level has its own),
//! and a frame costs the same at any darkness. ~205 KB of the RAM pool,
//! made in under a millisecond; all safe code, from memory the image hands
//! over once.

use rp_draw::{Argb, Image, PanelArt};

use crate::panel_art as pa;

/// The glass panels whose darkness follows the setting (the keys and the
/// chosen glow stay as they are: they are controls, not glass over the
/// wallpaper).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    /// The look's glass.
    Panel = 0,
    /// The look's glass under the pen.
    Pressed = 1,
    /// An app window's glass.
    Window = 2,
    /// An app window's glass under the pen.
    WindowPressed = 3,
}

/// The panels a set holds (each [`Which`] in the dark and light looks).
pub const PANELS: usize = 8;
/// The levels made (0, 10, ..., 100 but 50).
pub const LEVELS: usize = 10;
/// The corners' pixels (12 x 12, every source's: checked by a test).
const C: usize = 144;
/// The words [`make`] is given for the pixels: each level's panels' rows
/// and corners.
pub const WORDS: usize = LEVELS * PANELS * (64 + 4 * C);

fn source(i: usize) -> &'static PanelArt {
    match i {
        0 => &pa::DARK,
        1 => &pa::LIGHT,
        2 => &pa::DARK_PRESSED,
        3 => &pa::LIGHT_PRESSED,
        4 => &pa::WINDOW_DARK,
        5 => &pa::WINDOW_LIGHT,
        6 => &pa::WINDOW_DARK_PRESSED,
        _ => &pa::WINDOW_LIGHT_PRESSED,
    }
}

/// `c`'s alpha scaled by `level` (0-100; 50 keeps it).
#[must_use]
pub fn scale(c: Argb, level: u8) -> Argb {
    let a = c >> 24;
    let k = u32::from(level.min(100)) + 50;
    let a = (a * k / 100).min(255);
    a << 24 | (c & 0x00FF_FFFF)
}

/// An empty picture (the corners' places before [`make`] fills them).
pub const NO_IMAGE: Image = Image {
    w: 0,
    h: 0,
    px: &[],
};
const NO_ROWS: [Argb; 64] = [0; 64];
/// An empty panel (the sets' places before [`make`] fills them).
pub const NO_ART: PanelArt = PanelArt {
    radius: 0,
    rows: &NO_ROWS,
    top: [0; 2],
    bottom: [0; 2],
    side: 0,
    corners: [&NO_IMAGE; 4],
    frost: false,
};

/// A set's places before [`make`] fills them.
pub const NO_SET: [PanelArt; PANELS] = [NO_ART; PANELS];

/// The levels made, in order: 0, 10, ..., 100, 50 left out.
fn levels() -> impl Iterator<Item = u8> + Clone {
    (0..=10u8).filter(|&l| l != 5).map(|l| l * 10)
}

/// Every level's set, made once: `px` holds [`WORDS`], `imgs` and `arts`
/// are the corners' pictures and the panels (their places, overwritten).
/// Short memory gives `None` (the approved art alone is drawn).
#[must_use]
pub fn make(
    px: &'static mut [Argb],
    imgs: &'static mut [[Image; 4]; LEVELS * PANELS],
    arts: &'static mut [[PanelArt; PANELS]; LEVELS],
) -> Option<&'static [[PanelArt; PANELS]; LEVELS]> {
    if px.len() < WORDS {
        return None;
    }
    // Rows first, then corners: each part frozen once written.
    let (rows, corners) = px[..WORDS].split_at_mut(LEVELS * PANELS * 64);
    let each = |n: usize| levels().flat_map(move |l| core::iter::repeat_n(l, n));
    for (k, (rows, level)) in rows
        .as_chunks_mut::<64>()
        .0
        .iter_mut()
        .zip(each(PANELS))
        .enumerate()
    {
        for (d, &c) in rows.iter_mut().zip(source(k % PANELS).rows.iter()) {
            *d = scale(c, level);
        }
    }
    for (k, (px, level)) in corners
        .as_chunks_mut::<C>()
        .0
        .iter_mut()
        .zip(each(PANELS * 4))
        .enumerate()
    {
        let src = source(k / 4 % PANELS).corners[k % 4];
        for (d, &c) in px.iter_mut().zip(src.px.iter()) {
            *d = scale(c, level);
        }
    }
    let rows: &'static [Argb] = rows;
    let corners: &'static [Argb] = corners;
    for (k, set) in imgs.iter_mut().enumerate() {
        let src = source(k % PANELS);
        for (j, im) in set.iter_mut().enumerate() {
            let c = src.corners[j];
            let at = (k * 4 + j) * C;
            *im = Image {
                w: c.w,
                h: c.h,
                px: corners.get(at..at + c.px.len().min(C))?,
            };
        }
    }
    let imgs: &'static [[Image; 4]; LEVELS * PANELS] = imgs;
    for ((l, set), level) in arts.iter_mut().enumerate().zip(levels()) {
        for (i, art) in set.iter_mut().enumerate() {
            let src = source(i);
            let k = l * PANELS + i;
            let [a, b, c, d] = &imgs[k];
            *art = PanelArt {
                radius: src.radius,
                rows: rows.get(k * 64..k * 64 + 64)?.try_into().ok()?,
                top: src.top.map(|c| scale(c, level)),
                bottom: src.bottom.map(|c| scale(c, level)),
                side: scale(src.side, level),
                corners: [a, b, c, d],
                frost: src.frost,
            };
        }
    }
    Some(arts)
}

/// The glass to draw: a level's set, or the approved art (50, and before
/// [`make`] ran). Copied freely; the shell keeps the one in use.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glass(Option<&'static [PanelArt; PANELS]>);

impl Glass {
    /// The approved art (darkness 50).
    pub const APPROVED: Self = Self(None);

    /// Darkness `level` (rounded to its ten) from the sets made.
    #[must_use]
    pub fn at(sets: Option<&'static [[PanelArt; PANELS]; LEVELS]>, level: u8) -> Self {
        let tens = (usize::from(level.min(100)) + 5) / 10;
        match (sets, tens) {
            (Some(s), t) if t != 5 => Self(s.get(if t > 5 { t - 1 } else { t })),
            _ => Self::APPROVED,
        }
    }

    /// Panel `w` in the look (`light`).
    #[must_use]
    pub fn art(self, w: Which, light: bool) -> &'static PanelArt {
        let i = (w as usize) * 2 + usize::from(light);
        match self.0 {
            Some(set) => &set[i],
            None => source(i),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    use std::vec;

    #[test]
    fn every_level_is_the_approved_art_with_its_alpha_scaled() {
        for i in 0..PANELS {
            for c in source(i).corners {
                assert!(c.px.len() <= C, "panel {i}");
            }
        }
        assert_eq!(scale(0xEC20_3040, 50), 0xEC20_3040);
        assert_eq!(scale(0xEC20_3040, 100), 0xFF20_3040, "clamped opaque");
        assert_eq!(scale(0xEC20_3040, 0) >> 24, 0xEC / 2);
        assert_eq!(scale(0x0012_3456, 100), 0x0012_3456, "clear stays clear");

        let px: &'static mut [Argb] = Box::leak(vec![0; WORDS].into_boxed_slice());
        let imgs = Box::leak(Box::new([[NO_IMAGE; 4]; LEVELS * PANELS]));
        let arts = Box::leak(Box::new([NO_SET; LEVELS]));
        let sets = make(px, imgs, arts).expect("room enough");
        let mid = Glass::at(Some(sets), 50);
        assert!(core::ptr::eq(mid.art(Which::Panel, true), &pa::LIGHT));
        assert!(core::ptr::eq(
            Glass::at(Some(sets), 47).art(Which::Window, false),
            &pa::WINDOW_DARK
        ));
        for level in (0..=100u8).step_by(10).filter(|&l| l != 50) {
            let g = Glass::at(Some(sets), level);
            for (i, w) in [
                Which::Panel,
                Which::Pressed,
                Which::Window,
                Which::WindowPressed,
            ]
            .into_iter()
            .enumerate()
            {
                for light in [false, true] {
                    let (a, s) = (g.art(w, light), source(i * 2 + usize::from(light)));
                    assert_eq!(a.radius, s.radius);
                    assert_eq!(a.rows[32], scale(s.rows[32], level), "{level} {w:?}");
                    assert_eq!(a.side, scale(s.side, level));
                    assert_eq!(a.top, s.top.map(|c| scale(c, level)));
                    for j in 0..4 {
                        assert_eq!(a.corners[j].w, s.corners[j].w);
                        assert_eq!(a.corners[j].px.len(), s.corners[j].px.len());
                        let n = s.corners[j].px.len() / 2;
                        assert_eq!(a.corners[j].px[n], scale(s.corners[j].px[n], level));
                    }
                }
            }
        }
        // Each level its own pictures (the renderer keys them by address).
        assert!(!core::ptr::eq(
            Glass::at(Some(sets), 40).art(Which::Panel, true).corners[0],
            Glass::at(Some(sets), 60).art(Which::Panel, true).corners[0]
        ));
        // Before the sets are made, or short memory: the approved art.
        assert!(core::ptr::eq(
            Glass::at(None, 90).art(Which::Pressed, true),
            &pa::LIGHT_PRESSED
        ));
        let short: &'static mut [Argb] = Box::leak(vec![0; 10].into_boxed_slice());
        let imgs = Box::leak(Box::new([[NO_IMAGE; 4]; LEVELS * PANELS]));
        let arts = Box::leak(Box::new([NO_SET; LEVELS]));
        assert!(make(short, imgs, arts).is_none());
    }
}
