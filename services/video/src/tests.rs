//! Whole films through the engine, drawn by the chip's twin.
//!
//! `testdata/small.*` are ffmpeg's own test pattern and tone, two seconds
//! at 96 x 80 with B pictures (`tools/video/clips.py small`); what the twin
//! draws of such films is held against FFmpeg's pictures by
//! `tools/video/compare.py`.

use rp_drv_mved::{
    Frame420,
    twin::Twin,
    unit::{Fault, Fed, Unit},
};
use rp_mpeg4::{Kind, Macroblock};

use crate::{
    ahead::{Ahead, Fetch, Near},
    clip::{self, Clip, Source, Stream},
    draw::{Frames, Painter, Ready, SUM, Turn, add},
    feed,
    parse::Decoder,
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
    decoder
        .begin(clip.video, clip.size, clip.video_setup())
        .unwrap();
    let mut work = vec![0; decoder.work()];
    let packets: Vec<Vec<u8>> = if clip.in_pieces() || film.starts_with(&WINDOWS[..4]) {
        let [video, _] = joined(film, 512 * 1024, None);
        video.into_iter().map(|p| p.1).collect()
    } else {
        let mut all = Vec::new();
        while let Some(p) = clip.next(&mut file) {
            if p.stream == Stream::Video {
                all.push(film[p.at as usize..][..p.len as usize].to_vec());
            }
        }
        all
    };
    let mut unit = chip(3);
    let (mut past, mut future, mut have) = (0, 1, false);
    let mut out = Vec::new();
    for data in &packets {
        let mut from = 0;
        while let Some(vop) = decoder.find(data, &mut from).unwrap() {
            let anchor = vop.kind != Kind::B && !vop.spare;
            if have && (anchor || vop.spare) {
                out.push(sum(&mut unit, future * ROOM));
                have = false;
            }
            if anchor {
                (past, future, have) = (future, past, true);
            }
            let frames = Frames {
                frame: Frame420::new(96, 80).unwrap(),
                turn: Turn::Upright,
                out: if anchor { future } else { 2 } * ROOM,
                past: if vop.spare { future } else { past } * ROOM,
                future: if anchor { past } else { future } * ROOM,
            };
            decoder
                .picture(&mut unit, data, &vop, &frames, 3 * ROOM, &mut work)
                .unwrap();
            unit.wait().unwrap();
            if !anchor {
                out.push(sum(&mut unit, 2 * ROOM));
            }
        }
    }
    if have {
        out.push(sum(&mut unit, future * ROOM));
    }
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
    play_in(ROOM, film, frames, seek, turn)
}

