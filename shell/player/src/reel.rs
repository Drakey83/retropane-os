//! What the shell's loop does for the films (R1111,
//! docs/design/videos-rule0.md): the one asked for opened, played and shut,
//! its place kept; the cards walked; and while nothing plays, a small
//! picture of each film not yet known made by the player itself. No
//! register and no thread in it: the PC plays it whole.
//!
//! Rule 0. A phone's gallery makes its films' small pictures in another
//! process, with a second decoder. The 2700G has one, and one engine is all
//! this memory holds. Ours takes turns at them: a film held up is shut, its
//! picture left on the panel in a frame the next film isn't given, and the
//! owner's next touch puts it back where it stood, so one engine looks
//! after both and nobody sees it change hands.

use rp_drv_mved::{Frame420, unit::Port};
use rp_hal_api::BlockDevice;
use rp_video::{
    call::{Engine, Why},
    draw::Turn,
};

use crate::{
    film::{Film, Show, small_picture},
    filmfile::FilmFile,
    films::{About, Films, Known},
    filmwords::{Stands, Wants, Word},
};

/// Frames a film is given at least.
pub const FEWEST: usize = 5;
/// ... and one only looked at, for its small picture.
const LOOKED: usize = rp_video::play::LOOK_FRAMES;
/// ... and at most, here.
pub const MOST: usize = 8;
/// A film that shows nothing of itself this long (ms) has no small picture.
const NO_PICTURE_MS: u32 = 8_000;

/// What the owner reads when a film's frames find no room.
pub const NO_ROOM: &str = "Not enough video memory is free";
/// Why the full screen can't be had (48 bytes at most, a line of the page).
pub const NOT_FULL: [&str; 3] = [
    "Not enough video memory free for full screen",
    "This film can't be shown in full screen",
    "The screen was busy. Try full screen again",
];

/// The decoder's machine, whose frames can be read back.
pub trait Sees: Port {
    /// The memory at `at` into `out`.
    fn see(&self, at: usize, out: &mut [u8]);
}

/// The cards in now: the install's, then the other. Each with the sector its
/// volume starts on.
pub type Cards<'a, C> = [Option<(&'a mut C, u32)>; 2];

/// A film's picture in pixels, and a pixel's shape.
pub type Size = ((u16, u16), (u8, u8));

/// The film held up, shut: its picture is still on the panel.
#[derive(Clone, Copy, Debug)]
struct Still {
    place: i64,
    length: (i64, i64),
    size: Size,
    show: Show,
}

/// Whether a picture of `size` fits a frame of `each` bytes, upright and
/// turned.
fn fits((w, h): (u16, u16), each: usize) -> bool {
    let whole = |v: u16| u32::from(v).next_multiple_of(16);
    let (w, h) = (whole(w), whole(h));
    let holds = |w, h| Frame420::new(w, h).is_some_and(|f| f.bytes() <= each);
    holds(w, h) && holds(h, w)
}

/// What the loop keeps.
pub struct Reel {
    /// What the owner wants.
    pub wants: Wants,
    /// The film open for the owner, one open to be learned (since when).
    up: Option<u8>,
    looks: Option<(u8, u32)>,
    still: Option<Still>,
    /// The next opening's place (us), if not where the film was left.
    at: Option<i64>,
    /// The frames lent, as the display knows them.
    bases: [usize; MOST],
    frames: usize,
    each: usize,
    /// ... and as the film open was given them.
    given: usize,
    /// The sizes frames come in, small to large; the one asked for, and the
    /// largest there is memory for.
    steps: &'static [usize],
    step: usize,
    most: usize,
    /// Where the owner's film stands, and whether it plays: for opening it
    /// again in larger frames.
    stood: (i64, bool),
    /// Both cards were set to be walked.
    walked: bool,
    /// The film up has shown a picture.
    seen: bool,
    /// The app is minimized: the film up is heard and not seen, with none
    /// of the 2700G.
    hidden: bool,
    /// What the full screen needs is there ([`Self::widen`]).
    wide: bool,
}

