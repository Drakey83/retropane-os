//! Whole films played as the shell plays them, the decoder's twin drawing.

use super::*;
use rp_drv_mved::twin::Twin;
use rp_video::call::{InPlace, WINDOW};

const AVI: &[u8] = include_bytes!("../../../services/video/testdata/small.avi");
const MP4: &[u8] = include_bytes!("../../../services/video/testdata/small.mp4");
/// Room for a 96 x 80 frame either way up.
const EACH: usize = 256 * 96 * 3 / 2;
/// A picture of theirs (us).
const STEP: i64 = 40_000;

type Chip = Twin<Vec<u8>>;

struct Rig {
    film: Film<Chip>,
    engine: InPlace,
    file: &'static [u8],
    wall: i64,
    /// Pictures shown: the wall's time, the film's.
    shown: Vec<(i64, i64)>,
    /// The stream playing, since when, and what it holds.
    heard: Option<(u32, i64)>,
    bytes: Vec<u8>,
    deaf: bool,
}

impl Rig {
    fn open(file: &'static [u8], place: i64, playing: bool) -> Self {
        let bases: Vec<usize> = (0..6).map(|k| k * EACH).collect();
        let mut rig = Self {
            film: Film::new(
                Unit::new(Twin::new(vec![0; 6 * EACH])),
                &bases,
                EACH,
                6 * EACH,
                vec![0; WINDOW].leak(),
            ),
            engine: InPlace::new(24 * 1024),
            file,
            wall: 7_000_000,
            shown: vec![],
            heard: None,
            bytes: vec![],
            deaf: false,
        };
        let how = (file.len() as u64, Turn::Upright, place, playing);
        rig.film
            .open(&mut rig.engine, &mut reader(file), how)
            .unwrap();
        rig
    }

    /// The shell's threads for `us`, a millisecond at a time.
    fn run(&mut self, us: i64) {
        let end = self.wall + us;
        let mut sleep = 0;
        while self.wall < end {
            if sleep <= 0 {
                let next = self.film.turn(&mut self.engine, self.wall).unwrap();
                sleep = i64::from(next.sleep);
                if let Some(s) = next.show {
                    self.shown.push((self.wall, s.time));
                }
            }
            self.film
                .work(&mut self.engine, &mut reader(self.file), self.wall)
                .unwrap();
            // The Music player: a stream sounds 60 ms after it is opened.
            let stream = self.film.stream().filter(|_| !self.deaf);
            if stream != self.heard.map(|h| h.0) {
                self.heard = stream.map(|n| (n, self.wall + 60_000));
                self.bytes.clear();
            }
            if let Some((n, since)) = self.heard {
                let mut b = vec![0; OUT];
                if let Some(k) = self.film.sound(&mut self.engine, &mut b) {
                    self.bytes.extend_from_slice(&b[..k]);
                }
                self.film.heard(n, self.wall - since, self.wall);
            }
            self.wall += 1_000;
            sleep -= 1_000;
        }
    }
}

fn reader(file: &'static [u8]) -> impl FnMut(u64, &mut [u8]) -> bool {
    move |at, out| rp_video::clip::Source::read(&mut { file }, at, out)
}

#[test]
fn a_film_plays_to_its_end_in_time_with_its_sound() {
    for file in [AVI, MP4] {
        let mut r = Rig::open(file, 0, true);
        assert!(r.film.playing() && r.film.seeking());
        r.run(2_600_000);
        assert_eq!(r.shown.len(), 50);
        assert!(r.film.over() && !r.film.playing());
        // Its first picture is up before the sound; then each a refresh or
        // so from its time.
        let since = r.shown[1].0 - r.shown[1].1;
        for (k, &(wall, time)) in r.shown.iter().enumerate().skip(1) {
            assert_eq!(time, k as i64 * STEP);
            assert!((wall - time - since).abs() <= 8_000, "picture {k}");
        }
        assert_eq!(r.film.length().1, STEP);
        assert_eq!(r.film.counts().1, 0, "nothing refused");
        assert_eq!(r.film.place(), 0, "over: from the start the next time");
        // Played again, it starts over.
        r.shown.clear();
        r.film.play(true, r.wall);
        r.run(300_000);
        assert_eq!(r.shown[0].1, 0);
        assert!(r.shown.len() > 3);
    }
}

