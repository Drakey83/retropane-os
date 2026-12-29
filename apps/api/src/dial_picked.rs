//! The dials as the user picked them (R1146, 4A), whole: what the ones
//! painted in pieces are held to. For the checks alone.

use crate::Argb;
use crate::kit::mix;

/// What a dial shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dial {
    /// The time, in minutes from midnight.
    Clock(u16),
    /// A share, 0 to 100.
    Gauge(u8),
}

/// sin of 0 to 90 degrees by 6, times 16384.
const SIN: [i32; 16] = [
    0, 1713, 3406, 5063, 6664, 8192, 9630, 10963, 12176, 13255, 14189, 14968, 15582, 16026, 16294,
    16384,
];

/// sin of `a` tenths of a degree, times 16384.
fn sin(a: i32) -> i32 {
    let a = a.rem_euclid(3600);
    let (a, sign) = if a >= 1800 { (a - 1800, -1) } else { (a, 1) };
    let a = if a > 900 { 1800 - a } else { a };
    let (i, part) = ((a / 60) as usize, a % 60);
    let next = SIN[(i + 1).min(15)];
    sign * (SIN[i] + (next - SIN[i]) * part / 60)
}

/// The way `a` tenths of a degree clockwise from twelve points.
fn way(a: i32) -> (i32, i32) {
    (sin(a), -sin(a + 900))
}

/// The root of `n`, `n` under 2^26.
fn root(n: i32) -> i32 {
    if n <= 0 {
        return 0;
    }
    let mut r = 1 << ((33 - n.leading_zeros()) / 2);
    for _ in 0..4 {
        r = (r + n / r) / 2;
    }
    r
}

/// `c` laid over the opaque `base` at `a` (0-255).
fn over(base: Argb, c: Argb, a: i32) -> Argb {
    let keep = base & 0xFF00_0000;
    mix(base, c, a.clamp(0, 255) as u8) & 0x00FF_FFFF | keep
}

/// A mark or a hand on the face `side` across: from `from` to `to` (1/16
/// px from the middle) that `way`, `wide` at its foot and `tip` at its
/// point (half widths), its edges blended.
struct Bar {
    way: (i32, i32),
    from: i32,
    to: i32,
    wide: i32,
    tip: i32,
    color: Argb,
    strength: i32,
    /// Moved this far (its shadow).
    off: i32,
}

impl Bar {
    fn draw(&self, px: &mut [Argb], side: i32) {
        let (ux, uy) = self.way;
        let end = |r: i32| {
            (
                ((r * ux) >> 14) + side * 8 + self.off,
                ((r * uy) >> 14) + side * 8 + self.off,
            )
        };
        let ((x0, y0), (x1, y1)) = (end(self.from), end(self.to));
        let pad = self.wide + 16;
        let span = |a: i32, b: i32| {
            let lo = ((a.min(b) - pad) >> 4).max(0);
            lo..((a.max(b) + pad) / 16 + 1).min(side)
        };
        let long = (self.to - self.from).max(1);
        for y in span(y0, y1) {
            for x in span(x0, x1) {
                let (dx, dy) = (
                    x * 16 + 8 - side * 8 - self.off,
                    y * 16 + 8 - side * 8 - self.off,
                );
                let along = (dx * ux + dy * uy) >> 14;
                let aside = ((dx * uy - dy * ux) >> 14).abs();
                let gone = (along - self.from).clamp(0, long);
                let w = self.wide - (self.wide - self.tip) * gone / long;
                let cover = (w + 8 - aside).clamp(0, 16)
                    * (along - self.from + 8).clamp(0, 16)
                    * (self.to + 8 - along).clamp(0, 16);
                if cover > 0 {
                    let p = &mut px[(y * side + x) as usize];
                    *p = over(*p, self.color, self.strength * cover / 4096);
                }
            }
        }
    }
}

