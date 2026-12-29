extern crate std;

use super::*;
use std::vec;
use std::vec::Vec;

fn cfg(blocks: u8, mode: Mode, alloc: Alloc, bitpool: u8) -> Config {
    Config {
        blocks,
        mode,
        alloc,
        bitpool,
    }
}

#[test]
fn frame_lengths_are_the_specifications() {
    // A2DP's high quality: joint stereo, 16 blocks, bitpool 53
    assert_eq!(cfg(16, Mode::Joint, Alloc::Loudness, 53).frame_len(), 119);
    // its middle quality: bitpool 35
    assert_eq!(cfg(16, Mode::Joint, Alloc::Loudness, 35).frame_len(), 83);
    assert_eq!(cfg(16, Mode::Stereo, Alloc::Loudness, 53).frame_len(), 118);
    assert_eq!(cfg(16, Mode::Mono, Alloc::Loudness, 31).frame_len(), 70);
    assert_eq!(cfg(8, Mode::Dual, Alloc::Snr, 20).frame_len(), 4 + 8 + 40);
}

#[test]
fn settings_a_frame_cant_carry_are_refused() {
    let mut e = Encoder::new();
    let mut out = [0u8; MAX_FRAME];
    for c in [
        cfg(5, Mode::Mono, Alloc::Snr, 30),
        cfg(16, Mode::Mono, Alloc::Snr, 1),
        cfg(16, Mode::Mono, Alloc::Snr, 129),
        cfg(16, Mode::Joint, Alloc::Snr, 255),
    ] {
        let pcm = vec![0i16; 128 * c.mode.channels()];
        assert_eq!(e.encode(&c, &pcm, &mut out), Err(Error::Settings), "{c:?}");
    }
    let c = cfg(16, Mode::Joint, Alloc::Loudness, 53);
    assert_eq!(e.encode(&c, &[0; 100], &mut out), Err(Error::Size));
    assert_eq!(e.encode(&c, &[0; 256], &mut out[..100]), Err(Error::Size));
}

#[test]
fn a2dps_agreed_bytes_become_settings() {
    assert_eq!(
        Config::from_a2dp(0x21, 0x15, 53),
        Some(cfg(16, Mode::Joint, Alloc::Loudness, 53))
    );
    assert_eq!(
        Config::from_a2dp(0x28, 0x86, 20),
        Some(cfg(4, Mode::Mono, Alloc::Snr, 20))
    );
    // 48 kHz, 4 subbands, two modes at once: none
    assert_eq!(Config::from_a2dp(0x11, 0x15, 53), None);
    assert_eq!(Config::from_a2dp(0x21, 0x19, 53), None);
    assert_eq!(Config::from_a2dp(0x23, 0x15, 53), None);
}

#[test]
fn silence_is_a_frame_of_middle_levels() {
    let mut e = Encoder::new();
    let mut out = [0u8; MAX_FRAME];
    let c = cfg(16, Mode::Joint, Alloc::Loudness, 53);
    let n = e.encode(&c, &[0; 256], &mut out).unwrap();
    assert_eq!(n, 119);
    assert_eq!(&out[..3], &[0x9C, 0xBD, 53]);
    // no joins, every scale factor 0
    assert_eq!(&out[4..13], &[0; 9]);
}

#[test]
fn the_header_crc_is_sbcs() {
    // Recomputed bit by bit here: x^8 + x^4 + x^3 + x^2 + 1 from 0x0F over
    // header bytes 1 and 2, the join bits and the scale factors.
    let mut e = Encoder::new();
    let mut out = [0u8; MAX_FRAME];
    let c = cfg(8, Mode::Stereo, Alloc::Snr, 40);
    let pcm: Vec<i16> = (0..128)
        .map(|i| ((i * 977) % 20000 - 10000) as i16)
        .collect();
    e.encode(&c, &pcm, &mut out).unwrap();
    let mut bits = Vec::new();
    for byte in [out[1], out[2]] {
        bits.extend((0..8).rev().map(|i| (byte >> i) & 1));
    }
    for byte in &out[4..12] {
        bits.extend((0..8).rev().map(|i| (byte >> i) & 1));
    }
    let mut crc = 0x0Fu8;
    for b in bits {
        let top = crc >> 7;
        crc <<= 1;
        if top ^ b == 1 {
            crc ^= 0x1D;
        }
    }
    assert_eq!(out[3], crc);
}

