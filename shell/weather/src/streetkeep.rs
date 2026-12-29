//! The street tiles kept (R477, the pick B): what is kept of one, under
//! which name, which are let go, and which make an area.
//!
//! Iterate, don't imitate (rule 0):
//! - **Their way.** A phone's map app keeps each tile whole as it came, in a
//!   database of its own, and searches it for the oldest when it is full.
//! - **Ours.** A tile is cut down as its bytes come: four fifths of one is
//!   shops, house numbers and the outlines of buildings this map never
//!   draws, and they reach neither memory nor the card. A file a tile, found
//!   by its place; the tiles looked at go round a ring of [`RECENT`], so the
//!   one to let go is the next in it, found without reading any. An area
//!   kept is a corner and a zoom, its tiles counted out again when needed.
//! - **Why it wins.** Six tiles of Seattle: 1.4 MB came, 271 KB kept. No
//!   database, no search, and the whole record is one short file.
//!
//! What comes from the network or the card is hostile input
//! (docs/security.md): every length and place is checked.

use crate::Line;
use crate::maplayers::{H, W};
use crate::store::crc32;
use crate::streetmap::TILE_ZOOM;

/// The most a tile takes once cut down (Seattle's densest: 67 KB).
pub const TILE_MAX: usize = 320 * 1024;
/// The most of one that is read as it comes (Seattle's densest: 423 KB): a
/// server that never stops is hung up on.
pub const CAME_MAX: u32 = 4 << 20;
/// A kept tile's own header.
pub const HEAD: usize = 24;
const MAGIC: &[u8; 4] = b"RPS1";

/// A street tile: its zoom, its column and its row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tile {
    /// 0 to [`TILE_ZOOM`].
    pub z: u8,
    /// The column.
    pub x: u32,
    /// The row.
    pub y: u32,
}

/// A kept tile's path.
pub const PATH: usize = 23;

impl Tile {
    /// The tile at column `x` (round the world sideways) and row `y` of
    /// zoom `z`; `None` past the poles or the closest zoom.
    #[must_use]
    pub fn at(z: u8, x: i32, y: i32) -> Option<Self> {
        let n = 1i32.checked_shl(z.into()).filter(|_| z <= TILE_ZOOM)?;
        (0..n).contains(&y).then(|| Self {
            z,
            x: x.rem_euclid(n).cast_unsigned(),
            y: y.cast_unsigned(),
        })
    }

    /// Its number, one for every tile (0: none).
    #[must_use]
    pub const fn number(self) -> u32 {
        // The zooms one after another: 1 + 4 + 16...
        let before = ((1u64 << (2 * self.z)) - 1) / 3;
        (before + ((self.y as u64) << self.z) + self.x as u64 + 1) as u32
    }

    /// Its file: a folder of 16 by the number's last digit (no folder of a
    /// kept town is long to look through), then the number.
    #[must_use]
    pub fn path(self) -> [u8; PATH] {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut p = *b"RPSTREET/0/00000000.RPS";
        let n = self.number();
        p[9] = HEX[n as usize & 15];
        for (i, c) in p[11..19].iter_mut().enumerate() {
            *c = HEX[(n >> (28 - 4 * i)) as usize & 15];
        }
        p
    }

    /// The header its file starts with, before `body`.
    #[must_use]
    pub fn head(self, body: &[u8]) -> [u8; HEAD] {
        let mut h = [0; HEAD];
        h[..4].copy_from_slice(MAGIC);
        h[4..8].copy_from_slice(&self.number().to_le_bytes());
        h[8..12].copy_from_slice(&(body.len() as u32).to_le_bytes());
        h[12..16].copy_from_slice(&crc32(body).to_le_bytes());
        h
    }

    /// The tile's bytes in `file`, if they are whole and this tile's.
    #[must_use]
    pub fn body(self, file: &[u8]) -> Option<&[u8]> {
        let (h, body) = file.split_at_checked(HEAD)?;
        (*h == self.head(body)).then_some(body)
    }

