//! Whole films through the engine, drawn by the chip's twin.
//!
//! `testdata/small.*` are ffmpeg's own test pattern and tone, two seconds
//! at 96 x 80 with B pictures (`tools/video/clips.py small`); what the twin
//! draws of such films is held against FFmpeg's pictures by
//! `tools/video/compare.py`.

use rp_drv_mved::{Frame420, twin::Twin, unit::Unit};
use rp_mpeg4::{Decoder, Kind};

use crate::{
    ahead::{Ahead, Fetch, Near},
    clip::{self, Clip, Source, Stream},
    draw::{Frames, SUM, Turn, add, picture},
    play::{Clock, Drawn, Player, Stop, through},
    sound::{Room, Voice},
};

pub(crate) const AVI: &[u8] = include_bytes!("../testdata/small.avi");
pub(crate) const MP4: &[u8] = include_bytes!("../testdata/small.mp4");
pub(crate) const EACH: i64 = 40_000;
pub(crate) const ROOM: usize = 256 * 80 * 3 / 2;

/// What a clip reads its tables in: nothing of another film's in it.
fn room() -> &'static mut [u8] {
    vec![0xEE; clip::ROOM].leak()
}

type Chip = Unit<Twin<Vec<u8>>>;

fn chip(frames: usize) -> Chip {
    Unit::new(Twin::new(vec![0; frames * ROOM]))
}

/// The film's pictures in the order they are shown, by the shortest loop
/// there is.
pub(crate) fn straight(film: &[u8]) -> Vec<u32> {
    let mut file = film;
    let mut clip = Clip::open(&mut file, room()).unwrap();
    let mut decoder = Box::new(Decoder::new());
    decoder.find(clip.video_setup(), &mut 0).unwrap();
    let mut unit = chip(3);
    let (mut past, mut future, mut have) = (0, 1, false);
    let mut out = Vec::new();
    while let Some(p) = clip.next(&mut file) {
        if p.stream != Stream::Video {
            continue;
        }
        let data = &film[p.at as usize..][..p.len as usize];
        let mut from = 0;
        while let Some(vop) = decoder.find(data, &mut from).unwrap() {
            let anchor = vop.kind != Kind::B;
            if anchor {
                if have {
                    out.push(sum(&mut unit, future * ROOM));
                }
                (past, future, have) = (future, past, true);
            }
            let frames = Frames {
                frame: Frame420::new(96, 80).unwrap(),
                turn: Turn::Upright,
                out: if anchor { future } else { 2 } * ROOM,
                past: past * ROOM,
                future: if anchor { past } else { future } * ROOM,
            };
            picture(&mut decoder, &mut unit, data, &vop, &frames, 3 * ROOM).unwrap();
            unit.wait().unwrap();
            if !anchor {
                out.push(sum(&mut unit, 2 * ROOM));
            }
        }
    }
    out.push(sum(&mut unit, future * ROOM));
    out
}

fn sum(unit: &mut Chip, at: usize) -> u32 {
    add(SUM, &unit.port().memory[at..at + ROOM])
}

struct Run {
    /// Each picture shown: its time, when it was shown, its sum.
    shown: Vec<(i64, i64, u32)>,
    counts: crate::play::Counts,
    sound: Vec<i64>,
}

/// Plays `film` from `seek` with a turn every `turn(now)` microseconds,
/// checking that no picture changes while the display has it.
fn play(film: &[u8], frames: usize, seek: Option<i64>, turn: impl Fn(i64) -> i64) -> Run {
    let mut file = film;
    let clip = Clip::open(&mut file, room()).unwrap();
    let mut decoder = Box::new(Decoder::new());
    let mut ring = vec![0; 24 * 1024];
    let bases: Vec<usize> = (0..frames).map(|k| k * ROOM).collect();
    let mut player =
        Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright).unwrap();
    let mut unit = chip(frames);
    let mut now = -EACH;
    if let Some(t) = seek {
        assert!(player.seek(&mut file, t).unwrap() <= t);
        now = t;
    }
    let mut run = Run {
        shown: Vec::new(),
        counts: player.counts,
        sound: Vec::new(),
    };
    let mut on: Vec<(usize, u32)> = Vec::new();
    for _ in 0..20_000 {
        while player.fetch(&mut file) == Fetch::Read {}
        while let Some((t, _)) = player.sound() {
            if t > now {
                break;
            }
            run.sound.push(t);
            player.sound_used();
        }
        // As the owner's loop: whatever fits before the next picture.
        for _ in 0..2 {
            player
                .draw(&mut decoder, &mut unit, frames * ROOM, now)
                .unwrap();
        }
        assert_eq!(unit.port().oddity, None);
        for &(at, was) in &on {
            assert_eq!(sum(&mut unit, at), was, "drawn over while on the plane");
        }
        if let Some(s) = player.show(now) {
            let what = sum(&mut unit, s.at);
            run.shown.push((s.time, now, what));
            on.insert(0, (s.at, what));
            on.truncate(2);
        }
        if player.done() {
            break;
        }
        now += turn(now);
    }
    assert!(player.done(), "{:?} at {now}", player.counts);
    run.counts = player.counts;
    run
}

