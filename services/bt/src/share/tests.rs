//! A phone's file session end to end: its SDP lookup, its RFCOMM session
//! (a `Mux` on the phone's side), OBEX over it, against storage in memory.

use super::*;
use crate::obex::tests::{Mem, bytes, connect, four, pkt, text};
use crate::obex::{Name, hdr, op, rsp};
use std::boxed::Box;
use std::vec::Vec;

const SDP_CID: u16 = 0x40;
const RF_CID: u16 = 0x41;

fn share() -> Box<core::mem::MaybeUninit<Share>> {
    Box::new_uninit()
}

/// The phone: an RFCOMM initiator, and what it has read on each channel.
struct Phone {
    mux: Mux<'static>,
    to_x: Vec<Vec<u8>>,
    got: Vec<u8>,
    opened: Vec<u8>,
    closed: Vec<u8>,
}

impl Phone {
    fn new() -> Self {
        Self {
            mux: Mux::new(true, &[]),
            to_x: Vec::new(),
            got: Vec::new(),
            opened: Vec::new(),
            closed: Vec::new(),
        }
    }
}

/// Frames delivered both ways until neither side has more: the session's
/// news.
fn settle(s: &mut Share, p: &mut Phone, m: &mut Mem) -> Vec<Got> {
    let mut news = Vec::new();
    let mut to_p: Vec<Vec<u8>> = Vec::new();
    for _ in 0..10_000 {
        if p.to_x.is_empty() && to_p.is_empty() {
            return news;
        }
        for f in core::mem::take(&mut p.to_x) {
            let g = s.on_data(RF_CID, &f, m, &mut |cid, b| {
                assert_eq!(cid, RF_CID);
                to_p.push(b.to_vec());
            });
            if g != Got::Nothing {
                news.push(g);
            }
        }
        for f in core::mem::take(&mut to_p) {
            let out = &mut p.to_x;
            match p.mux.input(&f, &mut |b| out.push(b.to_vec())) {
                rfcomm::Got::Data(_, d) => p.got.extend_from_slice(d),
                rfcomm::Got::Open(ch) => p.opened.push(ch),
                rfcomm::Got::Closed(ch) | rfcomm::Got::Refused(ch) => p.closed.push(ch),
                _ => {}
            }
        }
    }
    panic!("never settled");
}

/// The phone's RFCOMM session open and its channel `ch` asked for.
fn open(s: &mut Share, p: &mut Phone, m: &mut Mem, ch: u8) {
    assert!(s.on_channel(
        l2cap::Note::Opened {
            cid: RF_CID,
            psm: psm::RFCOMM,
            mtu: 672
        },
        m
    ));
    let out = &mut p.to_x;
    p.mux.start(&mut |b| out.push(b.to_vec()));
    settle(s, p, m);
    let out = &mut p.to_x;
    p.mux.connect(ch, &mut |b| out.push(b.to_vec())).unwrap();
    settle(s, p, m);
}

/// An OBEX packet sent in frames of the phone's agreed size.
fn send(s: &mut Share, p: &mut Phone, m: &mut Mem, ch: u8, packet: &[u8]) -> Vec<Got> {
    let n1 = usize::from(p.mux.n1(ch).unwrap());
    let mut news = Vec::new();
    for piece in packet.chunks(n1) {
        loop {
            let out = &mut p.to_x;
            match p.mux.write(ch, piece, &mut |b| out.push(b.to_vec())) {
                Ok(()) => break,
                Err(rfcomm::Error::Busy) => news.extend(settle(s, p, m)),
                Err(e) => panic!("{e:?}"),
            }
        }
        news.extend(settle(s, p, m));
    }
    news
}

/// The phone's next whole OBEX response, taken from what it read.
fn response(p: &mut Phone) -> Vec<u8> {
    assert!(p.got.len() >= 3, "no response");
    let n = usize::from(u16::from_be_bytes([p.got[1], p.got[2]]));
    assert!(p.got.len() >= n, "a partial response");
    p.got.drain(..n).collect()
}

