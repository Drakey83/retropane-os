//! Draws street tiles ([`crate::streets`]) into the map's own layers
//! ([`crate::maplayers`]): R477.
//!
//! Iterate, don't imitate (rule 0):
//! - **Their way.** A phone cuts every street into triangles for its GPU and
//!   smooths them there, each frame.
//! - **Ours.** Each street is drawn once, straight into the byte a pixel the
//!   map keeps for "how much road is here", its edge smoothed from its exact
//!   distance; water by the signed area it covers (no sorted edge lists).
//!   Whole numbers only: the X51v's processor has no floating point.
//! - **Why it wins.** One pass, no memory but the layers and one strip of
//!   rows, and Paper, Ink and Night all come from the one drawing.

use crate::maplayers::{H, LAYERS, Layer, PLANE, W};
use crate::streets::{self, Error, Feature, Shape, Step, Work};

/// The closest a street tile is made for; closer views draw it larger.
pub const TILE_ZOOM: u8 = 14;
/// The closest view (single streets).
pub const CLOSEST: u8 = 16;
/// Places are kept in this many parts of a pixel.
const SUB: i32 = 256;
/// Farther than this many pixels off the view a point is not drawn to.
const FAR: i32 = 8192;

/// Where a tile sits on the view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct At {
    /// The view's zoom, 11 to [`CLOSEST`].
    pub zoom: u8,
    /// The tile's left and top, pixels from the view's.
    pub x: i32,
    /// See [`At::x`].
    pub y: i32,
}

impl At {
    /// The zoom of the tiles a view of `zoom` is drawn from.
    #[must_use]
    pub const fn tiles_of(zoom: u8) -> u8 {
        if zoom > TILE_ZOOM { TILE_ZOOM } else { zoom }
    }

    /// The tile's side on the view, pixels.
    #[must_use]
    pub const fn side(self) -> i32 {
        256 << (self.zoom - Self::tiles_of(self.zoom))
    }

    /// A point of the tile on the view, in [`SUB`]s; `None` if far off.
    pub(crate) fn point(self, x: i32, y: i32, extent: u32) -> Option<(i32, i32)> {
        let on = |v: i32, at: i32| {
            let p = i64::from(v) * i64::from(self.side() * SUB) / i64::from(extent)
                + i64::from(at) * i64::from(SUB);
            (p.abs() <= i64::from(FAR * SUB)).then_some(p as i32)
        };
        Some((on(x, self.x)?, on(y, self.y)?))
    }

    /// The part of the view the tile owns: left, top, right, bottom (tiles
    /// carry a little of their neighbors, drawn by the neighbors).
    fn own(self) -> (i32, i32, i32, i32) {
        (
            self.x.max(0),
            self.y.max(0),
            (self.x + self.side()).min(W as i32),
            (self.y + self.side()).min(H as i32),
        )
    }
}

/// Parts of one, 40 bits: what [`world`] works in.
const ONE: i64 = 1 << 40;

/// Where a place (millionths of a degree) is in the world's pixels at
/// `zoom`: web Mercator to the pixel at [`CLOSEST`], in whole numbers (the
/// X51v has no floating point). The radar's table is right to a pixel at
/// its zoom 7 only, and adding one fine enough would cost kilobytes; this
/// is a sine's series and a logarithm read off bit by bit, once a view.
#[must_use]
pub fn world(lat: i32, lon: i32, zoom: u8) -> (i32, i32) {
    let mul = |a: i64, b: i64| ((i128::from(a) * i128::from(b)) >> 40) as i64;
    let size = 256i64 << zoom.min(CLOSEST);
    let x = (i64::from(lon) + 180_000_000) * size / 360_000_000;
    // The latitude in radians (pi / 180,000,000 in 72 bits' parts), kept
    // to the map's own end, 85.0511 degrees.
    let a = i64::from(lat.unsigned_abs().min(85_051_128));
    let r = ((i128::from(a) * 82_420_843_611_900) >> 32) as i64;
    let r2 = mul(r, r);
    let (mut sine, mut term, mut n) = (r, r, 2);
    while term != 0 {
        term = -mul(term, r2) / (n * (n + 1));
        sine += term;
        n += 2;
    }
    // y = 1/2 - ln((1 + sine) / (1 - sine)) / 4 pi, the logarithm base 2:
    // whole doublings, then a bit for each squaring that passes 2.
    let mut v = (i128::from(ONE + sine) << 40) / i128::from(ONE - sine);
    let mut log = 0i64;
    while v >= i128::from(2 * ONE) {
        v >>= 1;
        log += ONE;
    }
    let mut bit = ONE / 2;
    while bit > ONE >> 32 {
        v = (v * v) >> 40;
        if v >= i128::from(2 * ONE) {
            v >>= 1;
            log += bit;
        }
        bit /= 2;
    }
    // (ln 2 / 4 pi in 40 bits' parts)
    let up = ((i128::from(mul(log, 60_647_851_967)) * i128::from(size)) >> 40) as i64;
    let y = if lat < 0 {
        size / 2 + up
    } else {
        size / 2 - up
    };
    (x as i32, y as i32)
}