#[test]
fn every_picture_is_shown_in_order_at_its_time() {
    for film in [AVI, MP4] {
        let want = straight(film);
        assert_eq!(want.len(), 50);
        for frames in [5, 8] {
            let run = play(film, frames, None, |_| EACH / 4);
            assert_eq!(run.counts.shown, 50, "{:?}", run.counts);
            assert_eq!(run.counts.passed + run.counts.unseen, 0);
            for (k, &(time, now, what)) in run.shown.iter().enumerate() {
                assert_eq!(time, k as i64 * EACH, "picture {k}");
                assert!(now - time < EACH, "picture {k} shown at {now}");
                assert_eq!(what, want[k], "picture {k}");
            }
            assert!(run.sound.is_sorted() && run.sound.len() > 70);
        }
    }
}

/// A clock standing before the film's first picture, as the shell's does
/// until one is up (a film's sound may start first): that picture is given
/// all the same, on opening and after a seek; the next waits for its time.
#[test]
fn a_film_whose_pictures_start_late_starts() {
    for film in [AVI, MP4] {
        let mut file = film;
        let clip = Clip::open(&mut file, room()).unwrap();
        let mut decoder = Box::new(Decoder::new());
        let mut ring = vec![0; 24 * 1024];
        let bases: Vec<usize> = (0..6).map(|k| k * ROOM).collect();
        let mut player =
            Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright).unwrap();
        let mut unit = chip(6);
        for seek in [false, true] {
            if seek {
                player.seek(&mut file, 0).unwrap();
            }
            let shown = (0..20).find_map(|_| {
                while player.fetch(&mut file) == Fetch::Read {}
                player.draw(&mut decoder, &mut unit, 6 * ROOM, 0).unwrap();
                player.show(-1)
            });
            assert!(shown.is_some_and(|s| s.time > -1), "seek {seek}: {shown:?}");
            assert_eq!(player.show(-1), None, "seek {seek}");
        }
    }
}

#[test]
fn through_gives_every_picture_once() {
    for film in [AVI, MP4] {
        let mut file = film;
        let clip = Clip::open(&mut file, room()).unwrap();
        let mut decoder = Box::new(Decoder::new());
        let mut ring = vec![0; 24 * 1024];
        let bases: Vec<usize> = (0..6).map(|k| k * ROOM).collect();
        let mut player =
            Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright).unwrap();
        let mut unit = chip(6);
        let mut got = Vec::new();
        let count = through(
            &mut player,
            &mut decoder,
            &mut unit,
            6 * ROOM,
            &mut file,
            |unit, _, s| got.push((s.time, sum(unit, s.at))),
        );
        assert_eq!(count, Ok(50));
        let want: Vec<_> = (0..).map(|k| k * EACH).zip(straight(film)).collect();
        assert_eq!(got, want);
    }
}

/// `clip`'s decoders, for as long as the test.
fn voices() -> Room<'static> {
    Room {
        mp3: Box::leak(Box::new(rp_mp3::Decoder::new())),
        aac: rp_aac::Decoder::make(Box::leak(Box::new(core::mem::MaybeUninit::uninit()))),
        arena: vec![0; rp_aac::ARENA].leak(),
        work: Box::leak(Box::default()),
    }
}

