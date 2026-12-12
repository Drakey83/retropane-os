//! The standby face's weather glyphs (the owner, 2026-12-11, on the face's
//! mock-up: "This looks good but I want a very simple outline black and
//! white style set of weather icons to show in here along with the temp,
//! this should show up above the clock").
//!
//! **What others do:** Windows Mobile 5 had no face (the light dimmed).
//! Android's always-on display (Pixel's At a Glance) and iOS's always-on
//! and StandBy screens show one monochrome glyph and the temperature
//! above the clock, from a font of drawn icons (SF Symbols, Material
//! Symbols). **Ours:** each icon is a few shapes (a sun, a moon, a cloud
//! as the outline of a union of circles, drops, flakes, a bolt, fog and
//! wind lines) drawn as 3 px white strokes with blended edges into one
//! 72 px picture when the sky changes, kept only while standby is up:
//! no icon file in the image (a drawn pack would be 22 x 5 KB), crisp at
//! any size, and the shapes behind a cloud hidden by the cloud's body as
//! the outline style wants. **Why it wins:** the same glance as a phone's
//! always-on face on a 2005 transflective panel at a twentieth of its
//! light, for a picture made once a sky.

use rp_draw::pics::{Pic, Pics};
use rp_weather::Icon;

/// The glyph's side, px.
pub(crate) const SIDE: u16 = 128;
/// The grid the shapes are drawn on (px about the centre, -36 to 36),
/// scaled to [`SIDE`] (the owner, 2026-12-11: "i want the weather icon
/// fairly big").
const GRID: i32 = 72;
/// A stroke's half width (1/16 px: 1.5 px, a 3 px line).
const HALF: i32 = 32;

/// One shape of a glyph, about the picture's centre in px.
#[derive(Clone, Copy)]
enum Shape {
    /// A circle's outline: centre, radius.
    Ring(i8, i8, i8),
    /// A line: its two ends.
    Line(i8, i8, i8, i8),
    /// A filled dot: centre, radius.
    Dot(i8, i8, i8),
    /// A rain drop: a slanting line from `(x + 3, 14)` to `(x - 2, 26)`,
    /// drawn [`DROP_SHIFT`] left of there.
    Drop(i8),
    /// A crescent moon's outline: centre, radius.
    Moon(i8, i8, i8),
    /// The sun's eight rays round a centre, from radius `.2` to `.3`.
    Rays(i8, i8, i8, i8),
    /// A cloud's outline: centre, size in sixteenths (16 whole); the
    /// shapes before it lie behind it.
    Cloud(i8, i8, u8),
}

/// How far left of its grid place a rain drop is drawn, 1/16 px of the
/// face's 128 (the owner, 2026-12-11: "shift the rain lines over like 3 or
/// 4 pixels to the left ... all 4 lines ... start with 3 pixels").
const DROP_SHIFT: i32 = 3 * 16;