#[test]
fn the_bitpool_may_change_every_frame() {
    let mut e = Encoder::new();
    let mut out = [0u8; MAX_FRAME];
    let pcm: Vec<i16> = (0..256).map(|i| ((i * 37) % 4000) as i16).collect();
    for pool in [53u8, 40, 20, 53, 2] {
        let c = cfg(16, Mode::Joint, Alloc::Loudness, pool);
        let n = e.encode(&c, &pcm, &mut out).unwrap();
        assert_eq!((n, out[2]), (c.frame_len(), pool));
    }
}

#[test]
fn random_input_and_settings_never_panic() {
    let mut s = 0x8BAD_F00D_u32;
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let mut e = Encoder::new();
    let mut out = [0u8; MAX_FRAME];
    for _ in 0..2_000 {
        let mode = [Mode::Mono, Mode::Dual, Mode::Stereo, Mode::Joint][(rnd() % 4) as usize];
        let alloc = if rnd() % 2 == 0 {
            Alloc::Loudness
        } else {
            Alloc::Snr
        };
        let blocks = [4u8, 8, 12, 16][(rnd() % 4) as usize];
        let max = if matches!(mode, Mode::Mono | Mode::Dual) {
            128
        } else {
            250
        };
        let c = cfg(blocks, mode, alloc, (2 + rnd() % (max - 1)) as u8);
        let loud = rnd() % 3;
        let pcm: Vec<i16> = (0..c.samples() * mode.channels())
            .map(|_| match loud {
                0 => rnd() as i16,
                1 => [i16::MIN, i16::MAX][(rnd() % 2) as usize],
                _ => (rnd() % 64) as i16 - 32,
            })
            .collect();
        let n = e.encode(&c, &pcm, &mut out).unwrap();
        assert_eq!(n, c.frame_len());
    }
}

/// Writes test streams for `tools/sbc/check.py` (an independent decoder
/// judges them): `cargo test -p rp-sbc -- --ignored write_streams`.
#[test]
#[ignore = "writes files for tools/sbc/check.py"]
fn write_streams() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/sbc-check");
    std::fs::create_dir_all(&dir).unwrap();
    // Two seconds: a 440 Hz tone left, a sweep right, some noise.
    let n = 44_100 * 2;
    let mut s = 1u32;
    let pcm: Vec<[i16; 2]> = (0..n)
        .map(|i| {
            let t = i as f64 / 44_100.0;
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let noise = f64::from(s % 2001) - 1000.0;
            let l = 12_000.0 * (2.0 * core::f64::consts::PI * 440.0 * t).sin() + noise;
            let f = 100.0 + 9_000.0 * t / 2.0;
            let r = 12_000.0 * (2.0 * core::f64::consts::PI * f * t).sin() + noise;
            [l as i16, r as i16]
        })
        .collect();
    let mut raw = Vec::new();
    for p in &pcm {
        raw.extend_from_slice(&p[0].to_le_bytes());
        raw.extend_from_slice(&p[1].to_le_bytes());
    }
    std::fs::write(dir.join("input.raw"), &raw).unwrap();
    for (name, c) in [
        ("joint-l-53", cfg(16, Mode::Joint, Alloc::Loudness, 53)),
        ("joint-l-35", cfg(16, Mode::Joint, Alloc::Loudness, 35)),
        ("stereo-s-53", cfg(16, Mode::Stereo, Alloc::Snr, 53)),
        ("dual-l-32", cfg(8, Mode::Dual, Alloc::Loudness, 32)),
        ("joint-s-250", cfg(16, Mode::Joint, Alloc::Snr, 250)),
        ("mono-l-31", cfg(12, Mode::Mono, Alloc::Loudness, 31)),
    ] {
        let mut e = Encoder::new();
        let mut out = vec![0u8; MAX_FRAME];
        let mut stream = Vec::new();
        let per = c.samples();
        for chunk in pcm.chunks_exact(per) {
            let frame: Vec<i16> = if c.mode == Mode::Mono {
                chunk.iter().map(|p| p[0]).collect()
            } else {
                chunk.iter().flat_map(|p| [p[0], p[1]]).collect()
            };
            let k = e.encode(&c, &frame, &mut out).unwrap();
            stream.extend_from_slice(&out[..k]);
        }
        std::fs::write(dir.join(format!("{name}.sbc")), &stream).unwrap();
    }
}

