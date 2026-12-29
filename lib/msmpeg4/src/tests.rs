//! What can be shown without a film: the books are whole, half blocks' waves
//! make the pixels they should, and damaged data never does harm. Whole films
//! against FFmpeg's decoder: `tools/video/compare.py`.

extern crate std;
use std::{boxed::Box, vec, vec::Vec};

use super::*;

/// Every code of `book` at its length reads as itself.
fn whole<const BITS: u32>(book: &Book<BITS>) {
    let mut sum = 0u64;
    for (k, &c) in book.codes.iter().enumerate() {
        let code = c >> BITS << BITS;
        let next = book
            .codes
            .get(k + 1)
            .map_or(1 << 32, |n| u64::from(n >> BITS << BITS));
        let step = next - u64::from(code);
        assert!(step.is_power_of_two(), "code {k}");
        sum += step;
        for tail in [0, step - 1] {
            let w = (u64::from(code) + tail) as u32;
            let bytes: Vec<u8> = w.to_be_bytes().into_iter().chain([0; 8]).collect();
            let mut b = Bits::new(&bytes);
            assert_eq!(book.next(&mut b), k);
            assert_eq!(
                u64::from(96 - b.left() as u32),
                32 - u64::from(step.ilog2())
            );
        }
    }
    assert_eq!(sum, 1 << 32, "every pattern of bits is a code");
}

#[test]
fn books_are_whole() {
    for r in &RUNS {
        whole(r.0);
    }
    for v in VECTORS {
        whole(v);
    }
    for b in BLOCKS {
        whole(b);
    }
    whole(&INTRA_BLOCKS);
    for d in &DC {
        whole(d.0);
    }
}

/// A half block's waves are the same pixels made by a whole block's, and none
/// in the other half.
#[test]
fn half_blocks_are_whole_ones() {
    let wave = |n: usize, k: usize, x: usize| {
        let s = if k == 0 { 1.0 } else { 2.0 } / n as f64;
        s.sqrt() * (std::f64::consts::PI * ((2 * x + 1) * k) as f64 / (2 * n) as f64).cos()
    };
    for (h, half) in HALF.iter().enumerate() {
        for (v, waves) in half.iter().enumerate() {
            for x in 0..8 {
                let made: f64 = (0..8)
                    .map(|k| f64::from(waves[k]) / 16384.0 * wave(8, k, x))
                    .sum();
                let want = if x / 4 == h { wave(4, v, x % 4) } else { 0.0 };
                assert!((made - want).abs() < 0.0002, "{h} {v} {x}: {made} {want}");
            }
        }
    }
}

struct Count(Vec<bool>, u32);

impl Sink for Count {
    type Error = ();
    fn macroblock(&mut self, m: &Macroblock<'_>) -> Result<(), ()> {
        let at = (m.row * 20 + m.col) as usize;
        assert!(!core::mem::replace(&mut self.0[at], true), "twice");
        let ends = m.words.iter().filter(|w| *w & 1 != 0).count() as u32;
        assert_eq!(ends, m.coded.count_ones(), "a block's end for each");
        self.1 += ends;
        Ok(())
    }
}

/// Random data, and every kind of picture's start before it: each macroblock
/// exactly once, no crash.
#[test]
fn random_data_does_no_harm() {
    let mut seed = 1u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut d = Box::new(Decoder::new());
    let (mut made, mut blocks) = (0, 0);
    for round in 0..4000 {
        let version =
            [Version::Two, Version::Three, Version::Seven, Version::Eight][round as usize % 4];
        // (no smoothing, two slices)
        let r = next() as u16;
        let setup = [0, 0, (r as u8 & 0xBF) & !1 | 1, 0];
        if d.begin(version, (320, 240), &setup).is_err() {
            continue;
        }
        for _ in 0..3 {
            let data: Vec<u8> = (0..next() % 3000).map(|_| next() as u8).collect();
            let Ok(p) = d.find(&data) else { continue };
            let mut sink = Count(vec![false; 300], 0);
            d.picture(&data, &p, &mut sink).unwrap();
            if p.coded {
                assert!(sink.0.iter().all(|m| *m), "every macroblock");
                made += 1;
                blocks += sink.1;
            }
        }
    }
    assert!(made > 1000 && blocks > 10_000, "{made} {blocks}");
}

