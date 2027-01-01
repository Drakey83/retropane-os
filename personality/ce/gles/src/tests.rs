extern crate std;

use super::*;
use rp_drv_mbx3d::factor;
use std::vec;
use std::vec::Vec;

/// The program's memory, from address 0x1000.
struct Block(Vec<u8>);

impl Memory for Block {
    fn read(&self, at: u32, to: &mut [u8]) {
        let at = at as usize - 0x1000;
        to.copy_from_slice(&self.0[at..at + to.len()]);
    }
}

#[derive(Default)]
struct Pretend {
    texels: Vec<(u32, Vec<u16>)>,
    frames: Vec<Vec<u32>>,
    waits: usize,
}

impl Chip for Pretend {
    fn store(&mut self, at: u32, texels: &[u16]) {
        self.texels.push((at, texels.to_vec()));
    }
    fn load(&mut self, at: u32, to: &mut [u16]) {
        for (from, t) in &self.texels {
            for (k, v) in t.iter().enumerate() {
                let place = (from + 2 * k as u32)
                    .checked_sub(at)
                    .map(|b| b as usize / 2);
                if let Some(to) = place.and_then(|p| to.get_mut(p)) {
                    *to = *v;
                }
            }
        }
    }
    fn frame(&mut self, words: &[u32]) {
        // (the port layer's own check, as on the X51v)
        let g = rp_hal_cabi::Gfx {
            width: 480,
            height: 640,
            tex_at: BASE,
            tex_bytes: ROOM,
            tex: core::ptr::null_mut(),
            screen: core::ptr::null(),
            flags: 0,
        };
        if let Err(e) = rp_hal_cabi::gfx::check(words, &g) {
            panic!("refused: {e:?}");
        }
        self.frames.push(words.to_vec());
    }
    fn wait(&mut self) {
        self.waits += 1;
    }
}

const BASE: u32 = 0x40_0000;
const ROOM: u32 = 0x10_0000;
const ONE: i32 = 1 << 16;

fn gl(size: (u32, u32)) -> (Gl, Pretend) {
    let mut chip = Pretend::default();
    let picture = Picture {
        size,
        turned: false,
    };
    (Gl::new(picture, BASE, ROOM, &mut chip), chip)
}

fn fx(v: f64) -> i32 {
    (v * 65536.0).round() as i32
}

fn bytes(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A shape's corners as they reach the chip.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Out {
    x: f64,
    y: f64,
    z: f64,
    rhw: f64,
    colour: u32,
    u: f64,
    v: f64,
    /// Its place in the second texture, where there is one.
    second: Option<(f64, f64)>,
}

/// A frame's shapes: its state block, then the corners of each.
fn shapes(words: &[u32]) -> Vec<([u32; 6], Vec<Out>)> {
    let (mut at, mut state, mut all) = (0, [0; 6], vec![]);
    let mut corner = CORNER;
    while at < words.len() {
        if words[at] == STATE {
            state.copy_from_slice(&words[at + 1..at + 7]);
            assert_eq!(words[at + 7], FIXED_STATE);
            at += 8;
            corner = CORNER;
            continue;
        }
        if words[at] == STATE2 {
            // (the second's three words are left to who asks for them)
            state[..5].copy_from_slice(&words[at + 1..at + 6]);
            state[5] = words[at + 9];
            assert_eq!(words[at + 10], FIXED_STATE);
            at += 11;
            corner = CORNER + 2;
            continue;
        }
        let n = (words[at] & 255) as usize;
        let f = |w: u32, bits: i32| f64::from(w as i32) / 2f64.powi(bits);
        let c = words[at + 1..at + 1 + n * corner].chunks_exact(corner);
        let c = c.map(|w| Out {
            x: f(w[0], 16),
            y: f(w[1], 16),
            z: f(w[2], 20),
            rhw: f(w[3], 16),
            colour: w[4],
            u: f(w[5], 16),
            v: f(w[6], 16),
            second: (corner > CORNER).then(|| (f(w[7], 16), f(w[8], 16))),
        });
        all.push((state, c.collect()));
        at += 1 + n * corner;
    }
    all
}

/// Numbers with no pattern, the same each run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, low: f64, high: f64) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        low + (self.0 >> 11) as f64 / (1u64 << 53) as f64 * (high - low)
    }
}

type M = [f64; 16];

fn times(a: &M, b: &M) -> M {
    core::array::from_fn(|i| (0..4).map(|k| a[k * 4 + i % 4] * b[i / 4 * 4 + k]).sum())
}

fn frustum(b: [f64; 6]) -> M {
    let [l, r, d, u, n, f] = b;
    let mut m = [0.0; 16];
    m[0] = 2.0 * n / (r - l);
    m[5] = 2.0 * n / (u - d);
    m[8] = (r + l) / (r - l);
    m[9] = (u + d) / (u - d);
    m[10] = -(f + n) / (f - n);
    m[11] = -1.0;
    m[14] = -2.0 * f * n / (f - n);
    m
}

fn rotation(deg: f64, x: f64, y: f64, z: f64) -> M {
    let l = (x * x + y * y + z * z).sqrt();
    let (x, y, z) = (x / l, y / l, z / l);
    let (s, c) = deg.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        x * x * t + c,
        x * y * t + z * s,
        x * z * t - y * s,
        0.0,
        x * y * t - z * s,
        y * y * t + c,
        y * z * t + x * s,
        0.0,
        x * z * t + y * s,
        y * z * t - x * s,
        z * z * t + c,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

fn moved(x: f64, y: f64, z: f64) -> M {
    let mut m = rotation(0.0, 1.0, 0.0, 0.0);
    (m[12], m[13], m[14]) = (x, y, z);
    m
}

#[test]
fn the_division_and_the_sine_are_right_to_the_last_bits() {
    let mut d = Dice(7);
    for k in 0..100_000 {
        let v = match k {
            0 => 1 << 31,
            1 => u32::MAX,
            _ => d.next(2_147_483_648.0, 4_294_967_295.0) as u32,
        };
        let want = 2f64.powi(62) / f64::from(v);
        assert!((f64::from(recip(v)) - want).abs() < 2.5, "{v}");
    }
    for (n, of) in [(0, 5), (5, 5), (1, 3), (1 << 60, 1 << 61), (3, 1 << 61)] {
        let want = n as f64 / of as f64 * 2f64.powi(30);
        assert!((part(n, of) as f64 - want).abs() < 2.0, "{n} / {of}");
    }
    for k in -4000..4000 {
        let a = k * 9_001;
        let (s, c) = sin_cos(a);
        let (ws, wc) = (f64::from(a) / 65536.0).to_radians().sin_cos();
        let one = 2f64.powi(28);
        assert!(
            (s as f64 / one - ws).abs() < 3e-8,
            "sin {a}: {}",
            s as f64 / one - ws
        );
        assert!((c as f64 / one - wc).abs() < 3e-8, "cos {a}");
    }
}

/// Every corner is where exact arithmetic puts it: the screen's to a 64th
/// of a pixel, however the game has its matrices and units.
#[test]
fn corners_land_where_exact_arithmetic_puts_them() {
    let mut d = Dice(99);
    let (mut most, mut depth, mut persp) = (0f64, 0f64, 0f64);
    let mut seen = 0;
    for _ in 0..400 {
        let (mut g, mut chip) = gl((240, 320));
        let (near, far) = (d.next(0.1, 4.0), d.next(50.0, 2000.0));
        let b = [-0.4 * near, 0.5 * near, -0.6 * near, 0.55 * near, near, far];
        g.matrix_mode(PROJECTION);
        g.view(b.map(fx), true);
        let exact = |v: f64| f64::from(fx(v)) / 65536.0;
        let mut m = frustum(b.map(exact));
        g.matrix_mode(MODELVIEW);
        let depth_at = d.next(near * 1.5, far * 0.7);
        let steps = [
            (0.0, [0.0, 0.0, -depth_at]),
            (d.next(-720.0, 720.0), [0.3, d.next(-1.0, 1.0), 0.7]),
        ];
        for (angle, v) in steps {
            let v = v.map(exact);
            let f = v.map(fx);
            if angle == 0.0 {
                g.translate(f[0], f[1], f[2]);
                m = times(&m, &moved(v[0], v[1], v[2]));
            } else {
                g.rotate(fx(angle), f[0], f[1], f[2]);
                m = times(&m, &rotation(exact(angle), v[0], v[1], v[2]));
            }
        }
        let size = depth_at * 0.2;
        let p: Vec<[f64; 3]> = (0..3)
            .map(|_| core::array::from_fn(|_| exact(d.next(-size, size))))
            .collect();
        let mem = Block(bytes(
            &p.iter().flatten().map(|&v| fx(v)).collect::<Vec<_>>(),
        ));
        g.enable_array(VERTEX_ARRAY, true);
        g.pointer(VERTEX_ARRAY, 3, FIXED, 0, 0x1000);
        g.draw_arrays(TRIANGLES, 0, 3, &mem);
        g.swap(&mut chip);
        let want: Vec<[f64; 4]> = p
            .iter()
            .map(|p| {
                let c: [f64; 4] = core::array::from_fn(|r| {
                    m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]
                });
                [
                    (c[0] / c[3] + 1.0) * 240.0,
                    (1.0 - c[1] / c[3]) * 320.0,
                    (c[2] / c[3] + 1.0) / 2.0,
                    c[3],
                ]
            })
            .collect();
        let inside = |w: &[f64; 4]| {
            (1.0..479.0).contains(&w[0])
                && (1.0..639.0).contains(&w[1])
                && (0.0..1.0).contains(&w[2])
        };
        if !want.iter().all(inside) {
            continue;
        }
        seen += 1;
        let got = &shapes(chip.frames.last().unwrap())[0].1;
        for (g, w) in got.iter().zip(&want) {
            most = most.max((g.x - w[0]).abs()).max((g.y - w[1]).abs());
            depth = depth.max((g.z - w[2]).abs());
            let ratio = g.rhw * w[3] / (got[0].rhw * want[0][3]);
            persp = persp.max((ratio - 1.0).abs());
        }
        assert!(got.iter().all(|g| g.rhw <= 16.0), "{got:?}");
    }
    std::println!("{seen} seen: {most} px, depth {depth}, 1/w {persp}");
    assert!(seen > 200, "{seen}");
    assert!(most < 1.0 / 64.0, "{most} pixels");
    // (a 16-bit depth buffer's step is 0.000015)
    assert!(depth < 8e-6, "{depth}");
    assert!(persp < 1e-4, "{persp}");
}