/// [`play`] in frames of `each` bytes.
fn play_in(
    each: usize,
    film: &[u8],
    frames: usize,
    seek: Option<i64>,
    turn: impl Fn(i64) -> i64,
) -> Run {
    let mut file = film;
    let clip = Clip::open(&mut file, room()).unwrap();
    let ring = if clip.in_pieces()
        || matches!(
            clip.video,
            clip::Coding::Nine | clip::Coding::Microsoft(_) | clip::Coding::Jpeg
        ) {
        96
    } else {
        24
    };
    let mut decoder = Box::new(Decoder::new());
    let mut ring = vec![0; ring * 1024];
    let bases: Vec<usize> = (0..frames).map(|k| k * each).collect();
    let mut player =
        Player::new(clip, &mut decoder, &mut ring, &bases, each, Turn::Upright).unwrap();
    let mut unit: Chip = Unit::new(Twin::new(vec![0; frames * each]));
    let sum = |unit: &mut Chip, at: usize| add(SUM, &unit.port().memory[at..at + each]);
    let mut now = -EACH;
    if let Some(t) = seek {
        assert!(player.seek(&mut file, t, false).unwrap() <= t);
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
                .draw(&mut decoder, &mut unit, frames * each, now)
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
        // The owner's clock stands until the place sought is up.
        if seek.is_none() || !run.shown.is_empty() {
            now += turn(now);
        }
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

/// The fewest frames show what six do, on every kind of film, with the loop
/// back early and with it back once a picture only (the emulator's film check
/// got five when no page of Today's was there to give way).
#[test]
fn five_frames_play_every_film_as_six_do() {
    macro_rules! film {
        ($($n:literal)*) => { [$(($n, &include_bytes!(concat!("../testdata/", $n))[..])),*] };
    }
    for (name, film) in film!("long.avi" "small.avi" "small.mp4" "slices.mkv" "anime.mkv"
        "tape.ts" "tv.ts" "disc.mpg" "small.mpg" "old.mpg" "echo.wmv" "nine.wmv" "eight.wmv"
        "web.flv" "page.flv" "phone.avi" "shoot.mov" "camera.mov" "vorbis.mkv")
    {
        for turn in [5_000, 30_000] {
            let [five, six] = [5, 6].map(|n| play_in(256 * 160 * 3 / 2, film, n, None, |_| turn));
            let seen = |r: &Run| r.shown.iter().map(|s| (s.0, s.2)).collect::<Vec<_>>();
            let late = |r: &Run| r.shown.iter().map(|s| s.1 - s.0).max().unwrap();
            println!(
                "{name}, a turn each {turn} us: {} and {} shown, {} and {} us late at most, {:?}",
                five.shown.len(),
                six.shown.len(),
                late(&five),
                late(&six),
                five.counts
            );
            assert_eq!(seen(&five), seen(&six), "{name}");
            assert_eq!(
                (five.counts.passed, five.counts.unseen),
                (six.counts.passed, six.counts.unseen),
                "{name}"
            );
            assert!(late(&five) <= late(&six) + turn, "{name}");
        }
    }
}

/// A film's sound as it lies in its file.
pub(crate) fn sound_bytes(film: &[u8]) -> Vec<u8> {
    let mut file = film;
    let mut clip = Clip::open(&mut file, room()).unwrap();
    let mut out = Vec::new();
    while let Some(p) = clip.next(&mut file) {
        if p.stream == Stream::Sound {
            out.extend_from_slice(&film[p.at as usize..][..p.len as usize]);
        }
    }
    out
}

/// Matroska with B pictures in short packets, some beginning after
/// macroblocks without bits; Flash Video.
#[test]
fn matroska_and_flash_files_are_shown_in_order() {
    for (film, video, pictures) in [
        (SLICES, clip::Coding::Mpeg4, 40),
        (WEB, clip::Coding::Short(rp_mpeg4::short::Short::Flash), 30),
    ] {
        let mut file = film;
        let mut clip = Clip::open(&mut file, room()).unwrap();
        assert_eq!((clip.video, clip.size), (video, (96, 80)));
        assert_eq!(clip.each, EACH as u32);
        // Nothing of a whole film is taken for damage.
        let mut d = Box::new(Decoder::new());
        d.begin(clip.video, clip.size, clip.video_setup()).unwrap();
        let mut unit = chip(3);
        let frames = Frames {
            frame: Frame420::new(96, 80).unwrap(),
            turn: Turn::Upright,
            out: 0,
            past: ROOM,
            future: 2 * ROOM,
        };
        while let Some(p) = clip.next(&mut file) {
            let data = &film[p.at as usize..][..p.len as usize];
            if p.stream == Stream::Video {
                let found = d.find(data, &mut 0).unwrap().unwrap();
                let made = d.picture(&mut unit, data, &found, &frames, 3 * ROOM, &mut []);
                assert_eq!(made.unwrap().0.concealed, 0);
                unit.wait().unwrap();
            }
        }
        let want = straight(film);
        assert_eq!(want.len(), pictures);
        let run = play(film, 5, None, |_| EACH / 4);
        let got: Vec<u32> = run.shown.iter().map(|s| s.2).collect();
        assert_eq!(got, want, "{:?}", run.counts);
        assert!(run.sound.is_sorted() && !run.sound.is_empty());
        // Sought: the pictures from there on, to the end.
        let run = play(film, 5, Some(23 * EACH), |_| EACH / 4);
        let got: Vec<u32> = run.shown.iter().map(|s| s.2).collect();
        assert_eq!(got, want[23..], "{:?}", run.counts);
        for seed in 1..60usize {
            let mut bad = film.to_vec();
            let at = seed * 7_919 % (bad.len() - 100);
            for (k, b) in bad[at..at + 40].iter_mut().enumerate() {
                *b = (seed * 31 + k * 97) as u8;
            }
            if Clip::open(&mut &bad[..], room()).is_ok_and(|c| c.video == video) {
                play(&bad, 5, None, |_| EACH / 2);
            }
        }
    }
}

/// A camera's film: QuickTime, a JPEG picture each time with color for every
/// row, samples with their high byte first.
#[test]
fn a_cameras_film_is_shown_in_order() {
    let clip = Clip::open(&mut &CAMERA[..], room()).unwrap();
    assert_eq!(clip.video, clip::Coding::Jpeg);
    assert_eq!((clip.size, clip.rate, clip.channels), ((96, 80), 16_000, 1));
    let want = straight(CAMERA);
    assert_eq!(want.len(), 30);
    for (seek, first) in [(None, 0), (Some(17 * EACH), 17)] {
        let run = play(CAMERA, 5, seek, |_| EACH / 4);
        let got: Vec<u32> = run.shown.iter().map(|s| s.2).collect();
        assert_eq!(got, want[first..], "{:?}", run.counts);
        // Many samples a packet, each at its own time.
        assert!((3..30).contains(&run.sound.len()), "{:?}", run.sound);
        assert!(run.sound.is_sorted());
    }
    for seed in 1..60usize {
        let mut bad = CAMERA.to_vec();
        let at = seed * 7_919 % (bad.len() - 100);
        for (k, b) in bad[at..at + 40].iter_mut().enumerate() {
            *b = (seed * 31 + k * 97) as u8;
        }
        if Clip::open(&mut &bad[..], room()).is_ok_and(|c| c.size == (96, 80)) {
            play(&bad, 5, None, |_| EACH / 2);
        }
    }
}

/// H.263 and Flash's kind of it (every third picture of that one is of the
/// kind nothing is built on), each with an old sound.
#[test]
fn phone_and_flash_films_are_shown_in_order() {
    use rp_mpeg4::short::Short;
    for (film, short) in [(PHONE, Short::Plain), (FLASH, Short::Flash)] {
        let clip = Clip::open(&mut &film[..], room()).unwrap();
        assert_eq!(clip.video, clip::Coding::Short(short));
        assert!(matches!(clip.sound, clip::Coding::Wave { .. }));
        let want = straight(film);
        assert_eq!(want.len(), 30);
        for frames in [5, 8] {
            let run = play(film, frames, None, |_| EACH / 4);
            let got: Vec<u32> = run.shown.iter().map(|s| s.2).collect();
            assert_eq!(got, want, "{:?}", run.counts);
            assert!(run.shown.iter().map(|s| s.0).is_sorted());
            assert!(!run.sound.is_empty());
        }
        // Damaged anywhere, it ends.
        for seed in 1..60usize {
            let mut bad = film.to_vec();
            let at = 4_096 + seed * 7_919 % (bad.len() - 4_200);
            for (k, b) in bad[at..at + 40].iter_mut().enumerate() {
                *b = (seed * 31 + k * 97) as u8;
            }
            if Clip::open(&mut &bad[..], room()).is_ok() {
                play(&bad, 5, None, |_| EACH / 2);
            }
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
                player.seek(&mut file, 0, false).unwrap();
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
            let _ = player.seek(&mut file, i64::from(next() % 2_000_000), next() % 2 == 0);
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
            decoder
                .picture(&mut unit, data, &vop, &frames, 3 * room, &mut [])
                .unwrap();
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

fn no_index(film: &[u8]) -> Vec<u8> {
    let at = film.windows(4).rposition(|w| w == b"idx1").unwrap();
    film[..at].to_vec()
}

/// `film` with its head's lengths at 0, as a recorder that never finished
/// leaves them: the pictures', and with `all` the file's and the sound's.
fn no_length(film: &[u8], all: bool) -> Vec<u8> {
    let mut b = film.to_vec();
    let head = film.windows(4).position(|w| w == b"movi").unwrap();
    for k in 0..head {
        let at = match &film[k..k + 8] {
            [b's', b't', b'r', b'h', ..] if all || &film[k + 8..k + 12] == b"vids" => k + 40,
            [b'a', b'v', b'i', b'h', ..] if all => k + 24,
            _ => continue,
        };
        b[at..at + 4].fill(0);
    }
    b
}

#[test]
fn a_film_whose_head_says_no_length_has_one() {
    let length = |film: &[u8]| Clip::open(&mut { film }, room()).unwrap().length;
    let whole = length(AVI);
    assert_eq!(length(&no_length(AVI, false)), whole);
    assert_eq!(length(&no_length(AVI, true)), whole, "the index counted");
    assert_eq!(length(&no_length(&no_index(AVI), true)), 0);
}

/// The X51v, 2026-12-26 (kit 21): a film without a usable index stayed
/// where it was when the bar was dragged, its sound gone.
#[test]
fn a_film_with_no_index_is_sought_in_by_its_own_bytes() {
    let whole = include_bytes!("../testdata/long.avi");
    let bare = no_index(whole);
    let mut cut = whole.to_vec();
    // The index's second half gone.
    let at = cut.windows(4).rposition(|w| w == b"idx1").unwrap();
    let len = u32::from_le_bytes(cut[at + 4..at + 8].try_into().unwrap());
    cut.truncate(at + 8 + len as usize / 2);
    for film in [&bare[..], &cut[..]] {
        let mut file = film;
        let mut clip = Clip::open(&mut file, room()).unwrap();
        let long = clip.length;
        for part in [1, 3, 5, 7, 9] {
            let to = long * part / 10;
            let got = clip.seek(&mut file, to).unwrap();
            assert!((got - to).abs() < 3_000_000, "{got} for {to} of {long}");
            // A key picture first, and the sound beside it.
            let p = clip.next(&mut file).unwrap();
            assert_eq!(p.stream, crate::clip::Stream::Video);
            let head = &film[p.at as usize..][..p.len as usize];
            assert!(crate::play::is_key(head), "at {to}");
            let s = loop {
                let s = clip.next(&mut file).unwrap();
                if s.stream == crate::clip::Stream::Sound {
                    break s;
                }
            };
            assert!((s.time - got).abs() < 1_000_000, "{} at {got}", s.time);
        }
    }
    // No index and no length: said, and nothing moved.
    let bare = no_length(&no_index(whole), true);
    let mut file = &bare[..];
    let mut clip = Clip::open(&mut file, room()).unwrap();
    let first = clip.next(&mut file).unwrap().at;
    assert_eq!(clip.seek(&mut file, 5_000_000), None);
    assert!(clip.next(&mut file).unwrap().at > first);
}

/// A film over a gigabyte is written in parts, and its index is the first
/// one's alone: a place in the second was the first part's last key.
#[test]
fn a_film_in_two_parts_is_sought_in_both() {
    let whole = include_bytes!("../testdata/long.avi");
    let find = |b: &[u8], name: &[u8]| b.windows(4).position(|w| w == name).unwrap();
    let mut film = whole.to_vec();
    let (movi, index) = (find(whole, b"movi") - 8, find(whole, b"idx1"));
    let count = find(whole, b"strh") + 40;
    let n = u32::from_le_bytes(film[count..count + 4].try_into().unwrap());
    film[count..count + 4].copy_from_slice(&(2 * n).to_le_bytes());
    film.truncate(film.len() & !1);
    film.extend(b"RIFF");
    film.extend((4 + index as u32 - movi as u32).to_le_bytes());
    film.extend(b"AVIX");
    film.extend(&whole[movi..index]);
    let mut file = &film[..];
    let mut clip = Clip::open(&mut file, room()).unwrap();
    let long = clip.length;
    for part in [1, 4, 6, 9] {
        let to = long * part / 10;
        let got = clip.seek(&mut file, to).unwrap();
        assert!((got - to).abs() < 3_000_000, "{got} for {to} of {long}");
        let at = clip.next(&mut file).unwrap().at;
        assert_eq!(at as usize > whole.len(), part > 5, "at {to}");
    }
}

#[test]
fn a_file_of_another_kind_is_known_by_its_first_bytes() {
    use crate::clip::other_kind;
    for (head, name) in [
        (&[0x30, 0x26, 0xB2, 0x75, 0x8E][..], Some(*b"ASF ")),
        (&[0x1A, 0x45, 0xDF, 0xA3, 1], Some(*b"MKV ")),
        (&[0, 0, 1, 0xBA, 0x44], Some(*b"MPEG")),
        (b"FLV\x01\x05", Some(*b"FLV ")),
        (b"plain", None),
        (b"", None),
    ] {
        assert_eq!(other_kind(&mut { head }), name);
    }
}

#[test]
fn an_old_quicktime_film_opens_without_its_kind_said() {
    let mut film = MP4.to_vec();
    film[4..8].copy_from_slice(b"wide");
    let of = |f: &[u8]| Clip::open(&mut { f }, room()).map(|c| (c.length, c.video));
    assert_eq!(of(&film).ok(), of(MP4).ok());
    assert!(of(MP4).is_ok());
}

/// As the film that no seek worked in (kit 21, X51v, 2026-12-26): the
/// pictures' list begins with an `ix00` chunk, the index with an entry
/// "7Fxx" for it, and its places count from the file's start.
#[test]
fn an_index_that_begins_with_an_odd_entry_is_used() {
    let whole = include_bytes!("../testdata/long.avi");
    let find = |name: &[u8]| whole.windows(4).position(|w| w == name).unwrap();
    let (movi, index) = (find(b"movi"), find(b"idx1"));
    let odd = [b"ix00", &24u32.to_le_bytes()[..], &[0; 24]].concat();
    let mut film = whole[..movi + 4].to_vec();
    film.extend(&odd);
    film.extend(&whole[movi + 4..index + 8]);
    let len = |b: &mut [u8], at: usize, more: usize| {
        let n = u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        b[at..at + 4].copy_from_slice(&(n + more as u32).to_le_bytes());
    };
    len(&mut film, movi - 4, odd.len());
    len(&mut film, index + odd.len() + 4, 16);
    film.extend(b"7Fxx\0\0\0\0");
    film.extend((movi as u32 + 4).to_le_bytes());
    film.extend([0; 4]);
    for e in whole[index + 8..].as_chunks::<16>().0 {
        let mut e = *e;
        len(&mut e, 8, movi + odd.len());
        film.extend(e);
    }
    let (mut a, mut b) = (&whole[..], &film[..]);
    let (mut there, mut here) = (vec![0; crate::clip::ROOM], vec![0; crate::clip::ROOM]);
    let mut usual = Clip::open(&mut a, &mut there).unwrap();
    let mut clip = Clip::open(&mut b, &mut here).unwrap();
    for to in (0..24).map(|s| s * 1_000_000) {
        // (exactly: the index says where, not a guess by the place)
        assert_eq!(clip.seek(&mut b, to), usual.seek(&mut a, to), "to {to}");
        let (p, q) = (clip.next(&mut b).unwrap(), usual.next(&mut a).unwrap());
        assert_eq!((p.at, p.time), (q.at + odd.len() as u64, q.time));
    }
}

/// A file that counts its reads, and refuses them `left` after a search
/// began, as the Axim's does by the clock.
struct Slow<'a> {
    data: &'a [u8],
    left: usize,
    searches: bool,
    reads: Vec<u64>,
}

impl crate::clip::Source for Slow<'_> {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        self.reads.push(at);
        if self.searches {
            let Some(n) = self.left.checked_sub(1) else {
                return false;
            };
            self.left = n;
        }
        self.data.read(at, out)
    }
    fn searches(&mut self) {
        self.searches = true;
    }
    fn len(&self) -> u64 {
        self.data.len() as u64
    }
}

/// A search cut short finds nothing and stops asking, and the film goes on
/// from where it was.
#[test]
fn a_search_that_takes_too_long_is_given_up() {
    let whole = include_bytes!("../testdata/long.avi");
    let index = whole.windows(4).rposition(|w| w == b"idx1").unwrap();
    let film = |left| Slow {
        data: &whole[..index],
        left,
        searches: false,
        reads: Vec::new(),
    };
    let mut room = vec![0; crate::clip::ROOM];
    let mut file = film(3);
    let mut clip = Clip::open(&mut file, &mut room).unwrap();
    let first = clip.next(&mut file).unwrap();
    file.reads.clear();
    assert_eq!(clip.seek(&mut file, 12_000_000), None);
    assert!(file.reads.len() < 3 + 16, "{} reads", file.reads.len());
    file.searches = false;
    assert!(clip.next(&mut file).unwrap().at > first.at);
    // With time enough it is found.
    let mut room = vec![0; crate::clip::ROOM];
    let mut file = film(usize::MAX);
    let mut clip = Clip::open(&mut file, &mut room).unwrap();
    assert!(clip.seek(&mut file, 12_000_000).is_some());
}

/// An index that names nothing of the film's is looked at once.
#[test]
fn an_index_that_fits_nowhere_is_looked_at_once() {
    let mut film = include_bytes!("../testdata/long.avi").to_vec();
    let index = film.windows(4).rposition(|w| w == b"idx1").unwrap() + 8;
    for e in film[index..].as_chunks_mut::<16>().0 {
        e[8..12].copy_from_slice(&0x00ff_fff0u32.to_le_bytes());
    }
    let mut file = Slow {
        data: &film,
        left: usize::MAX,
        searches: false,
        reads: Vec::new(),
    };
    let mut room = vec![0; crate::clip::ROOM];
    let mut clip = Clip::open(&mut file, &mut room).unwrap();
    let mut looks = || {
        file.reads.clear();
        assert!(clip.seek(&mut file, 12_000_000).is_some());
        let r = &file.reads;
        r.iter().filter(|&&at| at >= index as u64).count()
    };
    let (once, again) = (looks(), looks());
    assert!(once > 0 && again == 0, "{once} then {again}");
}

#[test]
fn a_program_streams_pictures_are_shown_at_their_times() {
    for (film, count) in MPG {
        let want = straight(film);
        assert_eq!(want.len(), count);
        let mut first = 0;
        for frames in [5, 8] {
            let run = play(film, frames, None, |_| EACH / 4);
            assert_eq!(run.counts.shown as usize, count, "{:?}", run.counts);
            assert_eq!(run.counts.concealed, 0);
            first = run.shown[0].0;
            for (k, &(time, now, what)) in run.shown.iter().enumerate() {
                assert!((time - first - k as i64 * EACH).abs() < 100, "{k}");
                assert!(now - time < EACH, "picture {k} shown at {now}");
                assert_eq!(what, want[k], "picture {k}");
            }
            assert!(run.sound.is_sorted() && run.sound.len() > 5);
        }
        // A seek: the picture that is up there first, and on from it.
        for k in (0..count).step_by(7) {
            let time = first + k as i64 * EACH + 200;
            let run = play(film, 6, Some(time), |_| EACH / 4);
            assert_eq!(run.shown[0].2, want[k], "{k}");
            assert_eq!(run.shown.len(), count - k);
        }
    }
}

/// A clock standing at the film's start, as the shell's does until a picture
/// is up: a film whose first picture is later than its sound starts too.
#[test]
fn a_program_stream_whose_sound_is_first_starts() {
    let mut film = MPG[0].0;
    let clip = Clip::open(&mut film, room()).unwrap();
    let mut decoder = Box::new(Decoder::new());
    let mut ring = vec![0; 96 * 1024];
    let bases: Vec<usize> = (0..6).map(|k| k * ROOM).collect();
    let mut player =
        Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright).unwrap();
    let mut unit = chip(6);
    let shown = (0..20).find_map(|_| {
        while player.fetch(&mut film) == Fetch::Read {}
        player.draw(&mut decoder, &mut unit, 6 * ROOM, 0).unwrap();
        player.show(0)
    });
    assert!(shown.is_some_and(|s| s.time > 0), "{shown:?}");
    // The second waits for its time.
    assert_eq!(player.show(0), None);
}

/// Program streams: MPEG-2's with B pictures, MPEG-1's without.
pub(crate) const MPG: [(&[u8], usize); 2] = [
    (include_bytes!("../testdata/small.mpg"), 100),
    (include_bytes!("../testdata/old.mpg"), 50),
];

/// A stream's bytes by the shortest way there is: every piece, whole.
fn pieces(film: &[u8], stream: Stream) -> Vec<u8> {
    let mut file = film;
    let mut clip = Clip::open(&mut file, room()).unwrap();
    assert!(clip.in_pieces());
    let mut out = Vec::new();
    while let Some(p) = clip.next(&mut file) {
        if p.stream == stream {
            out.extend_from_slice(&film[p.at as usize..][..p.len as usize]);
        }
    }
    out
}

/// Every packet through a ring of `bytes`, sound taken as soon as it comes
/// and pictures as late as the ring lets them.
pub(crate) fn joined(film: &[u8], bytes: usize, from: Option<i64>) -> [Vec<(i64, Vec<u8>)>; 2] {
    let mut file = film;
    let mut clip = Clip::open(&mut file, room()).unwrap();
    let mut ring = Ahead::new(vec![0xEE; bytes].leak());
    if let Some(t) = from {
        clip.seek(&mut file, t).unwrap();
    }
    let mut out = [Vec::new(), Vec::new()];
    let mut stuck = 0;
    loop {
        let did = ring.fetch(&mut clip, &mut file);
        let mut take = |ring: &mut Ahead<'_>, s: Stream| {
            let got = ring.peek(s, 0).map(|(t, b)| (t, b.to_vec()));
            got.map(|g| {
                out[s as usize].push(g);
                ring.used(s);
            })
            .is_some()
        };
        while take(&mut ring, Stream::Sound) {}
        match did {
            Fetch::Read => stuck = 0,
            Fetch::Full => {
                assert!(take(&mut ring, Stream::Video), "full of nothing");
                stuck += 1;
                assert!(stuck < 1000);
            }
            Fetch::End => {
                while take(&mut ring, Stream::Video) {}
                assert_eq!(ring.lost, 0);
                return out;
            }
        }
    }
}

