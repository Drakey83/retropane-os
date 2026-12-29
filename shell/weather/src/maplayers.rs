//! The radar's base map as layers, coloured on the device (R184 step 1,
//! sheet docs/research/sheets/r184-radar-map-looks.md, way C; approval
//! 2026-11-04).
//!
//! The PC draws a map once, as layers at the radar view's own pixels
//! (`tools/maps/radar_layers.py`, from Natural Earth and open elevation
//! data): how much of each pixel is land, the terrain's shade, and how much
//! of it each line covers (rivers, borders, roads, the coast, the labels'
//! halo and text). A look (Paper, Ink, Night) is a palette applied to those
//! layers, so every look comes from one file, a look change needs no card
//! read, and nothing is lost to a recolour (Ink made from Night lost the
//! terrain, swelled the inlets and broke thin roads: 2026-11-04).
//!
//! The file, `RPML`: the magic, a version, the width and height (each two
//! bytes, little-endian), the layer count and each layer's kind, each
//! layer's stream length (four bytes, little-endian), then one zlib stream
//! a layer, each row stored as the differences from its left neighbour.
//! One stream a layer (version 2, R184 step 3) so a map read from the card
//! is unpacked a layer a pass (~21 ms each) instead of one 167 ms pass (run
//! 2026-11-06 r184s2d). Every field is checked: it comes from a card or the
//! dock (docs/security.md, hostile input).

/// The file's first bytes.
pub const MAGIC: &[u8; 4] = b"RPML";
/// The format's version.
pub const VERSION: u8 = 2;
/// The view's width and height (the radar's page, as
/// [`crate::tiles::VIEW_W`] and [`crate::tiles::VIEW_H`]).
pub const W: usize = crate::tiles::VIEW_W;
/// See [`W`].
pub const H: usize = crate::tiles::VIEW_H;
/// The layers, in the file's order.
pub const LAYERS: usize = 8;
/// Bytes of the layers unpacked.
pub const BYTES: usize = W * H * LAYERS;
/// The header's length: the fields, then each layer's stream length.
pub const HEAD: usize = 4 + 1 + 2 + 2 + 1 + LAYERS + 4 * LAYERS;
/// Bytes of one layer unpacked.
pub const PLANE: usize = W * H;

/// A layer (its index in the file).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Layer {
    /// How much of the pixel is land (lakes are water).
    Land = 0,
    /// The terrain's light, 0 (in shadow) to 255 (facing the light).
    Shade = 1,
    /// Rivers.
    River = 2,
    /// State, province and country lines.
    Border = 3,
    /// Roads: major ones whole, minor ones at half.
    Road = 4,
    /// The coast's line.
    Coast = 5,
    /// The labels' halo (behind their text).
    Halo = 6,
    /// The labels' text and the places' dots.
    Text = 7,
}

/// Why a file was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Not an `RPML` file of this version, size and layer list.
    Header,
    /// The layers' stream damaged or the wrong length.
    Stream,
    /// The output the wrong size.
    Room,
}

/// Each layer's stream in `file` (its start and end), the header checked.
///
/// # Errors
/// A header that isn't this format's, or streams past the file's end.
pub fn streams(file: &[u8]) -> Result<[(usize, usize); LAYERS], Error> {
    let head = file.get(..HEAD).ok_or(Error::Header)?;
    let kinds_ok = head[10..10 + LAYERS]
        .iter()
        .enumerate()
        .all(|(k, &kind)| usize::from(kind) == k);
    if &head[..4] != MAGIC
        || head[4] != VERSION
        || usize::from(u16::from_le_bytes([head[5], head[6]])) != W
        || usize::from(u16::from_le_bytes([head[7], head[8]])) != H
        || usize::from(head[9]) != LAYERS
        || !kinds_ok
    {
        return Err(Error::Header);
    }
    let mut out = [(0, 0); LAYERS];
    let mut at = HEAD;
    for (k, o) in out.iter_mut().enumerate() {
        let i = 10 + LAYERS + 4 * k;
        let n = u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as usize;
        let end = at
            .checked_add(n)
            .filter(|&e| e <= file.len())
            .ok_or(Error::Header)?;
        *o = (at, end);
        at = end;
    }
    if at != file.len() {
        return Err(Error::Header);
    }
    Ok(out)
}

