//! R1111: the video player's page, four ways, and its full screen, three
//! ways, for the pick. The engine behind it is `services/video`
//! (ADR-0042).
//!
//! Iterate, don't imitate (rule 0), what others do:
//! - **Windows Media Player 10 Mobile** (the X51v's own): the film small in
//!   the middle of a skin, its keys under it; full screen only turned, with
//!   no controls at all until a key is pressed.
//! - **YouTube, VLC, Apple's player:** controls over the picture that hide
//!   by themselves, a tap brings them back, a double tap on either half
//!   jumps ten seconds, the full screen turned; a small picture of the
//!   place while the bar is dragged. VLC's users complain of the half
//!   second its controls take to come.
//! - **Ours:** the film is on the display's own plane, so everything here is
//!   drawn once and stands still over or beside it (no redraw a picture),
//!   and controls are there on the first frame after a tap. The 2700G's
//!   decoder makes a key picture in 5 ms at 320 x 240, so the pictures of a
//!   film's other places are its own, at no cost worth counting: D makes
//!   them the seek bar. Every page shows only what the X51v can draw: glass
//!   and pictures the 2D engine keeps, one plane for the film.
//!
//! The films are made up and drawn here: nobody's film is in the
//! repository.

use rp_app::kit::{self, DIM, TEXT, keep};
use rp_app::{Cmd, Ctx, Frame, Rect};
use rp_draw::Image;

use super::redesign::{image, shelf, slab};
use super::{
    MARGIN, ORB_BLUE, ORB_SMOKE, Sign, W, WIDE, glass_bar, glass_seek, in_box, kept, orb, orbs,
    over, painted, painted_from,
};
use crate::app_mockups::Mock;

/// A made film: its name, its length, its size and rate.
struct Film {
    name: &'static [u8],
    time: &'static [u8],
    what: &'static [u8],
}

const FILMS: [Film; 6] = [
    Film {
        name: b"Harbor at Dusk",
        time: b"12:40",
        what: b"640 x 360, 25 fps",
    },
    Film {
        name: b"City Lights",
        time: b"4:18",
        what: b"480 x 272, 30 fps",
    },
    Film {
        name: b"Lake Morning",
        time: b"7:02",
        what: b"640 x 360, 24 fps",
    },
    Film {
        name: b"Balloon Day",
        time: b"21:35",
        what: b"320 x 240, 30 fps",
    },
    Film {
        name: b"Northern Sky",
        time: b"9:11",
        what: b"640 x 360, 25 fps",
    },
    Film {
        name: b"Desert Road",
        time: b"15:27",
        what: b"480 x 272, 24 fps",
    },
];

/// The band's live line.
const LIVE: &[u8] = b"Harbor at Dusk, 4:52 of 12:40";
/// The film's place, of 255.
const PART: u16 = 98;
/// Words on a dark stage or on the film, in either look.
const PALE: u32 = 0xFFF0_F2F4;
const PALE_DIM: u32 = 0xFFB4_BCC8;

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// A made number, 0 to 1, for cell `n`.
fn dice(n: f32) -> f32 {
    ((n * 12.989).sin() * 43_758.547).rem_euclid(1.0)
}

