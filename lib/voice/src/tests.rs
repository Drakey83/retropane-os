use super::ima::{Channel, Encoder, Reader, encode_standard, samples_per_block};
use super::*;

/// A voice-like test signal at `rate`: two tones and a sweep, with steps.
fn signal(n: usize, rate: f64) -> Vec<i16> {
    (0..n)
        .map(|k| {
            let t = k as f64 / rate;
            let a = (2.0 * core::f64::consts::PI * 220.0 * t).sin() * 9000.0;
            let b = (2.0 * core::f64::consts::PI * (500.0 + 3000.0 * t) * t).sin() * 6000.0;
            let step = if (k / 700) % 2 == 0 { 3000.0 } else { -3000.0 };
            (a + b + step) as i16
        })
        .collect()
}

fn snr(want: &[i16], got: &[i16]) -> f64 {
    let (mut s, mut e) = (0f64, 0f64);
    for (&w, &g) in want.iter().zip(got) {
        s += f64::from(w) * f64::from(w);
        e += (f64::from(w) - f64::from(g)).powi(2);
    }
    10.0 * (s / e.max(1.0)).log10()
}

fn decode_mono(blocks: &[u8]) -> Vec<i16> {
    let mut got = Vec::new();
    let mut r = Reader::default();
    for b in blocks.chunks(BLOCK) {
        r.start();
        let mut out = [0i16; SAMPLES];
        let n = r.piece(b, 1, &mut [&mut out[..]], SAMPLES);
        assert_eq!(n, SAMPLES);
        got.extend_from_slice(&out[..n]);
    }
    got
}

#[test]
fn the_block_sizes_are_the_format_s() {
    assert_eq!(SAMPLES, 1017);
    assert_eq!(samples_per_block(1024, 2), 1017);
    assert_eq!(samples_per_block(2048, 1), 4089);
    assert_eq!(samples_per_block(256, 1), 505);
    // sizes the format can't have
    assert_eq!(samples_per_block(4, 1), 0);
    assert_eq!(samples_per_block(514, 2), 0);
    assert_eq!(samples_per_block(512, 3), 0);
}

#[test]
fn the_beam_beats_the_standard_encoder() {
    let pcm = signal(SAMPLES * 22, 22_050.0);
    let mut enc = Encoder::new();
    let mut blocks = Vec::new();
    for part in pcm.chunks(SAMPLES) {
        let mut b = [0u8; BLOCK];
        enc.block(part, &mut b);
        blocks.extend_from_slice(&b);
    }
    let ours = snr(&pcm, &decode_mono(&blocks));
    // the standard's, block by block alike (the header's sample exact)
    let mut got = Vec::new();
    let mut index = 0;
    for part in pcm.chunks(SAMPLES) {
        let mut h = Channel::from_header([0, 0, index, 0]);
        h = Channel::from_header({
            let mut x = h.header();
            x[..2].copy_from_slice(&part[0].to_le_bytes());
            x
        });
        let mut dec = h;
        got.push(part[0]);
        for &s in &part[1..] {
            let c = encode_standard(&mut h, s);
            got.push(dec.decode(c));
        }
        index = h.header()[2];
    }
    let std = snr(&pcm, &got);
    assert!(
        ours > std + 0.7,
        "ours {ours:.2} dB, the standard's {std:.2} dB"
    );
    assert!(ours > 25.0, "{ours:.2} dB");
}

#[test]
fn a_block_s_first_sample_is_exact_and_a_short_last_block_is_padded() {
    let pcm = signal(300, 22_050.0);
    let mut b = [0u8; BLOCK];
    Encoder::new().block(&pcm, &mut b);
    let got = decode_mono(&b);
    assert_eq!(got[0], pcm[0]);
    assert!(snr(&pcm, &got[..300]) > 20.0);
    // the padding holds the last sample's level
    assert!((i32::from(got[1000]) - i32::from(pcm[299])).abs() < 600);
}

