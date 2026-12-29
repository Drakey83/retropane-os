//! The glass as the user set it (O3b's darkness, R560's three sliders:
//! the shade from dark to light, the transparency, the streaks): every
//! glass panel's colours follow the settings, 50 and 50 being the
//! approved art exactly (`panel_art`, untouched).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile had no glass to tune;
//! Windows 7's Aero let the colour's intensity be dragged and its DWM
//! recomposed every window with a shader each frame; Android's blur
//! settings likewise cost GPU time every frame. The 2700G has no shader.
//! Our first darkness setting made every level's pixels once at start-up
//! (205 KB of the RAM pool for ten levels and no tint). Ours now keeps the
//! approved pixels alone: each (shade, transparency) pair, eleven steps
//! each, has its eight panels' art records pointing at the approved rows
//! and corners with a transform of a few bytes ([`rp_draw::Xf`]): the
//! fills' few colours are transformed as they are drawn, the corners once
//! when a renderer first draws them at a setting, kept by the record's
//! place. A change only picks other records: nothing is rewritten, so no
//! frame, kept draw list or uploaded picture can ever show a stale panel
//! (each pair's records have places of their own), and a frame costs the
//! same at any setting. ~50 KB of records made at start-up in well under
//! a millisecond, no pixels; all safe code.

use rp_app::system::TINT_BANDS;
use rp_draw::{PanelArt, Xf};

use crate::panel_art as pa;

/// Every glass pane there is: all of them follow the settings
/// (2026-12-12, kit os-0023; the keys, the chosen glow and the desktop's
/// tiles had been left out as: Claude's call, against the word, undone
/// here). A pane drawn anywhere is one of these, taken from
/// [`Glass::art`]; the shell's guard test refuses any other.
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
    /// A key (a button, a chip, a tile).
    Key = 4,
    /// A key under the pen.
    KeyDown = 5,
    /// The chosen key: the blue glow.
    On = 6,
}

/// The panels a set holds (each [`Which`] in the dark and light looks).
pub const PANELS: usize = 14;
/// The panels a (shade, transparency) pair's set holds: all but the chosen
/// glow, which depends on the transparency alone ([`xf_of`]: it keeps its
/// blue), so its records are kept once a transparency, not once a pair
/// (R747: 22 records where the grid held 242, ~10 KB of RAM back).
///
/// Nor are the look's own panels in it: [`Glass::art`] has drawn them in the
/// window's glass since kit os-0019 (one glass everywhere), so four records
/// of every twelve were made and never read, 25 KB of RAM (R747).
pub const SET: usize = PANELS - 2 - NEVER;
/// The records before a set's first ([`Which::Panel`], [`Which::Pressed`]).
const NEVER: usize = 4;
/// Each slider's steps (0, 10, ..., 100).
pub const STEPS: usize = 11;
/// The sets made: every (shade, transparency) pair.
pub const GRID: usize = STEPS * STEPS;

/// The approved art of panel `i`: each [`Which`] twice, dark then light.
#[must_use]
pub fn source(i: usize) -> &'static PanelArt {
    match i {
        0 => &pa::DARK,
        1 => &pa::LIGHT,
        2 => &pa::DARK_PRESSED,
        3 => &pa::LIGHT_PRESSED,
        4 => &pa::WINDOW_DARK,
        5 => &pa::WINDOW_LIGHT,
        6 => &pa::WINDOW_DARK_PRESSED,
        7 => &pa::WINDOW_LIGHT_PRESSED,
        8 => &pa::KEY,
        9 => &pa::KEY_LIGHT,
        10 => &pa::KEY_DOWN,
        11 => &pa::KEY_LIGHT_DOWN,
        _ => &pa::ON,
    }
}

/// Panel `i`'s transform at the settings: a pane's and a key's are [`xf`]
/// (one glass, finding 38: a key stands out of its pane by its rim, and by
/// being glass over glass); the chosen glow takes the transparency and keeps
/// its blue (the accent says chosen in every shade).
#[must_use]
pub fn xf_of(i: usize, tint: u8, level: u8) -> Xf {
    let x = xf(tint, level, i % 2 == 1);
    match i {
        0..=11 => x,
        _ => Xf {
            share: 0,
            toward: 0,
            ..x
        },
    }
}