/// The parts a pass works with.
pub struct Parts<'a, P, E, C> {
    /// The film's player.
    pub film: &'a mut Film<P>,
    /// The engine behind the wall.
    pub engine: &'a mut E,
    /// The films found.
    pub films: &'a mut Films,
    /// The open film's file.
    pub file: &'a mut FilmFile,
    /// The cards.
    pub cards: Cards<'a, C>,
    /// Room for a small picture: [`crate::films::ROOM`] bytes.
    pub room: &'a mut [u8],
    /// The wall's time (us), and the loop's (ms).
    pub wall: i64,
    /// The loop's.
    pub now: u32,
}

impl<P: Sees, E: Engine<P>, C: BlockDevice> Parts<'_, P, E, C> {
    fn open(&mut self, n: u8, how: (Turn, i64, bool)) -> Result<(), Why> {
        let (card, path, _) = self.films.place(n.into()).ok_or(Why::Read)?;
        let (c, start) = self.cards[usize::from(card & 1)]
            .as_mut()
            .ok_or(Why::Read)?;
        if !self.file.open(*c, *start, path) {
            return Err(Why::Read);
        }
        let file = &*self.file;
        self.film.open(
            self.engine,
            &mut |at, out| file.read(*c, *start, at, out),
            (file.size, how.0, how.1, how.2),
        )
    }

    fn work(&mut self, n: u8) -> Result<bool, Why> {
        let card = self.films.place(n.into()).map_or(0, |p| p.0);
        let (c, start) = self.cards[usize::from(card & 1)]
            .as_mut()
            .ok_or(Why::Read)?;
        let file = &*self.file;
        self.film.work(
            self.engine,
            &mut |at, out| file.read(*c, *start, at, out),
            self.wall,
        )
    }

    /// Film `n` can't be played: kept, unless it is the card or the chip
    /// that failed.
    fn bad(&mut self, n: u8, why: Why) {
        if matches!(why, Why::Read | Why::Unit) {
            return;
        }
        self.keep(n, Known::No(why));
    }

    /// ... met as it was learned: not tried again until the cards are
    /// walked again, whatever failed.
    fn no_look(&mut self, n: u8, why: Why) {
        self.bad(n, why);
        if self.films.known(n.into()) == Known::NotYet {
            self.films.know_not(n.into(), why);
        }
    }

    fn keep(&mut self, n: u8, known: Known) {
        if let Some((c, start)) = &mut self.cards[0] {
            // (not written: known until the next start)
            let _ = self.films.keep(*c, *start, n.into(), known, self.room);
        } else {
            self.films.learned(n.into(), known);
        }
    }

    /// The film open now learned from its picture on the panel, left at
    /// `place` (ms). Whether it could be.
    fn learn(&mut self, n: u8, place: u32) -> bool {
        let (Some(show), Some((size, _))) = (self.film.shown(), self.film.size()) else {
            return false;
        };
        let whole = |v: u16| u32::from(v).next_multiple_of(16);
        let (Turn::Upright, Some(f)) = (show.turn, Frame420::new(whole(size.0), whole(size.1)))
        else {
            return false;
        };
        let (length, each) = self.film.length();
        self.room.fill(0);
        let port = &*self.film.port();
        small_picture(
            &mut |at, out| port.see(at, out),
            (show.at, f.stride as usize, f.height as usize),
            size,
            self.room,
        );
        self.keep(
            n,
            Known::Plays(About {
                size,
                each: each as u32,
                length: (length / 1000) as u32,
                place,
            }),
        );
        true
    }

    /// The film open for the owner shut, where it stands kept.
    fn shut(&mut self, n: u8) -> i64 {
        let ms = (self.film.place() / 1000) as u32;
        match self.films.known(n.into()) {
            Known::NotYet => _ = self.learn(n, ms),
            // (the same place within a second: nothing worth a write)
            Known::Plays(a) if a.place.abs_diff(ms) >= 1000 || ms == 0 => {
                if let Some((c, start)) = &mut self.cards[0] {
                    let _ = self.films.left(*c, *start, n.into(), ms);
                } else {
                    let a = About { place: ms, ..a };
                    self.films.learned(n.into(), Known::Plays(a));
                }
            }
            _ => {}
        }
        self.film.close(self.engine)
    }
}

