use super::*;
use std::boxed::Box;
use std::vec::Vec;

/// The standard's IMDCT, directly in f64: x[n] = 2/N sum X[k] cos(2 pi / N
/// (n + n0)(k + 1/2)), n0 = (N/2 + 1)/2.
fn direct(spec: &[f64]) -> Vec<f64> {
    let n2 = spec.len();
    let n = 2 * n2;
    let n0 = (n2 as f64 + 1.0) / 2.0;
    (0..n)
        .map(|i| {
            let mut s = 0.0;
            for (k, &x) in spec.iter().enumerate() {
                s += x
                    * (2.0 * core::f64::consts::PI / n as f64 * (i as f64 + n0) * (k as f64 + 0.5))
                        .cos();
            }
            s * 2.0 / n as f64
        })
        .collect()
}

fn noise(n: usize, seed: &mut u32, amp: i32) -> Vec<i32> {
    (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((*seed as i32) >> 8) % amp
        })
        .collect()
}

/// The fixed-point IMDCT is the standard's, long and short, to 1e-5 of
/// its peak (-100 dB, under 16-bit's -96 dB floor: the FFT's nine halvings
/// are what it costs).
#[test]
fn the_imdct_is_the_standard_s() {
    let mut seed = 7;
    for long in [true, false] {
        let n2 = if long { 1024 } else { 128 };
        let spec = noise(n2, &mut seed, 1 << 26);
        let mut work = [0i32; 3 * FRAME];
        let mut tables = [0i32; TABLES];
        make_tables(&mut tables);
        let got = imdct(&spec, &mut work, &tables, long, 0).to_vec();
        let want = direct(&spec.iter().map(|&v| f64::from(v)).collect::<Vec<_>>());
        let peak = want.iter().fold(0f64, |m, v| m.max(v.abs()));
        let mut worst = 0f64;
        for (g, w) in got.iter().zip(&want) {
            worst = worst.max((f64::from(*g) / 256.0 - w).abs());
        }
        assert!(worst < peak * 1e-5, "long {long}: off by {worst} of {peak}");
    }
}

/// MP4's AudioSpecificConfig: LC at 44.1 kHz stereo, HE-AAC's core, and
/// the refused.
#[test]
fn configs_are_read_and_the_refused_refused() {
    // LC, 44.1 kHz (index 4), stereo: 00010 0100 0010 000
    assert_eq!(
        config(&[0x12, 0x10]),
        Some(Config {
            rate_index: 4,
            rate: 44_100,
            channels: 2,
            sbr: false
        })
    );
    // HE-AAC: type 5, 22.05 kHz core, stereo, extension 44.1 kHz, then LC
    // 00101 0111 0010 0100 00010 000
    let he = config(&[0x2B, 0x92, 0x08, 0x00]).unwrap();
    assert_eq!((he.rate, he.channels, he.sbr), (22_050, 2, true));
    assert_eq!((he.out_rate(), he.frame_len()), (44_100, 2048));
    // LC 22.05 kHz stereo, then the backward-compatible signal: sync 0x2b7,
    // type 5, SBR present, extension 44.1 kHz
    // 00010 0111 0010 000 | 01010110111 00101 1 0100 000
    let sync = config(&[0x13, 0x90, 0x56, 0xE5, 0xA0]).unwrap();
    assert_eq!(
        (sync.rate, sync.sbr, sync.out_rate()),
        (22_050, true, 44_100)
    );
    // the same with SBR's flag clear: plain LC
    let off = config(&[0x13, 0x90, 0x56, 0xE5, 0x20]).unwrap();
    assert_eq!((off.rate, off.sbr, off.out_rate()), (22_050, false, 22_050));
    // a config cut inside the signal is the LC before it
    assert_eq!(config(&[0x13, 0x90, 0x56]).map(|c| c.sbr), Some(false));
    // Main profile (type 1), 5.1 channels, 960-sample frames: refused
    assert_eq!(config(&[0x0A, 0x10]), None);
    assert_eq!(config(&[0x11, 0xB0]), None);
    assert_eq!(config(&[0x12, 0x14]), None);
}

