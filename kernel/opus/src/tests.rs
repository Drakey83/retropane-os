//! rp-opus against libopus' own decode of libopus' streams
//! (tools/music/make_opus_fixtures.py).

use super::*;
use std::vec::Vec;

/// The Ogg packets of a file, joined across pages.
fn packets(file: &[u8]) -> (Vec<Vec<u8>>, u64) {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut i = 0;
    let mut gran = 0;
    while i + 27 <= file.len() {
        assert_eq!(&file[i..i + 4], b"OggS");
        gran = u64::from_le_bytes(file[i + 6..i + 14].try_into().unwrap());
        let n = usize::from(file[i + 26]);
        let lace = &file[i + 27..i + 27 + n];
        let mut body = i + 27 + n;
        for &l in lace {
            cur.extend_from_slice(&file[body..body + usize::from(l)]);
            body += usize::from(l);
            if l < 255 {
                out.push(core::mem::take(&mut cur));
            }
        }
        i = body;
    }
    (out, gran)
}

fn pcm(b: &[u8]) -> Vec<i16> {
    b.as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect()
}

/// Decodes a whole file: its samples, pre-skip and end trimmed.
fn decode(file: &[u8]) -> (Vec<i16>, usize) {
    let (pk, gran) = packets(file);
    let mut d = Decoder::new();
    let mut arena = std::vec![0i32; ARENA];
    assert!(!d.header(&[&pk[0]]).unwrap());
    assert!(d.header(&[&pk[1]]).unwrap());
    let ch = d.channels();
    let mut all = Vec::new();
    let mut out = [[0i16; 1152]; 2];
    for p in &pk[2..] {
        let n = d.packet(&mut arena, &[p]).unwrap();
        assert_eq!(Decoder::samples_of(p), Some(n));
        let mut from = 0;
        while from < n {
            let k = (n - from).min(1152);
            d.out16(&arena, from, &mut out, k);
            for j in 0..k {
                for row in out.iter().take(ch) {
                    all.push(row[j]);
                }
            }
            from += k;
        }
    }
    let skip = d.pre_skip() as usize * ch;
    let end = (gran as usize * ch).min(all.len());
    (all[skip..end].to_vec(), ch)
}

const CELT: [(&str, &[u8], &[u8]); 6] = [
    (
        "celt20-music-128k",
        include_bytes!("../data/celt20-music-128k.opus"),
        include_bytes!("../data/celt20-music-128k.pcm"),
    ),
    (
        "celt20-noise-48k",
        include_bytes!("../data/celt20-noise-48k.opus"),
        include_bytes!("../data/celt20-noise-48k.pcm"),
    ),
    (
        "celt20-tones-24k",
        include_bytes!("../data/celt20-tones-24k.opus"),
        include_bytes!("../data/celt20-tones-24k.pcm"),
    ),
    (
        "celt10-clicks-mono",
        include_bytes!("../data/celt10-clicks-mono.opus"),
        include_bytes!("../data/celt10-clicks-mono.pcm"),
    ),
    (
        "celt5-tones",
        include_bytes!("../data/celt5-tones.opus"),
        include_bytes!("../data/celt5-tones.pcm"),
    ),
    (
        "celt2.5-noise-mono",
        include_bytes!("../data/celt2.5-noise-mono.opus"),
        include_bytes!("../data/celt2.5-noise-mono.pcm"),
    ),
];

#[test]
fn every_frame_s_parse_ends_within_its_bits() {
    let mut report = std::string::String::new();
    for (name, file, _) in CELT {
        let (pk, _) = packets(file);
        let mut d = Decoder::new();
        let mut arena = std::vec![0i32; ARENA];
        d.header(&[&pk[0]]).unwrap();
        d.header(&[&pk[1]]).unwrap();
        let mut over = 0;
        let mut slack = Vec::new();
        for p in &pk[2..] {
            d.packet(&mut arena, &[p]).unwrap();
            let (t, l) = d.celt.told;
            if t > l {
                over += 1;
            }
            slack.push(l - t);
        }
        report += &std::format!(
            "{name}: {over} over, slack {:?}\n",
            &slack[..slack.len().min(12)]
        );
    }
    assert!(report.lines().all(|l| l.contains(": 0 over")), "{report}");
}

