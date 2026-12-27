//! rp-vorbis against FFmpeg's decode of libvorbis' streams
//! (tools/music/make_vorbis_fixtures.py).

use super::*;
use std::vec::Vec;

const ARENA: usize = 32_768;

fn data(name: &str) -> Vec<u8> {
    std::fs::read(std::format!("{}/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// A file's packets, each with the granule of the page it ends on (-1
/// when another packet ends after it on that page), its pages checked.
fn packets(b: &[u8]) -> Vec<(Vec<u8>, i64, bool)> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let p = ogg::page(&b[at..]).expect("a page");
        assert!(
            ogg::crc_ok(&b[at..at + p.head + p.body]),
            "page {} crc",
            p.seq
        );
        let lace = ogg::lacing(&b[at..]);
        let mut body = at + p.head;
        let ends = lace.iter().filter(|&&s| s < 255).count();
        let mut ended = 0;
        for &s in lace {
            cur.extend_from_slice(&b[body..body + usize::from(s)]);
            body += usize::from(s);
            if s < 255 {
                ended += 1;
                let g = if ended == ends { p.granule } else { -1 };
                out.push((core::mem::take(&mut cur), g, p.last && ended == ends));
            }
        }
        at += p.head + p.body;
    }
    out
}

fn pcm(name: &str) -> Vec<i16> {
    data(name)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect()
}

/// A stream decoded whole, interleaved, cut at its last page's granule.
fn decode_all(name: &str) -> (Vec<i16>, usize) {
    let b = data(name);
    let mut d = Decoder::new();
    let mut arena = std::vec![0i32; ARENA];
    let mut out = Vec::new();
    let mut pcm16 = Box::new([[0i16; 1152]; 2]);
    let mut total = 0usize;
    for (k, (p, g, last)) in packets(&b).into_iter().enumerate() {
        if k < 3 {
            assert_eq!(d.header(&mut arena, &[&p]), Ok(k == 2), "header {k}");
            continue;
        }
        let made = d.frame(&mut arena, &[&p]).expect("a packet");
        let mut keep = made;
        if last && g >= 0 {
            keep = keep.min((g as usize).saturating_sub(total));
        }
        let mut from = 0;
        while from < keep {
            let n = (keep - from).min(1152);
            d.out16(&arena, from, &mut pcm16, n);
            for i in 0..n {
                out.extend(pcm16.iter().take(d.channels()).map(|c| c[i]));
            }
            from += n;
        }
        total += keep;
    }
    (out, d.channels())
}

#[test]
fn every_stream_is_ffmpeg_s_decode() {
    for name in [
        "stereo-q3",
        "stereo-q9",
        "noise-q0",
        "noise-q6",
        "clicks-mono",
        "low-mono",
    ] {
        let (ours, ch) = decode_all(&std::format!("{name}.ogg"));
        let theirs = pcm(&std::format!("{name}.pcm"));
        // ours ends at the last page's granule (the encoded length);
        // FFmpeg's decode neither trims to it nor keeps a last short block
        let last = packets(&data(&std::format!("{name}.ogg")))
            .last()
            .unwrap()
            .1 as usize;
        assert_eq!(ours.len(), last * ch, "{name}: the granule's length");
        assert!(
            ours.len().abs_diff(theirs.len()) <= 1024 * ch,
            "{name}: FFmpeg's length within a block"
        );
        let worst = ours
            .iter()
            .zip(&theirs)
            .map(|(&a, &b)| (i32::from(a) - i32::from(b)).abs())
            .max()
            .unwrap();
        let peak = theirs.iter().map(|&v| i32::from(v).abs()).max().unwrap();
        assert!(peak > 3000, "{name}: a real signal");
        assert!(worst <= 1, "{name}: worst {worst} steps (peak {peak})");
    }
}

#[test]
fn pages_are_checked() {
    let mut b = data("low-mono.ogg");
    let p = ogg::page(&b).unwrap();
    assert!(p.first && !p.continued && p.granule == 0);
    assert!(ogg::crc_ok(&b[..p.head + p.body]));
    b[p.head] ^= 1;
    assert!(!ogg::crc_ok(&b[..p.head + p.body]));
    assert_eq!(ogg::find(&b, 1), Some(p.head + p.body));
}

#[test]
fn block_sizes_are_read_from_a_packet_s_first_byte() {
    let b = data("clicks-mono.ogg");
    let mut d = Decoder::new();
    let mut arena = std::vec![0i32; ARENA];
    let mut shorts = 0;
    for (k, (p, _, _)) in packets(&b).into_iter().enumerate() {
        if k < 3 {
            d.header(&mut arena, &[&p]).unwrap();
            assert_eq!(d.block_of(p[0]), None);
            continue;
        }
        let n = d.block_of(p[0]).unwrap();
        assert!(n == 256 || n == 2048);
        shorts += usize::from(n == 256);
    }
    assert!(shorts > 4, "the clicks force short blocks: {shorts}");
}

#[test]
fn a_packet_cut_into_pieces_decodes_the_same() {
    let b = data("stereo-q3.ogg");
    let all = packets(&b);
    let mut d1 = Decoder::new();
    let mut d2 = Decoder::new();
    let mut a1 = std::vec![0i32; ARENA];
    let mut a2 = std::vec![0i32; ARENA];
    for (k, (p, _, _)) in all.iter().enumerate() {
        let cut = [
            &p[..p.len() / 3],
            &p[p.len() / 3..p.len() / 3],
            &p[p.len() / 3..],
        ];
        if k < 3 {
            d1.header(&mut a1, &[p]).unwrap();
            d2.header(&mut a2, &cut).unwrap();
            continue;
        }
        let n1 = d1.frame(&mut a1, &[p]).unwrap();
        let n2 = d2.frame(&mut a2, &cut).unwrap();
        assert_eq!(n1, n2);
        let mut o1 = Box::new([[0i16; 1152]; 2]);
        let mut o2 = Box::new([[0i16; 1152]; 2]);
        d1.out16(&a1, 0, &mut o1, n1);
        d2.out16(&a2, 0, &mut o2, n2);
        assert_eq!(o1[0][..n1.min(1152)], o2[0][..n2.min(1152)]);
    }
}

#[test]
fn broken_packets_never_panic() {
    let b = data("noise-q6.ogg");
    let all = packets(&b);
    let mut d = Decoder::new();
    let mut arena = std::vec![0i32; ARENA];
    for (p, _, _) in &all[..3] {
        d.header(&mut arena, &[p]).unwrap();
    }
    let mut seed = 9u32;
    for (p, _, _) in &all[3..] {
        let mut q = p.clone();
        for _ in 0..8 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let i = (seed >> 8) as usize % q.len();
            q[i] ^= (seed >> 3) as u8;
        }
        let _ = d.frame(&mut arena, &[&q]);
        let _ = d.frame(&mut arena, &[&q[..q.len() / 2]]);
    }
    // broken setups too
    for cut in [1, 7, 30, 200, all[2].0.len() - 1] {
        let mut d = Decoder::new();
        d.header(&mut arena, &[&all[0].0]).unwrap();
        d.header(&mut arena, &[&all[1].0]).unwrap();
        assert!(
            d.header(&mut arena, &[&all[2].0[..cut]]).is_err(),
            "cut at {cut}"
        );
    }
}

#[test]
fn a_small_arena_is_refused_not_overrun() {
    let b = data("stereo-q9.ogg");
    let all = packets(&b);
    let mut d = Decoder::new();
    let mut arena = std::vec![0i32; 11_000];
    d.header(&mut arena, &[&all[0].0]).unwrap();
    d.header(&mut arena, &[&all[1].0]).unwrap();
    assert_eq!(d.header(&mut arena, &[&all[2].0]), Err(Bad::Refused));
}