/// A disc's: MPEG-2 with AC-3, 5.1.
pub(crate) const DISC: &[u8] = include_bytes!("../testdata/disc.mpg");

#[test]
fn a_discs_sound_is_known() {
    let clip = Clip::open(&mut { DISC }, room()).unwrap();
    assert_eq!(clip.sound, clip::Coding::Ac3);
    assert_eq!((clip.rate, clip.channels), (48_000, 2));
    assert!((clip.length - 50 * EACH).abs() <= 2 * EACH);
}

#[test]
fn a_program_streams_pictures_are_joined_whole() {
    for (film, count) in MPG {
        let clip = Clip::open(&mut { film }, room()).unwrap();
        assert_eq!(clip.video, clip::Coding::Mpeg2);
        assert_eq!(clip.sound, clip::Coding::Mp2);
        assert_eq!((clip.rate, clip.channels), (48_000, 2));
        assert_eq!(i64::from(clip.each), EACH);
        assert!((clip.length - count as i64 * EACH).abs() <= 2 * EACH);
        // A roomy ring, and ones that turn over every few pictures.
        for bytes in [512 * 1024, 60 * 1024, 48 * 1024] {
            let [video, sound] = joined(film, bytes, None);
            assert_eq!(video.len(), count);
            for (k, (time, data)) in video.iter().enumerate() {
                let mut heads = data.windows(4).filter(|w| *w == [0, 0, 1, 0]);
                assert!(heads.next().is_some() && heads.next().is_none(), "{k}");
                assert!((time - video[0].0 - k as i64 * EACH).abs() < 100, "{k}");
            }
            let all =
                |of: &[(i64, Vec<u8>)]| of.iter().flat_map(|p| p.1.clone()).collect::<Vec<_>>();
            assert!(all(&video) == pieces(film, Stream::Video));
            assert!(all(&sound) == pieces(film, Stream::Sound));
            assert!(sound.is_sorted_by_key(|p| p.0));
        }
    }
}

