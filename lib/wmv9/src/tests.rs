//! The parser's own parts, and the parser against anything at all. Whole
//! films are held against Windows' own pictures by
//! `tools/video/compare_wmv9.py`.

use super::*;

struct Count {
    next: u32,
    cols: u32,
}

impl Sink for Count {
    type Error = ();
    fn start(&mut self, _: &Picture) -> Result<(), ()> {
        self.next = 0;
        Ok(())
    }
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), ()> {
        assert_eq!(mb.row * self.cols + mb.col, self.next, "in order");
        self.next += 1;
        assert!(mb.intra < 64 && mb.parts.iter().all(|&p| p < 16));
        assert_eq!(
            mb.intra & 15 == 15,
            mb.prediction == Prediction::Intra,
            "luma built on nothing is a macroblock built on nothing"
        );
        Ok(())
    }
}

/// Four bytes that say Main profile with `tools` (from the smoothing's bit
/// on, 21 of them).
fn told(tools: u32) -> [u8; 4] {
    (1 << 30 | tools).to_be_bytes()
}

/// Smoothing, final transform, long vectors, uneven steps, sizes, overlap,
/// B pictures, released.
const ALL: u32 = 1 << 19 | 1 << 16 | 1 << 14 | 1 << 12 | 1 << 11 | 1 << 9 | 1 << 4 | 1;

#[test]
fn every_code_is_found() {
    fn check(book: &[u16], bits: u32) {
        let mut look = vec![0; 1 << bits];
        index(&mut look, book.iter().map(|&e| length(e)));
        let mut at = 0u64;
        for &e in book {
            // Followed by nothing and by ones.
            for rest in [0, (1u64 << (32 - length(e))) - 1] {
                let data = ((at + rest) as u32).to_be_bytes();
                let (mut a, mut b) = (Bits::new(&data), Bits::new(&data));
                let known = usize::from(e >> 5);
                match symbol(&mut a, book, &look) {
                    Ok(s) => assert_eq!((s, a.at()), (known, length(e) as usize)),
                    Err(Bad) => assert_eq!(known, NONE),
                }
                assert!(matches!(walk(&mut b, book), Ok(s) if s == known));
            }
            at += 1 << (32 - length(e));
        }
        assert_eq!(at, 1 << 32, "a whole book");
    }
    for (all, at) in [
        (&SIZES_MB[..], &SIZES_MB_AT[..]),
        (&SIZES, &SIZES_AT),
        (&PARTS, &PARTS_AT),
        (&CODED, &CODED_AT),
        (&VECTORS, &VECTORS_AT),
        (&FIRST, &FIRST_AT),
    ] {
        for w in at.windows(2) {
            check(&all[usize::from(w[0])..usize::from(w[1])], 7);
        }
    }
    for all in [&PLANE[..], &TWO, &SIX, &CODED_I] {
        check(all, 8);
    }
    for w in WORDS_AT.windows(2) {
        let at = usize::from(w[0])..usize::from(w[1]);
        let whole: u64 = WORDS_BITS[at].iter().map(|&n| 1u64 << (32 - n)).sum();
        assert_eq!(whole, 1 << 32);
    }
}

/// The coefficients' books, by the one load that tells a short code whole.
#[test]
fn every_coefficient_is_found_at_once() {
    for (set, w) in WORDS_AT.windows(2).enumerate() {
        let mut look = [0; 512];
        quick(&mut look, set);
        let mut at = 0u64;
        for k in usize::from(w[0])..usize::from(w[1]) {
            let n = u32::from(WORDS_BITS[k]);
            for rest in [0, (1u64 << (32 - n)) - 1] {
                let first = (at + rest) as u32;
                let data = first.to_be_bytes();
                let mut b = Bits::new(&data);
                let e = Decoder::word(&mut b, usize::from(w[0]), &look);
                assert!(matches!(e, Ok(e) if e == WORDS[k]));
                assert_eq!(b.at(), n as usize);
                let fast = look[(first >> 23) as usize];
                let short = n <= 9 && WORDS[k] & 63 != 0;
                assert_eq!(fast & SLOW == 0, short, "{set} {k}");
                assert!(!short || fast == u32::from(WORDS[k]) | n << 16);
            }
            at += 1 << (32 - n);
        }
    }
}

#[test]
fn one_coefficient_alone_is_a_shortcut() {
    for v in (-2000..2000).step_by(7) {
        for (wide, tall) in [(8, 8), (8, 4), (4, 8), (4, 4)] {
            let mut a = [0; 64];
            a[0] = v;
            let mut b = a;
            inverse(&mut a, 0, wide, tall, false);
            inverse(&mut b, 0, wide, tall, true);
            assert_eq!(a, b, "{v}, {wide} x {tall}");
        }
    }
}

