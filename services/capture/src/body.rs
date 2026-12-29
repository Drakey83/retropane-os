//! A frame's draw list as bytes (a [`tag::FRAME`](crate::tag::FRAME)'s
//! body before it is squeezed), and the definitions of what it names.
//!
//! The body: a flags byte (bit 0 the floor is the backdrop picture, bit 1
//! a floor follows, bit 2 the light look's streaks), the floor (a
//! rectangle, two colours), the dirty rectangles (a count, each four
//! varints), the commands (a count, each a [`op`] byte and its fields).
//! Fonts, images and arts are named by the ids their definitions gave
//! them; pictures by their handle's key.

use rp_draw::{Cmd, Font, Frame, Image, LayerOp, PanelArt, Rect};

use crate::Ids;
use crate::wire::Out;

/// The screen recorded.
pub const W: u16 = 480;
/// See [`W`].
pub const H: u16 = 640;

/// The commands' op bytes, one a [`Cmd`] kind of the same name.
#[allow(missing_docs)]
pub mod op {
    pub const FILL: u8 = 0;
    pub const HGRADIENT: u8 = 1;
    pub const TINT: u8 = 2;
    pub const OUTLINE: u8 = 3;
    pub const IMAGE: u8 = 4;
    pub const PIC: u8 = 5;
    pub const COVER: u8 = 6;
    pub const PIC16: u8 = 7;
    pub const LAYERS: u8 = 8;
    pub const TEXT: u8 = 9;
    pub const CLIP: u8 = 10;
    pub const MOVING: u8 = 11;
    pub const PANEL: u8 = 12;
    /// A panel cut on its left too (a page slid partly away, R811): what
    /// [`PANEL`] holds, then its columns off the screen. Its own tag, so
    /// every recording made before it still plays.
    pub const PANEL_LEFT: u8 = 13;
    /// A list's edge faded into the page (2026-12-16).
    pub const FADE: u8 = 14;
}

/// [`LayerOp`]s' bytes.
mod layer {
    pub const CAPTURE: u8 = 0;
    pub const SHOW: u8 = 1;
    pub const LAND: u8 = 2;
    pub const DEPTH: u8 = 3;
}

pub(crate) fn rect(o: &mut dyn Out, r: Rect) {
    o.var(u32::from(r.x));
    o.var(u32::from(r.y));
    o.var(u32::from(r.w));
    o.var(u32::from(r.h));
}

/// `f`'s body into `o`, its commands `hide` left out (the recorder's own
/// mark).
pub fn put(f: &Frame, hide: &core::ops::Range<usize>, ids: &Ids<'_>, o: &mut dyn Out) {
    let floor = f.floor();
    let look = f.streak_look();
    // Bit 3: the streaks' strength follows (R560; a file without it was
    // made at the approved 50).
    let strong = look.strength() != 50;
    o.u8(u8::from(f.floor_picture())
        | u8::from(floor.is_some()) << 1
        | u8::from(look.is_light()) << 2
        | u8::from(strong) << 3);
    if strong {
        o.u8(look.strength());
    }
    if let Some((r, a, b)) = floor {
        rect(o, r);
        o.u32(a);
        o.u32(b);
    }
    let d = f.dirty();
    o.var(d.len() as u32);
    for &r in d {
        rect(o, r);
    }
    let shown = || f.cmds().enumerate().filter(|(i, _)| !hide.contains(i));
    o.var(shown().count() as u32);
    for (_, c) in shown() {
        match *c {
            Cmd::Fill { r, color } => {
                o.u8(op::FILL);
                rect(o, r);
                o.u32(color);
            }
            Cmd::HGradient { r, left, right } => {
                o.u8(op::HGRADIENT);
                rect(o, r);
                o.u32(left);
                o.u32(right);
            }
            Cmd::Fade { r, dim, up } => {
                o.u8(op::FADE);
                rect(o, r);
                o.u32(dim);
                o.u8(u8::from(up));
            }
            Cmd::Tint { r, color } => {
                o.u8(op::TINT);
                rect(o, r);
                o.u32(color);
            }
            Cmd::Outline { r, color } => {
                o.u8(op::OUTLINE);
                rect(o, r);
                o.u32(color);
            }
            Cmd::Image { x, y, img } => {
                o.u8(op::IMAGE);
                o.var(u32::from(x));
                o.var(u32::from(y));
                o.var(u32::from(ids.image(img)));
            }
            Cmd::Pic { x, y, pic } => {
                o.u8(op::PIC);
                o.var(u32::from(x));
                o.svar(i32::from(y));
                o.u32(pic.key());
            }
            Cmd::Cover { x, y, pic, color } => {
                o.u8(op::COVER);
                o.var(u32::from(x));
                o.svar(i32::from(y));
                o.u32(pic.key());
                o.u32(color);
            }
            Cmd::Pic16 { x, y, pic } => {
                o.u8(op::PIC16);
                o.var(u32::from(x));
                o.svar(i32::from(y));
                o.u32(pic.key());
            }
            Cmd::Layers { op: l } => {
                o.u8(op::LAYERS);
                match l {
                    LayerOp::Capture { part, of } => {
                        o.u8(layer::CAPTURE);
                        o.u8(part);
                        o.u8(of);
                    }
                    LayerOp::Show {
                        card,
                        from,
                        arriving_in_card,
                        band,
                    } => {
                        o.u8(layer::SHOW);
                        rect(o, card);
                        rect(o, from);
                        o.u8(u8::from(arriving_in_card));
                        o.u8(band);
                    }
                    LayerOp::Land => o.u8(layer::LAND),
                    LayerOp::Depth { p, back } => {
                        o.u8(layer::DEPTH);
                        o.u8(p);
                        o.u8(u8::from(back));
                    }
                }
            }
            Cmd::Text {
                x,
                baseline,
                font,
                color,
                text,
            } => {
                o.u8(op::TEXT);
                o.var(u32::from(x));
                o.var(u32::from(baseline));
                o.var(u32::from(ids.font(font)));
                o.u32(color);
                let t = f.text_of(text);
                o.var(t.len() as u32);
                o.put(t);
            }
            Cmd::Clip { r } => {
                o.u8(op::CLIP);
                rect(o, r);
            }
            Cmd::Moving { r, offset } => {
                o.u8(op::MOVING);
                rect(o, r);
                o.svar(offset);
            }
            Cmd::Panel { r, art, cut, left } => {
                o.u8(if left > 0 { op::PANEL_LEFT } else { op::PANEL });
                rect(o, r);
                o.var(u32::from(ids.art(art)));
                o.var(u32::from(cut));
                if left > 0 {
                    o.var(u32::from(left));
                }
            }
        }
    }
}

