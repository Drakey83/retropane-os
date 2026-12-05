//! R491: Modern's carousel, its look at rest and mid-turn, for the owner's
//! pick (docs/design/ui.md "The home carousel", ROADMAP O8). Each page is
//! one quad on a drum seen in perspective, as the 2700G will draw it (one
//! textured quad a page, its floor reflection the same quad mirrored and
//! faded): here each quad is drawn a column at a time by the image's own
//! 2D renderer code, its height straight in the screen's x (a plane's
//! depth is affine in screen space), so the shapes are the ones the chip
//! will make. The pages are glass with their names and icons; on the
//! X51v each is the page's own picture, kept as it was last drawn.
//!
//! Iterate, don't imitate (rule 0):
//! - **SPB Mobile Shell 3.5:** the pages on a drum over near-black, a
//!   glossy floor; a turn pulls back, turns, zooms in, about 1.5-2 s.
//! - **Android launchers (Shell 3D, the cube transitions):** the page
//!   follows the finger as one 3D object, no pull-back.
//! - **Ours (the concepts):** C1 SPB's black stage; C2 the same drum over
//!   our own wallpaper, smoked (the glass language kept); C3 the pull-back
//!   mid-turn, all the pages small and lit by the one in front; the
//!   finger turns it 1:1 and the D-pad a page a press (the owner's rule:
//!   D-pad and stylus everywhere).

use rp_app::kit::{self, keep};
use rp_app::{Cmd, Ctx, Frame, Rect};
use rp_draw::Image;

use crate::app_mockups::Mock;
use crate::classic_mockups::icon;

const W: f32 = 480.0;
/// The stage between the bars.
const TOP: f32 = 36.0;
const FOOT: f32 = 600.0;

/// The ring's pages: name and icon.
const PAGES: [(&[u8], &str); 6] = [
    (b"Today", "Today"),
    (b"Now", "Weather"),
    (b"Hourly", "Clock & Alarms"),
    (b"10 Day", "Calendar"),
    (b"Radar", "Web page"),
    (b"Games", "Games"),
];

/// A pose of the drum: which page faces front (fractions mid-turn), how
/// far the camera stands back (1: at rest), and the floor's horizon.
#[derive(Clone, Copy)]
struct Pose {
    front: f32,
    back: f32,
}

/// One page's quad on screen: its left and right edges' x, half-heights
/// and the depth of its middle (for the order and the light).
struct Quad {
    page: usize,
    x0: f32,
    x1: f32,
    h0: f32,
    h1: f32,
    depth: f32,
    cy: f32,
}

fn quads(p: Pose) -> Vec<Quad> {
    let n = PAGES.len() as f32;
    let pw = 380.0f32;
    let ph = 470.0f32;
    // The drum's apothem: the pages are the sides of a hexagon.
    let a = (pw / 2.0) / (std::f32::consts::PI / n).tan();
    let d = 900.0 * p.back;
    // At rest the front page fills its 380 px; pulled back, smaller.
    let zoom = d / 900.0;
    let cy = (TOP + FOOT) / 2.0 - 16.0;
    let mut out = Vec::new();
    for (i, _) in PAGES.iter().enumerate() {
        let th = (i as f32 - p.front) * 2.0 * std::f32::consts::PI / n;
        let (s, c) = th.sin_cos();
        if c < 0.05 {
            continue; // facing away
        }
        // The panel's middle and its edges: x across, depth away.
        let mx = a * s;
        let md = a * (1.0 - c);
        let ex = pw / 2.0 * c;
        let ed = pw / 2.0 * s;
        let proj = |x: f32, dep: f32| {
            let k = d / (d + dep) / zoom;
            (W / 2.0 + x * k, ph / 2.0 * k)
        };
        let (x0, h0) = proj(mx - ex, md + ed);
        let (x1, h1) = proj(mx + ex, md - ed);
        let (x0, h0, x1, h1) = if x0 <= x1 {
            (x0, h0, x1, h1)
        } else {
            (x1, h1, x0, h0)
        };
        out.push(Quad {
            page: i,
            x0,
            x1,
            h0,
            h1,
            depth: md,
            cy,
        });
    }
    // Back to front.
    out.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    out
}

