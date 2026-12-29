use super::*;
use std::{vec, vec::Vec};

/// A 5.1 film's sound and a stereo one's, by FFmpeg's encoder.
const FILES: [&[u8]; 2] = [
    include_bytes!("../data/five.ac3"),
    include_bytes!("../data/two.ac3"),
];

fn frames(b: &[u8]) -> Vec<&[u8]> {
    let (mut at, mut all) = (0, vec![]);
    while let Some(h) = b.get(at..).and_then(Header::parse) {
        all.push(&b[at..at + h.len()]);
        at += h.len();
    }
    all
}

/// A decoder with its room, whatever is in it.
fn new() -> (Decoder, Vec<i32>) {
    (Decoder::new(), vec![-7; ROOM])
}

fn half(d: &mut (Decoder, Vec<i32>), frame: &[u8], second: bool) -> Option<[[i16; SAMPLES]; 2]> {
    let mut pcm = [[0; SAMPLES]; 2];
    let [l, r] = &mut pcm;
    d.0.half(&mut d.1, frame, second, [l, r]).map(|_| pcm)
}

#[test]
fn whole_films_come_out_and_a_second_half_needs_its_first() {
    for (file, (full, bass)) in FILES.into_iter().zip([(5, true), (2, false)]) {
        let mut d = new();
        let all = frames(file);
        assert_eq!(all.iter().map(|f| f.len()).sum::<usize>(), file.len());
        let mut loud = 0;
        for f in &all {
            let h = Header::parse(f).unwrap();
            assert_eq!(
                (h.rate, h.channels, h.full, h.bass),
                (48_000, 2, full, bass)
            );
            assert!(half(&mut d, f, true).is_none());
            for second in [false, true] {
                let pcm = half(&mut d, f, second).unwrap();
                loud = loud.max(pcm[0].iter().map(|v| v.unsigned_abs()).max().unwrap());
            }
        }
        assert!(all.len() > 5 && loud > 3000, "{} {loud}", all.len());
    }
}

/// The tables the build works out, against entries of the standard's.
#[test]
fn the_tables_are_the_standard_s() {
    assert_eq!(
        ADDS[..14],
        [64, 63, 62, 61, 60, 59, 58, 57, 56, 55, 54, 53, 52, 52]
    );
    assert_eq!((ADDS[96], ADDS[255]), (10, 0));
    assert_eq!(
        (BANDS[28], BANDS[35], BANDS[41], BANDS[45], BANDS[50]),
        (28, 49, 85, 133, 253)
    );
    // The window and its mirror keep the level.
    for k in 0..256 {
        let [a, b] = [WINDOW[k], WINDOW[255 - k]].map(|v| f64::from(v) / 2_147_483_648.0);
        assert!((a * a + b * b - 1.0).abs() < 1e-8);
    }
}

#[test]
fn the_mix_never_passes_full_scale() {
    for mode in 0..8 {
        for c in 0..4 {
            for s in 0..4 {
                for side in 0..2 {
                    let all: i64 = mix(mode, c, s).iter().map(|m| i64::from(m[side])).sum();
                    assert!(all <= i64::from(ONE), "{mode} {c} {s}");
                }
            }
        }
    }
    assert_eq!(
        [volume(0), volume(0xFF), volume(0x80), volume(0x7F)],
        [ONE, (63 << 24) / 64, ONE / 16, 63 << 22]
    );
}

#[test]
fn damaged_frames_give_sound_or_nothing() {
    let mut d = new();
    let mut seed = 7u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize
    };
    let (mut made, mut none) = (0, 0);
    for round in 0..3000 {
        let all = frames(FILES[round % 2]);
        let mut f = all[next() % all.len()].to_vec();
        for _ in 0..1 + next() % 12 {
            // (most in the first bytes, where the shape of it all is)
            let k = 5 + next() % if next() % 2 == 0 { 60 } else { f.len() - 5 };
            f[k] = next() as u8;
        }
        if next() % 8 == 0 {
            f.truncate(next() % f.len());
        }
        for second in [false, true] {
            if half(&mut d, &f, second).is_some() {
                made += 1;
            } else {
                none += 1;
            }
        }
    }
    assert!(made > 300 && none > 300, "{made} {none}");
    // Nothing of it stays: a good film sounds as in a new decoder.
    d.0.reset();
    let mut fresh = new();
    for f in frames(FILES[0]) {
        assert_eq!(half(&mut d, f, false), half(&mut fresh, f, false));
        assert_eq!(half(&mut d, f, true), half(&mut fresh, f, true));
    }
}

#[test]
fn a_stream_cut_anywhere_is_found_by_two_headers() {
    let file = FILES[1];
    let h = Header::parse(file).unwrap();
    for cut in [0, 1, 7, h.len() - 1, h.len(), h.len() + 3] {
        let (at, found) = next_frame(&file[cut..], 0).unwrap();
        assert_eq!((cut + at, found), (cut.next_multiple_of(h.len()), h));
    }
    // One header alone is not enough, nor E-AC-3's.
    assert_eq!(next_frame(&file[..h.len() + HEAD - 1], 0), None);
    let mut later = file[..HEAD].to_vec();
    later[5] = 16 << 3;
    assert_eq!(Header::parse(&later), None);
}

/// Every code of the packed mantissas comes apart into its own digits.
#[test]
fn packed_mantissas_come_apart() {
    for (kind, bits, levels, count) in [(1, 5, 3, 3), (2, 7, 5, 3), (4, 7, 11, 2)] {
        for code in 0..u32::pow(levels, count) {
            let bytes = (code << (32 - bits)).to_be_bytes();
            let mut row = [0; 3];
            let row = &mut row[..count as usize];
            let kinds = [kind; 3];
            let mut b = Bits { b: &bytes, at: 0 };
            read(&mut b, &kinds[..row.len()], &mut Held::default(), row);
            assert_eq!(b.at, bits as usize);
            for (k, m) in row.iter().enumerate() {
                let digit = code / levels.pow(count - 1 - k as u32) % levels;
                let want = (2.0 * f64::from(digit) - f64::from(levels - 1)) / f64::from(levels);
                assert!(
                    (f64::from(*m) / 2_147_483_648.0 - want).abs() < 1e-7,
                    "{code} {k}"
                );
            }
        }
    }
}
