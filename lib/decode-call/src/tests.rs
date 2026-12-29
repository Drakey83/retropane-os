//! The call gives what the decoders give called directly, sample for
//! sample, and the state beside each reply is theirs.

use super::*;

const TONE16: &[u8] = include_bytes!("../../flac/data/tone16.flac");
const HIRES24: &[u8] = include_bytes!("../../flac/data/hires24.flac");
const MP3: &[u8] = include_bytes!("../../mp3/data/tone-48k.mp3");

/// The server, made in its place on the heap (its work block is 128 KB).
fn server() -> &'static mut Decoders {
    Decoders::make(Box::leak(Box::new_uninit()))
}

/// An empty call area, as the program's `.bss` starts.
fn new_area() -> Vec<u8> {
    vec![0; area::LEN]
}

fn first_frame(b: &[u8]) -> usize {
    let mut at = 4;
    loop {
        let (last, _, len) = rp_flac::block_header([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        at += 4 + len as usize;
        if last {
            return at;
        }
    }
}

/// Every sample of a FLAC, through the call (`Out` as the player asks it,
/// up to a buffer's worth at a time) and directly.
fn flac_both_ways(b: &[u8], via_area: bool) -> (Vec<i16>, Vec<i16>) {
    let (info, _) = rp_flac::info(b).expect("a FLAC stream");
    // through the call: in place, or as the X51v makes it, through an area
    let server = server();
    let mut area = via_area.then(new_area);
    let mut scratch: Pcm = [[0; PCM]; 2];
    let mut go = |c: &mut Call<'_>| match area.as_deref_mut() {
        Some(a) => assert!(through(a, c, |a| {
            serve(a, &mut scratch, server);
            true
        })),
        None => server.serve(c),
    };
    let mut pcm: Pcm = [[0; PCM]; 2];
    let mut call = Call::new(Op::FlacStart(info), b, &mut pcm);
    go(&mut call);
    assert_eq!(call.state.flac.0, info);
    let mut called = Vec::new();
    let mut at = first_frame(b);
    while let Some(f) = rp_flac::find_sync(b, at) {
        let mut pcm: Pcm = [[0; PCM]; 2];
        // (at most a window, as the player gives it)
        let end = b.len().min(f + BYTES);
        let mut c = Call::new(Op::FlacFrame(Bytes::span(f..end)), b, &mut pcm);
        go(&mut c);
        let Reply::Flac(rp_flac::Frame::Ok { len, samples }) = c.reply else {
            break;
        };
        let (ch, n, _) = c.state.flac.1;
        assert_eq!(n, samples);
        let mut from = 0;
        while from < samples {
            let k = (samples - from).min(PCM);
            let mut pcm: Pcm = [[0; PCM]; 2];
            let mut o = Call::new(
                Op::Out {
                    codec: Codec::Flac,
                    from,
                    n: k,
                },
                b,
                &mut pcm,
            );
            go(&mut o);
            for i in 0..k {
                for row in pcm.iter().take(ch) {
                    called.push(row[i]);
                }
            }
            from += k;
        }
        at = f + len;
    }
    // directly
    let mut d = Box::new(rp_flac::Decoder::new());
    let mut blk: Box<rp_flac::Block> = vec![[0; rp_flac::MAX_BLOCK]; rp_flac::MAX_CH]
        .try_into()
        .unwrap();
    d.start(info);
    let mut direct = Vec::new();
    let mut at = first_frame(b);
    while let Some(f) = rp_flac::find_sync(b, at) {
        let rp_flac::Frame::Ok { len, samples } = d.frame(&mut blk, &b[f..]) else {
            break;
        };
        let (ch, _, _) = d.shape();
        let mut from = 0;
        while from < samples {
            let k = (samples - from).min(PCM);
            let mut pcm: Pcm = [[0; PCM]; 2];
            d.out16(&blk, from, &mut pcm, k);
            for i in 0..k {
                for row in pcm.iter().take(ch) {
                    direct.push(row[i]);
                }
            }
            from += k;
        }
        at = f + len;
    }
    (called, direct)
}

#[test]
fn a_flac_through_the_call_is_the_direct_decode_sample_for_sample() {
    for b in [TONE16, HIRES24] {
        let (called, direct) = flac_both_ways(b, false);
        assert!(called.len() > 10_000, "{}", called.len());
        assert_eq!(called, direct);
    }
}

/// As the X51v calls it: each call's bytes copied into the program's area,
/// its samples copied back.
#[test]
fn a_flac_through_the_area_is_the_direct_decode_sample_for_sample() {
    for b in [TONE16, HIRES24] {
        let (called, direct) = flac_both_ways(b, true);
        assert!(called.len() > 10_000, "{}", called.len());
        assert_eq!(called, direct);
    }
}

#[test]
fn an_mp3_through_the_call_is_the_direct_decode_sample_for_sample() {
    let start = rp_mp3::id3v2_len(MP3);
    let s = server();
    let mut d = Box::new(rp_mp3::Decoder::new());
    let (mut at, mut frames) = (start, 0);
    while let Some((f, h)) = rp_mp3::find_frame(MP3, at) {
        let end = (f + h.len()).min(MP3.len());
        let mut a: Pcm = [[0; PCM]; 2];
        let mut c = Call::new(Op::Mp3Frame(Bytes::span(f..end)), MP3, &mut a);
        s.serve(&mut c);
        let reply = c.reply;
        let bands = c.state.mp3_bands;
        let mut b: Pcm = [[0; PCM]; 2];
        let made = d.frame(&MP3[f..end], &mut b);
        assert_eq!(reply, Reply::Mp3(made));
        assert_eq!(a, b);
        assert_eq!(bands, d.bands());
        frames += usize::from(made.is_some());
        at = f + h.len().max(1);
    }
    assert!(frames > 20, "{frames}");
}

#[test]
fn a_restart_puts_every_decoder_back_and_the_state_says_so() {
    let s = server();
    let mut pcm: Pcm = [[0; PCM]; 2];
    let mut c = Call::new(Op::Restart, &[], &mut pcm);
    s.serve(&mut c);
    assert_eq!(c.reply, Reply::Done);
    assert!(!c.state.vorbis.0 && !c.state.opus.0);
}

#[test]
fn bytes_outside_the_window_are_refused_not_read() {
    let s = server();
    let mut pcm: Pcm = [[0; PCM]; 2];
    let mut c = Call::new(Op::Mp3Frame(Bytes { at: 10, len: 10 }), &[0; 12], &mut pcm);
    s.serve(&mut c);
    assert_eq!(c.reply, Reply::Lost);
    let mut p = Pieces::default();
    p.at[0] = Bytes { at: 0, len: 4 };
    p.at[1] = Bytes {
        at: u32::MAX,
        len: 4,
    };
    p.n = 2;
    let mut c = Call::new(Op::VorbisFrame(p), &[0; 12], &mut pcm);
    s.serve(&mut c);
    assert_eq!(c.reply, Reply::Lost);
}

#[test]
fn a_call_the_program_couldnt_make_leaves_the_call_as_it_was() {
    let mut area = new_area();
    let mut pcm: Pcm = [[7; PCM]; 2];
    let mut c = Call::new(Op::Mp3Frame(Bytes { at: 0, len: 4 }), &[1; 8], &mut pcm);
    assert!(!through(&mut area[..], &mut c, |_| false));
    assert_eq!(c.reply, Reply::Done);
    // the bytes it names were copied in, renamed to their place there
    assert_eq!(
        Op::from_words(&words(&area, area::OP)),
        Some(Op::Mp3Frame(Bytes { at: 0, len: 4 }))
    );
    assert_eq!(&area[area::BYTES..area::BYTES + 4], &[1; 4]);
    assert!(pcm.iter().flatten().all(|&v| v == 7));
}

#[test]
fn pieces_are_packed_one_after_another_in_the_area() {
    let win: Vec<u8> = (0..32).collect();
    let mut p = Pieces::default();
    p.at[0] = Bytes { at: 20, len: 3 };
    p.at[1] = Bytes { at: 2, len: 5 };
    p.n = 2;
    let mut bytes = [0u8; 16];
    let Some(Op::OpusPacket(q)) = copy_in(Op::OpusPacket(p), &win, &mut bytes) else {
        panic!("copied");
    };
    assert_eq!(
        (q.at[0], q.at[1]),
        (Bytes { at: 0, len: 3 }, Bytes { at: 3, len: 5 })
    );
    assert_eq!(&bytes[..8], &[20, 21, 22, 2, 3, 4, 5, 6]);
    // more than the area holds: refused
    let mut small = [0u8; 6];
    assert_eq!(copy_in(Op::OpusPacket(p), &win, &mut small), None);
}

/// Every op, answer and state crosses as words and reads back as itself.
#[test]
fn ops_answers_and_states_read_back_as_themselves() {
    let mut p = Pieces::default();
    p.at[3] = Bytes { at: 9, len: 77 };
    p.n = 4;
    let b = Bytes { at: 5, len: 6 };
    let (info, _) = rp_flac::info(TONE16).unwrap();
    let mut cookie = [0u8; 24];
    cookie[..4].copy_from_slice(&4096u32.to_be_bytes());
    cookie[5..10].copy_from_slice(&[16, 40, 10, 14, 2]);
    cookie[20..].copy_from_slice(&44_100u32.to_be_bytes());
    let alac = rp_alac::Config::parse(&cookie).unwrap();
    let aac = rp_aac::Config {
        rate_index: 4,
        rate: 44_100,
        channels: 2,
        sbr: true,
    };
    for op in [
        Op::Restart,
        Op::Mp3Frame(b),
        Op::Mp3Reset,
        Op::FlacStart(info),
        Op::FlacFrame(b),
        Op::AacStart(aac),
        Op::AacReset,
        Op::AacFrame(b),
        Op::AlacStart(alac),
        Op::AlacFrame(b),
        Op::Silence(300),
        Op::VorbisHeader(p),
        Op::VorbisFrame(p),
        Op::VorbisBlockOf(0x81),
        Op::VorbisReset,
        Op::OpusHeader(p),
        Op::OpusPacket(p),
        Op::OpusReset,
        Op::Out {
            codec: Codec::Opus,
            from: 960,
            n: 1152,
        },
        Op::WmaStart(WMA),
        Op::WmaPacket(b),
        Op::WmaFrame,
        Op::WmaReset,
        Op::Out {
            codec: Codec::Wma,
            from: 1152,
            n: 896,
        },
    ] {
        assert_eq!(Op::from_words(&op.to_words()), Some(op));
    }
    let made = rp_mp3::Made {
        samples: 1152,
        channels: 2,
        rate: 48_000,
    };
    for r in [
        Reply::Done,
        Reply::Mp3(None),
        Reply::Mp3(Some(made)),
        Reply::Flac(rp_flac::Frame::Ok {
            len: 3000,
            samples: 4096,
        }),
        Reply::Flac(rp_flac::Frame::Need),
        Reply::Flac(rp_flac::Frame::Bad),
        Reply::Aac(Ok(())),
        Reply::Aac(Err(rp_aac::Bad::Refused)),
        Reply::Alac(Ok(4096)),
        Reply::Alac(Err(rp_alac::Bad::Broken)),
        Reply::VorbisHeader(Ok(true)),
        Reply::VorbisHeader(Err(rp_vorbis::Bad::Refused)),
        Reply::Vorbis(Ok(1024)),
        Reply::Vorbis(Err(rp_vorbis::Bad::Broken)),
        Reply::Size(None),
        Reply::Size(Some(2048)),
        Reply::OpusHeader(Ok(false)),
        Reply::OpusHeader(Err(rp_opus::Bad::Broken)),
        Reply::Opus(Ok(960)),
        Reply::Opus(Err(rp_opus::Bad::Refused)),
        Reply::Lost,
    ] {
        assert_eq!(Reply::from_words(&r.to_words()), Some(r));
    }
    let mut st = State::NONE;
    assert_eq!(State::from_words(&st.to_words()), Some(st));
    st.flac = (info, (2, 4096, 24), 1 << 40);
    st.aac = (aac, [7; 32]);
    st.mp3_bands[31] = 99;
    st.alac = alac;
    st.vorbis = (true, 2, 44_100, 160_000);
    st.opus = (true, 1, 48_000, 312);
    assert_eq!(State::from_words(&st.to_words()), Some(st));
}

/// What a program taken over might leave: no tag out of range, no count
/// past what a decoder makes, no flag but 0 or 1 is taken as an answer.
#[test]
fn an_answer_that_isnt_one_is_refused() {
    let mut w = Reply::Done.to_words();
    w[0] = 21;
    assert_eq!(Reply::from_words(&w), None);
    let mut w = Reply::Mp3(None).to_words();
    (w[0], w[1], w[2]) = (2, 1153, 2);
    assert_eq!(Reply::from_words(&w), None, "more samples than the buffer");
    let mut w = Reply::Opus(Ok(1)).to_words();
    w[1] = u32::MAX;
    assert_eq!(Reply::from_words(&w), None);
    let mut w = Reply::VorbisHeader(Ok(true)).to_words();
    w[1] = 2;
    assert_eq!(Reply::from_words(&w), None, "a flag of 2");
    let mut w = Reply::Aac(Err(rp_aac::Bad::Broken)).to_words();
    w[1] = 2;
    assert_eq!(Reply::from_words(&w), None, "a fault that isn't one");
    let mut w = State::NONE.to_words();
    w[11] = 9;
    assert_eq!(State::from_words(&w), None, "nine channels");
    for x in [0u32, 1, 0xFFFF_FFFF, 0x8000_0000] {
        assert_eq!(
            Op::from_words(&[x; wire::OP_WORDS]).is_some(),
            x == 0 || x == 1
        );
    }
}

/// A program that leaves garbage for its answer: the call is refused
/// (the shell lets it go), the player's call as it was.
#[test]
fn a_garbage_answer_leaves_the_call_as_it_was() {
    let mut area = new_area();
    let mut pcm: Pcm = [[7; PCM]; 2];
    let mut c = Call::new(Op::Mp3Frame(Bytes { at: 0, len: 4 }), &[1; 8], &mut pcm);
    assert!(!through(&mut area[..], &mut c, |a| {
        a[area::REPLY..area::BYTES].fill(0xA5);
        true
    }));
    assert_eq!(c.reply, Reply::Done);
    assert!(pcm.iter().flatten().all(|&v| v == 7));
}

/// The song of `lib/wma/data/win-44100-2-64.wma2`.
const WMA: Wma = Wma {
    coding: 0x161,
    channels: 2,
    rate: 44_100,
    speed: 8_003,
    block: 2_973,
    setup: [0, 0x88, 0, 0, 0x0F, 0, 0, 0],
};

/// A Windows Media song through the program's area is its decoder's own
/// sound, after a song of another kind as after none; a coding that isn't
/// WMA 1 or 2 is refused.
#[test]
fn wma_crosses_as_its_decoder_gives_it() {
    let song = include_bytes!("../../wma/data/win-44100-2-64.wma2");
    let mut want = Vec::new();
    let c = rp_wma::Config::new(0x161, 2, 44_100, 8_003, 2_973, &WMA.setup).unwrap();
    let (mut d, mut room) = (rp_wma::Decoder::new(), vec![0; rp_wma::ROOM]);
    let mut pcm = [[0i16; PCM]; 2];
    d.start(&mut room, c);
    for b in song.as_chunks::<2_973>().0 {
        for _ in 0..d.packet(&mut room, b) {
            assert!(d.frame(&mut room));
            for from in [0, 1024] {
                d.out16(&room, from, pcm.each_mut().map(|c| &mut c[..]), 1024);
                want.push(pcm);
            }
        }
    }
    let mut ask = |op| {
        let mut c = Call::new(op, song, &mut pcm);
        assert!(in_place(&mut c));
        (c.reply, pcm)
    };
    ask(Op::AlacFrame(Bytes::span(0..900)));
    ask(Op::Restart);
    let pro = Wma {
        coding: 0x162,
        ..WMA
    };
    assert_eq!(ask(Op::WmaStart(pro)).0, Reply::Size(None));
    assert_eq!(ask(Op::WmaStart(WMA)).0, Reply::Size(Some(2048)));
    let mut got = Vec::new();
    for k in 0..song.len() / 2_973 {
        let packet = Bytes::span(k * 2_973..(k + 1) * 2_973);
        let (Reply::Size(Some(frames)), _) = ask(Op::WmaPacket(packet)) else {
            panic!("a packet");
        };
        for _ in 0..frames {
            assert_eq!(ask(Op::WmaFrame).0, Reply::Size(Some(2048)));
            for from in [0, 1024] {
                let codec = Codec::Wma;
                got.push(
                    ask(Op::Out {
                        codec,
                        from,
                        n: 1024,
                    })
                    .1,
                );
            }
        }
    }
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(&want) {
        assert!((0..2).all(|c| g[c][..1024] == w[c][..1024]));
    }
}