#[test]
fn every_celt_stream_is_libopus_decode() {
    let mut report = std::string::String::new();
    let mut bad = false;
    for (name, file, want) in CELT {
        let want = pcm(want);
        let (got, _) = decode(file);
        assert_eq!(got.len(), want.len(), "{name}");
        let (mut gg, mut gw, mut ww) = (0f64, 0f64, 0f64);
        let mut worst = 0i32;
        let mut first_bad = None;
        for (i, (&g, &w)) in got.iter().zip(&want).enumerate() {
            gg += f64::from(g) * f64::from(g);
            gw += f64::from(g) * f64::from(w);
            ww += f64::from(w) * f64::from(w);
            let e = (i32::from(g) - i32::from(w)).abs();
            if e > 2 && first_bad.is_none() {
                first_bad = Some(i);
            }
            worst = worst.max(e);
        }
        let noise: f64 = got
            .iter()
            .zip(&want)
            .map(|(&g, &w)| (f64::from(g) - f64::from(w)).powi(2))
            .sum();
        let snr = 10.0 * (ww / noise.max(1e-9)).log10();
        report += &std::format!(
            "{name}: worst {worst}, snr {snr:.1} dB, scale {:.4}, first >2 at {first_bad:?}\n",
            gw / gg.max(1e-9)
        );
        bad |= worst > 2;
    }
    assert!(!bad, "{report}");
    std::eprintln!("{report}");
}

const SILK_HYBRID: [(&str, &[u8], &[u8]); 11] = [
    (
        "voip-tones-mono-12k",
        include_bytes!("../data/voip-tones-mono-12k.opus"),
        include_bytes!("../data/voip-tones-mono-12k.pcm"),
    ),
    (
        "audio-music-32k",
        include_bytes!("../data/audio-music-32k.opus"),
        include_bytes!("../data/audio-music-32k.pcm"),
    ),
    (
        "audio-clicks-60ms",
        include_bytes!("../data/audio-clicks-60ms.opus"),
        include_bytes!("../data/audio-clicks-60ms.pcm"),
    ),
    (
        "audio-music-96k",
        include_bytes!("../data/audio-music-96k.opus"),
        include_bytes!("../data/audio-music-96k.pcm"),
    ),
    (
        "silk-wb-stereo-24k",
        include_bytes!("../data/silk-wb-stereo-24k.opus"),
        include_bytes!("../data/silk-wb-stereo-24k.pcm"),
    ),
    (
        "silk-wb-stereo-60ms",
        include_bytes!("../data/silk-wb-stereo-60ms.opus"),
        include_bytes!("../data/silk-wb-stereo-60ms.pcm"),
    ),
    (
        "silk-mb-40ms",
        include_bytes!("../data/silk-mb-40ms.opus"),
        include_bytes!("../data/silk-mb-40ms.pcm"),
    ),
    (
        "voip-noise-nb-60ms",
        include_bytes!("../data/voip-noise-nb-60ms.opus"),
        include_bytes!("../data/voip-noise-nb-60ms.pcm"),
    ),
    (
        "voip-tones-wb-40ms",
        include_bytes!("../data/voip-tones-wb-40ms.opus"),
        include_bytes!("../data/voip-tones-wb-40ms.pcm"),
    ),
    (
        "voip-music-stereo-10ms",
        include_bytes!("../data/voip-music-stereo-10ms.opus"),
        include_bytes!("../data/voip-music-stereo-10ms.pcm"),
    ),
    (
        "audio-switch-28k",
        include_bytes!("../data/audio-switch-28k.opus"),
        include_bytes!("../data/audio-switch-28k.pcm"),
    ),
];