#[test]
fn a_program_stream_seeks_to_a_key_picture_before_the_place() {
    for (film, count) in MPG {
        let [whole, _] = joined(film, 512 * 1024, None);
        for k in 0..count as i64 {
            let time = k * EACH + 7;
            let mut file = film;
            let mut clip = Clip::open(&mut file, room()).unwrap();
            let to = clip.seek(&mut file, time).unwrap();
            assert!(to <= time.max(whole[0].0), "{k}: {to}");
            // No more than a group and the margin before it.
            assert!(time - to <= 17 * EACH, "{k}: {to}");
            let [video, _] = joined(film, 512 * 1024, Some(time));
            // The key picture's piece may start with the end of the group
            // before it, whose pictures the player passes over: none of
            // them is a key one.
            let kind = |d: &[u8]| {
                let head = d.windows(4).position(|w| *w == [0, 0, 1, 0]).unwrap();
                d[head + 5] >> 3 & 7
            };
            let key = video.iter().position(|p| kind(&p.1) == 1).unwrap();
            assert!((video[key].0 - to).abs() < 100, "{k}: {to}");
            assert!(key < 8, "{k}: all in one piece");
            let rest = &whole[whole.len() - video.len()..];
            assert!(video.iter().zip(rest).all(|(a, b)| a.1 == b.1));
        }
    }
}

#[test]
fn a_damaged_stream_ends_and_stays_in_its_ring() {
    let mut seed = 0x2468_ACE1u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    let mut opened = 0;
    for round in 0..900 {
        let mut film = [MPG[0].0, MPG[1].0, TV][round % 3].to_vec();
        for _ in 0..next() % 40 {
            let at = next() % film.len();
            film[at] = [0, 1, 0xBA, 0xE0, 0xFF, next() as u8][next() % 6];
        }
        if round % 3 == 2 && next() % 2 == 0 {
            // Bytes lost: the packets lie elsewhere from there on.
            let at = next() % (film.len() - 400);
            film.drain(at..at + next() % 400);
        }
        film.truncate(film.len() - next() % 9 * film.len() / 10);
        let mut file = &film[..];
        let Ok(mut clip) = Clip::open(&mut file, room()) else {
            continue;
        };
        opened += 1;
        let _ = clip.seek(&mut file, (next() % 4_000_000) as i64);
        let mut ring = Ahead::new(vec![0; 48 * 1024].leak());
        ring.unseen = round % 5 == 0;
        for turn in 0.. {
            assert!(turn < 20_000, "round {round} goes on for good");
            match ring.fetch(&mut clip, &mut file) {
                Fetch::End => break,
                Fetch::Full => {
                    ring.used(Stream::Video);
                    ring.used(Stream::Sound);
                }
                Fetch::Read => {}
            }
        }
    }
    assert!(opened > 300, "{opened}");
}

/// A recorder's file: a transport stream, MPEG-2 and AC-3, 60 pictures.
pub(crate) const TV: &[u8] = include_bytes!("../testdata/tv.ts");

const PACKET: usize = 188;

/// [`TV`]'s packets, each through `f`: its number, whether a piece starts
/// in it, its bytes.
fn packets(film: &[u8], mut f: impl FnMut(u16, bool, &mut [u8])) -> Vec<u8> {
    let mut film = film.to_vec();
    for p in film.as_chunks_mut::<PACKET>().0 {
        let number = u16::from_be_bytes([p[1] & 0x1F, p[2]]);
        f(number, p[1] & 0x40 != 0, p);
    }
    film
}

/// Where a packet's own bytes start.
fn body(p: &[u8]) -> usize {
    if p[3] & 0x20 != 0 {
        5 + usize::from(p[4])
    } else {
        4
    }
}

#[test]
fn a_recording_s_pictures_and_sound_are_joined_whole() {
    let clip = Clip::open(&mut { TV }, room()).unwrap();
    assert_eq!(
        (clip.video, clip.sound),
        (clip::Coding::Mpeg2, clip::Coding::Ac3)
    );
    assert_eq!((clip.rate, i64::from(clip.each)), (48_000, EACH));
    assert!((clip.length - 60 * EACH).abs() <= 2 * EACH);
    let whole = joined(TV, 512 * 1024, None);
    // A camera's: 4 bytes of time before each packet.
    let camera: Vec<u8> = TV
        .chunks(PACKET)
        .flat_map(|p| [&[9, 0x47, 7, 0x47], p].concat())
        .collect();
    for (film, bytes) in [
        (TV, 512 * 1024),
        (TV, 60 * 1024),
        (TV, 48 * 1024),
        (&camera, 512 * 1024),
    ] {
        let [video, sound] = joined(film, bytes, None);
        assert_eq!(video.len(), 60);
        for (k, (time, data)) in video.iter().enumerate() {
            let heads = data.windows(4).filter(|w| *w == [0, 0, 1, 0]);
            assert_eq!(heads.count(), 1, "{k}");
            assert!((time - video[0].0 - k as i64 * EACH).abs() < 100, "{k}");
        }
        for (a, b) in [video, sound].iter().zip(&whole) {
            let all = |v: &[(i64, Vec<u8>)]| v.iter().flat_map(|p| p.1.clone()).collect::<Vec<_>>();
            assert!(all(a) == all(b));
        }
    }
    // Its sound is AC-3 frame after frame.
    let sound = pieces(TV, Stream::Sound);
    let (mut at, mut frames) = (0, 0);
    while let Some(h) = rp_ac3::Header::parse(&sound[at..]) {
        at += h.len();
        frames += 1;
    }
    assert!(at == sound.len() && frames > 70, "{at} {frames}");
}

#[test]
fn a_recording_starts_anywhere_and_seeks() {
    let whole = joined(TV, 512 * 1024, None)[0].clone();
    // Cut in its first group: the film starts with the next key picture.
    let from = TV.len() / PACKET / 10;
    let cut = &TV[from * PACKET..];
    let [video, _] = joined(cut, 512 * 1024, None);
    assert_eq!(video[0].1[..4], [0, 0, 1, 0xB3]);
    let rest = &whole[whole.len() - video.len()..];
    assert!(video.len() >= 36 && video.iter().zip(rest).all(|(a, b)| a.1 == b.1));
    for film in [TV, cut] {
        let first = joined(film, 512 * 1024, None)[0][0].0;
        for k in 0..60 {
            let time = k * EACH + 7;
            let mut file = film;
            let mut clip = Clip::open(&mut file, room()).unwrap();
            let to = clip.seek(&mut file, time).unwrap();
            assert!(to <= time.max(first), "{k}: {to}");
            assert!(time.min(clip.length) - to <= 17 * EACH, "{k}: {to}");
            let [video, _] = joined(film, 512 * 1024, Some(time));
            assert_eq!(video[0].1[..4], [0, 0, 1, 0xB3], "{k}");
            assert!((video[0].0 - to).abs() < 100, "{k}: {to}");
        }
    }
}