    /// Its address on the server whose tiles start with `base`, into `out`:
    /// its length.
    pub fn url(self, base: &[u8], out: &mut [u8; 200]) -> usize {
        let l = Line::new()
            .push(b"/")
            .num(i32::from(self.z))
            .push(b"/")
            .num(self.x.cast_signed())
            .push(b"/")
            .num(self.y.cast_signed())
            .push(b".pbf");
        let mut n = 0;
        for &c in base.iter().chain(l.as_bytes()).take(out.len()) {
            out[n] = c;
            n += 1;
        }
        n
    }
}

/// Where the day's tiles are said to be.
pub const SOURCE: &[u8] = b"https://tiles.openfreemap.org/planet";
/// The only server tiles are asked of.
const SERVER: &[u8] = b"https://tiles.openfreemap.org/";

/// The tiles' address up to `/{z}/{x}/{y}.pbf`, from the start of what
/// [`SOURCE`] answers (`None`: not in it, or on another server).
#[must_use]
pub fn base(json: &[u8]) -> Option<&[u8]> {
    let key = b"\"tiles\":[\"";
    let at = json.windows(key.len()).position(|w| w == key)? + key.len();
    let end = json[at..].windows(4).position(|w| w == b"/{z}")?;
    let b = &json[at..at + end];
    let plain = |c: &u8| c.is_ascii_alphanumeric() || b":/._-".contains(c);
    (b.starts_with(SERVER) && b.len() <= 120 && b.iter().all(plain)).then_some(b)
}

/// The layers the map draws.
const DRAWN: [&[u8]; 5] = [
    b"water",
    b"waterway",
    b"transportation",
    b"transportation_name",
    b"place",
];

/// Cuts a tile down to [`DRAWN`] as it comes, in pieces of any length.
#[derive(Clone, Copy)]
pub struct Slim {
    /// A layer's start, held until its name is whole.
    head: [u8; 40],
    n: u8,
    /// The layer's bytes still to come, and whether they are kept.
    left: usize,
    /// All that came so far.
    came: u32,
    keep: bool,
    bad: bool,
}

impl Default for Slim {
    fn default() -> Self {
        Self::new()
    }
}

impl Slim {
    /// Before a tile's first byte.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            head: [0; 40],
            n: 0,
            left: 0,
            came: 0,
            keep: false,
            bad: false,
        }
    }

    /// The next bytes: what is kept of them goes to `out` (`false` from it:
    /// no more room).
    pub fn feed(&mut self, mut b: &[u8], out: &mut impl FnMut(&[u8]) -> bool) {
        self.came = self.came.saturating_add(b.len() as u32);
        self.bad |= self.came > CAME_MAX;
        while !b.is_empty() && !self.bad {
            if self.left > 0 {
                let (now, rest) = b.split_at(self.left.min(b.len()));
                if self.keep && !out(now) {
                    self.bad = true;
                }
                self.left -= now.len();
                b = rest;
                continue;
            }
            self.head[usize::from(self.n)] = b[0];
            self.n += 1;
            b = &b[1..];
            let head = &self.head[..usize::from(self.n)];
            match layer(head) {
                Some((starts, len, name)) => {
                    self.keep = DRAWN.contains(&name);
                    // (what of the layer is in the head already)
                    let have = head.len() - starts;
                    if len < have || self.keep && !out(head) {
                        self.bad = true;
                    }
                    self.left = len.wrapping_sub(have);
                    self.n = 0;
                }
                None if head.len() == self.head.len() => self.bad = true,
                None => {}
            }
        }
    }

    /// Whether it can be no tile whatever comes yet: not worth waiting for.
    #[must_use]
    pub const fn refused(&self) -> bool {
        self.bad
    }

    /// Whether what came ended where a layer ends.
    #[must_use]
    pub const fn whole(&self) -> bool {
        !self.bad && self.left == 0 && self.n == 0
    }
}