/// The song (bta2dp-0007: the A50 played the chime, not the song) encoded
/// as the X51v does, for ffmpeg's decoder to judge: run by hand with
/// `RP_SBC_SONG=<pcm> RP_SBC_OUT=<sbc>`; skipped otherwise.
#[test]
fn song_for_an_outside_decoder() {
    let (Ok(inp), Ok(outp)) = (std::env::var("RP_SBC_SONG"), std::env::var("RP_SBC_OUT")) else {
        return;
    };
    let bitpool: u8 = std::env::var("RP_SBC_BITPOOL")
        .ok()
        .and_then(|b| b.parse().ok())
        .unwrap_or(53);
    let d = std::fs::read(inp).unwrap();
    let pcm: Vec<i16> = d
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    // the A2DP settings' two bytes (rate and mode, blocks bands and
    // allocation), hex, for the PC's comparison of settings at one bitrate
    let byte = |k: &str, d: u8| {
        std::env::var(k)
            .ok()
            .and_then(|v| u8::from_str_radix(&v, 16).ok())
            .unwrap_or(d)
    };
    let cfg = Config::from_a2dp(
        byte("RP_SBC_MODE", 0x21),
        byte("RP_SBC_BLOCKS", 0x16),
        bitpool,
    )
    .unwrap();
    let mut enc = Encoder::new();
    // RP_SBC_JOIN=spec: joint stereo by the specification's test (the
    // default: each frame's measured error)
    enc.join = match std::env::var("RP_SBC_JOIN").as_deref() {
        Ok("spec") => Join::Spec,
        _ => Join::Error,
    };
    let mut out = Vec::new();
    let mut frame = [0u8; MAX_FRAME];
    // RP_SBC_VBR=k: each frame's bitpool from its demand (the loudness
    // bit need its scale factors give), within k of the average, a bit
    // reservoir holding the average at the bitpool asked for
    let vbr: Option<i32> = std::env::var("RP_SBC_VBR")
        .ok()
        .and_then(|v| v.parse().ok());
    let (mut avg_d, mut reservoir) = (0f64, 0f64);
    const OFF: [i32; 8] = [-2, 0, 0, 0, 0, 0, 0, 1];
    for chunk in pcm.chunks_exact(2 * cfg.samples()) {
        // the X51v's level: 30%
        let c: Vec<i16> = chunk
            .iter()
            .map(|&v| (i32::from(v) * 9830 / 32_767) as i16)
            .collect();
        let mut fc = cfg;
        if let Some(k) = vbr {
            let mut probe = enc.clone();
            probe.encode(&cfg, &c, &mut frame).unwrap();
            // scale factors: after the header and the join byte
            let mut d = 0f64;
            for i in 0..16 {
                let b = frame[5 + i / 2];
                let sf = i32::from(if i % 2 == 0 { b >> 4 } else { b & 15 });
                let l = if sf == 0 { -5 } else { sf - OFF[i % 8] };
                let need = if l > 0 { l / 2 } else { l };
                d += f64::from(need.max(0));
            }
            avg_d = if avg_d == 0.0 {
                d.max(1.0)
            } else {
                avg_d * 0.98 + d * 0.02
            };
            let b = f64::from(bitpool);
            let want = b * d / avg_d.max(1.0) + reservoir * 0.05;
            let bp = want
                .round()
                .clamp(b - f64::from(k), b + f64::from(k))
                .clamp(2.0, 53.0);
            reservoir += b - bp;
            fc.bitpool = bp as u8;
        }
        let n = enc.encode(&fc, &c, &mut frame).unwrap();
        out.extend_from_slice(&frame[..n]);
    }
    std::fs::write(outp, out).unwrap();
}

/// A stereo test signal: a tone left, a sweep right, a little noise.
fn signal(n: usize) -> Vec<[i16; 2]> {
    let mut s = 7u32;
    (0..n)
        .map(|i| {
            let t = i as f64 / 44_100.0;
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let noise = f64::from(s % 401) - 200.0;
            let l = 10_000.0 * (2.0 * core::f64::consts::PI * 440.0 * t).sin() + noise;
            let f = 200.0 + 6_000.0 * t;
            let r = 10_000.0 * (2.0 * core::f64::consts::PI * f * t).sin() + noise;
            [l as i16, r as i16]
        })
        .collect()
}