impl Reel {
    /// Nothing wanted; frames come in the sizes `steps` (bytes, small to
    /// large).
    #[must_use]
    pub const fn new(steps: &'static [usize]) -> Self {
        Self {
            wants: Wants::NONE,
            up: None,
            looks: None,
            still: None,
            at: None,
            bases: [0; MOST],
            frames: 0,
            each: 0,
            given: 0,
            steps,
            step: 0,
            most: steps.len() - 1,
            stood: (0, false),
            walked: false,
            seen: false,
            hidden: false,
            wide: false,
        }
    }

    /// The frames lent: `each` bytes at each of `bases`.
    pub fn lent(&mut self, bases: &[usize], each: usize) {
        // (what the full screen had goes back with the frames)
        self.wide &= !bases.is_empty();
        self.frames = bases.len().min(MOST);
        self.bases[..self.frames].copy_from_slice(&bases[..self.frames]);
        self.each = each;
    }

    /// Bytes a frame is to have: the smallest size, until a film needs a
    /// larger one; then that one until the app is left.
    #[must_use]
    pub const fn each(&self) -> usize {
        self.steps[self.step]
    }

    /// There is no room for frames that large now: the next smaller ones.
    /// False: there are none.
    pub const fn no_larger(&mut self) -> bool {
        if self.step == 0 {
            return false;
        }
        self.step -= 1;
        self.most = self.step;
        true
    }

    /// Whether what a film needed was refused for want of memory alone.
    const fn short(&self) -> bool {
        self.most + 1 < self.steps.len()
    }

    /// Whether a film refused for `why` is to be tried in larger frames.
    fn grows(&mut self, why: Why) -> bool {
        let grows = why == Why::Size && self.step < self.most;
        if grows {
            self.step += 1;
            // (none to open it in before the larger ones are lent)
            self.frames = 0;
        }
        grows
    }

    /// Whether the engine and its frames are needed now. A still picture is
    /// a film shut for the others: it is to be opened again.
    #[must_use]
    pub fn needs(&self, films: &Films) -> bool {
        self.wants.opens() || self.up.is_some() || self.looks.is_some() || {
            self.still.is_some() || !self.wants.full && films.unknown().is_some()
        }
    }

    /// Whether the film open is one being learned: nothing of it is shown.
    #[must_use]
    pub const fn looking(&self) -> bool {
        self.looks.is_some()
    }

    /// The picture for the panel and its film's size and pixel.
    pub fn picture<P: Port>(&self, film: &Film<P>) -> Option<(Show, Size)> {
        if let Some(s) = self.still {
            return Some((s.show, s.size));
        }
        film.shown().zip(film.size()).filter(|_| self.up.is_some())
    }

    /// Whether the owner's film plays.
    pub fn plays<P: Port>(&self, film: &Film<P>) -> bool {
        self.up.is_some() && film.playing()
    }

    fn turn(&self) -> Turn {
        if self.wants.full && self.wide {
            Turn::Left
        } else {
            Turn::Upright
        }
    }

    /// What the full screen needs is there, or not: till then the film
    /// stays upright, in its place on the page. (Kit 20 turned it at the
    /// word: the full screen's memory refused, the page's plane went on
    /// reading an upright film out of frames drawn on their side.)
    pub fn widen<P: Port>(&mut self, on: bool, film: &mut Film<P>) {
        self.wide = on;
        if self.up.is_some() {
            film.turned(self.turn());
        }
    }

