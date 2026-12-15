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