/// `pcm` through the encoder at `c`, as one stream.
fn stream_of(c: &Config, pcm: &[[i16; 2]]) -> Vec<u8> {
    let mut e = Encoder::new();
    let mut out = vec![0u8; MAX_FRAME];
    let mut stream = Vec::new();
    for chunk in pcm.chunks_exact(c.samples()) {
        let frame: Vec<i16> = if c.mode == Mode::Mono {
            chunk.iter().map(|p| p[0]).collect()
        } else {
            chunk.iter().flat_map(|p| [p[0], p[1]]).collect()
        };
        let k = e.encode(c, &frame, &mut out).unwrap();
        stream.extend_from_slice(&out[..k]);
    }
    stream
}

/// A stream decoded whole: interleaved PCM and the frames refused.
fn decode_all(stream: &[u8]) -> (Vec<i16>, usize) {
    let mut d = Decoder::new();
    let mut out = vec![0i16; 16 * SUBBANDS * 2];
    let (mut pcm, mut refused, mut at) = (Vec::new(), 0, 0);
    while at < stream.len() {
        match d.decode(&stream[at..], &mut out) {
            Ok((h, len)) => {
                pcm.extend_from_slice(&out[..h.samples() * h.mode.channels()]);
                at += len;
            }
            Err(_) => {
                refused += 1;
                break;
            }
        }
    }
    (pcm, refused)
}

/// The signal-to-noise ratio of `got` against `want` after the codec's
/// delay (found as the lag with the least error), in dB.
fn snr_db(want: &[i16], got: &[i16], ch: usize) -> f64 {
    let mut best = f64::MAX;
    let mut sig = 0.0;
    for lag in 0..400usize {
        let (mut e, mut s) = (0.0f64, 0.0f64);
        let n = got.len() / ch - lag - 1;
        for i in 1_000..n.min(want.len() / ch) {
            for c in 0..ch {
                let w = f64::from(want[i * ch + c]);
                let g = f64::from(got[(i + lag) * ch + c]);
                e += (w - g) * (w - g);
                s += w * w;
            }
        }
        if e < best {
            best = e;
            sig = s;
        }
    }
    10.0 * (sig / best.max(1.0)).log10()
}

#[test]
fn decoded_frames_rebuild_the_signal_in_every_mode() {
    let pcm = signal(44_100 / 2);
    for (c, min_db) in [
        (cfg(16, Mode::Joint, Alloc::Loudness, 53), 25.0),
        (cfg(16, Mode::Stereo, Alloc::Snr, 53), 25.0),
        (cfg(8, Mode::Dual, Alloc::Loudness, 32), 18.0),
        (cfg(12, Mode::Mono, Alloc::Snr, 31), 18.0),
        (cfg(4, Mode::Joint, Alloc::Snr, 250), 40.0),
    ] {
        let stream = stream_of(&c, &pcm);
        let (got, refused) = decode_all(&stream);
        assert_eq!(refused, 0, "{c:?}");
        let ch = c.mode.channels();
        let want: Vec<i16> = if ch == 1 {
            pcm.iter().map(|p| p[0]).collect()
        } else {
            pcm.iter().flat_map(|p| [p[0], p[1]]).collect()
        };
        let db = snr_db(&want, &got, ch);
        assert!(db >= min_db, "{c:?}: {db:.1} dB");
    }
}

#[test]
fn dequantizing_by_reciprocal_matches_the_division_for_every_level() {
    for nb in 1..=16u32 {
        let levels = (1i64 << nb) - 1;
        for sf in 0..16u32 {
            let shift = sf + 1 + 4;
            let qs: Vec<i64> = if levels < 4096 {
                (0..levels).collect()
            } else {
                (0..levels).step_by(97).chain([levels - 1]).collect()
            };
            for q in qs {
                // the encoder's model of the decoder (quant_error)
                let want = (((2 * q + 1) << shift) + levels / 2) / levels - (1 << shift);
                let got = i64::from(decode::dequant_for_test(q as u32, nb, sf));
                assert!(
                    (got - want).abs() <= 1,
                    "nb {nb} sf {sf} q {q}: {got} {want}"
                );
            }
        }
    }
}

