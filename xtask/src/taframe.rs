//! R991: what a Half-Life frame asks of the 2700G's render, counted on
//! the PC from the frame's own words (`-rptadump`'s `shot-N.ta`).
//!
//! The render was 34 ms a frame at t0a0's start (today-0219) against
//! 15-21 ms in other maps: the device times the whole render only, so
//! which of its work grew is read here from the words the chip was given.
//! The 2700G's 3D stage works in two parts (a PowerVR TBDR): the ISP
//! depth-tests every triangle's pixels, hidden or not, and the TSP
//! textures and shades what's left: the nearest opaque layer once a pixel,
//! then every blended or alpha-tested layer that passes the depth test.
//! So the frame is rasterized here at 480 x 640 with the chip's own
//! depth rule ("greater or equal" on 1/w) and both counted by state class,
//! with each class's texture format, filter and texels a pixel.
//!
//! The words are retropane.h's frame format (the port layer's, checked
//! word for word by the runner before the chip sees them).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

const STATE: u32 = 0x1000_0057;
const STATE2: u32 = 0x1000_005F;
const NO_Z: u32 = 1 << 21;
const FIXED: u32 = 1 << 17;
const W: usize = 480;
const H: usize = 640;

/// A state block's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub tsp: u32,
    pub isp: u32,
    /// Each unit's TEX0, TEX1 (and TEX2 unread).
    pub tex: [[u32; 2]; 2],
    pub units: u8,
}

/// A triangle's corners: x, y, 1/w and each unit's u, v.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub state: usize,
    pub c: [[f32; 7]; 3],
}

/// The frame's state blocks and triangles, or why the words don't parse.
pub fn decode(words: &[u32]) -> Result<(Vec<State>, Vec<Tri>), String> {
    let (mut states, mut tris) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if w == STATE || w == STATE2 {
            let n = if w == STATE2 { 10 } else { 7 };
            let b = words
                .get(i + 1..i + 1 + n)
                .ok_or_else(|| format!("a state block cut short at word {i}"))?;
            let units = if w == STATE2 { 2 } else { 1 };
            let tex = if units == 2 {
                [[b[2], b[3]], [b[5], b[6]]]
            } else {
                [[b[2], b[3]], [0, 0]]
            };
            states.push(State {
                tsp: b[0],
                isp: b[1],
                tex,
                units,
            });
            i += 1 + n;
            continue;
        }
        let kind = w >> 28;
        if kind != 4 && kind != 5 {
            return Err(format!(
                "word {i}: {w:#010x} is neither a state, a strip nor a fan"
            ));
        }
        let st = states
            .len()
            .checked_sub(1)
            .ok_or_else(|| format!("word {i}: a primitive before any state block"))?;
        let n = (w & 0xFF) as usize;
        let units = usize::from(states[st].units);
        let per = if w & NO_Z != 0 { 6 } else { 7 } + 2 * (units - 1);
        let fixed = w & FIXED != 0;
        let body = words
            .get(i + 1..i + 1 + n * per)
            .ok_or_else(|| format!("word {i}: a primitive of {n} corners cut short"))?;
        let val = |x: u32| {
            if fixed {
                x as i32 as f32 / 65_536.0
            } else {
                f32::from_bits(x)
            }
        };
        let corner = |k: usize| {
            let v = &body[k * per..(k + 1) * per];
            let o = usize::from(w & NO_Z == 0); // the z word, skipped
            let mut c = [0.0f32; 7];
            c[0] = val(v[0]);
            c[1] = val(v[1]);
            c[2] = val(v[2 + o]);
            // colour at 3 + o, then u, v (and u1, v1)
            c[3] = val(v[4 + o]);
            c[4] = val(v[5 + o]);
            if units == 2 {
                c[5] = val(v[6 + o]);
                c[6] = val(v[7 + o]);
            }
            c
        };
        for t in 0..n.saturating_sub(2) {
            let ks = if kind == 4 {
                [t, t + 1, t + 2]
            } else {
                [0, t + 1, t + 2]
            };
            tris.push(Tri {
                state: st,
                c: [corner(ks[0]), corner(ks[1]), corner(ks[2])],
            });
        }
        i += 1 + n * per;
    }
    Ok((states, tris))
}

