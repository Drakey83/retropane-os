//! An album's sleeve standing on a black glass floor, turned in
//! perspective with its reflection (Music's row of albums, R813): worked
//! out here for the app that shows it and for LegacySync, which makes the
//! same picture from a recipe instead of having its 77 KB sent each frame
//! it turns (R898).

use crate::Argb;

/// The black glass floor: one color, so a sleeve's picture is opaque, its
/// corners and its reflection already laid on it.
pub const FLOOR: Argb = 0xFF0A_0C10;
/// A facing sleeve's side.
pub const SIDE: u16 = 176;
/// Its far edge's height turned a side's way, of 256 (0.76).
pub const FAR: u32 = 195;
/// The floor's reflection.
pub const MIRROR: u16 = 44;
/// A sleeve's picture's rows.
pub const TALL: u16 = SIDE + MIRROR;

/// A sleeve's recipe ([`crate::pics::Pics::recipe`]): `w` px wide, turned
/// `turn` of 64, its near edge on the right when `left`, from a cover `n`
/// texels a side (`n` 0: made of two colors).
#[must_use]
pub const fn recipe(w: u16, turn: u8, left: bool, pairs: bool, n: u16) -> u32 {
    1 | (turn as u32 & 0x7F) << 1
        | (left as u32) << 8
        | (w as u32 >> 1) << 9
        | (n as u32 & 0x3FFF) << 17
        | (pairs as u32) << 31
}

/// [`recipe`]'s parts back: (w, turn, left, pairs, n); `None`: not a
/// sleeve's.
#[must_use]
pub const fn of_recipe(a: u32) -> Option<(u16, u8, bool, bool, u16)> {
    if a & 1 == 0 {
        return None;
    }
    Some((
        ((a >> 9) & 0xFF) as u16 * 2,
        ((a >> 1) & 0x7F) as u8,
        a >> 8 & 1 != 0,
        a >> 31 != 0,
        (a >> 17 & 0x3FFF) as u16,
    ))
}

/// A sleeve's picture from its recipe `a` and `b` (a cover's words, a
/// [`crate::Cmd::Pic16`] `n` texels a side; or `b` two RGB565 colors,
/// `n` 0) into `out` (`w / 2` words by [`TALL`]): the same words [`paint`]
/// gave the app; `None` when `out` or the cover is the wrong size.
pub fn from_recipe(a: u32, b: u32, cover: Option<&[u32]>, out: &mut [u32]) -> Option<()> {
    let (w, turn, left, pairs, n) = of_recipe(a)?;
    if out.len() != usize::from(w / 2) * usize::from(TALL) {
        return None;
    }

    if n == 0 {
        let (c0, c1) = (b & 0xFFFF, b >> 16);
        let read = |u: u32, v: u32| {
            let c = mix(c0, c1, u / 4);
            if v < 64 { mix(c, 0xFFFF, 3) } else { c }
        };
        paint(out, w, turn, left, pairs, 128, read);
    } else {
        let px = cover?;
        let n = u32::from(n);
        let half = (n / 2) as usize;
        if px.len() < half * n as usize {
            return None;
        }
        let read =
            |u: u32, v: u32| px[v as usize * half + (u / 2) as usize] >> (16 * (u & 1)) & 0xFFFF;
        paint(out, w, turn, left, pairs, n, read);
    }
    Some(())
}

/// Two RGB565 pixels mixed, `k` of 32 of the second.
#[inline]
pub fn mix(a: u32, b: u32, k: u32) -> u32 {
    pack((wide(a) * (32 - k) + wide(b) * k) >> 5 & WIDE)
}

/// A pixel with five clear bits over each channel (green in the upper
/// half), so one multiply scales all three.
pub const WIDE: u32 = 0x07E0_F81F;
#[inline]
/// A pixel spread for [`mix`] (`WIDE`'s bits).
#[must_use]
pub const fn wide(c: u32) -> u32 {
    (c | c << 16) & WIDE
}
#[inline]
/// [`wide`] back to RGB565.
#[must_use]
pub const fn pack(c: u32) -> u32 {
    (c | c >> 16) & 0xFFFF
}

/// ARGB to RGB565.
#[must_use]
pub const fn to16(c: Argb) -> u32 {
    (c >> 8 & 0xF800) | (c >> 5 & 0x07E0) | (c >> 3 & 0x1F)
}