/// A dial `side` pixels across painted into `px`.
pub fn paint(px: &mut [Argb], side: u16, light: bool, what: Dial) {
    let n = i32::from(side);
    if px.len() < usize::from(side) * usize::from(side) || n < 32 {
        return;
    }
    let half = n * 8;
    let part = |p: i32| half * p / 100;
    let (ink, blue) = if light {
        (0xFF1A_1F29, 0xFF0D_61C7)
    } else {
        (0xFFE6_F0FF, 0xFF5C_C7FF)
    };
    let sq = |v: i32| v * v;
    let (rim, arc) = (part(91), (part(70), part(82)));
    // One over the square of the half, for the share of the way out.
    let inv = (1 << 22) / (sq(half) >> 6);
    // The arc: three quarters round from lower left, lit as far as full.
    let (start, end, full) = match what {
        Dial::Gauge(v) => (
            way(2250),
            way(1350),
            Some((way(2250 + i32::from(v.min(100)) * 27), v)),
        ),
        Dial::Clock(_) => ((0, 0), (0, 0), None),
    };
    let turns = |a: (i32, i32), x: i32, y: i32| (a.0 >> 4) * y - (a.1 >> 4) * x;
    for y in 0..n {
        let dy = y * 16 + 8 - half;
        let v = dy * 256 / half;
        for x in 0..n {
            let dx = x * 16 + 8 - half;
            let d2 = dx * dx + dy * dy;
            let at = (y * n + x) as usize;
            if d2 >= sq(half) {
                px[at] = 0;
                continue;
            }
            let q = ((d2 >> 6) * inv) >> 14;
            // the face: paper or black glass, lit from above
            let mut c = if light {
                let k = 247 - ((36 * (256 + v)) >> 9) - ((41 * ((((q * q) >> 8) * q) >> 8)) >> 8);
                0xFF00_0000 | (((k * 251) >> 8) << 16 | ((k * 253) >> 8) << 8 | k) as u32
            } else {
                let k = 11 + ((18 * ((256 - v) / 2) * (256 - q)) >> 16);
                0xFF00_0000 | (((k * 218) >> 8) << 16 | k << 8 | ((k * 358) >> 8)) as u32
            };
            if let Some((lit, v)) = full
                && d2 > sq(arc.0 - 16)
                && d2 < sq(arc.1 + 16)
                && (turns(start, dx, dy) >= 0 || turns(end, dx, dy) <= 0)
            {
                let d = root(d2);
                let cover = (d - arc.0 + 8).clamp(0, 16) * (arc.1 + 8 - d).clamp(0, 16);
                let from = turns(start, dx, dy) >= 0;
                let to = turns(lit, dx, dy) <= 0;
                // (past half round the two halves are joined, not met)
                let on = v > 0 && if v <= 66 { from && to } else { from || to };
                let (ink, a) = if on { (blue, 236) } else { (ink, 40) };
                c = over(c, ink, a * cover / 256);
            }
            if d2 > sq(rim - 16) {
                let d = root(d2).max(1);
                // turned metal: two bright sides, dark at its two edges
                let cos = ((dx * 159 - dy * 201) / d).abs().min(256);
                let k = 92 + ((154 * ((((cos * cos) >> 8) * cos) >> 8)) >> 8);
                let edge = (half - d).min(d - rim).clamp(0, 24);
                let k = (k * (100 + 156 * edge / 24)) >> 8;
                let metal = 0xFF00_0000
                    | ((k * 248) >> 8 << 16 | k << 8 | ((k * 266) >> 8).min(255)) as u32;
                c = over(c, metal, (d - rim + 8).clamp(0, 16) * 255 / 16);
                let a = (half - d).clamp(0, 16) as u32 * 255 / 16;
                c = c & 0x00FF_FFFF | a << 24;
            }
            px[at] = c;
        }
    }
    let mark = |a: i32, from: i32, to: i32, wide: i32, color: Argb, strength: i32| Bar {
        way: way(a),
        from,
        to,
        wide,
        tip: wide,
        color,
        strength,
        off: 0,
    };
    match what {
        Dial::Clock(m) => {
            for k in 0..60 {
                let b = if k % 5 == 0 {
                    mark(k * 60, part(72), part(84), 24, ink, 242)
                } else {
                    mark(k * 60, part(79), part(84), 9, ink, 140)
                };
                b.draw(px, n);
            }
            let m = i32::from(m);
            // the hour hand, then the minute's over it, each its shadow first
            for (a, to, wide) in [(m % 720 * 5, 50, 6), (m % 60 * 60, 74, 4)] {
                for shadow in [true, false] {
                    Bar {
                        way: way(a),
                        from: -part(14),
                        to: part(to),
                        wide: part(wide).max(16),
                        tip: part(wide) / 2,
                        color: if shadow { 0xFF00_0000 } else { ink },
                        strength: if shadow { 72 } else { 255 },
                        off: if shadow { 36 } else { 0 },
                    }
                    .draw(px, n);
                }
            }
            mark(0, -part(5), part(5), part(5), blue, 255).draw(px, n);
        }
        Dial::Gauge(_) => {
            for k in 0..=10 {
                mark(2250 + k * 270, part(58), part(66), 12, ink, 180).draw(px, n);
            }
        }
    }
    // the domed glass over it all: a soft light across its top
    let top = if light { 140 } else { 61 };
    for y in 0..n / 2 {
        let v = (y * 16 + 8 - half) * 256 / half;
        let ey = (v + 133) * 256 / 108;
        let a = (top * (256 - ((v + 241) * 256 / 215).clamp(0, 256))) >> 8;
        for x in 0..n {
            let ex = (x * 16 + 8 - half) * 320 / half;
            if ex * ex + ey * ey < 65_536 {
                let p = &mut px[(y * n + x) as usize];
                *p = over(*p, 0xFFFF_FFFF, a);
            }
        }
    }
}
