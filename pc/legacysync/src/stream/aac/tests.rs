use super::*;

/// A tone of `hz` at `rate`, stereo, `secs` long.
fn tone(hz: f64, rate: u32, secs: f64) -> Vec<i16> {
    let n = (f64::from(rate) * secs) as usize;
    (0..n)
        .flat_map(|i| {
            let v = (10_000.0
                * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(rate)).sin())
                as i16;
            [v, v]
        })
        .collect()
}

#[test]
fn a_tone_streams_as_adts_frames_lib_aac_plays_back() {
    let pcm = tone(1_000.0, 44_100, 2.0);
    let mut enc = match AacStream::new(44_100, 2, 128) {
        Ok(e) => e,
        Err(e) if e.contains("isn't on this PC") => return, // an N edition
        Err(e) => panic!("{e}"),
    };
    let mut frames = Vec::new();
    // fed in 10 ms pieces, as the capture hands them
    for chunk in pcm.chunks(2 * 441) {
        enc.push(chunk, &mut frames).unwrap();
    }
    enc.finish(&mut frames).unwrap();
    // every frame whole, and about one a 1,024 samples
    assert!((84..=90).contains(&frames.len()), "{} frames", frames.len());
    let mut d = Box::new(rp_aac::Decoder::new());
    let mut arena = vec![0i32; rp_aac::ARENA];
    let mut out: Vec<i16> = Vec::new();
    let mut bytes = 0;
    for (k, f) in frames.iter().enumerate() {
        let (c, head, len) = rp_aac::adts(f).unwrap_or_else(|| panic!("frame {k} isn't ADTS"));
        assert_eq!(len, f.len());
        if k == 0 {
            d.start(c);
        }
        d.frame(&mut arena, &f[head..])
            .unwrap_or_else(|e| panic!("frame {k}: {e:?}"));
        out.extend_from_slice(&d.samples(0)[..1024]);
        bytes += f.len();
    }
    // the bit rate asked for (within a tenth)
    let kbps = bytes as f64 * 8.0 / (frames.len() as f64 * 1024.0 / 44_100.0) / 1000.0;
    assert!((115.0..=141.0).contains(&kbps), "{kbps:.0} kbit/s");
    // the tone back: its level and its pitch (zero crossings) in the middle
    let mid = &out[out.len() / 4..out.len() * 3 / 4];
    let rms = (mid.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / mid.len() as f64).sqrt();
    assert!((6_000.0..8_500.0).contains(&rms), "rms {rms:.0}");
    let crossings = mid.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    let hz = crossings as f64 / 2.0 / (mid.len() as f64 / 44_100.0);
    assert!((hz - 1_000.0).abs() < 10.0, "{hz:.1} Hz");
}

#[test]
fn settings_the_encoder_lacks_are_refused_plainly() {
    assert!(AacStream::new(32_000, 2, 128).is_err());
    assert!(AacStream::new(44_100, 2, 256).is_err());
    assert!(AacStream::new(44_100, 6, 128).is_err());
}

/// A song's stretch through the stream's chain, measured (R873, the owner
/// 2026-12-18: Spotify "sounds bad" on the speaker too): `AAC_SRC` raw
/// 48 kHz stereo s16le in, Windows' encoder at `AAC_KBPS`, our decoder
/// out to `AAC_SRC.ours.raw` and the ADTS to `AAC_SRC.aac` (for FFmpeg's
/// decode beside it). Run by hand: `cargo test -p rp-legacysync
/// song_through_the_chain -- --ignored --nocapture`.
#[test]
#[ignore = "a song by hand"]
fn song_through_the_chain() {
    let Ok(path) = std::env::var("AAC_SRC") else {
        return;
    };
    let kbps: u32 = std::env::var("AAC_KBPS")
        .ok()
        .and_then(|k| k.parse().ok())
        .unwrap_or(160);
    let raw = std::fs::read(&path).unwrap();
    let pcm: Vec<i16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    let mut enc = AacStream::new(48_000, 2, kbps).unwrap();
    let mut frames = Vec::new();
    for chunk in pcm.chunks(2 * 480) {
        enc.push(chunk, &mut frames).unwrap();
    }
    enc.finish(&mut frames).unwrap();
    let mut d = Box::new(rp_aac::Decoder::new());
    let mut arena = vec![0i32; rp_aac::ARENA];
    let (mut out, mut adts) = (Vec::new(), Vec::new());
    for (k, f) in frames.iter().enumerate() {
        adts.extend_from_slice(f);
        let (c, head, _) = rp_aac::adts(f).unwrap();
        if k == 0 {
            d.start(c);
        }
        d.frame(&mut arena, &f[head..]).unwrap();
        let (l, r) = (d.samples(0), d.samples(1));
        for i in 0..1024 {
            out.extend_from_slice(&l[i].to_le_bytes());
            out.extend_from_slice(&r[i].to_le_bytes());
        }
    }
    std::fs::write(format!("{path}.aac"), &adts).unwrap();
    std::fs::write(format!("{path}.ours.raw"), &out).unwrap();
    println!(
        "{} frames, {kbps} kbit/s asked, {:.0} sent",
        frames.len(),
        adts.len() as f64 * 8.0 / (frames.len() as f64 * 1024.0 / 48_000.0) / 1000.0
    );
}

/// R873's measurement: the encoder's first frames' sizes against the
/// stream's average (the X51v had guessed the stream's rate from its
/// first frame).
#[test]
#[ignore = "a measurement: cargo test -p rp-legacysync first_frames -- --ignored --nocapture"]
fn first_frames_against_the_average() {
    let mut enc = AacStream::new(48_000, 2, 160).unwrap();
    let mut frames = Vec::new();
    // a song's start: a quarter second of silence, then music-like sound
    let mut pcm = vec![0i16; 2 * 12_000];
    let mut x: u32 = 1;
    for i in 0..(48_000 * 4) {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let tone =
            ((i as f64 * 440.0 * 2.0 * core::f64::consts::PI / 48_000.0).sin() * 6000.0) as i32;
        let v = (tone + ((x >> 16) as i32 % 2000) - 1000) as i16;
        pcm.push(v);
        pcm.push(v);
    }
    for c in pcm.chunks(4800) {
        enc.push(c, &mut frames).unwrap();
    }
    let sizes: Vec<usize> = frames.iter().map(Vec::len).collect();
    let avg = sizes.iter().sum::<usize>() as f64 / sizes.len() as f64;
    println!(
        "{} frames, first 16 {:?}, average {avg:.0} bytes",
        sizes.len(),
        &sizes[..16.min(sizes.len())]
    );
}