/// Set up to draw in pixels of 240 x 320, y up.
fn flat(g: &mut Gl) {
    g.matrix_mode(PROJECTION);
    g.view([0, 240 * ONE, 0, 320 * ONE, -ONE, ONE], false);
    g.enable_array(VERTEX_ARRAY, true);
}

/// A grid drawn as a list is sent as strips: near a corner a triangle.
#[test]
fn a_list_leaves_as_strips() {
    let (mut g, mut chip) = gl((240, 320));
    flat(&mut g);
    let n = 11;
    let mut v = vec![];
    for k in 0..n * n {
        v.extend([k % n * 20 * ONE, k / n * 20 * ONE, 0]);
    }
    let mut mem = bytes(&v);
    let at = 0x1000 + mem.len() as u32;
    let mut names = 0;
    for k in 0..(n - 1) * (n - 1) {
        let a = k / (n - 1) * n + k % (n - 1);
        for i in [a, a + 1, a + n, a + n, a + 1, a + n + 1] {
            mem.extend((i as u16).to_le_bytes());
            names += 1;
        }
    }
    g.pointer(VERTEX_ARRAY, 3, FIXED, 0, 0x1000);
    g.draw_elements(TRIANGLES, names, UNSIGNED_SHORT, at, &Block(mem));
    g.swap(&mut chip);
    let s = shapes(&chip.frames[0]);
    let corners: usize = s.iter().map(|s| s.1.len()).sum();
    assert_eq!(s.len(), 10, "a strip a row");
    assert_eq!(corners, 220, "of a list's {names}");
    // the same squares as a fan each: a strip of four
    let (mut g, mut chip) = gl((240, 320));
    flat(&mut g);
    let fan = [0, 0, 50, 0, 50, 50, 0, 50].map(|v: i32| v * ONE);
    g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
    g.draw_arrays(TRIANGLE_FAN, 0, 4, &Block(bytes(&fan)));
    g.swap(&mut chip);
    let s = shapes(&chip.frames[0]);
    assert_eq!((s.len(), s[0].1.len()), (1, 4));
}

fn covers(t: &[Out], x: f64, y: f64) -> bool {
    let side = |a: &Out, b: &Out| (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
    let s = [side(&t[0], &t[1]), side(&t[1], &t[2]), side(&t[2], &t[0])];
    s.iter().all(|&v| v > 0.0) || s.iter().all(|&v| v < 0.0)
}

/// A triangle through the eye's own plane, and past every side, covers the
/// pixels it should and no others, with the colour and the place in its
/// texture right at each.
#[test]
fn a_cut_triangle_covers_what_it_should() {
    let mut d = Dice(5);
    let (mut inside, mut colour_off, mut uv_off) = (0, 0f64, 0f64);
    for round in 0..300 {
        let (mut g, mut chip) = gl((240, 320));
        let b = [-1.0, 1.0, -1.3, 1.3, 1.0, 100.0];
        g.matrix_mode(PROJECTION);
        g.view(b.map(fx), true);
        let scissor = round % 3 == 0;
        if scissor {
            g.scissor([30, 40, 100, 200]);
            g.enable(SCISSOR_TEST, true);
        }
        let m = frustum(b.map(|v| f64::from(fx(v)) / 65536.0));
        let p: Vec<[f64; 3]> = (0..3)
            .map(|_| [d.next(-30.0, 30.0), d.next(-30.0, 30.0), d.next(-40.0, 8.0)])
            .collect();
        let uv = [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]];
        let mut v = vec![];
        for (p, uv) in p.iter().zip(uv) {
            v.extend(p.map(fx));
            v.extend(uv.map(fx));
        }
        g.enable_array(VERTEX_ARRAY, true);
        g.enable_array(TEXTURE_COORD_ARRAY, true);
        g.enable(TEXTURE_2D, true);
        g.pointer(VERTEX_ARRAY, 3, FIXED, 20, 0x1000);
        g.pointer(TEXTURE_COORD_ARRAY, 2, FIXED, 20, 0x100C);
        g.draw_arrays(TRIANGLES, 0, 3, &Block(bytes(&v)));
        g.swap(&mut chip);
        let s = chip.frames.last().map(|f| shapes(f)).unwrap_or_default();
        for _ in 0..200 {
            let (x, y) = (d.next(0.0, 480.0), d.next(0.0, 640.0));
            // the way through that pixel, met with the triangle's plane
            let way = [(x / 240.0 - 1.0) / m[0], (1.0 - y / 320.0) / m[5], -1.0];
            let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
            let cross = |a: [f64; 3], b: [f64; 3]| {
                [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ]
            };
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let (e1, e2) = (sub(p[1], p[0]), sub(p[2], p[0]));
            let n = cross(e1, e2);
            let t = dot(p[0], n) / dot(way, n);
            let hit = way.map(|w| w * t);
            let h = sub(hit, p[0]);
            let nn = dot(n, n);
            let (bu, bv) = (dot(cross(h, e2), n) / nn, dot(cross(e1, h), n) / nn);
            let margin = bu.min(bv).min(1.0 - bu - bv);
            let edge = margin.abs() < 0.004 || (t - 1.0).abs() < 0.02;
            let boxed = !scissor
                || (60.0..260.0).contains(&x) && (640.0 - 480.0..640.0 - 80.0).contains(&y);
            if edge
                || scissor
                    && [x - 60.0, x - 260.0, y - 160.0, y - 560.0]
                        .iter()
                        .any(|v| v.abs() < 0.1)
            {
                continue;
            }
            let want = margin > 0.0 && t > 1.0 && t < 100.0 && boxed;
            let mut got = 0;
            for (_, c) in &s {
                for k in 1..c.len() - 1 {
                    let t = [c[0], c[k], c[k + 1]];
                    if !covers(&t, x, y) {
                        continue;
                    }
                    got += 1;
                    // u and v as the chip finds them: over w, by 1/w
                    let area =
                        |a: &Out, b: &Out| ((a.x - x) * (b.y - y) - (a.y - y) * (b.x - x)).abs();
                    let f = [area(&t[1], &t[2]), area(&t[2], &t[0]), area(&t[0], &t[1])];
                    let sum =
                        |of: &dyn Fn(&Out) -> f64| (0..3).map(|k| f[k] * of(&t[k])).sum::<f64>();
                    let w = sum(&|c| c.rhw);
                    if want {
                        uv_off = uv_off
                            .max((sum(&|c| c.u * c.rhw) / w - bu * 8.0).abs())
                            .max((sum(&|c| c.v * c.rhw) / w - bv * 8.0).abs());
                        colour_off = colour_off.max(f64::from(t[0].colour ^ 0xFFFF_FFFF));
                    }
                }
            }
            assert_eq!(
                got,
                usize::from(want),
                "round {round} at {x}, {y}: {margin} {t}"
            );
            inside += usize::from(want);
        }
    }
    std::println!("{inside} inside; uv off {uv_off}");
    assert!(inside > 2_000, "{inside}");
    assert!(uv_off < 0.02, "{uv_off}");
    assert!(colour_off == 0.0);
}

