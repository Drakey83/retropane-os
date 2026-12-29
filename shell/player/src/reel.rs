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
//! next touch puts it back where it stood, so one engine looks after both
//! and nobody sees it change hands.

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
    largepic::{self, Kept, Shot},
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
pub const NOT_FULL: [&str; 2] = [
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

/// The bytes a film's frames can have, small to large, all on whole pages.
/// A row takes 256, 512 or 768 bytes and a film stands both ways up, so
/// these are what pictures need whose longer side is 320, 352, 512, 640 and
/// 720, and PAL's 720 x 576. With 320's and 720's alone, 512 x 384 asked for
/// 40 % more than it needs, and there was room for four frames (kit 22.1).
pub const SIZES: [usize; 6] = [0x2_D000, 0x4_2000, 0x6_0000, 0x7_8000, 0x8_7000, 0xC_B000];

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
    /// What the goal is.
    pub wants: Wants,
    /// The film open for the owner; one open to be learned, since when, and
    /// the dark moments of it passed over for its small picture.
    up: Option<u8>,
    looks: Option<(u8, u32, u8)>,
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
    /// The film's last picture, on its way to the card.
    keeps: Option<Keep>,
}

/// A picture being kept large ([`crate::largepic`]).
#[derive(Clone, Copy, Debug)]
struct Keep {
    shot: Shot,
    name: Kept,
    /// Where its file starts, and the next strip.
    file: Option<u32>,
    next: u16,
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
    /// that failed, or was slow.
    fn bad(&mut self, n: u8, why: Why) {
        if matches!(why, Why::Read | Why::Unit | Why::Slow) {
            return;
        }
        self.keep(n, Known::No(why));
    }

