//! Street data for the map (R477, the pick B, 2026-12-25): reads a vector
//! tile (Mapbox Vector Tile 2, the `OpenMapTiles` layers `OpenFreeMap`
//! serves), unpacked, where it lies.
//!
//! Iterate, don't imitate (rule 0):
//! - **Their way.** A phone's map library turns each tile into objects (a
//!   list of points a feature, a table of tags), then into triangles for its
//!   GPU: megabytes a tile, kept while it is on the screen.
//! - **Ours.** Nothing is built: a pass over the tile's own bytes hands out
//!   each feature with a cursor over its points, to be drawn once into the
//!   layers the map already colors ([`crate::maplayers`]).
//! - **Why it wins.** No memory but the tile's, one drawer for every look,
//!   and a pan or a look change never reads the tile again.
//!
//! A tile comes from the network or a card: every length and count is
//! checked, nothing in it can make a loop longer than its bytes
//! (docs/security.md, hostile input).

/// Why a tile was not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// A length or a number runs past the end.
    Short,
    /// A field that no tile has.
    Bad,
    /// More to draw than any map has ([`Work`]).
    Long,
}

/// How much a step may still draw, in points looked at, so that no tile,
/// however it was made, holds the screen up: a step stops at its share and
/// the next goes on from there.
#[derive(Clone, Copy, Debug)]
pub struct Work {
    share: u32,
    done: u32,
}

impl Work {
    /// A step of about `share` points.
    #[must_use]
    pub const fn new(share: u32) -> Self {
        Self { share, done: 0 }
    }

    /// `n` more points were looked at.
    pub const fn add(&mut self, n: u32) {
        self.done = self.done.saturating_add(n);
    }

    /// Whether the step has had its share.
    #[must_use]
    pub const fn over(&self) -> bool {
        self.done >= self.share
    }

    /// The points looked at.
    #[must_use]
    pub const fn done(&self) -> u32 {
        self.done
    }
}

/// A cursor over protocol-buffer bytes.
#[derive(Clone, Copy)]
struct Buf<'a>(&'a [u8]);

/// A field's value.
enum Val<'a> {
    Num(u64),
    Bytes(&'a [u8]),
}

impl<'a> Buf<'a> {
    fn varint(&mut self) -> Result<u64, Error> {
        let mut v = 0u64;
        for k in 0..10 {
            let (&b, rest) = self.0.split_first().ok_or(Error::Short)?;
            self.0 = rest;
            v |= u64::from(b & 0x7F) << (7 * k);
            if b < 0x80 {
                return Ok(v);
            }
        }
        Err(Error::Bad)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.0.len() {
            return Err(Error::Short);
        }
        let (a, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(a)
    }

    /// The next field's number and value; `None` at the end.
    fn field(&mut self) -> Result<Option<(u64, Val<'a>)>, Error> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let key = self.varint()?;
        let val = match key & 7 {
            0 => Val::Num(self.varint()?),
            1 => Val::Bytes(self.take(8)?),
            2 => {
                let n = usize::try_from(self.varint()?).map_err(|_| Error::Short)?;
                Val::Bytes(self.take(n)?)
            }
            5 => Val::Bytes(self.take(4)?),
            _ => return Err(Error::Bad),
        };
        Ok(Some((key >> 3, val)))
    }
}

/// What a feature's points make.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    /// Single points (a place's name).
    Point,
    /// Lines (streets, rivers).
    Line,
    /// Rings, filled (water, parks).
    Area,
}

/// A step along a feature's points, in the tile's own units (0 to the
/// layer's extent, a little past it either side).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// A new point, line or ring starts here.
    Move(i32, i32),
    /// A straight line to here.
    Line(i32, i32),
    /// The ring closed.
    Close,
}

/// The cursor over a feature's points. It ends at the first step the bytes
/// don't hold whole.
#[derive(Clone, Copy)]
pub struct Steps<'a> {
    buf: Buf<'a>,
    cmd: u8,
    left: u32,
    x: i32,
    y: i32,
}