/// The transform of shade `tint` and transparency `level` (each 0-100,
/// 50 the approved art) in the `light` look: below 50 the colours move
/// toward the look's darker band end, above it toward the lighter
/// ([`TINT_BANDS`]: each end keeps the look's words at 7:1 on the glass's
/// own colour).
#[must_use]
pub fn xf(tint: u8, level: u8, light: bool) -> Xf {
    let (low, high) = TINT_BANDS[usize::from(light)];
    let t = u32::from(tint.min(100));
    let (toward, share) = if t < 50 {
        (low, (50 - t) * 255 / 50)
    } else {
        (high, (t - 50) * 255 / 50)
    };
    Xf {
        level: level.min(100),
        share: share as u8,
        toward: if share == 0 { 0 } else { toward },
    }
}

/// A picture's darkest and lightest spots before one is loaded: mid grey,
/// which no glass has to be thickened for.
pub const NO_SHADES: (u8, u8) = (0x80, 0x80);

/// sRGB `v` (0-255) as light, 0 to about 65,536 (a cubic within 1% of the
/// standard's curve: no float on this CPU).
const fn light_of(v: u32) -> u32 {
    let x = v * 257;
    (((((((x * 20_009) >> 16) + 44_707) * x) >> 16) + 821) * x) >> 16
}

/// How light `c` is, as [`light_of`].
fn luminance(c: rp_draw::Argb) -> u32 {
    (light_of(c >> 16 & 255) * 54 + light_of(c >> 8 & 255) * 183 + light_of(c & 255) * 19) >> 8
}

/// R901 (the pick, 2026-12-25): the transparency drawn for the `level` set
/// (each in tens), just enough glass that the look's words read at 4.5:1
/// (WCAG AA) over a picture whose darkest and lightest spots are `shades`.
/// Never under what is set, and at the approved 50 and 50 never anything
/// more, whatever the picture.
///
/// Iterate, don't imitate (rule 0): Vista blurred a white glow behind every
/// title on its glass, Android lays a scrim over every picture and iOS
/// turns a whole bar's ink, all of them always. Ours knows the picture (its
/// load finds the two spots) and the glass, so it works out once, when a
/// picture, a shade or the slider changes, how much is needed: a frame pays
/// nothing, and a picture that needs none keeps the glass as clear as set.
/// One rule for a pane's middle row matches what every word measured at
/// each shade, level and grey (the contrast test's table, 2026-12-25).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn enough(tint: u8, level: u8, light: bool, shades: (u8, u8)) -> u8 {
    // The look's second line, the hardest to read; the dark look's glass is
    // lit by its streaks over the darkest picture too.
    let (ink, wall) = if light {
        (0x06_0503, shades.0)
    } else {
        (0xE4_EBF1, shades.1.max(0x80))
    };
    let (ink, wall) = (luminance(ink), u32::from(wall));
    let row = source(4 + usize::from(light)).rows[32];
    let tint = (step(tint) * 10) as u8;
    let mut level = (step(level) * 10) as u8;
    while level < 100 {
        let c = xf(tint, level, light).apply(row);
        let a = c >> 24;
        let on = |s: u32| ((c >> s & 255) * a + wall * (255 - a)) / 255;
        let under = luminance(on(16) << 16 | on(8) << 8 | on(0));
        // (0.05 of white is 3,277)
        let (hi, lo) = (ink.max(under) + 3_277, ink.min(under) + 3_277);
        // 4.7:1: a word stands on rows a little harder than the middle one
        if hi * 10 >= lo * 47 {
            break;
        }
        level += 10;
    }
    level
}

const EMPTY: rp_draw::Image = rp_draw::Image {
    w: 0,
    h: 0,
    px: &[],
};