#[test]
fn the_side_that_is_culled_and_the_flat_colour_are_gls() {
    let tri = [10, 10, 100, 10, 10, 100].map(|v: i32| v * ONE);
    // (counted as GL does, y up, it turns to the left)
    for (front, side, shown) in [
        (CCW, BACK, true),
        (CCW, FRONT, false),
        (CW, BACK, false),
        (CW, FRONT, true),
        (CCW, FRONT_AND_BACK, false),
    ] {
        for turned in [false, true] {
            let mut chip = Pretend::default();
            let size = if turned { (320, 240) } else { (240, 320) };
            let mut g = Gl::new(Picture { size, turned }, BASE, ROOM, &mut chip);
            flat(&mut g);
            g.enable(CULL_FACE, true);
            g.front_face(front);
            g.cull_face(side);
            g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
            g.draw_arrays(TRIANGLES, 0, 3, &Block(bytes(&tri)));
            g.swap(&mut chip);
            let n = chip.frames.iter().map(|f| shapes(f).len()).sum::<usize>();
            assert_eq!(n, usize::from(shown), "{front:x} {side:x} {turned}");
        }
    }
    let (mut g, mut chip) = gl((240, 320));
    flat(&mut g);
    let mut mem = bytes(&tri);
    mem.extend([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 128]);
    g.enable_array(COLOR_ARRAY, true);
    g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
    g.pointer(COLOR_ARRAY, 4, UNSIGNED_BYTE, 0, 0x1000 + 24);
    let mem = Block(mem);
    g.draw_arrays(TRIANGLES, 0, 3, &mem);
    g.shade_model(FLAT);
    g.draw_arrays(TRIANGLES, 0, 3, &mem);
    g.swap(&mut chip);
    let s = shapes(&chip.frames[0]);
    let colours = |k: usize| s[k].1.iter().map(|c| c.colour).collect::<Vec<_>>();
    assert_eq!(colours(0), [0xFFFF_0000, 0xFF00_FF00, 0x8000_00FF]);
    assert_eq!(colours(1), [0x8000_00FF; 3]);
    // 240 x 320 on the whole screen, y from the top
    let at = s[0].1.iter().map(|c| (c.x, c.y)).collect::<Vec<_>>();
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.001;
    for (a, b) in at
        .into_iter()
        .zip([(20.0, 620.0), (200.0, 620.0), (20.0, 440.0)])
    {
        assert!(near(a, b), "{a:?} {b:?}");
    }
}

#[test]
fn texels_are_kept_in_the_fewest_bits_that_hold_them() {
    let (mut g, mut chip) = gl((240, 320));
    let soft = |a: [u8; 2]| {
        let mut b = vec![];
        for k in 0..64u8 {
            b.extend([255, k * 4, 0, a[usize::from(k & 1)]]);
        }
        Block(b)
    };
    let mut made = vec![];
    for (name, a) in [(5, [255, 255]), (3, [0, 255]), (9, [128, 255])] {
        g.bind_texture(name);
        g.tex_image(
            0,
            (8, 8),
            (RGBA, UNSIGNED_BYTE),
            0x1000,
            4,
            (&soft(a), &mut chip),
        );
        let t = g.textures.drawn(Some(name));
        made.push((t.tex0 >> 13 & 31, t.alpha, t.at));
    }
    assert_eq!(made, [(2, false, 128), (0, true, 256), (4, true, 384)]);
    // (twiddled: the second texel along is the third... as the chip reads)
    let first = &chip.texels[1].1;
    assert_eq!(first[tex_at(1, 0)], 0xF800 | ((4 * 63 + 127) / 255) << 5);
    assert_eq!(first[tex_at(0, 1)], 0xF800 | ((32 * 63 + 127) / 255) << 5);
    // made again while the frame may read it: another place, and the first
    // one's room only two frames on
    g.bind_texture(5);
    let again = |g: &mut Gl, chip: &mut Pretend| {
        g.tex_image(
            0,
            (8, 8),
            (RGBA, UNSIGNED_BYTE),
            0x1000,
            4,
            (&soft([255; 2]), chip),
        );
        g.textures.drawn(Some(5)).at
    };
    assert_eq!(again(&mut g, &mut chip), 512);
    for want in [640, 128] {
        g.clear(COLOR_BUFFER_BIT);
        g.swap(&mut chip);
        assert_eq!(again(&mut g, &mut chip), want);
    }
    assert_eq!((g.error(), chip.waits), (0, 0));
    // no room: said as GL says it, once what was given up is waited for
    let big = Block(vec![0; 1024 * 1024 * 2]);
    g.tex_image(0, (1024, 1024), (RGB, US_565), 0x1000, 4, (&big, &mut chip));
    assert_eq!((g.error(), g.error(), chip.waits), (OUT_OF_MEMORY, 0, 1));
    assert_ne!(g.missed & miss::ROOM, 0, "and in the run's log");
}

/// Heretic loads its round light, then asks for a picture of that size with
/// nothing in it: the light stays. One of another size is made, and so is
/// one where there was none.
#[test]
fn a_picture_given_without_texels_leaves_the_one_there() {
    let (mut g, mut chip) = gl((240, 320));
    let texels = Block(vec![0xA5; 1024]);
    let kind = (RGBA, UNSIGNED_BYTE);
    let mut ask = |name: u32, side: u32, at: u32| {
        g.bind_texture(name);
        g.tex_image(0, (side, side), kind, at, 4, (&texels, &mut chip));
        let t = g.textures.drawn(Some(name));
        assert_eq!((g.error(), t.name), (0, name));
        let last = chip.texels.last().unwrap();
        (t.at, chip.texels.len(), last.1[0])
    };
    let was = ask(4, 16, 0x1000);
    assert_ne!(was.2, 0);
    assert_eq!(ask(4, 16, 0), was);
    assert_eq!(ask(4, 8, 0).2, 0, "another size");
    assert_eq!(ask(6, 8, 0).2, 0, "none there");
}

fn tex_at(x: u32, y: u32) -> usize {
    rp_drv_mbx3d::tex::twiddle_rect(x, y, 3, 3) as usize
}

#[test]
fn a_clear_takes_the_place_of_what_it_covers_and_states_are_said_once() {
    let (mut g, mut chip) = gl((240, 320));
    flat(&mut g);
    let tri = Block(bytes(&[10, 10, 100, 10, 10, 100].map(|v: i32| v * ONE)));
    g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
    g.draw_arrays(TRIANGLES, 0, 3, &tri);
    g.clear_color([ONE, 0, 0, ONE]);
    g.clear(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT);
    g.enable(DEPTH_TEST, true);
    g.depth_func(0x203);
    for _ in 0..3 {
        g.draw_arrays(TRIANGLES, 0, 3, &tri);
    }
    g.enable(BLEND, true);
    g.blend_func(0x302, 0x303);
    g.enable(ALPHA_TEST, true);
    g.alpha_func(0x204, ONE / 2);
    g.draw_arrays(TRIANGLES, 0, 3, &tri);
    g.swap(&mut chip);
    let f = &chip.frames[0];
    let s = shapes(f);
    assert_eq!(s.len(), 5, "what was under the clear is gone");
    let c = &s[0].1;
    assert_eq!((c[0].x, c[0].y, c[3].x, c[3].y), (0.0, 0.0, 480.0, 640.0));
    // (a hair past the farthest a shape can lie)
    assert!(c[0].z > 1.0 && c[0].z < 1.0 + 1.0 / 65_536.0, "{}", c[0].z);
    assert_eq!(c[0].colour, 0xFFFF_0000);
    assert_eq!(f.iter().filter(|&&w| w == STATE).count(), 3);
    let (tsp, isp) = (s[4].0[0], s[4].0[1]);
    assert_eq!(tsp >> 26, 4 << 3 | 5);
    // (all of it passes the test: mixed, and not asked again)
    assert_eq!((tsp >> 9 & 7, tsp >> 7 & 1, tsp >> 13 & 3), (3, 0, 1));
    assert_eq!(isp, 7 << 29);
    assert_eq!(s[1].0[0] >> 26, 1 << 3, "nothing mixed");
}

