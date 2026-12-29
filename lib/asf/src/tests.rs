//! Two generated files, held against what FFmpeg 7 reads from them:
//! `ffmpeg -c copy -f data` for the bytes, `ffprobe -show_entries packet`
//! for the times.

use super::*;

const TONES: &[u8] = include_bytes!("../data/tones.wma");
const FILM: &[u8] = include_bytes!("../data/film.wmv");

/// A frame: its stream, time, key and bytes.
type Frame = (u8, u32, bool, Vec<u8>);

/// Whole frames from packet `from` on.
fn frames(asf: &Asf, mut file: &[u8], from: u32) -> Vec<Frame> {
    let bytes = file;
    let mut walk = asf.walk(from);
    let mut under: Vec<Option<Frame>> = vec![None; 128];
    let mut out = Vec::new();
    while let Some(p) = walk.next(asf, &mut file) {
        let u = &mut under[usize::from(p.stream)];
        if p.from == 0 {
            *u = Some((p.stream, p.time, p.key, Vec::new()));
        }
        let Some(f) = u else { continue };
        assert_eq!(f.3.len(), p.from as usize);
        f.3.extend(&bytes[p.at as usize..][..p.len as usize]);
        if f.3.len() == p.size as usize {
            out.extend(u.take());
        }
    }
    out
}