#[test]
fn a_big_block_is_read_in_pieces_and_stereo_blocks_by_channel() {
    // a mono block of 2,048 bytes (a PC's 44.1 kHz) read 1,152 at a time
    let mut b = vec![0u8; 2048];
    b[..4].copy_from_slice(&[0, 0, 20, 0]);
    b[4..].fill(0x11);
    let mut r = Reader::default();
    r.start();
    let mut out = [0i16; 1152];
    let mut total = 0;
    let mut last = 0;
    loop {
        let n = r.piece(&b, 1, &mut [&mut out[..]], 1152);
        if n == 0 {
            break;
        }
        // rising throughout: every piece goes on from the last
        assert!(out[0] >= last);
        last = out[n - 1];
        total += n;
    }
    assert_eq!(total, 4089);
    // stereo: left codes 0x1, right 0x9, headers 100 / -100
    let mut s = vec![0u8; 1024];
    s[..4].copy_from_slice(&[100, 0, 10, 0]);
    s[4..6].copy_from_slice(&(-100i16).to_le_bytes());
    s[6] = 10;
    for g in s[8..].as_chunks_mut::<8>().0 {
        g[..4].fill(0x11);
        g[4..].fill(0x99);
    }
    let (mut l, mut rr) = ([0i16; 1017], [0i16; 1017]);
    r.start();
    assert_eq!(r.piece(&s, 2, &mut [&mut l[..], &mut rr[..]], 1017), 1017);
    assert_eq!((l[0], rr[0]), (100, -100));
    assert!(l[1016] > l[1] && l[1] > 100 && rr[1016] < rr[1] && rr[1] < -100);
    // too short, or room too small: nothing
    r.start();
    assert_eq!(r.piece(&s[..6], 2, &mut [&mut l[..], &mut rr[..]], 1017), 0);
    assert_eq!(r.piece(&s, 2, &mut [&mut l[..4], &mut rr[..]], 1017), 0);
    // a step index past the table is held to it
    let mut c = Channel::from_header([0, 0, 200, 0]);
    let _ = c.decode(7);
}