/// A sky drawn at the very back (`glDepthRange(1, 1)`, Quake 3's) lies in
/// front of what was cleared, by more than the chip's own rounding.
#[test]
fn a_sky_at_the_very_back_is_in_front_of_the_clear() {
    let (mut g, mut chip) = gl((240, 320));
    flat(&mut g);
    let tri = Block(bytes(&[10, 10, 100, 10, 10, 100].map(|v: i32| v * ONE)));
    g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
    g.clear(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT);
    g.enable(DEPTH_TEST, true);
    g.depth_func(0x203);
    g.depth_range(ONE, ONE);
    g.draw_arrays(TRIANGLES, 0, 3, &tri);
    g.swap(&mut chip);
    let s = shapes(&chip.frames[0]);
    assert_eq!(s.len(), 2);
    for c in &s[1].1 {
        assert!(
            s[0].1[0].z - c.z > 1.0 / 262_144.0,
            "{} {}",
            s[0].1[0].z,
            c.z
        );
    }
}

/// A wall's light times its picture in one pass, as Heretic asks for its
/// lamps' glow: each corner's two places, whole and cut, each unit's matrix
/// its own, and one texture alone again after it.
#[test]
fn two_textures_are_drawn_in_one_pass() {
    const UNIT: [u32; 2] = [0x84C0, 0x84C1];
    let (mut g, mut chip) = gl((240, 320));
    flat(&mut g);
    let texels = Block(vec![255; 256]);
    for (unit, name) in UNIT.into_iter().zip([7, 8]) {
        g.active_texture(unit, false);
        g.enable(TEXTURE_2D, true);
        g.bind_texture(name);
        let kind = (RGB, UNSIGNED_BYTE);
        g.tex_image(0, (8, 8), kind, 0x1000, 4, (&texels, &mut chip));
    }
    // (a grid, so that strips are joined and turned round, some of it past
    // the picture's side; the second texture's place is twice as far, moved)
    g.matrix_mode(TEXTURE);
    g.translate(3 * ONE, 0, 0);
    g.scale(2 * ONE, 2 * ONE, ONE);
    let n = 5;
    let mut v = vec![];
    for k in 0..n * n {
        let (x, y) = (k % n, k / n);
        v.extend([(x * 70 - 30) * ONE, y * 50 * ONE, x * ONE, y * ONE]);
    }
    let mut mem = bytes(&v);
    let at = 0x1000 + mem.len() as u32;
    let mut names = 0;
    for k in 0..(n - 1) * (n - 1) {
        let a = k / (n - 1) * n + k % (n - 1);
        for i in [a, a + 1, a + n, a + n, a + 1, a + n + 1] {
            mem.extend((i as u16).to_le_bytes());
            names += 1;
        }
    }
    g.pointer(VERTEX_ARRAY, 2, FIXED, 16, 0x1000);
    for unit in UNIT {
        g.active_texture(unit, true);
        g.enable_array(TEXTURE_COORD_ARRAY, true);
        g.pointer(TEXTURE_COORD_ARRAY, 2, FIXED, 16, 0x1008);
    }
    let mem = Block(mem);
    g.draw_elements(TRIANGLES, names, UNSIGNED_SHORT, at, &mem);
    g.enable(TEXTURE_2D, false);
    g.draw_elements(TRIANGLES, names, UNSIGNED_SHORT, at, &mem);
    g.swap(&mut chip);
    let f = &chip.frames[0];
    let one = |name| g.textures.drawn(Some(name)).words(BASE);
    let (a, b) = (one(7), one(8));
    assert_eq!((f[0], f[1] >> 16 & 15), (STATE2, 5));
    assert_eq!(f[3..6], a);
    assert_eq!(f[6..9], [b[0], b[1], 0x8E08_6E10]);
    let all = shapes(f);
    let (two, rest): (Vec<_>, Vec<_>) = all.iter().partition(|s| s.1[0].second.is_some());
    assert!(
        two.len() == rest.len() && two.len() > 4,
        "both ways the same"
    );
    for (t, o) in two.iter().zip(&rest) {
        // (the count of places a corner has, two for one: the chip steps
        // through the corners by it, and the PC's model doesn't)
        assert_eq!(
            (t.0[0] & TSP_PLACES, o.0[0] & TSP_PLACES),
            (2 << 17, 1 << 17)
        );
        let places = 1 << 16 | TSP_PLACES;
        assert_eq!(t.0[0] & !places, o.0[0] & !places);
        assert_eq!(t.1.len(), o.1.len());
        for (c, d) in t.1.iter().zip(&o.1) {
            let (s, r) = c.second.unwrap();
            assert_eq!(Out { second: None, ..*c }, *d);
            let off = (s - (c.u * 2.0 + 3.0)).abs() + (r - c.v * 2.0).abs();
            assert!(off < 0.0002, "{c:?}");
        }
    }
    let cut = two.iter().flat_map(|s| &s.1).any(|c| c.u.fract() > 0.01);
    assert!(cut, "some are cut on the side");
    assert_eq!((g.error(), g.missed()), (0, 0));
}

#[test]
fn a_palette_s_texels_are_its_colours() {
    let (mut g, mut chip) = gl((240, 320));
    // 16 colours of 565, then 8 x 8 texels, two a byte, the high one first
    let mut b: Vec<u8> = (0..16u16)
        .flat_map(|k| (k * 0x1111).to_le_bytes())
        .collect();
    b.extend([0x1F; 32]);
    // 256 of RGBA, a byte each
    let second = 0x1000 + b.len() as u32;
    b.extend((0..=255u8).flat_map(|k| [k, 0, 255, if k == 9 { 0 } else { 255 }]));
    b.extend([9, 255].repeat(32));
    let mem = Block(b);
    g.bind_texture(1);
    g.compressed(0, (8, 8), 0x8B92, 0x1000, (&mem, &mut chip));
    g.bind_texture(2);
    g.compressed(0, (8, 8), 0x8B96, second, (&mem, &mut chip));
    let (one, two) = (&chip.texels[1].1, &chip.texels[2].1);
    assert_eq!((one[tex_at(0, 0)], one[tex_at(1, 0)]), (0x1111, 0xFFFF));
    assert_eq!(two[tex_at(0, 3)], 1 << 10 | 31, "clear");
    assert_eq!(two[tex_at(1, 3)], 0xFC1F);
    assert!(!g.textures.drawn(Some(1)).alpha && g.textures.drawn(Some(2)).alpha);
    // the chip's own kind: as it lies, 32 bytes of 8 x 8
    g.compressed(0, (8, 8), 0x8C02, 0x1000, (&mem, &mut chip));
    assert_eq!((g.missed(), g.error()), (0, 0));
    let mut b = [0; 32];
    mem.read(0x1000, &mut b);
    let stored: Vec<u8> = chip.texels[3]
        .1
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    assert_eq!(stored, b);
    let t = g.textures.drawn(Some(2));
    assert_eq!((t.bytes, t.alpha, t.tex0 >> 13 & 31), (32, true, 28));
    g.compressed(0, (16, 8), 0x8C02, 0x1000, (&mem, &mut chip));
    assert_eq!((g.missed(), g.error()), (miss::TEXELS, 0));
}

