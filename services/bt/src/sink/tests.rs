extern crate std;

use super::*;
use rp_sbc::{Alloc, Config, Encoder, MAX_FRAME, Mode};
use std::vec;
use std::vec::Vec;

const CFG: Config = Config {
    blocks: 16,
    mode: Mode::Joint,
    alloc: Alloc::Loudness,
    bitpool: 53,
};

/// A phone's packets: `per` frames each, RTP numbered from `seq0`.
struct Phone {
    enc: Encoder,
    seq: u16,
    stamp: u32,
    t: u64,
}

impl Phone {
    fn new() -> Self {
        Self {
            enc: Encoder::new(),
            seq: 40_000,
            stamp: 7,
            t: 0,
        }
    }

    /// The next packet of `per` frames of a 440 Hz tone.
    fn packet(&mut self, per: usize) -> Vec<u8> {
        let mut p = vec![0x80, 0x60];
        p.extend_from_slice(&self.seq.to_be_bytes());
        p.extend_from_slice(&self.stamp.to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, 1]);
        p.push(per as u8);
        let mut out = [0u8; MAX_FRAME];
        for _ in 0..per {
            let pcm: Vec<i16> = (0..CFG.samples())
                .flat_map(|i| {
                    let t = (self.t + i as u64) as f64 / 44_100.0;
                    let v = (8_000.0 * (2.0 * core::f64::consts::PI * 440.0 * t).sin()) as i16;
                    [v, v]
                })
                .collect();
            self.t += CFG.samples() as u64;
            let k = self.enc.encode(&CFG, &pcm, &mut out).unwrap();
            p.extend_from_slice(&out[..k]);
        }
        self.seq = self.seq.wrapping_add(1);
        self.stamp = self.stamp.wrapping_add((per * CFG.samples()) as u32);
        p
    }
}

fn boxed() -> std::boxed::Box<Receiver> {
    std::boxed::Box::new(Receiver::new())
}

#[test]
fn packets_in_order_play_after_the_depth_is_reached() {
    let mut r = boxed();
    let mut ph = Phone::new();
    let mut out = vec![0i16; 2 * 441];
    // 100 ms in: still filling, silence
    for _ in 0..5 {
        r.push(&ph.packet(7), false);
    }
    r.pull(&mut out);
    assert!(out.iter().all(|&s| s == 0));
    for _ in 0..5 {
        r.push(&ph.packet(7), false);
    }
    assert_eq!(r.rate(), 44_100);
    assert_eq!(r.held(), 10 * 7 * 128);
    r.pull(&mut out);
    // the tone plays: loud, and the two channels alike
    let peak = out.iter().map(|&s| i32::from(s).abs()).max().unwrap();
    assert!(peak > 6_000, "{peak}");
    assert!(
        out.chunks(2)
            .all(|c| (i32::from(c[0]) - i32::from(c[1])).abs() < 64)
    );
    assert_eq!(r.stats().packets, 10);
    assert_eq!(r.stats().underruns, 0);
}

#[test]
fn a_lost_packet_is_silence_of_its_length_and_late_ones_are_dropped() {
    let mut r = boxed();
    let mut ph = Phone::new();
    let a = ph.packet(7);
    let lost = ph.packet(7);
    let c = ph.packet(7);
    r.push(&a, false);
    r.push(&c, false);
    // the missing packet's samples are held as a gap: three packets' worth
    assert_eq!(r.held(), 3 * 7 * 128);
    assert_eq!(r.stats().lost, 1);
    // it comes late: dropped; a repeat too
    r.push(&lost, false);
    r.push(&c, false);
    assert_eq!(r.stats().late, 2);
    assert_eq!(r.held(), 3 * 7 * 128);
}