/// A quad as the 2700G draws it, made of what the 2D model holds (256
/// commands a frame, a 384 KiB picture cache): its rectangular core one
/// opaque fill, the slanted strips above and below it two thin pictures,
/// its edges lines, its floor reflection a short picture fading down.
fn draw_quad(f: &mut Frame, q: &Quad, lit: f32) {
    let x0 = q.x0.max(0.0).floor() as i32;
    let x1 = q.x1.min(W - 1.0).ceil() as i32;
    if x1 <= x0 {
        return;
    }
    let w = (x1 - x0 + 1) as usize;
    let shade = 0x2C as f32 + 0x44 as f32 * lit;
    let body = 0xFF00_0000
        | ((shade * 0.55) as u32) << 16
        | ((shade * 0.75) as u32) << 8
        | shade.min(255.0) as u32;
    let edge = (((0x70 as f32 + 0x8F as f32 * lit) as u32) << 24) | 0xD8E8FF;
    let hh = |c: usize| {
        let x = (x0 + c as i32) as f32;
        let t = if q.x1 > q.x0 {
            ((x - q.x0) / (q.x1 - q.x0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        q.h0 + (q.h1 - q.h0) * t
    };
    let (hmin, hmax) = (q.h0.min(q.h1), q.h0.max(q.h1));
    let clip = |y: f32| y.clamp(TOP, FOOT - 1.0);
    // The core: one colour for every page (the stand-in; on the X51v
    // each page is its own picture).
    let (ct, cb) = (clip(q.cy - hmin), clip(q.cy + hmin));
    f.push(Cmd::Fill {
        r: Rect::new(x0 as u16, ct as u16, w as u16, (cb - ct) as u16),
        color: keep(body),
    });
    // The slanted strips, above and below: a column is the page's where
    // its own height reaches; the top strip carries the bright top line.
    let strip = |f: &mut Frame, above: bool| {
        let (y0, y1) = if above {
            (clip(q.cy - hmax).floor(), clip(q.cy - hmin).ceil())
        } else {
            (clip(q.cy + hmin).floor(), clip(q.cy + hmax).ceil())
        };
        let h = (y1 - y0) as usize + 1;
        let mut px = vec![0u32; w * h];
        for c in 0..w {
            let e = hh(c);
            for r in 0..h {
                let y = y0 + r as f32;
                let inside = if above { y >= q.cy - e } else { y <= q.cy + e };
                if inside {
                    px[r * w + c] = if above && y - (q.cy - e) < 2.0 {
                        edge
                    } else {
                        body
                    };
                }
            }
        }
        f.push(Cmd::Image {
            x: x0 as u16,
            y: y0 as u16,
            img: Box::leak(Box::new(Image {
                w: w as u16,
                h: h as u16,
                px: Box::leak(px.into_boxed_slice()),
            })),
        });
    };
    strip(f, true);
    strip(f, false);
    if (q.h0 - q.h1).abs() < 1.0 {
        // A page square to the camera: its top line here.
        f.push(Cmd::Fill {
            r: Rect::new(x0 as u16, ct as u16, w as u16, 2),
            color: keep(edge | 0xFF00_0000),
        });
    }
    // The side edges.
    for (xe, he) in [(q.x0, q.h0), (q.x1, q.h1)] {
        if (0.0..W).contains(&xe) {
            let t = clip(q.cy - he);
            f.push(Cmd::Fill {
                r: Rect::new(xe as u16, t as u16, 1, (clip(q.cy + he) - t) as u16),
                color: keep(edge | 0xFF00_0000),
            });
        }
    }
    // The floor's reflection: a quarter of the page, fading.
    let (y0, y1) = (
        clip(q.cy + hmin + 2.0),
        clip(q.cy + hmax + 2.0 + hmax * 0.25),
    );
    let h = (y1 - y0) as usize + 1;
    if y1 > y0 {
        let mut px = vec![0u32; w * h];
        for c in 0..w {
            let e = hh(c);
            let (from, len) = (q.cy + e + 2.0, e * 0.25);
            for r in 0..h {
                let y = y0 + r as f32;
                if y >= from && y < from + len {
                    let k = 1.0 - (y - from) / len;
                    px[r * w + c] = (((0x50 as f32 * lit * k) as u32) << 24) | 0x5A7090;
                }
            }
        }
        f.push(Cmd::Image {
            x: x0 as u16,
            y: y0 as u16,
            img: Box::leak(Box::new(Image {
                w: w as u16,
                h: h as u16,
                px: Box::leak(px.into_boxed_slice()),
            })),
        });
    }
}

/// The front page's face: its name and icon, unwarped (the page that
/// faces the camera is the one shown flat).
fn face(f: &mut Frame, cx: &Ctx, q: &Quad, big: bool) {
    let (name, ic) = PAGES[q.page];
    let x = q.x0 as u16;
    let w = (q.x1 - q.x0) as u16;
    let top = (q.cy - q.h0) as u16;
    let r = Rect::new(x, top, w, (2.0 * q.h0) as u16);
    let size = if big { 64 } else { 32 };
    icon(f, ic, size, r.x + (r.w - size) / 2, r.y + r.h / 2 - size);
    kit::centred(
        f,
        r,
        r.y + r.h / 2 + if big { 36 } else { 22 },
        cx.fonts.ui,
        keep(0xFFFF_FFFF),
        name,
    );
}

fn stage(f: &mut Frame, cx: &Ctx, p: Pose, black: bool) {
    f.push(Cmd::Tint {
        r: Rect::new(0, TOP as u16, W as u16, (FOOT - TOP) as u16),
        color: if black {
            keep(0xF004_0608)
        } else {
            keep(0x9000_0000)
        },
    });
    let qs = quads(p);
    let near = qs.iter().map(|q| q.depth).fold(f32::MAX, f32::min);
    for q in &qs {
        let lit = 1.0 - ((q.depth - near) / 400.0).clamp(0.0, 0.75);
        draw_quad(f, q, lit);
    }
    // The faces of the pages nearest the front, the frontmost large.
    let mut by_near: Vec<&Quad> = qs.iter().collect();
    by_near.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    if let Some(front) = by_near.first() {
        face(f, cx, front, p.back < 1.2);
    }
    // Which page, as dots over the softkeys (the D-pad's place on the ring).
    let n = PAGES.len() as u16;
    let x0 = 240 - n * 8;
    let at = p.front.round() as u16 % n;
    for k in 0..n {
        f.push(Cmd::Fill {
            r: Rect::new(x0 + k * 16 + 4, 586, 8, 8),
            color: if k == at {
                keep(0xFF6C_B4FF)
            } else {
                keep(0x60FF_FFFF)
            },
        });
    }
    kit::text(
        f,
        16,
        580,
        cx.fonts.label,
        keep(0xC0FF_FFFF),
        b"SWIPE OR D-PAD",
    );
}

fn c1_black(f: &mut Frame, cx: &Ctx) {
    stage(
        f,
        cx,
        Pose {
            front: 5.0,
            back: 1.0,
        },
        true,
    );
}

fn c2_smoked(f: &mut Frame, cx: &Ctx) {
    stage(
        f,
        cx,
        Pose {
            front: 5.0,
            back: 1.0,
        },
        false,
    );
}

fn c3_turning(f: &mut Frame, cx: &Ctx) {
    stage(
        f,
        cx,
        Pose {
            front: 5.4,
            back: 1.9,
        },
        false,
    );
}

/// A concept: its name, what it shows, how it draws.
type Look = (&'static str, &'static str, fn(&mut Frame, &Ctx));

/// The carousel's concepts, light and dark (the stage is dark in both;
/// the bars follow the look).
pub fn mocks() -> Vec<Mock> {
    let looks: [Look; 3] = [
        (
            "carousel-c1-black",
            "Carousel C1: SPB's black stage, Games in front, its neighbours turned away, the floor's reflection",
            c1_black,
        ),
        (
            "carousel-c2-smoked",
            "Carousel C2: the same drum over our wallpaper, smoked (the glass language)",
            c2_smoked,
        ),
        (
            "carousel-c3-turning",
            "Carousel C3: mid-turn, pulled back, every page small, the nearest lit",
            c3_turning,
        ),
    ];
    let mut all = Vec::new();
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        for (name, what, draw) in looks {
            all.push(Mock {
                name: Box::leak(format!("{name}{suffix}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    s.set_appearance(look);
                    s.preview_home(Some(draw));
                }),
            });
        }
    }
    all
}