/// A layer's start: where its own bytes begin, how many they are, and its
/// name; `None` until enough has come (or it isn't a layer's).
fn layer(b: &[u8]) -> Option<(usize, usize, &[u8])> {
    let number = |at: &mut usize| {
        let mut v = 0usize;
        for k in 0..4 {
            let c = *b.get(*at)?;
            *at += 1;
            v |= usize::from(c & 0x7F) << (7 * k);
            if c < 0x80 {
                return Some(v);
            }
        }
        None
    };
    let mut at = 1;
    if *b.first()? != 0x1A {
        return None;
    }
    let len = number(&mut at)?;
    let starts = at;
    if *b.get(at)? != 0x0A {
        return None;
    }
    at += 1;
    let n = number(&mut at)?;
    Some((starts, len, b.get(at..at + n)?))
}

/// An area kept: the view it was kept from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Area {
    /// The view's zoom.
    pub zoom: u8,
    /// The view's corner in the world's pixels at that zoom.
    pub left: i32,
    /// See [`Area::left`].
    pub top: i32,
}

/// The farthest view an area is kept from: about 12 km across.
pub const AREA_FROM: u8 = 12;
/// The first zoom street tiles are drawn at.
pub const STREETS_FROM: u8 = 11;

impl Area {
    /// The first and last column and row of its tiles at zoom `z`: closer
    /// in, all the view shows; farther out, the view with the same middle,
    /// so each step of - from it is whole too.
    fn span(self, z: u8) -> (i32, i32, i32, i32) {
        let edges = |v: i32, len: i32| {
            let v = i64::from(v);
            let (a, b) = if z >= self.zoom {
                let k = z - self.zoom;
                (v << k, ((v + i64::from(len)) << k) - 1)
            } else {
                let half = i64::from(len / 2);
                let a = ((v + half) >> (self.zoom - z)) - half;
                (a, a + i64::from(len) - 1)
            };
            (a.div_euclid(256) as i32, b.div_euclid(256) as i32)
        };
        let ((x0, x1), (y0, y1)) = (edges(self.left, W as i32), edges(self.top, H as i32));
        (x0, y0, x1, y1)
    }

    /// Its tile `k`, the closest zoom's last; `None` past the end. Past a
    /// pole there is none: its neighbor's is given again.
    #[must_use]
    pub fn tile(self, mut k: usize) -> Option<Tile> {
        for z in STREETS_FROM..=TILE_ZOOM {
            let (x0, y0, x1, y1) = self.span(z);
            let wide = (x1 - x0 + 1) as usize;
            let n = wide * (y1 - y0 + 1) as usize;
            if k < n {
                let y = (y0 + (k / wide) as i32).clamp(0, (1 << z) - 1);
                return Tile::at(z, x0 + (k % wide) as i32, y);
            }
            k -= n;
        }
        None
    }

    /// How many tiles it is.
    #[must_use]
    pub fn tiles(self) -> usize {
        (STREETS_FROM..=TILE_ZOOM)
            .map(|z| {
                let (x0, y0, x1, y1) = self.span(z);
                ((x1 - x0 + 1) * (y1 - y0 + 1)) as usize
            })
            .sum()
    }

    /// Whether `t` is one of its tiles.
    #[must_use]
    pub fn has(self, t: Tile) -> bool {
        let (x0, y0, x1, y1) = self.span(t.z);
        let n = 1i32 << t.z;
        t.z >= STREETS_FROM
            && (y0..=y1).contains(&t.y.cast_signed())
            && (t.x.cast_signed() - x0).rem_euclid(n) <= x1 - x0
    }

    /// Whether a view inside `self` shows (its middle is in the area).
    #[must_use]
    pub fn covers(self, v: Self) -> bool {
        // Both at the closest zoom's pixels, so nothing is rounded.
        let at = |a: Self, v: i32| i64::from(v) << (crate::streetmap::CLOSEST - a.zoom.min(16));
        let (x, y) = (at(v, v.left + W as i32 / 2), at(v, v.top + H as i32 / 2));
        (at(self, self.left)..at(self, self.left + W as i32)).contains(&x)
            && (at(self, self.top)..at(self, self.top + H as i32)).contains(&y)
    }
}

/// The tiles looked at that are kept, the oldest let go first.
pub const RECENT: usize = 96;
/// The areas kept at most.
pub const AREAS: usize = 8;
/// The record's length.
pub const RECORD: usize = 8 + RECENT * 4 + AREAS * 12 + 4;
/// The record's file.
pub const RECORD_PATH: &str = "RPSTREET/KEPT.RPS";