#[test]
fn a_phone_finds_both_file_services_by_sdp() {
    let mut m = Mem::new();
    let mut slot = share();
    let s = Share::make(&mut slot);
    s.start(true, 5);
    assert!(s.on_channel(
        l2cap::Note::Opened {
            cid: SDP_CID,
            psm: psm::SDP,
            mtu: 672
        },
        &mut m
    ));
    for (uuid, ch) in [
        (0x1105u16, sdp::PUSH_CHANNEL),
        (0x1106, sdp::BROWSE_CHANNEL),
    ] {
        // ServiceSearchAttributeRequest: the class, every attribute
        let u = uuid.to_be_bytes();
        let p = [
            0x35, 0x03, 0x19, u[0], u[1], 0xFF, 0xFF, 0x35, 0x05, 0x0A, 0x00, 0x00, 0xFF, 0xFF,
            0x00,
        ];
        let mut req = std::vec![0x06, 0x00, 0x01];
        req.extend((p.len() as u16).to_be_bytes());
        req.extend(p);
        let mut out = Vec::new();
        assert_eq!(
            s.on_data(SDP_CID, &req, &mut m, &mut |c, b| {
                assert_eq!(c, SDP_CID);
                out.extend_from_slice(b);
            }),
            Got::Nothing
        );
        assert_eq!(out[0], 0x07, "a search-attribute answer");
        // its RFCOMM channel inside: RFCOMM's UUID then the channel
        let at = out
            .windows(4)
            .position(|w| w == [0x19, 0x00, 0x03, 0x08])
            .expect("RFCOMM in the protocols");
        assert_eq!(out[at + 4], ch);
        // OBEX after it
        assert!(out.windows(3).any(|w| w == [0x19, 0x00, 0x08]));
    }
}

#[test]
fn a_pushed_file_crosses_rfcomm_in_pieces_and_is_kept_once_accepted() {
    let mut m = Mem::new();
    let mut slot = share();
    let s = Share::make(&mut slot);
    s.start(false, 5);
    let mut p = Phone::new();
    open(s, &mut p, &mut m, sdp::PUSH_CHANNEL);
    assert_eq!(p.opened, [sdp::PUSH_CHANNEL]);
    assert!(s.busy());
    send(s, &mut p, &mut m, sdp::PUSH_CHANNEL, &connect(8192, false));
    assert_eq!(response(&mut p)[0], rsp::OK);
    // 5 KB in one packet: eight RFCOMM frames, past the session's credits
    let body: Vec<u8> = (0..5000u32).map(|i| (i * 7) as u8).collect();
    let put = pkt(
        op::PUT | 0x80,
        &[],
        &[
            text(hdr::NAME, "photo.jpg"),
            four(hdr::LENGTH, body.len() as u32),
            bytes(hdr::END_OF_BODY, &body),
        ],
    );
    let news = send(s, &mut p, &mut m, sdp::PUSH_CHANNEL, &put);
    assert_eq!(
        news,
        [Got::Event(Event::Offer {
            name: Name::new(b"photo.jpg").unwrap(),
            len: Some(5000)
        })]
    );
    assert!(p.got.is_empty(), "no answer before the owner's");
    assert_eq!(s.offered(), Some(&Name::new(b"photo.jpg").unwrap()));
    let mut to_p = Vec::new();
    let e = s.decide(true, &mut m, &mut |_, b| to_p.push(b.to_vec()));
    assert_eq!(
        e,
        Some(Event::Received {
            name: Name::new(b"photo.jpg").unwrap(),
            len: 5000
        })
    );
    for f in to_p {
        let out = &mut p.to_x;
        if let rfcomm::Got::Data(_, d) = p.mux.input(&f, &mut |b| out.push(b.to_vec())) {
            p.got.extend_from_slice(d);
        }
    }
    assert_eq!(response(&mut p)[0], rsp::OK);
    assert_eq!(m.files["photo.jpg"], body);
    assert_eq!(s.offered(), None);
}