/// Unpacks layer `k` of a `RPML` file into `out` ([`PLANE`] bytes, a byte
/// a pixel): a layer a pass for a map read from the card.
///
/// # Errors
/// A header that isn't this format's, a damaged stream, `k` past the
/// layers or `out` not [`PLANE`] long.
pub fn unpack_layer(file: &[u8], k: usize, out: &mut [u8]) -> Result<(), Error> {
    if out.len() != PLANE || k >= LAYERS {
        return Err(Error::Room);
    }
    let (a, b) = streams(file)?[k];
    match rp_inflate::zlib(&file[a..b], out) {
        Ok(n) if n == PLANE => {}
        _ => return Err(Error::Stream),
    }
    sum_rows(out);
    Ok(())
}

/// Output bytes unpacked a step ([`Unfold::step`]): ~1.5 ms on the X51v
/// (its log, kit 21: 1,774,080 bytes in 169 ms, the rows' sums with them).
const UNFOLD: usize = 16 * 1024;

/// A `RPML` file unpacked a small step at a time, so the caller can stop
/// for a finger between any two ([`unpack_layer`] holds it ~21 ms). ~3 KB:
/// keep it off the stack.
pub struct Unfold {
    u: rp_inflate::Unpacker,
    layer: usize,
    /// The layer's stream is out; its rows are still differences.
    flat: bool,
}

impl Default for Unfold {
    fn default() -> Self {
        Self::new()
    }
}

impl Unfold {
    /// At a file's start.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            u: rp_inflate::Unpacker::new(),
            layer: 0,
            flat: false,
        }
    }

    /// Back at a file's start (another file, or after an error).
    pub const fn restart(&mut self) {
        self.u.restart();
        (self.layer, self.flat) = (0, false);
    }

    /// One step more of `file` into `out` ([`BYTES`]; the same two each
    /// time): whether every layer is out.
    ///
    /// # Errors
    /// As [`unpack`]'s; [`Self::restart`] before another try.
    pub fn step(&mut self, file: &[u8], out: &mut [u8]) -> Result<bool, Error> {
        if out.len() != BYTES {
            return Err(Error::Room);
        }
        if self.layer >= LAYERS {
            return Ok(true);
        }
        let out = &mut out[self.layer * PLANE..(self.layer + 1) * PLANE];
        if self.flat {
            sum_rows(out);
            self.u.restart();
            (self.layer, self.flat) = (self.layer + 1, false);
            return Ok(self.layer == LAYERS);
        }
        let (a, b) = streams(file)?[self.layer];
        match self.u.zlib(&file[a..b], out, UNFOLD) {
            Ok(None) => {}
            Ok(Some(n)) if n == PLANE => self.flat = true,
            _ => return Err(Error::Stream),
        }
        Ok(false)
    }
}

/// Each row's bytes from the differences the file keeps.
fn sum_rows(out: &mut [u8]) {
    for row in out.as_chunks_mut::<W>().0 {
        for x in 1..W {
            row[x] = row[x].wrapping_add(row[x - 1]);
        }
    }
}

/// Unpacks a `RPML` file into `out` ([`BYTES`]: the layers one after
/// another, a byte a pixel).
///
/// # Errors
/// A header that isn't this format's, a damaged stream, or `out` not
/// [`BYTES`] long.
pub fn unpack(file: &[u8], out: &mut [u8]) -> Result<(), Error> {
    if out.len() != BYTES {
        return Err(Error::Room);
    }
    streams(file)?;
    for (k, plane) in out.chunks_mut(PLANE).enumerate() {
        unpack_layer(file, k, plane)?;
    }
    Ok(())
}