/// Film `k`'s picture at (`u`, `v`), each 0 to 1 (16:9), at time `t` (0 to
/// 1 through the film).
pub(crate) fn scene(k: usize, u: f32, v: f32, t: f32) -> [f32; 3] {
    let x = u * 16.0 / 9.0;
    match k % 6 {
        // a harbor: the sun going down, a lighthouse, its beam
        0 => {
            let sun = (0.55 + 0.25 * t, 0.36 + 0.34 * t);
            let night = t * 0.75;
            let sky = |v: f32| {
                let day = mix([0.24, 0.26, 0.52], [1.0, 0.58, 0.30], v / 0.62);
                mix(
                    day,
                    mix([0.02, 0.03, 0.12], [0.30, 0.16, 0.30], v / 0.62),
                    night,
                )
            };
            let sea = 0.62;
            if v < sea {
                let mut c = sky(v);
                let d = ((x - sun.0).powi(2) + (v - sun.1).powi(2)).sqrt();
                c = mix(c, [1.0, 0.86, 0.56], (0.30 - d).max(0.0) * 1.6);
                if d < 0.065 {
                    c = [1.0, 0.95, 0.76];
                }
                // the beam
                let (lx, ly) = (x - 1.40, v - 0.235);
                let aim = 2.75 + 0.5 * (t * 9.0).sin();
                let off = ly.atan2(lx) - aim;
                if off.abs() < 0.075 {
                    let far = (lx * lx + ly * ly).sqrt();
                    c = mix(
                        c,
                        [1.0, 0.97, 0.80],
                        (1.0 - off.abs() / 0.075) * (0.62 - 0.42 * far).max(0.0),
                    );
                }
                // the headland, the tower, its lamp
                let land = 0.60 - 0.13 * (1.0 - ((x - 1.52) / 0.52).powi(2)).max(0.0);
                let wide = 0.024 + 0.030 * (v - 0.25);
                if (x - 1.40).abs() < wide && (0.265..0.52).contains(&v) {
                    let band = ((v - 0.265) * 14.0) as i32 % 2 == 0;
                    let lit = 0.95 - 9.0 * (x - 1.40 + wide).abs() * (0.4 + 0.3 * night);
                    c = if band {
                        [0.92, 0.90, 0.88]
                    } else {
                        [0.74, 0.16, 0.14]
                    };
                    c = c.map(|c| c * lit.clamp(0.28, 1.0));
                } else if (x - 1.40).abs() < 0.021 && (0.21..0.265).contains(&v) {
                    c = [1.0, 0.94, 0.62];
                } else if (x - 1.40).abs() < 0.03 && (0.19..0.21).contains(&v) {
                    c = [0.16, 0.10, 0.12];
                } else if v > land {
                    c = mix([0.13, 0.10, 0.17], [0.05, 0.04, 0.09], night);
                }
                c
            } else {
                let down = (v - sea) / (1.0 - sea);
                let wave = ((v - sea) * 210.0 / (0.35 + down) + (x * 9.0 + t * 40.0).sin()).sin();
                let mut c = mix(
                    sky(sea - (v - sea) * 0.9),
                    [0.04, 0.07, 0.17],
                    0.35 + 0.4 * down,
                );
                let path = (1.0 - (x - sun.0).abs() / (0.07 + 0.16 * down)).max(0.0);
                c = mix(
                    c,
                    [1.0, 0.80, 0.50],
                    path * (0.42 + 0.38 * wave) * (1.0 - 0.6 * night),
                );
                c.map(|c| c * (0.93 + 0.07 * wave))
            }
        }
        // a city at night over a river
        1 => {
            let v = if v > 0.74 { 1.48 - v } else { v };
            let col = (x * 13.0).floor();
            let top = 0.20 + 0.36 * dice(col + 3.0);
            let wet = if u < 0.0 { 1.0 } else { 0.9 };
            let c = if v > top {
                let (gx, gy) = ((x * 13.0).fract(), (v * 34.0).fract());
                let lit = dice(col * 7.0 + (x * 52.0).floor() + (v * 34.0).floor() * 31.0) > 0.58;
                if lit && gy > 0.3 && gx > 0.08 && (x * 52.0).fract() > 0.25 {
                    mix([1.0, 0.80, 0.42], [0.55, 0.85, 1.0], dice(col))
                } else {
                    [0.05, 0.06, 0.12]
                }
            } else {
                mix([0.03, 0.03, 0.14], [0.42, 0.16, 0.44], v / 0.7)
            };
            c.map(|c| c * wet)
        }
        // mountains and their picture in a lake
        2 => {
            let deep = if v > 0.60 { 0.80 } else { 1.0 };
            let v = if v > 0.60 { 1.20 - v } else { v };
            let far = 0.30 + 0.07 * (x * 5.1).sin() + 0.05 * (x * 11.7 + 1.0).sin();
            let near = 0.47 + 0.05 * (x * 7.0 + 2.0).sin() + 0.012 * (x * 60.0).sin();
            let c = if v > near {
                [0.10, 0.27, 0.20]
            } else if v > far {
                if v < far + 0.055 + 0.02 * (x * 41.0).sin() {
                    [0.94, 0.96, 1.0]
                } else {
                    mix([0.40, 0.48, 0.66], [0.60, 0.68, 0.80], (v - far) * 4.0)
                }
            } else {
                mix([0.26, 0.56, 0.92], [0.92, 0.90, 0.84], v / 0.42)
            };
            c.map(|c| c * deep)
        }
        // balloons over hills
        3 => {
            let mut c = mix([0.30, 0.62, 0.95], [0.96, 0.92, 0.80], v / 0.8);
            let hill = 0.80 + 0.05 * (x * 4.0).sin();
            if v > hill {
                c = mix([0.42, 0.66, 0.26], [0.20, 0.42, 0.16], (v - hill) * 5.0);
            }
            for (bx, by, r, a, b) in [
                (0.48, 0.36, 0.20, [0.90, 0.20, 0.18], [1.0, 0.82, 0.28]),
                (1.18, 0.26, 0.13, [0.16, 0.36, 0.80], [0.94, 0.95, 0.98]),
                (1.46, 0.56, 0.08, [0.52, 0.20, 0.62], [0.98, 0.62, 0.20]),
            ] {
                let (dx, dy) = ((x - bx) / r, (v - by) / r);
                let pull = if dy > 0.0 { 1.0 + 0.55 * dy } else { 1.0 };
                let d = ((dx * pull).powi(2) + (dy * 0.86).powi(2)).sqrt();
                if d < 1.0 {
                    let gore = ((dx * pull / (1.0 - (dy * 0.86).powi(2)).max(0.05).sqrt()) * 3.4)
                        .rem_euclid(2.0)
                        < 1.0;
                    c = if gore { a } else { b };
                    c = c.map(|c| c * (1.05 - 0.45 * (dx * 0.6 + dy * 0.5).max(0.0)));
                } else if dx.abs() < 0.16 && (1.32..1.58).contains(&dy) {
                    c = [0.40, 0.24, 0.12];
                }
            }
            c
        }
        // the northern lights over snow
        4 => {
            let mut c = mix([0.01, 0.03, 0.12], [0.06, 0.16, 0.28], v);
            for (mid, a, hue) in [
                (0.34, 0.75, [0.20, 0.98, 0.60]),
                (0.24, 0.55, [0.40, 0.55, 0.98]),
            ] {
                let line = mid + 0.09 * (x * 4.0 + mid * 20.0).sin() + 0.03 * (x * 13.0).sin();
                let up = (line - v) / 0.30;
                if up > 0.0 {
                    let ray = 0.7 + 0.3 * (x * 70.0).sin();
                    c = mix(c, hue, a * (1.0 - up).max(0.0).powi(2) * ray);
                }
            }
            let snow = 0.76 + 0.04 * (x * 5.0).sin();
            if v > snow {
                c = mix([0.44, 0.66, 0.72], [0.14, 0.24, 0.38], (v - snow) * 4.0);
            }
            c
        }
        // a road to the desert's edge
        _ => {
            let line = 0.52;
            if v < line {
                let mesa =
                    (0.38..0.80).contains(&x) && v > 0.36 || (1.1..1.36).contains(&x) && v > 0.42;
                if mesa {
                    mix([0.72, 0.34, 0.20], [0.50, 0.22, 0.18], (v - 0.36) * 6.0)
                } else {
                    mix([0.16, 0.46, 0.80], [0.98, 0.84, 0.62], v / line)
                }
            } else {
                let down = (v - line) / (1.0 - line);
                let off = (x - 0.89).abs();
                if off < 0.012 + 0.46 * down {
                    if off < 0.002 + 0.014 * down && (3.0 / (down + 0.08)).fract() < 0.55 {
                        [0.98, 0.82, 0.24]
                    } else {
                        [0.22, 0.21, 0.23]
                    }
                } else {
                    mix([0.88, 0.62, 0.38], [0.66, 0.38, 0.22], down)
                }
            }
        }
    }
}