#[test]
fn a_big_get_goes_out_in_frames_as_the_peer_gives_credits() {
    let mut m = Mem::new();
    let file: Vec<u8> = (0..20_000u32).map(|i| (i ^ (i >> 8)) as u8).collect();
    m.files.insert("music.mp3".into(), file.clone());
    let mut slot = share();
    let s = Share::make(&mut slot);
    s.start(true, 0x40);
    let mut p = Phone::new();
    open(s, &mut p, &mut m, sdp::BROWSE_CHANNEL);
    send(s, &mut p, &mut m, sdp::BROWSE_CHANNEL, &connect(8192, true));
    let r = response(&mut p);
    assert_eq!(r[0], rsp::OK);
    let h = obex::headers(&r[7..]).unwrap();
    let conn = h.conn.expect("a Connection ID");
    let mut got = Vec::new();
    let mut first = true;
    loop {
        let req = if first {
            pkt(
                op::GET | 0x80,
                &[],
                &[four(hdr::CONNECTION_ID, conn), text(hdr::NAME, "music.mp3")],
            )
        } else {
            pkt(op::GET | 0x80, &[], &[four(hdr::CONNECTION_ID, conn)])
        };
        first = false;
        send(s, &mut p, &mut m, sdp::BROWSE_CHANNEL, &req);
        let r = response(&mut p);
        assert!(r.len() <= 8192);
        let h = obex::headers(&r[3..]).unwrap();
        got.extend_from_slice(h.body.or(h.end).unwrap_or(&[]));
        if r[0] == rsp::OK {
            break;
        }
        assert_eq!(r[0], rsp::CONTINUE);
    }
    let diff = got.iter().zip(&file).position(|(a, b)| a != b);
    assert_eq!((got.len(), diff), (file.len(), None));
}

#[test]
fn a_link_lost_mid_push_leaves_no_file_and_a_second_channel_is_closed() {
    let mut m = Mem::new();
    let mut slot = share();
    let s = Share::make(&mut slot);
    s.start(true, 9);
    let mut p = Phone::new();
    open(s, &mut p, &mut m, sdp::PUSH_CHANNEL);
    // one OBEX session at a time: File Transfer asked for beside it
    let out = &mut p.to_x;
    p.mux
        .connect(sdp::BROWSE_CHANNEL, &mut |b| out.push(b.to_vec()))
        .unwrap();
    settle(s, &mut p, &mut m);
    assert_eq!(p.closed, [sdp::BROWSE_CHANNEL]);
    send(s, &mut p, &mut m, sdp::PUSH_CHANNEL, &connect(8192, false));
    response(&mut p);
    let put = pkt(
        op::PUT,
        &[],
        &[
            text(hdr::NAME, "big.zip"),
            four(hdr::LENGTH, 100_000),
            bytes(hdr::BODY, &[1; 600]),
        ],
    );
    send(s, &mut p, &mut m, sdp::PUSH_CHANNEL, &put);
    s.decide(true, &mut m, &mut |_, _| {});
    assert!(m.writing.is_some());
    s.end(&mut m);
    assert!(m.writing.is_none());
    assert!(!m.files.contains_key("big.zip"));
    assert!(!s.busy());
}

#[test]
fn a_broken_rfcomm_frame_asks_for_the_channel_closed() {
    let mut m = Mem::new();
    let mut slot = share();
    let s = Share::make(&mut slot);
    s.start(true, 1);
    s.on_channel(
        l2cap::Note::Opened {
            cid: RF_CID,
            psm: psm::RFCOMM,
            mtu: 672,
        },
        &mut m,
    );
    assert_eq!(
        s.on_data(RF_CID, &[0x03, 0x3F, 0x01, 0x00], &mut m, &mut |_, _| {}),
        Got::Close(RF_CID)
    );
    // a channel that isn't the session's: nothing
    assert_eq!(
        s.on_data(0x99, &[1, 2, 3], &mut m, &mut |_, _| panic!()),
        Got::Nothing
    );
}