/// Every ADTS frame of `file` decoded: the samples interleaved, and the
/// config.
fn decode_adts(file: &[u8]) -> (Vec<i16>, Config) {
    let mut d = Box::new(Decoder::new());
    let mut arena = vec![0i32; ARENA];
    let mut at = 0;
    let mut out = Vec::new();
    let mut cfg = None;
    while let Some((c, head, len)) = adts(&file[at..]) {
        if cfg.is_none() {
            d.start(c);
            cfg = Some(c);
        }
        d.frame(&mut arena, &file[at + head..at + len])
            .unwrap_or_else(|e| panic!("frame at {at}: {e:?}"));
        for i in 0..d.config().frame_len() {
            for c in 0..usize::from(c.channels) {
                out.push(d.samples(c)[i]);
            }
        }
        at += len;
    }
    assert_eq!(at, file.len(), "the stream read to its end");
    (out, cfg.expect("a frame"))
}

fn pcm(b: &[u8]) -> Vec<i16> {
    b.as_chunks::<2>()
        .0
        .iter()
        .map(|p| i16::from_le_bytes(*p))
        .collect()
}

/// Ours against FFmpeg's decode: the whole frames' offset that lines them
/// up, and the largest difference there (in 16-bit steps) and the
/// reference's peak.
fn against(name: &str, ours: &[i16], theirs: &[i16], ch: usize) -> (i64, i32, i32) {
    let mut best = (i64::MAX, 0i64);
    for frames in -2i64..=2 {
        let off = frames * FRAME as i64 * ch as i64;
        let mut err = 0i64;
        let mut n = 0;
        for (i, &t) in theirs.iter().enumerate() {
            let j = i as i64 + off;
            if j < 0 || j >= ours.len() as i64 {
                continue;
            }
            err += (i64::from(ours[j as usize]) - i64::from(t)).abs();
            n += 1;
        }
        if n > theirs.len() / 2 && err < best.0 {
            best = (err, off);
        }
    }
    let off = best.1;
    let mut worst = 0;
    let mut peak = 0;
    for (i, &t) in theirs.iter().enumerate() {
        let j = i as i64 + off;
        if j < 0 || j >= ours.len() as i64 {
            continue;
        }
        worst = worst.max((i32::from(ours[j as usize]) - i32::from(t)).abs());
        peak = peak.max(i32::from(t).abs());
    }
    std::eprintln!("{name}: offset {off}, worst {worst} of peak {peak}");
    (off, worst, peak)
}

macro_rules! fixture {
    ($n:literal) => {
        (
            $n,
            &include_bytes!(concat!("../data/", $n, ".aac"))[..],
            &include_bytes!(concat!("../data/", $n, ".pcm"))[..],
        )
    };
}

/// Ours is FFmpeg's decode sample for sample (a 16-bit step of rounding
/// at most) on every tool and every rate: M/S, intensity stereo, short
/// windows and TNS, each band layout from 8 to 96 kHz, and noise
/// substitution (our generator FFmpeg's LCG from its seed, so even the
/// noise compares; the standard leaves the generator free).
#[test]
fn every_stream_is_ffmpeg_s_decode() {
    for (name, aac, want) in [
        fixture!("stereo44"),
        fixture!("intensity44"),
        fixture!("noise44"),
        fixture!("pairnoise44"),
        fixture!("transient48"),
        fixture!("rate8"),
        fixture!("rate16"),
        fixture!("rate22"),
        fixture!("rate32"),
        fixture!("rate64"),
        fixture!("rate96"),
        fixture!("mf44"),
    ] {
        let (ours, cfg) = decode_adts(aac);
        if let Ok(dir) = std::env::var("RP_AAC_DUMP") {
            let bytes: Vec<u8> = ours.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(format!("{dir}/{name}.ours.pcm"), bytes).unwrap();
        }
        let (_, worst, peak) = against(name, &ours, &pcm(want), usize::from(cfg.channels));
        assert!(peak > 1000, "{name}: the reference is silent");
        assert!(worst <= 1, "{name}: {worst} steps from FFmpeg's");
    }
}