#[test]
fn without_a_sound_heard_it_plays_by_the_wall() {
    let mut r = Rig::open(AVI, 0, true);
    r.deaf = true;
    r.run(4_200_000);
    assert_eq!(r.shown.last().unwrap().1, 49 * STEP);
    assert!(r.film.over());
}

#[test]
fn held_up_it_stands_and_goes_on_from_there() {
    let mut r = Rig::open(MP4, 0, true);
    r.run(600_000);
    r.film.play(false, r.wall);
    let at = r.film.time();
    let n = r.shown.len();
    r.run(1_000_000);
    assert_eq!((r.shown.len(), r.film.time()), (n, at));
    assert!(!r.film.playing() && r.film.place() == at);
    // The sound's stream is held where it was, not begun again.
    let stream = r.film.stream();
    if let Some((_, since)) = &mut r.heard {
        *since += 1_000_000;
    }
    r.film.play(true, r.wall);
    r.run(200_000);
    assert_eq!(r.film.stream(), stream);
    let next = r.shown[n].1;
    assert!(next > at && next <= at + 2 * STEP, "{next} after {at}");
}

/// The app minimized and back (the owner 2026-12-25): one stream of sound
/// all the while, no picture drawn or read, and the picture heard at the
/// return is the first one seen.
#[test]
fn hidden_it_is_heard_on_and_comes_back_at_the_picture_heard() {
    for file in [AVI, MP4] {
        let mut r = Rig::open(file, 0, true);
        r.run(500_000);
        let (stream, before) = (r.film.stream(), r.shown.len());
        let heard = r.bytes.len();
        r.film.hide(&mut r.engine, r.wall).unwrap();
        assert!(r.film.shown().is_none() && r.film.playing());
        let drawn = r.film.counts().0.drawn;
        r.run(700_000);
        assert_eq!(r.shown.len(), before);
        assert_eq!(r.film.stream(), stream, "no gap in its sound");
        assert!(r.bytes.len() > heard, "{} then {heard}", r.bytes.len());
        assert_eq!(r.film.counts().0.drawn, drawn);
        let at = r.film.time();
        assert!((1_000_000..1_250_000).contains(&at), "{at}");
        assert_eq!(r.film.place(), at);
        // Back, in other frames.
        let bases: Vec<usize> = (0..6).rev().map(|k| k * EACH).collect();
        r.shown.clear();
        assert!(r.film.unhide(&bases, Turn::Upright, r.wall));
        r.run(300_000);
        let first = r.shown[0].1;
        assert!(
            (at - STEP..=at + 6 * STEP).contains(&first),
            "{first} for {at}"
        );
        assert!(r.shown.len() > 3);
        assert_eq!(r.film.counts().1, 0, "nothing refused");
        r.run(1_500_000);
        assert_eq!(r.shown.last().unwrap().1, 49 * STEP);
    }
}

#[test]
fn hidden_it_ends_in_its_time_and_a_seek_there_is_heard() {
    for deaf in [false, true] {
        let mut r = Rig::open(MP4, 0, true);
        r.deaf = deaf;
        r.run(200_000);
        r.film.hide(&mut r.engine, r.wall).unwrap();
        r.film.seek(1_000_000);
        r.run(100_000);
        assert!(r.film.time() >= 1_000_000 && r.film.playing());
        r.run(3_000_000);
        assert!(r.film.over() && r.film.place() == 0);
        // (again, as the setting may say)
        r.film.play(true, r.wall);
        r.run(400_000);
        assert!(r.film.playing() && r.film.time() < 500_000);
        assert_eq!(r.shown.iter().filter(|s| s.1 > 300_000).count(), 0);
        r.film.close(&mut r.engine);
    }
}

