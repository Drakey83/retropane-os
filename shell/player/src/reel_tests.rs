//! The loop's part played whole on the PC: cards with films on them, the
//! engine in place, the decoder's twin.

use std::{boxed::Box, string::String, vec, vec::Vec};

use rp_drv_mved::{twin::Twin, unit::Unit};
use rp_fat::AnyVolume;
use rp_hal_api::BlockError;
use rp_video::call::{InPlace, WINDOW};

use super::*;
use crate::films::ROOM;

const AVI: &[u8] = include_bytes!("../../../services/video/testdata/small.avi");
const MP4: &[u8] = include_bytes!("../../../services/video/testdata/small.mp4");
const EACH: usize = 256 * 96 * 3 / 2;
/// 160 x 120 (whole blocks: 128 rows), and more than [`EACH`] either way up.
const BIG: &[u8] = include_bytes!("../../../services/video/testdata/long.avi");
const LARGE: usize = 256 * 160 * 3 / 2;

type Chip = Twin<Vec<u8>>;

impl Sees for Chip {
    fn see(&self, at: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.memory[at..at + out.len()]);
    }
}

struct Card {
    data: Vec<u8>,
    writes: usize,
}

impl BlockDevice for Card {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        let at = lba as usize * 512;
        let from = self.data.get(at..at + buf.len());
        buf.copy_from_slice(from.ok_or(BlockError::OutOfRange)?);
        Ok(())
    }
    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        self.writes += 1;
        let at = lba as usize * 512;
        let to = self.data.get_mut(at..at + buf.len());
        to.ok_or(BlockError::OutOfRange)?.copy_from_slice(buf);
        Ok(())
    }
}