/// A road's width in pixels and how much of the road's color it takes.
/// Wider as the view comes closer.
fn road(class: &[u8], zoom: u8) -> Option<(i32, u8)> {
    let near = i32::from(zoom.saturating_sub(13));
    Some(match class {
        b"motorway" | b"trunk" => (4 + near, 255),
        b"primary" => (3 + near, 255),
        b"secondary" | b"tertiary" => (2 + near, 200),
        b"minor" => (1 + near, 130),
        b"service" | b"track" if zoom >= 15 => (near, 90),
        _ => return None,
    })
}

/// Layer `k` of an empty map: all land, lit flat.
pub fn clear(layers: &mut [u8], k: usize) {
    if let Some(plane) = layers.chunks_mut(PLANE).nth(k) {
        plane.fill(match k {
            k if k == Layer::Land as usize => 255,
            // (a flat field's light from the north west: sin 45 degrees)
            k if k == Layer::Shade as usize => 180,
            _ => 0,
        });
    }
}

/// How far a tile is drawn: its rows of water, then its pieces of street.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Place {
    rows: u16,
    pieces: u32,
    points: u32,
}

/// The most points a strip of one tile's water looks at: an edge across
/// the whole view is about 500, a winding shore's a few each.
const WATER: u32 = 200_000;
/// The most points a whole tile looks at.
const TILE: u32 = 16_000_000;

/// Draws `tile` at `at` into `layers` (all [`LAYERS`]) from `place` on,
/// until it is done (`true`) or `work` is; `strip` is working space, one or
/// more whole rows of [`W`] + 2.
///
/// # Errors
///
/// As [`streets::read`]; what came before the damage is drawn. [`Error::Bad`]
/// too when `layers` or `strip` is too small or the zoom isn't a street's;
/// [`Error::Long`] when no real tile is so full.
pub fn draw(
    tile: &[u8],
    at: At,
    place: &mut Place,
    work: &mut Work,
    layers: &mut [u8],
    strip: &mut [i32],
) -> Result<bool, Error> {
    let before = work.done();
    let done = on(tile, at, place, work, layers, strip)?;
    place.points = place.points.saturating_add(work.done() - before);
    if place.points > TILE {
        return Err(Error::Long);
    }
    Ok(done)
}