#[test]
fn a_fade_of_nothing_changes_nothing() {
    let [luma, chroma] = fade(32, 0);
    for v in 0..=255 {
        assert_eq!((luma[v], chroma[v]), (v as u8, v as u8));
    }
}

#[test]
fn a_smooth_edge_stays() {
    let mut flat = [90u8; 64];
    filter::edge(&mut flat, 4, 1, 8, 8, 20);
    assert_eq!(flat, [90; 64]);
    // A small step comes closer; one past the quantiser is a real edge.
    let step = |by: u8, quant| {
        let mut v: [u8; 64] = core::array::from_fn(|k| if k % 8 < 4 { 90 } else { 90 + by });
        filter::edge(&mut v, 4, 1, 8, 8, quant);
        v[4] - v[3]
    };
    assert!(step(8, 20) < 8);
    assert_eq!(step(100, 5), 100);
}

#[test]
fn the_edges_are_the_ones_windows_smooths() {
    use filter::{Edges, inner, outer};
    let made = |intra, n: usize, size, coded, four| {
        let (mut parts, mut sizes) = ([0; 6], [Size::Whole; 6]);
        (parts[n], sizes[n]) = (coded, size);
        let v = Vectors {
            four,
            ..Vectors::default()
        };
        Edges::new(intra, parts, sizes, &v)
    };
    let still = made(0, 0, Size::Whole, 0, false);
    let of = |n, size, parts| made(0, n, size, parts, false);
    let p = |a: &Edges, n, b: &Edges, m, below| outer(false, (a, n), (b, m), below);
    // Nothing coded and the same vector: none.
    assert_eq!(p(&still, 0, &still, 1, false), 0);
    // Halves by what touches the edge; quarters whole, inside by part.
    let tall = of(0, Size::Tall, 10);
    assert_eq!(
        (p(&tall, 0, &tall, 2, true), p(&tall, 0, &tall, 1, false)),
        (1, 0)
    );
    let quarter = of(0, Size::Quarters, 8);
    assert_eq!(
        (
            p(&quarter, 0, &quarter, 2, true),
            p(&quarter, 0, &quarter, 1, false)
        ),
        (3, 3)
    );
    assert_eq!((inner(&quarter, 0, true), inner(&tall, 0, true)), (1, 0));
    assert_eq!((inner(&quarter, 0, false), inner(&tall, 0, false)), (1, 3));
    // Blocks 2 | 3 go by block 1's marks, not block 2's.
    let (one, two) = (of(1, Size::Whole, 15), of(2, Size::Whole, 15));
    assert_eq!(
        (p(&one, 2, &one, 3, false), p(&two, 2, &two, 3, false)),
        (3, 0)
    );
    // The picture's first block intra: all but before four vectors.
    let four = made(0, 0, Size::Whole, 0, true);
    assert_eq!(outer(true, (&four, 0), (&still, 0), true), 3);
    assert_eq!(outer(true, (&still, 0), (&four, 0), true), 0);
    // An intra block's edges all, and none inside it.
    let intra = made(1, 0, Size::Quarters, 15, false);
    assert_eq!(p(&intra, 0, &still, 1, false), 3);
    assert_eq!(inner(&intra, 0, true), 0);
}

#[test]
fn color_is_the_formats_own_sum() {
    let mut seed = 0x2468_ACE1u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let (wide, tall) = (24usize, 16usize);
    let mut pixels: Vec<u8> = (0..wide * tall).map(|_| next() as u8).collect();
    // The ends of the range side by side, where lanes would spill.
    for v in &mut pixels[..wide * 4] {
        *v = if *v > 127 { 255 } else { 0 };
    }
    let [_, dim] = fade(20, 9);
    for round in 0..60_000 {
        let fade = (round % 3 == 0).then_some(&dim);
        let plane = color::Plane {
            pixels: &pixels,
            wide,
            tall,
            fade,
        };
        let at = |x: i32, y: i32| {
            let x = x.clamp(0, wide as i32 - 1) as usize;
            let v = pixels[y.clamp(0, tall as i32 - 1) as usize * wide + x];
            i32::from(fade.map_or(v, |by| by[usize::from(v)]))
        };
        let (x, y) = (next() as usize % 3 * 8, next() as usize % 2 * 8);
        let far = |n: u32| {
            if n & 0x700 == 0 {
                i16::MIN
            } else {
                (n % 160) as i16 - 80
            }
        };
        let (v, down) = (
            Mv {
                x: far(next()),
                y: far(next()),
            },
            next() & 1 != 0,
        );
        let left = (x as i32 + i32::from(v.x >> 2)).clamp(-8, wide as i32);
        let top = (y as i32 + i32::from(v.y >> 2)).clamp(-8, tall as i32);
        let (fx, fy) = (2 * i32::from(v.x & 3), 2 * i32::from(v.y & 3));
        let want: [u8; 64] = core::array::from_fn(|k| {
            let (x, y) = (left + k as i32 % 8, top + k as i32 / 8);
            let sum = (8 - fx) * (8 - fy) * at(x, y)
                + fx * (8 - fy) * at(x + 1, y)
                + (8 - fx) * fy * at(x, y + 1)
                + fx * fy * at(x + 1, y + 1);
            ((sum + if down { 28 } else { 32 }) >> 6) as u8
        });
        let got = color::predict(&plane, (x, y), v, down);
        assert_eq!(
            rp_hal_mem::words_as_bytes(got.as_flattened()),
            want,
            "{x}, {y} by {v:?}"
        );
        let (a, b) = (got[0][0], next());
        let (p, q) = (a.to_le_bytes(), b.to_le_bytes());
        for (k, m) in color::mean4(a, b).to_le_bytes().into_iter().enumerate() {
            assert_eq!(m, p[k].midpoint(q[k]) + ((p[k] ^ q[k]) & 1));
        }
    }
}