fn card(files: &[(&str, &[u8])]) -> (Card, u32) {
    let data = rp_fat::format::build(&rp_fat::format::Image {
        total_sectors: (64 << 20) / 512,
        sectors_per_cluster: 8,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let start = u32::from_le_bytes([data[454], data[455], data[456], data[457]]);
    let mut card = Card { data, writes: 0 };
    let mut scratch = vec![0; 32 * 1024];
    for (path, bytes) in files {
        AnyVolume::mount(&mut card, start)
            .unwrap()
            .put(path, bytes, &mut scratch)
            .unwrap();
    }
    (card, start)
}

struct Rig {
    film: Film<Chip>,
    engine: InPlace,
    films: &'static mut Films,
    file: &'static mut FilmFile,
    sd: Option<(Card, u32)>,
    cf: Option<(Card, u32)>,
    room: Vec<u8>,
    reel: Reel,
    us: i64,
    sleep: i64,
    /// The pictures on the panel: their frame, and how many of the owner's
    /// film came.
    on: Vec<(usize, i64)>,
    look: bool,
    /// Whether there is memory for larger frames; how often they came.
    room_for_large: bool,
    grown: usize,
}

macro_rules! parts {
    ($r:expr) => {
        Parts {
            film: &mut $r.film,
            engine: &mut $r.engine,
            films: &mut *$r.films,
            file: &mut *$r.file,
            cards: [
                $r.sd.as_mut().map(|(c, s)| (c, *s)),
                $r.cf.as_mut().map(|(c, s)| (c, *s)),
            ],
            room: &mut $r.room,
            wall: $r.us,
            now: ($r.us / 1000) as u32,
        }
    };
}

impl Rig {
    fn new(sd: &[(&str, &[u8])], cf: Option<&[(&str, &[u8])]>) -> Self {
        Self::on(card(sd), cf.map(card))
    }

    fn on(sd: (Card, u32), cf: Option<(Card, u32)>) -> Self {
        let mut reel = Reel::new(&[EACH, LARGE]);
        let bases: Vec<usize> = (0..6).map(|k| k * EACH).collect();
        reel.lent(&bases, EACH);
        Self {
            film: Film::new(
                Unit::new(Twin::new(vec![0; 6 * LARGE])),
                &[],
                0,
                6 * LARGE,
                vec![0; WINDOW].leak(),
            ),
            engine: InPlace::new(24 * 1024),
            films: Films::make(Box::leak(Box::new_uninit())),
            file: FilmFile::make(Box::leak(Box::new_uninit())),
            sd: Some(sd),
            cf,
            room: vec![0; ROOM],
            reel,
            us: 3_000_000,
            sleep: 0,
            on: vec![],
            look: true,
            room_for_large: true,
            grown: 0,
        }
    }

    /// Both threads for `ms`.
    fn run(&mut self, ms: u32) {
        for _ in 0..ms {
            // (as the image's loop lends them)
            if self.reel.frames == 0 {
                assert!(self.reel.picture(&self.film).is_none());
                if self.reel.each() == LARGE && !self.room_for_large {
                    assert!(self.reel.no_larger());
                }
                self.lend(6);
            }
            if self.sleep <= 0 {
                match self.film.turn(&mut self.engine, self.us) {
                    Ok(next) => self.sleep = next.sleep.into(),
                    Err(why) => {
                        let mut p = parts!(self);
                        self.reel.lost(&mut p, why);
                    }
                }
            }
            let mut k = 0;
            let mut p = parts!(self);
            // (the image's loop has the engine only while it is needed)
            let ready = self.reel.needs(p.films);
            self.reel.pass(&mut p, ready, self.look, &mut || {
                k += 1;
                k < 4
            });
            if let Some((s, _)) = self.reel.picture(&self.film)
                && self.on.last() != Some(&(s.at, s.time))
            {
                self.on.push((s.at, s.time));
            }
            self.us += 1000;
            self.sleep -= 1000;
        }
    }

    /// The app minimized for `ms`, as the image's loop has it: whether a
    /// film is still heard at the end of them.
    fn hidden(&mut self, ms: u32) -> bool {
        if !self.reel.hidden() {
            let mut p = parts!(self);
            if !self.reel.hide(&mut p) {
                self.reel.leave(&mut p);
                return false;
            }
            self.reel.lent(&[], 0);
        }
        for _ in 0..ms {
            self.film.turn(&mut self.engine, self.us).unwrap();
            let mut p = parts!(self);
            if self.reel.unseen_pass(&mut p, &mut || false).is_none() {
                self.reel.leave(&mut p);
                return false;
            }
            assert!(self.reel.picture(&self.film).is_none());
            self.us += 1000;
        }
        true
    }

    fn lend(&mut self, frames: usize) {
        let each = self.reel.each();
        self.grown += usize::from(each == LARGE);
        let bases: Vec<usize> = (0..frames).map(|k| k * each).collect();
        self.reel.lent(&bases, each);
    }

    /// ... and back.
    fn back(&mut self, frames: usize) {
        self.lend(frames);
        let mut p = parts!(self);
        self.reel.unhide(&mut p);
        self.sleep = 0;
    }

    fn word(&mut self, w: Word) {
        self.reel.word(w, &mut self.film, self.us);
    }

    fn says(&self) -> String {
        let mut b = [0; 200];
        let n = self.reel.say(&self.film, 0, &mut b);
        String::from_utf8(b[..n].to_vec()).unwrap()
    }
}

const JUNK: &[u8] = &[7; 5000];

#[test]
fn every_film_is_learned_once_and_the_last_one_stands_held_up() {
    let mut r = Rig::new(
        &[("a.avi", AVI), ("Trip/b.mp4", MP4), ("c.avi", JUNK)],
        Some(&[("d.mp4", MP4)]),
    );
    r.word(Word::Last);
    r.run(3000);
    assert_eq!(r.films.len(), 4);
    for row in 0..4 {
        let n = r.films.row(row).unwrap();
        match r.films.known(n) {
            Known::Plays(a) => {
                assert_eq!((a.size, a.each, a.length), ((96, 80), 40_000, 2000));
                assert!(r.films.has_picture(n));
                let mut pic = vec![0; ROOM];
                let (c, s) = r.sd.as_mut().unwrap();
                r.films.picture(c, *s, n, &mut pic).unwrap();
                assert!(pic.iter().any(|&b| b != 0));
            }
            k => assert_eq!((row, k), (2, Known::No(Why::Kind))),
        }
    }
    // The first that plays stands at its start.
    assert!(r.says().starts_with("h "), "{}", r.says());
    assert!(!r.reel.looking() && r.film.is_open());
    // Known on the next start with nothing decoded.
    let sd = r.sd.take().unwrap();
    let writes = sd.0.writes;
    let mut again = Rig::on(sd, r.cf.take());
    again.run(100);
    assert!(again.films.unknown().is_none() && !again.film.is_open());
    assert_eq!(again.sd.unwrap().0.writes, writes);
}

/// Something moves as the last film is learned (a touch, an answer to the
/// app): nothing was needed any more, and the film left for the owner
/// stayed shut under its still picture (emu-videos, 2026-12-25).
#[test]
fn the_owners_film_stands_ready_again_whatever_moves_at_the_last_look() {
    let mut r = Rig::new(&[("a.avi", AVI), ("b.mp4", MP4), ("c.avi", AVI)], None);
    r.word(Word::Last);
    while r.films.unknown().is_some() || !r.reel.walked() || !r.films.has_picture(0) {
        r.look = !r.reel.looking();
        r.run(1);
        assert!(r.us < 10_000_000, "never learned");
    }
    r.look = false;
    r.run(50);
    r.look = true;
    r.run(500);
    assert!((0..3).all(|n| r.films.has_picture(n)));
    assert!(r.film.is_open() && r.reel.still.is_none(), "{}", r.says());
}

#[test]
fn a_film_held_up_keeps_its_picture_while_others_are_learned() {
    let mut r = Rig::new(&[("a.avi", AVI), ("b.mp4", MP4), ("c.avi", AVI)], None);
    r.look = false;
    r.run(20);
    r.word(Word::Open(r.films.row(0).unwrap() as u8));
    // (nobody hears it here: it starts by the wall, 1.5 s on)
    r.run(2100);
    assert!(r.says().starts_with("p "), "{}", r.says());
    r.word(Word::Go(false));
    r.run(30);
    let (said, on) = (r.says(), *r.on.last().unwrap());
    assert!(said.starts_with("h ") && on.1 > 0, "{said}");
    r.look = true;
    r.run(1500);
    assert!(r.films.unknown().is_none());
    // The same words all the while, and at the end the same picture.
    assert_eq!(r.says(), said);
    assert_eq!(r.on.last().unwrap().1, on.1);
    r.word(Word::Go(true));
    r.run(2000);
    assert!(r.says().starts_with("p ") && r.on.last().unwrap().1 > on.1);
}

#[test]
fn a_touch_while_others_are_learned_is_answered_at_once() {
    let mut r = Rig::new(&[("a.avi", AVI), ("b.mp4", MP4), ("c.avi", AVI)], None);
    r.word(Word::Last);
    // (into the first look)
    while !r.reel.looking() {
        r.run(1);
    }
    let n = r.films.row(1).unwrap() as u8;
    r.word(Word::Open(n));
    r.run(100);
    assert!(!r.reel.looking());
    assert!(
        r.says().starts_with(&std::format!("p {n} ")),
        "{}",
        r.says()
    );
}

#[test]
fn a_film_is_left_where_it_was_and_goes_on_there() {
    let mut r = Rig::new(&[("a.avi", AVI)], None);
    r.run(500);
    r.word(Word::Open(0));
    r.run(2800);
    let mut p = parts!(r);
    r.reel.leave(&mut p);
    assert!(!r.film.is_open() && r.says().starts_with("- "));
    let Known::Plays(a) = r.films.known(0) else {
        panic!()
    };
    assert!(a.place > 1000, "{}", a.place);
    r.reel
        .lent(&(0..6).map(|k| k * EACH).collect::<Vec<_>>(), EACH);
    r.on.clear();
    r.word(Word::Last);
    r.run(200);
    assert_eq!(r.on, [(r.on[0].0, i64::from(a.place) * 1000)]);
    // Sought while it stands, shown full: the same place, turned.
    r.word(Word::Seek(400));
    r.word(Word::Full(true));
    r.reel.widen(true, &mut r.film);
    r.run(200);
    let (s, _) = r.reel.picture(&r.film).unwrap();
    assert_eq!((s.time, s.turn), (400_000, Turn::Left));
    assert!(r.says().ends_with(" 1 0"), "{}", r.says());
}

#[test]
fn a_film_that_cannot_play_says_why_and_is_not_tried_again() {
    let mut r = Rig::new(&[("a.avi", JUNK), ("b.mp4", MP4)], None);
    r.look = false;
    r.run(20);
    r.word(Word::Open(r.films.row(0).unwrap() as u8));
    r.run(20);
    assert!(r.says().starts_with("x ") && r.says().contains("Not an AVI"));
    assert_eq!(r.films.unknown(), r.films.row(1));
    // Its card gone: said, and not kept.
    let gone = r.sd.take();
    r.word(Word::Open(r.films.row(1).unwrap() as u8));
    r.run(20);
    assert!(r.says().contains("card can't be read"), "{}", r.says());
    assert_eq!(r.films.unknown(), r.films.row(1));
    r.sd = gone;
    r.word(Word::Open(r.films.row(1).unwrap() as u8));
    r.run(200);
    assert!(r.says().starts_with("p "));
}

#[test]
fn minimized_a_film_plays_on_and_is_seen_again_where_it_is() {
    for frames in [6, 5] {
        let mut r = Rig::new(&[("a.avi", AVI)], None);
        r.look = false;
        r.run(20);
        r.word(Word::Open(0));
        // (nobody hears it here: by the wall, 1.5 s on)
        r.run(1700);
        assert!(r.hidden(700));
        assert!(r.says().starts_with("p "), "{}", r.says());
        // Its small picture was made as it went, so its place can be kept.
        assert!(matches!(r.films.known(0), Known::Plays(_)));
        r.on.clear();
        r.back(frames);
        r.run(300);
        let at = r.on[0].1;
        assert!((700_000..1_300_000).contains(&at), "{at}");
        assert!(r.says().starts_with("p ") && r.film.is_open());
    }
}

#[test]
fn closed_or_held_up_while_minimized_its_place_is_kept() {
    let place = |r: &Rig| match r.films.known(0) {
        Known::Plays(a) => a.place,
        k => panic!("{k:?}"),
    };
    let mut r = Rig::new(&[("a.avi", AVI)], None);
    r.run(500);
    r.word(Word::Open(0));
    r.run(1700);
    assert!(r.hidden(1100));
    let mut p = parts!(r);
    r.reel.leave(&mut p);
    assert!(!r.film.is_open() && !r.reel.hidden());
    assert!(place(&r) > 800, "{}", place(&r));
    // Held up, it is shut at once: nothing to hear.
    r.back(6);
    r.word(Word::Last);
    r.run(200);
    assert!(r.says().starts_with("h ") && !r.hidden(1));
    assert!(!r.film.is_open() && place(&r) > 800);
}

#[test]
fn an_end_nobody_sees_goes_by_the_setting() {
    let films: &[(&str, &[u8])] = &[("a.avi", AVI), ("b.avi", JUNK), ("c.mp4", MP4)];
    for after in 0..3 {
        let mut r = Rig::new(films, None);
        r.run(1500);
        r.word(Word::After(after));
        r.word(Word::Open(r.films.row(0).unwrap() as u8));
        r.run(1700);
        let heard = r.hidden(3500);
        let up = r.reel.wants.film().map(usize::from);
        match after {
            0 => assert!(!heard && !r.film.is_open()),
            1 => {
                // Past the one that can't be played, and the last ends it.
                assert!(heard && up == r.films.row(2), "{up:?}");
                assert!(!r.hidden(4000));
            }
            _ => {
                assert!(heard && up == r.films.row(0));
                assert!(r.hidden(9000));
                r.back(6);
                r.run(300);
                assert!(r.reel.picture(&r.film).is_some());
            }
        }
    }
}

/// The install's own card out, or none there is: the films of the other are
/// found, learned once and played, their places known until the next start;
/// with neither card there are none, and nothing is waited for.
#[test]
fn without_the_installs_card_the_other_ones_films_play() {
    let mut r = Rig::new(&[], Some(&[("d.mp4", MP4), ("e.avi", JUNK)]));
    r.sd = None;
    r.word(Word::Last);
    r.run(2000);
    assert_eq!(r.films.len(), 2);
    assert!(!r.films.forgetful() && r.films.unknown().is_none());
    assert!(r.says().starts_with("h "), "{}", r.says());
    r.word(Word::Go(true));
    r.run(3100);
    let mut p = parts!(r);
    r.reel.leave(&mut p);
    let n = r.films.row(0).unwrap();
    assert!(matches!(r.films.known(n), Known::Plays(a) if a.place > 1000));

    let mut r = Rig::new(&[], None);
    r.sd = None;
    r.word(Word::Last);
    r.run(50);
    assert!(r.films.is_empty() && r.says().starts_with("- "));
    let mut p = parts!(r);
    assert!(!r.reel.pass(&mut p, true, true, &mut || false), "at rest");
}

#[test]
fn a_larger_film_gets_larger_frames_and_the_rest_stay_as_they_were() {
    let mut r = Rig::new(&[("a.avi", AVI), ("b.avi", BIG)], None);
    r.look = false;
    r.run(20);
    let (small, big) = (r.films.row(0).unwrap(), r.films.row(1).unwrap());
    r.word(Word::Open(small as u8));
    r.run(1700);
    assert!(r.grown == 0 && r.says().starts_with("p "), "{}", r.says());
    r.word(Word::Seek(5000));
    r.word(Word::Open(big as u8));
    r.word(Word::Seek(5000));
    r.run(1800);
    assert_eq!(r.grown, 1);
    assert!(r.says().starts_with("p "), "{}", r.says());
    let (s, size) = r.reel.picture(&r.film).unwrap();
    assert!(s.time >= 5_000_000 && size.0 == (160, 120), "{}", s.time);
    // Turned, and another film after it: the same frames.
    r.word(Word::Full(true));
    r.reel.widen(true, &mut r.film);
    r.run(1700);
    assert_eq!(r.reel.picture(&r.film).unwrap().0.turn, Turn::Left);
    r.word(Word::Open(small as u8));
    r.run(1700);
    assert!(r.grown == 1 && r.says().starts_with("p "), "{}", r.says());
    // Left: the usual ones for the next.
    let mut p = parts!(r);
    r.reel.leave(&mut p);
    assert_eq!(r.reel.each(), EACH);
}

#[test]
fn with_no_room_for_larger_frames_a_film_says_so_and_the_card_does_not_keep_it() {
    let mut r = Rig::new(&[("a.avi", AVI), ("b.avi", BIG)], None);
    r.room_for_large = false;
    r.look = false;
    r.run(20);
    let (small, big) = (r.films.row(0).unwrap(), r.films.row(1).unwrap());
    r.word(Word::Open(big as u8));
    r.run(400);
    assert!(r.says().contains("video memory"), "{}", r.says());
    assert_eq!(r.films.known(big), Known::NotYet);
    r.word(Word::Open(small as u8));
    r.run(1700);
    assert!(r.says().starts_with("p "), "{}", r.says());
    // Learned beside the others: refused until the cards are walked again.
    r.word(Word::Go(false));
    r.look = true;
    r.run(1500);
    assert_eq!(r.films.known(big), Known::No(Why::Size));
    let mut again = Rig::on(r.sd.take().unwrap(), None);
    again.look = false;
    again.run(100);
    assert_eq!(again.films.known(big), Known::NotYet);
}

#[test]
fn a_larger_film_is_learned_while_another_stands_held_up() {
    let mut r = Rig::new(&[("a.avi", AVI), ("b.avi", BIG)], None);
    r.look = false;
    r.run(20);
    r.word(Word::Open(r.films.row(0).unwrap() as u8));
    r.run(2100);
    r.word(Word::Go(false));
    r.run(30);
    let (said, on) = (r.says(), r.on.last().unwrap().1);
    r.look = true;
    r.run(3000);
    assert!(r.films.unknown().is_none() && r.grown == 1);
    let n = r.films.row(1).unwrap();
    assert!(matches!(r.films.known(n), Known::Plays(a) if a.size == (160, 120)));
    // The one held up stands where it stood.
    assert_eq!(r.says(), said);
    assert_eq!(r.on.last().unwrap().1, on);
}

#[test]
fn a_larger_film_heard_alone_is_seen_again_whatever_frames_come_back() {
    for room in [true, false] {
        let mut r = Rig::new(&[("b.avi", BIG)], None);
        r.look = false;
        r.run(20);
        r.word(Word::Open(0));
        r.run(1700);
        assert!(r.hidden(1000));
        if !room {
            r.reel.no_larger();
        }
        r.back(6);
        r.run(1800);
        if room {
            assert!(r.says().starts_with("p "), "{}", r.says());
            // On from where it was heard, not from its start: 0.2 s seen, 1 s
            // heard, and nobody hears it here for the 1.5 s after a start.
            let time = r.reel.picture(&r.film).unwrap().0.time;
            assert!((1_100_000..1_800_000).contains(&time), "{time}");
        } else {
            assert!(r.says().contains("video memory"), "{}", r.says());
        }
    }
}

#[test]
fn with_the_fewest_frames_every_film_is_still_learned() {
    // (kit 20 on the X51v: room for five; it stood an hour and learned none)
    let mut r = Rig::new(&[("a.avi", AVI), ("b.mp4", MP4), ("c.avi", AVI)], None);
    r.reel
        .lent(&(0..FEWEST).map(|k| k * EACH).collect::<Vec<_>>(), EACH);
    r.look = false;
    r.run(20);
    r.word(Word::Open(r.films.row(0).unwrap() as u8));
    r.run(2100);
    r.word(Word::Go(false));
    r.run(30);
    let (said, on) = (r.says(), r.on.last().unwrap().1);
    r.look = true;
    r.run(1500);
    assert!(r.films.unknown().is_none(), "a film was never looked at");
    assert!((0..3).all(|n| r.films.has_picture(n)));
    // The owner's film stands where it stood, and goes on from there.
    assert_eq!((r.says(), r.on.last().unwrap().1), (said, on));
    r.word(Word::Go(true));
    r.run(2000);
    assert!(r.says().starts_with("p ") && r.on.last().unwrap().1 > on);
}

#[test]
fn a_film_known_to_be_larger_gets_its_frames_before_it_is_opened() {
    let mut r = Rig::new(&[("b.avi", BIG)], None);
    r.run(3000);
    assert!(matches!(r.films.known(0), Known::Plays(a) if a.size == (160, 120)));
    let mut p = parts!(r);
    r.reel.leave(&mut p);
    let grown = r.grown;
    r.lend(6);
    r.word(Word::Open(0));
    let mut p = parts!(r);
    r.reel.pass(&mut p, true, false, &mut || false);
    assert!(!r.film.is_open() && r.reel.each() == LARGE);
    r.run(1700);
    assert!(
        r.grown == grown + 1 && r.says().starts_with("p "),
        "{}",
        r.says()
    );
}

#[test]
fn memory_free_again_is_asked_for_at_the_next_tap() {
    let mut r = Rig::new(&[("b.avi", BIG)], None);
    (r.look, r.room_for_large) = (false, false);
    r.run(20);
    r.word(Word::Open(0));
    r.run(400);
    assert!(r.says().contains("video memory"), "{}", r.says());
    r.room_for_large = true;
    r.word(Word::Open(0));
    r.run(1700);
    assert!(r.says().starts_with("p "), "{}", r.says());
}

#[test]
fn a_film_is_turned_only_once_the_full_screen_has_its_memory() {
    let mut r = Rig::new(&[("a.avi", AVI)], None);
    r.word(Word::Last);
    r.run(1500);
    r.word(Word::Open(0));
    r.run(300);
    let turn = |r: &Rig| r.reel.picture(&r.film).unwrap().0.turn;
    // Asked for, nothing there yet: it plays on, upright. (That its
    // picture moves is `emu-videos`' to see: nothing here plays its sound,
    // which the pictures go by.)
    r.word(Word::Full(true));
    r.run(300);
    assert!(r.says().starts_with("p "), "{}", r.says());
    assert_eq!(turn(&r), Turn::Upright);
    // Refused: the app is told, the film as it was.
    r.reel.narrow(NOT_FULL[0], &mut r.film, r.us);
    r.run(100);
    assert!(turn(&r) == Turn::Upright && r.says().ends_with(NOT_FULL[0]));
    // Given: turned; and the page again.
    r.word(Word::Full(true));
    assert!(!r.says().contains(NOT_FULL[0]), "asked again");
    r.reel.widen(true, &mut r.film);
    r.run(300);
    assert_eq!(turn(&r), Turn::Left);
    r.word(Word::Full(false));
    r.run(300);
    assert_eq!(turn(&r), Turn::Upright);
}