#[test]
fn damaged_frames_are_refused_whole_and_the_filter_kept() {
    let c = cfg(16, Mode::Joint, Alloc::Loudness, 53);
    let stream = stream_of(&c, &signal(c.samples() * 4));
    let len = c.frame_len();
    let mut d = Decoder::new();
    let mut out = vec![0i16; c.samples() * 2];
    // a scale factor's bit flipped: the CRC refuses it
    let mut bad = stream[..len].to_vec();
    bad[6] ^= 0x10;
    assert_eq!(d.decode(&bad, &mut out), Err(DecodeError::Crc));
    // cut short, no sync, a bitpool past the mode's limit, out too short
    assert_eq!(
        d.decode(&stream[..len - 1], &mut out),
        Err(DecodeError::Short)
    );
    assert_eq!(d.decode(&[0u8; 8], &mut out), Err(DecodeError::Header));
    let mut big = stream[..len].to_vec();
    big[2] = 0;
    assert_eq!(d.decode(&big, &mut out), Err(DecodeError::Header));
    let mut small = vec![0i16; 10];
    assert_eq!(d.decode(&stream, &mut small), Err(DecodeError::Size));
    // a refused frame left nothing behind: the same as a fresh decoder
    let mut fresh = Decoder::new();
    let (mut a, mut b) = (out.clone(), out.clone());
    d.decode(&stream, &mut a).unwrap();
    fresh.decode(&stream, &mut b).unwrap();
    assert_eq!(a, b);
}

#[test]
fn random_bytes_never_panic_the_decoder() {
    let mut s = 1u32;
    let mut d = Decoder::new();
    let mut out = vec![0i16; 16 * SUBBANDS * 2];
    for _ in 0..20_000 {
        let mut f = [0u8; 300];
        for b in &mut f {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            *b = s as u8;
        }
        f[0] = 0x9C;
        let n = (s as usize) % 300;
        let _ = d.decode(&f[..n], &mut out);
    }
}

/// An outside stream decoded by ours for comparison with an outside
/// decoder: run by hand with `RP_SBC_IN=<sbc> RP_SBC_PCM=<raw out>`
/// (tools/sbc/decode_check.py); skipped otherwise.
#[test]
fn decode_for_an_outside_check() {
    let (Ok(inp), Ok(outp)) = (std::env::var("RP_SBC_IN"), std::env::var("RP_SBC_PCM")) else {
        return;
    };
    let stream = std::fs::read(inp).unwrap();
    let (pcm, refused) = decode_all(&stream);
    assert_eq!(refused, 0, "a frame refused");
    let raw: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(outp, raw).unwrap();
}

/// The quantiser's error as it was worked out until kit 21: the oracle.
fn quant_error(v: i32, sf: u8, nb: i32) -> i64 {
    if nb == 0 {
        return i64::from(v);
    }
    let levels = (1i64 << nb) - 1;
    let shift = u32::from(sf) + 1 + FRAC;
    let q = (((i64::from(v) + (1 << shift)) * levels) >> (shift + 1)).clamp(0, levels - 1);
    // the decoder: ((2q + 1) / levels - 1) × 2^(sf+1)
    let rec = (((2 * q + 1) << shift) + levels / 2) / levels - (1 << shift);
    i64::from(v) - rec
}

/// The joint-stereo search as it was until kit 21, every sample of every
/// try divided: the oracle.
fn joined_the_long_way(
    sb: &[[[i32; SUBBANDS]; 2]],
    lr: &[[u8; SUBBANDS]; 2],
    ms: &[[u8; SUBBANDS]; 2],
    start: u8,
    cfg: &Config,
) -> u8 {
    let err = |mask: u8| -> i64 {
        let mut scale = *lr;
        for k in 0..SUBBANDS - 1 {
            if mask & (0x80 >> k) != 0 {
                scale[0][k] = ms[0][k];
                scale[1][k] = ms[1][k];
            }
        }
        let mut bits = [[0i32; SUBBANDS]; 2];
        allocate(
            &needs(&scale, 2, cfg.alloc, &OFFSET8),
            2,
            SUBBANDS,
            i32::from(cfg.bitpool),
            &mut bits,
        );
        let mut e = 0i64;
        for b in sb {
            for k in 0..SUBBANDS {
                let (l, r) = (b[0][k], b[1][k]);
                if mask & (0x80 >> k) != 0 {
                    // left = mid + side, right = mid - side: twice the
                    // squared errors of mid and side
                    let em = quant_error((l + r) >> 1, scale[0][k], bits[0][k]);
                    let es = quant_error((l - r) >> 1, scale[1][k], bits[1][k]);
                    e += 2 * (em * em + es * es);
                } else {
                    let el = quant_error(l, scale[0][k], bits[0][k]);
                    let er = quant_error(r, scale[1][k], bits[1][k]);
                    e += el * el + er * er;
                }
            }
        }
        e
    };
    let (mut mask, mut best) = (start, err(start));
    for k in 0..SUBBANDS - 1 {
        let t = mask ^ (0x80 >> k);
        let e = err(t);
        if e < best {
            (mask, best) = (t, e);
        }
    }
    mask
}