/// What the render does with a state's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Opaque, depth written: the TSP shades only the nearest.
    Opaque,
    /// Alpha-tested: shaded wherever it passes depth (holes need the texel).
    SeeThrough,
    /// Blended: shaded wherever it passes depth, over what's beneath.
    Blended,
}

#[must_use]
pub const fn kind(s: &State) -> Kind {
    let (src, dst) = (s.tsp >> 29 & 7, s.tsp >> 26 & 7);
    if !(src == 1 && dst == 0) {
        Kind::Blended
    } else if s.isp >> 29 != 7 {
        Kind::SeeThrough
    } else {
        Kind::Opaque
    }
}

/// A state's class for the report: its kind, a model's or not, its units,
/// unit 0's format code, side codes, bilinear and mip bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Class {
    pub kind: Kind,
    pub model: bool,
    pub units: u8,
    pub format: u32,
    pub size: (u32, u32),
    pub linear: bool,
    pub mip: bool,
}

#[must_use]
pub const fn class(s: &State) -> Class {
    let t0 = s.tex[0][0];
    let t1 = s.tex[0][1];
    Class {
        kind: kind(s),
        model: s.tsp & 1 << 22 != 0,
        units: s.units,
        format: t0 >> 13 & 7,
        size: (8 << (t0 >> 24 & 15), 8 << (t0 >> 20 & 15)),
        linear: t1 >> 31 != 0,
        mip: t1 >> 29 & 1 != 0,
    }
}

/// One class's work.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    pub tris: u32,
    /// Pixels depth-tested (the ISP's): every covered pixel, hidden or not.
    pub isp: u64,
    /// Pixels shaded (the TSP's): opaque, the nearest; others, passing depth.
    pub tsp: u64,
    /// Unit 0's texels a shaded pixel, at the texture's top level, summed
    /// over the shaded pixels (divide by `tsp` for the mean).
    pub texels: f64,
}

/// The frame's count.
#[derive(Debug, Default)]
pub struct Census {
    pub by: BTreeMap<Class, Work>,
    /// Screen pixels by the layers the ISP tested there (0..=7, 8 = more).
    pub isp_layers: [u32; 9],
    /// Screen pixels by the layers the TSP shaded there.
    pub tsp_layers: [u32; 9],
}

fn edge(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// Each pixel a triangle covers (centres, top-left rule not modelled),
/// with its 1/w by the screen's linear interpolation.
fn raster(t: &Tri, mut f: impl FnMut(usize, f32)) {
    let p = t.c.map(|c| [c[0], c[1]]);
    let area = edge(p[0], p[1], p[2]);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    let lo = |k: usize| p.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min);
    let hi = |k: usize| p.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max);
    let x0 = lo(0).floor().max(0.0) as usize;
    let y0 = lo(1).floor().max(0.0) as usize;
    let x1 = (hi(0).ceil().max(0.0) as usize).min(W);
    let y1 = (hi(1).ceil().max(0.0) as usize).min(H);
    for y in y0..y1 {
        for x in x0..x1 {
            let q = [x as f32 + 0.5, y as f32 + 0.5];
            let (a, b, c) = (
                edge(p[1], p[2], q),
                edge(p[2], p[0], q),
                edge(p[0], p[1], q),
            );
            let inside = if area > 0.0 {
                a >= 0.0 && b >= 0.0 && c >= 0.0
            } else {
                a <= 0.0 && b <= 0.0 && c <= 0.0
            };
            if inside {
                let z = (a * t.c[0][2] + b * t.c[1][2] + c * t.c[2][2]) / area;
                f(y * W + x, z);
            }
        }
    }
}