struct Rows([usize; 3]);

impl rp_mpeg4::rows::Out for Rows {
    fn rows(
        &mut self,
        plane: usize,
        y: usize,
        wide: usize,
        pixels: &[u8],
    ) -> Result<(), rp_mpeg4::rows::Stopped> {
        assert_eq!(self.0[plane], y, "in order, each once");
        self.0[plane] += pixels.len() / wide;
        Ok(())
    }
}

/// The same for the pictures the CPU draws: smoothed films, the other kind of
/// key picture alone, small Windows Media 7 films at a low rate.
#[test]
fn random_data_is_drawn_whole() {
    let mut seed = 9u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut d = Box::new(Decoder::new());
    let (mut others, mut beside, mut cut) = (0, 0, 0);
    for round in 0..3000 {
        let seven = round % 3 == 0;
        let (version, (cols, rows)) = if seven {
            (Version::Seven, (4, 3))
        } else {
            (Version::Eight, [(22, 18), (1, 1), (5, 4)][round / 3 % 3])
        };
        // Smoothed in every other one; the other key pictures always on.
        let r = next() as u8 & 0xBF | 0x11 | if round % 2 == 0 { 0x40 } else { 0 };
        d.begin(version, (cols * 16, rows * 16), &[0, 0, r, 0])
            .unwrap();
        let mut work = vec![0; d.room()];
        for k in 0..4 {
            let mut data: Vec<u8> = (0..next() % 900).map(|_| next() as u8).collect();
            if let Some(b) = data.first_mut() {
                // A key picture first.
                *b = if k == 0 { *b & 0x3F } else { *b };
            }
            let Ok(p) = d.find(&data) else { continue };
            if !p.coded || !d.draws(&p) {
                continue;
            }
            let mut out = Rows([0; 3]);
            let report = d.draw(&data, &p, &mut work, &mut out).unwrap();
            let rows = usize::from(rows);
            if report.concealed == 0 || d.keeps() {
                assert_eq!(out.0, [16 * rows, 8 * rows, 8 * rows]);
            } else {
                cut += 1;
            }
            others += u32::from(p.other);
            beside += u32::from(seven && p.kind == Kind::P);
        }
    }
    assert!(
        others > 300 && beside > 300 && cut > 100,
        "{others} {beside} {cut}"
    );
}

/// A smoothed film larger than the CPU keeps up with is refused by its size.
#[test]
fn a_large_smoothed_film_is_refused() {
    let mut d = Decoder::new();
    let smoothed = [0, 0, 0x41, 0];
    let size = Err(Error::Refused(Refused::Size));
    assert_eq!(d.begin(Version::Eight, (640, 480), &smoothed), size);
    assert_eq!(d.begin(Version::Eight, (352, 288), &smoothed), Ok(()));
    assert_eq!(d.begin(Version::Eight, (640, 480), &[0, 0, 1, 0]), Ok(()));
    assert_eq!(d.room(), 0);
}

#[test]
fn a_wild_size_or_setup_is_refused() {
    let mut d = Box::new(Decoder::new());
    assert!(d.begin(Version::Three, (0, 0), &[]).is_err());
    assert!(d.begin(Version::Three, (4000, 3000), &[]).is_err());
    assert!(d.begin(Version::Eight, (320, 240), &[1, 2]).is_err());
    assert!(d.begin(Version::Eight, (320, 240), &[0; 4]).is_err());
    assert!(d.size().is_none() || d.size() == Some((320, 240)));
}