/// HE-AAC (C120): Windows' encoder's streams, their SBR implicit in ADTS,
/// decoded at twice the core's rate as FFmpeg decodes them: one 16-bit step
/// (its gains and noise in floating point, ours in integers) past the first
/// frame. The first frame, where the encoder's sound starts from silence,
/// is within 16 (C124: the same frames decoded from a later start, and
/// every transient grid past it, are within one step).
#[test]
fn he_aac_is_ffmpeg_s_decode() {
    for (name, aac, want) in [
        fixture!("he44"),
        fixture!("he44lo"),
        fixture!("he48"),
        fixture!("he44tr"),
        fixture!("he48click"),
    ] {
        let (ours, cfg) = decode_adts(aac);
        if let Ok(dir) = std::env::var("RP_AAC_DUMP") {
            let bytes: Vec<u8> = ours.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(format!("{dir}/{name}.ours.pcm"), bytes).unwrap();
        }
        assert!(cfg.rate <= 24_000, "{name}: the core's rate");
        let (_, worst, peak) = against(name, &ours, &pcm(want), usize::from(cfg.channels));
        assert!(peak > 1000, "{name}: the reference is silent");
        assert!(worst <= 16, "{name}: {worst} steps from FFmpeg's");
        let want = pcm(want);
        let first = 2048 * usize::from(cfg.channels);
        let past = ours[first..]
            .iter()
            .zip(&want[first..])
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
            .max()
            .unwrap_or(0);
        assert!(
            past <= 1,
            "{name}: {past} steps from FFmpeg's past the first frame"
        );
    }
}

/// Noise substitution: each frame's energy is FFmpeg's within a decibel
/// (the noise itself is random by design).
#[test]
fn substituted_noise_has_its_energy() {
    let (name, aac, want) = fixture!("noise44");
    let (ours, _) = decode_adts(aac);
    let theirs = pcm(want);
    let (off, _, _) = against(name, &ours, &theirs, 1);
    let energy = |s: &[i16]| s.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>();
    let mut checked = 0;
    for f in 1..theirs.len() / FRAME - 1 {
        let t = &theirs[f * FRAME..(f + 1) * FRAME];
        let j = f as i64 * FRAME as i64 + off;
        if j < 0 || j as usize + FRAME > ours.len() {
            continue;
        }
        let o = &ours[j as usize..j as usize + FRAME];
        let db = 10.0 * (energy(o) / energy(t)).log10();
        assert!(db.abs() < 1.0, "frame {f}: {db:.2} dB from FFmpeg's");
        checked += 1;
    }
    assert!(checked > 5);
}

/// The standard's paired noise: a right noise band under M/S beside a left
/// noise band is the left's noise (FFmpeg's encoder never makes one, so
/// the rule is proven here by hand), at its own energy; without M/S, its
/// own noise.
#[test]
fn paired_noise_repeats_the_left_s() {
    let mut d = Box::new(Decoder::new());
    d.start(Config {
        rate_index: 4,
        rate: 44_100,
        channels: 2,
        sbr: false,
    });
    for (c, ch) in d.ch.iter_mut().enumerate() {
        let ics = &mut ch.ics;
        ics.seq = ONLY_LONG;
        ics.max_sfb = 40;
        ics.groups = 1;
        ics.group_len = [1, 0, 0, 0, 0, 0, 0, 0];
        ics.cb[0] = [0; BANDS];
        ics.cb[0][30] = NOISE_HCB;
        ics.sf[0][30] = 60 + 4 * c as i16;
        ch.exp = 0;
    }
    let mut arena = vec![0i32; ARENA];
    let edges = Edges::of(4, false);
    let (lo, hi) = (edges.edge(30), edges.edge(31));
    for ms in [true, false] {
        d.ms[0][30] = ms;
        let mut w = Work::of(&mut arena);
        d.noise(&mut w, 0, None);
        d.noise(&mut w, 1, Some(true));
        let (l, r) = (&w.spec[0][lo..hi], &w.spec[1][lo..hi]);
        let norm = |s: &[i32]| s.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>().sqrt();
        // the norm 2^(nrg/4): the right's 4 steps up, twice the left's
        assert!((norm(r) / norm(l) - 2.0).abs() < 0.01, "ms {ms}");
        assert!(
            (norm(l) / 2f64.powf(15.0) - 1.0).abs() < 0.01,
            "ms {ms}: {}",
            norm(l)
        );
        let same = l
            .iter()
            .zip(r)
            .all(|(a, b)| (i64::from(*a) * 2 - i64::from(*b)).abs() <= 2);
        assert_eq!(
            same, ms,
            "ms {ms}: the right repeats the left's noise only under M/S"
        );
    }
}