/// Unit 0's texels a pixel over the triangle (texture-space area over
/// screen area, at the top level; the corners' u, v as an affine map).
fn texels_per_pixel(t: &Tri, cl: &Class) -> f64 {
    let s = |k: usize, i: usize| f64::from(t.c[k][i]);
    let screen = ((s(1, 0) - s(0, 0)) * (s(2, 1) - s(0, 1))
        - (s(2, 0) - s(0, 0)) * (s(1, 1) - s(0, 1)))
    .abs();
    let tex = ((s(1, 3) - s(0, 3)) * (s(2, 4) - s(0, 4))
        - (s(2, 3) - s(0, 3)) * (s(1, 4) - s(0, 4)))
    .abs()
        * f64::from(cl.size.0)
        * f64::from(cl.size.1);
    if screen > 0.0 { tex / screen } else { 0.0 }
}

/// The frame counted.
#[must_use]
pub fn census(states: &[State], tris: &[Tri]) -> Census {
    let mut c = Census::default();
    let classes: Vec<Class> = states.iter().map(class).collect();
    // the nearest opaque layer a pixel (its depth and triangle)
    let mut depth = vec![f32::NEG_INFINITY; W * H];
    let mut owner = vec![u32::MAX; W * H];
    let mut isp = vec![0u8; W * H];
    let mut tsp = vec![0u8; W * H];
    for (k, t) in tris.iter().enumerate() {
        let cl = classes[t.state];
        let w = c.by.entry(cl).or_default();
        w.tris += 1;
        raster(t, |i, z| {
            w.isp += 1;
            isp[i] = isp[i].saturating_add(1);
            if cl.kind == Kind::Opaque && z >= depth[i] {
                depth[i] = z;
                owner[i] = k as u32;
            }
        });
    }
    let ratio: Vec<f64> = tris
        .iter()
        .map(|t| texels_per_pixel(t, &classes[t.state]))
        .collect();
    for &o in &owner {
        if o != u32::MAX {
            let cl = classes[tris[o as usize].state];
            let w = c.by.entry(cl).or_default();
            w.tsp += 1;
            w.texels += ratio[o as usize];
        }
    }
    for (i, &o) in owner.iter().enumerate() {
        tsp[i] = u8::from(o != u32::MAX);
    }
    for (k, t) in tris.iter().enumerate() {
        let cl = classes[t.state];
        if cl.kind == Kind::Opaque {
            continue;
        }
        let w = c.by.entry(cl).or_default();
        raster(t, |i, z| {
            if z >= depth[i] {
                w.tsp += 1;
                w.texels += ratio[k];
                tsp[i] = tsp[i].saturating_add(1);
            }
        });
    }
    for i in 0..W * H {
        c.isp_layers[usize::from(isp[i]).min(8)] += 1;
        c.tsp_layers[usize::from(tsp[i]).min(8)] += 1;
    }
    c
}

/// The dump's words, its parts joined (`RPTA0001`, the parts, each a count
/// and its words).
pub fn parse(b: &[u8]) -> Result<Vec<u32>, String> {
    let rest = b
        .strip_prefix(b"RPTA0001")
        .ok_or("not a frame dump (no RPTA0001)")?;
    let word = |at: usize| -> Result<u32, String> {
        rest.get(at..at + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
            .ok_or_else(|| "the dump is cut short".to_string())
    };
    let parts = word(0)?;
    let (mut at, mut out) = (4, Vec::new());
    for _ in 0..parts {
        let n = word(at)? as usize;
        at += 4;
        for k in 0..n {
            out.push(word(at + 4 * k)?);
        }
        at += 4 * n;
    }
    Ok(out)
}

const fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Opaque => "opaque",
        Kind::SeeThrough => "see-through",
        Kind::Blended => "blended",
    }
}

