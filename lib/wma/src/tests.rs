use super::*;
use std::vec;
use std::vec::Vec;

#[test]
fn powers_and_the_old_curve_are_the_true_ones() {
    for n in -900..900 {
        let (part, whole) = power(n, 0);
        let got = f64::from(part) / f64::from(1 << 29) * 2f64.powi(whole);
        let want = 10f64.powf(f64::from(n) / 80.0);
        assert!((got / want - 1.0).abs() < 1e-7, "{n}: {got} {want}");
    }
    let mut seed = 7u32;
    for _ in 0..200 {
        let mut choices = [0; BANDS];
        let mut places = [0f64; 10];
        for k in 0..10 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let small = k == 0 || k >= 8;
            choices[k] = (seed >> 24) as u8 % if small { 8 } else { 16 };
            let row = [0, 8, 24, 40, 56, 72, 88, 104, 120, 128][k];
            places[k] = f64::from(CURVES[row + usize::from(choices[k])]) / f64::from(1 << 28);
        }
        let mut out = [0; 256];
        old_curve(&choices, 2048, 8, &mut out);
        for (i, &v) in out.iter().enumerate() {
            let w = 2.0 * (core::f64::consts::PI * (8 * i) as f64 / 2048.0).cos();
            let (mut p, mut q) = (0.5, 0.5);
            for k in 0..5 {
                q *= w - places[2 * k];
                p *= w - places[2 * k + 1];
            }
            let want = (p * p * (2.0 - w) + q * q * (2.0 + w)).powf(-0.25) * 65_536.0;
            assert!(
                (f64::from(v) - want).abs() < 2.0 + want * 2e-4,
                "{i}: {v} {want}"
            );
        }
    }
}

#[test]
fn every_code_is_found() {
    for k in 0..6 {
        let mut first = [0; 512];
        look(k, &mut first);
        let mut code = 0u32;
        for &leaf in book(k) {
            let (symbol, n) = (usize::from(leaf / 32), u32::from(leaf % 32));
            let words = [code as i32, 0, 0];
            let mut b = Bits {
                words: &words,
                at: 0,
                end: 64,
            };
            let e = first[(code >> 23) as usize];
            if e < 0 {
                assert_eq!(
                    b.walk(book(k), (e & 0xFFFF) as usize, code >> 23 << 23),
                    symbol
                );
                assert_eq!(b.at, n as usize);
            } else {
                assert_eq!(e, meaning(k, symbol) | n as i32);
            }
            code = code.wrapping_add(1 << (32 - n));
        }
    }
}

/// Damaged packets, every kind of song: no panic, and the frames promised.
#[test]
fn damaged_packets_do_no_harm() {
    let mut seed = 3u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    let mut room = vec![0; ROOM];
    let mut d = Decoder::new();
    let mut good = 0;
    for _ in 0..400 {
        let coding = 0x160 + (next() % 4) as u16;
        let rate = [8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000][next() as usize % 7];
        let flags = (next() % 32) as u8;
        let mut setup = [0, 0, flags, 0, flags, 0];
        if coding >= 0x162 {
            // (sizes of blocks from 256 to 2,048 at every rate)
            setup = [16, 0, 0, 0, 0xC0 | next() as u8 & 0x18, 0];
            if coding == 0x163 {
                // (its frames may not say how long they are)
                setup[4] ^= (next() as u8 & 1) << 6;
            }
        }
        let (channels, speed) = (1 + next() as usize % 2, 500 + next() % 40_000);
        let block = 32 + next() as usize % 6_000;
        let Some(c) = Config::new(coding, channels, rate, speed, block, &setup) else {
            panic!("a song");
        };
        d.start(&mut room, c);
        for _ in 0..12 {
            let zeros = next() % 3;
            let b: Vec<u8> = (0..block)
                .map(|_| (0..zeros).fold(next() as u8, |v, _| v & next() as u8))
                .collect();
            for _ in 0..d.packet(&mut room, &b) {
                good += usize::from(d.frame(&mut room));
                if d.over() {
                    break;
                }
            }
            if next() % 8 == 0 {
                d.reset(&mut room);
            }
        }
    }
    assert!(good > 50, "{good}");
    assert!(!d.frame(&mut room[..9]));
}

/// Songs by Windows' own encoder, from a sweep and clicks of ours: the sound
/// that `tools/video/compare_wma.py` held to Windows' and FFmpeg's decoders.
#[test]
fn windows_songs_sound_as_they_did() {
    type Song = (&'static [u8], u32, usize, u32, usize, u8, u32);
    let songs: [Song; 3] = [
        // the old curves, on short blocks
        (
            include_bytes!("../data/win-8000-1-8.wma2"),
            8_000,
            1,
            1_000,
            640,
            0x26,
            0x2CD5_C055,
        ),
        // a sum and a difference, joined packets, blocks of every size
        (
            include_bytes!("../data/win-44100-2-64.wma2"),
            44_100,
            2,
            8_003,
            2_973,
            0x0F,
            0x956D_A90C,
        ),
        // bands of noise
        (
            include_bytes!("../data/win-32000-1-20.wma2"),
            32_000,
            1,
            2_500,
            1_280,
            0x17,
            0xE898_5A8D,
        ),
    ];
    let mut room = vec![0; ROOM];
    let mut d = Decoder::new();
    for (b, rate, channels, speed, block, flags, sum) in songs {
        let setup = [0, 0x88, 0, 0, flags, 0, 0, 0, 0, 0];
        let c = Config::new(0x161, channels, rate, speed, block, &setup).expect("a song");
        d.start(&mut room, c);
        let (mut got, mut frames) = (0x811C_9DC5u32, 0);
        for packet in b.chunks_exact(block) {
            for _ in 0..d.packet(&mut room, packet) {
                assert!(d.frame(&mut room), "{rate}: frame {frames}");
                frames += 1;
                let mut pcm = [[0i16; 1000]; 2];
                for from in (0..c.frame()).step_by(1000) {
                    let n = (c.frame() - from).min(1000);
                    let [l, r] = &mut pcm;
                    d.out16(&room, from, [l, r], n);
                    for v in l[..n].iter().chain(&r[..n]) {
                        got = (got ^ u32::from(*v as u16)).wrapping_mul(0x0100_0193);
                    }
                }
            }
        }
        assert_eq!(
            (frames > 5, got),
            (true, sum),
            "{rate}: {frames} frames, {got:#010X}"
        );
    }
}