/// Film `k` at `t`, `w` x `h`, its rows from `from`, `rows` of them (a
/// picture past the engine's 384 KiB cache is drawn in parts; on the X51v
/// it is the plane under the page and no picture at all).
fn film_part(k: usize, t: f32, w: u16, h: u16, from: u16, rows: u16) -> &'static Image {
    let at = (t * 1000.0) as u32;
    kept(format!("film{k}-{at}-{w}x{h}-{from}"), || {
        painted_from(0, from, w, rows, |x, y| {
            let c = scene(k, x / f32::from(w), y / f32::from(h), t);
            [c[0], c[1], c[2], 1.0]
        })
    })
}

fn film(f: &mut Frame, k: usize, t: f32, r: Rect) {
    let half = r.h / 2;
    image(f, r.x, r.y, film_part(k, t, r.w, r.h, 0, half));
    image(
        f,
        r.x,
        r.y + half,
        film_part(k, t, r.w, r.h, half, r.h - half),
    );
}

/// The place in the film the page is at.
const T: f32 = 0.384;

/// A sign beside the transport: the whole screen (four corners), or the
/// sound (a speaker).
fn side_sign(full: bool, size: u16) -> &'static Image {
    kept(format!("filmsign{full}{size}"), || {
        let n = f32::from(size);
        painted(size, size, |x, y| {
            let (u, v) = (x / n, y / n);
            let hit = if full {
                let (a, b) = ((u - 0.5).abs(), (v - 0.5).abs());
                let edge = (0.36..0.46).contains(&a) || (0.36..0.46).contains(&b);
                edge && a > 0.17 && b > 0.17 && a < 0.46 && b < 0.46
            } else {
                let cone = (0.10..0.46).contains(&u)
                    && (v - 0.5).abs()
                        < if u < 0.24 {
                            0.12
                        } else {
                            0.12 + (u - 0.24) * 1.05
                        };
                let r = ((u - 0.42).powi(2) + (v - 0.5).powi(2)).sqrt();
                let ahead = u > 0.52 && (v - 0.5).abs() < (u - 0.42) * 1.1;
                cone || ahead && ((r - 0.26).abs() < 0.035 || (r - 0.42).abs() < 0.035)
            };
            if hit {
                [0.94, 0.95, 0.97, 1.0]
            } else {
                [0.0; 4]
            }
        })
    })
}

/// The transport on black glass: sound, back, pause, next, the whole screen.
fn transport(f: &mut Frame, y: u16) {
    let (w, h) = (372u16, 78u16);
    let x = (W - w) / 2;
    image(f, x, y, glass_bar(w, h, 0));
    orbs(f, W / 2, y + h / 2, 64, 40);
    image(f, x + 34, y + h / 2 - 15, side_sign(false, 30));
    image(f, x + w - 64, y + h / 2 - 15, side_sign(true, 30));
}

/// The place, its two times at its ends, pale on a dark ground.
fn place(f: &mut Frame, cx: &Ctx, y: u16) {
    kit::text(f, MARGIN, y + 13, cx.fonts.label, keep(PALE_DIM), b"4:52");
    kit::right(
        f,
        W - MARGIN,
        y + 13,
        cx.fonts.label,
        keep(PALE_DIM),
        b"12:40",
    );
    image(f, MARGIN + 52, y, glass_seek(WIDE - 104, PART));
}

fn band(f: &mut Frame, cx: &Ctx) {
    kit::large_title(f, cx, kit::BAND_TOP, b"Videos", LIVE, kit::tint::NOTES);
}

fn dim(f: &mut Frame) {
    f.push(Cmd::Tint {
        r: Rect::new(0, 36, W, 564),
        color: keep(0x5800_0000),
    });
}

const PAGE_Y: u16 = kit::BAND_TOP + kit::TITLE_BAND;
const PAGE_H: u16 = 600 - PAGE_Y;