/// The shapes for `icon`, at most eight (`None`: nothing to show).
fn shapes(icon: Icon) -> Option<([Shape; 8], usize)> {
    use Shape::{Cloud, Dot, Drop, Line, Moon, Rays, Ring};
    let none = Ring(0, 0, 0);
    let mut s = [none; 8];
    let mut n = 0;
    let mut put = |x: Shape| {
        s[n] = x;
        n += 1;
    };
    // the sky first (behind), then the cloud, then what falls
    let (day, night, cloud, under) = match icon {
        Icon::ClearDay => (true, false, false, 0),
        Icon::ClearNight => (false, true, false, 0),
        Icon::PartlyDay => (true, false, true, 0),
        Icon::PartlyNight => (false, true, true, 0),
        Icon::Cloudy | Icon::Overcast => (false, false, true, 0),
        Icon::Drizzle | Icon::LightRain => (false, false, true, 1),
        Icon::HeavyRain => (false, false, true, 2),
        Icon::FreezingRain | Icon::Sleet => (false, false, true, 3),
        Icon::ShowersDay => (true, false, true, 1),
        Icon::ShowersNight => (false, true, true, 1),
        Icon::LightSnow => (false, false, true, 4),
        Icon::HeavySnow => (false, false, true, 5),
        Icon::SnowShowersDay => (true, false, true, 4),
        Icon::SnowShowersNight => (false, true, true, 4),
        Icon::Thunder => (false, false, true, 6),
        Icon::ThunderHail => (false, false, true, 7),
        Icon::Fog => {
            for (y, a, b) in [(-12, -22, 22), (0, -26, 18), (12, -18, 24)] {
                put(Line(a, y, b, y));
            }
            return Some((s, n));
        }
        Icon::Windy => {
            for (y, a, b) in [(-12, -26, 14), (0, -26, 24), (12, -26, 8)] {
                put(Line(a, y, b, y));
            }
            put(Ring(14, -18, 6));
            put(Ring(8, 18, 6));
            return Some((s, n));
        }
        Icon::Unknown => return None,
    };
    let falls = under > 0;
    if day {
        if cloud {
            put(Ring(-12, -14, 8));
            put(Rays(-12, -14, 12, 17));
        } else {
            put(Ring(0, 0, 13));
            put(Rays(0, 0, 19, 27));
        }
    }
    if night {
        if cloud {
            put(Moon(-12, -14, 11));
        } else {
            put(Moon(0, 0, 18));
        }
    }
    if cloud {
        match (day || night, falls) {
            (true, false) => put(Cloud(5, 6, 14)),
            (true, true) => put(Cloud(5, -2, 14)),
            (false, false) => put(Cloud(0, 0, 16)),
            (false, true) => put(Cloud(0, -8, 16)),
        }
    }
    // drops slant as rain falls; flakes are dots; the bolt zigzags: each
    // set centred under its cloud (the owner, 2026-12-11: "keep the rain
    // centered unfer the cloud"), the sun's cloud 5 to the right
    let sx: i8 = if day || night { 5 } else { 0 };
    // the drops centred by their span, drawn DROP_SHIFT left of it
    let drop = |x: i8| Drop(sx + x);
    let dot = |x: i8, y: i8| Dot(sx + x, y, 3);
    match under {
        1 => [-7i8, 6].into_iter().for_each(|x| put(drop(x))),
        2 => [-17i8, -6, 5, 16].into_iter().for_each(|x| put(drop(x))),
        3 => {
            put(drop(-9));
            put(dot(8, 20));
        }
        4 => [(-8i8, 20i8), (8, 20)]
            .into_iter()
            .for_each(|(x, y)| put(dot(x, y))),
        5 => [(-14i8, 18i8), (0, 24), (14, 18)]
            .into_iter()
            .for_each(|(x, y)| put(dot(x, y))),
        6 => {
            put(Line(sx + 3, 10, sx - 4, 21));
            put(Line(sx - 4, 21, sx + 5, 21));
            put(Line(sx + 5, 21, sx - 2, 32));
        }
        7 => {
            put(Line(sx - 3, 10, sx - 10, 21));
            put(Line(sx - 10, 21, sx - 1, 21));
            put(Line(sx - 1, 21, sx - 8, 32));
            put(dot(9, 22));
        }
        _ => {}
    }
    Some((s, n))
}

/// The distance (1/16 px) from `(x, y)` to the segment `a`-`b`.
fn to_line(x: i32, y: i32, a: (i32, i32), b: (i32, i32)) -> i32 {
    // 64-bit products: at 128 px a segment's `dx * t` passes 2^31
    let (dx, dy) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
    let (px, py) = (i64::from(x - a.0), i64::from(y - a.1));
    let len2 = (dx * dx + dy * dy).max(1);
    let t = (px * dx + py * dy).clamp(0, len2);
    let (ex, ey) = (px - dx * t / len2, py - dy * t / len2);
    (ex * ex + ey * ey).isqrt() as i32
}