/// What is kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Kept {
    ring: [u32; RECENT],
    next: u8,
    /// The areas, the first free one after the last.
    pub areas: [Option<Area>; AREAS],
    /// The areas whose every tile is in, a bit each.
    pub whole: u8,
}

impl Default for Kept {
    fn default() -> Self {
        Self::new()
    }
}

impl Kept {
    /// Nothing kept.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ring: [0; RECENT],
            next: 0,
            areas: [None; AREAS],
            whole: 0,
        }
    }

    /// `t` was kept as one looked at: the number of the tile to let go for
    /// it, if any.
    pub fn looked_at(&mut self, t: Tile) -> Option<Tile> {
        let n = t.number();
        if self.in_area(t) || self.ring.contains(&n) {
            return None;
        }
        let i = usize::from(self.next) % RECENT;
        let old = core::mem::replace(&mut self.ring[i], n);
        self.next = ((i + 1) % RECENT) as u8;
        of_number(old).filter(|o| !self.in_area(*o))
    }

    /// Whether an area has `t`.
    #[must_use]
    pub fn in_area(&self, t: Tile) -> bool {
        self.areas.iter().flatten().any(|a| a.has(t))
    }

    /// Whether `t` stays if the area at `i` goes.
    #[must_use]
    pub fn else_kept(&self, i: usize, t: Tile) -> bool {
        self.ring.contains(&t.number())
            || (0..AREAS).any(|k| k != i && self.areas[k].is_some_and(|a| a.has(t)))
    }

    /// The record's bytes.
    #[must_use]
    pub fn bytes(&self) -> [u8; RECORD] {
        let mut b = [0; RECORD];
        b[..4].copy_from_slice(b"RPSK");
        (b[4], b[5], b[6]) = (1, self.next, self.whole);
        let (ring, areas) = b[8..RECORD - 4].split_at_mut(RECENT * 4);
        for (o, n) in ring.as_chunks_mut::<4>().0.iter_mut().zip(self.ring) {
            o.copy_from_slice(&n.to_le_bytes());
        }
        for (o, a) in areas.as_chunks_mut::<12>().0.iter_mut().zip(self.areas) {
            if let Some(a) = a {
                o[0] = a.zoom;
                o[4..8].copy_from_slice(&a.left.to_le_bytes());
                o[8..].copy_from_slice(&a.top.to_le_bytes());
            }
        }
        let c = crc32(&b[..RECORD - 4]);
        b[RECORD - 4..].copy_from_slice(&c.to_le_bytes());
        b
    }

    /// The record read back; a damaged one keeps nothing.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b: &[u8; RECORD] = b.try_into().ok()?;
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        if !b.starts_with(b"RPSK\x01") || word(RECORD - 4) != crc32(&b[..RECORD - 4]) {
            return None;
        }
        let mut k = Self::new();
        k.next = b[5] % RECENT as u8;
        for (i, r) in k.ring.iter_mut().enumerate() {
            *r = word(8 + 4 * i);
        }
        for (i, a) in k.areas.iter_mut().enumerate() {
            let at = 8 + RECENT * 4 + 12 * i;
            let (zoom, left, top) = (
                b[at],
                word(at + 4).cast_signed(),
                word(at + 8).cast_signed(),
            );
            let far = 256i32 << 16;
            let fine = (AREA_FROM..=crate::streetmap::CLOSEST).contains(&zoom)
                && left.abs() <= far
                && top.abs() <= far;
            *a = fine.then_some(Area { zoom, left, top });
            k.whole |= b[6] & u8::from(fine) << i;
        }
        Some(k)
    }
}