    /// The full screen asked for can't be had, in words for the page: the
    /// film stays there as it was, or comes back to it.
    pub fn narrow<P: Port>(&mut self, why: &'static str, film: &mut Film<P>, wall: i64) {
        self.word(Word::Full(false), film, wall);
        self.wants.narrow = Some(why);
    }

    /// The film shut meanwhile back, at `at` (us) or where it stood.
    fn back(&mut self, at: Option<i64>, playing: bool) {
        if let (Some(s), Some(n)) = (self.still, self.wants.film()) {
            self.at = Some(at.or(self.at).unwrap_or(s.place));
            self.wants.open(n, playing);
        }
    }

    /// Whether the cards were set to be walked.
    #[must_use]
    pub const fn walked(&self) -> bool {
        self.walked
    }

    /// Film `n` picked elsewhere (the ring) to be opened.
    pub fn pick(&mut self, n: u8) {
        self.at = None;
        // (memory short before may be free by now)
        self.most = self.steps.len() - 1;
        self.wants.open(n, true);
    }

    /// A word of the app before there is any player.
    pub fn first_word(&mut self, w: Word, version: u32, out: &mut [u8]) -> usize {
        match w {
            Word::Last => self.wants.last(),
            Word::Open(n) => self.pick(n),
            Word::Full(on) => self.wants.full = on,
            Word::Bar(on) => self.wants.bar = on,
            Word::Room(r) => self.wants.room = r,
            Word::After(k) => self.wants.after = k,
            Word::Seek(ms) if self.wants.opens() => self.at = Some(i64::from(ms) * 1000),
            Word::Go(on) => _ = self.wants.go_later(on),
            Word::Seek(_) | Word::State => {}
        }
        self.wants.say(Stands::None, (0, 0), version, out)
    }

    /// A word of the app.
    pub fn word<P: Port>(&mut self, w: Word, film: &mut Film<P>, wall: i64) {
        let up = self.up.is_some();
        match w {
            Word::Last => self.wants.last(),
            Word::Open(n) => self.pick(n),
            Word::Full(on) => {
                (self.wants.full, self.wants.narrow) = (on, None);
                if up {
                    film.turned(self.turn());
                } else if !self.wants.opens() {
                    self.back(None, false);
                }
            }
            Word::Bar(on) => self.wants.bar = on,
            Word::Room(r) => self.wants.room = r,
            Word::After(k) => self.wants.after = k,
            Word::Seek(ms) => {
                let us = i64::from(ms) * 1000;
                if self.wants.opens() {
                    self.at = Some(us);
                } else if up {
                    film.seek(us);
                } else {
                    self.back(Some(us), false);
                }
            }
            Word::Go(on) => {
                if self.wants.go_later(on) {
                } else if up {
                    film.play(on, wall);
                } else {
                    self.back(None, on);
                }
            }
            Word::State => {}
        }
    }

    /// The answer to every word ([`Wants::say`]).
    pub fn say<P: Port>(&self, film: &Film<P>, version: u32, out: &mut [u8]) -> usize {
        let (stands, times) = if let Some(s) = self.still.filter(|_| self.up.is_none()) {
            (Stands::Held, (self.at.unwrap_or(s.place), s.length.0))
        } else if self.up.is_none() {
            (Stands::None, (0, 0))
        } else {
            let stands = if !self.seen {
                Stands::Opening
            } else if film.over() {
                Stands::Over
            } else if film.playing() {
                Stands::Playing
            } else {
                Stands::Held
            };
            (stands, (film.time(), film.length().0))
        };
        self.wants.say(stands, times, version, out)
    }