/// A texture's smaller pictures lie right behind it, each with its own
/// texels in the larger one's format, and are drawn with only where the
/// program's filter asks for them.
#[test]
fn smaller_pictures_follow_the_large_one() {
    let (mut g, mut chip) = gl((240, 320));
    let mem = Block((0..=255).cycle().take(0x1000).collect());
    let mut give = |g: &mut Gl, level: u32, side: u32| {
        g.compressed(level, (side, side), 0x8C00, 0x1000, (&mem, &mut chip));
        chip.texels.last().map(|t| (t.0, t.1.len() * 2)).unwrap()
    };
    g.bind_texture(1);
    let (at, n) = give(&mut g, 0, 32);
    assert_eq!(n, 512);
    // out of turn, or of another size: said, and nothing kept
    give(&mut g, 2, 8);
    give(&mut g, 1, 8);
    assert_eq!(g.missed(), miss::LEVELS);
    // (the last ones 32 bytes each, as the chip reads four blocks)
    assert_eq!(give(&mut g, 1, 16), (at + 512, 128));
    assert_eq!(give(&mut g, 2, 8), (at + 640, 32));
    assert_eq!(give(&mut g, 3, 4), (at + 672, 32));
    assert_eq!(give(&mut g, 4, 2), (at + 704, 32));
    give(&mut g, 5, 1);
    assert_eq!((g.missed(), g.error()), (0, 0));
    let t = g.textures.drawn(Some(1));
    let w = t.words(BASE);
    assert_eq!((t.bytes, w[0] >> 9 & 15, w[1] >> 29), (736, 4, 0b101));
    assert_eq!(
        rp_hal_cabi::gfx::texture(w[0], w[1]),
        Some((BASE + at, t.bytes)),
        "as the port layer counts it"
    );
    g.tex_parameter(TEXTURE_MIN_FILTER, LINEAR);
    let w = g.textures.drawn(Some(1)).words(BASE);
    assert_eq!((w[0] >> 9 & 15, w[1] >> 29), (0, 0b100));
    // 16 bits a texel: the larger one's kind, though this one has no alpha
    g.bind_texture(2);
    let clear = Block([0, 0, 0, 0, 255, 255, 255, 255].repeat(32));
    g.tex_image(
        0,
        (8, 8),
        (RGBA, UNSIGNED_BYTE),
        0x1000,
        1,
        (&clear, &mut chip),
    );
    let base = chip.texels.last().unwrap().0;
    let white = Block([255].repeat(64));
    g.tex_image(
        1,
        (4, 4),
        (RGBA, UNSIGNED_BYTE),
        0x1000,
        1,
        (&white, &mut chip),
    );
    assert_eq!(chip.texels.last(), Some(&(base + 128, vec![0xFFFF; 16])));
    let w = g.textures.drawn(Some(2)).words(BASE);
    assert_eq!((w[0] >> 9 & 15, w[0] >> 13 & 31), (1, 0), "1555");
    // another large one: the small ones are gone
    g.tex_image(
        0,
        (8, 8),
        (RGBA, UNSIGNED_BYTE),
        0x1000,
        1,
        (&clear, &mut chip),
    );
    assert_eq!(g.textures.drawn(Some(2)).levels, 0);
    assert_eq!(g.missed(), 0);
}

/// A part given: only its texels are written, two by two with the one that
/// was there; a new copy where the frame has drawn with it, or for alpha.
#[test]
fn a_part_of_a_picture_is_given() {
    let (mut g, mut chip) = gl((240, 320));
    let red = Block([0x00, 0xF8].repeat(16 * 16));
    let blue = Block([0x1F, 0x00].repeat(64));
    g.bind_texture(1);
    g.tex_image(0, (16, 16), (RGB, US_565), 0x1000, 1, (&red, &mut chip));
    let at = g.textures.drawn(Some(1)).at;
    let part = |g: &mut Gl, chip: &mut Pretend, from, size| {
        g.tex_part(0, (from, size), (RGB, US_565), 0x1000, 1, (&blue, chip));
    };
    let is = |chip: &mut Pretend, at: u32, (x, y, w, h): (u32, u32, u32, u32)| {
        let mut all = vec![0; 256];
        chip.load(at, &mut all);
        for down in 0..16 {
            for across in 0..16 {
                let new = (x..x + w).contains(&across) && (y..y + h).contains(&down);
                let k = rp_drv_mbx3d::tex::twiddle_rect(across, down, 4, 4) as usize;
                assert_eq!(all[k], if new { 0x1F } else { 0xF800 }, "{across} {down}");
            }
        }
    };
    part(&mut g, &mut chip, (3, 5), (5, 3));
    assert_eq!(g.textures.drawn(Some(1)).at, at);
    is(&mut chip, at, (3, 5, 5, 3));
    let written: usize = chip.texels[2..].iter().map(|t| t.1.len()).sum();
    assert!((15..=30).contains(&written), "{written} of 256");
    assert!(
        chip.texels
            .iter()
            .all(|t| t.0 % 4 == 0 && t.1.len() % 2 == 0)
    );
    // drawn with in this frame: another place, all of it there
    g.tex_image(0, (16, 16), (RGB, US_565), 0x1000, 1, (&red, &mut chip));
    let at = g.textures.drawn(Some(1)).at;
    g.textures.drawn_with(1);
    part(&mut g, &mut chip, (0, 0), (8, 8));
    let new = g.textures.drawn(Some(1)).at;
    assert_ne!(new, at);
    is(&mut chip, new, (0, 0, 8, 8));
    is(&mut chip, at, (0, 0, 0, 0));
    // soft alpha into one that had none
    let soft = Block([255, 255, 255, 128].repeat(4));
    g.tex_part(
        0,
        ((14, 14), (2, 2)),
        (RGBA, UNSIGNED_BYTE),
        0x1000,
        1,
        (&soft, &mut chip),
    );
    let t = g.textures.drawn(Some(1));
    let mut all = vec![0; 256];
    chip.load(t.at, &mut all);
    assert!(t.alpha);
    let k = |x, y| rp_drv_mbx3d::tex::twiddle_rect(x, y, 4, 4) as usize;
    assert_eq!(
        [all[k(15, 15)], all[k(0, 0)], all[k(9, 0)]],
        [0x8FFF, 0xF00F, 0xFF00]
    );
    assert_eq!((g.error(), g.missed()), (0, 0));
    // past its side; of none
    part(&mut g, &mut chip, (9, 0), (8, 8));
    assert_eq!(g.error(), INVALID_VALUE);
    g.bind_texture(2);
    part(&mut g, &mut chip, (0, 0), (8, 8));
    assert_eq!((g.error(), g.missed()), (INVALID_OPERATION, miss::TEXELS));
}

/// Colours held back: the depth alone is drawn, and a clear of the colours
/// alone does nothing.
#[test]
fn no_colours_are_drawn_where_they_are_masked() {
    let (mut g, mut chip) = gl((240, 320));
    let all = Block(bytes(&[-ONE, -ONE, ONE, -ONE, -ONE, ONE]));
    g.enable_array(VERTEX_ARRAY, true);
    g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
    g.colour_mask([false; 3]);
    g.clear(COLOR_BUFFER_BIT);
    g.swap(&mut chip);
    assert!(chip.frames.is_empty());
    g.draw_arrays(TRIANGLES, 0, 3, &all);
    g.colour_mask([true; 3]);
    g.draw_arrays(TRIANGLES, 0, 3, &all);
    g.swap(&mut chip);
    let mixed = [true, false].map(|m| tsp(true, false, m.then_some((0, 1)), Z_OFF));
    for w in mixed {
        assert!(
            chip.frames[0].contains(&w),
            "{w:#x} in {:x?}",
            chip.frames[0]
        );
    }
    assert_eq!(g.missed(), 0);
    g.colour_mask([true, false, true]);
    assert_eq!(g.missed(), miss::MASKED);
}

/// A narrow picture's last sizes, one texel wide and still some high, are
/// nothing lost (Heretic's log said so of every one); a size that is wrong
/// is still said.
#[test]
fn a_narrow_picture_s_last_sizes_are_not_said_missing() {
    let (mut g, mut chip) = gl((240, 320));
    let mem = Block(vec![0; 0x10000]);
    let mut give = |g: &mut Gl, level, size| {
        let kind = (RGBA, UNSIGNED_BYTE);
        g.tex_image(level, size, kind, 0x1000, 1, (&mem, &mut chip));
    };
    g.bind_texture(1);
    for level in 0..=8 {
        let size = ((64 >> level).max(1), (256 >> level).max(1));
        give(&mut g, level, size);
    }
    assert_eq!((g.missed(), g.error()), (0, 0));
    assert_eq!(g.textures.drawn(Some(1)).levels, 6);
    give(&mut g, 7, (1, 4));
    assert_eq!(g.missed(), miss::LEVELS);
}