/// A, "Theater": a dark hall, the film the only light in it: its glow on
/// the walls, its reflection in a black glass floor, the transport standing
/// on the floor.
fn a_theater(f: &mut Frame, cx: &Ctx) {
    let r = Rect::new(MARGIN, PAGE_Y + 22, WIDE, 252);
    let floor = r.bottom() + 10;
    let parts = 3;
    let h = PAGE_H.div_ceil(parts);
    for p in 0..parts {
        let from = p * h;
        let rows = h.min(PAGE_H - from);
        let img = kept(format!("filmhall{p}"), || {
            painted_from(0, from, W, rows, |x, y| {
                let sy = y + f32::from(PAGE_Y);
                let (cx_, cy) = (240.0, f32::from(r.y) + 126.0);
                let d = (((x - cx_) / 330.0).powi(2) + ((sy - cy) / 210.0).powi(2)).sqrt();
                let glow = (1.25 - d).max(0.0).powi(2) * 0.34;
                let fy = f32::from(floor);
                if sy < fy {
                    // the walls' pleats, lit by the film
                    let pleat = 0.72 + 0.28 * (x * 0.21).sin();
                    let c = [
                        0.022 + glow * 0.62 * pleat,
                        0.022 + glow * 0.36 * pleat,
                        0.036 + glow * 0.38 * pleat,
                    ];
                    [c[0], c[1], c[2], 1.0]
                } else if sy < fy + 1.4 {
                    [0.46, 0.42, 0.44, 1.0]
                } else {
                    let down = (sy - fy) / (600.0 - fy);
                    // the film again in the glass, its foot first
                    let v = 1.0 - (sy - fy) / 252.0;
                    let u = (x - f32::from(r.x)) / f32::from(r.w);
                    let mut c = [0.020, 0.024, 0.036];
                    if (0.0..1.0).contains(&u) {
                        let k = 0.40 * (1.0 - down * 1.5).max(0.0).powi(2);
                        c = mix(c, scene(0, u, v, T), k);
                    }
                    [c[0], c[1], c[2], 1.0]
                }
            })
        });
        image(f, 0, PAGE_Y + from, img);
    }
    // the screen's thin black frame
    f.push(Cmd::Fill {
        r: Rect::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6),
        color: keep(0xFF05_0507),
    });
    film(f, 0, T, r);
    band(f, cx);
    place(f, cx, 462);
    transport(f, 500);
}

/// A row of a film: its picture, its name, its size and length.
fn row(f: &mut Frame, cx: &Ctx, r: Rect, k: usize, note: &[u8]) {
    let p = Rect::new(r.x + 8, r.y + 5, 96, 54);
    image(f, p.x, p.y, film_part(k, 0.12, p.w, p.h, 0, p.h));
    f.push(Cmd::Outline {
        r: p,
        color: keep(0x90FF_FFFF),
    });
    let x = p.right() + 14;
    let m = &FILMS[k];
    kit::fitted(
        f,
        x,
        r.y + 27,
        cx.fonts.ui,
        TEXT,
        m.name,
        r.right() - 70 - x,
    );
    kit::text(f, x, r.y + 48, cx.fonts.label, DIM, note);
    kit::right(f, r.right() - 14, r.y + 36, cx.fonts.label, DIM, m.time);
}

/// B, "Edge to edge": the film as wide as the screen right under the band,
/// its place on its own lower edge, the keys on one slab, and the card's
/// other films under them.
fn b_edge(f: &mut Frame, cx: &Ctx) {
    dim(f);
    band(f, cx);
    let r = Rect::new(0, PAGE_Y, W, 270);
    film(f, 0, T, r);
    let bar = Rect::new(8, r.bottom() + 6, W - 16, 74);
    image(f, bar.x, bar.y, slab(bar.w, bar.h, 10.0));
    image(f, bar.x + 8, bar.y + 1, glass_seek(bar.w - 16, PART));
    let mid = bar.y + 46;
    for (sign, size, rgb, x) in [
        (Sign::Back, 40, ORB_SMOKE, 156),
        (Sign::Pause, 50, ORB_BLUE, 215),
        (Sign::Next, 40, ORB_SMOKE, 284),
    ] {
        image(f, x, mid - size / 2, orb(size, rgb, sign));
    }
    kit::text(
        f,
        bar.x + 16,
        mid + 5,
        cx.fonts.label,
        keep(PALE_DIM),
        b"4:52",
    );
    kit::text(
        f,
        bar.x + 76,
        mid + 5,
        cx.fonts.label,
        keep(PALE_DIM),
        b"12:40",
    );
    image(f, bar.right() - 92, mid - 14, side_sign(false, 28));
    image(f, bar.right() - 46, mid - 14, side_sign(true, 28));
    let g = Rect::new(8, bar.bottom() + 6, W - 16, 132);
    kit::panel(f, cx, g);
    for (i, k) in [1usize, 2].into_iter().enumerate() {
        let y = g.y + 2 + i as u16 * 64;
        row(f, cx, Rect::new(g.x, y, g.w, 64), k, FILMS[k].what);
        if i > 0 {
            f.push(Cmd::Tint {
                r: Rect::new(g.x + 118, y, g.w - 130, 1),
                color: keep(0x40FF_FFFF),
            });
        }
    }
}

/// A film's clear case, its picture behind the plastic: a spine at the
/// left, the light across it.
fn case(k: usize, t: f32, w: u16, h: u16) -> &'static Image {
    kept(format!("filmcase{k}-{w}x{h}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        painted(w, h, |x, y| {
            let d = in_box(x, y, fw, fh, 5.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            if d < 1.2 {
                return [0.80, 0.86, 0.92, 0.95];
            }
            // the picture cut to the case's shape from its middle
            let part = (fw / fh) / (16.0 / 9.0);
            let c = scene(k, 0.5 + (x / fw - 0.5) * part.min(1.0), y / fh, t);
            let mut c = [c[0], c[1], c[2], 1.0];
            if x < 9.0 {
                c = over(c, [0.0, 0.0, 0.0, 0.55 - 0.03 * x]);
                if (x - 7.5).abs() < 0.8 {
                    c = over(c, [1.0, 1.0, 1.0, 0.45]);
                }
            }
            let sheen = x + y * 0.55;
            if sheen < fw * 0.62 {
                c = over(c, [1.0, 1.0, 1.0, 0.20 - 0.10 * sheen / (fw * 0.62)]);
            }
            c
        })
    })
}

