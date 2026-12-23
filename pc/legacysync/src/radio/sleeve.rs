//! A station's sleeve (R1013, the owner's pick H3): its logo in a rounded
//! tile on black glass, as the mock-up (xtask/src/music_mockups/radio.rs,
//! style 3) drew it; a station with no logo, or one this can't read, gets
//! the broadcast's mast and rings in its genre's colors in that tile.
//!
//! Rule 0: the phone apps show a favicon as it came, often 16 px stretched
//! or a dark logo lost on a dark page. Here each logo is area-averaged
//! (no shimmer) into the tile and a dark logo with a clear background gets
//! a light tile under it, so every sleeve reads on black glass.

use super::Logo;

/// The tile's place and size, as parts of the sleeve.
const TILE: (f32, f32, f32) = (0.18, 0.12, 0.64);
const CORNER: f32 = 0.16;

/// A genre's two colors (the mock-ups' own).
#[must_use]
pub fn colors(hue: u8) -> ([f32; 3], [f32; 3]) {
    match hue % 8 {
        0 => ([0.86, 0.26, 0.66], [0.16, 0.62, 0.86]),
        1 => ([0.10, 0.16, 0.36], [0.86, 0.58, 0.20]),
        2 => ([0.12, 0.20, 0.30], [0.62, 0.74, 0.86]),
        3 => ([0.34, 0.24, 0.46], [0.94, 0.62, 0.52]),
        4 => ([0.10, 0.06, 0.30], [0.20, 0.86, 0.78]),
        5 => ([0.56, 0.30, 0.12], [0.94, 0.80, 0.46]),
        6 => ([0.62, 0.08, 0.10], [0.20, 0.22, 0.28]),
        _ => ([0.96, 0.52, 0.10], [0.80, 0.14, 0.32]),
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// How far inside the tile's rounded square (`lu`, `lv`) is: over 0 inside.
fn inside(lu: f32, lv: f32) -> bool {
    if !(0.0..1.0).contains(&lu) || !(0.0..1.0).contains(&lv) {
        return false;
    }
    let (qx, qy) = (
        (lu - 0.5).abs() - (0.5 - CORNER),
        (lv - 0.5).abs() - (0.5 - CORNER),
    );
    !(qx > 0.0 && qy > 0.0 && (qx * qx + qy * qy).sqrt() > CORNER)
}

/// The logo fitted in a `side` square, area-averaged: RGBA in 0..1.
fn fitted(l: &Logo, side: usize) -> Vec<[f32; 4]> {
    let mut out = vec![[0.0; 4]; side * side];
    let big = l.w.max(l.h) as f32;
    let scale = big / side as f32;
    // (the logo centred: its short side's margin)
    let (ox, oy) = ((big - l.w as f32) / 2.0, (big - l.h as f32) / 2.0);
    for ty in 0..side {
        for tx in 0..side {
            let (x0, y0) = (tx as f32 * scale - ox, ty as f32 * scale - oy);
            let (x1, y1) = (x0 + scale, y0 + scale);
            let mut sum = [0.0f32; 4];
            let mut area = 0.0;
            let (sx0, sx1) = (x0.floor().max(0.0) as usize, (x1.ceil() as usize).min(l.w));
            let (sy0, sy1) = (y0.floor().max(0.0) as usize, (y1.ceil() as usize).min(l.h));
            for sy in sy0..sy1 {
                let hy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in sx0..sx1 {
                    let wx = (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let a = wx * hy;
                    let p = l.rgba[sy * l.w + sx];
                    let al = f32::from(p[3]) / 255.0;
                    // (premultiplied: a clear pixel's color counts for none)
                    for c in 0..3 {
                        sum[c] += f32::from(p[c]) / 255.0 * al * a;
                    }
                    sum[3] += al * a;
                    area += a;
                }
            }
            let cover = scale * scale;
            if area > 0.0 && sum[3] > 0.0 {
                out[ty * side + tx] = [
                    sum[0] / sum[3],
                    sum[1] / sum[3],
                    sum[2] / sum[3],
                    sum[3] / cover,
                ];
            }
        }
    }
    out
}

/// The sleeve, `n` by `n`, as RGB bytes: genre `hue`'s colors, `logo` in
/// the tile if there is one.
#[must_use]
pub fn paint(n: usize, hue: u8, logo: Option<&Logo>) -> Vec<u8> {
    let (top, foot) = colors(hue);
    let (tx, ty, tn) = TILE;
    let side = (tn * n as f32).round() as usize;
    let pad = side / 10;
    let fit = logo.map(|l| fitted(l, side - 2 * pad));
    // a dark logo on a clear ground gets a light tile (it'd be lost on glass)
    let light = fit.as_ref().is_some_and(|px| {
        let (mut lum, mut a, mut clear) = (0.0, 0.0, 0usize);
        for p in px {
            lum += (0.3 * p[0] + 0.59 * p[1] + 0.11 * p[2]) * p[3];
            a += p[3];
            clear += usize::from(p[3] < 0.5);
        }
        a > 0.0 && lum / a < 0.35 && clear * 5 > px.len()
    });
    let mut out = Vec::with_capacity(n * n * 3);
    let nf = n as f32;
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / nf, (y as f32 + 0.5) / nf);
            let glass = mix([0.10, 0.11, 0.13], [0.02, 0.02, 0.03], v);
            let (lu, lv) = ((u - tx) / tn, (v - ty) / tn);
            let mut c = glass;
            if inside(lu, lv) {
                c = match &fit {
                    Some(px) => {
                        let ground = if light {
                            [0.93, 0.94, 0.96]
                        } else {
                            mix([0.16, 0.17, 0.20], [0.06, 0.06, 0.08], lv)
                        };
                        let (px_x, px_y) = (
                            (lu * side as f32) as isize - pad as isize,
                            (lv * side as f32) as isize - pad as isize,
                        );
                        let inner = side - 2 * pad;
                        match (usize::try_from(px_x), usize::try_from(px_y)) {
                            (Ok(a), Ok(b)) if a < inner && b < inner => {
                                let p = px[b * inner + a];
                                mix(ground, [p[0], p[1], p[2]], p[3])
                            }
                            _ => ground,
                        }
                    }
                    None => broadcast(top, foot, lu, lv),
                };
                // the tile's rim, lit at its top
                let rim = !inside(lu - 0.012, lv)
                    || !inside(lu + 0.012, lv)
                    || !inside(lu, lv - 0.012)
                    || !inside(lu, lv + 0.012);
                if rim {
                    c = mix(c, [1.0, 1.0, 1.0], if lv < 0.5 { 0.30 } else { 0.12 });
                }
            }
            // the glass's sheen across its upper left
            if v < 0.55 - 0.3 * u {
                c = mix(c, [1.0, 1.0, 1.0], 0.08);
            }
            out.extend(c.map(|k| (k.clamp(0.0, 1.0) * 255.0 + 0.5) as u8));
        }
    }
    out
}

/// The broadcast (no logo): rings from a mast at the tile's foot, in the
/// genre's colors.
fn broadcast(top: [f32; 3], foot: [f32; 3], u: f32, v: f32) -> [f32; 3] {
    let base = mix(top, foot, 0.6 * v + 0.4 * u);
    let (dx, dy) = (u - 0.5, v - 0.80);
    let d = (dx * dx + dy * dy).sqrt();
    let up = dy < 0.0;
    let ring = d > 0.12 && (d * 7.0).fract() < 0.16 && up;
    let mast = v > 0.62 && v < 0.94 && (u - 0.5).abs() < (v - 0.62) * 0.22 + 0.006;
    let lamp = ((u - 0.5).powi(2) + (v - 0.60).powi(2)).sqrt() < 0.03;
    if lamp {
        [1.0, 0.94, 0.80]
    } else if mast {
        mix(base, [1.0, 1.0, 1.0], 0.85)
    } else if ring {
        mix(base, [1.0, 1.0, 1.0], 0.40 * (1.0 - d))
    } else {
        base
    }
}