#[test]
fn the_halfband_keeps_voice_and_takes_out_what_would_fold() {
    let tone = |hz: f64| -> f64 {
        let mut h = Halfband::new();
        let out: Vec<i16> = (0..8820)
            .filter_map(|k| {
                let t = k as f64 / 44_100.0;
                h.push(((2.0 * core::f64::consts::PI * hz * t).sin() * 16_000.0) as i16)
            })
            .collect();
        let tail = &out[200..];
        let rms =
            (tail.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
        20.0 * (rms / (16_000.0 / 2f64.sqrt())).log10()
    };
    // 1 kHz and 7 kHz through untouched, 15 kHz (it would fold to 7 kHz)
    // and 20 kHz gone
    for hz in [1000.0, 7000.0] {
        let g = tone(hz);
        assert!(g.abs() < 0.05, "{hz} Hz: {g:.3} dB");
    }
    for hz in [15_000.0, 20_000.0] {
        let g = tone(hz);
        assert!(g < -75.0, "{hz} Hz: {g:.1} dB");
    }
}

#[test]
fn a_recording_is_a_wav_whose_header_counts_its_blocks() {
    let mic = signal(44_100, 44_100.0);
    let frames: Vec<u32> = mic
        .iter()
        .map(|&s| u32::from(s as u16) | 0x7FFF_0000)
        .collect();
    let mut rec = Recorder::new();
    let mut file = header(0, 0).to_vec();
    // while recording the data length is 0: "to the file's end"
    assert_eq!(&file[56..60], &[0, 0, 0, 0]);
    for part in frames.chunks(1408) {
        rec.push(part, &mut |b| file.extend_from_slice(b));
    }
    assert_eq!(rec.tenths(), 10);
    let h = rec.finish(&mut |b| file.extend_from_slice(b));
    file[..HEADER].copy_from_slice(&h);
    let le32 = |k: usize| u32::from_le_bytes([file[k], file[k + 1], file[k + 2], file[k + 3]]);
    let blocks = 22_050_usize.div_ceil(SAMPLES);
    assert_eq!(file.len(), HEADER + blocks * BLOCK);
    assert_eq!(le32(4) as usize, file.len() - 8);
    assert_eq!(le32(48), 22_050, "the fact chunk counts the samples");
    assert_eq!(le32(56) as usize, blocks * BLOCK);
    assert_eq!(&file[20..22], &FORMAT.to_le_bytes());
    assert_eq!(le32(24), RATE);
    assert_eq!(u16::from_le_bytes([file[38], file[39]]) as usize, SAMPLES);
    // the right channel (high halves) is never heard
    let got = decode_mono(&file[HEADER..]);
    let want: Vec<i16> = {
        let mut h = Halfband::new();
        mic.iter().filter_map(|&s| h.push(s)).collect()
    };
    assert!(snr(&want, &got[..want.len()]) > 24.0);
}

#[test]
fn the_meter_reads_the_peak_in_db_and_starts_again() {
    let mut rec = Recorder::new();
    rec.push(&[0x7FFF], &mut |_| {});
    assert_eq!(rec.level(), 60);
    assert_eq!(rec.level(), 0, "taken");
    // -20 dBFS: 3,277
    rec.push(&[(-3277i16) as u16 as u32], &mut |_| {});
    let l = rec.level();
    assert!((39..=41).contains(&l), "{l}");
    // below -60 dBFS: nothing
    rec.push(&[20], &mut |_| {});
    assert_eq!(rec.level(), 0);
}

/// Each old coding's samples against ffmpeg's own decoders': the same, by
/// their count and FNV sum.
#[test]
fn the_old_codings_give_ffmpeg_s_samples() {
    use crate::old::{Coding, Reader, law};
    for (wav, count, want) in [
        (&include_bytes!("../testdata/mu.wav")[..], 4000, 0x8bd43815),
        (&include_bytes!("../testdata/a.wav")[..], 8000, 0xe0328705),
        (&include_bytes!("../testdata/ms1.wav")[..], 6000, 0xc8258026),
        (
            &include_bytes!("../testdata/ms2.wav")[..],
            23000,
            0x6d5827a9,
        ),
        (&include_bytes!("../testdata/gsm.wav")[..], 4160, 0x8e58b8c5),
    ] {
        let (mut at, mut out) = (12, Vec::new());
        let (mut tag, mut ways, mut align) = (0, 0, 0);
        while at + 8 <= wav.len() {
            let n = u32::from_le_bytes(wav[at + 4..at + 8].try_into().unwrap()) as usize;
            let b = &wav[at + 8..(at + 8 + n).min(wav.len())];
            let half = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
            match &wav[at..at + 4] {
                b"fmt " => (tag, ways, align) = (half(0), half(2) as usize, half(12) as usize),
                b"data" if matches!(tag, 6 | 7) => {
                    out.extend(b.iter().map(|&b| law(tag == 7, b)));
                }
                b"data" => {
                    let coding = Coding::of(tag).unwrap();
                    let mut r = Reader::new();
                    let (mut l, mut q) = ([0; 1152], [0; 1152]);
                    for block in b.chunks_exact(align) {
                        r.start();
                        let mut had = 0;
                        loop {
                            let mut sides = [&mut l[..], &mut q[..]];
                            let n = r.piece(coding, block, &mut sides[..ways]);
                            if n == 0 {
                                break;
                            }
                            had += n;
                            for k in 0..n {
                                out.extend([l[k], q[k]].iter().take(ways));
                            }
                        }
                        assert_eq!(had, coding.samples(align, ways));
                    }
                }
                _ => {}
            }
            at += 8 + n + (n & 1);
        }
        let sum = out
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .fold(0x811C_9DC5u32, |h, b| {
                (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
            });
        // (ffmpeg pads a last block cut short, or drops it)
        assert_eq!((out.len(), sum), (count, want), "coding {tag}");
    }
}