    /// The film's thread met what the film can't go on from.
    pub fn lost<P: Sees, E: Engine<P>, C: BlockDevice>(
        &mut self,
        parts: &mut Parts<'_, P, E, C>,
        why: Why,
    ) {
        if self.grows(why) {
            if self.looks.take().is_some() {
                // Learned later. The film held up gives its frame back, and
                // stands again in a larger one first.
                self.back(None, false);
            } else if let Some(n) = self.up.take() {
                self.at = Some(self.stood.0);
                self.wants.open(n, self.stood.1);
            }
            self.still = None;
            return;
        }
        // (short of memory now: not what the card is to keep)
        let now = why == Why::Size && self.short();
        if let Some((n, _)) = self.looks.take() {
            if now {
                parts.films.know_not(n.into(), why);
            } else {
                parts.no_look(n, why);
            }
        } else if let Some(n) = self.up.take() {
            // (one that has played is no film that can't be)
            if !self.seen && !now {
                parts.bad(n, why);
            }
            if now {
                self.wants.refused(NO_ROOM);
            } else {
                self.wants.failed(why);
            }
        }
    }

    /// The film being learned let go, half learned or not.
    fn look_over<P: Sees, E: Engine<P>, C: BlockDevice>(&mut self, p: &mut Parts<'_, P, E, C>) {
        if self.looks.take().is_some() {
            p.film.close(p.engine);
        }
    }

    /// Everything shut, the place kept: the app is gone, or its memory is
    /// wanted.
    pub fn leave<P: Sees, E: Engine<P>, C: BlockDevice>(&mut self, p: &mut Parts<'_, P, E, C>) {
        self.look_over(p);
        if let Some(n) = self.up.take() {
            p.shut(n);
        }
        (self.still, self.at, self.frames) = (None, None, 0);
        self.hidden = false;
        (self.step, self.most) = (0, self.steps.len() - 1);
        p.film.seen();
        self.wants.leave();
    }

    /// The app minimized: a film that plays goes on, heard alone, its
    /// frames free to be given back. False: nothing plays, and the rest is
    /// [`Self::leave`]'s.
    pub fn hide<P: Sees, E: Engine<P>, C: BlockDevice>(
        &mut self,
        p: &mut Parts<'_, P, E, C>,
    ) -> bool {
        let Some(n) = self.up.filter(|_| self.plays(p.film)) else {
            return false;
        };
        if p.films.known(n.into()) == Known::NotYet {
            // Its picture while there is one: its place is kept with it.
            let ms = (p.film.place() / 1000) as u32;
            p.learn(n, ms);
        }
        if let Err(why) = p.film.hide(p.engine, p.wall) {
            self.lost(p, why);
            return false;
        }
        (self.still, self.at) = (None, None);
        (self.wants.full, self.wants.bar) = (false, false);
        self.hidden = true;
        true
    }

    /// Whether a film is heard and not seen.
    #[must_use]
    pub const fn hidden(&self) -> bool {
        self.hidden
    }

    /// The loop's pass while it is: `Some(more to do at once)`, or None
    /// when there is nothing left to hear.
    #[inline(never)]
    #[optimize(size)]
    pub fn unseen_pass<P: Sees, E: Engine<P>, C: BlockDevice>(
        &mut self,
        p: &mut Parts<'_, P, E, C>,
        time: &mut dyn FnMut() -> bool,
    ) -> Option<bool> {
        let n = self.up?;
        self.stood = (p.film.time(), p.film.playing());
        self.seen |= p.film.time() > 0;
        if p.film.over() {
            match self.wants.after {
                1 => self.next(p, n),
                2 => p.film.play(true, p.wall),
                _ => return None,
            }
            return self.up.map(|_| true);
        }
        loop {
            match p.work(n) {
                Ok(true) if time() => {}
                Ok(more) => return Some(more),
                Err(why) => {
                    self.lost(p, why);
                    return None;
                }
            }
        }
    }