/// The file's clock begins again in the film's middle.
#[test]
fn a_recording_across_the_clock_s_end_goes_on() {
    let (want, end) = (joined(TV, 512 * 1024, None), 1u64 << 33);
    let back = packets(TV, |number, starts, p| {
        let at = body(p);
        if !starts || !matches!(number, 0x100 | 0x101) {
            return;
        }
        for k in 0..usize::from(p[at + 7] >> 6).saturating_sub(1) {
            let t = &mut p[at + 9 + 5 * k..][..5];
            let was = u64::from(t[0] >> 1 & 7) << 30
                | u64::from(t[1]) << 22
                | u64::from(t[2] >> 1) << 15
                | u64::from(t[3]) << 7
                | u64::from(t[4] >> 1);
            let now = (was + end - 2 * 90_000) % end;
            t[0] = t[0] & 0xF1 | (now >> 29) as u8 & 0xE;
            t[1] = (now >> 22) as u8;
            t[2] = (now >> 14) as u8 | 1;
            t[3] = (now >> 7) as u8;
            t[4] = (now << 1) as u8 | 1;
        }
    });
    let [video, sound] = joined(&back, 512 * 1024, None);
    for (got, want) in [video, sound].iter().zip(&want) {
        assert_eq!(got.len(), want.len());
        assert!(got.iter().zip(want).all(|(a, b)| (a.0 - b.0).abs() < 100));
    }
    let clip = Clip::open(&mut &back[..], room()).unwrap();
    assert!((clip.length - 60 * EACH).abs() <= 2 * EACH);
}

#[test]
fn a_recording_we_can_t_play_says_why() {
    let locked = packets(TV, |number, _, p| {
        if (0x100..0x1000).contains(&number) {
            p[3] |= 0x80;
        }
    });
    let opened = Clip::open(&mut &locked[..], room());
    assert_eq!(opened.err(), Some(clip::Error::Locked));
    // The list's line for its pictures: H.264's kind.
    let newer = packets(TV, |number, _, p| {
        if number == 0x1000 {
            let line = p.windows(3).position(|w| w == [2, 0xE1, 0]).unwrap();
            p[line] = 0x1B;
        }
    });
    let clip = Clip::open(&mut &newer[..], room()).unwrap();
    assert_eq!(clip.video, clip::Coding::Other(*b"avc1"));
}

/// [`play`] with no file: `film`'s packets sent `rate(turn)` bytes a turn of
/// 10 ms, the sound first, `until` this many were sent and the link is lost.
/// The owner's clock stands while it waits for either stream.
fn stream(film: &[u8], seek: Option<i64>, rate: impl Fn(usize) -> usize, until: usize) -> Run {
    let old = Clip::open(&mut { film }, room()).unwrap();
    let told = clip::Sent {
        video: old.video,
        sound: old.sound,
        rate: old.rate,
        channels: old.channels,
        length: old.length,
        each: old.each,
        video_setup: old.video_setup(),
        sound_setup: old.sound_setup(),
    };
    let clip = Clip::sent(&told, room()).map_err(|e| e.0).unwrap();
    let mut decoder = Box::new(Decoder::new());
    let mut ring = vec![0; 96 * 1024];
    let bases: Vec<usize> = (0..6).map(|k| k * ROOM).collect();
    let mut player =
        Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright).unwrap();
    let mut unit = chip(6);
    let mut number = 0;
    let mut now = -EACH;
    if let Some(t) = seek {
        // Something of the film's start is on its way.
        let [video, _] = joined(film, 512 * 1024, None);
        let feed = player.ahead.feed().unwrap();
        feed.push(0, Stream::Video, &feed::tests::wire(&video)[..3_000]);
        assert_eq!(player.seek(&mut { film }, t, false), Some(t));
        number = player.ahead.feed().unwrap().number();
        assert_eq!(number, 1);
        now = t;
    }
    let sent = joined(film, 512 * 1024, seek).map(|p| feed::tests::wire(&p));
    let mut run = Run {
        shown: Vec::new(),
        counts: player.counts,
        sound: Vec::new(),
    };
    let (mut at, mut total) = ([0; 2], 0);
    for turn in 0..60_000 {
        let feed = player.ahead.feed().unwrap();
        let mut left = rate(turn).min(until - total);
        for (k, stream) in [(1, Stream::Sound), (0, Stream::Video)] {
            let may = (feed.credit(stream) as usize).min(sent[k].len()) - at[k];
            let n = may.min(left);
            feed.push(number, stream, &sent[k][at[k]..at[k] + n]);
            (at[k], left, total) = (at[k] + n, left - n, total + n);
        }
        if total == until {
            feed.lose();
        } else if at[0] == sent[0].len() && at[1] == sent[1].len() {
            feed.end(number);
        }
        while let Some((t, _)) = player.sound() {
            if t > now {
                break;
            }
            run.sound.push(t);
            player.sound_used();
        }
        let mut dry = player.sound().is_none() && !player.ahead.over();
        for _ in 0..2 {
            let drawn = player.draw(&mut decoder, &mut unit, 6 * ROOM, now).unwrap();
            dry |= drawn == Drawn::Starved;
        }
        assert_eq!(unit.port().oddity, None);
        if let Some(s) = player.show(now) {
            run.shown.push((s.time, now, sum(&mut unit, s.at)));
        }
        if player.done() && player.sound().is_none() {
            run.counts = player.counts;
            return run;
        }
        if !dry && (seek.is_none() || !run.shown.is_empty()) {
            now += EACH / 4;
        }
    }
    panic!("{:?} at {now}", player.counts);
}

#[test]
fn a_film_that_is_sent_is_the_film_from_the_card() {
    for film in [AVI, MP4, MPG[0].0, TV] {
        let want = straight(film);
        // At once; just enough; and gone for half a second, again and again.
        let all = usize::MAX / 2;
        let rates: [fn(usize) -> usize; 3] =
            [|_| 1 << 20, |_| 300, |t| if t % 100 < 50 { 900 } else { 0 }];
        for (k, rate) in rates.into_iter().enumerate() {
            let run = stream(film, None, rate, all);
            let got: Vec<u32> = run.shown.iter().map(|s| s.2).collect();
            assert!(got == want, "{k}: {:?}", run.counts);
            let times: Vec<i64> = run.shown.iter().map(|s| s.0).collect();
            assert!(times.windows(2).all(|t| (t[1] - t[0] - EACH).abs() < 100));
            assert_eq!(run.sound.len(), joined(film, 512 * 1024, None)[1].len());
        }
        // A seek, the old place's bytes held: the picture there first.
        let first = joined(film, 512 * 1024, None)[0][0].0;
        for k in (0..want.len()).step_by(9) {
            let run = stream(film, Some(first + k as i64 * EACH + 200), |_| 2_000, all);
            assert_eq!(run.shown[0].2, want[k], "{k}");
            assert_eq!(run.shown.len(), want.len() - k, "{k}");
        }
        // The link lost in the middle: what came is shown, and it ends.
        let bytes = joined(film, 512 * 1024, None).map(|p| feed::tests::wire(&p).len());
        let run = stream(film, None, |_| 900, (bytes[0] + bytes[1]) * 2 / 3);
        assert!(
            (5..want.len()).contains(&run.shown.len()),
            "{}",
            run.shown.len()
        );
        // In order; the last may be one sent ahead of those before it.
        let place = |s: &(i64, i64, u32)| want.iter().position(|w| *w == s.2).unwrap();
        let places: Vec<usize> = run.shown.iter().map(place).collect();
        let (last, rest) = places.split_last().unwrap();
        assert!(rest.iter().copied().eq(0..rest.len()), "{places:?}");
        assert!((rest.len()..rest.len() + 4).contains(last), "{places:?}");
    }
}

