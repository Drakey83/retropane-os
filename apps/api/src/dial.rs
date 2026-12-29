//! The instruments' faces (the pick 4A, R1146): a dial under domed glass
//! with a turned metal rim, a clock's marks and hands or a gauge's arc.
//!
//! Iterate, don't imitate (rule 0): Vista's gadgets carried their faces as
//! pictures (the first estimate here was 60 KB of ROM for ours). These are
//! painted by whole numbers alone into one picture when their value
//! changes: a root only where a rim or an arc is, a hand or a mark only in
//! its own box, the light and the dark look from the same few lines.
//!
//! A whole face a gauge was the first draft: four of them were 306 KB of
//! room of their own, there whether or not a dial was placed. The gauges
//! now share one face; what differs, the lit arc, is two 4-bit masks of 9
//! KB: the arc in its blue, and the glass's shine on it in the lightest
//! blue that makes, so a mask's 16 steps are spent on the shine's own small
//! range (in white they were 17 levels apart: off by up to 19 from the dial
//! the user picked). Each picture is painted in pieces ([`Part`]) that fit
//! slots other programs have, one a step.

use crate::Argb;
use crate::kit::mix;

/// The clock's side.
pub const CLOCK: u16 = 156;
/// A gauge's side.
pub const GAUGE: u16 = 132;
/// A mask's words a row (eight pixels each, four more than the gauge has).
pub const MASK: u16 = GAUGE.div_ceil(8);

/// A piece of the instruments, as it is painted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// The clock at a minute of the day, its third `0`, `1` or `2`.
    Clock(u16, u8),
    /// The gauges' face, its left half or its right.
    Face(u8),
    /// The lit arc at a share, 0 to 100, as coverage.
    Arc(u8),
    /// The glass's shine on that arc, as coverage.
    Shine(u8),
}

impl Part {
    /// Its picture's size, in words.
    #[must_use]
    pub const fn size(self) -> (u16, u16) {
        match self {
            Self::Clock(..) => (CLOCK / 3, CLOCK),
            Self::Face(_) => (GAUGE / 2, GAUGE),
            Self::Arc(_) | Self::Shine(_) => (MASK, GAUGE),
        }
    }

    /// Painted into `px`, [`Self::size`] of it.
    pub fn paint(self, px: &mut [Argb], light: bool) {
        let (w, h) = self.size();
        if px.len() < usize::from(w) * usize::from(h) {
            return;
        }
        match self {
            Self::Clock(m, k) => disc(px, CLOCK, light, (i32::from(k), w), Some(m)),
            Self::Face(k) => disc(px, GAUGE, light, (i32::from(k), w), None),
            Self::Arc(v) => arc(px, v),
            Self::Shine(v) => shine(px, v),
        }
    }
}

/// The glass's strongest light on a dial, of 255.
const fn top(light: bool) -> i32 {
    if light { 140 } else { 61 }
}

/// The arc's color, its lightest under the glass's shine, and the unlit
/// ring's near enough (what the arc comes up from).
#[must_use]
pub const fn arc_colors(light: bool) -> [Argb; 3] {
    let (arc, ring) = if light {
        (0xFF0D_61C7, 0xFFCF_D0D3)
    } else {
        (0xFF5C_C7FF, 0xFF2E_3339)
    };
    [arc, mix(arc, 0xFFFF_FFFF, top(light) as u8), ring]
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
    /// Into `px`, the columns of a `side` face from `x0`, `cols` of them.
    fn draw(&self, px: &mut [Argb], side: i32, left: i32, cols: i32) {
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
            let xs = span(x0, x1);
            for x in xs.start.max(left)..xs.end.min(left + cols) {
                let (dx, dy) = (
                    x * 16 + 8 - side * 8 - self.off,
                    y * 16 + 8 - side * 8 - self.off,
                );
                let aside = ((dx * uy - dy * ux) >> 14).abs();
                // (past its edge: told before the divide, which the
                // PXA270 has no instruction for)
                if aside >= self.wide.max(self.tip) + 8 {
                    continue;
                }
                let along = (dx * ux + dy * uy) >> 14;
                let gone = (along - self.from).clamp(0, long);
                let w = self.wide - (self.wide - self.tip) * gone / long;
                let cover = (w + 8 - aside).clamp(0, 16)
                    * (along - self.from + 8).clamp(0, 16)
                    * (self.to + 8 - along).clamp(0, 16);
                if cover > 0 {
                    let p = &mut px[(y * cols + x - left) as usize];
                    *p = over(*p, self.color, self.strength * cover / 4096);
                }
            }
        }
    }
}