/// A layered map's file from its layers ([`BYTES`]), as the PC's drawer
/// writes it (`tools/maps/radar_layers.py`, and rp-today's build for its
/// stand-in): for the tests.
#[cfg(any(test, feature = "pc"))]
#[must_use]
pub fn pack(layers: &[u8]) -> std::vec::Vec<u8> {
    let mut f = MAGIC.to_vec();
    f.push(VERSION);
    f.extend((W as u16).to_le_bytes());
    f.extend((H as u16).to_le_bytes());
    f.push(LAYERS as u8);
    f.extend(0..LAYERS as u8);
    let mut body = std::vec::Vec::new();
    for plane in layers.chunks(PLANE) {
        let mut diff = std::vec::Vec::with_capacity(plane.len());
        for row in plane.chunks(W) {
            let mut left = 0u8;
            for &b in row {
                diff.push(b.wrapping_sub(left));
                left = b;
            }
        }
        let z = rp_inflate::pack::zlib(&diff);
        f.extend((z.len() as u32).to_le_bytes());
        body.extend(z);
    }
    f.extend(body);
    f
}

/// A look of the map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// Dark land and water, under the smoked glass (the dark mode's map).
    Night,
    /// Warm light land, steel-blue water (the light mode's map).
    Paper,
    /// The newspaper look: off-white land with its terrain, charcoal
    /// water, black lines.
    Ink,
}

/// A look's colours: water, land, how the shade lights the land (the
/// land's colour times `lo + span * shade / 255`, in 256ths), and each
/// line layer's colour and greatest opacity (River to Text, in order).
struct Palette {
    water: u32,
    land: u32,
    lo: u32,
    span: u32,
    lines: [(u32, u32); 6],
}

/// A look's water as a pixel (opaque ARGB): what the radar's window shows
/// where its map isn't in yet (2026-11-24).
#[must_use]
pub const fn water(look: Look) -> u32 {
    0xFF00_0000 | palette(look).water
}

const fn palette(look: Look) -> Palette {
    match look {
        // The Night map of the mock-ups (radar_basemaps.py), its roads
        // dimmed from white to a light grey (M2: the rain stays the
        // brightest thing on the map).
        Look::Night => Palette {
            water: 0x06_0E18,
            land: 0x22_282E,
            lo: 141,
            span: 230,
            lines: [
                (0x28_506E, 255),
                (0xFF_FFFF, 70),
                (0xB4_BCC4, 70),
                (0x78_B4D7, 220),
                (0x00_0000, 200),
                (0xF0_F2F4, 255),
            ],
        },
        Look::Paper => Palette {
            water: 0x96_B0C4,
            land: 0xE2_DDD2,
            lo: 200,
            span: 87,
            lines: [
                (0x76_96B0, 255),
                (0x6E_6056, 150),
                (0x78_685C, 200),
                (0x5C_788E, 255),
                (0xFF_FFFF, 220),
                (0x22_2226, 255),
            ],
        },
        Look::Ink => Palette {
            water: 0x3A_3E44,
            land: 0xEC_EAE4,
            lo: 215,
            span: 56,
            lines: [
                (0x3A_3E44, 255),
                (0x1E_1E20, 120),
                (0x1E_1E20, 170),
                (0x14_1416, 255),
                (0xFF_FFFF, 230),
                (0x0E_0E10, 255),
            ],
        },
    }
}

/// `b` over `a` at `t` (of 255), each channel.
fn mix(a: u32, b: u32, t: u32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 0xFF, (b >> s) & 0xFF);
        ((x * (255 - t) + y * t + 127) / 255) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Row `y` of the map in `look` from `layers` (as [`unpack`] leaves them)
/// into `row` (opaque ARGB); a layer that isn't there is 0.
pub fn colour_row(layers: &[u8], y: usize, look: Look, row: &mut [u32]) {
    colour_with(&lit(look), layers, y, look, row);
}

/// The land's colour in `look` at each of the terrain's 256 lights.
fn lit(look: Look) -> [u32; 256] {
    let p = palette(look);
    core::array::from_fn(|shade| {
        let lit = p.lo + p.span * shade as u32 / 255;
        let ch = |s: u32| (((p.land >> s) & 0xFF) * lit / 256).min(255) << s;
        ch(16) | ch(8) | ch(0)
    })
}