#[test]
fn with_fewer_frames_than_it_had_it_must_be_opened_again() {
    let mut r = Rig::open(MP4, 0, true);
    r.run(300_000);
    r.film.hide(&mut r.engine, r.wall).unwrap();
    assert!(!r.film.unhide(&[0; 5], Turn::Upright, r.wall));
}

#[test]
fn a_drag_shows_the_newest_place_and_the_sound_starts_there() {
    for file in [AVI, MP4] {
        let mut r = Rig::open(file, 0, true);
        r.run(300_000);
        let first = r.film.stream();
        r.shown.clear();
        for k in 0..40 {
            r.film.seek(k * STEP);
            assert_eq!(r.film.time(), k * STEP, "the time follows at once");
        }
        r.run(150_000);
        assert_eq!(r.shown[0].1, 39 * STEP, "one place, the last");
        assert_ne!(r.film.stream(), first);
        assert!(!r.bytes.is_empty());
        r.run(400_000);
        // Past the end there is no picture: the last is what comes.
        r.film.seek(i64::MAX);
        r.run(300_000);
        assert!(r.film.over());
    }
}

#[test]
fn opened_where_it_was_left_and_held_up() {
    let mut r = Rig::open(MP4, 800_000, false);
    r.run(200_000);
    assert_eq!(r.shown.iter().map(|s| s.1).collect::<Vec<_>>(), [800_000]);
    assert!(!r.film.playing() && !r.film.seeking());
    assert_eq!(r.film.size(), Some(((96, 80), (1, 1))));
    assert_eq!(r.film.close(&mut r.engine), 800_000);
    assert!(!r.film.is_open());
}

#[test]
fn turned_for_full_screen_the_picture_is_the_same_one() {
    let mut r = Rig::open(MP4, 0, true);
    r.run(500_000);
    let at = r.film.time();
    r.film.turned(Turn::Left);
    r.shown.clear();
    r.run(300_000);
    let s = r.film.shown().unwrap();
    assert_eq!(s.turn, Turn::Left);
    assert_eq!(r.shown[0].1, at, "from the picture it was at");
    // Turned to where it is already: nothing done.
    r.film.turned(Turn::Left);
    assert!(!r.film.seeking());
}

/// How the codec's owner knows a film is open.
type Open = fn(&Film<Chip>) -> bool;

/// What is done to a film that plays.
#[derive(Clone, Copy)]
enum Then {
    /// Moved to another place.
    Sought,
    /// Into the full screen (its picture turned).
    Full,
    /// Held up this long (us), then on.
    Held(i64),
}

/// A film played 0.3 s, then `then` done, then played on, looked at each millisecond as the loop does:
/// when the codec was put to sleep (ms from the start). `told`: whether it
/// is told what sounds, as it wasn't until kit 21.
fn slept(file: &'static [u8], then: Then, open: Open, told: bool) -> Vec<i64> {
    let mut r = Rig::open(file, 0, true);
    let (mut quiet, mut at, from) = (rp_audio::Quiet::default(), vec![], r.wall);
    let mut run = |r: &mut Rig, us: i64| {
        let end = r.wall + us;
        while r.wall < end {
            r.run(1_000);
            let wants = r.film.playing() && r.film.stream().is_some();
            let sounds = wants && r.heard.is_some_and(|h| r.wall >= h.1);
            let look = rp_audio::Look {
                sounds: sounds && told,
                wants,
                film: open(&r.film),
                dark: false,
            };
            if quiet.look(look, ((r.wall - from) / 1000) as u32) {
                at.push((r.wall - from) / 1000);
                // (a new sound wakes it: its time starts over)
                quiet.over(((r.wall - from) / 1000) as u32);
            }
        }
    };
    run(&mut r, 300_000);
    match then {
        Then::Sought => r.film.seek(20 * STEP),
        Then::Full => r.film.turned(Turn::Left),
        Then::Held(us) => {
            r.film.play(false, r.wall);
            run(&mut r, us);
            r.film.play(true, r.wall);
        }
    }
    run(&mut r, 400_000);
    at
}

