//! The glass panels: every box on every screen, in both looks (the owner's
//! pick, 2026-11-01: design B, "B but make the white closer to the grey
//! from this picture", then "looks good"; the mock-ups are
//! docs/design/mockups/glass-b-grey-*.png). Frosted grey glass in the light
//! look, frosted dark glass in the dark, 96% and 90% opaque, rounded
//! corners, a crisp bright rim, a sheen at the top.
//!
//! Iterate (rule 0): the web draws glass with a CSS backdrop, an inset box
//! shadow and a gradient, composited per pixel each frame by a GPU; Windows
//! Mobile drew flat boxes. The X51v's 2D engine has no shader, so the
//! panel is computed once off the device (`tools/shell-assets/panel_art.py`,
//! a supersampled signed distance to a rounded rectangle, the mock-up's own
//! model) into [`rp_draw::PanelArt`]: a colour per row, the rim's rows and
//! columns, four 12 x 12 corner images. The engine draws a box of any size
//! from it with a blended fill per run of like rows and four small images:
//! the mock-up's look, nothing computed per frame.

use rp_draw::{Argb, Cmd, Frame, PanelArt, Rect};

use crate::glass::{Glass, Which};

/// The panel art for the look (`light` the light look), at the glass's
/// darkness `g` (O3b; [`Glass::APPROVED`] is the owner's pick itself).
#[must_use]
pub fn art(g: Glass, light: bool) -> &'static PanelArt {
    g.art(Which::Panel, light)
}

/// Whether `c` is the panels' own body colour at any darkness (the light
/// look keeps it): the colour without its alpha, which the darkness sets.
#[must_use]
pub fn is_panel(c: Argb) -> bool {
    let g = Glass::APPROVED;
    c >> 24 != 0
        && [
            art(g, true),
            pressed(g, true),
            window(g, true),
            window_pressed(g, true),
        ]
        .iter()
        .any(|a| a.rows[32] & 0x00FF_FFFF == c & 0x00FF_FFFF)
}

/// Draws box `r` as the window's glass in the look ([`window`]).
pub fn draw_window(f: &mut Frame, r: Rect, g: Glass, light: bool) {
    let art = window(g, light);
    draw_art(f, r, art, art.xf.apply(art.rows[32]));
}

/// Draws box `r` as the window's glass under the pen.
pub fn draw_window_pressed(f: &mut Frame, r: Rect, g: Glass, light: bool) {
    let art = window_pressed(g, light);
    draw_art(f, r, art, art.xf.apply(art.rows[32]));
}

/// Draws `r` as a sheet of glass over whatever is up (a drop-down, a
/// banner, a card): what is under it, another card's glass too, never shows
/// through ([`rp_draw::ground`]).
pub fn draw_sheet(f: &mut Frame, r: Rect, g: Glass, light: bool) {
    f.push(Cmd::Tint {
        r: rp_draw::ground(r, art(g, light)),
        color: crate::APP_TITLE_LEFT,
    });
    draw(f, r, g, light);
}

/// Draws box `r` as glass in the look.
pub fn draw(f: &mut Frame, r: Rect, g: Glass, light: bool) {
    let art = art(g, light);
    draw_art(f, r, art, art.xf.apply(art.rows[32]));
}

/// The glass of a card inside an app's own window, over its backdrop
/// (design-language.md version 3): Aero's thin glass, not the wallpaper's
/// near-opaque one.
#[must_use]
pub fn window(g: Glass, light: bool) -> &'static PanelArt {
    g.art(Which::Window, light)
}

/// [`window`]'s glass under the pen.
#[must_use]
pub fn window_pressed(g: Glass, light: bool) -> &'static PanelArt {
    g.art(Which::WindowPressed, light)
}

/// The pressed glass for the look: the same panel a shade darker (the
/// weather card under the pen).
#[must_use]
pub fn pressed(g: Glass, light: bool) -> &'static PanelArt {
    g.art(Which::Pressed, light)
}

/// Draws box `r` as pressed glass in the look: a dark fill over the card
/// replaced its glass, words and picture (a fill sets its pixels), the
/// card gone for the press (the owner's video, 2026-11-01).
pub fn draw_pressed(f: &mut Frame, r: Rect, g: Glass, light: bool) {
    let art = pressed(g, light);
    draw_art(f, r, art, art.xf.apply(art.rows[32]));
}

fn draw_art(f: &mut Frame, r: Rect, art: &'static PanelArt, flat: Argb) {
    let k = 2 * art.radius + 2;
    if r.w < k || r.h < k {
        // too small for the art's corners: its flat colour laid over what
        // is drawn, as the art itself is (a translucent Fill would set the
        // wallpaper under it, R755)
        f.push(Cmd::Tint { r, color: flat });
        return;
    }
    f.push(Cmd::Panel {
        r,
        art,
        cut: 0,
        left: 0,
    });
}

/// A key's glass at the settings (a button, a chip, a tile).
#[must_use]
pub fn key(g: Glass, light: bool) -> &'static PanelArt {
    g.art(Which::Key, light)
}

/// A key's glass under the pen.
#[must_use]
pub fn key_down(g: Glass, light: bool) -> &'static PanelArt {
    g.art(Which::KeyDown, light)
}

/// The chosen key's glass: the blue glow.
#[must_use]
pub fn on(g: Glass, light: bool) -> &'static PanelArt {
    g.art(Which::On, light)
}

/// A bar's glass (the title bar and the soft keys over the wallpaper): the
/// pane's own colour at the settings, edge to edge with no corners.
#[must_use]
pub fn bar(g: Glass, light: bool) -> Argb {
    let art = window(g, light);
    art.xf.apply(art.rows[32])
}

#[cfg(test)]
mod tests {
    /// WCAG's contrast of two opaque colours.
    fn contrast(a: u32, b: u32) -> f64 {
        let lum = |c: u32| {
            let ch = |s: u32| {
                let v = f64::from((c >> s) & 255) / 255.0;
                if v <= 0.039_28 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
        };
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// R1140 (the owner, 2026-12-25, a search field on kit 19: "completely
    /// unreadable"): the chosen key's glass is every app's lit tab, row and
    /// field, and the words check never opened an app. Its own rows hold it
    /// for all of them: white and the paler second line, wherever a word
    /// stands on a key.
    #[test]
    fn the_chosen_keys_words_read() {
        let rows = super::super::panel_art::ON.rows;
        for (k, &row) in rows.iter().enumerate().take(54).skip(11) {
            for ink in [0xF0_F2F4, 0xCC_D3DA] {
                // over the brightest wallpaper there is, at the art's own
                // transparency
                let a = row >> 24;
                let over = |s: u32| (((row >> s) & 255) * a + 255 * (255 - a)) / 255;
                let under = over(16) << 16 | over(8) << 8 | over(0);
                let c = contrast(ink, under);
                assert!(c >= 4.5, "row {k}: {ink:06X} on {under:06X} reads {c:.2}:1");
            }
        }
    }
}