#[test]
fn a_sent_film_told_wrong_is_none() {
    let good = clip::Sent {
        video: clip::Coding::Mpeg2,
        sound: clip::Coding::None,
        rate: 0,
        channels: 0,
        length: 1,
        each: 40_000,
        video_setup: &[],
        sound_setup: &[],
    };
    assert!(Clip::sent(&good, room()).is_ok());
    for bad in [
        clip::Sent { each: 0, ..good },
        clip::Sent { length: -1, ..good },
        clip::Sent {
            video_setup: &[0; 129],
            ..good
        },
        clip::Sent {
            sound_setup: &[0; 33],
            ..good
        },
    ] {
        let (e, back) = Clip::sent(&bad, room()).err().unwrap();
        assert_eq!((e, back.len()), (clip::Error::Broken, clip::ROOM));
    }
}

/// Windows Media: WMV2 pictures, WMA sound.
const WINDOWS: &[u8] = include_bytes!("../../../lib/asf/data/film.wmv");

/// Its frames by `rp-asf` alone.
fn whole(film: &[u8]) -> [Vec<(i64, Vec<u8>)>; 2] {
    struct All<'a>(&'a [u8]);
    impl rp_asf::Source for All<'_> {
        fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
            Source::read(&mut self.0, at, out)
        }
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
    }
    let mut file = All(film);
    let asf = rp_asf::Asf::open(&mut file).unwrap();
    let video = asf.pictures.unwrap().number;
    let mut walk = asf.walk(0);
    let mut out = [Vec::new(), Vec::new()];
    while let Some(p) = walk.next(&asf, &mut file) {
        let to = &mut out[usize::from(p.stream != video)];
        if p.from == 0 {
            to.push((i64::from(p.time) * 1000, Vec::new()));
        }
        let bytes = &film[p.at as usize..][..p.len as usize];
        to.last_mut().unwrap().1.extend(bytes);
    }
    for f in &mut out[1] {
        asf.sound.unwrap().settle(&mut f.1);
    }
    out
}

#[test]
fn a_windows_films_frames_are_whole_through_any_ring() {
    let mut clip = Clip::open(&mut { WINDOWS }, room()).unwrap();
    let eight = clip::Coding::Microsoft(rp_msmpeg4::Version::Eight);
    assert_eq!((clip.video, clip.size), (eight, (96, 80)));
    assert_eq!((clip.sound, clip.rate), (clip::Coding::Wma, 22_050));
    let want = whole(WINDOWS);
    let step = want[0][1].0 - want[0][0].0;
    assert!(
        (i64::from(clip.each) - step).abs() <= 1_000,
        "{}",
        clip.each
    );
    for bytes in [24 * 1024, 64 * 1024, 512 * 1024] {
        let got = joined(WINDOWS, bytes, None);
        for k in 0..2 {
            assert_eq!(got[k].len(), want[k].len(), "{bytes} {k}");
            assert!(got[k] == want[k], "{bytes} {k}");
        }
    }
    // A seek lands on a key picture, and what follows is what was there.
    for t in [0, 400_000, 1_000_000, 90_000_000] {
        let to = clip.seek(&mut { WINDOWS }, t).unwrap();
        // (its first picture is up a moment after its sound starts)
        assert!(to <= t.max(want[0][0].0));
        let got = joined(WINDOWS, 64 * 1024, Some(t));
        assert_eq!(got[0].last(), want[0].last());
        assert!(got[0].iter().any(|f| f.0 == to), "{t} {to}");
    }
}

/// Its pictures through the engine are those drawn straight, from its start
/// and from a place sought, and turned as the panel is.
#[test]
fn a_windows_films_pictures_are_shown_in_order() {
    let want = straight(WINDOWS);
    let all = play(WINDOWS, 5, None, |_| 5_000);
    let got: Vec<u32> = all.shown.iter().map(|s| s.2).collect();
    assert_eq!(got, want);
    let sought = play(WINDOWS, 5, Some(1_000_000), |_| 5_000);
    let first = sought.shown[0].2;
    let at = want.iter().position(|&w| w == first).unwrap();
    assert!(at > 0);
    let got: Vec<u32> = sought.shown.iter().map(|s| s.2).collect();
    assert_eq!(got, want[at..]);
}

/// Windows Media Video 9 with B pictures, by Windows' own encoder from
/// ffmpeg's test pattern (`tools/video/wmv_encode.cpp`); its pictures are
/// held against Windows' decoder by `tools/video/compare_wmv9.py`.
pub(crate) const NINE: &[u8] = include_bytes!("../testdata/nine.wmv");

/// The pictures the CPU makes, in the ring's end: each as drawn straight,
/// from the start and after a seek, and none drawn over while shown.
#[test]
fn a_windows_nine_films_pictures_are_shown_in_order() {
    let want = straight(NINE);
    assert_eq!(want.len(), 51);
    for seek in [None, Some(1_000_000)] {
        let run = play(NINE, 5, seek, |_| 5_000);
        let got: Vec<u32> = run.shown.iter().map(|s| s.2).collect();
        let first = want.iter().position(|w| *w == got[0]).unwrap();
        assert_eq!(first > 0, seek.is_some());
        assert_eq!(got, want[first..]);
    }
}

/// A chip that whole pictures are handed to and that has them only some
/// looks later, as the X51v's channel does: a picture is in its frame no
/// sooner than [`Painter::whole`] says so or the next is handed over.
struct Late {
    chip: Chip,
    ready: [Vec<u8>; 2],
    next: usize,
    /// The one on its way: which, its frames, the looks left.
    way: Option<(usize, Frames, u32)>,
    looks: u32,
}

impl Late {
    fn arrive(&mut self) {
        if let Some((k, f, _)) = self.way.take() {
            for (from, to, len) in Ready::of(&f.frame).runs(&f.frame) {
                self.chip.port().memory[f.out + to..][..len]
                    .copy_from_slice(&self.ready[k][from..from + len]);
            }
        }
    }
}

impl Painter for Late {
    fn start(&mut self, f: &Frames, down: bool, len: usize) -> Result<(), Fault> {
        self.chip.start(f, down, len)
    }
    fn block(&mut self, f: &Frames, down: bool, mb: &Macroblock<'_>) -> Result<(), Fault> {
        self.chip.block(f, down, mb)
    }
    fn close(&mut self) -> Result<Fed, Fault> {
        self.chip.close()
    }
    fn whole(&mut self) -> Result<bool, Fault> {
        match &mut self.way {
            Some((.., left)) if *left > 0 => {
                *left -= 1;
                return Ok(false);
            }
            _ => self.arrive(),
        }
        Ok(true)
    }
    fn restart(&mut self) {
        self.chip.restart();
    }
    fn pixels(&mut self, _: &Frames, _: usize, _: usize, _: &[u8]) -> Result<(), Fault> {
        panic!("its pictures go whole")
    }
    fn ready(&mut self, f: &Frames) -> Option<&mut [u8]> {
        let len = Ready::of(&f.frame).bytes();
        Some(&mut self.ready[self.next][..len])
    }
    fn hand_over(&mut self, f: &Frames) -> Result<(), Fault> {
        self.arrive();
        self.way = Some((self.next, *f, self.looks));
        self.next ^= 1;
        Ok(())
    }
    fn overlaps(&mut self) -> bool {
        true
    }
}

/// The next picture is made while the last is on its way: each is shown
/// once, in order, and none before it is there.
#[test]
fn a_picture_on_its_way_is_never_shown() {
    let want = straight(NINE);
    for (frames, looks) in [(4, 0), (4, 1), (4, 7), (6, 0), (6, 2), (6, 40)] {
        let mut file = NINE;
        let clip = Clip::open(&mut file, room()).unwrap();
        let mut decoder = Box::new(Decoder::new());
        let mut ring = vec![0u32; 32 * 1024];
        let ring = rp_hal_mem::words_as_bytes_mut(&mut ring);
        let bases: Vec<usize> = (0..frames).map(|k| k * ROOM).collect();
        let mut player =
            Player::new(clip, &mut decoder, ring, &bases, ROOM, Turn::Upright).unwrap();
        let mut unit = Late {
            chip: chip(frames),
            ready: [vec![0; Ready::MOST], vec![0; Ready::MOST]],
            next: 0,
            way: None,
            looks,
        };
        let mut got = Vec::new();
        let count = through(
            &mut player,
            &mut decoder,
            &mut unit,
            frames * ROOM,
            &mut file,
            |unit, _, s| got.push(sum(&mut unit.chip, s.at)),
        );
        assert_eq!(count, Ok(51), "{frames} frames, {looks} looks");
        assert!(got == want, "{frames} frames, {looks} looks");
    }
}