/// A broken, truncated or random frame never panics (a parser on an
/// internet-connected device): it is refused or broken, its samples
/// silence, and the next good frame decodes.
#[test]
fn broken_frames_never_panic() {
    let (_, aac, _) = fixture!("transient48");
    let mut d = Box::new(Decoder::new());
    let mut arena = vec![0i32; ARENA];
    let (c, head, len) = adts(aac).unwrap();
    d.start(c);
    let good = &aac[head..len];
    let mut seed = 99u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed
    };
    for round in 0..4000 {
        let mut f = good.to_vec();
        match round % 4 {
            0 => f.truncate(next() as usize % f.len()),
            1 => {
                for _ in 0..1 + next() % 8 {
                    let k = next() as usize % f.len();
                    f[k] ^= 1 << (next() % 8);
                }
            }
            2 => f.iter_mut().for_each(|b| *b = next() as u8),
            _ => f = (0..next() % 2000).map(|_| next() as u8).collect(),
        }
        if d.frame(&mut arena, &f).is_err() {
            assert!(d.samples(0).iter().all(|&s| s == 0));
        }
    }
    d.reset();
    assert_eq!(d.frame(&mut arena, good), Ok(()));
    // HE-AAC: SBR's payloads damaged with the core's, every frame of a
    // stream in turn; a payload that reads past its bytes turns SBR off
    // until its next header, as FFmpeg's decoder does
    let (_, he, _) = fixture!("he44lo");
    let (c, _, _) = adts(he).unwrap();
    let mut frames = Vec::new();
    let mut at = 0;
    while let Some((_, head, len)) = adts(&he[at..]) {
        frames.push(&he[at + head..at + len]);
        at += len;
    }
    let mut hd = Box::new(Decoder::new());
    hd.start(c);
    for round in 0..4000 {
        let good = frames[round % frames.len()];
        let mut f = good.to_vec();
        match round % 3 {
            0 => f.truncate(next() as usize % f.len()),
            1 => {
                for _ in 0..1 + next() % 8 {
                    let k = next() as usize % f.len();
                    f[k] ^= 1 << (next() % 8);
                }
            }
            _ => {
                // the tail, where the fill element and its SBR payload sit
                let from = f.len() / 2 + next() as usize % (f.len() / 2);
                f[from..].iter_mut().for_each(|b| *b = next() as u8);
            }
        }
        if hd.frame(&mut arena, &f).is_err() {
            assert!(hd.samples(0).iter().all(|&s| s == 0));
        }
        assert!(hd.samples(0).len() <= 2048);
    }
    // and the stream decodes as FFmpeg's again after a seek
    hd.reset();
    for f in &frames {
        assert_eq!(hd.frame(&mut arena, f), Ok(()));
    }
    let mut stereo = Box::new(Decoder::new());
    let (_, sa, _) = fixture!("intensity44");
    let (c, head, len) = adts(sa).unwrap();
    stereo.start(c);
    for round in 0..2000 {
        let mut f = sa[head..len].to_vec();
        let k = round % f.len();
        f[k] ^= 0x5A;
        let _ = stereo.frame(&mut arena, &f);
    }
    // ADTS and the config read from anything
    for n in 0..3000 {
        let b: Vec<u8> = (0..n % 12).map(|_| next() as u8).collect();
        let _ = adts(&b);
        let _ = config(&b);
    }
}

/// A box by its path from the file's top, as (body, its place in the file).
fn find_box<'a>(file: &'a [u8], path: &[&[u8; 4]]) -> Option<(&'a [u8], usize)> {
    let (mut b, mut base) = (file, 0);
    for (depth, want) in path.iter().enumerate() {
        let mut at = 0;
        loop {
            let (size, kind, h) = mp4::header(&b[at..])?;
            let size = if size == 0 {
                b.len() - at
            } else {
                size as usize
            };
            if &kind == *want {
                let body = &b[at + h..at + size];
                if depth + 1 == path.len() {
                    return Some((body, base + at + h));
                }
                base += at + h;
                b = body;
                break;
            }
            at += size;
        }
    }
    None
}