/// Corners on the picture's very sides are on it: a square over all of it,
/// however it is laid out, is one strip.
#[test]
fn a_square_over_the_whole_picture_is_not_cut() {
    for (w, h) in [(240, 320), (480, 640), (233, 311), (320, 200)] {
        let (mut g, mut chip) = gl((w, h));
        let (w, h) = (w as i32 * ONE, h as i32 * ONE);
        g.enable_array(VERTEX_ARRAY, true);
        g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
        g.matrix_mode(PROJECTION);
        g.view([0, w, h, 0, -ONE, ONE], false);
        let all = Block(bytes(&[0, 0, w, 0, 0, h, w, h]));
        g.draw_arrays(TRIANGLE_STRIP, 0, 4, &all);
        g.swap(&mut chip);
        let s = shapes(&chip.frames[0]);
        assert_eq!((s.len(), s[0].1.len()), (1, 4), "{w} {h}");
        let c = &s[0].1;
        let far = |a: f64, b: f64| (a - b).abs() > 0.01;
        assert!(
            !far(c[0].x, 0.0) && !far(c[0].y, 0.0) && !far(c[3].x, 480.0) && !far(c[3].y, 640.0)
        );
    }
}

fn long(v: [f64; 3]) -> f64 {
    v.iter().map(|v| v * v).sum::<f64>().sqrt()
}

/// Every colour is GL's own sums', to the last two steps of 255: lights
/// near and far, that fade, shine, on models turned, moved and scaled.
#[test]
fn a_lit_corner_has_the_colour_gls_sums_give() {
    let mut d = Dice(41);
    let (mut most, mut sum, mut n) = (0, 0, 0);
    let exact = |v: f64| f64::from(fx(v)) / 65536.0;
    for round in 0..600 {
        let (mut g, mut chip) = gl((240, 320));
        flat(&mut g);
        let colour = |d: &mut Dice, top: f64| -> [f64; 4] {
            core::array::from_fn(|_| exact(d.next(0.0, top)))
        };
        let unit = round % 2 == 0;
        // (left as the model scales them, normals go with its size)
        let size = [1.0, 0.25, 3.0][round % 3];
        let (angle, axis) = (exact(d.next(0.0, 360.0)), [0.6, 0.0, 0.8].map(exact));
        let moved = [d.next(-9.0, 9.0), d.next(-9.0, 9.0), d.next(-9.0, 9.0)].map(exact);
        let r = rotation(angle, axis[0], axis[1], axis[2]);
        let turn = |v: [f64; 3]| -> [f64; 3] {
            core::array::from_fn(|k| (0..3).map(|c| r[c * 4 + k] * v[c]).sum())
        };
        let coloured = round % 5 == 0;
        let mut lights = vec![];
        g.matrix_mode(MODELVIEW);
        g.enable(LIGHTING, true);
        for k in 0..1 + round as u32 % 3 {
            let near = d.next(0.0, 1.0) > 0.5;
            let mut at = [d.next(-20.0, 20.0), d.next(-20.0, 20.0), d.next(-5.0, 20.0)].map(exact);
            if !near {
                at = at.map(|v| exact(v / 16.0));
            }
            let c = [
                colour(&mut d, 0.4),
                colour(&mut d, 1.2),
                colour(&mut d, 1.0),
            ];
            let fade = if near {
                [exact(0.7), exact(0.02), exact(0.001)]
            } else {
                [1.0, 0.0, 0.0]
            };
            for (what, v) in [AMBIENT, DIFFUSE, SPECULAR].into_iter().zip(c) {
                g.light(LIGHT0 + k, what, v.map(fx));
            }
            for (what, v) in (FADES..).zip(fade) {
                g.light(LIGHT0 + k, what, [fx(v), 0, 0, 0]);
            }
            let w = if near { ONE } else { 0 };
            g.light(LIGHT0 + k, POSITION, [fx(at[0]), fx(at[1]), fx(at[2]), w]);
            g.enable(LIGHT0 + k, true);
            lights.push((near, at, c, fade));
        }
        let m = [
            colour(&mut d, 1.0),
            colour(&mut d, 1.0),
            colour(&mut d, 1.0),
            colour(&mut d, 0.2),
        ];
        for (what, v) in [AMBIENT, DIFFUSE, SPECULAR, EMISSION].into_iter().zip(m) {
            g.material(what, v.map(fx));
        }
        let shine = [0, 1, 10, 50][round % 4];
        g.material(SHININESS, [shine * ONE, 0, 0, 0]);
        let around = colour(&mut d, 0.3);
        g.light_model(LIGHT_MODEL_AMBIENT, around.map(fx));
        g.enable(NORMALIZE, unit);
        g.enable(COLOR_MATERIAL, coloured);
        let own = [40, 200, 90, 128].map(|v: i32| f64::from(v) / 255.0);
        g.color(own.map(fx));
        g.translate(fx(moved[0]), fx(moved[1]), fx(moved[2]));
        g.rotate(fx(angle), fx(axis[0]), fx(axis[1]), fx(axis[2]));
        g.scale(fx(size), fx(size), fx(size));
        let lit = g.lights.ready(g.stacks[0].last().unwrap());
        for _ in 0..20 {
            let p = [d.next(-2.0, 2.0), d.next(-2.0, 2.0), d.next(-2.0, 2.0)].map(exact);
            let v = [d.next(-1.0, 1.0), d.next(-1.0, 1.0), d.next(-1.0, 1.0)];
            let l = long(v);
            let normal = v.map(|v| exact(v / l));
            let at: [f64; 3] = {
                let t = turn(p);
                core::array::from_fn(|k| t[k] * size + moved[k])
            };
            let t = turn(normal);
            let by = if unit { long(t) } else { size };
            let n_eye = t.map(|v| v / by);
            let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f64>().max(0.0);
            let (ambient, diffuse) = if coloured { (own, own) } else { (m[0], m[1]) };
            let mut want: [f64; 3] = core::array::from_fn(|k| m[3][k] + around[k] * ambient[k]);
            for (near, l, c, fade) in &lights {
                let way = if *near {
                    core::array::from_fn(|k| l[k] - at[k])
                } else {
                    *l
                };
                let far = long(way);
                let way = way.map(|v| v / far);
                let left = 1.0 / (fade[0] + fade[1] * far + fade[2] * far * far);
                let half = [way[0], way[1], way[2] + 1.0];
                let h = long(half);
                let lit = dot(n_eye, way);
                let bright = if lit > 0.0 {
                    dot(n_eye, half.map(|v| v / h)).powi(shine)
                } else {
                    0.0
                };
                for k in 0..3 {
                    want[k] += left
                        * (c[0][k] * ambient[k]
                            + lit.min(1.0) * c[1][k] * diffuse[k]
                            + bright.min(1.0) * c[2][k] * m[2][k]);
                }
            }
            let got = lit.at(p.map(fx), normal.map(fx), g.colour);
            for (k, down) in [16, 8, 0].into_iter().enumerate() {
                let want = (want[k].clamp(0.0, 1.0) * 255.0).round() as i32;
                let off = (want - (got >> down & 255) as i32).abs();
                most = most.max(off);
                sum += off;
                n += 1;
                assert!(
                    off <= 2,
                    "round {round}: {want} not {} (size {size}, unit {unit})",
                    got >> down & 255
                );
            }
            let alpha = if coloured {
                128
            } else {
                (m[1][3] * 255.0).round() as u32
            };
            assert!((got >> 24).abs_diff(alpha) <= 1);
        }
        g.swap(&mut chip);
    }
    std::println!(
        "{n} colours: {most} at most, {} on average",
        f64::from(sum) / f64::from(n)
    );
}

/// Normals of bytes and of half words light as fixed ones do, through the
/// arrays.
#[test]
fn a_draw_is_lit_from_its_normals() {
    let one = [ONE, ONE, ONE];
    let mut mem = bytes(&[10, 10, 100, 10, 10, 100].map(|v: i32| v * ONE));
    mem.extend([0, 0, 127, 0, 0, 0, 129, 0, 90, 0, 90, 0]);
    let (mut g, mut chip) = gl((240, 320));
    flat(&mut g);
    g.enable(LIGHTING, true);
    g.enable(LIGHT0, true);
    g.material(DIFFUSE, [one[0], one[1], 0, ONE]);
    g.enable_array(NORMAL_ARRAY, true);
    g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
    g.pointer(NORMAL_ARRAY, 3, BYTE, 4, 0x1000 + 24);
    g.draw_arrays(TRIANGLES, 0, 3, &Block(mem));
    g.swap(&mut chip);
    let s = shapes(&chip.frames[0]);
    let c: Vec<u32> = s[0].1.iter().map(|c| c.colour).collect();
    // (the model's own light on it is a fifth of a fifth)
    assert_eq!((c[0], c[1]), (0xFFFF_FF0A, 0xFF0A_0A0A));
    let red = c[2] >> 16 & 255;
    assert!((180..=200).contains(&red), "{red}");
}