fn crc(bytes: impl IntoIterator<Item = u8>) -> u32 {
    !bytes.into_iter().fold(!0, |c, b| {
        (0..8).fold(c ^ u32::from(b), |c, _| {
            c >> 1 ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}

#[test]
fn every_frame_is_the_one_ffmpeg_reads() {
    let song = Asf::open(&mut { TONES }).unwrap();
    let film = Asf::open(&mut { FILM }).unwrap();
    let s = song.sound.unwrap();
    assert_eq!((s.coding, s.channels, s.rate), (0x161, 2, 44_100));
    assert_eq!((s.speed, s.block), (8_000, 371));
    assert_eq!(s.setup.bytes().len(), 10);
    assert!(song.pictures.is_none());
    assert!((2_950..3_150).contains(&song.length), "{}", song.length);
    let s = film.sound.unwrap();
    assert_eq!((s.coding, s.channels, s.rate), (0x160, 1, 22_050));
    assert_eq!(s.setup.bytes().len(), 4);
    let p = film.pictures.unwrap();
    assert_eq!((&p.coding, p.width, p.height), (b"WMV2", 96, 80));
    for (asf, file, number, count, len, sum) in [
        (
            &song,
            TONES,
            song.sound.unwrap().number,
            65,
            24_115,
            0xade0_588a,
        ),
        (&film, FILM, s.number, 44, 8_140, 0xc639_08b8),
        (&film, FILM, p.number, 50, 14_994, 0x7850_8dc7),
    ] {
        let mut all = frames(asf, file, 0);
        all.retain(|f| f.0 == number);
        assert_eq!(all.len(), count);
        assert!(all.is_sorted_by_key(|f| f.1));
        // (whether a sound's frame needs others the file doesn't say)
        if asf.pictures.is_some_and(|p| p.number == number) {
            for (k, f) in all.iter().enumerate() {
                assert!(f.1.abs_diff(46 + 40 * k as u32) <= 1, "{k}: {}", f.1);
                assert_eq!(f.2, k % 12 == 0, "{k}");
            }
        } else {
            assert_eq!(all[0].1, 0);
        }
        let bytes: Vec<u8> = all.into_iter().flat_map(|f| f.3).collect();
        assert_eq!((bytes.len(), crc(bytes)), (len, sum));
    }
}

#[test]
fn a_time_is_found_with_few_reads() {
    struct Counted<'a>(&'a [u8], u32);
    impl Source for Counted<'_> {
        fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
            self.1 += 1;
            self.0.read(at, out)
        }
        fn size(&self) -> u64 {
            self.0.size()
        }
    }
    for file in [TONES, FILM] {
        let asf = Asf::open(&mut { file }).unwrap();
        for number in [asf.sound.map(|s| s.number), asf.pictures.map(|p| p.number)] {
            let Some(number) = number else { continue };
            let mut walk = asf.walk(0);
            let starts: Vec<(u32, u32)> = core::iter::from_fn(|| walk.next(&asf, &mut { file }))
                .filter(|p| p.stream == number && p.from == 0)
                .map(|p| (p.packet, p.time))
                .collect();
            for time in (0..3_300).step_by(37) {
                let mut counted = Counted(file, 0);
                let got = asf.find(&mut counted, number, time);
                // The last whose first start is not after the time.
                let first = |n: u32| starts.iter().find(|s| s.0 == n).map(|s| s.1);
                let want = (0..asf.count())
                    .rfind(|n| first(*n).is_some_and(|t| t <= time))
                    .unwrap_or(0);
                assert_eq!(got, want, "{time}");
                assert!(counted.1 < 400, "{}", counted.1);
            }
        }
    }
}

#[test]
fn its_notes_are_read() {
    let asf = Asf::open(&mut { TONES }).unwrap();
    let mut got = Vec::new();
    asf.notes(&mut { TONES }, |note, value, at, len| {
        let b = &TONES[at as usize..][..len as usize];
        let units: Vec<u16> = b
            .as_chunks()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        assert_eq!(value, Value::Words);
        let words = String::from_utf16(&units).unwrap();
        got.push((note, words.trim_end_matches('\0').to_owned()));
    });
    for want in [
        (Note::Title, "Two Tones"),
        (Note::Artist, "RetroPane"),
        (Note::Album, "Test Album"),
        (Note::AlbumArtist, "Various"),
        (Note::Genre, "Test"),
        (Note::Track, "7"),
    ] {
        assert!(
            got.iter().any(|g| (g.0, &g.1[..]) == want),
            "{want:?}: {got:?}"
        );
    }
}

#[test]
fn a_protected_file_and_others_say_so() {
    let mut locked = TONES.to_vec();
    let at = TONES.windows(16).position(|w| w == NAMED).unwrap();
    locked[at..at + 16].copy_from_slice(&LOCKED[0]);
    assert_eq!(Asf::open(&mut &locked[..]).err(), Some(Error::Locked));
    assert_eq!(
        Asf::open(&mut &b"RIFFxxxxWAVEfmt "[..]).err(),
        Some(Error::Kind)
    );
    assert_eq!(Asf::open(&mut &TONES[..200]).err(), Some(Error::Read));
    assert!(Asf::is(TONES) && !Asf::is(&TONES[1..]));
}

#[test]
fn a_spread_block_is_a_block_put_back() {
    let mut sound = Asf::open(&mut { TONES }).unwrap().sound.unwrap();
    assert!(!sound.spread());
    for (span, across, chunk) in [(3, 4, 10), (2, 9, 1), (8, 6, 7), (5, 5, 3), (4, 2, 6)] {
        sound.spread = Some(Spread {
            span: span as u32,
            packet: (across * chunk) as u32,
            chunk: chunk as u32,
        });
        let plain: Vec<u8> = (0..span * across * chunk).map(|k| k as u8).collect();
        // Row by row out of a table written column by column.
        let mut b: Vec<u8> = (0..plain.len())
            .map(|k| {
                let (part, off) = (k / chunk, k % chunk);
                plain[(part % across * span + part / across) * chunk + off]
            })
            .collect();
        let mut short = b[1..].to_vec();
        sound.settle(&mut b);
        assert_eq!(b, plain, "{span} {across} {chunk}");
        sound.settle(&mut short);
        assert_ne!(short, plain[1..], "a part of an object is left as it is");
    }
}

/// A file whose bytes come a piece at a time reads as one that is all there.
#[test]
fn a_file_that_comes_in_pieces_reads_the_same() {
    struct Part<'a>(&'a [u8], u64, Option<u64>);
    impl Source for Part<'_> {
        fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
            let end = at + out.len() as u64;
            if end > self.1 && end <= self.size() {
                self.2 = Some(end);
                return false;
            }
            self.0.read(at, out)
        }
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
    }
    for file in [TONES, FILM] {
        let whole = Asf::open(&mut { file }).unwrap();
        let mut f = Part(file, 0, None);
        let (mut asf, mut at) = (Asf::NONE, Some(FIRST));
        while let Some(here) = at {
            let mut next = asf;
            let got = next.part(&mut f, here);
            if let Some(end) = f.2.take() {
                f.1 = end;
            } else {
                (asf, at) = (next, got.unwrap());
            }
        }
        assert_eq!((asf.length, asf.count()), (whole.length, whole.count()));
        let (mut all, mut walk) = (whole.walk(0), asf.walk(0));
        loop {
            let place = walk.place(&asf);
            let mut next = walk;
            let met = next.step(&asf, &mut f);
            if let Some(end) = f.2.take() {
                assert!(end > place, "no byte before the place is asked for");
                f.1 = end;
                continue;
            }
            walk = next;
            match met {
                Some(None) => {}
                Some(p) => assert_eq!(p, all.next(&whole, &mut { file })),
                None => break,
            }
        }
        assert_eq!(all.next(&whole, &mut { file }), None);
    }
}