/// A sleeve worked out into `out`, `w` wide and [`TALL`] (two pixels a
/// word): the cover `read` gives (texel column and row of `n` a side)
/// turned by `turn` of 64 about its upright middle, its near edge away from
/// the row's middle, darker as it turns, its reflection fading into the
/// floor under it.
///
/// Rule 0: the textbook reads four texels and mixes three times for every
/// pixel, then shades it; that was 15 ms a sleeve on the X51v (today-0142),
/// two of them every frame of a turning row, 10 frames a second. A column's
/// shade, its angle and its place between two texel columns are the same
/// all the way down, so here each texel row is mixed across once and kept
/// for the next, glass, shade and floor are one multiply, all three
/// channels go in one word, and the reflection is the column above it.
///
/// `pairs` (R1095): a column worked out for every two, for a sleeve seen
/// for one frame as it turns: half the time, and half the detail across
/// only while it moves.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    out: &mut [u32],
    w: u16,
    turn: u8,
    left: bool,
    pairs: bool,
    n: u32,
    read: impl Fn(u32, u32) -> u32,
) {
    let floor = to16(FLOOR);
    let deep = wide(floor);
    let (w, t) = (u32::from(w), u32::from(turn));
    let (side, tall) = (u32::from(SIDE), usize::from(TALL));
    let words = (w / 2) as usize;
    // the far edge's height, of 256
    let far = 256 - (256 - FAR) * t / 64;
    // a pair's columns, the first in each word's lower half
    let mut pair = [floor | floor << 16; TALL as usize];
    for x in (0..w).step_by(1 + usize::from(pairs)) {
        // how far along from the near edge, of 256
        let along = if left { x } else { w - 1 - x } * 256 / w;
        // (u in perspective: texels crowd toward the far edge)
        let s = 256 - along * (256 - far) / 256;
        let u = along * far / s;
        let u = if left { u } else { 255 - u };
        let u = u * (n - 1) * 32 / 255;
        let (u0, fu) = (u >> 5, u & 31);
        let u1 = (u0 + 1).min(n - 1);
        // rows: its top and foot about its middle
        let high = side * s / 256;
        let top = ((side - high) / 2) as usize;
        let foot = top + high as usize;
        let step = ((n - 1) << 16) / high.max(1);
        // shade: 32 full, less as it turns and toward the far edge
        let dark = (7 * t + 10 * t * along / 256) / 64;
        // glass over it, lit above a slant, as the deck's sleeve: a share
        // of the picture's light and what is added to it, for each
        let own = (29 * (32 - dark) + 16) / 32;
        let lit = (own, wide(0xFFFF) * (32 - dark - own) + deep * dark);
        let plain = (32 - dark, deep * dark);
        let slant = n.saturating_sub(u0);
        let half = 16 * (x & 1);
        let keep = !(0xFFFF << half);
        let across = |v: u32| {
            let (a, b) = (read(u0, v), read(u1, v));
            (wide(a) * (32 - fu) + wide(b) * fu) >> 5 & WIDE
        };
        for c in &mut pair[..top] {
            *c = *c & keep | floor << half;
        }
        let (mut v, mut at) = (0u32, 0);
        let (mut a, mut b) = (across(0), across(1.min(n - 1)));
        for c in &mut pair[top..foot] {
            let (v0, fv) = (v >> 16, v >> 11 & 31);
            if v0 != at {
                a = if v0 == at + 1 { b } else { across(v0) };
                b = across((v0 + 1).min(n - 1));
                at = v0;
            }
            let p = (a * (32 - fv) + b * fv) >> 5 & WIDE;
            let (k, add) = if v0 * 5 / 4 < slant { lit } else { plain };
            *c = *c & keep | pack((p * k + add) >> 5 & WIDE) << half;
            v = (v + step).min((n - 1) << 16);
        }
        // the floor's reflection: the column above, its foot first; under
        // the foot 45%, gone by the floor's end
        for y in foot..tall {
            let d = y - foot;
            let k = 14u32.saturating_sub(d as u32 * 15 / u32::from(MIRROR));
            let c = if k == 0 {
                floor
            } else {
                mix(floor, pair[foot - 1 - d] >> half & 0xFFFF, k)
            };
            pair[y] = pair[y] & keep | c << half;
        }
        // glass's rim along its top edge
        let c = mix(pair[top] >> half & 0xFFFF, 0xFFFF, 13);
        pair[top] = pair[top] & keep | c << half;
        if pairs {
            for c in &mut pair {
                *c = *c & 0xFFFF | *c << 16;
            }
        }
        if half != 0 || pairs {
            let at = (x / 2) as usize;
            for (o, c) in out[at..].iter_mut().step_by(words).zip(&pair) {
                *o = *c;
            }
        }
    }
}