/// A recording reads each draw's arrays whole, a game's own run only what is
/// seen of them: the words are the same, whatever the numbers' kind and where
/// they lie, with triangles away, past the sides and cut by them.
#[test]
fn a_recording_s_reading_draws_the_same() {
    struct Told(Block);
    impl Memory for Told {
        fn read(&self, at: u32, to: &mut [u8]) {
            self.0.read(at, to);
        }
        fn told(&self) -> bool {
            true
        }
    }
    let mut seed = 11u32;
    let mut any = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    let mut drawn = 0;
    for round in 0..120 {
        let (kind, each) = [(FIXED, 4), (SHORT, 2)][round % 2];
        // (a number's place in its entry, and an entry's odd length)
        let (off, stride) = [(0, 44), (2, 46)][round / 2 % 2];
        let mut mem = vec![0; 8 + off as usize + stride as usize * 64];
        for k in 0..64 {
            let mut at = off as usize + stride as usize * k;
            let numbers = [any(400), any(500)]
                .map(|v| v as i32 - 80)
                .into_iter()
                .chain([0])
                .chain([0; 5].map(|_| any(200) as i32 - 100));
            for v in numbers {
                let v = if kind == FIXED { v * ONE } else { v };
                mem[at..at + each].copy_from_slice(&v.to_le_bytes()[..each]);
                at += each;
            }
            mem[at..at + 4].copy_from_slice(&any(1 << 24).to_le_bytes());
        }
        let names: Vec<u8> = (0..48).map(|_| any(20) as u8 + 30).collect();
        let base = 0x1000 + off;
        let list = 0x1000 + mem.len() as u32;
        mem.extend(names);
        let words = [false, true].map(|told| {
            let (mut g, mut chip) = gl((240, 320));
            flat(&mut g);
            g.enable(CULL_FACE, round % 3 != 0);
            g.enable(LIGHTING, round % 5 < 3);
            g.enable(LIGHT0, true);
            let size = each as u32;
            g.enable_array(NORMAL_ARRAY, true);
            g.enable_array(COLOR_ARRAY, round % 7 < 4);
            g.pointer(VERTEX_ARRAY, 3, kind, stride, base);
            g.pointer(NORMAL_ARRAY, 3, kind, stride, base + 3 * size);
            g.pointer(COLOR_ARRAY, 4, UNSIGNED_BYTE, stride, base + 8 * size);
            let block = Block(mem.clone());
            let mode = [TRIANGLES, TRIANGLE_STRIP, TRIANGLE_FAN][round / 4 % 3];
            let m: &dyn Memory = if told { &Told(block) } else { &block };
            g.draw_elements(mode, 48, UNSIGNED_BYTE, list, m);
            g.swap(&mut chip);
            chip.frames
        });
        assert_eq!(words[0], words[1], "round {round}");
        drawn += usize::from(!words[0].is_empty());
    }
    assert!(drawn > 60, "{drawn}");
}

/// Every state block says how many places in a texture its corners have, as
/// Half-Life's words do on the X51v (`RP_TSP_WORLD`): said to be none, the
/// chip reads the corners from the wrong words (its first run there).
#[test]
fn a_state_says_its_corners_have_a_place_in_a_texture() {
    for (smooth, punch) in [(false, false), (true, false), (true, true)] {
        for blend in [None, Some((4, 5))] {
            let w = tsp(smooth, punch, blend, Z_OFF);
            assert_eq!(w & TSP_PLACES, 0x2222_0C00 & TSP_PLACES, "{w:08x}");
        }
    }
}

/// Every triangle [`unseen`] leaves out has no centre of a pixel in it, by
/// the plain test of all of them; and it leaves out most that have none.
#[test]
fn a_triangle_with_no_pixel_s_centre_in_it_is_left_out() {
    let mut seed = 7u32;
    let mut any = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    let (mut none, mut left_out) = (0, 0);
    for k in 0..20_000 {
        let size = [1 << 15, 1 << 16, 3 << 16, 9 << 16][k % 4];
        let at = [any(64 << 16), any(64 << 16)];
        let c = [0; 3].map(|_| Corner {
            x: (at[0] + any(size)) as i32,
            y: (at[1] + any(size)) as i32,
            ..Corner::default()
        });
        let [a, b, d] = [&c[0], &c[1], &c[2]];
        let side = |a: &Corner, b: &Corner, x: i32, y: i32| {
            i64::from(b.x - a.x) * i64::from(y - a.y) - i64::from(b.y - a.y) * i64::from(x - a.x)
        };
        let turn = side(a, b, d.x, d.y).signum();
        let holds = (0..74).any(|y| {
            (0..74).any(|x| {
                let (x, y) = ((x << 16) + (1 << 15), (y << 16) + (1 << 15));
                [(a, b), (b, d), (d, a)]
                    .iter()
                    .all(|(a, b)| turn * side(a, b, x, y) >= 0)
            })
        });
        let out = unseen([a, b, d]);
        assert!(!(out && holds), "{:?}", c.map(|c| (c.x, c.y)));
        none += u32::from(!holds);
        left_out += u32::from(out);
    }
    assert!(left_out * 10 > none * 7, "{left_out} of {none}");
}

#[test]
fn no_shape_is_tested_and_blended_both() {
    let z = (3, true);
    let over = Some((factor::SRC_ALPHA, factor::INV_SRC_ALPHA));
    let both = 1 << 14 | rp_drv_mbx3d::TSP_BLEND;
    let mut kinds = 0;
    for by in 0..8 {
        for least in [0, 100, 128, 255] {
            for blend in [None, over, Some((1, 1)), Some((0, 1))] {
                for texels in [Texels::Solid, Texels::Holed, Texels::Soft] {
                    for even in [None, Some(0), Some(100), Some(128), Some(255)] {
                        let test = Some((by, least));
                        let Some((t, b, d)) = one_kind(test, blend, z, texels, even) else {
                            // left out only where every pixel fails
                            assert!(texels == Texels::Solid && !passes((by, least), even.unwrap()));
                            continue;
                        };
                        let word = tsp(true, t.is_some(), b, d);
                        assert_ne!(word & both, both);
                        assert!(t.is_none() || t == test);
                        // what isn't mixed when it was asked for is all or nothing
                        assert!(b == blend || (texels, even) == (Texels::Holed, Some(255)));
                        kinds += 1;
                    }
                }
            }
        }
    }
    assert!(kinds > 1000);
    // half-seen water: mixed, its depth as asked for
    let water = one_kind(Some((4, 100)), over, z, Texels::Solid, Some(128));
    assert_eq!(water, Some((None, over, z)));
    // a masked wall: as it was
    let wall = one_kind(Some((4, 128)), None, z, Texels::Holed, Some(255));
    assert_eq!(wall, Some((Some((4, 128)), None, z)));
}

/// A chip that takes every other time what the frame has so far.
struct Early(Pretend, Vec<u32>, bool);

impl Chip for Early {
    fn store(&mut self, at: u32, texels: &[u16]) {
        self.0.store(at, texels);
    }
    fn load(&mut self, at: u32, to: &mut [u16]) {
        self.0.load(at, to);
    }
    fn pour(&mut self, words: &[u32]) -> usize {
        self.2 = !self.2;
        if !self.2 {
            return 0;
        }
        self.1.extend(words);
        words.len()
    }
    fn frame(&mut self, words: &[u32]) {
        let mut all = core::mem::take(&mut self.1);
        all.extend(words);
        self.0.frame(&all);
    }
    fn wait(&mut self) {}
}

/// Given as it is made, a frame is the same to the word; one cleared after
/// some of it went is drawn over, and the next is whole again.
#[test]
fn a_frame_given_early_is_the_same_frame() {
    let mem = Block(bytes(&[0, 0, 0, 90, 0, 0, 0, 90, 0].map(|v: i32| v * ONE)));
    let play = |early: bool, cleared: bool| {
        let (mut g, chip) = gl((240, 320));
        let mut chip = Early(chip, vec![], false);
        flat(&mut g);
        g.pointer(VERTEX_ARRAY, 3, FIXED, 0, 0x1000);
        for _ in 0..2 {
            g.clear(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT);
            for k in 0..5 {
                g.color([k * ONE / 5, ONE, 0, ONE]);
                g.draw_arrays(TRIANGLES, 0, 3, &mem);
                if early {
                    g.pour(&mut chip);
                }
                if cleared && k == 2 {
                    g.clear(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT);
                }
            }
            g.swap(&mut chip);
        }
        chip.0.frames
    };
    let whole = play(false, false);
    assert_eq!(play(true, false), whole);
    assert_eq!(whole[0], whole[1]);
    let [kept, dropped] = [true, false].map(|e| play(e, true));
    assert!(shapes(&kept[1]).len() > shapes(&dropped[1]).len());
    let last = |f: &Vec<u32>| f[f.len() - 40..].to_vec();
    assert_eq!(last(&kept[1]), last(&dropped[1]));
}

