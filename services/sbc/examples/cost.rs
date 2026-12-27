//! The encoder's time per second of 44.1 kHz stereo, each way of choosing
//! joint stereo (R731): `cargo run --release -p rp-sbc --example cost`.
use std::time::Instant;

fn main() {
    let secs = 20usize;
    let n = 44_100 * secs;
    // a mix like a game's: two tones, a noise bed, the channels apart
    let mut seed = 1u32;
    let mut pcm = vec![0i16; n * 2];
    for i in 0..n {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = ((seed >> 16) as i32 & 0x7FF) - 0x400;
        let t = i as f64 / 44_100.0;
        let a = (t * 440.0 * std::f64::consts::TAU).sin() * 6000.0;
        let b = (t * 1500.0 * std::f64::consts::TAU).sin() * 3000.0;
        pcm[2 * i] = (a + b * 0.3) as i16 + noise as i16;
        pcm[2 * i + 1] = (a * 0.8 + b) as i16 - noise as i16;
    }
    let cfg = rp_sbc::Config::from_a2dp(0x21, 0x15, 26)
        .expect("44.1 kHz joint stereo, 16 blocks, 8 bands");
    for join in [rp_sbc::Join::Spec, rp_sbc::Join::Error] {
        let mut e = rp_sbc::Encoder::new();
        e.join = join;
        let mut out = [0u8; 512];
        let step = 2 * 128;
        let t0 = Instant::now();
        let mut bytes = 0;
        for f in pcm.chunks_exact(step) {
            bytes += e.encode(&cfg, f, &mut out).expect("a frame");
        }
        let dt = t0.elapsed().as_secs_f64();
        println!(
            "{join:?}: {:.2} ms per second of sound on this PC ({} bytes)",
            dt * 1000.0 / secs as f64,
            bytes
        );
    }
}