/// The distance (1/16 px) from `(x, y)` to a crescent's edge: the disc
/// `(ox, oy, r)` less the disc `(cx, cy, rc)`. Its two arcs where each is
/// the edge, and near the tips where they meet the larger of the two
/// circles' distances (the plain `outer.max(-cut)` is wrong by the tips
/// and lit a 1 px speck off the moon's at 128 px).
fn to_crescent(x: i32, y: i32, (ox, oy, r): (i32, i32, i32), (cx, cy, rc): (i32, i32, i32)) -> i32 {
    let (d_o, d_c) = (to_point(x, y, ox, oy), to_point(x, y, cx, cy));
    let (outer, cut) = ((d_o - r).abs(), (d_c - rc).abs());
    // the tips: where the two circles cross (a along the centres' line,
    // h either side of it)
    let (ux, uy) = (i64::from(cx - ox), i64::from(cy - oy));
    let dd2 = (ux * ux + uy * uy).max(1);
    let dd = dd2.isqrt().max(1);
    let (r2, rc2) = (i64::from(r) * i64::from(r), i64::from(rc) * i64::from(rc));
    let a = (r2 - rc2 + dd2) / (2 * dd);
    let h = (r2 - a * a).max(0).isqrt();
    let (mx, my) = (i64::from(ox) + a * ux / dd, i64::from(oy) + a * uy / dd);
    let mut d = i32::MAX;
    for sgn in [1, -1] {
        let (tx, ty) = (mx - sgn * h * uy / dd, my + sgn * h * ux / dd);
        d = d.min(to_point(x, y, tx as i32, ty as i32));
    }
    // the outer arc where it lies outside the cut
    if d_o > 0 {
        let (px, py) = (ox + (x - ox) * r / d_o, oy + (y - oy) * r / d_o);
        if to_point(px, py, cx, cy) >= rc {
            d = d.min(outer);
        }
    }
    // the cut's arc where it lies inside the disc
    if d_c > 0 {
        let (px, py) = (cx + (x - cx) * rc / d_c, cy + (y - cy) * rc / d_c);
        if to_point(px, py, ox, oy) <= r {
            d = d.min(cut);
        }
    }
    d
}

/// The distance (1/16 px) from `(x, y)` to `(cx, cy)`.
fn to_point(x: i32, y: i32, cx: i32, cy: i32) -> i32 {
    let (dx, dy) = (x - cx, y - cy);
    (dx * dx + dy * dy).isqrt()
}

/// A cloud's body as a signed distance (1/16 px, negative inside): three
/// bumps and a rounded base, scaled by `k` sixteenths about `(cx, cy)`.
fn cloud(x: i32, y: i32, cx: i32, cy: i32, k: i32) -> i32 {
    let at = |v: i32| v * k * i32::from(SIDE) / GRID;
    let bumps = [(-13, 2, 10), (1, -6, 14), (15, 3, 9)];
    let mut d = i32::MAX;
    for (bx, by, r) in bumps {
        d = d.min(to_point(x, y, cx + at(bx), cy + at(by)) - at(r));
    }
    // the base's top over the bumps' feet (at 10 and 6 it left a notch
    // between them, drawn as two dots inside the cloud)
    let base = to_line(x, y, (cx + at(-13), cy + at(8)), (cx + at(15), cy + at(8)));
    d.min(base - at(8))
}

/// A stroke's coverage (0 to 16) at distance `d` from its line.
const fn stroke(d: i32) -> i32 {
    let c = HALF + 8 - d.abs();
    if c < 0 {
        0
    } else if c > 16 {
        16
    } else {
        c
    }
}

/// The glyph for `icon` in `color` (its alpha scaled by the coverage),
/// or `None` for no sky or no room.
#[cfg(test)]
pub(crate) fn glyph(pics: &Pics<'_>, icon: Icon, color: u32) -> Option<Pic> {
    shapes(icon)?;
    let pic = pics.alloc(SIDE, SIDE)?;
    draw(pics, pic, icon, color).then_some(pic)
}