    /// The next film down the list that can be played, after `n`'s end.
    fn next<P: Sees, E: Engine<P>, C: BlockDevice>(&mut self, p: &mut Parts<'_, P, E, C>, n: u8) {
        let rows = p.films.len();
        let at = (0..rows).find(|&r| p.films.row(r) == Some(n.into()));
        for r in at.map_or(rows, |r| r + 1)..rows {
            if let Some(k) = p.films.row(r).and_then(|k| u8::try_from(k).ok())
                && !matches!(p.films.known(k.into()), Known::No(_))
            {
                self.wants.open(k, true);
                let _ = self.wants.take_open();
                self.begin(p, k, true);
                if self.up.is_some() {
                    return;
                }
            }
        }
        // (the last of them: it is over)
        if let Some(old) = self.up.take() {
            p.shut(old);
        }
    }

    /// The app is back and new frames were lent ([`Self::lent`]): the film
    /// goes on where it is heard, seen.
    pub fn unhide<P: Sees, E: Engine<P>, C: BlockDevice>(&mut self, p: &mut Parts<'_, P, E, C>) {
        if !core::mem::take(&mut self.hidden) {
            return;
        }
        let playing = p.film.playing();
        // (frames of another size than its own: opened again in them)
        let n = if self.given == self.each {
            self.frames
        } else {
            0
        };
        if !p.film.unhide(&self.bases[..n], self.turn(), p.wall)
            && !self.wants.opens()
            && let Some(n) = self.up
        {
            self.at = Some(p.film.time());
            self.wants.open(n, playing);
        }
    }

    /// A film given the frames, all but the one on the panel: how many.
    fn give<P: Port>(&mut self, film: &mut Film<P>) -> usize {
        let mut free = [0; MOST];
        let mut n = 0;
        for &b in &self.bases[..self.frames] {
            if self.still.is_none_or(|s| s.show.at != b) {
                free[n] = b;
                n += 1;
            }
        }
        film.frames(&free[..n], self.each);
        self.given = self.each;
        n
    }

    /// The loop's pass, with the engine there and its frames lent. Whether
    /// there is more to do at once.
    #[inline(never)]
    #[optimize(size)]
    pub fn pass<P: Sees, E: Engine<P>, C: BlockDevice>(
        &mut self,
        p: &mut Parts<'_, P, E, C>,
        ready: bool,
        look: bool,
        time: &mut dyn FnMut() -> bool,
    ) -> bool {
        if ready && self.frames >= FEWEST {
            if let Some((n, playing)) = self.wants.take_open() {
                self.begin(p, n, playing);
                return true;
            }
            if let Some(n) = self.up.or(self.looks.map(|l| l.0)) {
                loop {
                    match p.work(n) {
                        Ok(true) if time() => {}
                        Ok(more) => {
                            self.shown(p);
                            if more || p.film.seeking() || self.looks.is_some() {
                                return true;
                            }
                            break;
                        }
                        Err(why) => {
                            self.lost(p, why);
                            return true;
                        }
                    }
                }
            }
        }
        if self.plays(p.film) {
            return false;
        }
        if self.find(p.films, &mut p.cards) {
            return true;
        }
        if ready && look && self.frames >= FEWEST {
            if !self.wants.full && self.look(p) {
                return true;
            }
            if self.still.is_some() && self.up.is_none() {
                // All are known: the owner's film stands ready again.
                self.back(None, false);
                return true;
            }
        }
        false
    }

    /// The cards walked, a folder a call, and what was kept of their films
    /// read. Whether there is more to do at once.
    pub fn find<C: BlockDevice>(&mut self, films: &mut Films, cards: &mut Cards<'_, C>) -> bool {
        if !core::mem::replace(&mut self.walked, true) {
            for (k, c) in cards.iter().enumerate() {
                if c.is_some() {
                    films.search(k as u8);
                }
            }
        }
        if let Some(k) = films.walks() {
            if let Some((c, start)) = &mut cards[usize::from(k & 1)] {
                films.step(*c, *start);
            } else {
                films.clear();
            }
            return true;
        }
        if films.forgetful() {
            if let Some((c, start)) = &mut cards[0] {
                films.recall(*c, *start);
            } else {
                films.none_kept();
            }
            return true;
        }
        self.wants.settle(films);
        self.wants.opens()
    }