    /// ... met as it was learned: not tried again until the cards are
    /// walked again, whatever failed.
    fn no_look(&mut self, n: u8, why: Why) {
        if self.films.again(n.into()) {
            // (it plays: its place and dark picture stay)
            self.films.know_not(n.into(), why);
            return;
        }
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

    /// The small picture of what is on the panel, into [`Self::room`]: the
    /// film's size, if it could be made.
    fn small(&mut self) -> Option<(u16, u16)> {
        let (Some(show), Some((size, _))) = (self.film.shown(), self.film.size()) else {
            return None;
        };
        let whole = |v: u16| u32::from(v).next_multiple_of(16);
        let (Turn::Upright, Some(f)) = (show.turn, Frame420::new(whole(size.0), whole(size.1)))
        else {
            return None;
        };
        self.room.fill(0);
        let port = &*self.film.port();
        small_picture(
            &mut |at, out| port.see(at, out),
            (show.at, f.stride as usize, f.height as usize),
            size,
            self.room,
        );
        Some(size)
    }

    /// The film open now learned from its picture on the panel, left at
    /// `place` (ms). Whether it could be.
    fn learn(&mut self, n: u8, place: u32) -> bool {
        let Some(size) = self.small() else {
            return false;
        };
        let (length, each) = self.film.length();
        let seen = match self.films.known(n.into()) {
            Known::Plays(a) => a.seen,
            _ => 0,
        };
        self.keep(
            n,
            Known::Plays(About {
                size,
                each: each as u32,
                length: (length / 1000) as u32,
                place,
                seen,
                ..About::default()
            }),
        );
        true
    }

    /// The film open for the owner shut, where it stands kept.
    fn shut(&mut self, n: u8) -> i64 {
        let ms = (self.film.place() / 1000) as u32;
        // (one refused before, and tapped, too)
        if !self.films.plays(n.into()) {
            self.learn(n, ms);
        }
        let first = self.films.seen(n.into());
        match self.films.known(n.into()) {
            // (the last one seen still, at the same place within a second:
            // nothing worth a write)
            Known::Plays(a) if first || a.place.abs_diff(ms) >= 1000 || ms == 0 && a.place > 0 => {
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
            keeps: None,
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

    /// The owner's film: which, its place in time as on the glass (us) and
    /// whether it runs ([`Film::glass`]).
    pub fn glass<P: Port>(&self, film: &Film<P>, wall: i64) -> Option<(usize, i64, bool)> {
        if let Some(s) = self.still {
            return Some((self.wants.film()?.into(), s.show.time, false));
        }
        let n = self.up.filter(|_| film.is_open())?;
        let (at, runs) = film.glass(wall);
        Some((n.into(), at, runs))
    }

    /// Whether the owner's film plays.
    pub fn plays<P: Port>(&self, film: &Film<P>) -> bool {
        self.up.is_some() && film.playing()
    }

    /// Whether the film is held up or over, its picture seen: on the ring's
    /// card it is put away then, its place and that very picture kept
    /// (ADR-0042 decisions 18 and 19), and its memory goes back.
    pub fn rests<P: Port>(&self, film: &Film<P>) -> bool {
        self.up.is_some()
            && self.seen
            && !self.wants.opens()
            && !film.seeking()
            && (film.over() || !film.playing())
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
            Word::Foot(r) => self.wants.foot = r,
            Word::After(k) => self.wants.after = k,
            Word::Seek(ms) | Word::Drag(ms) if self.wants.opens() => {
                self.at = Some(i64::from(ms) * 1000);
            }
            Word::Go(on) => _ = self.wants.go_later(on),
            Word::Seek(_) | Word::Drag(_) | Word::State | Word::Card => {}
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
            Word::Foot(r) => self.wants.foot = r,
            Word::After(k) => self.wants.after = k,
            Word::Seek(ms) | Word::Drag(ms) => {
                let us = i64::from(ms) * 1000;
                if self.wants.opens() {
                    self.at = Some(us);
                } else if up && matches!(w, Word::Drag(_)) {
                    film.drag(us, wall);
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
            Word::State | Word::Card => {}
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
        if let Some((n, ..)) = self.looks.take() {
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
        let last = if self.hidden { None } else { self.shot(p.film) };
        self.look_over(p);
        if let Some(n) = self.up.take() {
            p.shut(n);
        }
        self.keep(p.films, last);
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
        if !p.films.plays(n.into()) {
            // Its picture while there is one: its place is kept with it.
            let ms = (p.film.place() / 1000) as u32;
            p.learn(n, ms);
        }
        let last = self.shot(p.film);
        if let Err(why) = p.film.hide(p.engine, p.wall) {
            self.lost(p, why);
            return false;
        }
        self.keep(p.films, last);
        (self.still, self.at) = (None, None);
        (self.wants.full, self.wants.bar) = (false, false);
        self.hidden = true;
        true
    }

    /// The owner's film and its picture on the panel, up or held.
    fn shot<P: Port>(&self, film: &Film<P>) -> Option<(u8, Shot)> {
        let n = self.up.or(self.wants.film())?;
        let (show, (size, _)) = self.picture(film)?;
        let whole = |v: u16| u32::from(v).next_multiple_of(16);
        let (w, h) = show.turn.size(whole(size.0), whole(size.1));
        let f = Frame420::new(w, h)?;
        let shot = Shot {
            at: show.at,
            stride: f.stride as usize,
            rows: f.height as usize,
            size,
            turn: show.turn,
        };
        Some((n, shot))
    }

    /// `last` is to be kept large; its frame stays lent till it is
    /// ([`Self::kept_at`]).
    fn keep(&mut self, films: &mut Films, last: Option<(u8, Shot)>) {
        self.keeps = None;
        let Some((n, shot)) = last else {
            // (one half kept is none)
            self.unkeep(films);
            return;
        };
        if !matches!(films.known(n.into()), Known::Plays(_)) {
            return;
        }
        let name = Kept {
            key: films.key(n.into()),
            count: films.large.count.wrapping_add(1),
            whole: false,
        };
        films.large = name;
        films.version += 1;
        self.keeps = Some(Keep {
            shot,
            name,
            file: None,
            next: 0,
        });
    }

    /// Where the frame lies that is being kept.
    #[must_use]
    pub fn kept_at(&self) -> Option<usize> {
        self.keeps.map(|k| k.shot.at)
    }

    /// That frame was moved to `at`.
    pub fn kept_moved(&mut self, at: usize) {
        if let Some(k) = &mut self.keeps {
            k.shot.at = at;
        }
    }

    /// Its memory is wanted: a picture not whole yet is none.
    pub fn unkeep(&mut self, films: &mut Films) {
        self.keeps = None;
        if films.large.key != 0 && !films.large.whole {
            films.large.key = 0;
            films.version += 1;
        }
    }

    /// The next strip of it to the card. Whether there is more.
    #[inline(never)]
    #[optimize(size)]
    pub fn keep_on<P: Sees, C: BlockDevice>(
        &mut self,
        films: &mut Films,
        see: &P,
        card: Option<(&mut C, u32)>,
        room: &mut [u8],
    ) -> bool {
        let (Some(mut k), Some((c, start))) = (self.keeps, card) else {
            self.unkeep(films);
            return false;
        };
        let did = match k.file {
            None => largepic::begin(c, start).map(|lba| k.file = Some(lba)),
            Some(lba) if k.next < largepic::STRIPS => {
                largepic::strip(&mut |at, out| see.see(at, out), &k.shot, k.next, room);
                k.next += 1;
                largepic::write(c, lba, k.next - 1, room)
            }
            Some(lba) => {
                k.name.whole = true;
                largepic::finish(c, lba, k.name)
            }
        };
        if did.is_err() {
            self.unkeep(films);
            return false;
        }
        if k.name.whole {
            (self.keeps, films.large) = (None, k.name);
            films.version += 1;
            return false;
        }
        self.keeps = Some(k);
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
            // (as met later: in larger frames if that is all it wants)
            Err(why) => {
                (self.up, self.stood, self.still) = (Some(n), (place, playing), None);
                self.lost(p, why);
            }
        }
    }

    /// A look at the pictures come since.
    fn shown<P: Sees, E: Engine<P>, C: BlockDevice>(&mut self, p: &mut Parts<'_, P, E, C>) {
        let there = p.film.shown().is_some() && !p.film.seeking();
        if let Some((n, since, passed)) = self.looks {
            let ms = match p.films.known(n.into()) {
                Known::Plays(a) => a.place,
                _ => 0,
            };
            let late = p.now.wrapping_sub(since) > NO_PICTURE_MS;
            if there
                && let Some(part) = [25, 45, 65].get(usize::from(passed))
                && p.small().is_some()
                && crate::films::dull(&p.room[..crate::films::PICTURE_BYTES])
            {
                // A black moment is no picture of a film: further on.
                self.looks = Some((n, p.now, passed + 1));
                p.film.seek(p.film.length().0 / 100 * part);
            } else if there && p.learn(n, ms) {
                self.look_over(p);
            } else if there || p.film.over() {
                self.lost(p, Why::Broken);
                p.film.close(p.engine);
            } else if late {
                // (a slow card, not the film's fault: looked at again after
                // the next start, or when tapped)
                self.looks = None;
                p.no_look(n, Why::Slow);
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
            if p.films.unknown() != Some(n.into()) {
                return true;
            }
        }
        if self.give(p.film) < LOOKED {
            return false;
        }
        match p.open(n, (Turn::Upright, 0, false)) {
            Ok(()) => {
                p.film.seek(p.film.length().0 / 10);
                self.looks = Some((n, p.now, 0));
            }
            Err(why) => p.no_look(n, why),
        }
        true
    }
}

#[cfg(test)]
#[path = "reel_tests.rs"]
mod tests;