/// Draws `icon`'s glyph into `pic` (the face's own slot, [`SIDE`]
/// square, renewed first: a picture once read is final); `false` for no
/// sky or a stale handle.
pub(crate) fn draw(pics: &Pics<'_>, pic: Pic, icon: Icon, color: u32) -> bool {
    let Some((list, n)) = shapes(icon) else {
        return false;
    };
    let s = i32::from(SIDE);
    let mid = s * 8;
    let p = |v: i8| mid + i32::from(v) * 16 * s / GRID;
    let r16 = |v: i8| i32::from(v) * 16 * s / GRID;
    // the cloud's place among the shapes: those before it lie behind
    let cloud_at = list[..n].iter().position(|x| matches!(x, Shape::Cloud(..)));
    pics.write(pic, |px| {
        for y in 0..s {
            for x in 0..s {
                let (fx, fy) = (x * 16 + 8, y * 16 + 8);
                let body = match cloud_at.map(|i| list[i]) {
                    Some(Shape::Cloud(cx, cy, k)) => cloud(fx, fy, p(cx), p(cy), i32::from(k)),
                    _ => i32::MAX,
                };
                let mut c = 0;
                for (i, sh) in list[..n].iter().enumerate() {
                    // behind the cloud: hidden by its body and its line
                    if cloud_at.is_some_and(|k| i < k) && body < HALF {
                        continue;
                    }
                    let cov = match *sh {
                        Shape::Ring(cx, cy, r) => stroke(to_point(fx, fy, p(cx), p(cy)) - r16(r)),
                        Shape::Line(ax, ay, bx, by) => {
                            stroke(to_line(fx, fy, (p(ax), p(ay)), (p(bx), p(by))))
                        }
                        Shape::Drop(x) => stroke(to_line(
                            fx + DROP_SHIFT,
                            fy,
                            (p(x + 3), p(14)),
                            (p(x - 2), p(26)),
                        )),
                        Shape::Dot(cx, cy, r) => {
                            (r16(r) + 8 - to_point(fx, fy, p(cx), p(cy))).clamp(0, 16)
                        }
                        Shape::Moon(cx, cy, r) => {
                            // the disc less a disc set up and to the right
                            let (ox, oy, rr) = (p(cx), p(cy), r16(r));
                            stroke(to_crescent(
                                fx,
                                fy,
                                (ox, oy, rr),
                                (ox + rr * 5 / 8, oy - rr / 2, rr * 7 / 8),
                            ))
                        }
                        Shape::Rays(cx, cy, r0, r1) => {
                            // eight rays, every 45 degrees (cos 45 as 181/256)
                            let mut best = 0;
                            for (ux, uy) in [
                                (256, 0),
                                (181, 181),
                                (0, 256),
                                (-181, 181),
                                (-256, 0),
                                (-181, -181),
                                (0, -256),
                                (181, -181),
                            ] {
                                let a = (p(cx) + r16(r0) * ux / 256, p(cy) + r16(r0) * uy / 256);
                                let b = (p(cx) + r16(r1) * ux / 256, p(cy) + r16(r1) * uy / 256);
                                best = best.max(stroke(to_line(fx, fy, a, b)));
                            }
                            best
                        }
                        Shape::Cloud(..) => stroke(body),
                    };
                    c = c.max(cov);
                }
                px[(y * s + x) as usize] = if c == 0 {
                    0
                } else {
                    (color & 0x00FF_FFFF) | (((color >> 24) * c as u32 / 16) << 24)
                };
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_glyph_has_a_stray_speck() {
        // The owner, 2026-12-11: "no stray dots" (the first cloud drew two
        // inside itself where its bumps met its base). Every lit island of
        // every glyph is a real stroke: none under 12 px.
        extern crate std;
        use std::{boxed::Box, vec, vec::Vec};
        const CLASSES: [(u16, u16, u8); 1] = [(SIDE, SIDE, 1)];
        let pics = Pics::new(
            Box::leak(vec![0; Pics::words(&CLASSES)].into_boxed_slice()),
            &CLASSES,
        );
        let n = usize::from(SIDE);
        let mut bad = false;
        for id in 1..=22u8 {
            let icon = Icon::from_id(id);
            let Some(pic) = glyph(&pics, icon, 0xFFFF_FFFF) else {
                assert_eq!(icon, Icon::Unknown);
                continue;
            };
            let lit: Vec<bool> = pics
                .read(pic, |px| px.iter().map(|p| p >> 24 >= 0x40).collect())
                .unwrap();
            let mut seen = vec![false; n * n];
            for start in 0..n * n {
                if !lit[start] || seen[start] {
                    continue;
                }
                let (mut size, mut stack) = (0, vec![start]);
                seen[start] = true;
                while let Some(i) = stack.pop() {
                    size += 1;
                    let (x, y) = (i % n, i / n);
                    for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx < 0 || ny < 0 || nx >= n as i32 || ny >= n as i32 {
                            continue;
                        }
                        let j = ny as usize * n + nx as usize;
                        if lit[j] && !seen[j] {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                }
                if size < 12 {
                    std::println!("SPECK {icon:?} {size} px at ({}, {})", start % n, start / n);
                    bad = true;
                }
            }
            pics.free(pic);
        }
        assert!(!bad, "a glyph has a stray speck");
    }

    #[test]
    fn rain_snow_and_bolts_sit_centred_under_their_cloud() {
        // The owner, 2026-12-11: "keep the rain centered unfer the cloud".
        // What falls spans as far left of the cloud's middle as right of
        // it, to within a unit (the grid's px, 1.8 on the face).
        for id in 1..=22u8 {
            let icon = Icon::from_id(id);
            let Some((list, n)) = shapes(icon) else {
                continue;
            };
            let Some(at) = list[..n].iter().position(|x| matches!(x, Shape::Cloud(..))) else {
                continue;
            };
            let Shape::Cloud(cx, _, k) = list[at] else {
                unreachable!()
            };
            // the cloud's middle: its reach, 23 left and 24 right of x
            let mid2 = 2 * i32::from(cx) + i32::from(k) / 16;
            let (mut lo, mut hi) = (i32::MAX, i32::MIN);
            for sh in &list[at + 1..n] {
                let (a, b) = match *sh {
                    // a drop by its grid span (DROP_SHIFT is the owner's
                    // eye, drawn on top)
                    Shape::Drop(x) => (i32::from(x) - 2, i32::from(x) + 3),
                    Shape::Line(ax, _, bx, _) => (i32::from(ax.min(bx)), i32::from(ax.max(bx))),
                    Shape::Dot(x, _, r) => (i32::from(x - r), i32::from(x + r)),
                    _ => continue,
                };
                (lo, hi) = (lo.min(a), hi.max(b));
            }
            if lo > hi {
                continue;
            }
            assert!(
                (lo + hi - mid2).abs() <= 2,
                "{icon:?}: falls {lo}..{hi}, cloud's middle {}",
                mid2 / 2
            );
        }
    }

    #[test]
    fn every_sky_but_unknown_has_a_glyph_that_fits() {
        for id in 1..=22u8 {
            let icon = Icon::from_id(id);
            let got = shapes(icon);
            assert_eq!(got.is_none(), icon == Icon::Unknown, "{icon:?}");
            let Some((s, n)) = got else { continue };
            assert!(n > 0 && n <= s.len());
            // every shape inside the picture with its stroke
            let half = GRID / 2 - 2;
            for sh in &s[..n] {
                let (x, y, r) = match *sh {
                    Shape::Ring(x, y, r) | Shape::Dot(x, y, r) | Shape::Moon(x, y, r) => (x, y, r),
                    Shape::Rays(x, y, _, r) => (x, y, r),
                    Shape::Line(ax, ay, bx, by) => {
                        assert!(i32::from(ax.abs().max(bx.abs())) <= half, "{icon:?}");
                        assert!(i32::from(ay.abs().max(by.abs())) <= half, "{icon:?}");
                        continue;
                    }
                    Shape::Drop(x) => {
                        let x = i32::from(x);
                        assert!(x - 4 >= -half && x + 3 <= half, "{icon:?}");
                        continue;
                    }
                    // the cloud's reach: 23 px left, 24 right, 20 up, 16 down
                    Shape::Cloud(x, y, k) => {
                        let k = i32::from(k);
                        let (x, y) = (i32::from(x), i32::from(y));
                        assert!(
                            x - 23 * k / 16 >= -half && x + 24 * k / 16 <= half,
                            "{icon:?}"
                        );
                        assert!(
                            y - 20 * k / 16 >= -half && y + 16 * k / 16 <= half,
                            "{icon:?}"
                        );
                        continue;
                    }
                };
                let (x, y, r) = (i32::from(x), i32::from(y), i32::from(r));
                assert!(x.abs() + r <= half && y.abs() + r <= half, "{icon:?}");
            }
        }
    }

    #[test]
    fn a_stroke_is_three_pixels_with_blended_edges() {
        assert_eq!(stroke(0), 16);
        assert_eq!(stroke(HALF - 8), 16, "a px inside the edge: solid");
        assert_eq!(stroke(HALF + 8), 0, "a px past it: clear");
        assert!((1..16).contains(&stroke(HALF)), "the edge blended");
    }

    #[test]
    fn the_cloud_is_negative_inside_and_positive_outside() {
        let (c, k) = (0, 16);
        assert!(cloud(0, 0, c, c, k) < 0, "its middle");
        let far = 30 * 16 * i32::from(SIDE) / GRID;
        assert!(cloud(0, -far, c, c, k) > 0, "above it");
        assert!(cloud(-far, 0, c, c, k) > 0, "left of it");
    }
}