/// `v` squared.
const fn sq(v: i32) -> i32 {
    v * v
}

/// `p` hundredths of the half `half`.
const fn part(half: i32, p: i32) -> i32 {
    half * p / 100
}

/// The gauge's half in 1/16 px, and its ring's inner and outer edge.
const HALF: i32 = GAUGE as i32 * 8;
const RING: (i32, i32) = (part(HALF, 70), part(HALF, 82));

fn turns(a: (i32, i32), x: i32, y: i32) -> i32 {
    (a.0 >> 4) * y - (a.1 >> 4) * x
}

/// How much of the pixel (`dx`, `dy`) from the gauge's middle the arc's
/// ring covers, of 256 (the open quarter at its foot none).
fn ring(dx: i32, dy: i32, ends: [(i32, i32); 2]) -> i32 {
    let d2 = dx * dx + dy * dy;
    if d2 <= sq(RING.0 - 16)
        || d2 >= sq(RING.1 + 16)
        || (turns(ends[0], dx, dy) < 0 && turns(ends[1], dx, dy) > 0)
    {
        return 0;
    }
    let d = root(d2);
    (d - RING.0 + 8).clamp(0, 16) * (RING.1 + 8 - d).clamp(0, 16)
}

/// The two ends of the gauge's sweep: three quarters round from lower left.
fn ends() -> [(i32, i32); 2] {
    [way(2250), way(1350)]
}

/// The domed glass over a face: how strong its soft light is at pixel
/// (`x`, `y`), of its strongest, `top`.
fn gloss(x: i32, y: i32, half: i32, top: i32) -> i32 {
    let ex = (x * 16 + 8 - half) * 320 / half;
    let (ey, a) = gloss_row(y, half, top);
    if ex * ex + ey >= 65_536 { 0 } else { a }
}

/// What a row of it shares: how far down it is, squared (65,536 and more:
/// none of it there), and its strength.
fn gloss_row(y: i32, half: i32, top: i32) -> (i32, i32) {
    if y * 16 >= half {
        return (65_536, 0);
    }
    let v = (y * 16 + 8 - half) * 256 / half;
    let a = (top * (256 - ((v + 241) * 256 / 215).clamp(0, 256))) >> 8;
    (sq((v + 133) * 256 / 108), a)
}

/// Eight pixels' coverage a word, the first pixel in the high half of the
/// first byte (`Cmd::Cover`): `f(x, y)` of 255, to the nearest of 16 steps.
fn mask(px: &mut [Argb], mut f: impl FnMut(i32, i32) -> i32) {
    for (y, row) in (0..).zip(px.chunks_exact_mut(usize::from(MASK))) {
        for (k, w) in (0..).zip(row) {
            *w = 0;
            for n in 0..8 {
                let c = f(k * 8 + n, y).clamp(0, 255) as u32;
                *w |= (c / 17) << (n / 2 * 8 + (1 - n % 2) * 4);
            }
        }
    }
}

/// How much of pixel (`x`, `y`) the arc lit as far as `lit` covers, of 256.
fn arc_at(x: i32, y: i32, v: u8, ends: [(i32, i32); 2], lit: (i32, i32)) -> i32 {
    let (dx, dy) = (x * 16 + 8 - HALF, y * 16 + 8 - HALF);
    // (most of the mask is not its ring: told first)
    let d2 = dx * dx + dy * dy;
    if d2 <= sq(RING.0 - 16) || d2 >= sq(RING.1 + 16) {
        return 0;
    }
    let (from, to) = (turns(ends[0], dx, dy) >= 0, turns(lit, dx, dy) <= 0);
    // (past half round the two halves are joined, not met)
    let on = if v <= 66 { from && to } else { from || to };
    if on && v > 0 { ring(dx, dy, ends) } else { 0 }
}

/// The shine's coverage where the arc's is `c`, of 255 (the same in both
/// looks: of the look's strongest), as the mask's step it is drawn at: the
/// arc's own is made to fit that, not what it was rounded from.
fn shine_on(x: i32, y: i32, c: i32) -> i32 {
    if c == 0 {
        return 0;
    }
    (gloss(x, y, HALF, 255) * c / 255 + 8) / 17 * 17
}