impl Iterator for Steps<'_> {
    type Item = Step;

    fn next(&mut self) -> Option<Step> {
        while self.left == 0 {
            let c = u32::try_from(self.buf.varint().ok()?).ok()?;
            (self.cmd, self.left) = ((c & 7) as u8, c >> 3);
            // A close takes no bytes of its own: one a command, so a count
            // can't spin.
            if self.cmd == 7 {
                self.left = 0;
                return (c >> 3 == 1).then_some(Step::Close);
            }
            if self.cmd != 1 && self.cmd != 2 {
                return None;
            }
        }
        self.left -= 1;
        let (dx, dy) = (self.delta()?, self.delta()?);
        (self.x, self.y) = (self.x.checked_add(dx)?, self.y.checked_add(dy)?);
        Some(if self.cmd == 1 {
            Step::Move(self.x, self.y)
        } else {
            Step::Line(self.x, self.y)
        })
    }
}

impl Steps<'_> {
    fn delta(&mut self) -> Option<i32> {
        let v = u32::try_from(self.buf.varint().ok()?).ok()?;
        Some((v >> 1) as i32 ^ -((v & 1) as i32))
    }
}

/// Every this many of a layer's values one's place is kept.
const STRIDE: usize = 16;
/// The places kept. A value past them is no text: walked to one by one, a
/// tile of nothing but names would take minutes (Seattle's most: 203 of
/// the 2,048 these reach).
const MARKS: usize = 128;
/// The fields walked to a value at most, of any kind: a real layer has its
/// values one after another, so [`STRIDE`] are enough.
const WALK: usize = 4 * STRIDE;
/// The tags of a feature looked at (a city's name in every language: 79).
const TAGS: usize = 256;

/// A layer's keys and values, as a feature's tags number them.
struct Tags<'a> {
    layer: &'a [u8],
    /// The bytes left at every [`STRIDE`]th value.
    marks: [u32; MARKS],
    class: Option<u64>,
    name: Option<u64>,
    latin: Option<u64>,
}

impl<'a> Tags<'a> {
    fn of(layer: &'a [u8]) -> Result<Self, Error> {
        let mut t = Self {
            layer,
            marks: [0; MARKS],
            class: None,
            name: None,
            latin: None,
        };
        let (mut keys, mut values) = (0u64, 0usize);
        let mut b = Buf(layer);
        loop {
            let left = b.0.len();
            match b.field()? {
                None => return Ok(t),
                Some((3, Val::Bytes(k))) => {
                    match k {
                        b"class" => t.class = Some(keys),
                        b"name" => t.name = Some(keys),
                        b"name:latin" => t.latin = Some(keys),
                        _ => {}
                    }
                    keys += 1;
                }
                Some((4, Val::Bytes(_))) => {
                    if values.is_multiple_of(STRIDE) && values / STRIDE < MARKS {
                        t.marks[values / STRIDE] = left as u32;
                    }
                    values += 1;
                }
                _ => {}
            }
        }
    }

    /// Value `n` if it is text.
    fn text(&self, n: u64) -> Option<&'a [u8]> {
        let n = usize::try_from(n).ok()?;
        let mark = n / STRIDE;
        let left = *self.marks.get(mark)? as usize;
        if left == 0 {
            return None;
        }
        let mut b = Buf(&self.layer[self.layer.len() - left..]);
        let mut at = mark * STRIDE;
        for _ in 0..WALK {
            if let (4, Val::Bytes(v)) = b.field().ok()?? {
                if at == n {
                    return match Buf(v).field().ok()? {
                        Some((1, Val::Bytes(s))) => Some(s),
                        _ => None,
                    };
                }
                at += 1;
            }
        }
        None
    }
}

/// A feature of a tile.
pub struct Feature<'a> {
    /// Its layer's name (`water`, `transportation`, `place`...).
    pub layer: &'a [u8],
    /// The units across the tile (4096 as a rule).
    pub extent: u32,
    /// What its points make.
    pub shape: Shape,
    /// Its kind in the layer (`motorway`, `minor`, `river`), empty if none.
    pub class: &'a [u8],
    /// Its name in its own country's writing, empty if none.
    pub name: &'a [u8],
    /// The same name in Latin letters (Tokyo for 東京), for a font that
    /// lacks its own; empty if the map has none.
    pub latin: &'a [u8],
    geometry: &'a [u8],
}