const fn format_name(f: u32) -> &'static str {
    match f {
        0 => "ARGB1555",
        1 => "ARGB4444",
        2 => "RGB565",
        _ => "format ?",
    }
}

/// The report's lines.
#[must_use]
pub fn report(words: usize, states: &[State], tris: &[Tri], c: &Census) -> String {
    let mut s = String::new();
    let px = (W * H) as f64;
    let (isp, tsp): (u64, u64) =
        c.by.values()
            .fold((0, 0), |(a, b), w| (a + w.isp, b + w.tsp));
    let _ = writeln!(
        s,
        "{words} words, {} state blocks, {} triangles; the ISP tested {isp} pixels ({:.2} a screen pixel), the TSP shaded {tsp} ({:.2})",
        states.len(),
        tris.len(),
        isp as f64 / px,
        tsp as f64 / px
    );
    let _ = writeln!(
        s,
        "by class (kind, model, units, unit 0's texture, filter): triangles, ISP pixels, TSP pixels, unit 0's texels a shaded pixel"
    );
    let mut rows: Vec<_> = c.by.iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1.tsp));
    for (cl, w) in rows {
        let _ = writeln!(
            s,
            "  {:11} {:5} {} unit{} {} {}x{} {}{}: {} tris, ISP {} ({:.1}%), TSP {} ({:.1}%), {:.2} texels a pixel",
            kind_name(cl.kind),
            if cl.model { "model" } else { "world" },
            cl.units,
            if cl.units == 1 { " " } else { "s" },
            format_name(cl.format),
            cl.size.0,
            cl.size.1,
            if cl.linear { "bilinear" } else { "point" },
            if cl.mip { "+mip" } else { "" },
            w.tris,
            w.isp,
            100.0 * w.isp as f64 / isp.max(1) as f64,
            w.tsp,
            100.0 * w.tsp as f64 / tsp.max(1) as f64,
            if w.tsp > 0 {
                w.texels / w.tsp as f64
            } else {
                0.0
            }
        );
    }
    let hist = |h: &[u32; 9]| {
        h.iter()
            .enumerate()
            .map(|(k, n)| {
                format!(
                    "{}{}: {:.1}%",
                    k,
                    if k == 8 { "+" } else { "" },
                    100.0 * f64::from(*n) / px
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(
        s,
        "screen pixels by layers the ISP tested: {}",
        hist(&c.isp_layers)
    );
    let _ = writeln!(
        s,
        "screen pixels by layers the TSP shaded: {}",
        hist(&c.tsp_layers)
    );
    s
}

/// `cargo xtask taframe <shot-N.ta>...`: each dump's census.
pub fn run(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("usage: cargo xtask taframe <shot-N.ta>...".into());
    }
    for p in paths {
        let b = std::fs::read(Path::new(p)).map_err(|e| format!("{p}: {e}"))?;
        let words = parse(&b).map_err(|e| format!("{p}: {e}"))?;
        let (states, tris) = decode(&words).map_err(|e| format!("{p}: {e}"))?;
        let c = census(&states, &tris);
        println!("{p}:");
        print!("{}", report(words.len(), &states, &tris, &c));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPAQUE_TSP: u32 = 0x2222_0C00;
    const BLEND_TSP: u32 = (0x2222_0C00 & 0x03FF_FFFF) | 4 << 29 | 5 << 26;
    const ALWAYS: u32 = 0xE000_0000;
    const TEX0_512: u32 = 0xA000_0000 | 6 << 24 | 6 << 20 | 2 << 13;

    fn state(tsp: u32) -> [u32; 8] {
        [STATE, tsp, ALWAYS, TEX0_512, 0x8E00_0000, 0, 0, 0]
    }

    /// A quad as a strip of 4 (no z words): corners x, y, 1/w, colour, u, v.
    fn quad(x0: f32, y0: f32, x1: f32, y1: f32, rhw: f32, uv: f32) -> Vec<u32> {
        let mut v = vec![0x4000_0004 | NO_Z];
        for (x, y, u, w) in [
            (x0, y0, 0.0, 0.0),
            (x1, y0, uv, 0.0),
            (x0, y1, 0.0, uv),
            (x1, y1, uv, uv),
        ] {
            v.extend([
                x.to_bits(),
                y.to_bits(),
                rhw.to_bits(),
                0xFFFF_FFFF,
                u.to_bits(),
                w.to_bits(),
            ]);
        }
        v
    }

    #[test]
    fn a_blended_half_over_an_opaque_screen_is_shaded_twice_there() {
        let mut w: Vec<u32> = state(OPAQUE_TSP).to_vec();
        w.extend(quad(0.0, 0.0, 480.0, 640.0, 1.0, 1.0));
        // behind the screen: tested, never shaded
        w.extend(quad(0.0, 0.0, 480.0, 640.0, 0.5, 1.0));
        w.extend(state(BLEND_TSP));
        // in front over the top half: shaded
        w.extend(quad(0.0, 0.0, 480.0, 320.0, 2.0, 1.0));
        // behind the opaque over the bottom half: tested, not shaded
        w.extend(quad(0.0, 320.0, 480.0, 640.0, 0.25, 1.0));
        let (states, tris) = decode(&w).unwrap();
        assert_eq!((states.len(), tris.len()), (2, 8));
        let c = census(&states, &tris);
        let op = c.by[&class(&states[0])];
        let bl = c.by[&class(&states[1])];
        assert_eq!((op.isp, op.tsp), (2 * 307_200, 307_200));
        assert_eq!((bl.isp, bl.tsp), (307_200, 153_600));
        assert_eq!(c.tsp_layers[2], 153_600);
        assert_eq!(c.tsp_layers[1], 153_600);
        assert_eq!(c.isp_layers[3], 307_200);
        // a 512-texel page over 480 x 640: 512^2 / 307,200 texels a pixel
        assert!((op.texels / op.tsp as f64 - 262_144.0 / 307_200.0).abs() < 1e-3);
        assert_eq!(kind(&states[1]), Kind::Blended);
        assert!(class(&states[0]).linear && !class(&states[0]).mip);
        assert_eq!(class(&states[0]).size, (512, 512));
    }

    #[test]
    fn a_two_unit_fan_with_fixed_corners_decodes() {
        let mut w = vec![
            STATE2,
            OPAQUE_TSP | 1 << 16 | 2 << 17,
            ALWAYS,
            TEX0_512,
            0xAE00_0000,
            0,
            TEX0_512,
            0x8E00_0000,
            0,
            0,
            0x8000_0010,
        ];
        w.push(0x5000_0003 | FIXED);
        for (x, y) in [(0, 0), (100, 0), (0, 100)] {
            // x, y, z, 1/w, colour, u, v, u1, v1 as 16.16
            w.extend([x << 16, y << 16, 1 << 16, 1 << 16, 0, 0, 0, 0, 0]);
        }
        let (states, tris) = decode(&w).unwrap();
        assert_eq!(states[0].units, 2);
        assert_eq!(tris.len(), 1);
        assert_eq!(tris[0].c[1][0], 100.0);
        assert!(class(&states[0]).mip);
        let c = census(&states, &tris);
        // half of a 100 x 100 square
        let n = c.by[&class(&states[0])].isp;
        assert!((4_900..=5_100).contains(&n), "{n}");
    }

    #[test]
    fn a_dump_s_parts_join_and_bad_words_are_refused() {
        let mut b = b"RPTA0001".to_vec();
        b.extend(2u32.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(7u32.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(9u32.to_le_bytes());
        assert_eq!(parse(&b).unwrap(), vec![7, 9]);
        assert!(parse(b"nope").is_err());
        assert!(decode(&[0x1234_5678]).is_err());
        assert!(decode(&[0x4000_0003]).is_err());
    }
}