/// An M4A's track read by its boxes (moov first, as iTunes writes, and
/// after mdat, as FFmpeg does) gives the ADTS stream's samples: the
/// config from `esds`, the sizes, chunks and offsets from the sample
/// table, the priming from the edit list.
#[test]
fn an_m4a_s_boxes_give_its_samples() {
    let adts_file = include_bytes!("../data/stereo44.aac");
    let (want, _) = decode_adts(adts_file);
    for file in [
        &include_bytes!("../data/stereo44-fast.m4a")[..],
        &include_bytes!("../data/stereo44-late.m4a")[..],
    ] {
        let stbl: [&[u8; 4]; 5] = [b"moov", b"trak", b"mdia", b"minf", b"stbl"];
        let at = |leaf: &[u8; 4]| {
            let mut p = stbl.to_vec();
            p.push(leaf);
            find_box(file, &p).unwrap()
        };
        let cfg = mp4::sample_entry(at(b"stsd").0).expect("an AAC entry");
        assert_eq!(
            cfg,
            Config {
                rate_index: 4,
                rate: 44_100,
                channels: 2,
                sbr: false
            }
        );
        let (hdlr, _) = find_box(file, &[b"moov", b"trak", b"mdia", b"hdlr"]).unwrap();
        assert_eq!(&mp4::handler(hdlr).unwrap(), b"soun");
        let (mdhd, _) = find_box(file, &[b"moov", b"trak", b"mdia", b"mdhd"]).unwrap();
        let (scale, dur) = mp4::time_header(mdhd).unwrap();
        assert_eq!(scale, 44_100);
        let (elst, _) = find_box(file, &[b"moov", b"trak", b"edts", b"elst"]).unwrap();
        // copied from ADTS, the priming is unknown to the muxer: 0
        let (_, prime) = mp4::edit(elst).unwrap();
        assert_eq!(prime, 0);
        let (stsz, _) = at(b"stsz");
        let (fixed, count, e) = mp4::sizes(stsz).unwrap();
        assert_eq!(fixed, 0);
        let (stco, _) = at(b"stco");
        let (chunks, ce) = mp4::table(stco).unwrap();
        let (stsc, _) = at(b"stsc");
        let (runs, se) = mp4::table(stsc).unwrap();
        assert!(chunks >= 1 && runs >= 1);
        let be =
            |b: &[u8], k: usize| u32::from_be_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]) as usize;
        // every sample by its chunk's offset and the sizes before it
        let mut d = Box::new(Decoder::new());
        let mut arena = vec![0i32; ARENA];
        d.start(cfg);
        let mut out = Vec::new();
        let (mut i, mut run) = (0usize, 0usize);
        for c in 0..chunks as usize {
            while run + 1 < runs as usize && be(stsc, se + (run + 1) * 12) - 1 <= c {
                run += 1;
            }
            let per = be(stsc, se + run * 12 + 4);
            let mut off = be(stco, ce + c * 4);
            for _ in 0..per {
                let n = be(stsz, e + i * 4);
                d.frame(&mut arena, &file[off..off + n]).unwrap();
                for k in 0..FRAME {
                    out.push(d.samples(0)[k]);
                    out.push(d.samples(1)[k]);
                }
                off += n;
                i += 1;
            }
        }
        assert_eq!(i, count as usize);
        assert_eq!(out, want);
        assert!(dur <= u64::from(count) * 1024 && dur + 1024 > u64::from(count - 1) * 1024);
    }
}

/// Boxes cut short or lying about their lengths are refused, never read
/// past.
#[test]
fn broken_boxes_are_refused() {
    let file = include_bytes!("../data/stereo44-fast.m4a");
    let (stsd, _) = find_box(
        file,
        &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"],
    )
    .unwrap();
    for n in 0..stsd.len() {
        let _ = mp4::sample_entry(&stsd[..n]);
    }
    let mut bad = stsd.to_vec();
    for k in 0..bad.len() {
        let keep = bad[k];
        for v in [0, 0xFF, 0x80, 1] {
            bad[k] = v;
            let _ = mp4::sample_entry(&bad);
        }
        bad[k] = keep;
    }
    assert!(mp4::header(&[0, 0, 0, 4, b'f', b'r', b'e', b'e']).is_none());
    assert!(mp4::header(&[0, 0, 0, 1, b'm', b'd', b'a', b't', 0, 0, 0, 0, 0, 0, 0, 3]).is_none());
    for n in 0..40 {
        let _ = mp4::edit(&[1; 40][..n]);
        let _ = mp4::time_header(&[1; 40][..n]);
    }
}

