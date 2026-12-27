use super::*;
use std::{string::String, vec, vec::Vec};

fn piece(k: Kind, ask: u8, last: bool, d: &[u8]) -> Vec<u8> {
    let mut v = head(k, ask, last, d.len()).to_vec();
    v.extend(d);
    v
}

/// Every part of `b`, given `cut` bytes at a time, joined by message.
fn all(b: &[u8], cut: usize) -> Result<Vec<(Kind, u8, Vec<u8>)>, Bad> {
    let (mut p, mut out, mut open) = (Parts::new(), Vec::new(), Vec::<(Kind, u8, Vec<u8>)>::new());
    for c in b.chunks(cut) {
        let mut at = 0;
        while at < c.len() {
            let (n, part) = p.next(&c[at..])?;
            at += n;
            let Some(q) = part else { continue };
            let i = open.iter().position(|o| (o.0, o.1) == (q.kind, q.ask));
            let i = i.unwrap_or_else(|| {
                open.push((q.kind, q.ask, vec![]));
                open.len() - 1
            });
            open[i].2.extend(q.data);
            if q.end {
                out.push(open.remove(i));
            }
        }
    }
    assert!(open.is_empty());
    Ok(out)
}

#[test]
fn messages_come_whole_however_the_bytes_are_cut() {
    let page = [b'p'; PIECE + 300];
    let mut b = piece(Kind::Page, 7, false, &page[..PIECE]);
    // the sound goes between a page's pieces
    b.extend(piece(Kind::Sound, 0, true, b"frame one"));
    b.extend(piece(Kind::Page, 7, true, &page[PIECE..]));
    b.extend(piece(Kind::Cover, 9, true, b""));
    b.extend(piece(Kind::No, 8, true, b"why"));
    let want = vec![
        (Kind::Sound, 0, b"frame one".to_vec()),
        (Kind::Page, 7, page.to_vec()),
        (Kind::Cover, 9, vec![]),
        (Kind::No, 8, b"why".to_vec()),
    ];
    for cut in [1, 2, 3, 4, 5, 6, 7, 64, 1000, b.len()] {
        assert_eq!(all(&b, cut).as_ref(), Ok(&want), "{cut}");
    }
}

#[test]
fn a_stream_not_ours_ends_the_connection() {
    for bad in [
        &b"HTTP/1.0 403"[..],
        &[b'A', 0, 2, 1, 0],
        &[b'A', 0, 1, 0xFF, 0xFF],
    ] {
        let mut p = Parts::new();
        assert_eq!(p.next(bad), Err(Bad));
        // and stays ended
        assert_eq!(p.next(&[0xFF; 8]), Err(Bad));
    }
}

#[test]
fn every_ask_reads_back_as_it_was_written() {
    let u = "spotify:track:4aawyAB9vmqN3uQ7FjRGTy";
    for d in [
        Do::Sound(true),
        Do::Sound(false),
        Do::Page("l=search&q=a%20b&from=10"),
        Do::Cover("https://i.scdn.co/image/ab67"),
        Do::Play { uri: u, of: "" },
        Do::Play {
            uri: u,
            of: "spotify:playlist:37i9",
        },
        Do::Resume,
        Do::Pause,
        Do::Next,
        Do::Prev,
        Do::Seek(u32::MAX),
        Do::Seek(0),
        Do::Shuffle(true),
        Do::Repeat(2),
        Do::Queue(u),
        Do::Add {
            uri: u,
            to: "liked",
        },
        Do::Rec {
            name: "Screen%20Recording%202026-12-17%20101500.rpcap",
            size: 4_710_461,
        },
        Do::Bit {
            from: 4_710_221,
            data: "AAEC",
        },
    ] {
        let mut b = [0u8; LINE];
        let n = d.line(200, &mut b).unwrap();
        let l = core::str::from_utf8(&b[..n]).unwrap();
        assert_eq!(
            Do::read(l.strip_suffix('\n').unwrap()),
            Some((200, d)),
            "{l}"
        );
    }
}

