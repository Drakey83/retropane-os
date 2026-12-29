//! Whether a screen's words can be read, measured on its own pixels: every
//! word a frame draws against what the frame really draws behind it (host
//! only: the checks' eye, never in an image).
//!
//! Iterate (rule 0): an accessibility checker compares two colors a
//! designer wrote down; a word here lies on glass over a backdrop over a
//! streak, in colors no table holds. So the frame is drawn without its
//! words by the CPU renderer, and each word is held to WCAG's contrast on
//! the pixels that touch its strokes. One copy, for the shell's screens
//! (its tests) and every app's pages (xtask's).

extern crate std;

use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

use rp_draw::{Argb, Cmd, Font, Frame, Rect, Renderer};

use crate::layer::{Layer, PlaneFormat};
use crate::render::CpuRenderer;

const W: u16 = 480;
const H: u16 = 640;

/// A word as it reads.
#[derive(Clone, Debug)]
pub struct Word {
    /// What it says.
    pub text: String,
    /// Where: its pen's start and its baseline.
    pub at: (u16, u16),
    /// Its color.
    pub color: Argb,
    /// Its contrast, WCAG's (1 to 21): nine in ten of the pixels at its
    /// strokes give this or better.
    pub contrast: f64,
    /// What WCAG AA wants of its size (4.5; 3 for large type).
    pub need: f64,
    /// The pixel behind it that gives [`Self::contrast`], and the
    /// wallpaper it was tried over.
    pub under: (Argb, Argb),
}

impl Word {
    /// Whether it falls short.
    #[must_use]
    pub fn faint(&self) -> bool {
        self.contrast < self.need
    }

    /// Said for a test.
    #[must_use]
    pub fn said(&self) -> String {
        format!(
            "{:?} {:08X} at {:?}: {:.2}:1, {}:1 wanted (on {:08X}, wall {:08X})",
            self.text, self.color, self.at, self.contrast, self.need, self.under.0, self.under.1
        )
    }
}

/// Any wallpaper: the black one and the white one.
pub const ANY_WALL: [Argb; 2] = [0xFF00_0000, 0xFFFF_FFFF];

/// Every word of `g` that shows and `is_word` says is one (a sky drawn as
/// glyphs and a word's shadow aren't). `pics` the pictures the frame draws
/// from, `backdrop` its window's painted backdrop where the frame draws on
/// one, `walls` the two extremes of what lies under all of it at a pixel
/// ([`ANY_WALL`]); a word on the picture `own` is left out (a chart's
/// labels on its own line). `ring`: a dark word's white glow counts as what
/// lies behind it. It lifts the number and not the word: the eye mixes the
/// ring with a thin stroke to grey (R1010 and kit 20), so a check of dark
/// words that must read says `false`.
#[must_use]
pub fn words(
    g: &Frame,
    pics: Option<&rp_draw::pics::Pics<'static>>,
    backdrop: Option<&[u16]>,
    walls: &dyn Fn(u16, u16) -> [Argb; 2],
    own: Option<rp_draw::pics::Pic>,
    is_word: &dyn Fn(&Font, Argb) -> bool,
    ring: bool,
) -> Vec<Word> {
    let (bare, glows) = wordless(g, backdrop.is_some(), ring);
    let (w, h) = (u32::from(W), u32::from(H));
    let mut px = vec![0; (w * h) as usize];
    let mut plane = vec![0u8; (w * h * 4) as usize];
    let mut r = CpuRenderer::new(
        Layer::new(&mut px, w, h, w as usize).unwrap(),
        &mut plane,
        w as usize * 4,
        PlaneFormat::Argb8888,
    );
    if let Some(p) = pics {
        r.set_pics(p);
    }
    r.set_floor_picture(backdrop);
    r.draw(&bare);
    let mut plane: Vec<Argb> = r
        .plane()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| u32::from_le_bytes(*p))
        .collect();
    glow(&mut plane, &glows);
    let behind = |x: u16, y: u16| {
        let p = plane[usize::from(y) * usize::from(W) + usize::from(x)];
        walls(x, y).map(|wall| (over_rgb(p, wall), wall))
    };
    held(g, own, is_word, &behind)
}