fn on(
    tile: &[u8],
    at: At,
    place: &mut Place,
    work: &mut Work,
    layers: &mut [u8],
    strip: &mut [i32],
) -> Result<bool, Error> {
    let rows = strip.len() / (W + 2);
    if layers.len() < PLANE * LAYERS || rows == 0 || !(11..=CLOSEST).contains(&at.zoom) {
        return Err(Error::Bad);
    }
    // Water, a strip of rows at a time.
    let (l, t, r, b) = at.own();
    if l >= r || t >= b {
        return Ok(true);
    }
    loop {
        let top = t + i32::from(place.rows);
        if top >= b {
            break;
        }
        if work.over() {
            return Ok(false);
        }
        let end = b.min(top + rows as i32);
        let strip = &mut strip[..(end - top) as usize * (W + 2)];
        strip.fill(0);
        let mut water = Work::new(WATER);
        let read = streets::read(
            tile,
            |l| l == b"water",
            |f| {
                if f.shape == Shape::Area {
                    area(f, at, top, strip, &mut water);
                }
            },
        );
        work.add(water.done());
        // (a strip not whole would flood the view: it stays land)
        read?;
        if water.over() {
            return Err(Error::Long);
        }
        let land = &mut layers[Layer::Land as usize * PLANE..][..PLANE];
        for (k, row) in strip.chunks(W + 2).enumerate() {
            let y = top as usize + k;
            let mut sum = 0i32;
            for (x, d) in row[..W].iter().enumerate() {
                sum = sum.wrapping_add(*d);
                if (l..r).contains(&(x as i32)) {
                    let water = (sum.unsigned_abs() / SUB as u32).min(255) as u8;
                    let p = &mut land[y * W + x];
                    *p = (*p).min(255 - water);
                }
            }
        }
        work.add((end - top) as u32 * W as u32);
        place.rows += (end - top) as u16;
    }
    // Streams and streets, a piece at a time: one feature may hold every
    // small street of a town.
    let own = (l, t, r, b);
    let mut n = 0u32;
    streets::read(
        tile,
        |l| l == b"waterway" || l == b"transportation",
        |f| {
            if f.shape != Shape::Line || work.over() {
                return;
            }
            let (layer, width, value) = if f.layer == b"waterway" {
                (Layer::River, if f.class == b"river" { 2 } else { 1 }, 255)
            } else if let Some((w, v)) = road(f.class, at.zoom) {
                (Layer::Road, w, v)
            } else {
                return;
            };
            let plane = &mut layers[layer as usize * PLANE..][..PLANE];
            let mut from = None;
            for s in f.steps() {
                from = match s {
                    Step::Move(x, y) => Some((x, y)),
                    Step::Line(x, y) => {
                        n += 1;
                        if n > place.pieces {
                            if work.over() {
                                return;
                            }
                            place.pieces = n;
                            let on = |p: Option<(i32, i32)>| {
                                p.and_then(|(x, y)| at.point(x, y, f.extent))
                            };
                            if let (Some(a), Some(b)) = (on(from), on(Some((x, y)))) {
                                stroke(plane, a, b, width, value, own, work);
                            }
                            work.add(8);
                        }
                        Some((x, y))
                    }
                    Step::Close => None,
                };
            }
        },
    )?;
    Ok(!work.over())
}

/// The shore, a pixel wide, wherever land meets water, in `rows`: once,
/// after every tile is drawn.
pub fn shore(layers: &mut [u8], rows: core::ops::Range<usize>) {
    let (land, rest) = layers.split_at_mut(PLANE);
    let coast = &mut rest[(Layer::Coast as usize - 1) * PLANE..][..PLANE];
    for y in rows.start..rows.end.min(H) {
        for x in 0..W {
            let i = y * W + x;
            let mut most = 0;
            if x > 0 {
                most = most.max(land[i].abs_diff(land[i - 1]));
            }
            if x + 1 < W {
                most = most.max(land[i].abs_diff(land[i + 1]));
            }
            if y > 0 {
                most = most.max(land[i].abs_diff(land[i - W]));
            }
            if y + 1 < H {
                most = most.max(land[i].abs_diff(land[i + W]));
            }
            coast[i] = most;
        }
    }
}

/// A feature's rings into the strip whose first row is `top`: each edge
/// leaves, in the pixels it crosses, how much it changes the cover of all to
/// their right.
fn area(f: &Feature<'_>, at: At, top: i32, strip: &mut [i32], work: &mut Work) {
    let (mut first, mut last) = (None, None);
    let mut edge = |a: Option<(i32, i32)>, b: Option<(i32, i32)>| {
        if let (Some(a), Some(b)) = (a, b)
            && !work.over()
        {
            side(strip, top, a, b, work);
        }
    };
    for s in f.steps() {
        match s {
            Step::Move(x, y) => {
                edge(last, first);
                first = at.point(x, y, f.extent);
                last = first;
            }
            Step::Line(x, y) => {
                // (a point far off is held at its last near one: the ring
                // still closes, so nothing leaks across the view)
                let to = at.point(x, y, f.extent).or(last);
                edge(last, to);
                last = to;
            }
            Step::Close => {
                edge(last, first);
                last = first;
            }
        }
    }
    edge(last, first);
}

