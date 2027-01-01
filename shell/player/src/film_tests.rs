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
    /// What a turn of the film's thread takes (us).
    cost: i64,
    /// The sound taken no faster than it plays: its bytes a second. And
    /// the bytes taken.
    rate: Option<i64>,
    took: usize,
    /// The film's thread sleeps this much longer (us).
    sleep: i64,
}

impl Rig {
    fn open(file: &'static [u8], place: i64, playing: bool) -> Self {
        Self::with(file, place, playing, EACH)
    }

    /// In frames for 160 x 120, playing from its start.
    fn open_large(file: &'static [u8]) -> Self {
        Self::with(file, 0, true, 256 * 160 * 3 / 2)
    }

    fn with(file: &'static [u8], place: i64, playing: bool, each: usize) -> Self {
        let bases: Vec<usize> = (0..6).map(|k| k * each).collect();
        let mut rig = Self {
            film: Film::new(
                Unit::new(Twin::new(vec![0; 6 * each])),
                &bases,
                each,
                6 * each,
                vec![0; WINDOW].leak(),
            ),
            engine: InPlace::new(24 * 1024),
            file,
            wall: 7_000_000,
            shown: vec![],
            heard: None,
            bytes: vec![],
            deaf: false,
            cost: 0,
            rate: None,
            took: 0,
            sleep: 0,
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
        while self.wall < end {
            if self.sleep <= 0 {
                let next = self.film.turn(&mut self.engine, self.wall).unwrap();
                self.sleep = i64::from(next.sleep).max(self.cost);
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
                // (a quarter of a second ahead, as the mixer's ring)
                let due = self.rate.is_none_or(|r| {
                    (self.bytes.len() as i64) < (self.wall - since + 250_000) * r / 1_000_000
                });
                if due && let Some(k) = self.film.sound(&mut self.engine, &mut b) {
                    self.took += k;
                    self.bytes.extend_from_slice(&b[..k]);
                }
                self.film.heard(n, self.wall - since, self.wall);
            }
            self.wall += 1_000;
            self.sleep -= 1_000;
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

/// The app minimized and back (2026-12-25): one stream of sound all the
/// while, no picture drawn or read, and the picture heard at the return
/// is the first one seen.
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

/// A break in the sound and a late picture are each told, how long and
/// where; a film that runs, is held up or sought has none.
#[test]
fn a_break_in_the_sound_and_a_late_picture_are_counted() {
    let mut r = Rig::open(MP4, 0, true);
    r.run(500_000);
    r.film.play(false, r.wall);
    r.run(700_000);
    r.film.seek(200_000);
    r.film.play(true, r.wall);
    r.run(400_000);
    assert_eq!(r.film.steady(), Steady::default());
    // The film's thread kept from its work for 200 ms.
    r.wall += 200_000;
    r.run(200_000);
    let s = r.film.steady();
    assert_eq!(s.pictures.count, 1, "{s:?}");
    assert!((140_000..=200_000).contains(&s.pictures.longest), "{s:?}");
    assert_eq!(s.sound, Broken::default());
    // The sound held up for 150 ms.
    let (n, since) = r.heard.unwrap();
    r.heard = Some((n, since + 150_000));
    r.run(300_000);
    let s = r.film.steady();
    assert_eq!(s.sound.count, 1, "{s:?}");
    assert!((130_000..=160_000).contains(&s.sound.longest), "{s:?}");
    assert_eq!(r.film.steady(), Steady::default(), "said once");
}

/// The test film holds a picture for three pictures' time in 31 places, and
/// the X51v's log called them ours (2026-12-31): its own gaps are none, the
/// same gap with a picture left out in it is one, and so is a late one.
#[test]
fn a_gap_the_film_has_itself_is_not_a_picture_up_too_long() {
    let mut w = Watch::default();
    w.picture(1_000_000, 0, 33_000, 0);
    w.picture(1_100_000, 100_000, 33_000, 0);
    assert_eq!(w.so_far.pictures.count, 0, "the film's own");
    w.picture(1_200_000, 200_000, 33_000, 1);
    assert_eq!(w.so_far.pictures.count, 1, "one left out");
    w.picture(1_400_000, 300_000, 33_000, 1);
    assert_eq!(w.so_far.pictures.count, 2, "100 ms late");
}

/// The user on the X51v, kit 21. Every move of a drag began its seek over,
/// so with the X51v's 6 ms a picture none was shown while the stylus
/// moved.
#[test]
fn a_drag_shows_the_film_as_it_goes_on_a_player_as_slow_as_the_x51vs() {
    for (file, every) in [AVI, MP4]
        .into_iter()
        .flat_map(|f| [(f, 8), (f, 16), (f, 33)])
    {
        let mut r = Rig::open(file, 0, true);
        r.run(300_000);
        r.shown.clear();
        r.cost = 6_000;
        // 1.5 s of moves, up and down as a hand's.
        for k in 0..1_500 / every {
            let to = 300_000 + k * every * 1_000 + [0, 9_000, -7_000, 4_000][k as usize % 4];
            r.film.drag(to, r.wall);
            assert_eq!(r.film.time(), to, "the time follows at once");
            r.run(every * 1_000);
            assert!(r.film.stream().is_none(), "silent while it is held");
        }
        let n = r.shown.len();
        assert!(n >= 25, "{n} pictures, a move each {every} ms");
        assert!(r.film.dragged().is_some_and(|d| d as usize == n));
        // The finger rests: the very place, and it waits there.
        r.film.drag(1_200_000, r.wall);
        r.run(500_000);
        assert_eq!(r.film.shown().unwrap().time, 1_200_000);
        let n = r.shown.len();
        r.run(500_000);
        assert!(r.shown.len() == n && !r.film.seeking() && r.film.playing());
        // Let go: from there, with its sound.
        r.film.seek(1_200_000);
        r.shown.clear();
        r.run(400_000);
        assert!(r.film.dragged().is_none() && r.film.stream().is_some());
        assert_eq!(r.shown[0].1, 1_200_000);
        assert!(r.shown.len() > 3, "it goes on");
    }
}

/// However a drag ends, the film isn't left waiting.
#[test]
fn a_drag_cut_short_by_minimizing_goes_on_from_there() {
    let mut r = Rig::open(MP4, 0, true);
    r.run(300_000);
    r.film.drag(1_000_000, r.wall);
    r.run(20_000);
    r.film.hide(&mut r.engine, r.wall).unwrap();
    r.run(300_000);
    assert!(r.film.dragged().is_none() && r.film.playing());
    assert!(r.film.time() >= 1_000_000, "{}", r.film.time());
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

/// The ring's card is lower than half of a 480 row film: such a film would
/// be heard there with nothing seen.
#[test]
fn a_film_too_large_for_its_room_is_shown_with_its_edges_off() {
    let (w, h) = (424, 238);
    let room = (28, 150, w, h);
    for size in [(640, 480), (720, 480), (720, 576), (854, 480), (1280, 720)] {
        assert_eq!(lay(size, (1, 1), Turn::Upright, room), None, "{size:?}");
        let l = lay_filling(size, (1, 1), room).unwrap();
        for (p, o) in [(l.part.0, l.out.0), (l.part.1, l.out.1)] {
            assert!(p % 2 == 0 && o % 2 == 0 && p <= 2 * o, "{size:?} {l:?}");
        }
        assert!(l.at.0 >= 28 && l.at.0 + l.out.0 <= 28 + w, "{size:?} {l:?}");
        assert!(
            l.at.1 >= 150 && l.at.1 + l.out.1 <= 150 + h,
            "{size:?} {l:?}"
        );
        assert!(
            l.row.is_multiple_of(2) && l.row + l.part.1 <= size.1,
            "{l:?}"
        );
    }
    let l = lay_filling((640, 480), (1, 1), room).unwrap();
    assert_eq!((l.row, l.part, l.out), (2, (640, 476), (320, 238)));
    let small = lay((320, 240), (1, 1), Turn::Upright, room);
    assert_eq!(lay_filling((320, 240), (1, 1), room), small);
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

/// `film` with no index, as one never finished or cut short; `length`:
/// whether its head says how long it is.
fn no_index(film: &[u8], length: bool) -> &'static [u8] {
    let at = film.windows(4).rposition(|w| w == b"idx1").unwrap();
    let mut b = film[..at].to_vec();
    let head = film.windows(4).position(|w| w == b"movi").unwrap();
    for k in (0..head).filter(|_| !length) {
        let at = match &film[k..k + 4] {
            b"strh" => k + 40,
            b"avih" => k + 24,
            _ => continue,
        };
        b[at..at + 4].fill(0);
    }
    b.leak()
}

/// Kit 21 on the X51v: the bar let go further on, a film without a usable
/// index played on from where it was, silent up to that place.
#[test]
fn a_film_with_no_index_goes_where_asked_and_is_never_silent() {
    /// 160 x 120, 24 s.
    const LONG: &[u8] = include_bytes!("../../../services/video/testdata/long.avi");
    let at = LONG.windows(4).position(|w| w == b"auds").unwrap();
    let strf = LONG[at..].windows(4).position(|w| w == b"strf").unwrap() + at + 8;
    let rate = u32::from_le_bytes(LONG[strf + 8..strf + 12].try_into().unwrap());
    let two_seconds = |file, to: Option<i64>| {
        let mut r = Rig::open_large(file);
        r.rate = Some(rate.into());
        r.run(2_000_000);
        let before = r.film.time();
        if let Some(to) = to {
            r.film.seek(to);
        }
        r.took = 0;
        r.run(2_000_000);
        assert!(r.film.playing());
        (r.film.time() - before, r.took)
    };
    let (_, usual) = two_seconds(LONG, None);
    let least = usual / 2;
    let (went, heard) = two_seconds(no_index(LONG, true), Some(12_000_000));
    assert!((8_000_000..16_000_000).contains(&went), "{went}");
    assert!(heard > least, "{heard} bytes of {usual}");
    // Nowhere to go: it plays on, heard, and its time runs.
    let (went, heard) = two_seconds(no_index(LONG, false), Some(12_000_000));
    assert!((1_000_000..3_000_000).contains(&went), "{went}");
    assert!(heard > least, "{heard} bytes of {usual}");
}

/// A recording's film (R1243): in step with the picture up, held where a
/// pause, a seek or a film shut holds it.
#[test]
fn a_recording_hears_where_the_picture_is() {
    let mut r = Rig::open(MP4, 0, true);
    assert!(!r.film.glass(r.wall).1, "no picture yet");
    for _ in 0..20 {
        r.run(37_000);
        let (at, runs) = r.film.glass(r.wall);
        if runs {
            let up = r.film.shown().unwrap().time;
            assert!((up..=up + 2 * STEP).contains(&at), "{at}, its picture {up}");
        }
    }
    assert!(r.film.glass(r.wall).1);
    r.film.play(false, r.wall);
    let up = r.film.shown().unwrap().time;
    r.run(300_000);
    assert_eq!(r.film.glass(r.wall), (up, false), "paused");
    r.film.seek(400_000);
    r.run(300_000);
    let (at, runs) = r.film.glass(r.wall);
    assert_eq!((at, runs), (r.film.shown().unwrap().time, false));
    assert!(at.abs_diff(400_000) <= STEP as u64, "sought to {at}");
    // Its pictures no longer come, its clock goes on: it stands.
    r.film.play(true, r.wall);
    r.run(200_000);
    let up = r.film.shown().unwrap().time;
    assert_eq!(r.film.glass(r.wall + 1_000_000), (up, true));
    r.film.close(&mut r.engine);
    assert_eq!(r.film.glass(r.wall), (0, false));
}

/// R1255: a place far from its key picture, at a cost a picture that can't
/// get there in a second: the sound is heard a second after, at the very
/// place, and the pictures come up to it. A film held up, or one whose
/// picture is there sooner, waits for the picture as before.
#[test]
fn after_a_second_a_seek_is_heard_and_its_pictures_catch_up() {
    const TO: i64 = 1_400_000;
    let sought = |cost: i64, playing: bool| {
        let mut r = Rig::open(MP4, 0, true);
        r.run(200_000);
        r.film.play(playing, r.wall);
        r.film.seek(TO);
        (r.cost, r.heard) = (cost, None);
        r.shown.clear();
        let (since, mut heard, mut back) = (r.wall, None, i64::MAX);
        while r.wall < since + 4_000_000 && !r.film.over() {
            r.run(1_000);
            if heard.is_none() && r.film.stream().is_some() {
                heard = Some(r.wall - since);
            }
            back = back.min(r.film.time());
        }
        (r, heard, back)
    };
    let (r, heard, back) = sought(300_000, true);
    let heard = heard.expect("a sound");
    assert!((1_000_000..1_310_000).contains(&heard), "{heard}");
    assert_eq!(back, TO, "its bar never goes back");
    assert!(!r.film.seeking());
    // soon enough, or held up: the picture first, the very one
    for (cost, playing) in [(1_000, true), (300_000, false)] {
        let (r, heard, _) = sought(cost, playing);
        assert_eq!(r.shown[0].1, TO, "{cost} {playing}");
        assert!(heard.is_some());
    }
}
