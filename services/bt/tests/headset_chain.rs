//! The headset's chain under the device's audio loop (ADR-0032 S6, R640):
//! the mixer's ring read by `rp_audio::radio::SoftRing` at 44.1 kHz,
//! handed in blocks to `rp_bt::a2dp::Stream`, packets out. Woken unevenly
//! (a 250 ms stall among the wakes, as a busy loop might), the packets'
//! RTP numbers and timestamps run on without a gap, every frame mixed is
//! sent or waiting, and the bitpool stays at the top while the radio
//! keeps up.

use rp_audio::radio::SoftRing;
use rp_bt::a2dp::{HEADER, Stream};
use rp_bt::avdtp::Sbc;
use rp_drv_pxa_i2s::TX_PORT;
use rp_hal_api::DmaRing;

#[test]
fn a_headset_gets_every_frame_in_order_at_any_wake() {
    // a 1 kHz tone in the ring, a little apart left and right
    let mut ring = vec![0u8; 4 * 4096];
    for (i, f) in ring.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let t = i as f64 / 44_100.0;
        let l = (8_000.0 * (2.0 * core::f64::consts::PI * 1_000.0 * t).sin()) as i16;
        let r = (6_000.0 * (2.0 * core::f64::consts::PI * 1_000.0 * t).sin()) as i16;
        f[..2].copy_from_slice(&l.to_le_bytes());
        f[2..].copy_from_slice(&r.to_le_bytes());
    }
    let mut soft = SoftRing::new();
    soft.clock_from(1_000);
    assert!(soft.start(TX_PORT, &ring));
    // 44.1 kHz joint stereo, 16 blocks, 8 subbands, loudness, bitpool to 53
    let chosen = Sbc {
        freq_mode: 0x21,
        blocks_bands: 0x15,
        min: 2,
        max: 53,
    };
    let mut stream = Stream::new(&chosen, 895, 0x5EED).expect("SBC as agreed");
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut fed = 0u64;
    let mut reported = 0usize;
    let mut ms = 1_000;
    for step in 0..400u32 {
        ms += if step == 200 { 250 } else { 3 + step % 7 };
        fed += soft.feed(&ring, ms, &mut |pcm| {
            stream.push(pcm, &mut |p| packets.push(p.to_vec()));
        });
        // the radio sends what it was given by the next wake
        let now = packets.len();
        stream.completed((now - reported) as u16, ms);
        reported = now;
    }
    let elapsed = u64::from(ms - 1_000);
    assert_eq!(
        fed,
        elapsed * 441 / 10,
        "the pace: 44.1 frames a millisecond"
    );
    assert!(packets.len() > 100, "{} packets", packets.len());
    let (mut seq, mut stamp, mut frames) = (None::<u16>, None::<u32>, 0u64);
    for p in &packets {
        assert!(p.len() <= 895 && p.len() > HEADER);
        assert_eq!(p[0], 0x80);
        let s = u16::from_be_bytes([p[2], p[3]]);
        let t = u32::from_be_bytes([p[4], p[5], p[6], p[7]]);
        assert_eq!(u32::from_be_bytes([p[8], p[9], p[10], p[11]]), 0x5EED);
        if let (Some(s0), Some(t0)) = (seq, stamp) {
            assert_eq!(s, s0.wrapping_add(1), "no packet missing");
            assert!(t > t0, "timestamps rise");
        }
        // each packet's timestamp is the samples sent before it
        assert_eq!(u64::from(t), frames * 128, "no samples missing");
        let n = u64::from(p[12] & 0x0F);
        assert!((1..=15).contains(&n));
        frames += n;
        seq = Some(s);
        stamp = Some(t);
    }
    // every frame mixed: sent in a packet, waiting for one, or a part frame
    let sent = frames * 128;
    assert!(sent <= fed && fed - sent < 16 * 128, "sent {sent} of {fed}");
    assert_eq!(stream.bitpool(), 53, "the radio kept up: the top bitpool");
}