    /// Film `n` opened for the owner.
    fn begin<P: Sees, E: Engine<P>, C: BlockDevice>(
        &mut self,
        p: &mut Parts<'_, P, E, C>,
        n: u8,
        playing: bool,
    ) {
        self.look_over(p);
        if let Some(old) = self.up.take() {
            p.shut(old);
        }
        let place = self.at.take();
        if place.is_none() {
            // Another film, not the one whose picture stands.
            self.still = None;
        }
        self.seen = false;
        let place = place.unwrap_or(match p.films.known(n.into()) {
            Known::Plays(a) => i64::from(a.place) * 1000,
            _ => 0,
        });
        if !self.hidden {
            if let Known::Plays(a) = p.films.known(n.into())
                && !fits(a.size, self.each)
                && let Some(k) = (self.step + 1..=self.most).find(|&k| fits(a.size, self.steps[k]))
            {
                // Its frames first, then it: not opened to be refused.
                (self.step, self.frames) = (k, 0);
                (self.still, self.at) = (None, Some(place));
                self.wants.open(n, playing);
                return;
            }
            if self.give(p.film) < FEWEST {
                // (its own picture's frame too: it needs them all)
                self.still = None;
                self.give(p.film);
            }
        }
        match p.open(n, (self.turn(), place, playing)) {
            Ok(()) => (self.up, self.stood) = (Some(n), (place, playing)),
            Err(why) => {
                p.bad(n, why);
                self.still = None;
                self.wants.failed(why);
            }
        }
    }

    /// A look at the pictures come since.
    fn shown<P: Sees, E: Engine<P>, C: BlockDevice>(&mut self, p: &mut Parts<'_, P, E, C>) {
        let there = p.film.shown().is_some() && !p.film.seeking();
        if let Some((n, since)) = self.looks {
            let ms = match p.films.known(n.into()) {
                Known::Plays(a) => a.place,
                _ => 0,
            };
            let late = p.now.wrapping_sub(since) > NO_PICTURE_MS || p.film.over();
            if there && p.learn(n, ms) {
                self.look_over(p);
            } else if there || late {
                self.lost(p, Why::Broken);
                p.film.close(p.engine);
            }
        } else if p.film.shown().is_some() {
            self.seen = true;
            self.still = None;
            self.stood = (p.film.time(), p.film.playing());
        }
    }

    /// The next film nothing is known of opened, a tenth of the way in (the
    /// first pictures are black, or a maker's name). The owner's, held up,
    /// is shut for it.
    fn look<P: Sees, E: Engine<P>, C: BlockDevice>(&mut self, p: &mut Parts<'_, P, E, C>) -> bool {
        let Some(n) = p.films.unknown().and_then(|n| u8::try_from(n).ok()) else {
            return false;
        };
        if let Some(up) = self.up {
            let (Some(show), Some(size)) = (p.film.shown(), p.film.size()) else {
                return false;
            };
            let length = p.film.length();
            // (its own place at its end too: the picture is its last)
            let time = p.film.time();
            let place = p.shut(up);
            self.up = None;
            self.still = Some(Still {
                place: if place == 0 { 0 } else { time },
                length,
                size,
                show,
            });
            if p.films.known(n.into()) != Known::NotYet {
                return true;
            }
        }
        if self.give(p.film) < LOOKED {
            return false;
        }
        match p.open(n, (Turn::Upright, 0, false)) {
            Ok(()) => {
                p.film.seek(p.film.length().0 / 10);
                self.looks = Some((n, p.now));
            }
            Err(why) => p.no_look(n, why),
        }
        true
    }
}

#[cfg(test)]
#[path = "reel_tests.rs"]
mod tests;