/// How often a sound crosses zero upward each second, its largest sample.
fn tone(s: &[i16], rate: u32) -> (u32, i16) {
    let up = s.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
    let top = s.iter().map(|x| x.saturating_abs()).max().unwrap();
    ((up as f64 * f64::from(rate) / s.len() as f64) as u32, top)
}

#[test]
fn the_sound_is_whole_and_its_own_length() {
    for film in [AVI, MP4] {
        let mut file = film;
        let mut clip = Clip::open(&mut file, room()).unwrap();
        let mut voice = Voice::new(&clip, voices()).unwrap();
        assert_eq!((voice.rate(), voice.channels()), (44_100, 1));
        let (mut all, mut packets, mut last) = (Vec::new(), Vec::new(), 0);
        while let Some(p) = clip.next(&mut file) {
            if p.stream != Stream::Sound {
                continue;
            }
            // Each packet's own time is where its samples start.
            let at = all.len() as i64 * 1_000_000 / 44_100;
            assert!((p.time - at).abs() < 30_000, "{} at {at}", p.time);
            let b = &film[p.at as usize..][..p.len as usize];
            packets.extend_from_slice(b);
            let mut at = 0;
            while let Some(n) = voice.next(b, &mut at) {
                all.extend_from_slice(&voice.samples(0)[..n]);
            }
            last = p.time;
        }
        assert!(last > 1_900_000);
        assert!((86_000..92_000).contains(&all.len()), "{}", all.len());
        // ffmpeg's tone is 440 Hz (its beeps are few), an eighth of full.
        let (hz, top) = tone(&all[8_000..40_000], 44_100);
        assert!(
            (430..520).contains(&hz) && (2_000..8_000).contains(&top),
            "{hz} {top}"
        );
        if clip.sound != clip::Coding::Mp3 {
            continue;
        }
        // The same bytes cut anywhere are the same sound.
        for cut in [1, 7, 104, 1_000, 5_000] {
            let mut voice = Voice::new(&clip, voices()).unwrap();
            let mut got = Vec::new();
            for b in packets.chunks(cut) {
                let mut at = 0;
                while let Some(n) = voice.next(b, &mut at) {
                    got.extend_from_slice(&voice.samples(0)[..n]);
                }
            }
            assert!(got == all, "cut by {cut}: {} of {}", got.len(), all.len());
        }
    }
}

#[test]
fn damaged_sound_never_stops_or_takes_the_place_of_time() {
    let mut seed = 0x0440_1105_u32;
    for film in [AVI, MP4] {
        let mut file = film;
        let mut clip = Clip::open(&mut file, room()).unwrap();
        let mut voice = Voice::new(&clip, voices()).unwrap();
        let mut made = 0;
        while let Some(p) = clip.next(&mut file) {
            if p.stream != Stream::Sound {
                continue;
            }
            let mut b = film[p.at as usize..][..p.len as usize].to_vec();
            for _ in 0..if b.len() > 8 { 3 } else { 0 } {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // The header kept: a lost one is another frame's length.
                let at = 4 + (seed >> 8) as usize % (b.len() - 4);
                b[at] = seed as u8;
            }
            let mut at = 0;
            while let Some(n) = voice.next(&b, &mut at) {
                assert!(n <= crate::sound::MOST && voice.samples(0).len() >= n);
                made += n;
            }
        }
        assert!((86_000..92_000).contains(&made), "{made}");
    }
}

#[test]
fn the_file_kinds_agree() {
    assert_eq!(straight(AVI), straight(MP4));
}

#[test]
fn a_slow_machine_passes_over_b_pictures_and_keeps_time() {
    // A turn every 1.6 pictures: two pictures a turn are drawn at most.
    let run = play(AVI, 8, None, |_| EACH * 16 / 10);
    let c = run.counts;
    assert!(c.passed + c.unseen > 0 && c.shown >= 28, "{c:?}");
    assert_eq!(c.shown + c.passed + c.unseen + c.jumped, 50, "{c:?}");
    for w in run.shown.windows(2) {
        assert!(w[0].0 < w[1].0, "in order");
    }
    for &(time, now, _) in &run.shown {
        assert!(now - time <= 3 * EACH, "{time} shown at {now}");
    }
}