/// [`colour_row`], the land's colours made beforehand ([`lit`]).
///
/// The usual way (and ours until R1155) works out every layer at every
/// pixel: the X51v's loop stood still for 510 to 560 ms as Radar opened
/// (kit 20), over 1,300 clocks a pixel. A map is mostly plain land or plain
/// water with no line on it, so ours looks a light up, blends only at a
/// shore, and asks four pixels at once whether a line layer has anything
/// there. The same pixels, bit for bit.
fn colour_with(land: &[u32; 256], layers: &[u8], y: usize, look: Look, row: &mut [u32]) {
    let p = palette(look);
    let line = |l: Layer| -> &[u8; W] {
        const NONE: [u8; W] = [0; W];
        layers
            .get(l as usize * PLANE + y * W..)
            .and_then(|r| r.first_chunk())
            .unwrap_or(&NONE)
    };
    let (land_at, shade) = (line(Layer::Land), line(Layer::Shade));
    for ((out, &on), &s) in row.iter_mut().zip(land_at).zip(shade) {
        let c = match on {
            255 => land[usize::from(s)],
            0 => p.water,
            t => mix(p.water, land[usize::from(s)], u32::from(t)),
        };
        *out = 0xFF00_0000 | c;
    }
    for (&l, &(colour, alpha)) in LINES.iter().zip(&p.lines) {
        let fours = line(l).as_chunks::<4>().0;
        for (four, out) in fours.iter().zip(row.chunks_mut(4)) {
            if u32::from_ne_bytes(*four) == 0 {
                continue;
            }
            for (&cover, out) in four.iter().zip(out) {
                if cover != 0 {
                    *out = 0xFF00_0000 | mix(*out, colour, alpha * u32::from(cover) / 255);
                }
            }
        }
    }
}

/// The line layers in the order they are laid down.
const LINES: [Layer; 6] = [
    Layer::River,
    Layer::Border,
    Layer::Road,
    Layer::Coast,
    Layer::Halo,
    Layer::Text,
];

/// The rain's opacity per look (R184 step 2, M6: slightly stronger on
/// the light map): a factor on RainViewer's own alpha, in 256ths. Night
/// keeps today's rain (256); Paper's and Ink's are fitted by
/// `tools/maps/rain_opacity.py` so the rain's mean colour difference from
/// the land (CIE DeltaE 2000) reaches the same share of what the map allows
/// as Night's (0.625); the test below fits them again.
#[must_use]
pub const fn rain_k(look: Look) -> u32 {
    match look {
        Look::Night => 256,
        Look::Paper => 345,
        Look::Ink => 369,
    }
}

/// A rain pixel `c` (ARGB, straight alpha: RainViewer's) over the map's
/// pixel `m` in `look`, opaque.
#[must_use]
pub fn rain_over(m: u32, c: u32, look: Look) -> u32 {
    let a = (((c >> 24) * rain_k(look) + 128) >> 8).min(255);
    0xFF00_0000 | if a == 0 { m } else { mix(m, c, a) }
}

/// The whole view in `look` into `out` ([`W`] x [`H`]).
pub fn colour(layers: &[u8], look: Look, out: &mut [u32]) {
    colour_rows(layers, look, 0..H, out);
}