#[test]
fn what_is_refused_is_told() {
    assert_eq!(Stream::open(64, 48, &[0; 3]), Err(Error::Header));
    let refused = |r| Err(Error::Refused(r));
    // No final transform, no size, too large.
    assert_eq!(Stream::open(64, 48, &told(0)), refused(Refused::Other));
    assert_eq!(Stream::open(0, 48, &told(ALL)), refused(Refused::Size));
    assert_eq!(Stream::open(1920, 1080, &told(ALL)), refused(Refused::Size));
    assert_eq!(Stream::open(640, 480, &told(ALL)), refused(Refused::Size));
    let s = Stream::open(100, 50, &told(ALL)).expect("taken");
    assert_eq!(s.size(), (7, 4));
    assert!(s.filter && s.between && s.sizes && s.overlap && s.released);
}

#[test]
fn anything_at_all_is_a_picture_or_refused() {
    let mut seed = 0x1234_5678u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut kinds = [0; 3];
    for round in 0..3000 {
        // Every tool in turn; the transform and the size left as they are.
        let tools = next() & 0x1F_FFFF & !(1 << 17 | 1 << 8) | 1 << 16;
        let (w, h) = (
            [16, 17, 64, 352][round % 4],
            [16, 48, 33, 288][round / 4 % 4],
        );
        let stream = Stream::open(w, h, &told(tools)).expect("a stream");
        let mut decoder = Decoder::new(stream);
        let (cols, rows) = stream.size();
        let mut count = Count {
            next: 0,
            cols: cols as u32,
        };
        for _ in 0..4 {
            let data: Vec<u8> = (0..next() % 400).map(|_| next() as u8).collect();
            let made = decoder.picture(&data, &mut count).expect("no error");
            if let Ok((picture, _)) = made {
                assert_eq!(count.next as usize, cols * rows, "each once");
                assert_eq!(picture.kind, stream.kind(&data));
                kinds[picture.kind as usize] += 1;
            }
        }
    }
    assert!(kinds.iter().all(|&n| n > 100), "{kinds:?}");
}

/// Whatever the data, a picture is drawn: every row handed on once, in
/// order.
#[test]
fn anything_at_all_is_drawn() {
    struct Rows([usize; 3]);
    impl crate::paint::Out for Rows {
        fn rows(
            &mut self,
            plane: usize,
            y: usize,
            wide: usize,
            pixels: &[u8],
        ) -> Result<(), crate::paint::Stopped> {
            assert_eq!(self.0[plane], y);
            self.0[plane] += pixels.len() / wide;
            Ok(())
        }
    }
    let mut seed = 77u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for round in 0..600 {
        let tools = next() & 0x1F_FFFF & !(1 << 17 | 1 << 8) | 1 << 16;
        let (w, h) = [(16, 16), (17, 48), (352, 288), (64, 33)][round % 4];
        let stream = Stream::open(w, h, &told(tools)).expect("a stream");
        let (cols, rows) = stream.size();
        let mut decoder = Decoder::new(stream);
        let mut canvas = crate::paint::Canvas::new();
        let mut work = vec![0; crate::paint::room(cols, rows).expect("a size")];
        for _ in 0..6 {
            let data: Vec<u8> = (0..next() % 400).map(|_| next() as u8).collect();
            let mut out = Rows([0; 3]);
            let mut to = crate::paint::Painter::new(&mut canvas, &mut work, (cols, rows), &mut out);
            if decoder.draw(&data, &mut to).expect("taken").is_ok() {
                assert_eq!(out.0, [16 * rows, 8 * rows, 8 * rows]);
            }
        }
    }
}