#[test]
fn a_long_stall_jumps_to_a_key_picture_and_is_right_again() {
    let want = straight(MP4);
    let run = play(MP4, 6, None, |now| {
        if (400_000..440_000).contains(&now) {
            1_000_000
        } else {
            EACH / 4
        }
    });
    assert!(run.counts.jumped > 0, "{:?}", run.counts);
    let after: Vec<_> = run.shown.iter().filter(|s| s.1 > 1_500_000).collect();
    assert!(after.len() > 8, "{:?}", run.shown);
    for s in after {
        assert_eq!(s.2, want[(s.0 / EACH) as usize], "picture at {}", s.0);
        assert!(s.1 - s.0 < 2 * EACH, "{} shown at {}", s.0, s.1);
    }
}

#[test]
fn a_seek_shows_the_picture_asked_for() {
    for film in [AVI, MP4] {
        let want = straight(film);
        for k in 0..50 {
            let run = play(film, 6, Some(k * EACH), |_| 1_000);
            let first = run.shown[0];
            assert_eq!(first.0, k * EACH, "{:?} {:?}", &film[..4], run.counts);
            assert_eq!(first.2, want[k as usize], "picture {k}");
            assert_eq!(run.shown.len(), 50 - k as usize, "from {k}");
            // A time inside a picture is that picture, not the next.
            let run = play(film, 6, Some(k * EACH + EACH / 2), |_| 500);
            assert_eq!(run.shown[0].0, k * EACH);
            assert_eq!(run.shown[0].2, want[k as usize], "inside picture {k}");
        }
    }
}

/// `small.avi` with each P picture and the B picture after it in one
/// packet and an empty picture where the B was: how DivX and early Xvid
/// wrote B pictures into AVI.
fn packed() -> Vec<u8> {
    let mut file = AVI;
    let mut clip = Clip::open(&mut file, room()).unwrap();
    let mut pictures: Vec<Vec<u8>> = Vec::new();
    while let Some(p) = clip.next(&mut file) {
        if p.stream == Stream::Video {
            pictures.push(AVI[p.at as usize..][..p.len as usize].to_vec());
        }
    }
    let kind = |b: &[u8]| {
        let at = b.windows(4).position(|w| w == [0, 0, 1, 0xB6]).unwrap();
        b[at + 4] >> 6
    };
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut k = 0;
    while k < pictures.len() {
        let mut group = vec![pictures[k].clone()];
        k += 1;
        while k < pictures.len() && kind(&pictures[k]) == 2 {
            group.push(pictures[k].clone());
            k += 1;
        }
        if group.len() > 1 {
            // P B1 | B2 | empty.
            let b = group.remove(1);
            group[0].extend(b);
            // A P picture of no time, marker, a 5-bit time, marker, not
            // coded; then filled up.
            group.push(vec![0, 0, 1, 0xB6, 0b0101_0000, 0b0101_1111]);
        }
        out.extend(group);
    }
    let head = clip.video_setup().len();
    assert_eq!(head, 0, "ffmpeg keeps the headers in the first picture");
    let list = AVI.windows(4).position(|w| w == b"movi").unwrap();
    let mut film = AVI[..list + 4].to_vec();
    for p in out {
        film.extend(b"00dc");
        film.extend((p.len() as u32).to_le_bytes());
        film.extend(&p);
        if p.len() % 2 == 1 {
            film.push(0);
        }
    }
    film
}

#[test]
fn two_pictures_in_a_packet_keep_their_times() {
    let film = packed();
    let want = straight(AVI);
    let run = play(&film, 6, None, |_| EACH / 4);
    assert_eq!(run.shown.len(), 50, "{:?}", run.counts);
    for (k, s) in run.shown.iter().enumerate() {
        assert_eq!((s.0, s.2), (k as i64 * EACH, want[k]), "picture {k}");
    }
}