fn arc(px: &mut [Argb], v: u8) {
    let ends = ends();
    let lit = way(2250 + i32::from(v.min(100)) * 27);
    mask(px, |x, y| {
        let c = 236 * arc_at(x, y, v, ends, lit) / 256;
        if c == 0 {
            return 0;
        }
        // (the shine is laid over it, and takes its share of what is under:
        // at a soft edge this one covers so much less that the two leave as
        // much of the face as the arc alone would)
        let left = 255 - shine_on(x, y, c);
        255 - (255 - c) * 255 / left + 8
    });
}

/// The glass's shine on the lit arc at share `v`: how much of the way to
/// [`arc_colors`]'s lightest each pixel is.
fn shine(px: &mut [Argb], v: u8) {
    let ends = ends();
    let lit = way(2250 + i32::from(v.min(100)) * 27);
    mask(px, |x, y| {
        shine_on(x, y, 236 * arc_at(x, y, v, ends, lit) / 256)
    });
}

/// A face `side` pixels across: the `k`th strip of its columns, `cols`
/// wide, painted into `px`; the clock's with its marks and its hands at
/// `minute`, a gauge's with its unlit ring.
fn disc(px: &mut [Argb], side: u16, light: bool, (k, cols): (i32, u16), minute: Option<u16>) {
    let (n, cols) = (i32::from(side), i32::from(cols));
    let left = k * cols;
    let half = n * 8;
    let ink = if light { 0xFF1A_1F29 } else { 0xFFE6_F0FF };
    let rim = part(half, 91);
    // One over the square of the half, for the share of the way out.
    let inv = (1 << 22) / (sq(half) >> 6);
    let ends = ends();
    for y in 0..n {
        let dy = y * 16 + 8 - half;
        let v = dy * 256 / half;
        for x in left..left + cols {
            let dx = x * 16 + 8 - half;
            let d2 = dx * dx + dy * dy;
            let at = (y * cols + x - left) as usize;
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
            if minute.is_none() {
                let on = ring(dx, dy, ends);
                if on > 0 {
                    c = over(c, ink, 40 * on / 256);
                }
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
                c = c & 0x00FF_FFFF | rim_alpha(half, d) << 24;
            }
            px[at] = c;
        }
    }
    let bar = |a: i32, from: i32, to: i32, wide: i32, color: Argb, strength: i32| Bar {
        way: way(a),
        from,
        to,
        wide,
        tip: wide,
        color,
        strength,
        off: 0,
    };
    let p = |v: i32| part(half, v);
    if let Some(m) = minute {
        for k in 0..60 {
            let b = if k % 5 == 0 {
                bar(k * 60, p(72), p(84), 24, ink, 242)
            } else {
                bar(k * 60, p(79), p(84), 9, ink, 140)
            };
            b.draw(px, n, left, cols);
        }
        let m = i32::from(m);
        // the hour hand, then the minute's over it, each its shadow first
        for (a, to, wide) in [(m % 720 * 5, 50, 6), (m % 60 * 60, 74, 4)] {
            for shadow in [true, false] {
                Bar {
                    way: way(a),
                    from: -p(14),
                    to: p(to),
                    wide: p(wide).max(16),
                    tip: p(wide) / 2,
                    color: if shadow { 0xFF00_0000 } else { ink },
                    strength: if shadow { 72 } else { 255 },
                    off: if shadow { 36 } else { 0 },
                }
                .draw(px, n, left, cols);
            }
        }
        let blue = arc_colors(light)[0];
        bar(0, -p(5), p(5), p(5), blue, 255).draw(px, n, left, cols);
    } else {
        for k in 0..=10 {
            bar(2250 + k * 270, p(58), p(66), 12, ink, 180).draw(px, n, left, cols);
        }
    }
    // the domed glass over it all: a soft light across its top
    // (a column's divide once, a row's once: not three a pixel)
    let mut across = [0; GAUGE as usize / 2];
    for (x, e) in (left..).zip(&mut across) {
        *e = sq((x * 16 + 8 - half) * 320 / half);
    }
    for (y, row) in (0..n / 2).zip(px.chunks_exact_mut(cols as usize)) {
        let (ey, a) = gloss_row(y, half, top(light));
        for (p, ex) in row.iter_mut().zip(&across) {
            if a > 0 && ex + ey < 65_536 {
                *p = over(*p, 0xFFFF_FFFF, a);
            }
        }
    }
}