impl<'a> Feature<'a> {
    /// Its points, from the first.
    #[must_use]
    pub fn steps(&self) -> Steps<'a> {
        Steps {
            buf: Buf(self.geometry),
            cmd: 0,
            left: 0,
            x: 0,
            y: 0,
        }
    }
}

/// Every feature of the layers `wants` says yes to, in the tile's order.
///
/// # Errors
///
/// [`Error`] at the first length or number the tile can't hold; the features
/// before it have been handed out.
pub fn read<'a>(
    tile: &'a [u8],
    wants: impl Fn(&[u8]) -> bool,
    mut each: impl FnMut(&Feature<'a>),
) -> Result<(), Error> {
    let mut t = Buf(tile);
    while let Some(f) = t.field()? {
        let (3, Val::Bytes(layer)) = f else { continue };
        let (mut name, mut extent) = (&[][..], 4096u64);
        let mut b = Buf(layer);
        while let Some(f) = b.field()? {
            match f {
                (1, Val::Bytes(n)) => name = n,
                (5, Val::Num(n)) => extent = n,
                _ => {}
            }
        }
        if !wants(name) {
            continue;
        }
        let extent = u32::try_from(extent).map_err(|_| Error::Bad)?;
        if !(256..=65_536).contains(&extent) {
            return Err(Error::Bad);
        }
        let tags = Tags::of(layer)?;
        let mut b = Buf(layer);
        while let Some(f) = b.field()? {
            if let (2, Val::Bytes(f)) = f
                && let Some(f) = feature(f, name, extent, &tags)?
            {
                each(&f);
            }
        }
    }
    Ok(())
}