/// One edge of a ring.
fn side(strip: &mut [i32], top: i32, a: (i32, i32), b: (i32, i32), work: &mut Work) {
    work.add(1);
    if a.1 == b.1 {
        return;
    }
    let (sign, a, b) = if a.1 < b.1 { (1, a, b) } else { (-1, b, a) };
    let rows = (strip.len() / (W + 2)) as i32;
    let from = a.1.max(top * SUB);
    let to = b.1.min((top + rows) * SUB);
    let x_at =
        |y: i32| a.0 + (i64::from(b.0 - a.0) * i64::from(y - a.1) / i64::from(b.1 - a.1)) as i32;
    let mut y = from;
    while y < to {
        let row = y.div_euclid(SUB);
        let next = to.min((row + 1) * SUB);
        let cells = &mut strip[(row - top) as usize * (W + 2)..][..W + 2];
        // Past either side of the view an edge counts at the side.
        let clamp = |x: i32| x.clamp(0, W as i32 * SUB);
        let (x0, x1) = (clamp(x_at(y)), clamp(x_at(next)));
        across(cells, x0, x1, sign * (next - y));
        work.add(1 + (x0.abs_diff(x1) / SUB as u32));
        y = next;
    }
}

/// An edge's part in one row, from `x0` to `x1`, `h` of the row high.
fn across(cells: &mut [i32], x0: i32, x1: i32, h: i32) {
    let (l, r) = (x0.min(x1), x0.max(x1));
    let mut x = l;
    let mut left = h;
    loop {
        let px = x / SUB;
        let end = r.min((px + 1) * SUB);
        // Its share of the height, the last taking what is left.
        let part = if end == r {
            left
        } else {
            (i64::from(h) * i64::from(end - x) / i64::from(r - l)) as i32
        };
        left -= part;
        let mid = (x - px * SUB + end - px * SUB) / 2;
        let here = part * (SUB - mid);
        // (tens of thousands of edges on one pixel, as no map has, may
        // pass what a cell holds)
        for (c, d) in [(px, here), (px + 1, part * SUB - here)] {
            let c = &mut cells[c as usize];
            *c = c.wrapping_add(d);
        }
        if end == r {
            return;
        }
        x = end;
    }
}