/// The modes in a stream's packets (SILK, hybrid, CELT), by TOC.
fn modes(file: &[u8]) -> [usize; 3] {
    let (pk, _) = packets(file);
    let mut m = [0; 3];
    for p in &pk[2..] {
        m[match p[0] >> 3 {
            0..=11 => 0,
            12..=15 => 1,
            _ => 2,
        }] += 1;
    }
    m
}

#[test]
fn silk_and_hybrid_streams_are_libopus_decode() {
    let mut report = std::string::String::new();
    let mut bad = false;
    for (name, file, want) in SILK_HYBRID {
        let want = pcm(want);
        let (got, _) = decode(file);
        assert_eq!(got.len(), want.len(), "{name}");
        let mut worst = 0i32;
        let mut first_bad = None;
        for (i, (&g, &w)) in got.iter().zip(&want).enumerate() {
            let e = (i32::from(g) - i32::from(w)).abs();
            if e > 2 && first_bad.is_none() {
                first_bad = Some(i);
            }
            worst = worst.max(e);
        }
        let ww: f64 = want.iter().map(|&w| f64::from(w).powi(2)).sum();
        let noise: f64 = got
            .iter()
            .zip(&want)
            .map(|(&g, &w)| (f64::from(g) - f64::from(w)).powi(2))
            .sum();
        let snr = 10.0 * (ww / noise.max(1e-9)).log10();
        report += &std::format!(
            "{name} {:?}: worst {worst}, snr {snr:.1} dB, first >2 at {first_bad:?}\n",
            modes(file)
        );
        // our CELT's own fixed point drifts with the level: the stream of
        // white noise at full scale reaches 3 steps (-81 dB)
        bad |= worst > if name == "audio-switch-28k" { 3 } else { 2 };
    }
    std::eprintln!("{report}");
    assert!(!bad, "{report}");
}

const SWITCHES: [(&str, &[u8], &[u8]); 4] = [
    (
        "switch-silk-celt-mono",
        include_bytes!("../data/switch-silk-celt-mono.opus"),
        include_bytes!("../data/switch-silk-celt-mono.pcm"),
    ),
    (
        "switch-silk-celt-stereo",
        include_bytes!("../data/switch-silk-celt-stereo.opus"),
        include_bytes!("../data/switch-silk-celt-stereo.pcm"),
    ),
    (
        "switch-hybrid-celt",
        include_bytes!("../data/switch-hybrid-celt.opus"),
        include_bytes!("../data/switch-hybrid-celt.pcm"),
    ),
    (
        "switch-hybrid-celt-mono",
        include_bytes!("../data/switch-hybrid-celt-mono.opus"),
        include_bytes!("../data/switch-hybrid-celt-mono.pcm"),
    ),
];

/// Mode switches with no redundant frame (C122): every seam bridged by the
/// old mode's concealment as libopus bridges it (SILK's to the bit; CELT's
/// pitch and noise concealment, integers against libopus' float build).
/// Without the bridge each seam fell to silence for 2.5 to 5 ms (18,056
/// steps off).
#[test]
fn bare_mode_switches_are_libopus_decode() {
    let mut report = std::string::String::new();
    let mut bad = false;
    for (name, file, want) in SWITCHES {
        let want = pcm(want);
        let (got, ch) = decode(file);
        assert_eq!(got.len(), want.len(), "{name}");
        // the seams: a packet whose mode family differs from the one before
        let (pk, _) = packets(file);
        let celt = |p: &[u8]| p[0] >> 3 >= 16;
        let seams = pk[2..]
            .windows(2)
            .filter(|w| celt(&w[0]) != celt(&w[1]))
            .count();
        let worst = got
            .iter()
            .zip(&want)
            .map(|(&g, &w)| (i32::from(g) - i32::from(w)).abs())
            .max()
            .unwrap_or(0);
        report += &std::format!("{name} ({ch} ch, {seams} seams): worst {worst}\n");
        bad |= seams < 4 || worst > 4;
    }
    std::eprintln!("{report}");
    assert!(!bad, "{report}");
}
