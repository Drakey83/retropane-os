//! Every fixture is our own signal encoded by ffmpeg's FLAC encoder (tones
//! with noise, 16 and 24 bits, LPC to order 12, fixed predictors, silence):
//! a decode is right when its samples' MD5 is the one the encoder stored
//! in STREAMINFO (bit for bit, no reference file needed).

use super::*;

const LPC16: &[u8] = include_bytes!("../data/lpc16.flac");
const HIRES24: &[u8] = include_bytes!("../data/hires24.flac");
const FIXED48: &[u8] = include_bytes!("../data/fixed48.flac");
const SILENCE: &[u8] = include_bytes!("../data/silence.flac");

/// The first frame's place: past every metadata block.
fn first_frame(b: &[u8]) -> usize {
    let mut at = 4;
    loop {
        let (last, _, len) = block_header([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        at += 4 + len as usize;
        if last {
            return at;
        }
    }
}

/// The whole stream decoded: its samples (interleaved) and how many frames
/// were refused.
fn decode(b: &[u8]) -> (Info, Vec<i32>, u32) {
    let (info, _) = info(b).expect("a FLAC stream");
    let mut d = Box::new(Decoder::new());
    let mut blk: Box<Block> = vec![[0; MAX_BLOCK]; MAX_CH].try_into().unwrap();
    d.start(info);
    let mut at = first_frame(b);
    let mut out = Vec::new();
    let mut bad = 0;
    while let Some(s) = find_sync(b, at) {
        match d.frame(&mut blk, &b[s..]) {
            Frame::Ok { len, samples } => {
                let (ch, n, _) = d.shape();
                assert_eq!(n, samples);
                for i in 0..n {
                    for c in 0..ch {
                        out.push(d.samples(&blk, c)[i]);
                    }
                }
                at = s + len;
            }
            Frame::Bad => {
                bad += 1;
                at = s + 1;
            }
            Frame::Need => break,
        }
    }
    (info, out, bad)
}

/// FLAC's MD5: each sample little-endian in its bytes (bits / 8 rounded
/// up), channels interleaved.
fn md5_of(samples: &[i32], bits: u8) -> [u8; 16] {
    let per = usize::from(bits).div_ceil(8);
    let mut bytes = Vec::with_capacity(samples.len() * per);
    for &s in samples {
        bytes.extend_from_slice(&s.to_le_bytes()[..per]);
    }
    md5(&bytes)
}

#[test]
fn every_fixture_decodes_bit_for_bit() {
    for (name, b, rate, ch, bits) in [
        ("lpc16", LPC16, 44_100, 2, 16),
        ("hires24", HIRES24, 96_000, 1, 24),
        ("fixed48", FIXED48, 48_000, 2, 16),
        ("silence", SILENCE, 44_100, 2, 16),
    ] {
        let (info, out, bad) = decode(b);
        assert_eq!(
            (info.rate, info.channels, info.bits),
            (rate, ch, bits),
            "{name}"
        );
        assert_eq!(bad, 0, "{name}: no frame refused");
        assert_eq!(
            out.len() as u64,
            info.total * u64::from(ch),
            "{name}: every sample"
        );
        assert_ne!(info.md5, [0; 16], "{name}: the encoder stored its MD5");
        assert_eq!(md5_of(&out, bits), info.md5, "{name}: bit for bit");
    }
}

#[test]
fn a_damaged_frame_costs_its_own_length_never_the_song() {
    let mut b = LPC16.to_vec();
    let mid = b.len() / 2;
    b[mid] ^= 0x5A;
    let (info, out, bad) = decode(&b);
    assert!(bad >= 1, "the damaged frame refused by its CRC");
    let lost = info.total * 2 - out.len() as u64;
    assert!(lost > 0 && lost <= 2 * 4608, "one block lost: {lost}");
    // cut short: what is whole plays, then it stops without a hang
    let (_, out, _) = decode(&LPC16[..LPC16.len() / 3]);
    assert!(!out.is_empty());
    // junk only: nothing, no panic
    let mut junk = LPC16[..first_frame(LPC16)].to_vec();
    junk.extend((0..20_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8 | 0x01));
    let (_, out, _) = decode(&junk);
    assert!(out.len() < 4608 * 2);
}

#[test]
fn twenty_four_bits_come_to_sixteen_dithered_within_a_step() {
    let (info, _) = info(HIRES24).unwrap();
    let mut d = Box::new(Decoder::new());
    let mut blk: Box<Block> = vec![[0; MAX_BLOCK]; MAX_CH].try_into().unwrap();
    d.start(info);
    let at = find_sync(HIRES24, first_frame(HIRES24)).unwrap();
    assert!(matches!(
        d.frame(&mut blk, &HIRES24[at..]),
        Frame::Ok { .. }
    ));
    let mut out = [[0i16; 1152]; 2];
    d.out16(&blk, 0, &mut out, 1152);
    let mut sum = 0i64;
    for (i, (&o, &s)) in out[0].iter().zip(d.samples(&blk, 0)).enumerate() {
        let exact = f64::from(s) / 256.0;
        let got = f64::from(o);
        assert!((got - exact).abs() <= 1.5, "{i}: {got} vs {exact}");
        sum += i64::from(o) - i64::from((s + 128) >> 8);
    }
    // the dither is centred: no step of bias over a block
    assert!(sum.abs() < 1152 / 8, "bias {sum}");
}

/// MD5 (RFC 1321), for the tests' check against STREAMINFO.
fn md5(msg: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64)
        .map(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32)
        .collect();
    let (mut a0, mut b0, mut c0, mut d0) = (
        0x6745_2301u32,
        0xEFCD_AB89u32,
        0x98BA_DCFEu32,
        0x1032_5476u32,
    );
    let mut m = msg.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&((msg.len() as u64) * 8).to_le_bytes());
    for chunk in m.chunks(64) {
        let w: Vec<u32> = chunk
            .chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(w[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

#[test]
fn the_tests_md5_is_md5() {
    let hex = |d: [u8; 16]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(
        hex(md5(b"The quick brown fox jumps over the lazy dog")),
        "9e107d9d372bb6826bd81d3542a419d6"
    );
}