/// `rows` of the view in `look` into their place in `out`: [`colour`] in
/// parts.
pub fn colour_rows(layers: &[u8], look: Look, rows: core::ops::Range<usize>, out: &mut [u32]) {
    let land = lit(look);
    let some = out.as_chunks_mut::<W>().0.iter_mut().enumerate().take(H);
    for (y, row) in some.take(rows.end).skip(rows.start) {
        colour_with(&land, layers, y, look, row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(layers: &[u8]) -> Vec<u8> {
        pack(layers)
    }

    /// A map: land on the right half, a road across, a label's text.
    fn layers() -> Vec<u8> {
        let mut l = vec![0u8; BYTES];
        let plane = |k: Layer| k as usize * W * H;
        for y in 0..H {
            for x in 0..W {
                let i = y * W + x;
                l[plane(Layer::Land) + i] = if x >= W / 2 { 255 } else { 0 };
                l[plane(Layer::Shade) + i] = (x * 255 / W) as u8;
            }
            l[plane(Layer::Road) + y * W + 300] = 255;
        }
        l[plane(Layer::Text) + 100 * W + 350] = 255;
        l
    }

    /// [`colour_row`] as it was until R1155, every layer at every pixel.
    fn every_layer(layers: &[u8], y: usize, look: Look, row: &mut [u32]) {
        let p = palette(look);
        let at = |l: Layer, x: usize| {
            u32::from(
                layers
                    .get(l as usize * W * H + y * W + x)
                    .copied()
                    .unwrap_or(0),
            )
        };
        for (x, out) in row.iter_mut().enumerate().take(W) {
            let lit = p.lo + p.span * at(Layer::Shade, x) / 255;
            let ch = |s: u32| (((p.land >> s) & 0xFF) * lit / 256).min(255) << s;
            let land = ch(16) | ch(8) | ch(0);
            let mut c = mix(p.water, land, at(Layer::Land, x));
            for (k, &(colour, alpha)) in p.lines.iter().enumerate() {
                let cover = at(LINES[k], x);
                if cover != 0 {
                    c = mix(c, colour, alpha * cover / 255);
                }
            }
            *out = 0xFF00_0000 | c;
        }
    }

    /// The quick way's pixels are the slow way's: every light, shores,
    /// lines alone and crossing at any place, a layer cut short.
    #[test]
    fn the_quick_colouring_is_the_whole_one_bit_for_bit() {
        let mut l = layers();
        let mut r = 0x1234_5678u32;
        for (i, b) in l.iter_mut().enumerate() {
            r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (plane, y) = (i / PLANE, i % PLANE / W);
            let v = (r >> 24) as u8;
            match plane {
                // (rows of noise, of shores and of plain land and water)
                0 if y % 3 == 0 => *b = v,
                1 => *b = v,
                2.. if y % 2 == 0 && r >> 16 & 7 == 0 => *b = v,
                _ => {}
            }
        }
        for look in [Look::Night, Look::Paper, Look::Ink] {
            for cut in [BYTES, 6 * PLANE + 40 * W] {
                let (mut a, mut b) = (vec![0u32; W], vec![0u32; W]);
                for y in 0..H {
                    every_layer(&l[..cut], y, look, &mut a);
                    colour_row(&l[..cut], y, look, &mut b);
                    assert!(a == b, "{look:?}, {cut} bytes, row {y}");
                }
            }
        }
    }

    #[test]
    fn layers_unpack_as_they_were_drawn() {
        let l = layers();
        let mut out = vec![0u8; BYTES];
        assert_eq!(unpack(&file(&l), &mut out), Ok(()));
        assert!(out == l);
    }

    /// R1198: in steps it is the same map, a damaged one is refused, and
    /// one begun again after a stop starts clean.
    #[test]
    fn a_map_unpacked_and_coloured_in_steps_is_the_same() {
        let (l, mut out) = (layers(), vec![0u8; BYTES]);
        let good = file(&l);
        let mut u = Unfold::new();
        for _ in 0..5 {
            assert_eq!(u.step(&good, &mut out), Ok(false));
        }
        u.restart();
        out.fill(0xA5);
        let mut n = 0;
        while !u.step(&good, &mut out).unwrap() {
            n += 1;
            assert!(n < 1000, "never done");
        }
        assert!(out == l);
        assert_eq!(u.step(&good, &mut out), Ok(true), "stays done");
        u.restart();
        let mut bad = good.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        let e = loop {
            match u.step(&bad, &mut out) {
                Ok(done) => assert!(!done, "a damaged map passed"),
                Err(e) => break e,
            }
        };
        assert_eq!(e, Error::Stream);
        let (mut a, mut b) = (vec![0u32; W * H], vec![0u32; W * H]);
        for look in [Look::Night, Look::Paper] {
            colour(&l, look, &mut a);
            b.fill(0);
            for y in (0..H).step_by(32) {
                colour_rows(&l, look, y..(y + 32).min(H), &mut b);
            }
            assert!(a == b, "{look:?}");
        }
    }

    /// Hostile input (docs/security.md): every header field and the stream
    /// checked, never a fault.
    #[test]
    fn a_damaged_or_foreign_file_is_refused() {
        let good = file(&layers());
        let mut out = vec![0u8; BYTES];
        for (at, v) in [
            (0, b'X'),
            (4, 1),
            (5, 0),
            (7, 0),
            (9, 7),
            (12, 5),
            (20, 0xFF),
        ] {
            let mut f = good.clone();
            f[at] = v;
            assert_eq!(unpack(&f, &mut out), Err(Error::Header), "byte {at}");
        }
        let mut f = good.clone();
        let n = f.len();
        f[n - 6] ^= 0x55;
        assert!(unpack(&f, &mut out).is_err(), "a damaged stream");
        assert_eq!(unpack(&good[..HEAD - 1], &mut out), Err(Error::Header));
        assert_eq!(
            unpack(&good[..HEAD + 20], &mut out),
            Err(Error::Header),
            "short"
        );
        let mut long = good.clone();
        long.push(0);
        assert_eq!(unpack(&long, &mut out), Err(Error::Header), "bytes after");
        assert_eq!(unpack(&good, &mut out[1..]), Err(Error::Room));
        let mut plane = vec![0u8; PLANE];
        assert_eq!(unpack_layer(&good, LAYERS, &mut plane), Err(Error::Room));
        // A stream length that wraps past the end.
        let mut f = good.clone();
        f[10 + LAYERS..14 + LAYERS].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(unpack(&f, &mut out), Err(Error::Header));
    }

    /// A layer a pass gives what the whole unpack gives (R184 step 3).
    #[test]
    fn a_layer_at_a_time_unpacks_the_same_map() {
        let l = layers();
        let f = file(&l);
        let mut out = vec![0u8; BYTES];
        for (k, plane) in out.chunks_mut(PLANE).enumerate() {
            assert_eq!(unpack_layer(&f, k, plane), Ok(()));
        }
        assert!(out == l);
    }

    /// CIE DeltaE 2000 between two sRGB colours (the fit's measure, as
    /// `tools/maps/rain_opacity.py` computes it).
    fn de2000(p: [u32; 3], q: [u32; 3]) -> f64 {
        fn lab(c: [u32; 3]) -> [f64; 3] {
            let lin = |v: u32| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
            let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
            let f = |t: f64| {
                if t > 216.0 / 24389.0 {
                    t.cbrt()
                } else {
                    (24389.0 / 27.0 * t + 16.0) / 116.0
                }
            };
            let (fx, fy, fz) = (f(x), f(y), f(z));
            [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
        }
        let ([l1, a1, b1], [l2, a2, b2]) = (lab(p), lab(q));
        let cm = (a1.hypot(b1) + a2.hypot(b2)) / 2.0;
        let g = 0.5 * (1.0 - (cm.powi(7) / (cm.powi(7) + 25f64.powi(7))).sqrt());
        let (a1, a2) = (a1 * (1.0 + g), a2 * (1.0 + g));
        let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
        let h1 = b1.atan2(a1).to_degrees().rem_euclid(360.0);
        let h2 = b2.atan2(a2).to_degrees().rem_euclid(360.0);
        let (dl, dc) = (l2 - l1, c2 - c1);
        let mut dh = 0.0;
        if c1 * c2 != 0.0 {
            dh = h2 - h1;
            if dh > 180.0 {
                dh -= 360.0;
            } else if dh < -180.0 {
                dh += 360.0;
            }
        }
        let dhh = 2.0 * (c1 * c2).sqrt() * (dh / 2.0).to_radians().sin();
        let (lm, cm) = ((l1 + l2) / 2.0, (c1 + c2) / 2.0);
        let mut hm = h1 + h2;
        if c1 * c2 != 0.0 {
            if (h1 - h2).abs() > 180.0 {
                hm += if h1 + h2 < 360.0 { 360.0 } else { -360.0 };
            }
            hm /= 2.0;
        }
        let cos = |d: f64| d.to_radians().cos();
        let t = 1.0 - 0.17 * cos(hm - 30.0) + 0.24 * cos(2.0 * hm) + 0.32 * cos(3.0 * hm + 6.0)
            - 0.20 * cos(4.0 * hm - 63.0);
        let sl = 1.0 + 0.015 * (lm - 50.0).powi(2) / (20.0 + (lm - 50.0).powi(2)).sqrt();
        let sc = 1.0 + 0.045 * cm;
        let sh = 1.0 + 0.015 * cm * t;
        let rt = -2.0
            * (cm.powi(7) / (cm.powi(7) + 25f64.powi(7))).sqrt()
            * (60.0 * (-((hm - 275.0) / 25.0).powi(2)).exp())
                .to_radians()
                .sin();
        ((dl / sl).powi(2) + (dc / sc).powi(2) + (dhh / sh).powi(2) + rt * (dc / sc) * (dhh / sh))
            .sqrt()
    }

    /// The rain's factors are the fit's (R184 step 2): each light look's
    /// share of its most contrast (every colour opaque) matches Night's at
    /// 256 to within a step of the factor, over every colour of the test
    /// tile (RainViewer's scheme 2).
    #[test]
    fn the_rain_factors_are_fitted() {
        let png = include_bytes!("../tests/data/rainviewer-7-29-52.png");
        let mut tile = vec![0u32; 256 * 256];
        let mut data = vec![0u8; 256 * 1024];
        let mut raw = vec![0u8; 256 * (1 + 256 * 4)];
        assert_eq!(
            crate::png::decode(png, &mut tile, &mut data, &mut raw),
            Ok((256, 256))
        );
        let mut colours: Vec<u32> = tile.iter().copied().filter(|c| c >> 24 != 0).collect();
        colours.sort_unstable();
        colours.dedup();
        assert!(colours.len() > 30, "the tile's colours");
        let rgb = |c: u32| [(c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF];
        let land = |look: Look| {
            let p = palette(look);
            let lit = p.lo + p.span * 128 / 255;
            let ch = |s: u32| (((p.land >> s) & 0xFF) * lit / 256).min(255);
            [ch(16), ch(8), ch(0)]
        };
        let contrast = |look: Look, k: u32| {
            let m = land(look);
            let mm = m[0] << 16 | m[1] << 8 | m[2];
            colours
                .iter()
                .map(|&c| {
                    let a = (((c >> 24) * k + 128) >> 8).min(255);
                    de2000(m, rgb(mix(mm, c, a)))
                })
                .sum::<f64>()
                / colours.len() as f64
        };
        let share = |look: Look, k: u32| contrast(look, k) / contrast(look, 1 << 16);
        let target = share(Look::Night, rain_k(Look::Night));
        for look in [Look::Paper, Look::Ink] {
            let k = rain_k(look);
            assert!(
                share(look, k - 1) < target && target <= share(look, k + 1),
                "{look:?}"
            );
            assert!(k > rain_k(Look::Night), "{look:?}: stronger than on Night");
        }
        // Night's rain is today's: RainViewer's alpha as it came.
        let c = 0x8C3C_BE50;
        assert_eq!(
            rain_over(0x22_282E, c, Look::Night),
            0xFF00_0000 | mix(0x22_282E, c, 0x8C)
        );
        assert_eq!(rain_over(0x22_282E, 0, Look::Paper), 0xFF22_282E);
    }

    /// Every look from the same layers, each keeping what the others do:
    /// water and land apart, the terrain's light, the road and the text
    /// (Ink made from Night lost all four: 2026-11-04).
    #[test]
    fn every_look_keeps_water_land_terrain_and_lines() {
        let l = layers();
        let lum = |c: u32| ((c >> 16) & 0xFF) * 77 + ((c >> 8) & 0xFF) * 150 + (c & 0xFF) * 29;
        for look in [Look::Night, Look::Paper, Look::Ink] {
            let mut row = [0u32; W];
            colour_row(&l, 100, look, &mut row);
            let (water, lit, dim) = (row[10], row[W - 10], row[W / 2 + 10]);
            assert_ne!(water, lit, "{look:?}: water and land");
            assert!(lum(lit) > lum(dim), "{look:?}: the terrain's light");
            assert_ne!(row[300], row[310], "{look:?}: the road");
            assert_ne!(row[350], row[351], "{look:?}: the text");
            assert!(row.iter().all(|c| c >> 24 == 0xFF), "opaque");
        }
        // The light looks are light, Night dark.
        let mut n = [0u32; W];
        let mut p = [0u32; W];
        colour_row(&l, 100, Look::Night, &mut n);
        colour_row(&l, 100, Look::Paper, &mut p);
        assert!(lum(p[W - 10]) > 3 * lum(n[W - 10]));
    }
}