/// The codec sleeps in no seek and no short pause. Each fault it was
/// shipped or nearly shipped with is run beside it, and must show.
#[test]
fn a_seek_and_the_full_screen_leave_the_codec_up() {
    for file in [AVI, MP4] {
        for then in [Then::Sought, Then::Full] {
            assert_eq!(slept(file, then, Film::has_sound, true), []);
            // The player's stream taken for the film (b24faf4e9): it is
            // gone while the film seeks.
            let was = slept(file, then, |f| f.stream().is_some(), true);
            assert!(!was.is_empty(), "the old way slept in it");
        }
    }
}

#[test]
fn a_pause_of_two_seconds_leaves_the_codec_up_and_a_long_one_does_not() {
    for file in [AVI, MP4] {
        assert_eq!(
            slept(file, Then::Held(2_000_000), Film::has_sound, true),
            []
        );
        let long = slept(file, Then::Held(6_000_000), Film::has_sound, true);
        assert_eq!(long.len(), 1);
        assert!((5_290..=5_310).contains(&long[0]), "5 s after: {long:?}");
        // Counted from the sound's start (kit 20): 4.9 s into the pause's
        // quiet it had 5.2 behind it already.
        let was = slept(file, Then::Held(4_900_000), Film::has_sound, false);
        assert!(!was.is_empty(), "the old way slept in the pause");
        assert_eq!(
            slept(file, Then::Held(4_900_000), Film::has_sound, true),
            []
        );
    }
}

#[test]
fn a_film_shut_has_no_sound_and_one_held_up_has() {
    let mut r = Rig::open(AVI, 0, true);
    r.run(300_000);
    r.film.play(false, r.wall);
    r.run(50_000);
    assert!(r.film.has_sound());
    r.film.close(&mut r.engine);
    assert!(!r.film.has_sound());
}

#[test]
fn what_is_no_film_says_so() {
    let mut r = Rig::open(AVI, 0, true);
    let text: &'static [u8] = &[b'x'; 4000];
    let how = (4000, Turn::Upright, 0, true);
    let why = r.film.open(&mut r.engine, &mut reader(text), how);
    assert_eq!(why, Err(Why::Kind));
    assert!(!r.film.is_open() && r.film.stream().is_none());
    // Unreadable part of the way through: it ends, the shell does not.
    let how = (AVI.len() as u64, Turn::Upright, 0, true);
    let mut file = |at: u64, out: &mut [u8]| at < 20_000 && reader(AVI)(at, out);
    r.film.open(&mut r.engine, &mut file, how).unwrap();
    for k in 0..4_000 {
        let _ = r.film.turn(&mut r.engine, k * 1_000);
        let _ = r.film.work(&mut r.engine, &mut file, k * 1_000);
    }
}

const PAGE: (u16, u16, u16, u16) = (0, 112, 480, 270);
const FULL: (u16, u16, u16, u16) = (0, 0, 480, 640);

#[test]
fn a_film_is_as_large_as_its_room_and_keeps_its_shape() {
    let up = |size, pixel| lay(size, pixel, Turn::Upright, PAGE).unwrap();
    assert_eq!(up((480, 272), (1, 1)).out, (476, 270));
    assert_eq!(up((640, 480), (1, 1)).out, (360, 270));
    assert_eq!(up((640, 480), (1, 1)).at, (60, 112));
    assert_eq!(up((320, 136), (1, 1)).out, (480, 204));
    assert_eq!(up((352, 288), (12, 11)).out, (360, 270));
    let full = lay((640, 360), (1, 1), Turn::Left, FULL).unwrap();
    assert_eq!(
        (full.part, full.out, full.at),
        ((360, 640), (360, 640), (60, 0))
    );
    // 854 pixels in 864 of macroblocks: the ten first rows are filling.
    let wide = lay((854, 480), (1, 1), Turn::Left, FULL).unwrap();
    assert_eq!((wide.row, wide.part), (10, (480, 854)));
    // More than twice the panel: nothing the scaler can do.
    assert_eq!(lay((1400, 800), (1, 1), Turn::Left, FULL), None);
}