#[test]
fn damage_never_stops_the_engine_or_leaves_it_waiting() {
    let mut seed = 0x2700_6001_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let (mut opened, mut ended) = (0, 0);
    for round in 0..240 {
        let mut film = if round % 2 == 0 { AVI } else { MP4 }.to_vec();
        // Every third round the headers too.
        let from = if round % 3 == 0 { 0 } else { 6_000 };
        for _ in 0..1 + next() % 40 {
            let at = from + next() as usize % (film.len() - from);
            film[at] = next() as u8;
        }
        if round % 5 == 0 {
            film.truncate(next() as usize % film.len());
        }
        let mut file = &film[..];
        let Ok(clip) = Clip::open(&mut file, room()) else {
            continue;
        };
        opened += 1;
        let mut decoder = Box::new(Decoder::new());
        let mut ring = vec![0; 24 * 1024];
        let bases: Vec<usize> = (0..6).map(|k| k * ROOM).collect();
        let Ok(mut player) =
            Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright)
        else {
            continue;
        };
        let mut unit = chip(6);
        if round % 4 == 0 {
            let _ = player.seek(&mut file, i64::from(next() % 2_000_000));
        }
        // A broken time may lie years ahead: the clock follows it.
        let mut now = 0;
        for turn in 0..3_000 {
            while player.fetch(&mut file) == Fetch::Read {}
            while player.sound().is_some() {
                player.sound_used();
            }
            match player.draw(&mut decoder, &mut unit, 6 * ROOM, now) {
                Err(Stop::Unit(e)) => panic!("round {round}: {e:?}"),
                Err(_) => break,
                Ok(Drawn::Full) => now = player.next().expect("a full pool has a picture"),
                Ok(Drawn::End) => now = player.next().unwrap_or(now),
                Ok(_) => now += EACH,
            }
            let _ = player.show(now);
            if player.done() {
                ended += 1;
                break;
            }
            assert!(turn < 2_999, "round {round}: {:?}", player.counts);
        }
    }
    assert!(opened > 120 && ended > 60, "{opened} opened, {ended} ended");
}

#[test]
fn the_window_reads_the_file_seldom_and_right() {
    struct Slow<'a>(&'a [u8], u32);
    impl Source for Slow<'_> {
        fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
            self.1 += 1;
            Source::read(&mut self.0, at, out)
        }
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
    }
    let count = |mut file: &mut dyn FnMut(u64, &mut [u8]) -> bool| {
        struct F<'a>(&'a mut dyn FnMut(u64, &mut [u8]) -> bool);
        impl Source for F<'_> {
            fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
                (self.0)(at, out)
            }
            fn len(&self) -> u64 {
                AVI.len() as u64
            }
        }
        let mut f = F(&mut file);
        let mut clip = Clip::open(&mut f, room()).unwrap();
        let mut all = Vec::new();
        while let Some(p) = clip.next(&mut f) {
            let mut b = vec![0; p.len as usize];
            assert!(f.read(p.at, &mut b));
            all.extend(b);
        }
        all
    };
    let mut plain = Slow(AVI, 0);
    let a = count(&mut |at, out| plain.read(at, out));
    let mut window = [0; 8 * 1024];
    let mut near = Near::new(AVI, &mut window);
    let b = count(&mut |at, out| near.read(at, out));
    assert!(a == b);
    assert!(
        near.reads < 12 && plain.1 > 250,
        "{} {}",
        near.reads,
        plain.1
    );
    assert!(!near.read(AVI.len() as u64 - 2, &mut [0; 3]));
    assert!(!near.read(u64::MAX, &mut [0; 3]));
}

#[test]
fn the_ring_never_gives_back_other_bytes() {
    // The two streams used at uneven speeds, round the ring many times.
    for size in [16 * 1024, 17_777, 40_000] {
        let mut file = AVI;
        let mut clip = Clip::open(&mut file, room()).unwrap();
        let mut again = Clip::open(&mut file, room()).unwrap();
        let mut bytes = vec![0; size];
        let mut ring = Ahead::new(&mut bytes);
        let mut turn = 0u32;
        let mut expect = [Vec::new(), Vec::new()];
        while let Some(p) = again.next(&mut file) {
            // An empty packet (ffmpeg's own filler) is never held.
            if p.len == 0 {
                continue;
            }
            expect[p.stream as usize].push((p.time, &AVI[p.at as usize..][..p.len as usize]));
        }
        let mut used = [0; 2];
        loop {
            let got = ring.fetch(&mut clip, &mut file);
            turn += 1;
            for s in [Stream::Video, Stream::Sound] {
                // The slower stream catches up when the ring is full.
                if got == Fetch::Read && !turn.is_multiple_of(3 + 4 * s as u32) {
                    continue;
                }
                if let Some((t, b)) = ring.peek(s, 0) {
                    assert_eq!((t, b), expect[s as usize][used[s as usize]]);
                    used[s as usize] += 1;
                    ring.used(s);
                }
            }
            if got == Fetch::End && ring.count() == 0 {
                break;
            }
        }
        assert_eq!(used, [expect[0].len(), expect[1].len()]);
    }
}