#[test]
fn a_damaged_frame_plays_as_silence_for_its_length() {
    let mut r = boxed();
    let mut ph = Phone::new();
    for _ in 0..12 {
        let mut p = ph.packet(7);
        p[13 + 6] ^= 0x10; // the first frame's scale factors: its CRC fails
        r.push(&p, false);
    }
    let mut out = vec![0i16; 2 * 4096];
    r.pull(&mut out);
    assert!(r.stats().bad_frames > 0);
    assert_eq!(r.stats().underruns, 0);
}

#[test]
fn malformed_packets_never_panic() {
    let mut r = boxed();
    let mut s = 3u32;
    let mut out = vec![0i16; 512];
    for _ in 0..20_000 {
        let mut p = [0u8; 200];
        for b in &mut p {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            *b = s as u8;
        }
        p[0] = 0x80 | (p[0] & 0x3F);
        p[13] = 0x9C;
        let n = (s as usize) % 200;
        r.push(&p[..n], s & 1 == 0);
        r.pull(&mut out);
    }
}

/// The phone's clock `ppm` off the X51v's for `secs` of play, packets of
/// 7 frames in bursts of `burst`: the fill, worst under and over the
/// depth (ms), and the stats.
fn drift(ppm: f64, secs: u32, burst: usize) -> (f64, f64, Stats, i32) {
    let mut r = boxed();
    let mut ph = Phone::new();
    let mut out = vec![0i16; 2 * 441];
    let (mut sent, mut lo, mut hi) = (0f64, f64::MAX, f64::MIN);
    let phone_rate = 44_100.0 * (1.0 + ppm * 1e-6);
    for ms10 in 0..secs * 100 {
        // the phone's samples by now, sent in bursts
        let due = f64::from(ms10 + 1) / 100.0 * phone_rate + 15_000.0;
        while sent + (burst * 7 * 128) as f64 <= due {
            for _ in 0..burst {
                r.push(&ph.packet(7), false);
            }
            sent += (burst * 7 * 128) as f64;
        }
        r.pull(&mut out);
        if ms10 > 100 * 120 {
            let ms = f64::from(r.held()) / 44.1 - f64::from(r.delay_ms());
            lo = lo.min(ms);
            hi = hi.max(ms);
        }
    }
    (lo, hi, r.stats(), r.drift_ppm())
}

#[test]
fn the_two_clocks_drifting_never_run_it_dry_or_over() {
    for ppm in [-300.0, 0.0, 300.0] {
        let (lo, hi, st, got) = drift(ppm, 300, 1);
        assert_eq!(st.underruns, 0, "{ppm} ppm");
        assert_eq!(st.refused, 0, "{ppm} ppm");
        // held near the depth once settled, through the depth's own
        // steps down each clean minute
        assert!(lo > -25.0 && hi < 25.0, "{ppm} ppm: {lo:.1}..{hi:.1} ms");
        // the controller found the drift
        assert!(
            (f64::from(got) - ppm).abs() < 60.0,
            "{ppm} ppm: ratio {got} ppm"
        );
    }
}

#[test]
fn an_underrun_deepens_the_buffer_and_a_clean_minute_shallows_it() {
    let mut r = boxed();
    let mut ph = Phone::new();
    let mut out = vec![0i16; 2 * 441];
    for _ in 0..10 {
        r.push(&ph.packet(7), false);
    }
    // the phone stops: dry
    for _ in 0..30 {
        r.pull(&mut out);
    }
    assert_eq!(r.stats().underruns, 1);
    assert_eq!(r.take_delay_change(), Some(200));
    assert_eq!(r.take_delay_change(), None);
    // a clean minute and more at the phone's pace: a step back down
    let (mut sent, mut deeper) = (0f64, false);
    for ms10 in 0..6_500u32 {
        let due = f64::from(ms10 + 1) * 441.0 + 12_000.0;
        while sent + 896.0 <= due {
            r.push(&ph.packet(7), false);
            sent += 896.0;
        }
        r.pull(&mut out);
        deeper |= r.delay_ms() < 200;
    }
    assert!(deeper, "{}", r.delay_ms());
    assert_eq!(r.take_delay_change(), Some(190));
}
