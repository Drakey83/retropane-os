//! The hand-over record both ways and the game's pump.

use super::*;
use std::vec::Vec;

fn sample() -> Handed {
    Handed {
        handle: 0x010,
        media: (0x0041, 0x0045),
        sig: 0x0044,
        mtu: 895,
        acl_max: 339,
        credits: 6,
        reserve: 2,
        sbc: Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x15,
            min: 2,
            max: 53,
        },
        bitpool: 42,
        scms_t: true,
        ssrc: 0x5249_5450,
        seq: 65_530,
        stamp: 0xFFFF_FF00,
        stop: None,
        play: None,
    }
}

#[test]
fn the_record_reads_back_whole_and_refuses_any_byte_out_of_place() {
    let h = sample();
    assert_eq!(Handed::from_bytes(&h.to_bytes()), Some(h));
    for stop in [Stop::Asked, Stop::Gone, Stop::Line] {
        let g = Handed {
            stop: Some(stop),
            ..h
        };
        assert_eq!(Handed::from_bytes(&g.to_bytes()), Some(g));
    }
    let good = h.to_bytes();
    // the game's play reads back, its skip capped at 65.5 s
    for (ms, pct, back) in [(0, 0, 0), (612, 70, 612), (1_000_000, 100, 65_535)] {
        let g = Handed {
            play: Some(crate::a2dp::level::Play {
                skipped_ms: ms,
                worst_wait_pct: pct,
            }),
            ..h
        };
        let r = Handed::from_bytes(&g.to_bytes()).unwrap().play.unwrap();
        assert_eq!((r.skipped_ms, r.worst_wait_pct), (back, pct));
    }
    // the wrong version, a play's byte with no flag, a flag or reason
    // unknown, a share past 100%
    let mut over = Handed {
        play: Some(crate::a2dp::level::Play {
            skipped_ms: 0,
            worst_wait_pct: 0,
        }),
        ..h
    }
    .to_bytes();
    over[38] = 101;
    assert_eq!(Handed::from_bytes(&over), None);
    for (at, v) in [
        (2, 2u8),
        (36, 1),
        (38, 1),
        (39, 2),
        (24, 2),
        (35, 4),
        (0, b'X'),
    ] {
        let mut b = good;
        b[at] = v;
        assert_eq!(Handed::from_bytes(&b), None, "byte {at} = {v}");
    }
    // short or long
    assert_eq!(Handed::from_bytes(&good[..LEN - 1]), None);
    let mut long = good.to_vec();
    long.push(0);
    assert_eq!(Handed::from_bytes(&long), None);
    // values no running stream has
    for g in [
        Handed {
            handle: 0x0F00,
            ..h
        },
        Handed { mtu: 0, ..h },
        Handed { acl_max: 0, ..h },
        Handed { bitpool: 54, ..h },
        Handed { bitpool: 1, ..h },
        Handed {
            media: (0x0001, 0x45),
            ..h
        },
        Handed { sig: 0x0001, ..h },
    ] {
        assert_eq!(Handed::from_bytes(&g.to_bytes()), None, "{g:?}");
    }
}

fn completed(handle: u16, n: u16) -> Vec<u8> {
    let mut p = std::vec![H4_EVENT, EV_COMPLETED, 5, 1];
    p.extend(handle.to_le_bytes());
    p.extend(n.to_le_bytes());
    p
}

#[test]
fn media_goes_in_the_radio_s_pieces_only_with_a_buffer_for_each() {
    let h = Handed {
        acl_max: 100,
        credits: 5,
        reserve: 2,
        ..sample()
    };
    let mut m = Media::new(h);
    assert_eq!(m.room(), 3);
    let payload: Vec<u8> = (0..250u32).map(|i| i as u8).collect();
    let mut out = [0u8; 200];
    let mut sent: Vec<Vec<u8>> = Vec::new();
    // 254 bytes with L2CAP's header: three pieces of at most 100
    assert!(m.send(&payload, &mut out, &mut |p| {
        sent.push(p.to_vec());
        true
    }));
    assert_eq!(sent.len(), 3);
    assert_eq!(&sent[0][..5], &[H4_ACL, 0x10, 0x20, 100, 0]);
    assert_eq!(&sent[0][5..9], &[250, 0, 0x41, 0]);
    assert_eq!(&sent[1][..3], &[H4_ACL, 0x10, 0x10]);
    let body: Vec<u8> = sent.iter().flat_map(|p| p[5..].to_vec()).collect();
    assert_eq!(&body[4..], payload.as_slice());
    assert_eq!(m.room(), 0);
    // no room: dropped, nothing emitted, counted
    assert!(!m.send(&payload[..10], &mut out, &mut |_| panic!("sent")));
    assert_eq!((m.sent, m.dropped), (1, 1));
    // another link's freed buffers aren't ours; ours come back
    m.heard(&completed(0x011, 3));
    assert_eq!(m.room(), 0);
    m.heard(&completed(0x2010, 1));
    assert_eq!((m.room(), m.freed), (1, 1));
    assert!(m.send(&payload[..10], &mut out, &mut |_| true));
    // the line refusing: the music stops
    m.heard(&completed(0x010, 4));
    assert!(!m.send(&payload[..10], &mut out, &mut |_| false));
    assert_eq!(m.stop(), Some(Stop::Line));
    assert!(!m.send(&payload[..10], &mut out, &mut |_| panic!("stopped")));
    // a frame too big for the build room is dropped, not cut short
    let mut m = Media::new(sample());
    assert!(!m.send(&[0; 300], &mut [0u8; 100], &mut |_| panic!("sent")));
    assert_eq!(m.dropped, 1);
}