/// The disc's own edge, `d` from the middle, of 255.
fn rim_alpha(half: i32, d: i32) -> u32 {
    (half - d).clamp(0, 16) as u32 * 255 / 16
}

/// The strip `k` of a face `side` across, painted before, at `lit` of 255:
/// only how much shows changes, so a face comes up without being painted
/// again.
pub fn show(px: &mut [Argb], side: u16, (k, cols): (u8, u16), lit: u8) {
    let (n, cols) = (i32::from(side), i32::from(cols));
    let (half, left) = (n * 8, i32::from(k) * cols);
    let lit = u32::from(lit);
    let (inner, outer) = (sq(half - 16), sq(half));
    for (y, row) in (0..n).zip(px.chunks_exact_mut(cols as usize)) {
        let dy = y * 16 + 8 - half;
        for (x, p) in (left..).zip(row) {
            let dx = x * 16 + 8 - half;
            let d2 = dx * dx + dy * dy;
            let a = if d2 <= inner {
                lit
            } else if d2 >= outer {
                continue;
            } else {
                rim_alpha(half, root(d2)) * lit / 255
            };
            *p = *p & 0x00FF_FFFF | a << 24;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::dial_picked as picked;
    use std::{vec, vec::Vec};

    /// A face whole again from its strips.
    fn joined(side: u16, strips: u8, light: bool, f: impl Fn(u8) -> Part) -> Vec<Argb> {
        let (n, w) = (usize::from(side), usize::from(side) / usize::from(strips));
        let mut out = vec![0; n * n];
        for k in 0..strips {
            let mut px = vec![0xDEAD_BEEF; w * n];
            f(k).paint(&mut px, light);
            for y in 0..n {
                let x = usize::from(k) * w;
                out[y * n + x..][..w].copy_from_slice(&px[y * w..][..w]);
            }
        }
        out
    }

    /// What a piece costs against Contacts' old discs, whose time on the
    /// X51v is known (today-0134: 55,000 pixels, a root each, in under
    /// 100 ms): every piece under 8 ms at that rate.
    #[test]
    #[ignore = "times the host: run alone, optimized"]
    fn a_piece_is_priced() {
        use core::hint::black_box;
        let time = |f: &mut dyn FnMut()| {
            let best = |_| {
                let t = std::time::Instant::now();
                (0..20).for_each(|_| f());
                t.elapsed()
            };
            (0..20).map(best).min().unwrap().as_secs_f64() / 20.0
        };
        // that disc's sum: a root of three divides and its three mixes
        let mut px = vec![0u32; 55_000];
        let known = time(&mut || {
            for (k, p) in (0..).zip(black_box(&mut px)) {
                let d = root(black_box(k * 13));
                let c = mix(d as u32, 0xFFFF_FFFF, (d & 63) as u8);
                *p = mix(mix(c, 0xFF00_0000, 60), !c, (k / (d + 1)) as u8);
            }
        });
        for part in [
            Part::Clock(618, 0),
            Part::Clock(618, 1),
            Part::Clock(618, 2),
            Part::Clock(449, 1),
            Part::Face(0),
            Part::Arc(100),
            Part::Shine(100),
        ] {
            let (w, h) = part.size();
            let mut px = vec![0; usize::from(w) * usize::from(h)];
            let t = time(&mut || part.paint(black_box(&mut px), false));
            std::eprintln!("{part:?}: {:.1} ms", 100.0 * t / known);
            assert!(100.0 * t / known < 8.0);
        }
    }

    /// `c` through the mask, as `Cmd::Cover` draws it.
    fn cover(out: &mut [Argb], mask: &[Argb], c: Argb) {
        let n = usize::from(GAUGE);
        for y in 0..n {
            for x in 0..n {
                let w = mask[y * usize::from(MASK) + x / 8];
                let k = x % 8;
                let a = w >> (k / 2 * 8 + (1 - k % 2) * 4) & 15;
                let p = &mut out[y * n + x];
                *p = over(*p, c, (a * 17) as i32);
            }
        }
    }

    /// The gauge as the desktop draws it: face, arc, shine.
    fn gauge(v: u8, light: bool) -> Vec<Argb> {
        let mut out = joined(GAUGE, 2, light, Part::Face);
        let mut m = vec![0; usize::from(MASK) * usize::from(GAUGE)];
        Part::Arc(v).paint(&mut m, light);
        let [arc, shine, _] = arc_colors(light);
        cover(&mut out, &m, arc);
        Part::Shine(v).paint(&mut m, light);
        cover(&mut out, &m, shine);
        out
    }

    /// The most any color differs, and how many pixels differ by over 6.
    fn apart(a: &[Argb], b: &[Argb]) -> (u32, usize) {
        let d = |a: &Argb, b: &Argb| {
            (0..32)
                .step_by(8)
                .map(|s| (a >> s & 255).abs_diff(b >> s & 255))
                .max()
                .unwrap_or(0)
        };
        let all = || a.iter().zip(b).map(|(a, b)| d(a, b));
        (all().max().unwrap_or(0), all().filter(|&d| d > 6).count())
    }

    /// The clock in its three pieces is the clock the user picked to the
    /// pixel, at every minute, so no hand breaks where they meet.
    #[test]
    fn the_clock_in_pieces_is_the_one_he_picked() {
        for light in [false, true] {
            for m in 0..720 {
                let now = joined(CLOCK, 3, light, |k| Part::Clock(m, k));
                let mut was = vec![0; now.len()];
                picked::paint(&mut was, CLOCK, light, picked::Dial::Clock(m));
                assert!(now == was, "{m} {light}");
            }
        }
    }

    /// A gauge as face, arc and shine against the one the user picked, at
    /// every share: no pixel off by more than the masks' 16 steps make
    /// it.
    #[test]
    fn a_gauge_is_the_one_he_picked_within_the_masks_steps() {
        for light in [false, true] {
            let mut worst = (0, 0);
            for v in 0..=100 {
                let now = gauge(v, light);
                let mut was = vec![0; now.len()];
                picked::paint(&mut was, GAUGE, light, picked::Dial::Gauge(v));
                let a = apart(&now, &was);
                worst = (worst.0.max(a.0), worst.1.max(a.1));
            }
            std::eprintln!("light {light}: most {}, over 6: {}", worst.0, worst.1);
            assert!(worst.0 <= 16 && worst.1 <= 400, "{worst:?} {light}");
        }
    }

    /// The picture of the difference, for eyes: picked, as drawn, and how
    /// far apart times eight, in both looks (`DIAL_OUT=<file>.ppm`).
    #[test]
    #[ignore = "writes a picture"]
    fn the_difference_as_a_picture() {
        let Some(to) = std::env::var_os("DIAL_OUT") else {
            return;
        };
        let n = usize::from(GAUGE);
        let shares = [8, 40, 66, 85, 100];
        let (w, h) = (3 * n, shares.len() * 2 * n);
        let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
        for light in [false, true] {
            for v in shares {
                let now = gauge(v, light);
                let mut was = vec![0; n * n];
                picked::paint(&mut was, GAUGE, light, picked::Dial::Gauge(v));
                for y in 0..n {
                    let row = y * n..(y + 1) * n;
                    let far = |s: u32| {
                        let (now, was) = (&now[row.clone()], &was[row.clone()]);
                        let d = |(a, b): (&Argb, &Argb)| (a >> s & 255).abs_diff(b >> s & 255);
                        now.iter().zip(was).map(d).collect::<Vec<_>>()
                    };
                    for px in [&was[row.clone()], &now[row.clone()]] {
                        out.extend(px.iter().flat_map(|c| c.to_be_bytes()[1..].to_vec()));
                    }
                    let (r, g, b) = (far(16), far(8), far(0));
                    for x in 0..n {
                        out.extend([r[x], g[x], b[x]].map(|d| (d * 8).min(255) as u8));
                    }
                }
            }
        }
        std::fs::write(to, out).unwrap();
    }

    #[test]
    fn a_face_comes_up_from_nothing_and_ends_as_painted() {
        for (side, strips) in [(CLOCK, 3u8), (GAUGE, 2)] {
            for k in 0..strips {
                let part = if side == CLOCK {
                    Part::Clock(618, k)
                } else {
                    Part::Face(k)
                };
                let (w, h) = part.size();
                let mut px = vec![0; usize::from(w) * usize::from(h)];
                part.paint(&mut px, false);
                let whole = px.clone();
                show(&mut px, side, (k, w), 0);
                assert!(px.iter().all(|p| p >> 24 == 0));
                show(&mut px, side, (k, w), 128);
                assert!(px.iter().all(|p| p >> 24 <= 128));
                show(&mut px, side, (k, w), 255);
                assert!(px == whole);
            }
        }
    }
}