/// One feature; `None` if its kind is unknown.
fn feature<'a>(
    f: &'a [u8],
    layer: &'a [u8],
    extent: u32,
    tags: &Tags<'a>,
) -> Result<Option<Feature<'a>>, Error> {
    let (mut numbers, mut kind, mut geometry) = (&[][..], 0, &[][..]);
    let mut b = Buf(f);
    while let Some(f) = b.field()? {
        match f {
            (2, Val::Bytes(v)) => numbers = v,
            (3, Val::Num(v)) => kind = v,
            (4, Val::Bytes(v)) => geometry = v,
            _ => {}
        }
    }
    let shape = match kind {
        1 => Shape::Point,
        2 => Shape::Line,
        3 => Shape::Area,
        _ => return Ok(None),
    };
    let (mut class, mut name, mut latin) = (&[][..], &[][..], &[][..]);
    let mut n = Buf(numbers);
    for _ in 0..TAGS {
        if n.0.is_empty() {
            break;
        }
        let (k, v) = (n.varint()?, n.varint()?);
        if tags.class == Some(k) {
            class = tags.text(v).unwrap_or_default();
        } else if tags.name == Some(k) {
            name = tags.text(v).unwrap_or_default();
        } else if tags.latin == Some(k) {
            latin = tags.text(v).unwrap_or_default();
        }
    }
    Ok(Some(Feature {
        layer,
        extent,
        shape,
        class,
        name,
        latin,
        geometry,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn num(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn bytes(field: u64, b: &[u8], out: &mut Vec<u8>) {
        num(field << 3 | 2, out);
        num(b.len() as u64, out);
        out.extend_from_slice(b);
    }

    fn packed(v: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        for &n in v {
            num(u64::from(n), &mut out);
        }
        out
    }

    const fn zig(v: i32) -> u32 {
        ((v << 1) ^ (v >> 31)) as u32
    }

    fn feat(tags: &[u32], kind: u64, geometry: &[u32]) -> Vec<u8> {
        let mut f = Vec::new();
        bytes(2, &packed(tags), &mut f);
        num(3 << 3, &mut f);
        num(kind, &mut f);
        bytes(4, &packed(geometry), &mut f);
        f
    }

    /// A tile of two layers: a street with a class and the last of 40
    /// names, and a triangle of water.
    fn tile() -> Vec<u8> {
        let mut roads = Vec::new();
        num(15 << 3, &mut roads);
        num(2, &mut roads);
        bytes(1, b"transportation_name", &mut roads);
        let line = [
            1 << 3 | 1,
            zig(10),
            zig(20),
            2 << 3 | 2,
            zig(5),
            zig(-30),
            zig(0),
            zig(7),
        ];
        bytes(2, &feat(&[1, 0, 0, 40], 2, &line), &mut roads);
        bytes(3, b"name", &mut roads);
        bytes(3, b"class", &mut roads);
        let text = |s: &str, out: &mut Vec<u8>| {
            let mut v = Vec::new();
            bytes(1, s.as_bytes(), &mut v);
            bytes(4, &v, out);
        };
        text("minor", &mut roads);
        for k in 1..=40 {
            text(&std::format!("Street {k}"), &mut roads);
        }
        let mut water = Vec::new();
        bytes(1, b"water", &mut water);
        let ring = [
            1 << 3 | 1,
            0,
            0,
            2 << 3 | 2,
            zig(100),
            0,
            0,
            zig(100),
            1 << 3 | 7,
        ];
        bytes(2, &feat(&[], 3, &ring), &mut water);
        num(5 << 3, &mut water);
        num(512, &mut water);
        let mut t = Vec::new();
        bytes(3, &roads, &mut t);
        bytes(3, &water, &mut t);
        t
    }

    #[test]
    fn a_street_comes_with_its_name_and_its_points() {
        let t = tile();
        let mut seen = 0;
        read(
            &t,
            |l| l == b"transportation_name",
            |f| {
                seen += 1;
                assert_eq!((f.class, f.name), (&b"minor"[..], &b"Street 40"[..]));
                assert_eq!((f.shape, f.extent), (Shape::Line, 4096));
                let p: Vec<Step> = f.steps().collect();
                assert_eq!(
                    p,
                    [Step::Move(10, 20), Step::Line(15, -10), Step::Line(15, -3)]
                );
            },
        )
        .unwrap();
        assert_eq!(seen, 1, "the layer not wanted isn't handed out");
    }

    /// Every country's names: its own writing, and the Latin letters beside.
    #[test]
    fn a_name_comes_in_its_own_writing_and_in_latin_letters() {
        let mut l = Vec::new();
        bytes(1, b"place", &mut l);
        bytes(2, &feat(&[0, 0, 1, 1], 1, &[9, 0, 0]), &mut l);
        for k in ["name", "name:latin"] {
            bytes(3, k.as_bytes(), &mut l);
        }
        for s in ["東京", "Tokyo"] {
            let mut v = Vec::new();
            bytes(1, s.as_bytes(), &mut v);
            bytes(4, &v, &mut l);
        }
        let mut t = Vec::new();
        bytes(3, &l, &mut t);
        let mut seen = 0;
        read(
            &t,
            |_| true,
            |f| {
                seen += 1;
                assert_eq!((f.name, f.latin), ("東京".as_bytes(), &b"Tokyo"[..]));
            },
        )
        .unwrap();
        assert_eq!(seen, 1);
    }

    /// Hostile: a layer of nothing but names, each feature asking for the
    /// last one: past the most kept a name is none, not walked to.
    #[test]
    fn a_name_past_the_most_kept_is_none() {
        let shown = |n: usize| {
            let mut l = Vec::new();
            bytes(1, b"place", &mut l);
            bytes(2, &feat(&[0, n as u32 - 1], 1, &[9, 0, 0]), &mut l);
            bytes(3, b"name", &mut l);
            for _ in 0..n {
                bytes(4, &[0x0A, 1, b'A'], &mut l);
            }
            let (mut t, mut named) = (Vec::new(), 0);
            bytes(3, &l, &mut t);
            read(&t, |_| true, |f| named = f.name.len()).unwrap();
            named
        };
        assert_eq!((shown(MARKS * STRIDE), shown(MARKS * STRIDE + 1)), (1, 0));
    }

    /// Hostile: fields no reader knows between two values are counted too,
    /// or each feature would walk them all.
    #[test]
    fn a_name_behind_a_heap_of_unknown_fields_is_none() {
        let shown = |between: usize| {
            let mut l = Vec::new();
            bytes(1, b"place", &mut l);
            bytes(2, &feat(&[0, 1], 1, &[9, 0, 0]), &mut l);
            bytes(3, b"name", &mut l);
            bytes(4, &[0x0A, 1, b'A'], &mut l);
            for _ in 0..between {
                l.extend([15 << 3, 0]);
            }
            bytes(4, &[0x0A, 1, b'B'], &mut l);
            let (mut t, mut named) = (Vec::new(), Vec::new());
            bytes(3, &l, &mut t);
            read(&t, |_| true, |f| named = f.name.to_vec()).unwrap();
            named
        };
        assert_eq!(shown(WALK - 2), b"B");
        assert_eq!(shown(WALK - 1), b"");
        assert_eq!(shown(100_000), b"");
    }

    #[test]
    fn water_closes_its_ring_in_its_own_units() {
        let t = tile();
        read(
            &t,
            |l| l == b"water",
            |f| {
                assert_eq!((f.shape, f.extent), (Shape::Area, 512));
                assert_eq!(f.steps().last(), Some(Step::Close));
                assert_eq!(f.steps().count(), 4);
            },
        )
        .unwrap();
    }

    /// Cut anywhere, or any byte changed: an answer or an error, never a
    /// panic, and never more steps than the bytes can hold.
    #[test]
    fn a_damaged_tile_never_panics_or_spins() {
        let t = tile();
        let walk = |t: &[u8]| {
            let _ = read(
                t,
                |_| true,
                |f| {
                    assert!(f.steps().count() <= t.len());
                },
            );
        };
        for n in 0..t.len() {
            walk(&t[..n]);
            for x in [0x01, 0x07, 0x80, 0xFF] {
                let mut d = t.clone();
                d[n] ^= x;
                walk(&d);
            }
        }
        // A close said half a billion times is no ring at all.
        let spin = Steps {
            buf: Buf(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
            cmd: 0,
            left: 0,
            x: 0,
            y: 0,
        };
        assert_eq!(spin.count(), 0);
    }
}

/// Tiles made up for the tests, in the served format.
#[cfg(test)]
pub(crate) mod made_up {
    use std::vec::Vec;

    fn num(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn bytes(field: u64, b: &[u8], out: &mut Vec<u8>) {
        num(field << 3 | 2, out);
        num(b.len() as u64, out);
        out.extend_from_slice(b);
    }

    /// A feature's kind and its points packed.
    pub type Drawn = (u64, Vec<u8>);

    fn path(p: &[(i32, i32)], pen: &mut (i32, i32), out: &mut Vec<u8>) {
        for (k, &(x, y)) in p.iter().enumerate() {
            if k == 0 {
                num(9, out);
            } else if k == 1 {
                num((p.len() as u64 - 1) << 3 | 2, out);
            }
            for d in [x - pen.0, y - pen.1] {
                num(u64::from(((d << 1) ^ (d >> 31)) as u32), out);
            }
            *pen = (x, y);
        }
    }

    pub fn line(p: &[(i32, i32)]) -> Drawn {
        let mut out = Vec::new();
        path(p, &mut (0, 0), &mut out);
        (2, out)
    }

    pub fn area(rings: &[Vec<(i32, i32)>]) -> Drawn {
        let (mut out, mut pen) = (Vec::new(), (0, 0));
        for r in rings {
            path(r, &mut pen, &mut out);
            num(15, &mut out);
        }
        (3, out)
    }

    /// A tile of one feature a layer: its layer, what it draws, its class.
    pub fn tile(features: &[(&str, Drawn, &str)]) -> Vec<u8> {
        let mut t = Vec::new();
        for (layer, drawn, class) in features {
            t.extend(named(layer, drawn.clone(), class, "", ""));
        }
        t
    }

    /// A tile of one feature with a class and names.
    pub fn named(layer: &str, drawn: Drawn, class: &str, name: &str, latin: &str) -> Vec<u8> {
        let (kind, geometry) = drawn;
        let (mut t, mut l, mut f) = (Vec::new(), Vec::new(), Vec::new());
        bytes(1, layer.as_bytes(), &mut l);
        bytes(2, &[0, 0, 1, 1, 2, 2], &mut f);
        num(3 << 3, &mut f);
        num(kind, &mut f);
        bytes(4, &geometry, &mut f);
        bytes(2, &f, &mut l);
        for (key, value) in [("class", class), ("name", name), ("name:latin", latin)] {
            let mut v = Vec::new();
            bytes(3, key.as_bytes(), &mut l);
            bytes(1, value.as_bytes(), &mut v);
            bytes(4, &v, &mut l);
        }
        bytes(3, &l, &mut t);
        t
    }
}