/// C, "Shelf": every film in its clear case on glass shelves; the one that
/// plays has opened to a screen above them, the keys beside its foot.
fn c_shelf(f: &mut Frame, cx: &Ctx) {
    dim(f);
    band(f, cx);
    let r = Rect::new(90, PAGE_Y + 10, 300, 169);
    f.push(Cmd::Fill {
        r: Rect::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6),
        color: keep(0xFF05_0507),
    });
    film(f, 0, T, r);
    let bar = Rect::new(8, r.bottom() + 8, W - 16, 62);
    image(f, bar.x, bar.y, slab(bar.w, bar.h, 10.0));
    let mid = bar.y + bar.h / 2;
    image(f, bar.x + 12, mid - 25, orb(50, ORB_BLUE, Sign::Pause));
    image(f, bar.x + 70, mid - 9, glass_seek(bar.w - 184, PART));
    kit::text(
        f,
        bar.right() - 108,
        mid + 5,
        cx.fonts.label,
        keep(PALE_DIM),
        b"4:52",
    );
    image(f, bar.right() - 48, mid - 15, side_sign(true, 30));
    // two shelves of three cases
    let (w, h) = (132u16, 84u16);
    for k in 0..6u16 {
        let x = 22 + (k % 3) * (w + 20);
        let y = bar.bottom() + 10 + (k / 3) * 113;
        if k % 3 == 0 {
            image(f, 8, y + h, shelf(W - 16));
        }
        image(f, x, y, case(usize::from(k), 0.12, w, h));
        if k == 0 {
            kit::focus_ring(f, Rect::new(x, y, w, h));
        }
        let m = &FILMS[usize::from(k)];
        kit::centred(
            f,
            Rect::new(x, y, w, h),
            y + h + 20,
            cx.fonts.label,
            keep(PALE),
            m.name,
        );
    }
}

/// The strip's height, its holes included, and one picture's step.
const STRIP_H: u16 = 112;
const STEP: u16 = 124;

/// D's strip from x `from`, `w` wide: dark film stock, its holes, the
/// film's own pictures a minute apart, the one under the gate at 4:52.
fn strip(from: u16, w: u16) -> &'static Image {
    kept(format!("filmstrip{from}-{w}"), || {
        painted_from(from, 0, w, STRIP_H, |x, y| {
            let fh = f32::from(STRIP_H);
            // the picture under the middle of the gate is the fifth's end
            let at = x - 240.0 + f32::from(STEP) * 4.87;
            let k = (at / f32::from(STEP)).floor();
            let hole = (at / 15.5).fract() * 15.5;
            for top in [5.0, fh - 14.0] {
                if in_box(hole - 3.4, y - top, 8.6, 9.0, 2.0) >= 0.0 {
                    return [0.0, 0.0, 0.0, 0.0];
                }
            }
            let (u, v) = (
                (at - k * f32::from(STEP) - 3.0) / (f32::from(STEP) - 6.0),
                (y - 19.0) / (fh - 38.0),
            );
            let mut c = [0.075, 0.060, 0.055, 1.0];
            if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                let s = scene(0, u, v, (k / 12.67).clamp(0.0, 1.0));
                c = [s[0], s[1], s[2], 1.0];
            }
            // the stock's own shine along it
            if y < fh * 0.42 {
                c = over(c, [1.0, 1.0, 1.0, 0.13 - 0.08 * y / (fh * 0.42)]);
            }
            // it curls away at the screen's edges
            let edge = (x.min(480.0 - x) / 90.0).clamp(0.0, 1.0);
            over(c, [0.0, 0.0, 0.0, 0.62 * (1.0 - edge)])
        })
    })
}

/// The gate over the strip: a lit loupe of glass in a chrome frame, the
/// needle of light down its middle the film's place.
fn gate(w: u16, h: u16) -> &'static Image {
    kept(format!("filmgate{w}x{h}"), || {
        let (fw, fh) = (f32::from(w), f32::from(h));
        painted(w, h, |x, y| {
            let d = in_box(x, y, fw, fh, 9.0);
            if d < 0.0 {
                return [0.0; 4];
            }
            if d < 4.5 {
                let v = 0.45 + 0.50 * (1.0 - y / fh) + if d < 1.1 { -0.25 } else { 0.0 };
                return [v * 0.96, v, v * 1.05, 1.0];
            }
            let mid = (x - fw / 2.0).abs();
            if mid < 1.1 {
                return [0.72, 0.94, 1.0, 1.0];
            }
            let mut c = [0.35, 0.75, 1.0, 0.42 * (1.0 - mid / 12.0).max(0.0).powi(2)];
            if y < fh * 0.45 {
                c = over(c, [1.0, 1.0, 1.0, 0.20 - 0.14 * y / (fh * 0.45)]);
            }
            c
        })
    })
}

/// The strip and its gate at `y`.
fn film_seek(f: &mut Frame, y: u16) {
    for x in [0, 240] {
        image(f, x, y, strip(x, 240));
    }
    let (w, h) = (STEP + 14, STRIP_H + 12);
    image(f, (W - w) / 2, y - 6, gate(w, h));
}

/// D, "Film strip": the film is its own seek bar: its pictures run through
/// a lit gate as it plays, and the strip dragged under the stylus winds it.
fn d_strip(f: &mut Frame, cx: &Ctx) {
    dim(f);
    band(f, cx);
    let r = Rect::new(MARGIN + 8, PAGE_Y + 12, WIDE - 16, 243);
    f.push(Cmd::Fill {
        r: Rect::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6),
        color: keep(0xFF05_0507),
    });
    film(f, 0, T, r);
    film_seek(f, 380);
    transport(f, 512);
}