/// An empty panel (the sets' places before [`make`] fills them).
pub const NO_ART: PanelArt = PanelArt {
    radius: 0,
    rows: &[0; 64],
    top: [0; 2],
    bottom: [0; 2],
    side: 0,
    corners: [&EMPTY; 4],
    frost: false,
    xf: Xf::NONE,
};

/// A set's places before [`make`] fills them.
pub const NO_SET: [PanelArt; SET] = [NO_ART; SET];
/// A transparency's glows before [`make`] fills them.
pub const NO_GLOW: [PanelArt; 2] = [NO_ART; 2];
/// Every transparency's glows before [`make`] fills them.
pub const NO_GLOWS: [[PanelArt; 2]; STEPS] = [NO_GLOW; STEPS];

/// The step (0-10) of a setting (0-100), to the nearest ten.
fn step(v: u8) -> usize {
    (usize::from(v.min(100)) + 5) / 10
}

/// Every pair's records' places: made in place ([`Grid::new_in`]), never
/// on the stack.
pub struct Grid {
    /// Each (shade, transparency) pair's set, shade-major.
    pub sets: [[PanelArt; SET]; GRID],
    /// The chosen glow at each transparency (dark, light).
    pub glows: [[PanelArt; 2]; STEPS],
}

impl Grid {
    /// Empty places, written straight into `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Grid {
            sets: @each NO_SET,
            glows: @each NO_GLOW,
        })
    }
}