#[test]
fn a_word_never_becomes_a_second_ask() {
    let mut b = [0u8; LINE];
    for w in ["a b", "a\nb", "a\tb", "a\x7f"] {
        assert_eq!(Do::Page(w).line(1, &mut b), None, "{w:?}");
        assert_eq!(Do::Play { uri: "u", of: w }.line(1, &mut b), None);
    }
    assert_eq!(Do::Page(&"x".repeat(LINE)).line(1, &mut b), None);
    for bad in [
        "",
        "1",
        "x pause",
        "300 pause",
        "1 stop",
        "1 pause now",
        "1 sound",
        "1 sound 2",
        "1 repeat 3",
        "1 seek -1",
        "1 page",
        "1 page ",
        "1 play a b c",
    ] {
        assert_eq!(Do::read(bad), None, "{bad:?}");
    }
}

#[test]
fn the_state_reads_back_as_it_was_written() {
    let s = State {
        there: true,
        playing: true,
        at: 61_000,
        long: 200_000,
        shuffle: true,
        repeat: 2,
        uri: "spotify:track:1",
        name: "One, Two",
        by: "A \u{e9}",
        album: "",
        cover: "https://i/300",
    };
    for s in [s, State::default()] {
        let mut b = [0u8; 512];
        let n = s.line(&mut b).unwrap();
        assert_eq!(State::read(core::str::from_utf8(&b[..n]).unwrap()), Some(s));
        assert_eq!(s.line(&mut [0u8; 12]), None);
    }
    let tab = State { name: "a\tb", ..s };
    assert_eq!(tab.line(&mut [0u8; 512]), None);
    let l: String = "1\t1\t0\t0\t0\t3\t\t\t\t\t".into();
    assert_eq!(State::read(&l), None);
    assert_eq!(State::read("1\t1"), None);
}

/// The organizer's messages come back as they went, and a line damaged is
/// refused or says something else, never read past its end.
#[test]
fn the_organizers_lines_come_back() {
    use live::{BITE, bytes, place, unwords, words};
    let data: Vec<u8> = (0..BITE as u32 + 3).map(|i| (i * 151) as u8).collect();
    let mut b = [0u8; LINE];
    for n in (0..8).chain([BITE - 1, BITE]) {
        let mut w = [0u8; LINE];
        let t = words(&data[..n], &mut w).unwrap();
        let mut back = Vec::new();
        assert!(unwords(t, |b| back.push(b)));
        assert_eq!(back, data[..n]);
        if n > 0 {
            let d = Do::Tail {
                from: u32::MAX,
                data: t,
            };
            let k = d.line(255, &mut b).expect("the longest fits a line");
            let line = core::str::from_utf8(&b[..k - 1]).unwrap();
            assert_eq!(Do::read(line), Some((255, d)));
        }
    }
    for (level, dock) in [(0, false), (100, true)] {
        let d = Do::Battery { level, dock };
        let k = d.line(3, &mut b).unwrap();
        assert_eq!(
            Do::read(core::str::from_utf8(&b[..k - 1]).unwrap()),
            Some((3, d))
        );
    }
    assert_eq!(Do::read("3 battery own 101"), None);
    assert!(!unwords("AAAAA", |_| {}) && !unwords("A B", |_| {}));
    let at = [1, u32::MAX, 7];
    let d = Do::Stand {
        at,
        card: 0xFFFF_FFFF,
    };
    let k = d.line(3, &mut b).unwrap();
    let line = core::str::from_utf8(&b[..k - 1]).unwrap();
    assert_eq!(Do::read(line), Some((3, d)));
    for cut in 0..line.len() {
        if let Some((_, Do::Stand { at: a, .. })) = Do::read(&line[..cut]) {
            assert_eq!(a, at, "only the card's number can be cut short");
        }
    }
    let m = [&bytes(at)[..], b"rest"].concat();
    assert_eq!(place(&m), Some((at, &b"rest"[..])));
    assert_eq!(place(&m[..11]), None);
}