/// A page as its program shows it.
struct Page(fn(&mut Frame, &Ctx));

impl rp_app::Program for Page {
    fn title(&self) -> &'static str {
        "Videos"
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        ("Back", "Full screen")
    }
    fn over_wallpaper(&self) -> bool {
        false
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        (self.0)(f, cx);
    }
    fn event(&mut self, _: rp_app::Event, _: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// Words laid on `out` (640 wide RGB) from the font's own coverage.
fn words(out: &mut [u8], x: u16, baseline: u16, s: &[u8]) {
    let mut pen = i32::from(x);
    for (_, g) in rp_today::fonts::UI.letters(s) {
        let mut row = [0u8; 256];
        for y in 0..i32::from(g.h) {
            assert!(g.row_into(y as usize, &mut row));
            for k in 0..i32::from(g.w) {
                let a = f32::from(row[k as usize]) / 255.0;
                let px = pen + i32::from(g.left) + k;
                let py = i32::from(baseline) - i32::from(g.top) + y;
                lay(out, px, py, [0.94, 0.95, 0.96, a]);
            }
        }
        pen += i32::from(g.advance);
    }
}

fn lay(out: &mut [u8], x: i32, y: i32, c: [f32; 4]) {
    if !(0..640).contains(&x) || !(0..480).contains(&y) {
        return;
    }
    let at = (y * 640 + x) as usize * 3;
    for i in 0..3 {
        let under = f32::from(out[at + i]);
        out[at + i] = (under + (c[i] * 255.0 - under) * c[3]) as u8;
    }
}

fn paste(out: &mut [u8], x: u16, y: u16, img: &Image) {
    for (k, &p) in img.px.iter().enumerate() {
        let b = |s: u32| (p >> s & 255) as f32 / 255.0;
        let (px, py) = (k % usize::from(img.w), k / usize::from(img.w));
        lay(
            out,
            i32::from(x) + px as i32,
            i32::from(y) + py as i32,
            [b(16), b(8), b(0), b(24)],
        );
    }
}

/// The whole screen, the X51v held turned: 640 x 480 as the eye sees it
/// (the 2700G decodes the film already turned, and the controls' pictures
/// are kept turned), the film's 16:9 between two black bars, the controls
/// just called by a tap. 1: one glass bar at the foot; 2: the strip at the
/// foot; 3: large orbs over the middle, the place in the lower black bar.
pub(crate) fn full(way: u8) -> Vec<u8> {
    let mut out = vec![0u8; 640 * 480 * 3];
    paste(&mut out, 0, 60, film_part(0, T, 640, 360, 0, 360));
    let name = FILMS[0].name;
    match way {
        1 => {
            paste(&mut out, 12, 388, slab(616, 80, 10.0));
            paste(&mut out, 84, 392, glass_seek(472, PART));
            words(&mut out, 28, 407, b"4:52");
            words(&mut out, 566, 407, b"12:40");
            words(&mut out, 28, 446, name);
            paste(&mut out, 248, 419, orb(40, ORB_SMOKE, Sign::Back));
            paste(&mut out, 297, 414, orb(50, ORB_BLUE, Sign::Pause));
            paste(&mut out, 356, 419, orb(40, ORB_SMOKE, Sign::Next));
            paste(&mut out, 534, 425, side_sign(false, 28));
            paste(&mut out, 584, 425, side_sign(true, 28));
        }
        2 => {
            paste(&mut out, 0, 352, slab(640, 128, 0.0));
            // the strip's own 480 between the two keys
            for x in [0, 240] {
                paste(&mut out, 80 + x, 360, strip(x, 240));
            }
            let (w, h) = (STEP + 14, STRIP_H + 12);
            paste(&mut out, 320 - w / 2, 354, gate(w, h));
            paste(&mut out, 14, 391, orb(50, ORB_BLUE, Sign::Pause));
            paste(&mut out, 586, 402, side_sign(true, 28));
            words(&mut out, 16, 38, name);
            words(&mut out, 520, 38, b"4:52 of 12:40");
        }
        _ => {
            paste(&mut out, 194, 210, orb(60, ORB_SMOKE, Sign::Back));
            paste(&mut out, 275, 195, orb(90, ORB_BLUE, Sign::Pause));
            paste(&mut out, 386, 210, orb(60, ORB_SMOKE, Sign::Next));
            words(&mut out, 16, 38, name);
            paste(&mut out, 540, 18, side_sign(false, 28));
            paste(&mut out, 594, 18, side_sign(true, 28));
            words(&mut out, 16, 456, b"4:52");
            words(&mut out, 582, 456, b"12:40");
            paste(&mut out, 72, 441, glass_seek(500, PART));
        }
    }
    out
}

/// The Videos app itself, its shell's answers made from the mock-ups'
/// films, for the compare with the pages picked.
struct App {
    app: &'static mut rp_app_videos::Videos,
    /// The full screen asked for on the first draw, and refused.
    refuse: bool,
    /// The Sound key tapped on the first draw.
    volume: bool,
    /// Why there is no full screen, as the shell answers it.
    why: &'static str,
    /// The rows of the film's place the app leaves the film, its last ones.
    room: u16,
}

impl App {
    fn new() -> Self {
        let slot = Box::leak(Box::new_uninit());
        let app = rp_app_videos::make_in(slot, rp_app::system::System::DEFAULT);
        Self {
            app,
            refuse: false,
            volume: false,
            why: "",
            room: rp_app_videos::FILM.h,
        }
    }

    fn answer(&mut self, full: bool, cx: &Ctx) {
        use rp_app::Program as _;
        for _ in 0..40 {
            let (asked, body) = if self.app.player_waits() {
                if let Some(a) = self.app.player_ask()
                    && let Some(n) = String::from_utf8_lossy(a.arg.get()).strip_prefix("room ")
                {
                    self.room = n.parse().unwrap();
                }
                let why = self.why;
                (
                    true,
                    format!("p 0 292000 760000 {} 1{why}", u8::from(full)).into_bytes(),
                )
            } else if let Some(a) = self.app.card_ask() {
                let body = match a.what {
                    b"CARDFILMS" => {
                        let mut s = "6 0 1".to_string();
                        for (k, f) in FILMS.iter().enumerate() {
                            let of = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                            let (what, time) = (of(f.what), of(f.time));
                            let n: Vec<&str> = what
                                .split(|c: char| !c.is_ascii_digit())
                                .filter(|s| !s.is_empty())
                                .collect();
                            let (m, sec) = time.split_once(':').unwrap();
                            let secs = m.parse::<u32>().unwrap() * 60 + sec.parse::<u32>().unwrap();
                            let name = of(f.name);
                            s += &format!("\n{k}|+|{secs}|{}|{}|{}|{name}.avi", n[0], n[1], n[2]);
                        }
                        s.into_bytes()
                    }
                    b"CARDFILMPIC" => {
                        let k: usize = String::from_utf8_lossy(a.arg.get()).parse().unwrap();
                        let to16 = |p: &u32| {
                            let (r, g, b) = (p >> 16 & 255, p >> 8 & 255, p & 255);
                            ((r >> 3 << 11 | g >> 2 << 5 | b >> 3) as u16).to_le_bytes()
                        };
                        let small = film_part(k, T, 96, 54, 0, 54);
                        small.px.iter().flat_map(to16).collect()
                    }
                    _ => Vec::new(),
                };
                (true, body)
            } else {
                (false, Vec::new())
            };
            if !asked {
                return;
            }
            self.app.net_answer(true, &body, cx);
        }
    }
}

/// The Sound key of the page's bar tapped.
fn sound_key(app: &mut rp_app_videos::Videos, lay: &'static rp_app_videos::bar::Lay, cx: &Ctx) {
    use rp_app::Program as _;
    let (bar, r) = (rp_app_videos::BAR, lay.rect(rp_app_videos::bar::Key::Sound));
    let (x, y) = (bar.x + r.x + r.w / 2, bar.y + r.y + r.h / 2);
    app.event(rp_app::Event::PenDown { x, y }, cx);
    app.event(rp_app::Event::PenUp { x, y }, cx);
}

impl rp_app::Program for App {
    fn title(&self) -> &'static str {
        self.app.title()
    }
    fn softkeys(&self) -> (&'static str, &'static str) {
        self.app.softkeys()
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        self.app.accent()
    }
    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.answer(false, cx);
        if std::mem::take(&mut self.refuse) {
            self.app
                .event(rp_app::Event::Key(rp_app::Key::SoftRight), cx);
            self.why = "\nNot enough video memory free for full screen";
            self.answer(false, cx);
        }
        if std::mem::take(&mut self.volume) {
            sound_key(self.app, &rp_app_videos::bar::PAGE, cx);
        }
        self.app.draw(f, cx);
        // (what the drawing says to the player: the rows it leaves the film)
        self.answer(false, cx);
        // where the display's own plane lays it, cut from its top
        let r = rp_app_videos::FILM;
        let cut = r.h - self.room;
        for (from, to) in [(cut, r.h / 2), (r.h / 2, r.h)] {
            image(
                f,
                r.x,
                r.y + from,
                film_part(0, T, r.w, r.h, from, to - from),
            );
        }
    }
    fn event(&mut self, _: rp_app::Event, _: &Ctx) -> rp_app::Reply {
        rp_app::Reply::Nothing
    }
}