/// The meters' slices: a tone lights its own slice near the top of
/// MP3's scale (2^21 for full scale) and the far ones stay dark.
#[test]
fn the_bands_read_the_spectrum() {
    // rate22's tone: 1,102 Hz at 22.05 kHz (peak ~4,800 of 32,767), in
    // the third slice of 32 (each 345 Hz)
    let file = include_bytes!("../data/rate22.aac");
    let mut d = Box::new(Decoder::new());
    let mut arena = vec![0i32; ARENA];
    let (c, head, len) = adts(file).unwrap();
    d.start(c);
    let mut at = 0;
    let mut frames = 0;
    while let Some((_, head, len)) = adts(&file[at..]) {
        d.frame(&mut arena, &file[at + head..at + len]).unwrap();
        at += len;
        frames += 1;
        if frames == 4 {
            break;
        }
    }
    let _ = (head, len);
    let b = d.bands();
    let top = (0..32).max_by_key(|&k| b[k]).unwrap();
    assert_eq!(top, 3, "{b:?}");
    // a 4,800 peak is -17 dB: about 2^21 / 7
    assert!(b[3] > 1 << 17 && b[3] < 1 << 20, "{}", b[3]);
    // the far slices at the encoder's floor, -48 dB under the tone
    assert!(b[20] < b[3] / 100, "{b:?}");
}

/// Plain samples' meter slices: a full-scale 2,756 Hz tone (slice 4 of
/// 32 at 44.1 kHz) reads near MP3's 2^21 there and little elsewhere;
/// silence reads 0.
#[test]
fn plain_samples_meter_like_mp3() {
    let tone: Vec<i16> = (0..1152)
        .map(|n| {
            (32_000.0 * (2.0 * core::f64::consts::PI * 2756.25 * n as f64 / 44_100.0).sin()) as i16
        })
        .collect();
    let b = meter_bands(&[&tone, &tone]);
    let top = (0..32).max_by_key(|&k| b[k]).unwrap();
    assert_eq!(top, 4, "{b:?}");
    assert!(b[4] > 1 << 20 && b[4] < 1 << 22, "{}", b[4]);
    assert!(b[12] < b[4] / 100, "{b:?}");
    assert_eq!(meter_bands(&[&[0i16; 1152][..]]), [0; 32]);
    assert_eq!(meter_bands(&[&[0i16; 10][..]]), [0; 32], "too short: none");
}

/// HE-AAC in MP4: the encoder's own config with the explicit signal (object
/// type 5), its packets walked from the sample tables, decoded as the same
/// encoder's ADTS frames are.
#[test]
fn an_he_m4a_plays_as_its_adts_twin() {
    let file = include_bytes!("../data/he44.m4a");
    let (want, _) = decode_adts(include_bytes!("../data/he44.aac"));
    let stbl: [&[u8; 4]; 5] = [b"moov", b"trak", b"mdia", b"minf", b"stbl"];
    let at = |leaf: &[u8; 4]| {
        let mut p = stbl.to_vec();
        p.push(leaf);
        find_box(file, &p).unwrap()
    };
    let cfg = mp4::sample_entry(at(b"stsd").0).expect("an AAC entry");
    assert!(cfg.sbr, "the explicit signal");
    assert_eq!(
        (cfg.rate, cfg.out_rate(), cfg.channels),
        (22_050, 44_100, 2)
    );
    let (stsz, _) = at(b"stsz");
    let (_, count, e) = mp4::sizes(stsz).unwrap();
    let (stco, _) = at(b"stco");
    let (chunks, ce) = mp4::table(stco).unwrap();
    let (stsc, _) = at(b"stsc");
    let (runs, se) = mp4::table(stsc).unwrap();
    let be = |b: &[u8], k: usize| u32::from_be_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]) as usize;
    let mut d = Box::new(Decoder::new());
    let mut arena = vec![0i32; ARENA];
    d.start(cfg);
    let mut out = Vec::new();
    let (mut i, mut run) = (0usize, 0usize);
    for c in 0..chunks as usize {
        while run + 1 < runs as usize && be(stsc, se + (run + 1) * 12) - 1 <= c {
            run += 1;
        }
        let mut off = be(stco, ce + c * 4);
        for _ in 0..be(stsc, se + run * 12 + 4) {
            let n = be(stsz, e + i * 4);
            d.frame(&mut arena, &file[off..off + n]).unwrap();
            assert_eq!(d.samples(0).len(), 2048);
            for k in 0..2048 {
                out.push(d.samples(0)[k]);
                out.push(d.samples(1)[k]);
            }
            off += n;
            i += 1;
        }
    }
    assert_eq!(i, count as usize);
    assert_eq!(out, want);
}