#[test]
fn the_headset_s_signal_or_the_link_s_end_stops_the_music() {
    let h = sample();
    // its media channel's traffic and another channel's: let go
    let mut m = Media::new(h);
    m.heard(&[H4_ACL, 0x10, 0x20, 8, 0, 4, 0, 0x45, 0, 1, 2, 3, 4]);
    m.heard(&[H4_ACL, 0x10, 0x20, 8, 0, 4, 0, 0x01, 0, 1, 2, 3, 4]);
    // a continuing piece that happens to hold the bytes: let go
    m.heard(&[H4_ACL, 0x10, 0x10, 8, 0, 4, 0, 0x44, 0, 1, 2, 3, 4]);
    // another link's disconnection, or a failed one: let go
    m.heard(&[H4_EVENT, EV_DISCONNECTION, 4, 0, 0x11, 0, 0x13]);
    m.heard(&[H4_EVENT, EV_DISCONNECTION, 4, 0x0C, 0x10, 0, 0x13]);
    assert_eq!(m.stop(), None);
    // AVDTP on the signalling channel (a suspend)
    m.heard(&[H4_ACL, 0x10, 0x20, 6, 0, 2, 0, 0x44, 0, 0x30, 0x09]);
    assert_eq!(m.stop(), Some(Stop::Asked));
    // the link's end
    let mut m = Media::new(h);
    m.heard(&[H4_EVENT, EV_DISCONNECTION, 4, 0, 0x10, 0, 0x13]);
    assert_eq!(m.stop(), Some(Stop::Gone));
    // the first reason is kept; the record handed back carries it and
    // the encoder's numbers
    m.heard(&[H4_ACL, 0x10, 0x20, 6, 0, 2, 0, 0x44, 0, 0x30, 0x09]);
    let back = m.hand_back((3, 900), 33);
    assert_eq!(
        (back.stop, back.seq, back.stamp, back.bitpool),
        (Some(Stop::Gone), 3, 900, 33)
    );
    assert_eq!(Handed::from_bytes(&back.to_bytes()), Some(back));
    // noise never panics
    let mut x = 7u32;
    for _ in 0..20_000 {
        let mut p = std::vec![0u8; (x % 16) as usize];
        for b in &mut p {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            *b = (x >> 16) as u8;
        }
        if let Some(b) = p.first_mut() {
            *b = [H4_EVENT, H4_ACL][(x & 1) as usize];
        }
        Media::new(h).heard(&p);
    }
}

/// today-0163: the stream handed 0 ms after the A50 started it again,
/// its next word stopped the game's music for the whole game. Handed only
/// once the headset has been quiet, or the wait is spent.
#[test]
fn a_game_is_handed_the_stream_once_the_headset_is_quiet() {
    use super::{QUIET_MOST_MS, QUIET_MS, may_hand};
    assert!(!may_hand(false, 10_000, None, 0));
    assert!(may_hand(true, 10_000, None, 0));
    assert!(!may_hand(true, 10_000, Some(9_900), 100));
    assert!(may_hand(true, 10_000, Some(10_000 - QUIET_MS), 100));
    // a headset that never goes quiet doesn't hold the game for ever
    assert!(may_hand(true, 10_000, Some(9_999), QUIET_MOST_MS));
    // across the clock's wrap
    assert!(!may_hand(true, 5, Some(u32::MAX - 10), 0));
}