/// The app's own full screen as the display lays it: its bar, sent as the
/// panel takes it, turned back and blended over the film.
pub(crate) fn full_app(volume: bool) -> Vec<u8> {
    use rp_app::Program as _;
    let cx = &crate::app_mockups::mock_ctx();
    let mut out = vec![0u8; 640 * 480 * 3];
    paste(&mut out, 0, 60, film_part(0, T, 640, 360, 0, 360));
    let mut a = App::new();
    a.answer(false, cx);
    a.app.event(rp_app::Event::Key(rp_app::Key::SoftRight), cx);
    while a.app.player_waits() {
        let _ = a.app.player_ask();
        a.app.net_answer(true, b"p 0 292000 760000 1 1", cx);
    }
    if volume {
        // (turned with the picture: up is to the right; the first finds Play)
        use rp_app::Key;
        for k in [Key::Up, Key::Up, Key::Up, Key::Enter] {
            a.app.event(rp_app::Event::Key(k), cx);
        }
    }
    let q = a.app.card_ask().expect("the bar is sent");
    assert_eq!((q.what, q.arg.get()), (&b"CARDFILMBAR"[..], &b"0 80"[..]));
    let mut b = vec![0u8; 616 * 80 * 2];
    let mut at = 0;
    while at < b.len() {
        let end = (at + 4096).min(b.len());
        at += a.app.net_body(at, &mut b[at..end], cx);
    }
    let (px, py) = rp_app_videos::FULL_AT;
    for (k, p) in b.as_chunks::<2>().0.iter().enumerate() {
        let p = u16::from_le_bytes(*p);
        let of = |s: u32| f32::from(p >> s & 15) / 15.0;
        let (down, col) = (k / 80, k % 80);
        let x = 639 - i32::from(py) - down as i32;
        lay(
            &mut out,
            x,
            i32::from(px) + col as i32,
            [of(8), of(4), of(0), of(12)],
        );
    }
    out
}