/// A font whole: its line, ascent, first character, then each glyph's
/// box, advance and coverage.
pub fn put_font(f: &Font, o: &mut dyn Out) {
    o.u8(f.line);
    o.u8(f.ascent);
    o.u8(f.first);
    o.var(f.glyphs.len() as u32);
    for g in f.glyphs {
        o.u8(g.w);
        o.u8(g.h);
        o.u8(g.left as u8);
        o.u8(g.top as u8);
        o.u8(g.advance);
        if g.sub == 0 {
            o.var(g.cover.len() as u32);
            o.put(g.cover);
        } else {
            // Moved by quarter pixels (R565): its mixed rows.
            let w = usize::from(g.w);
            o.var((w * usize::from(g.h)) as u32);
            let mut row = [0u8; 256];
            for y in 0..usize::from(g.h) {
                g.row_into(y, &mut row);
                o.put(&row[..w.min(256)]);
            }
        }
    }
    // The letters past ASCII as they are kept (R1128), after what every
    // earlier recording ends with: one without them has none.
    if let Some(m) = f.more {
        o.var(m.codes.len() as u32);
        for (&c, e) in m.codes.iter().zip(m.extras) {
            o.var(u32::from(c));
            o.var(u32::from(e.at));
            for b in [e.w, e.h, e.left as u8, e.top as u8, e.advance, e.base] {
                o.u8(b);
            }
        }
        o.var(m.cover.len() as u32);
        o.put(m.cover);
    } else if f.glows {
        // None of them, said, so that the glow's byte has its place.
        o.var(0);
        o.var(0);
    }
    // Its words glow (`Font::glows`): one byte last, which a LegacySync from
    // before it doesn't read. (The glow itself is made from the letters.)
    if f.glows {
        o.u8(1);
    }
}

/// An image whole: its size and pixels.
pub fn put_image(i: &Image, o: &mut dyn Out) {
    o.var(u32::from(i.w));
    o.var(u32::from(i.h));
    o.var(i.px.len() as u32);
    for &p in i.px {
        o.u32(p);
    }
}

/// A panel's art whole, its corners by their image ids.
pub fn put_art(a: &PanelArt, corners: &[u16; 4], o: &mut dyn Out) {
    o.var(u32::from(a.radius));
    for &c in a.rows.iter().chain(&a.top).chain(&a.bottom) {
        o.u32(c);
    }
    o.u32(a.side);
    for &c in corners {
        o.var(u32::from(c));
    }
    // Bit 1: the user's glass transform follows (R560; a file without it
    // drew the art as made).
    let xf = !a.xf.is_none();
    o.u8(u8::from(a.frost) | u8::from(xf) << 1);
    if xf {
        o.u8(a.xf.level);
        o.u8(a.xf.share);
        o.u32(a.xf.toward);
    }
}