/// Small frames packed in one piece, times counted up; and a lone packet
/// that says less than its size.
#[test]
fn grouped_frames_come_one_by_one() {
    let mut asf = Asf::open(&mut { TONES }).unwrap();
    (asf.size, asf.first, asf.count, asf.early) = (64, 0, 1, 1_000);
    // Error correction, one-byte length and filling; then the piece's
    // numbers: a byte, a word, a byte.
    let mut p = vec![0x82, 0, 0, 0x28, 0x19, 60, 5];
    p.extend([0; 6]);
    p.extend([0x83, 9, 0xE8, 0x07, 1, 20]);
    p.extend([2, 0xAA, 0xAB, 3, 0xBA, 0xBB, 0xBC, 0]);
    p.resize(64, 0xEE);
    let mut walk = asf.walk(0);
    let mut next = || walk.next(&asf, &mut &p[..]);
    let a = next().unwrap();
    assert_eq!(
        (a.stream, a.key, a.time, a.size, a.from),
        (3, true, 1_024, 2, 0)
    );
    assert_eq!(p[a.at as usize..][..2], [0xAA, 0xAB]);
    let b = next().unwrap();
    assert_eq!((b.time, b.len, p[b.at as usize]), (1_044, 3, 0xBA));
    assert_eq!(next(), None);
}

#[test]
fn damaged_files_end_and_stay_in_themselves() {
    let mut seed = 0x1234_5678u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    let mut opened = 0;
    for round in 0..4_000 {
        let mut file = [TONES, FILM][round % 2].to_vec();
        // Every other round only its packets.
        let from = if round % 4 < 2 { 0 } else { 1_100 };
        for _ in 0..1 + next() % 30 {
            let at = from + next() % (file.len() - from);
            file[at] = [0, 0xFF, 0x82, next() as u8][next() % 4];
        }
        file.truncate(file.len() - next() % 5 * file.len() / 8);
        let Ok(asf) = Asf::open(&mut &file[..]) else {
            continue;
        };
        opened += 1;
        let mut walk = asf.walk(next() as u32 % 9);
        let mut count = 0;
        while let Some(p) = walk.next(&asf, &mut &file[..]) {
            assert!(p.at + u64::from(p.len) <= file.len() as u64);
            assert!(p.from + p.len <= p.size && p.len > 0);
            count += 1;
            assert!(count < 100_000);
        }
        let found = asf.find(&mut &file[..], 1, next() as u32 % 5_000);
        assert!(found <= asf.count());
        asf.notes(&mut &file[..], |_, _, at, len| {
            assert!(at + u64::from(len) <= file.len() as u64 * 2);
        });
        if let Some(s) = asf.sound {
            s.settle(&mut vec![0; next() % 20_000]);
            if let Some(k) = s.spread {
                s.settle(&mut vec![0; (k.span * k.packet) as usize]);
            }
        }
    }
    assert!(opened > 1_500, "{opened}");
}