#[test]
fn the_noise_by_reciprocal_is_the_division_s_to_the_bit() {
    for sf in 0..16u8 {
        let top = 1i32 << (u32::from(sf) + 1 + FRAC);
        for nb in 0..=16u32 {
            // each value, or 40,000 of them and both ends (past them too:
            // the filter may ring over the largest scale factor)
            let step = (2 * top / 40_000).max(1);
            for v in (-top - 3..=top + 3)
                .step_by(step as usize)
                .chain([top - 1, top])
            {
                let e = quant_error(v, sf, nb as i32);
                assert_eq!(noise([v].into_iter(), sf, nb), e * e, "{v} sf {sf} nb {nb}");
            }
        }
    }
}

/// A frame's scale factors: left and right, then mid and side.
type Scales = ([[u8; SUBBANDS]; 2], [[u8; SUBBANDS]; 2]);

fn scales(sb: &[[[i32; SUBBANDS]; 2]]) -> Scales {
    let of = |at: fn(i32, i32) -> i32| {
        core::array::from_fn(|k| {
            scale_of(sb.iter().map(|b| at(b[0][k], b[1][k]).abs()).max().unwrap())
        })
    };
    (
        [of(|l, _| l), of(|_, r| r)],
        [of(|l, r| (l + r) >> 1), of(|l, r| (l - r) >> 1)],
    )
}

/// Loud, quiet, wide and narrow frames at the bitpools a headset gets: the
/// same choice each time, so the same sound sent.
#[test]
fn the_joint_search_with_its_noise_kept_chooses_as_the_long_way() {
    let mut x = 0x1234_5678u32;
    let mut rnd = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let mut other = 0;
    for n in 0..4_000 {
        let side = rnd() % 5;
        let loud: [u32; SUBBANDS] = core::array::from_fn(|_| rnd() % 20);
        let mut sb = [[[0i32; SUBBANDS]; 2]; 16];
        for b in &mut sb {
            for (k, &l) in loud.iter().enumerate() {
                let m = (rnd() as i32) >> (31 - l);
                b[0][k] = m;
                b[1][k] = m + ((rnd() as i32) >> (31 - (l * side / 4)));
            }
        }
        let (lr, ms) = scales(&sb);
        // (and in turn each bitpool the link's steering stops at, 15 to 28)
        for pool in [2, 14, 20, 28, 35, 53, 15 + (n % 14) as u8] {
            for alloc in [Alloc::Snr, Alloc::Loudness] {
                let c = cfg(16, Mode::Joint, alloc, pool);
                let start = rnd() as u8 & 0xFE;
                let want = joined_the_long_way(&sb, &lr, &ms, start, &c);
                other += u32::from(want != start);
                assert_eq!(best_join(&sb, &lr, &ms, start, &c), want, "{n} pool {pool}");
            }
        }
    }
    assert!(other > 10_000, "the search did choose: {other}");
}

/// What the two cost on this PC, a second of sound of a real spectrum:
/// `cargo test --release -p rp-sbc -- --ignored --nocapture cost`.
#[test]
#[ignore = "a timing, not a check"]
fn cost_of_the_joint_search() {
    let pcm = signal(44_100);
    let mut e = Encoder::new();
    let frames: Vec<_> = pcm
        .as_chunks::<128>()
        .0
        .iter()
        .map(|f| {
            let mut sb = [[[0i32; SUBBANDS]; 2]; 16];
            for (b, eight) in sb.iter_mut().zip(f.as_chunks::<8>().0) {
                for c in 0..2 {
                    b[c] = e.analyse(c, core::array::from_fn(|i| i32::from(eight[i][c])));
                }
            }
            sb
        })
        .collect();
    let c = cfg(16, Mode::Joint, Alloc::Snr, 20);
    for (name, f) in [
        (
            "the long way",
            joined_the_long_way as fn(&_, &_, &_, _, &_) -> u8,
        ),
        ("kept", best_join),
    ] {
        let t = std::time::Instant::now();
        for sb in frames.iter().cycle().take(frames.len() * 20) {
            let s = scales(sb);
            std::hint::black_box(f(&sb[..], &s.0, &s.1, 0, &c));
        }
        println!(
            "{name}: {} us a second of sound",
            t.elapsed().as_micros() / 20
        );
    }
}