/// A line `width` pixels wide with round ends, at most `value`, inside
/// `own`; where lines meet the stronger stays.
fn stroke(
    plane: &mut [u8],
    a: (i32, i32),
    b: (i32, i32),
    width: i32,
    value: u8,
    own: (i32, i32, i32, i32),
    work: &mut Work,
) {
    // Full inside `half` less half a pixel, none past half a pixel more.
    let reach = width * SUB / 2 + SUB / 2;
    let px = |v: i32| v.div_euclid(SUB);
    let x0 = px(a.0.min(b.0) - reach).max(own.0);
    let x1 = px(a.0.max(b.0) + reach + SUB).min(own.2);
    let y0 = px(a.1.min(b.1) - reach).max(own.1);
    let y1 = px(a.1.max(b.1) + reach + SUB).min(own.3);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (dx, dy) = (i64::from(b.0 - a.0), i64::from(b.1 - a.1));
    let long = (dx * dx + dy * dy) as u64;
    let len = long.isqrt().max(1) as i64;
    for y in y0..y1 {
        let py = i64::from(y * SUB + SUB / 2 - a.1);
        // Only the columns the line's band can reach in this row.
        let (mut l, mut r) = (x0, x1);
        if dy != 0 {
            let mid = i64::from(a.0) + py * dx / dy;
            let far = i64::from(reach) * len / dy.abs() + i64::from(SUB);
            let c = |v: i64| v.clamp(i64::from(-FAR * SUB), i64::from(FAR * SUB)) as i32;
            l = l.max(px(c(mid - far)));
            r = r.min(px(c(mid + far)) + 1);
        }
        work.add(2 + r.saturating_sub(l).max(0) as u32);
        for x in l..r {
            let qx = i64::from(x * SUB + SUB / 2 - a.0);
            let along = qx * dx + py * dy;
            let d = if along <= 0 {
                ((qx * qx + py * py) as u64).isqrt() as i64
            } else if along >= long as i64 {
                let (ex, ey) = (qx - dx, py - dy);
                ((ex * ex + ey * ey) as u64).isqrt() as i64
            } else {
                (qx * dy - py * dx).abs() / len
            };
            let cover = (i64::from(reach) - d).clamp(0, i64::from(SUB)) as u32;
            if cover > 0 {
                let p = &mut plane[y as usize * W + x as usize];
                *p = (*p).max((cover * u32::from(value) / SUB as u32) as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streets::made_up;
    use std::vec;
    use std::vec::Vec;

    fn drawn(tile: &[u8], at: At, rows: usize) -> Vec<u8> {
        let mut layers = vec![7u8; PLANE * LAYERS];
        empty(&mut layers);
        whole(
            tile,
            at,
            u32::MAX,
            &mut layers,
            &mut vec![0; rows * (W + 2)],
        )
        .unwrap();
        layers
    }

    fn empty(layers: &mut [u8]) {
        for k in 0..LAYERS {
            clear(layers, k);
        }
    }

    /// Every step of a tile, `share` points each: the steps and the most
    /// points one of them looked at.
    fn whole(
        tile: &[u8],
        at: At,
        share: u32,
        layers: &mut [u8],
        strip: &mut [i32],
    ) -> Result<(u32, u32), Error> {
        let (mut place, mut n, mut most) = (Place::default(), 0, 0);
        loop {
            let mut work = Work::new(share);
            let done = draw(tile, at, &mut place, &mut work, layers, strip)?;
            (n, most) = (n + 1, most.max(work.done()));
            if done {
                return Ok((n, most));
            }
        }
    }

    const HERE: At = At {
        zoom: 14,
        x: 100,
        y: 100,
    };

    fn px(layers: &[u8], l: Layer, x: usize, y: usize) -> u8 {
        layers[l as usize * PLANE + y * W + x]
    }

    /// Water from (32, 32) to (96, 96) pixels of the tile, a hole in it.
    #[test]
    fn water_is_filled_to_its_edges_and_its_islands_stay_land() {
        let ring = |p: &[(i32, i32)]| p.iter().map(|&(x, y)| (x * 16, y * 16)).collect::<Vec<_>>();
        let t = made_up::tile(&[(
            "water",
            made_up::area(&[
                ring(&[(32, 32), (96, 32), (96, 96), (32, 96)]),
                ring(&[(48, 48), (48, 64), (64, 64), (64, 48)]),
            ]),
            "",
        )]);
        let a = drawn(&t, HERE, 1);
        assert_eq!(px(&a, Layer::Land, 131, 140), 255, "the left bank");
        assert_eq!(px(&a, Layer::Land, 132, 140), 0);
        assert_eq!(px(&a, Layer::Land, 195, 190), 0);
        assert_eq!(px(&a, Layer::Land, 196, 190), 255, "the right bank");
        assert_eq!(px(&a, Layer::Land, 150, 150), 255, "the island");
        assert_eq!(px(&a, Layer::Land, 150, 170), 0, "under the island");
        assert_eq!(a, drawn(&t, HERE, 64), "any strip, the same map");
        let mut a = a;
        shore(&mut a, 0..H);
        assert_eq!(px(&a, Layer::Coast, 132, 140), 255);
        assert_eq!(px(&a, Layer::Coast, 140, 140), 0);
    }

    /// A pixel half covered is half water; the shape's whole area comes out
    /// right whatever its slope.
    #[test]
    fn a_slanting_shore_covers_its_true_area() {
        let t = made_up::tile(&[(
            "water",
            made_up::area(&[vec![(161, 170), (2003, 555), (900, 3001)]]),
            "",
        )]);
        let a = drawn(&t, HERE, 7);
        let got: f64 = a[..PLANE].iter().map(|&v| f64::from(255 - v) / 255.0).sum();
        // (the shoelace area, in pixels: 16 units each way to a pixel)
        let true_area =
            f64::from(((2003 - 161) * (3001 - 170) - (900 - 161) * (555 - 170)) / 2) / 256.0;
        assert!(
            (got - true_area).abs() < true_area * 0.004,
            "{got} {true_area}"
        );
    }

    #[test]
    fn a_street_is_its_width_and_smooth_and_stays_in_its_tile() {
        let t = made_up::tile(&[(
            "transportation",
            made_up::line(&[(-200, 2048), (4300, 2048)]),
            "primary",
        )]);
        let a = drawn(&t, HERE, 16);
        // 4 px wide at zoom 14, about y = 228.
        let col: Vec<u8> = (224..233).map(|y| px(&a, Layer::Road, 200, y)).collect();
        assert_eq!(col, [0, 0, 255, 255, 255, 255, 0, 0, 0]);
        assert_eq!(px(&a, Layer::Road, 99, 228), 0, "its neighbor draws there");
        assert_eq!(px(&a, Layer::Road, 100, 228), 255);
        assert_eq!(px(&a, Layer::Road, 355, 228), 255);
        assert_eq!(px(&a, Layer::Road, 356, 228), 0);
        // Closer, the same tile is drawn larger and the street wider.
        let near = drawn(
            &t,
            At {
                zoom: 16,
                x: -300,
                y: -300,
            },
            16,
        );
        let wide = (0..H)
            .filter(|&y| px(&near, Layer::Road, 200, y) > 0)
            .count();
        assert_eq!(wide, 6);
        // An alley shows only from zoom 15.
        let alley = made_up::tile(&[(
            "transportation",
            made_up::line(&[(0, 0), (4000, 4000)]),
            "service",
        )]);
        assert!(
            drawn(&alley, HERE, 16)[Layer::Road as usize * PLANE..][..PLANE]
                .iter()
                .all(|&v| v == 0)
        );
    }

    /// Points at the ends of the numbers, tiles off the view, damage: drawn
    /// or refused, never a panic.
    #[test]
    fn wild_tiles_and_places_never_panic() {
        let wild = [
            (i32::MIN / 4, 5),
            (i32::MAX / 4, i32::MAX / 4),
            (9, i32::MIN / 4),
            (4096, 4096),
        ];
        let t = made_up::tile(&[
            ("water", made_up::area(&[wild.to_vec()]), ""),
            ("transportation", made_up::line(&wild), "motorway"),
        ]);
        let mut layers = vec![0u8; PLANE * LAYERS];
        let mut strip = vec![0; 40 * (W + 2)];
        for zoom in [10, 11, 14, 16, 17, 255] {
            for x in [-5000, -900, 0, 470, 9000] {
                let _ = whole(&t, At { zoom, x, y: x }, 500, &mut layers, &mut strip);
            }
        }
        for n in (0..t.len()).step_by(3) {
            let mut d = t.clone();
            d[n] ^= 0x55;
            let _ = whole(&d, HERE, 500, &mut layers, &mut strip);
        }
        assert_eq!(whole(&t, HERE, 500, &mut layers, &mut []), Err(Error::Bad));
    }

    /// In short steps or in one, the same map.
    #[test]
    fn a_tile_drawn_in_short_steps_is_the_same_map() {
        let zigzag: Vec<_> = (0..300).map(|k| (k * 13, (k % 7) * 500)).collect();
        let t = made_up::tile(&[
            (
                "water",
                made_up::area(&[vec![(161, 170), (2003, 555), (900, 3001)]]),
                "",
            ),
            ("transportation", made_up::line(&zigzag), "minor"),
            (
                "transportation",
                made_up::line(&[(0, 0), (4000, 4000)]),
                "motorway",
            ),
        ]);
        let mut layers = vec![0u8; PLANE * LAYERS];
        empty(&mut layers);
        let strip = &mut vec![0; 32 * (W + 2)];
        let (n, most) = whole(&t, HERE, 2_000, &mut layers, strip).unwrap();
        assert!(n > 10, "{n}");
        // (one strip of water, or the share and one more piece)
        assert!(most < 32 * W as u32 * 2, "{most}");
        assert!(layers == drawn(&t, HERE, 32), "the same map");
    }

    /// Hostile: as many points as a tile can hold, each as far across the
    /// view as it goes. Every step stays short and there is an end to them.
    #[test]
    fn a_tile_of_nothing_but_long_lines_never_holds_a_step_up() {
        let across: Vec<_> = (0..70_000)
            .map(|k| ((k % 2) * 4000, (k * 37) % 4000))
            .collect();
        let near = At {
            zoom: 16,
            x: -300,
            y: -300,
        };
        let mut layers = vec![0u8; PLANE * LAYERS];
        let strip = &mut vec![0; 32 * (W + 2)];
        // (its first pieces are enough to see how long one is)
        let roads = made_up::tile(&[("transportation", made_up::line(&across), "motorway")]);
        let mut place = Place::default();
        for _ in 0..40 {
            let mut work = Work::new(16_384);
            let done = draw(&roads, near, &mut place, &mut work, &mut layers, strip);
            assert_eq!(done, Ok(false));
            assert!(work.done() < 2 * 16_384, "{}", work.done());
        }
        place.points = TILE;
        let done = draw(
            &roads,
            near,
            &mut place,
            &mut Work::new(16_384),
            &mut layers,
            strip,
        );
        assert_eq!(done, Err(Error::Long), "an end to it");
        // Water: refused, and the land not flooded.
        let water = made_up::tile(&[("water", made_up::area(&[across]), "")]);
        empty(&mut layers);
        let mut work = Work::new(16_384);
        let done = draw(
            &water,
            near,
            &mut Place::default(),
            &mut work,
            &mut layers,
            strip,
        );
        assert_eq!(done, Err(Error::Long));
        assert!(work.done() < WATER + 40_000, "{}", work.done());
        assert!(layers[..PLANE].iter().all(|&v| v == 255));
    }

    /// A real view for the eye, and what the reader found in it:
    /// `RP_STREETS=<folder of z_x_y.pbf>`, `RP_VIEW="zoom left top"` (the
    /// view's corner in the world's pixels), `RP_OUT=<file.rpml>`.
    #[test]
    fn a_place_is_on_its_pixel_anywhere_on_earth() {
        for lat in (-85_000_000..=85_000_000).step_by(1_234_567) {
            for (lon, zoom) in [(-122_332_071, 16), (179_999_999, 14), (139_691_711, 11)] {
                let size = f64::from(256u32 << zoom);
                let r = f64::from(lat).to_radians() / 1e6;
                let y = (0.5 - (r.tan() + 1.0 / r.cos()).ln() / core::f64::consts::TAU) * size;
                let x = (f64::from(lon) / 1e6 + 180.0) / 360.0 * size;
                let (px, py) = world(lat, lon, zoom);
                assert!(
                    (f64::from(px) - x).abs() <= 1.0 && (f64::from(py) - y).abs() <= 1.0,
                    "{lat} {lon} {zoom}: {px} {py}, {x} {y} wanted"
                );
            }
        }
        // The poles and the date line stay on the map.
        assert_eq!(world(90_000_000, -180_000_000, 16).0, 0);
        assert!((0..=1).contains(&world(90_000_000, 0, 16).1));
    }

    #[test]
    #[ignore = "needs real tiles: RP_STREETS, RP_VIEW, RP_OUT"]
    fn draws_a_real_view() {
        let env = |k: &str| std::env::var(k).expect("set");
        let v: Vec<i32> = env("RP_VIEW")
            .split(' ')
            .map(|n| n.parse().unwrap())
            .collect();
        let (zoom, left, top) = (v[0] as u8, v[1], v[2]);
        let z = At::tiles_of(zoom);
        let side = At { zoom, x: 0, y: 0 }.side();
        let mut layers = vec![0u8; PLANE * LAYERS];
        empty(&mut layers);
        let mut strip = vec![0; 32 * (W + 2)];
        let mut kinds = std::collections::BTreeMap::new();
        let start = std::time::Instant::now();
        for ty in top.div_euclid(side)..=(top + H as i32 - 1).div_euclid(side) {
            for tx in left.div_euclid(side)..=(left + W as i32 - 1).div_euclid(side) {
                let f = std::format!("{}/{z}_{tx}_{ty}.pbf", env("RP_STREETS"));
                let tile = std::fs::read(&f).expect(&f);
                let at = At {
                    zoom,
                    x: tx * side - left,
                    y: ty * side - top,
                };
                whole(&tile, at, u32::MAX, &mut layers, &mut strip).unwrap();
                streets::read(
                    &tile,
                    |_| true,
                    |f| {
                        let k = [f.layer, f.class]
                            .map(|b| std::string::String::from_utf8_lossy(b).into_owned());
                        let e = kinds.entry(k).or_insert((0, 0));
                        e.0 += 1;
                        e.1 += usize::from(!f.name.is_empty());
                    },
                )
                .unwrap();
            }
        }
        shore(&mut layers, 0..H);
        std::println!("drawn in {:?}", start.elapsed());
        for (k, (n, named)) in &kinds {
            std::println!("{} {}: {n}, {named} named", k[0], k[1]);
        }
        std::fs::write(env("RP_OUT"), crate::maplayers::pack(&layers)).unwrap();
    }
}
