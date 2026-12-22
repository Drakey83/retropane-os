//! rp-alac against FFmpeg's ALAC decode of FFmpeg's ALAC songs
//! (tools/music/make_alac_fixtures.py): lossless, so sample for sample.

use super::*;
use std::vec::Vec;

/// The body of the first box of `kind` among `b`'s boxes, entering the
/// containers on the way to a sound track's sample table.
fn find<'a>(mut b: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    while b.len() >= 8 {
        let size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
        let k = &b[4..8];
        if size < 8 || size > b.len() {
            return None;
        }
        let body = &b[8..size];
        if k == kind {
            return Some(body);
        }
        if matches!(k, b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl")
            && let Some(f) = find(body, kind)
        {
            return Some(f);
        }
        b = &b[size..];
    }
    None
}

fn be32(b: &[u8], k: usize) -> u32 {
    u32::from_be_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]])
}

/// The song's config and its packets, by the sample table.
fn packets(file: &[u8]) -> (Config, Vec<&[u8]>) {
    let stsd = find(file, b"stsd").unwrap();
    // the sample entry (after the count), its 28 bytes of sound fields,
    // then its `alac` box: version and flags, the config
    let entry = &stsd[8..];
    assert_eq!(&entry[4..8], b"alac");
    let cookie = &entry[36..];
    assert_eq!(&cookie[4..8], b"alac");
    let cfg = Config::parse(&cookie[12..]).unwrap();
    let stsz = find(file, b"stsz").unwrap();
    let (fixed, count) = (be32(stsz, 4), be32(stsz, 8) as usize);
    let sizes: Vec<usize> = (0..count)
        .map(|i| if fixed > 0 { fixed } else { be32(stsz, 12 + 4 * i) } as usize)
        .collect();
    let stco = find(file, b"stco").unwrap();
    let chunks: Vec<usize> = (0..be32(stco, 4) as usize)
        .map(|i| be32(stco, 8 + 4 * i) as usize)
        .collect();
    let stsc = find(file, b"stsc").unwrap();
    let runs: Vec<(usize, usize)> = (0..be32(stsc, 4) as usize)
        .map(|i| {
            (
                be32(stsc, 8 + 12 * i) as usize - 1,
                be32(stsc, 12 + 12 * i) as usize,
            )
        })
        .collect();
    let mut out = Vec::new();
    let mut s = 0;
    for (c, &off) in chunks.iter().enumerate() {
        let per = runs.iter().rev().find(|r| r.0 <= c).unwrap().1;
        let mut at = off;
        for _ in 0..per {
            if s < count {
                out.push(&file[at..at + sizes[s]]);
                at += sizes[s];
                s += 1;
            }
        }
    }
    assert_eq!(s, count);
    (cfg, out)
}

/// Every sample of the song, interleaved.
fn decode(file: &[u8]) -> (Config, Vec<i32>) {
    let (cfg, pk) = packets(file);
    let mut d = Decoder::new(cfg);
    let mut block: std::boxed::Box<Block> = std::vec![[0i32; MAX_FRAME]; 2]
        .into_boxed_slice()
        .try_into()
        .unwrap();
    let ch = usize::from(cfg.channels);
    let mut all = Vec::new();
    for p in pk {
        let n = d.frame(&mut block, p).unwrap();
        for i in 0..n {
            for row in block.iter().take(ch) {
                all.push(row[i]);
            }
        }
    }
    (cfg, all)
}

const SONGS: [(&str, &[u8], &[u8]); 5] = [
    (
        "alac16-stereo",
        include_bytes!("../data/alac16-stereo.m4a"),
        include_bytes!("../data/alac16-stereo.pcm"),
    ),
    (
        "alac16-mono-gaps",
        include_bytes!("../data/alac16-mono-gaps.m4a"),
        include_bytes!("../data/alac16-mono-gaps.pcm"),
    ),
    (
        "alac24-stereo",
        include_bytes!("../data/alac24-stereo.m4a"),
        include_bytes!("../data/alac24-stereo.pcm"),
    ),
    (
        "alac24-noise",
        include_bytes!("../data/alac24-noise.m4a"),
        include_bytes!("../data/alac24-noise.pcm"),
    ),
    (
        "alac16-order30",
        include_bytes!("../data/alac16-order30.m4a"),
        include_bytes!("../data/alac16-order30.pcm"),
    ),
];

#[test]
fn every_song_is_ffmpeg_s_decode_sample_for_sample() {
    for (name, file, want) in SONGS {
        let (cfg, got) = decode(file);
        let want: Vec<i32> = if cfg.bits == 16 {
            want.as_chunks::<2>()
                .0
                .iter()
                .map(|c| i32::from(i16::from_le_bytes(*c)))
                .collect()
        } else {
            // FFmpeg gives 24-bit in a 32-bit word's top bits
            want.as_chunks::<4>()
                .0
                .iter()
                .map(|c| i32::from_le_bytes(*c) >> (32 - u32::from(cfg.bits)))
                .collect()
        };
        assert_eq!(got.len(), want.len(), "{name}: length");
        let first = got.iter().zip(&want).position(|(a, b)| a != b);
        assert_eq!(first, None, "{name}: first differing sample");
    }
}

#[test]
fn a_damaged_packet_is_refused_never_read_past() {
    let (cfg, pk) = packets(SONGS[0].1);
    let mut block: std::boxed::Box<Block> = std::vec![[0i32; MAX_FRAME]; 2]
        .into_boxed_slice()
        .try_into()
        .unwrap();
    let mut d = Decoder::new(cfg);
    // every cut of a packet short, and every byte flipped in turn: an
    // error or some samples, never a panic
    let p = pk[2];
    for cut in 0..p.len() {
        let _ = d.frame(&mut block, &p[..cut]);
    }
    let mut bad = p.to_vec();
    for i in 0..bad.len() {
        bad[i] ^= 0xA5;
        let _ = d.frame(&mut block, &bad);
        bad[i] ^= 0xA5;
    }
    assert!(d.frame(&mut block, &[]).is_err());
}

#[test]
fn configs_we_do_not_play_are_refused() {
    let mut c = [0u8; 24];
    c[..4].copy_from_slice(&4096u32.to_be_bytes());
    c[5] = 16;
    c[6] = 40;
    c[7] = 10;
    c[8] = 14;
    c[9] = 2;
    c[20..].copy_from_slice(&44_100u32.to_be_bytes());
    assert!(Config::parse(&c).is_some());
    let mut six = c;
    six[9] = 6;
    assert!(Config::parse(&six).is_none(), "5.1");
    let mut wide = c;
    wide[5] = 32;
    assert!(Config::parse(&wide).is_none(), "32-bit");
    let mut long = c;
    long[..4].copy_from_slice(&(MAX_FRAME as u32 + 1).to_be_bytes());
    assert!(Config::parse(&long).is_none(), "longer than the block");
}

/// A config's bytes read back as itself (how it crosses to the decoders'
/// program, os-slim F5).
#[test]
fn a_configs_bytes_read_back_as_it() {
    let mut c = [0u8; 24];
    c[..4].copy_from_slice(&4096u32.to_be_bytes());
    c[5..10].copy_from_slice(&[24, 40, 10, 14, 1]);
    c[10..12].copy_from_slice(&255u16.to_be_bytes());
    c[20..].copy_from_slice(&96_000u32.to_be_bytes());
    let cfg = Config::parse(&c).unwrap();
    assert_eq!(Config::parse(&cfg.bytes()), Some(cfg));
    assert_eq!(cfg.bytes(), c);
}