/// The tile a number is.
fn of_number(n: u32) -> Option<Tile> {
    let mut n = u64::from(n.checked_sub(1)?);
    for z in 0..=TILE_ZOOM {
        let all = 1u64 << (2 * z);
        if n < all {
            return Some(Tile {
                z,
                x: (n & ((1 << z) - 1)) as u32,
                y: (n >> z) as u32,
            });
        }
        n -= all;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streets::made_up;
    use std::vec::Vec;

    fn slim(tile: &[u8], piece: usize) -> (Vec<u8>, bool) {
        let (mut s, mut out) = (Slim::new(), Vec::new());
        for b in tile.chunks(piece) {
            s.feed(b, &mut |k| {
                out.extend_from_slice(k);
                true
            });
        }
        (out, s.whole())
    }

    #[test]
    fn a_tile_is_cut_down_the_same_in_pieces_of_any_length() {
        let road = || made_up::line(&[(0, 0), (4000, 4000)]);
        let drawn = [
            made_up::named("transportation_name", road(), "minor", "Pike Street", ""),
            made_up::named("water", road(), "ocean", "", ""),
        ];
        let shops = made_up::named("poi", road(), "shop", &"x".repeat(3000), "");
        let mut whole = shops.clone();
        whole.extend(&drawn[0]);
        whole.extend(&shops);
        whole.extend(&drawn[1]);
        for piece in [1, 2, 7, 64, 2048, 100_000] {
            assert_eq!(slim(&whole, piece), (drawn.concat(), true), "{piece}");
        }
        // Cut short anywhere but between layers, it is not whole.
        let ends = [
            0,
            shops.len(),
            shops.len() + drawn[0].len(),
            2 * shops.len() + drawn[0].len(),
        ];
        for n in 0..whole.len() {
            assert_eq!(slim(&whole[..n], 512).1, ends.contains(&n), "{n}");
        }
    }

    #[test]
    fn what_is_no_tile_is_refused() {
        for bad in [
            &b"<html>404</html>, a page and not a tile at all, long"[..],
            &[0x1A; 50],
            &[0xFF; 50],
            // a layer shorter than its own name
            &[0x1A, 2, 0x0A, 5, b'w', b'a', b't', b'e', b'r'],
        ] {
            assert!(!slim(bad, 9).1, "{bad:?}");
        }
        // Shops without end, or one layer said to be 256 MB: hung up on.
        let shops = made_up::named("poi", made_up::line(&[(0, 0), (9, 9)]), "", "", "");
        let endless = [0x1A, 0xFF, 0xFF, 0xFF, 0x7F, 0x0A, 3, b'p', b'o', b'i'];
        for part in [&shops[..], &[7; 2048]] {
            let (mut s, mut came) = (Slim::new(), 0);
            if part.len() == 2048 {
                s.feed(&endless, &mut |_| true);
            }
            while !s.refused() {
                s.feed(part, &mut |_| true);
                came += part.len();
                assert!(came < CAME_MAX as usize + 4096);
            }
        }
        // No room: said, never past it.
        let mut s = Slim::new();
        s.feed(
            &made_up::named("water", made_up::line(&[(0, 0), (9, 9)]), "", "", ""),
            &mut |_| false,
        );
        assert!(!s.whole());
    }

    #[test]
    fn a_tile_has_one_number_one_name_and_its_own_bytes() {
        let t = Tile::at(14, 2624, 5721).unwrap();
        assert_eq!(of_number(t.number()), Some(t));
        let mut last = 0;
        for z in 0..=14 {
            let end = (1 << z) - 1;
            for (x, y) in [(0, 0), (end, end)] {
                let t = Tile::at(z, x, y).unwrap();
                assert!(t.number() > last || z == 0 && x == 0);
                last = t.number();
                assert_eq!(of_number(last), Some(t));
            }
        }
        assert_eq!(of_number(0), None);
        assert_eq!(of_number(u32::MAX), None);
        assert_eq!(Tile::at(14, -1, 3), Tile::at(14, 16_383, 3));
        assert_eq!(Tile::at(14, 0, -1), None);
        assert_eq!(Tile::at(15, 0, 0), None);
        let mut file = t.head(b"the tile").to_vec();
        file.extend(b"the tile");
        assert_eq!(t.body(&file), Some(&b"the tile"[..]));
        assert_eq!(Tile { x: 9, ..t }.body(&file), None, "another's");
        file[HEAD] ^= 1;
        assert_eq!(t.body(&file), None, "damaged");
        assert_eq!(t.body(&file[..9]), None);
        let mut u = [0; 200];
        let n = t.url(b"https://tiles.openfreemap.org/planet/1_pt", &mut u);
        assert_eq!(
            &u[..n],
            b"https://tiles.openfreemap.org/planet/1_pt/14/2624/5721.pbf"
        );
    }

    #[test]
    fn the_tiles_address_is_the_one_servers_only() {
        let says = |u: &str| std::format!("{{\"tilejson\":\"3.0.0\",\"tiles\":[\"{u}\"],");
        let good = says("https://tiles.openfreemap.org/planet/20261220_080001_pt/{z}/{x}/{y}.pbf");
        assert_eq!(
            base(good.as_bytes()),
            Some(&b"https://tiles.openfreemap.org/planet/20261220_080001_pt"[..])
        );
        for bad in [
            "https://elsewhere.example/planet/{z}/{x}/{y}.pbf",
            "https://tiles.openfreemap.org/a b/{z}/{x}/{y}.pbf",
            "https://tiles.openfreemap.org/planet",
        ] {
            assert_eq!(base(says(bad).as_bytes()), None, "{bad}");
        }
        assert_eq!(base(&good.as_bytes()[..60]), None, "not all of it yet");
    }

    #[test]
    fn an_area_is_every_tile_its_view_shows_closer_in() {
        let a = Area {
            zoom: 12,
            left: 167_600,
            top: 365_900,
        };
        let all: Vec<_> = (0..a.tiles()).map(|k| a.tile(k).unwrap()).collect();
        assert_eq!(a.tile(all.len()), None);
        assert!(all.iter().all(|t| a.has(*t)));
        // A town, far under the 3,000 tiles and 50 MB the pick set.
        assert!((60..=140).contains(&all.len()), "{}", all.len());
        // A closer view in it: its tiles are the area's.
        let v = Area {
            zoom: 15,
            left: (a.left + 200) * 8,
            top: (a.top + 200) * 8,
        };
        assert!(
            a.covers(v)
                && !v.covers(Area {
                    zoom: 12,
                    left: 0,
                    top: 0
                })
        );
        let close = (0..v.tiles()).map(|k| v.tile(k).unwrap());
        assert!(close.filter(|t| t.z == 14).all(|t| all.contains(&t)));
        assert!(!a.has(Tile { z: 14, x: 0, y: 0 }));
        // At a pole, and over the date line, no tile off the world.
        for (left, top) in [(-200, -200), (0, (256 << 12) - 100)] {
            let a = Area {
                zoom: 12,
                left,
                top,
            };
            assert!((0..a.tiles()).all(|k| a.tile(k).is_some_and(|t| a.has(t))));
        }
    }

    #[test]
    fn the_ring_lets_the_oldest_go_and_never_an_areas() {
        let mut k = Kept::new();
        let t = |x| Tile { z: 14, x, y: 7 };
        for x in 0..RECENT as u32 {
            assert_eq!(k.looked_at(t(x)), None);
        }
        assert_eq!(k.looked_at(t(5)), None, "in it already");
        assert_eq!(k.looked_at(t(900)), Some(t(0)));
        // An area over the next two: they stay when their turn comes.
        k.areas[0] = Some(Area {
            zoom: 14,
            left: 256,
            top: 7 * 256,
        });
        assert_eq!(k.looked_at(t(901)), None);
        assert_eq!(k.looked_at(t(902)), None);
        assert_eq!(k.looked_at(t(903)), Some(t(3)));
        assert_eq!(k.looked_at(t(904)), Some(t(4)));
        assert!(!k.else_kept(0, t(2)) && k.else_kept(0, t(900)));
        k.whole = 1;
        assert_eq!(Kept::of(&k.bytes()), Some(k));
        // Damaged, short or another's: nothing.
        let mut b = k.bytes();
        b[20] ^= 4;
        assert_eq!(Kept::of(&b), None);
        assert_eq!(Kept::of(&b[..9]), None);
    }
}