/// Every pair's set, made once into `grid` (their places, overwritten).
#[must_use]
pub fn make(grid: &'static mut Grid) -> &'static Grid {
    let made = |i: usize, tint: u8, level: u8| {
        let src = source(i);
        PanelArt {
            radius: src.radius,
            rows: src.rows,
            top: src.top,
            bottom: src.bottom,
            side: src.side,
            corners: src.corners,
            frost: src.frost,
            xf: xf_of(i, tint, level),
        }
    };
    for (k, set) in grid.sets.iter_mut().enumerate() {
        let (tint, level) = ((k / STEPS * 10) as u8, (k % STEPS * 10) as u8);
        for (i, art) in set.iter_mut().enumerate() {
            *art = made(NEVER + i, tint, level);
        }
    }
    // the glow's transform ignores the shade: made at shade 50
    for (l, pair) in grid.glows.iter_mut().enumerate() {
        for (light, art) in pair.iter_mut().enumerate() {
            *art = made(PANELS - 2 + light, 50, (l * 10) as u8);
        }
    }
    grid
}

/// The glass to draw: each look's pair's set (dark, light), or the
/// approved art (50 and 50, and before [`make`] ran). Each look has its
/// own shade (2026-12-06), so its panels come from the set of its own
/// shade; a set holds both looks' panels, so two shades cost no more
/// records. Copied freely; the shell keeps the one in use.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glass([Option<(&'static [PanelArt; SET], &'static [PanelArt; 2])>; 2]);

impl Glass {
    /// The approved art (shade 50, transparency 50).
    pub const APPROVED: Self = Self([None; 2]);

    /// Each look's shade `tints` (dark, light) and the transparency
    /// `level` (each rounded to its ten) from the sets made, thickened in
    /// each look as the picture's `shades` need ([`enough`]).
    #[must_use]
    pub fn over(grid: Option<&'static Grid>, tints: [u8; 2], level: u8, shades: (u8, u8)) -> Self {
        let mut light = false;
        Self(tints.map(|tint| {
            let level = enough(tint, level, core::mem::replace(&mut light, true), shades);
            match (grid, step(tint), step(level)) {
                (_, 5, 5) | (None, ..) => None,
                (Some(g), t, l) => Some((g.sets.get(t * STEPS + l)?, g.glows.get(l)?)),
            }
        }))
    }

    /// Whether the look (`light`) is drawn in the approved art itself.
    #[must_use]
    pub const fn approved(self, light: bool) -> bool {
        self.0[light as usize].is_none()
    }

    /// Panel `w` in the look (`light`). One glass everywhere (2026-12-11,
    /// on kit os-0019's mock-ups): the look's panels (Today, the bars, the
    /// shade, the menus) are drawn in the apps' window glass, Aero's thin
    /// glass, so no screen's glass differs from another's. `Which::Panel`
    /// and `Which::Pressed` remain as the callers' words for where a panel
    /// is, not a second glass.
    #[must_use]
    pub fn art(self, w: Which, light: bool) -> &'static PanelArt {
        let w = match w {
            Which::Panel | Which::Window => Which::Window,
            Which::Pressed | Which::WindowPressed => Which::WindowPressed,
            w => w,
        };
        let i = (w as usize) * 2 + usize::from(light);
        match self.0[usize::from(light)] {
            Some((_, glows)) if i >= PANELS - 2 => &glows[i + 2 - PANELS],
            Some((set, _)) => &set[i - NEVER],
            None => source(i),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;

    /// The glass as set, over a picture that asks nothing more of it.
    fn at(grid: Option<&'static Grid>, tints: [u8; 2], level: u8) -> Glass {
        Glass(tints.map(|t| match (grid, step(t), step(level)) {
            (_, 5, 5) | (None, ..) => None,
            (Some(g), t, l) => Some((&g.sets[t * STEPS + l], &g.glows[l])),
        }))
    }

    /// R901: the approved glass is never touched, whatever the picture; a
    /// clear one is thickened only over a picture that fights the look, and
    /// more for a harder one; more than was set is never taken away.
    #[test]
    fn the_glass_is_thickened_just_enough() {
        for g in 0..=255u8 {
            for light in [false, true] {
                assert_eq!(enough(50, 50, light, (g, g)), 50, "{g} {light}");
            }
        }
        let clear = |light, g| enough(50, 0, light, (g, g));
        assert_eq!(
            [0, 64, 128, 192, 255].map(|g| clear(false, g)),
            [0, 0, 0, 30, 50]
        );
        assert_eq!(
            [0, 64, 128, 192, 255].map(|g| clear(true, g)),
            [50, 20, 0, 0, 0]
        );
        assert_eq!(
            enough(50, 0, false, (0, 255)),
            50,
            "its lightest spot counts"
        );
        assert_eq!(enough(50, 80, false, (255, 255)), 80);
        assert_eq!(enough(100, 50, false, (255, 255)), 90);
        assert_eq!(enough(100, 100, false, (255, 255)), 100);
    }

    #[test]
    fn every_pair_is_the_approved_art_with_its_transform() {
        let grid = Box::leak(Box::new(Grid {
            sets: [NO_SET; GRID],
            glows: NO_GLOWS,
        }));
        let sets = make(grid);
        // 50 and 50 (and anything rounding to them): the approved art.
        for (t, l) in [(50, 50), (47, 54)] {
            assert!(core::ptr::eq(
                at(Some(sets), [t, t], l).art(Which::Panel, true),
                &pa::WINDOW_LIGHT
            ));
        }
        assert!(core::ptr::eq(
            at(None, [90, 90], 10).art(Which::Pressed, true),
            &pa::WINDOW_LIGHT_PRESSED
        ));
        // Each look its own shade: the dark look's panels from the dark
        // shade's set, the light look's from the light shade's.
        let g = at(Some(sets), [20, 80], 50);
        assert_eq!(g.art(Which::Panel, false).xf, xf(20, 50, false));
        assert_eq!(g.art(Which::Panel, true).xf, xf(80, 50, true));
        let g = at(Some(sets), [50, 80], 50);
        assert!(core::ptr::eq(g.art(Which::Window, false), &pa::WINDOW_DARK));
        assert_eq!(g.art(Which::Window, true).xf, xf(80, 50, true));
        for tint in (0..=100u8).step_by(10) {
            for level in (0..=100u8).step_by(10) {
                let g = at(Some(sets), [tint, tint], level);
                for (i, w) in [
                    Which::Panel,
                    Which::Pressed,
                    Which::Window,
                    Which::WindowPressed,
                ]
                .into_iter()
                .enumerate()
                {
                    // One glass: the look's panels are the window's.
                    let i = i % 2 + 2;
                    for light in [false, true] {
                        let (a, s) = (g.art(w, light), source(i * 2 + usize::from(light)));
                        // The approved pixels, shared.
                        assert!(core::ptr::eq(a.rows, s.rows));
                        assert!(core::ptr::eq(a.corners[0], s.corners[0]));
                        assert_eq!(a.radius, s.radius);
                        assert_eq!(a.xf, xf(tint, level, light), "{tint} {level} {w:?}");
                        assert_eq!(a.xf.is_none(), tint == 50 && level == 50);
                    }
                }
            }
        }
        // The keys and the chosen glow follow too (kit os-0023: all of
        // them): a key as its pane, the glow its own blue.
        for light in [false, true] {
            let g = at(Some(sets), [0, 0], 20);
            let (pane, key, down, on) = (
                g.art(Which::Window, light),
                g.art(Which::Key, light),
                g.art(Which::KeyDown, light),
                g.art(Which::On, light),
            );
            assert_eq!(key.xf.level, 20);
            assert_eq!(down.xf.level, 20);
            assert_eq!(on.xf.level, 20);
            assert_eq!(key.xf.share, pane.xf.share);
            assert_eq!(key.xf.toward, pane.xf.toward);
            assert_eq!(on.xf.share, 0, "the glow keeps its blue");
            assert!(core::ptr::eq(on.rows, pa::ON.rows));
            let src = if light { &pa::KEY_LIGHT } else { &pa::KEY };
            assert!(core::ptr::eq(key.rows, src.rows));
            // and at the approved settings they are the approved art
            let g = at(Some(sets), [50, 50], 50);
            assert!(core::ptr::eq(g.art(Which::Key, light), src));
            assert!(core::ptr::eq(g.art(Which::On, light), &pa::ON));
        }
        // The glow is one record a transparency, whatever the shade (R747):
        // the same transform, so the same place is right for the renderers.
        assert!(core::ptr::eq(
            at(Some(sets), [10, 10], 30).art(Which::On, true),
            at(Some(sets), [90, 90], 30).art(Which::On, true)
        ));
        // Every record made is one some pane is drawn with (R747).
        for (k, set) in sets.sets.iter().enumerate() {
            let (t, l) = ((k / STEPS * 10) as u8, (k % STEPS * 10) as u8);
            if (t, l) == (50, 50) {
                continue;
            }
            let g = at(Some(sets), [t, t], l);
            for art in set {
                assert!(
                    [
                        Which::Window,
                        Which::WindowPressed,
                        Which::Key,
                        Which::KeyDown
                    ]
                    .iter()
                    .any(|&w| [false, true]
                        .iter()
                        .any(|&v| core::ptr::eq(g.art(w, v), art))),
                    "made and never drawn: {t} {l}"
                );
            }
        }
        // Each pair its own records (the renderers key corners by place).
        assert!(!core::ptr::eq(
            at(Some(sets), [40, 40], 50).art(Which::Panel, true),
            at(Some(sets), [60, 60], 50).art(Which::Panel, true)
        ));
    }

    #[test]
    fn the_transparency_is_the_old_darkness_and_the_shade_reaches_its_band_ends() {
        // The alpha as the darkness setting scaled it (O3b).
        let c = 0xEC20_3040;
        assert_eq!(xf(50, 50, false).apply(c), c);
        assert_eq!(xf(50, 100, false).apply(c) >> 24, 0xFF, "clamped opaque");
        assert_eq!(xf(50, 0, false).apply(c) >> 24, 0xEC / 2);
        assert_eq!(
            xf(0, 0, true).apply(0x0012_3456),
            0x0012_3456,
            "clear stays clear"
        );
        // The ends: every colour at the band's end, alpha kept.
        for light in [false, true] {
            let (low, high) = TINT_BANDS[usize::from(light)];
            assert_eq!(xf(0, 50, light).apply(c), 0xEC00_0000 | low);
            assert_eq!(xf(100, 50, light).apply(c), 0xEC00_0000 | high);
        }
        // Halfway is halfway.
        let mid = xf(25, 50, false).apply(0xFF80_8080) & 0xFF;
        assert!((0x3F..=0x41).contains(&mid), "{mid:#x}");
    }
}