/// The Videos app's baked pieces (`apps/videos/data/art.bin`), from the
/// picked mock-ups' own painters, in the order of the app's list.
#[cfg(test)]
pub(crate) fn bar_art() -> Vec<u8> {
    use rp_app_videos::bar::{END, FULL, PAGE, PIECES, SEEK_H};
    // The part (`x`, `y`, `w`, `h`) of a picture.
    let part = |img: &Image, (x, y, w, h): (u16, u16, u16, u16)| -> Vec<u32> {
        let row = |r: u16| usize::from(r) * usize::from(img.w) + usize::from(x);
        (y..y + h)
            .flat_map(|r| img.px[row(r)..row(r) + usize::from(w)].to_vec())
            .collect()
    };
    let whole = |img: &Image| img.px.to_vec();
    let mut out = Vec::new();
    for (w, h) in [PAGE.size, FULL.size] {
        out.push(part(slab(w, h, 10.0), (0, 0, END + 1, h)));
    }
    // the groove unplayed at its far end, played at its near one
    out.push(part(glass_seek(100, 0), (60, 0, 1, SEEK_H)));
    out.push(part(glass_seek(100, 255), (30, 0, 1, SEEK_H)));
    // the bead alone: the bar at nothing, all but the round cut away
    let bead = part(glass_seek(100, 0), (0, 0, SEEK_H, SEEK_H));
    out.push(
        bead.into_iter()
            .enumerate()
            .map(|(k, p)| {
                let of = |v: usize| v as f32 + 0.5 - 9.0;
                let (dx, dy) = (of(k % 18), of(k / 18));
                let a = (8.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                p & 0x00FF_FFFF | (((p >> 24) as f32 * a) as u32) << 24
            })
            .collect(),
    );
    out.push(whole(orb(40, ORB_SMOKE, Sign::Back)));
    out.push(whole(orb(40, ORB_SMOKE, Sign::Next)));
    out.push(whole(orb(50, ORB_BLUE, Sign::Play)));
    out.push(whole(orb(50, ORB_BLUE, Sign::Pause)));
    out.push(whole(side_sign(false, 28)));
    out.push(whole(side_sign(true, 28)));
    let (w, h) = rp_app_videos::bar::LEVEL;
    out.push(part(slab(w, h, 10.0), (0, 0, END + 1, h)));
    for (p, (w, h)) in out.iter().zip(PIECES) {
        assert_eq!(p.len(), usize::from(w) * usize::from(h));
    }
    out.into_iter()
        .flatten()
        .flat_map(u32::to_le_bytes)
        .collect()
}

/// The app's pieces are the mock-ups' own; `RP_BAKE=1` writes them.
#[test]
fn the_videos_bar_is_the_mock_ups_glass() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/videos/data/art.bin");
    let made = bar_art();
    if std::env::var_os("RP_BAKE").is_some() {
        std::fs::write(file, &made).unwrap();
    }
    assert!(
        std::fs::read(file).unwrap() == made,
        "bake it again: RP_BAKE=1"
    );
}

pub(super) fn mocks() -> Vec<Mock> {
    let looks: [super::Look; 4] = [
        (
            "film-a-theater",
            "R1111 A: a dark hall lit by the film, its reflection in the glass floor",
            a_theater,
        ),
        (
            "film-b-edge",
            "R1111 B: the film as wide as the screen, the card's other films under it",
            b_edge,
        ),
        (
            "film-c-shelf",
            "R1111 C: the films in clear cases on glass shelves, the playing one above",
            c_shelf,
        ),
        (
            "film-d-strip",
            "R1111 D: the film's own strip through a lit gate is the seek bar",
            d_strip,
        ),
    ];
    let mut all = Vec::new();
    for (suffix, look) in [
        ("", rp_weather::settings::Appearance::Light),
        ("-dark", rp_weather::settings::Appearance::Dark),
    ] {
        all.push(Mock {
            name: Box::leak(format!("film-app{suffix}").into_boxed_str()),
            what: "R1111 as built: the Videos app itself, to compare with film-b-edge",
            prepare: Box::new(move |s| {
                super::still();
                s.set_appearance(look);
                crate::app_mockups::open(s, App::new());
            }),
        });
        all.push(Mock {
            name: Box::leak(format!("film-app-volume{suffix}").into_boxed_str()),
            what: "The Videos app, its Sound key just tapped",
            prepare: Box::new(move |s| {
                super::still();
                s.set_appearance(look);
                let mut app = App::new();
                app.volume = true;
                crate::app_mockups::open(s, app);
            }),
        });
        all.push(Mock {
            name: Box::leak(format!("film-refused{suffix}").into_boxed_str()),
            what: "R1111: the Videos app, the full screen asked for and refused its memory",
            prepare: Box::new(move |s| {
                super::still();
                s.set_appearance(look);
                let mut app = App::new();
                app.refuse = true;
                crate::app_mockups::open(s, app);
            }),
        });
        for (name, what, draw) in looks {
            all.push(Mock {
                name: Box::leak(format!("{name}{suffix}").into_boxed_str()),
                what,
                prepare: Box::new(move |s| {
                    super::still();
                    s.set_appearance(look);
                    crate::app_mockups::open(s, Page(draw));
                }),
            });
        }
    }
    all
}