/// The words of a frame that lies on the wallpaper, held as [`words`]
/// holds them, on the pixels the 2D engine itself makes of it: `draw`
/// gives the screen (480 x 640) for the frame without its words over a
/// wallpaper of one color. Glass there shows the wallpaper's lit blur and
/// a key on a sheet the sheet, neither of which the CPU renderer has
/// (R1173: it read the shade's DARK as 3.9:1 over black, where the
/// engine's own picture gives 6.3).
#[must_use]
pub fn words_over(
    g: &Frame,
    draw: &mut dyn FnMut(&Frame, Argb) -> Vec<Argb>,
    own: Option<rp_draw::pics::Pic>,
    is_word: &dyn Fn(&Font, Argb) -> bool,
    ring: bool,
) -> Vec<Word> {
    let (bare, glows) = wordless(g, false, ring);
    let seen = ANY_WALL.map(|wall| {
        let mut px = draw(&bare, wall);
        glow(&mut px, &glows);
        (px, wall)
    });
    let behind = |x: u16, y: u16| {
        let i = usize::from(y) * usize::from(W) + usize::from(x);
        [0, 1].map(|k: usize| (seen[k].0[i], seen[k].1))
    };
    held(g, own, is_word, &behind)
}

/// A word's glow, a pixel at a time: where, its color, its clip.
type Glow = (Rect, Argb, Rect);

/// The glows blended on a picture of the screen.
fn glow(px: &mut [Argb], glows: &[Glow]) {
    for &(gr, gc, clip) in glows {
        let t = gr.intersect(&clip).intersect(&Rect::new(0, 0, W, H));
        for yy in t.y..t.y + t.h {
            for xx in t.x..t.x + t.w {
                let p = &mut px[usize::from(yy) * usize::from(W) + usize::from(xx)];
                *p = crate::layer::over(gc, *p);
            }
        }
    }
}

/// `g` without its words, all of it to draw, and the words' glows.
fn wordless(g: &Frame, on_picture: bool, ring: bool) -> (Frame, Vec<Glow>) {
    // The same frame without its words: what lies behind each (a
    // glowing word's glow blended on after, as the renderers blend
    // it with the word: as commands, nine a word, they overran the
    // frame's room).
    let mut bare = Frame::new();
    bare.set_floor(g.floor());
    bare.set_floor_picture(on_picture);
    bare.set_streak_look(g.streak_look());
    let mut glows: Vec<Glow> = Vec::new();
    // the clips kept (R697: without them a band cut at the top
    // bar's edge was drawn whole over the bar's words)
    let mut bare_clip = rp_draw::NO_CLIP;
    for (i, (c, clip)) in g.cmds_clipped().enumerate() {
        if clip != bare_clip && !matches!(*c, Cmd::Text { .. }) {
            bare.push(Cmd::Clip { r: clip });
            bare_clip = clip;
        }
        match *c {
            Cmd::Text {
                x,
                baseline,
                font,
                color,
                text,
            } => {
                // the glow: each glyph's glow mask (R722), pixel
                // by pixel, as the renderers draw it
                let t = g.text_of(text);
                // (a dark word straight on the wallpaper has its glow alone
                // to stand on, as every light one has: it counts there)
                let b = c.bounds(g).intersect(&clip);
                let (mx, my) = (b.x + b.w / 2, b.y + b.h / 2);
                let has = |r: Rect| mx >= r.x && mx < r.right() && my >= r.y && my < r.bottom();
                let on_wall = || {
                    !g.cmds_clipped().take(i).any(|(d, dc)| match *d {
                        Cmd::Panel { r, .. } => has(r.intersect(&dc)),
                        Cmd::Fill { r, color } | Cmd::Tint { r, color } => {
                            color >> 24 >= 0x80 && has(r.intersect(&dc))
                        }
                        Cmd::HGradient { r, left, right } => {
                            (left >> 24).min(right >> 24) >= 0x80 && has(r.intersect(&dc))
                        }
                        _ => false,
                    })
                };
                if let Some(gc) = rp_draw::glow_ring(font, color, t)
                    && (ring || rp_draw::glows_dark(color) || (!on_picture && on_wall()))
                {
                    // (what a sheet laid over the word since hides with it)
                    let over: Vec<Rect> = g
                        .cmds_clipped()
                        .skip(i + 1)
                        .filter_map(|(d, dc)| match *d {
                            Cmd::Panel { r, .. } => Some(r.intersect(&dc)),
                            _ => None,
                        })
                        .collect();
                    let pad = i32::from(rp_draw::GLOW_PAD);
                    let mut pen = i32::from(x);
                    for &ch in t {
                        let Some(gl) = font.glyph(ch) else { continue };
                        let gx = pen + i32::from(gl.left) - pad;
                        let gy = i32::from(baseline) - i32::from(gl.top) - pad;
                        pen += i32::from(gl.advance);
                        let gw = usize::from(gl.w) + 2 * pad as usize;
                        let mut row = [0u8; 256];
                        let mut yy = 0;
                        while gl.glow_row(yy, &mut row) {
                            for (xx, &cv) in row[..gw].iter().enumerate() {
                                let (px, py) = (gx + xx as i32, gy + yy as i32);
                                let hid = |r: &Rect| {
                                    px >= i32::from(r.x)
                                        && px < i32::from(r.right())
                                        && py >= i32::from(r.y)
                                        && py < i32::from(r.bottom())
                                };
                                if cv == 0 || px < 0 || py < 0 || over.iter().any(hid) {
                                    continue;
                                }
                                let a = (gc >> 24) * u32::from(cv) / 255;
                                glows.push((
                                    Rect::new(px as u16, py as u16, 1, 1),
                                    a << 24 | (gc & 0x00FF_FFFF),
                                    clip,
                                ));
                            }
                            yy += 1;
                        }
                    }
                }
            }
            c => bare.push(c),
        }
    }
    assert!(!bare.overflowed());
    bare.damage(Rect::new(0, 0, W, H));
    (bare, glows)
}