/// `film`, a Windows Media one, `times` over, one part a packet, its sound
/// `late` ms further on in the file than its pictures: as a file made to be
/// sent steadily has them.
pub(crate) fn sound_late(film: &[u8], times: u32, late: u32) -> Vec<u8> {
    const FILE: [u8; 4] = [0xA1, 0xDC, 0xAB, 0x8C];
    const DATA: [u8; 4] = [0x36, 0x26, 0xB2, 0x75];
    const SIZE: usize = 1024;
    let find = |n: [u8; 4]| film.windows(4).skip(16).position(|w| w == n).unwrap() + 16;
    let (file, data) = (find(FILE), find(DATA));
    let early = u32::from_le_bytes(film[file + 80..][..4].try_into().unwrap());
    let asf = rp_asf::Asf::open(&mut { film }).unwrap();
    let sound = asf.sound.unwrap().number;
    // Its frames whole: where in the file, whose, a key, the time.
    let mut frames: Vec<(u32, u8, bool, u32, Vec<u8>)> = vec![];
    let mut length = 0;
    for _ in 0..times {
        let (mut walk, from) = (asf.walk(0), frames.len());
        while let Some(p) = walk.next(&asf, &mut { film }) {
            let bytes = &film[p.at as usize..][..p.len as usize];
            if p.from > 0 {
                let f = frames[from..].iter_mut().rev().find(|f| f.1 == p.stream);
                f.unwrap().4.extend_from_slice(bytes);
                continue;
            }
            let time = p.time + length;
            let place = time + if p.stream == sound { late } else { 0 };
            frames.push((place, p.stream, p.key, time, bytes.to_vec()));
        }
        length = frames.iter().map(|f| f.3).max().unwrap() + 40;
    }
    frames.sort_by_key(|f| f.0);
    let mut out = film[..data + 50].to_vec();
    let mut count = 0u64;
    let mut numbers = [0u8; 128];
    for (_, stream, key, time, bytes) in frames {
        let number = numbers[usize::from(stream)];
        numbers[usize::from(stream)] = number.wrapping_add(1);
        for (k, part) in bytes.chunks(SIZE - 25).enumerate() {
            let fill = SIZE - 25 - part.len();
            out.extend_from_slice(&[0x10, 0x5D]);
            out.extend_from_slice(&(fill as u16).to_le_bytes());
            out.extend_from_slice(&time.to_le_bytes());
            out.extend_from_slice(&[0, 0, stream | u8::from(key) << 7, number]);
            out.extend_from_slice(&((k * (SIZE - 25)) as u32).to_le_bytes());
            out.push(8);
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&(time + early).to_le_bytes());
            out.extend_from_slice(part);
            out.resize(out.len() + fill, 0);
            count += 1;
        }
    }
    let long = 50 + count * SIZE as u64;
    out[data + 16..][..8].copy_from_slice(&long.to_le_bytes());
    out[data + 40..][..8].copy_from_slice(&count.to_le_bytes());
    out[file + 56..][..8].copy_from_slice(&count.to_le_bytes());
    for at in [92, 96] {
        out[file + at..][..4].copy_from_slice(&(SIZE as u32).to_le_bytes());
    }
    out
}

/// Finding 18, on the X51v: the ring full of pictures not due yet, the
/// sound behind them in the file unread, the film stopped for it again and
/// again with the CPU at rest. The sound is now always there, a second
/// ahead, and every picture still comes, from the start and from a place
/// sought.
#[test]
fn sound_far_behind_its_pictures_in_the_file_never_breaks() {
    let film = sound_late(NINE, 5, 3_000);
    let mut once = NINE;
    let mut clip = Clip::open(&mut once, room()).unwrap();
    let (mut pictures, mut sounds) = (0, 0);
    while let Some(p) = clip.next(&mut once) {
        if p.of.0 == 0 {
            *[&mut pictures, &mut sounds][p.stream as usize] += 5;
        }
    }
    for seek in [None, Some(4_000_000)] {
        let mut file = &film[..];
        let clip = Clip::open(&mut file, room()).unwrap();
        let mut decoder = Box::new(Decoder::new());
        // (what the decoder keeps in it, and 1.5 s of the film)
        let mut ring = vec![0; 32_256 + 20 * 1024];
        let bases: Vec<usize> = (0..5).map(|k| k * ROOM).collect();
        let mut player =
            Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright).unwrap();
        let mut unit = chip(5);
        let mut now = 0;
        if let Some(t) = seek {
            player.seek(&mut file, t, false).unwrap();
            now = t;
        }
        let (mut shown, mut heard, mut to, mut stood, mut up) = (0, 0, now, 0, false);
        for _ in 0..4_000 {
            // A card's read a turn, the player a second ahead.
            for _ in 0..24 {
                player.fetch(&mut file);
            }
            while to < now + 1_000_000
                && let Some((t, _)) = player.sound()
            {
                (to, heard) = (t.max(to), heard + 1);
                player.sound_used();
            }
            player.draw(&mut decoder, &mut unit, 5 * ROOM, now).unwrap();
            let show = player.show(now);
            shown += usize::from(show.is_some());
            up |= show.is_some();
            if player.done() {
                break;
            }
            let over = player.ahead.over() && player.sound().is_none();
            if up && !over && to <= now {
                stood += 1;
            } else if up {
                now += 5_000;
            }
        }
        assert!(player.done(), "{seek:?}: stood at {now}");
        assert_eq!(stood, 0, "{seek:?}: the sound broke");
        if seek.is_none() {
            assert_eq!((heard, shown), (sounds, pictures));
        }
        assert_eq!(player.counts.jumped, 0, "{seek:?}");
    }
}

/// A film from the disk (`RP_FILM`), of any size, played as the X51v would:
/// each picture takes `RP_FILM_US` of its time (what its log says: 28.9 ms
/// for WMV9 at 320 x 240), a read of the card 2 ms, and the sound is taken
/// `RP_FILM_LEAD` ms ahead (a headset holds more than the speaker). The
/// sound never breaks: from the start and after each of five seeks, far
/// ones and back, 10 s each. Says how the pictures went.
#[test]
#[ignore = "needs a film: RP_FILM"]
fn a_film_from_the_disk_is_heard_without_a_break() {
    let ask = |name: &str, or: i64| std::env::var(name).map_or(or, |v| v.parse().unwrap());
    let film = std::fs::read(std::env::var("RP_FILM").unwrap()).unwrap();
    let (cost, lead) = (
        ask("RP_FILM_US", 28_900),
        ask("RP_FILM_LEAD", 1_000) * 1_000,
    );
    let mut file = &film[..];
    let clip = Clip::open(&mut file, room()).unwrap();
    let (w, h) = clip.size;
    let frame = Frame420::new(w.into(), h.into()).unwrap();
    let each = frame.bytes().next_multiple_of(4096);
    let mut decoder = Box::new(Decoder::new());
    let mut ring = vec![0; crate::call::RING];
    let bases: Vec<usize> = (0..5).map(|k| k * each).collect();
    let mut player =
        Player::new(clip, &mut decoder, &mut ring, &bases, each, Turn::Upright).unwrap();
    let mut unit: Chip = Unit::new(Twin::new(vec![0; 5 * each]));
    let mut broken = 0;
    for seek in [None, Some(40), Some(5), Some(41), Some(12), Some(28)] {
        let (from, mut to, mut up) = (seek.unwrap_or(0) * 1_000_000, 0, false);
        let was = player.counts;
        if seek.is_some() {
            player.seek(&mut file, from, false).unwrap();
        }
        let (mut now, mut wall, mut breaks, mut dry) = (from, 0i64, 0, false);
        let (mut longest, mut last, mut first) = (0, None, 0);
        while now < from + 10_000_000 {
            let mut spent = 500;
            let drawn = player.counts.drawn;
            player.draw(&mut decoder, &mut unit, 5 * each, now).unwrap();
            spent += cost * i64::from(player.counts.drawn - drawn);
            while to < now + lead
                && let Some((t, _)) = player.sound()
            {
                to = t.max(to);
                player.sound_used();
            }
            if player.fetch(&mut file) == Fetch::Read {
                spent += 2_000;
            }
            if player.show(now).is_some() {
                if let Some(l) = last.replace(wall) {
                    longest = longest.max(wall - l);
                } else {
                    first = wall;
                }
                up = true;
            }
            if up {
                let over = player.ahead.over() && player.sound().is_none();
                let out = !over && to <= now;
                breaks += usize::from(out && !dry);
                dry = out;
                if !out {
                    now += spent;
                }
            }
            wall += spent;
            assert!(wall < 60_000_000, "{seek:?}: stands at {now}");
        }
        let c = player.counts;
        println!(
            "{w} x {h}, from {seek:?} s: the first picture after {} ms, {} shown in 10 s, {} passed, {} jumped, the longest up {} ms; the sound broke {breaks} times",
            first / 1_000,
            c.shown - was.shown,
            c.passed + c.unseen - was.passed - was.unseen,
            c.jumped - was.jumped,
            longest / 1_000,
        );
        broken += breaks;
    }
    assert_eq!(broken, 0);
}