/// The counter's pieces are the frame's last shapes, upright as the game's
/// flat drawing lies, and its sheet takes no name from the game.
#[test]
fn pieces_go_over_a_frame_the_way_it_is_held() {
    use crate::over::{Piece, Right};
    let mem = Block(bytes(&[0, 0, 40, 0, 40, 40].map(|v: i32| v * ONE)));
    let p = [Piece {
        at: [10, 20],
        size: [30, 8],
        from: [64, 0],
    }];
    // (the game's x to the screen's right, foot, left and top)
    let ways = [
        ([ONE, 0, 0, ONE], Right::Right, [(10.0, 20.0), (40.0, 28.0)]),
        ([0, ONE, ONE, 0], Right::Up, [(20.0, 630.0), (28.0, 600.0)]),
        (
            [0, -ONE, ONE, 0],
            Right::Down,
            [(460.0, 10.0), (452.0, 40.0)],
        ),
        (
            [-ONE, 0, 0, ONE],
            Right::Left,
            [(470.0, 620.0), (440.0, 612.0)],
        ),
    ];
    for ([a, b, c, d], way, want) in ways {
        let (mut g, mut chip) = gl((480, 640));
        g.over(&p);
        assert!(g.sheet((256, 64), &mut chip, &|x, _| x << 24 | 0xFF_FFFF));
        assert_eq!(g.textures.fresh(), 1);
        g.matrix_mode(PROJECTION);
        let m = [a, b, 0, 0, c, d, 0, 0, 0, 0, ONE, 0, 0, 0, 0, ONE];
        g.load(&m.map(|v| v / 100));
        g.pointer(VERTEX_ARRAY, 2, FIXED, 0, 0x1000);
        g.enable_array(VERTEX_ARRAY, true);
        g.draw_arrays(TRIANGLES, 0, 3, &mem);
        assert_eq!(g.held(), way);
        g.clear(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT);
        g.over(&p);
        g.swap(&mut chip);
        let s = shapes(&chip.frames[0]);
        let last = &s.last().unwrap().1;
        assert_eq!((last[0].x, last[0].y), want[0], "{way:?}");
        assert_eq!((last[3].x, last[3].y), want[1], "{way:?}");
    }
}

/// The quick rows and the quick look at the sides say what the long ones do.
#[test]
fn the_quick_ways_say_what_the_long_ones_do() {
    use crate::matrix::{Matrix, Rows};
    let mut n = 7_u32;
    let mut next = || {
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        n.cast_signed() >> (n >> 7 & 15)
    };
    let full = crate::Place {
        mid: [240 << 16, 320 << 16],
        half: [240 << 16, -(320 << 16)],
        cross: false,
        sides: [-(1 << 30), 1 << 30, -(1 << 30), 1 << 30],
        near: 0,
        deep: 1 << 16,
        whole: true,
    };
    let long = crate::Place {
        whole: false,
        ..full
    };
    let mut inside = 0;
    for _ in 0..4_000 {
        let m = Matrix::of(&core::array::from_fn(|_| next()));
        for one in [1, 1 << 16] {
            let p = [next(), next(), next()];
            let at = Rows::of(&m, one).on(p);
            let [x, y, z] = p;
            assert_eq!(at, [0, 1, 2, 3].map(|r| m.row(r, [x, y, z, one])));
            assert_eq!(crate::past(&at, &full), crate::past(&at, &long));
            inside += u32::from(crate::past(&at, &full) == 0);
            // (on a side and just past it)
            let w = at[3].abs();
            let edge = w + (w >> 18);
            for x in [edge, edge + 1, -edge, -edge - 1] {
                for at in [[x, 0, 0, w], [0, x, 0, w], [0, 0, x, w]] {
                    assert_eq!(crate::past(&at, &full), crate::past(&at, &long));
                }
            }
        }
    }
    assert!(inside > 100, "{inside}");
}

/// The memory full: the largest pictures go on at half their sides and the
/// new one is drawn as given; none turns white (Quake 3's face, 2026-12-29).
#[test]
fn a_full_memory_makes_room_from_its_largest_pictures() {
    let (mut g, mut chip) = gl((240, 320));
    let image = |g: &mut Gl, chip: &mut Pretend, name: u32, level: u32, side: u32, v: u8| {
        g.bind_texture(name);
        let b = Block(vec![v; (side * side * 2).max(4) as usize]);
        g.tex_image(level, (side, side), (RGB, US_565), 0x1000, 4, (&b, chip));
    };
    // 512 a side is half the memory; the first brings its smaller ones
    for (level, side) in (0..10).map(|l| (l, 512 >> l)) {
        image(&mut g, &mut chip, 1, level, side, level as u8 + 1);
    }
    let one = g.textures.drawn(Some(1));
    image(&mut g, &mut chip, 2, 0, 256, 0x22);
    assert_eq!((g.error(), g.textures.drawn(Some(1)).at), (0, one.at));
    // no room for this: the first goes on with its second picture, and what
    // was scattered is one piece again
    image(&mut g, &mut chip, 3, 0, 512, 0x33);
    let now = g.textures.drawn(Some(1));
    assert_eq!((g.error(), now.at, now.levels), (0, one.at, one.levels - 1));
    assert_eq!(g.missed & miss::ROOM, 0);
    // the game still knows it by the sides it gave, and so does its part
    assert_eq!(g.textures.size(1), Some((512, 512)));
    assert!(now.holds(0, (512, 512)) && now.holds(2, (128, 128)));
    let part = Block(vec![0x77; 256 * 256 * 2]);
    g.bind_texture(1);
    let kind = (RGB, US_565);
    g.tex_part(
        0,
        ((256, 256), (256, 256)),
        kind,
        0x1000,
        4,
        (&part, &mut chip),
    );
    let mut texels = vec![0; 256 * 256];
    chip.load(now.at, &mut texels);
    assert_eq!((texels[0], texels[256 * 256 - 1]), (0x0202, 0x7777));
    // again: now one with no smaller pictures, its texels joined by four
    image(&mut g, &mut chip, 4, 0, 512, 0x44);
    let three = g.textures.drawn(Some(3));
    assert_eq!((g.error(), three.bytes, three.levels), (0, 0x2_0000, 0));
    chip.load(three.at, &mut texels);
    assert_eq!((texels[0], texels[256 * 256 - 1]), (0x3333, 0x3333));
}

#[test]
fn pictures_moved_together_each_keep_their_own_texels() {
    let (mut g, mut chip) = gl((240, 320));
    let mut image = |g: &mut Gl, name: u32, side: u32, v: u8| {
        g.bind_texture(name);
        let b = Block(vec![v; (side * side * 2) as usize]);
        g.tex_image(0, (side, side), (RGB, US_565), 0x1000, 4, (&b, &mut chip));
    };
    // all over the memory, the later names in the lower places
    for name in 1..=24 {
        image(&mut g, 100 + name, 128, 0xEE);
    }
    for name in 1..=24 {
        g.delete_texture(100 + name);
        g.textures.next_frame();
        g.textures.next_frame();
        image(&mut g, 60 - name, 128, name as u8);
        if name % 3 == 0 {
            g.delete_texture(60 - name);
        }
    }
    image(&mut g, 1, 512, 0x33);
    assert_eq!((g.error(), g.missed & miss::ROOM), (0, 0));
    let mut places = Vec::new();
    for name in (1..=24).filter(|n| n % 3 != 0) {
        let t = g.textures.drawn(Some(60 - name));
        let mut texels = vec![0; t.bytes as usize / 2];
        chip.load(t.at, &mut texels);
        let v = name as u16 * 0x101;
        assert!(t.bytes > 0 && texels.iter().all(|&x| x == v), "{name}");
        places.push((t.at, t.at + t.bytes));
    }
    places.sort_unstable();
    assert!(places.windows(2).all(|w| w[0].1 <= w[1].0));
}