#[test]
fn the_clock_follows_the_sound_without_shaking() {
    let mut c = Clock::at(5_000);
    assert_eq!(c.now(1_000_000), 5_000);
    c.run(1_000_000);
    // The mixer's position in 10 ms steps, its rate 0.1 % off the wall's.
    let mut last = 5_000;
    for k in 1..3_000i64 {
        let wall = 1_000_000 + k * 7_000;
        let heard = 5_000 + k * 7_007 / 10_000 * 10_000;
        c.heard(wall, heard);
        let now = c.now(wall);
        assert!(now > last, "never back");
        assert!((now - (5_000 + k * 7_007)).abs() < 12_000, "{k}: {now}");
        last = now;
    }
    c.heard(23_000_000, 90_000_000);
    assert_eq!(c.now(23_000_000), 90_000_000);
    c.hold(23_000_000);
    assert_eq!(c.now(50_000_000), 90_000_000);
}

/// A film's pictures, turned by the decoder and then turned back here
/// pixel by pixel.
fn turned_back(film: &[u8], turn: Turn, textbook: bool) -> Vec<Vec<u8>> {
    let mut file = film;
    let mut clip = Clip::open(&mut file, room()).unwrap();
    let mut decoder = Box::new(Decoder::new());
    decoder.find(clip.video_setup(), &mut 0).unwrap();
    let (w, h) = turn.size(96, 80);
    let f = Frame420::new(w, h).unwrap();
    let room = f.bytes();
    let mut unit = Unit::new(Twin::new(vec![0; 3 * room]));
    unit.port().textbook = textbook;
    let (mut past, mut future) = (0, 1);
    let mut out = Vec::new();
    while let Some(p) = clip.next(&mut file) {
        if p.stream != Stream::Video {
            continue;
        }
        let data = &film[p.at as usize..][..p.len as usize];
        let mut from = 0;
        while let Some(vop) = decoder.find(data, &mut from).unwrap() {
            let anchor = vop.kind != Kind::B;
            if anchor {
                (past, future) = (future, past);
            }
            let frames = Frames {
                frame: f,
                turn,
                out: if anchor { future } else { 2 } * room,
                past: past * room,
                future: if anchor { past } else { future } * room,
            };
            picture(&mut decoder, &mut unit, data, &vop, &frames, 3 * room).unwrap();
            unit.wait().unwrap();
            assert_eq!(unit.port().oddity, None);
            let m = &unit.port().memory[frames.out..][..room];
            let s = f.stride as usize;
            let mut back = Vec::new();
            for (at, w, h) in [
                (0, 96, 80),
                (f.chroma(), 48, 40),
                (f.chroma() + s / 2, 48, 40),
            ] {
                for y in 0..h {
                    for x in 0..w {
                        let (x, y) = match turn {
                            Turn::Upright => (x, y),
                            Turn::Right => (h - 1 - y, x),
                            Turn::Left => (y, w - 1 - x),
                        };
                        back.push(m[at + y * s + x]);
                    }
                }
            }
            out.push(back);
        }
    }
    out
}

#[test]
fn a_film_drawn_turned_is_the_film_turned() {
    // By a transform that is the same turned, not a byte differs. The
    // chip's rounds its rows and its columns apart, so a turned film is a
    // level off here and there, as run night-mved-s10-0001 has it.
    for (textbook, most) in [(true, 0), (false, 2)] {
        let want = turned_back(MP4, Turn::Upright, textbook);
        for turn in [Turn::Right, Turn::Left] {
            let got = turned_back(MP4, turn, textbook);
            assert_eq!(got.len(), want.len());
            let far = got.iter().flatten().zip(want.iter().flatten());
            let far = far.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(far <= most, "{turn:?}: {far} off");
        }
    }
}

#[test]
fn a_player_and_a_voice_are_small_enough_to_move() {
    // An image's stack is 16 KB; these are returned by value.
    assert!(
        size_of::<Player<'_>>() < 2_048,
        "{}",
        size_of::<Player<'_>>()
    );
    assert!(size_of::<Voice<'_>>() < 256);
}