/// The picture gives way, never the sound: with nothing drawn for three
/// seconds the film goes on at a later key picture, those between not even
/// read; and with nobody looking its sound is read on alone, every frame of
/// it once and in order.
#[test]
fn pictures_far_behind_give_way_and_the_sound_goes_on() {
    let film = sound_late(NINE, 5, 3_000);
    let mut want = vec![];
    let (mut file, mut clip) = (&film[..], None);
    let clip = clip.insert(Clip::open(&mut file, room()).unwrap());
    while let Some(p) = clip.next(&mut file) {
        if p.stream == Stream::Sound && p.of.0 == 0 {
            want.push(p.time);
        }
    }
    for hidden in [false, true] {
        let mut file = &film[..];
        let clip = Clip::open(&mut file, room()).unwrap();
        let mut decoder = Box::new(Decoder::new());
        let mut ring = vec![0; 32_256 + 20 * 1024];
        let bases: Vec<usize> = (0..5).map(|k| k * ROOM).collect();
        let mut player =
            Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright).unwrap();
        let mut unit = chip(5);
        let (mut now, mut heard, mut last) = (0, vec![], 0);
        for _ in 0..4_000 {
            for _ in 0..24 {
                player.fetch(&mut file);
            }
            while heard.last().is_none_or(|t| *t < now + 1_000_000)
                && let Some((t, _)) = player.sound()
            {
                heard.push(t);
                player.sound_used();
            }
            let over = player.ahead.over() && player.sound().is_none();
            assert!(over || *heard.last().unwrap() > now, "a break at {now}");
            // (seen again, the shell seeks to the place heard)
            if hidden && now >= 2_000_000 {
                player.unseen();
            } else if !(2_000_000..5_000_000).contains(&now) {
                player.draw(&mut decoder, &mut unit, 5 * ROOM, now).unwrap();
                if let Some(s) = player.show(now) {
                    assert!(s.time >= last, "never back");
                    last = s.time;
                }
            }
            if if hidden { over } else { player.done() } {
                break;
            }
            now += 5_000;
        }
        assert!(hidden || player.done() && last > 8_000_000, "{last}");
        assert_eq!(heard, want, "hidden {hidden}");
        assert!(hidden || player.counts.jumped > 0);
    }
}

/// From a generated pattern, by ffmpeg.
pub(crate) const SLICES: &[u8] = include_bytes!("../testdata/slices.mkv");
pub(crate) const VORBIS: &[u8] = include_bytes!("../testdata/vorbis.mkv");
pub(crate) const FLAC: &[u8] = include_bytes!("../testdata/flac.mkv");
pub(crate) const WEB: &[u8] = include_bytes!("../testdata/web.flv");
pub(crate) const CAMERA: &[u8] = include_bytes!("../testdata/camera.mov");
pub(crate) const PHONE: &[u8] = include_bytes!("../testdata/phone.avi");
pub(crate) const FLASH: &[u8] = include_bytes!("../testdata/flash.avi");

/// Windows Media Video 8, smoothed, from the same encoder: the CPU's too, and
/// its key pictures of the other kind; held against Windows' own decoder by
/// `tools/video/compare_wmv8.py`.
pub(crate) const EIGHT: &[u8] = include_bytes!("../testdata/eight.wmv");

#[test]
fn a_smoothed_windows_eight_films_pictures_are_shown_in_order() {
    let want = straight(EIGHT);
    let run = play(EIGHT, 5, None, |_| 5_000);
    let got: Vec<u32> = run.shown.iter().map(|s| s.2).collect();
    assert_eq!(want.len(), 30);
    assert_eq!(got, want);
}

/// A ring too small to make them in is refused, not run out of.
#[test]
fn a_film_the_cpu_makes_needs_its_room() {
    let clip = Clip::open(&mut { NINE }, room()).unwrap();
    let mut decoder = Box::new(Decoder::new());
    let mut ring = vec![0; 40 * 1024];
    let bases: Vec<usize> = (0..5).map(|k| k * ROOM).collect();
    let player = Player::new(clip, &mut decoder, &mut ring, &bases, ROOM, Turn::Upright);
    assert!(matches!(player, Err(Stop::Size)));
}

/// Rows the CPU made are turned the way the chip turns its pictures.
#[test]
fn the_cpus_rows_turn_as_the_chips_pictures_do() {
    use crate::draw::Rows;
    use rp_wmv9::paint::Out;
    const EACH: usize = 256 * 96 * 3 / 2;
    // The first picture of a film, by the chip, each way.
    let first = |turn: Turn| {
        let mut file = MP4;
        let mut clip = Clip::open(&mut file, room()).unwrap();
        let mut decoder = Box::new(Decoder::new());
        decoder
            .begin(clip.video, clip.size, clip.video_setup())
            .unwrap();
        let p = loop {
            let p = clip.next(&mut file).unwrap();
            if p.stream == Stream::Video {
                break p;
            }
        };
        let data = &MP4[p.at as usize..][..p.len as usize];
        let vop = decoder.find(data, &mut 0).unwrap().unwrap();
        let mut unit = Unit::new(Twin::new(vec![0; 3 * EACH]));
        let frames = turned(turn);
        decoder
            .picture(&mut unit, data, &vop, &frames, 3 * EACH, &mut [])
            .unwrap();
        unit.wait().unwrap();
        unit.port().memory[..EACH].to_vec()
    };
    fn turned(turn: Turn) -> Frames {
        let (w, h) = if turn == Turn::Upright {
            (96, 80)
        } else {
            (80, 96)
        };
        Frames {
            frame: Frame420::new(w, h).unwrap(),
            turn,
            out: 0,
            past: EACH,
            future: 2 * EACH,
        }
    }
    let upright = first(Turn::Upright);
    let stride = 256;
    for turn in [Turn::Upright, Turn::Right, Turn::Left] {
        let want = first(turn);
        let mut unit = Unit::new(Twin::new(vec![0; 3 * EACH]));
        let frames = turned(turn);
        let mut rows = Rows {
            painter: &mut unit,
            frames: &frames,
            fault: None,
        };
        for plane in 0..3 {
            let (wide, tall) = if plane == 0 { (96, 80) } else { (48, 40) };
            let base = [0, 80 * stride, 80 * stride + stride / 2][plane];
            // (uneven parts, as the smoothing hands them on)
            for (from, to) in [(0, 8), (8, 24), (24, tall)] {
                let some: Vec<u8> = (from..to)
                    .flat_map(|y| upright[base + y * stride..][..wide].to_vec())
                    .collect();
                rows.rows(plane, from, wide, &some).unwrap();
            }
        }
        let got = &unit.port().memory[..EACH];
        let most = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(most <= Some(2), "{most:?}");
    }
}

/// Damage anywhere past the file's own head: the film ends, and every
/// picture is one of its own frames.
#[test]
fn a_damaged_windows_nine_film_ends() {
    let mut seed = 11u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize
    };
    for turn in 0..60 {
        let mut film = [NINE, EIGHT][turn % 2].to_vec();
        for _ in 0..1 + next() % 30 {
            let at = 6_000 + next() % (film.len() - 6_000);
            film[at] = next() as u8;
        }
        let run = play(&film, 5, None, |_| 5_000);
        assert!(run.shown.len() <= 90);
    }
}

#[test]
fn a_damaged_windows_film_ends() {
    let mut seed = 5u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize
    };
    for turn in 0..300 {
        let mut film = WINDOWS.to_vec();
        for _ in 0..1 + next() % 30 {
            let most = if turn % 2 == 0 { 1_500 } else { film.len() };
            film[next() % most] = next() as u8;
        }
        if turn % 3 == 0 {
            film.truncate(1 + next() % film.len());
        }
        let mut file = &film[..];
        let Ok(mut clip) = Clip::open(&mut file, room()) else {
            continue;
        };
        if turn % 5 == 0 {
            let _ = clip.seek(&mut file, (next() % 2_000_000) as i64);
        }
        let mut ring = Ahead::new(vec![0; 24 * 1024].leak());
        for step in 0.. {
            assert!(step < 200_000, "it stands still");
            match ring.fetch(&mut clip, &mut file) {
                Fetch::Read => {}
                Fetch::End => break,
                Fetch::Full => {
                    let has = |s| ring.peek(s, 0).is_some();
                    let s = [Stream::Video, Stream::Sound].into_iter().find(|&s| has(s));
                    ring.used(s.expect("full of nothing"));
                }
            }
        }
    }
}