#[test]
fn every_lay_is_one_the_plane_takes() {
    for w in (16..=720).step_by(6) {
        for h in (16..=576).step_by(10) {
            for (turn, room) in [(Turn::Upright, PAGE), (Turn::Left, FULL)] {
                let Some(l) = lay((w, h), (1, 1), turn, room) else {
                    continue;
                };
                let fine = |l: Lay| {
                    for (p, o) in [(l.part.0, l.out.0), (l.part.1, l.out.1)] {
                        assert!(
                            p % 2 == 0 && o % 2 == 0 && p <= 2 * o && o <= 8 * p,
                            "{l:?}"
                        );
                    }
                    assert!(l.at.0 + l.out.0 <= room.0 + room.2, "{l:?}");
                    assert!(l.at.1 + l.out.1 <= room.1 + room.3, "{l:?}");
                    assert!(l.at.1.is_multiple_of(2) && l.row.is_multiple_of(2));
                };
                fine(l);
                for free in [0..300, 200..640, 180..222] {
                    if let Some(c) = l.cut(free.clone()) {
                        fine(c);
                        assert!(
                            c.at.1 >= free.start || l.at.1 >= free.start,
                            "{l:?} {c:?} over {free:?}"
                        );
                        assert!(
                            c.at.1 + c.out.1 <= free.end + 1,
                            "{l:?} {c:?} over {free:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_menu_over_the_film_takes_its_part_of_the_window() {
    let l = lay((480, 272), (1, 1), Turn::Upright, PAGE).unwrap();
    assert_eq!(l.cut(0..640), Some(l));
    assert_eq!(l.cut(400..640), None);
    let c = l.cut(0..300).unwrap();
    assert_eq!((c.at, c.row), (l.at, 0));
    assert!((294..=300).contains(&(c.at.1 + c.out.1)), "{c:?}");
}

#[test]
fn the_small_picture_has_the_films_colors() {
    // Left half red, right half blue, in a frame of 256 a row.
    let (w, h) = (192u16, 108u16);
    let mut frame = vec![0u8; 256 * 112 * 3 / 2];
    let yuv = [[81u8, 90, 240], [41, 240, 110]];
    for y in 0..112 {
        for x in 0..192 {
            frame[y * 256 + x] = yuv[x / 96][0];
            if y < 56 && x < 96 {
                frame[(112 + y) * 256 + x] = yuv[x / 48][1];
                frame[(112 + y) * 256 + 128 + x] = yuv[x / 48][2];
            }
        }
    }
    let mut out = vec![0; crate::films::PICTURE_BYTES];
    let mut read = |at: usize, b: &mut [u8]| b.copy_from_slice(&frame[at..at + b.len()]);
    small_picture(&mut read, (0, 256, 112), (w, h), &mut out);
    let at =
        |x: usize, y: usize| u16::from_le_bytes([out[2 * (y * 96 + x)], out[2 * (y * 96 + x) + 1]]);
    let (red, blue) = (at(20, 20), at(70, 40));
    assert!(
        red >> 11 >= 30 && red & 0x1F <= 1 && red >> 5 & 63 <= 2,
        "{red:#x}"
    );
    assert!(
        blue & 0x1F >= 30 && blue >> 11 <= 1 && blue >> 5 & 63 <= 2,
        "{blue:#x}"
    );
}

#[test]
fn the_pen_in_full_screen_is_where_the_eye_sees_it() {
    // The panel's bottom left is the held screen's top left.
    assert_eq!(held_turned((0, 639)), (0, 0));
    assert_eq!(held_turned((479, 0)), (639, 479));
}