/// Each word of `g` held to the pixels that touch its strokes: `behind`
/// gives a pixel's two extremes, each with the wallpaper it is over.
fn held(
    g: &Frame,
    own: Option<rp_draw::pics::Pic>,
    is_word: &dyn Fn(&Font, Argb) -> bool,
    behind: &dyn Fn(u16, u16) -> [(Argb, Argb); 2],
) -> Vec<Word> {
    let mut out = Vec::new();
    let all: Vec<(Cmd, Rect)> = g.cmds_clipped().map(|(c, cl)| (*c, cl)).collect();
    for (i, &(ref c, clip)) in all.iter().enumerate() {
        let Cmd::Text {
            x,
            baseline,
            font,
            color,
            text,
        } = *c
        else {
            continue;
        };
        if !is_word(font, color) {
            continue;
        }
        let t = g.text_of(text);
        let Some((l, rt, top, bot)) = font.ink(t) else {
            continue;
        };
        let (x0, y0) = (i32::from(x) + l, i32::from(baseline) + top);
        let (x1, y1) = (i32::from(x) + rt, i32::from(baseline) + bot);
        let x0 = x0.max(i32::from(clip.x)).max(0);
        let y0 = y0.max(i32::from(clip.y)).max(0);
        let x1 = x1.min(i32::from(clip.x + clip.w)).min(i32::from(W));
        let y1 = y1.min(i32::from(clip.y + clip.h)).min(i32::from(H));
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        // (a word moving off the screen's side, a sliver of a letter left)
        if x1 - x0 < 6 && x1 - x0 < rt - l {
            continue;
        }
        let bx = Rect::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16);
        // A word a later panel or fill lies over (the Start menu
        // over Today's quick row) isn't what the screen shows; a
        // label Hourly's graph puts on its own line is the graph's
        // design (the user's), not a word on a background.
        let hidden = all[i + 1..].iter().any(|(d, dc)| match *d {
            Cmd::Panel { r, .. } => !r.intersect(dc).intersect(&bx).is_empty(),
            Cmd::Fill { r, color }
            | Cmd::Tint { r, color }
            | Cmd::HGradient { r, left: color, .. } => {
                // (0x50: the dim laid over a page under a sheet or a menu)
                color >> 24 >= 0x50 && r.intersect(dc).intersect(&bx) == bx
            }
            // (a row on its way out of a list, fading with all on it)
            Cmd::Fade { r, .. } => !r.intersect(dc).intersect(&bx).is_empty(),
            _ => false,
        });
        // (a label over a picture that is its own ground)
        let on_own = all[..i].iter().any(|(d, _)| {
            matches!(*d, Cmd::Pic { pic, .. } if Some(pic) == own)
                && !d.bounds(g).intersect(&bx).is_empty()
        });
        if hidden || on_own {
            continue;
        }
        let need = if font.line >= 24 { 3.0 } else { 4.5 };
        // The background a reader sees the word against: the
        // pixels touching its strokes (within 1 px, diagonals too;
        // not ink), the edge WCAG's contrast is about, where the
        // shadow is darkest (it fades over 3 px, R722); the word's whole box held
        // its glow to a box (R722, kit os-0021).
        let mut inked = vec![false; W as usize * H as usize];
        let mut pen = i32::from(x);
        for &ch in t {
            let Some(gl) = font.glyph(ch) else { continue };
            let gx = pen + i32::from(gl.left);
            let gy = i32::from(baseline) - i32::from(gl.top);
            pen += i32::from(gl.advance);
            let mut row = [0u8; 256];
            for yy in 0..usize::from(gl.h) {
                if !glyph_row(gl, yy, &mut row) {
                    break;
                }
                for (xx, &cv) in row[..usize::from(gl.w)].iter().enumerate() {
                    let (px, py) = (gx + xx as i32, gy + yy as i32);
                    if cv >= 0x80 && px >= 0 && py >= 0 && px < i32::from(W) && py < i32::from(H) {
                        inked[py as usize * W as usize + px as usize] = true;
                    }
                }
            }
        }
        let ink_at = |xx: i32, yy: i32| {
            xx >= 0
                && yy >= 0
                && xx < i32::from(W)
                && yy < i32::from(H)
                && inked[yy as usize * W as usize + xx as usize]
        };
        let mut ks: Vec<(f64, Argb, Argb)> = Vec::new();
        for yy in (y0 - 2).max(0)..(y1 + 2).min(i32::from(H)) {
            for xx in (x0 - 2).max(0)..(x1 + 2).min(i32::from(W)) {
                if xx < i32::from(clip.x)
                    || yy < i32::from(clip.y)
                    || xx >= i32::from(clip.x + clip.w)
                    || yy >= i32::from(clip.y + clip.h)
                    || ink_at(xx, yy)
                    || !rp_draw::GLOW_RING
                        .iter()
                        .filter(|&&(dx, dy, _)| dx * dx + dy * dy <= 2)
                        .any(|&(dx, dy, _)| ink_at(xx - i32::from(dx), yy - i32::from(dy)))
                {
                    continue;
                }
                let two = behind(xx as u16, yy as u16);
                let over = two.map(|(u, _)| luminance(over_rgb(color, u)) > luminance(u));
                for (under, wall) in two {
                    // (lighter than what one wallpaper puts behind it and
                    // darker than the other's: somewhere between the two, in
                    // any busy picture, lies the word's own shade)
                    let k = if over[0] == over[1] {
                        contrast(over_rgb(color, under), under)
                    } else {
                        1.0
                    };
                    ks.push((k, under, wall));
                }
            }
        }
        if ks.is_empty() {
            continue;
        }
        ks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (k, kb, kw) = ks[ks.len() / 10];
        out.push(Word {
            text: String::from_utf8_lossy(t).to_string(),
            at: (x, baseline),
            color,
            contrast: k,
            need,
            under: (kb, kw),
        });
    }
    out
}

/// WCAG's contrast of two opaque colors.
#[must_use]
pub fn contrast(a: Argb, b: Argb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// WCAG's relative luminance of an RGB colour.
#[must_use]
pub fn luminance(c: Argb) -> f64 {
    let lin = |v: u32| {
        let s = f64::from(v) / 255.0;
        if s <= 0.039_28 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin((c >> 16) & 0xFF) + 0.7152 * lin((c >> 8) & 0xFF) + 0.0722 * lin(c & 0xFF)
}

/// `top` (its alpha) over the opaque `under`.
#[must_use]
pub fn over_rgb(top: Argb, under: Argb) -> Argb {
    let a = top >> 24;
    let ch = |s: u32| ((((top >> s) & 0xFF) * a + ((under >> s) & 0xFF) * (255 - a)) / 255) << s;
    ch(16) | ch(8) | ch(0)
}

/// Row `y` of glyph `g`'s coverage into `row`, as the renderers read it: a
/// plain glyph's own mask, a quarter-pixel one's mixed row.
fn glyph_row(g: &rp_draw::Glyph, y: usize, row: &mut [u8; 256]) -> bool {
    if g.sub == 0 {
        let w = usize::from(g.w);
        let Some(src) = g.cover.get(y * w..y * w + w) else {
            return false;
        };
        row[..w].copy_from_slice(src);
        return true;
    }
    g.row_into(y, row)
}
