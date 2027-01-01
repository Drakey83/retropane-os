//! The playback engine (ADR-0042): a film's packets in, pictures on the
//! display's plane at their times.
//!
//! The caller owns the machine and the time; the engine never waits. One
//! turn of its owner's loop is:
//!
//! 1. [`Player::fetch`] while there is time to spare: one packet read
//!    ahead;
//! 2. [`Player::sound`]: the next sound packet, for its decoder; the
//!    mixer's position is the film's [`Clock`];
//! 3. [`Player::draw`]: the next picture parsed and sent to the 2700G,
//!    which finishes it by itself;
//! 4. [`Player::show`]: the picture due now, to point the video plane at.
//!
//! **Late.** A picture that nothing else needs (a B picture) is passed
//! over before it is parsed; one that others need is drawn and not shown;
//! and a film that is [`BEHIND`] late jumps to the next key picture
//! already read. The sound is never touched for a picture.

use rp_drv_mved::{Frame420, unit::Fault};
use rp_mpeg4::{Error, Kind};

use crate::{
    ahead::Fetch,
    clip::{Clip, Source, Stream},
    draw::{Frames, Painter, Turn},
    feed::Held,
    parse::{Decoder, Shape},
};

/// Frames a player can have at most.
pub const MOST_FRAMES: usize = 8;
/// The fewest it can play with: two anchors, one drawn, one shown and one
/// the display may still be reading.
pub const FEWEST_FRAMES: usize = 5;
/// ... and to show one picture and be closed: two anchors, one drawn and the
/// one shown.
pub const LOOK_FRAMES: usize = 4;
/// The smallest ring of packets a player takes (512 KB plays anything
/// the decoder can keep up with).
pub const LEAST_RING: usize = 16 * 1024;
/// This late, the pictures up to the next key one are given up.
pub const BEHIND: i64 = 400_000;
/// This late, with no key picture read ahead, the file is looked in for a
/// later one, its pictures between never read ([`Player::fetch`]).
const LOST: i64 = 1_500_000;
/// ... and not again for this long (us of film).
const AGAIN: i64 = 1_000_000;
/// The sound held less than this past the film's time is read before any
/// more is drawn ([`Player::sound_short`]).
const SHORT: i64 = 600_000;
/// Pictures lost one after the other before the decoder is called broken.
const FAULTS: u32 = 8;

/// What a turn of [`Player::draw`] came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// A picture was sent to the decoder.
    Sent,
    /// The decoder is still at the last one.
    Busy,
    /// Every frame is in use: show one first.
    Full,
    /// No picture has been read ahead.
    Starved,
    /// The film is over, its last picture queued.
    End,
}

/// Why a film can't be played on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Its pictures use what the decoder has no way to draw.
    Refused(Error),
    /// Bigger than the frames given, or its size changed.
    Size,
    /// The decoder stopped again and again.
    Unit(Fault),
}

/// A picture to put on the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Its frame's first byte in 2700G memory.
    pub at: usize,
    /// Its time in the film.
    pub time: i64,
}

/// What became of the film's pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Drawn by the decoder.
    pub drawn: u32,
    /// Handed to the display.
    pub shown: u32,
    /// Passed over before parsing, being late.
    pub passed: u32,
    /// Drawn but too late to show.
    pub unseen: u32,
    /// Given up in a jump to a key picture.
    pub jumped: u32,
    /// Lost to a stop of the decoder.
    pub faults: u32,
    /// Macroblocks made up for damaged ones.
    pub concealed: u32,
    /// Clock ticks the CPU stood waiting for room in the decoder's
    /// queues: part of drawing, and no work.
    pub waited: u64,
}

/// The film's time: the sound's when there is any, the wall's between two
/// of its readings and in a film without.
///
/// The mixer's position moves in steps (a DMA burst); pictures timed by
/// it alone would shake. So the wall clock runs the film and the sound
/// pulls it: a small error is taken out by an eighth a reading, a large
/// one (a stall, a seek) at once.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    /// Film time less wall time.
    apart: i64,
    /// Where it stands while it doesn't run.
    held: Option<i64>,
}

impl Clock {
    /// Standing at `time`.
    #[must_use]
    pub const fn at(time: i64) -> Self {
        Self {
            apart: 0,
            held: Some(time),
        }
    }
    /// The film's time when the wall's is `wall`.
    #[must_use]
    pub const fn now(&self, wall: i64) -> i64 {
        match self.held {
            Some(t) => t,
            None => wall + self.apart,
        }
    }
    /// Runs on from where it stands.
    pub const fn run(&mut self, wall: i64) {
        if let Some(t) = self.held.take() {
            self.apart = t - wall;
        }
    }
    /// Stands still.
    pub const fn hold(&mut self, wall: i64) {
        self.held = Some(self.now(wall));
    }
    /// The sound now heard is the film's `heard`.
    pub const fn heard(&mut self, wall: i64, heard: i64) {
        if self.held.is_some() {
            return;
        }
        let off = heard - self.now(wall);
        self.apart += if off.abs() > 100_000 { off } else { off / 8 };
    }
}

/// Times of packets whose pictures have not come out yet. Pictures come
/// out in the order of their times, so each takes the smallest: true for
/// a file that gives each its own (MP4) and for one that only counts them
/// (AVI).
#[derive(Default)]
struct Times {
    list: [i64; 16],
    count: usize,
    last: i64,
    each: i64,
}

impl Times {
    #[cfg_attr(target_os = "none", optimize(size))]
    fn put(&mut self, t: i64) {
        if self.count == self.list.len() {
            let _ = self.take();
        }
        self.list[self.count] = t;
        self.count += 1;
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn least(&self) -> i64 {
        self.list[..self.count]
            .iter()
            .copied()
            .min()
            .unwrap_or(self.last + self.each)
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn take(&mut self) -> i64 {
        let t = self.least();
        if let Some(k) = self.list[..self.count].iter().position(|&x| x == t) {
            self.count -= 1;
            self.list[k] = self.list[self.count];
        }
        self.last = t;
        t
    }
    #[cfg_attr(target_os = "none", optimize(size))]
    fn clear(&mut self) {
        self.count = 0;
    }
}

/// The picture the decoder has.
#[derive(Clone, Copy)]
struct Under {
    frame: usize,
    /// Its time, for one that is shown as soon as it is whole.
    time: Option<i64>,
}

/// One film being played.
pub struct Player<'a> {
    /// The film.
    pub clip: Clip<'a>,
    /// Its bytes.
    pub ahead: Held<'a>,
    /// What became of its pictures.
    pub counts: Counts,
    bases: [usize; MOST_FRAMES],
    frames: usize,
    each: usize,
    turn: Turn,
    frame: Option<(Shape, Frame420)>,
    /// The two anchors; how many are whole since the last key picture.
    past: Option<usize>,
    future: Option<usize>,
    /// The newer one is on its way to the screen already: a spare picture
    /// after it is shown behind it.
    sent: bool,
    under: Option<Under>,
    /// Pictures waiting to be shown, by time.
    queue: [(usize, i64); MOST_FRAMES],
    queued: usize,
    /// On the plane, and the one before (the display may read it until
    /// its next refresh).
    on: [Option<usize>; 2],
    times: Times,
    /// Where in the current packet the next picture is looked for.
    from: usize,
    /// Pictures met in this packet, and empty ones owed for a packet that
    /// had two.
    met: u32,
    owed: u32,
    /// Pictures over by this time are drawn and not shown (a seek).
    start: i64,
    /// ... until the film's time runs past it with its picture not drawn
    /// yet (R1255): then they are late ones, shown as those are.
    from_start: bool,
    row: u32,
    over: bool,
    /// [`LOST`] at this time of the film; when that was last looked into.
    lost: Option<i64>,
    looked: i64,
    /// None shown yet since the film was opened or a place sought: the
    /// first is due at once. Its owner's clock stands until it is up, and
    /// a film's pictures may start later than its sound.
    first: bool,
}

/// Whether a packet's first picture is a key one: read off its header.
pub(crate) fn is_key(data: &[u8]) -> bool {
    data.windows(5)
        .find(|w| w[..4] == [0, 0, 1, 0xB6])
        .is_some_and(|w| w[4] >> 6 == 0)
}

impl<'a> Player<'a> {
    /// `clip` from its start, read ahead in `ring`, drawn in the frames
    /// at `bases` in 2700G memory ([`FEWEST_FRAMES`] to [`MOST_FRAMES`], or
    /// [`LOOK_FRAMES`] for a look at one picture,
    /// `each` bytes each), `turn`ed.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new(
        clip: Clip<'a>,
        decoder: &mut Decoder,
        ring: &'a mut [u8],
        bases: &[usize],
        each: usize,
        turn: Turn,
    ) -> Result<Self, Stop> {
        Self::new_in(clip, decoder, ring, bases, each, turn).map_err(|(e, ..)| e)
    }

    /// [`Self::new`], the clip and the ring back with a film it can't play.
    // The clip is what is given back: large, and once a film.
    #[allow(clippy::result_large_err)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new_in(
        clip: Clip<'a>,
        decoder: &mut Decoder,
        ring: &'a mut [u8],
        bases: &[usize],
        each: usize,
        turn: Turn,
    ) -> Result<Self, (Stop, Clip<'a>, &'a mut [u8])> {
        if bases.len() < LOOK_FRAMES || bases.len() > MOST_FRAMES || ring.len() < LEAST_RING {
            return Err((Stop::Size, clip, ring));
        }
        if let Err(e) = decoder.begin(clip.video, clip.size, clip.video_setup()) {
            return Err((Stop::Refused(e), clip, ring));
        }
        // What the decoder makes itself it makes in the ring's end.
        let work = decoder.work();
        if ring.len() < work + LEAST_RING {
            return Err((Stop::Size, clip, ring));
        }
        let mut at = [0; MOST_FRAMES];
        at[..bases.len()].copy_from_slice(bases);
        let times = Times {
            each: clip.each.into(),
            last: -i64::from(clip.each),
            ..Times::default()
        };
        Ok(Self {
            ahead: Held::new(&clip, ring, work),
            clip,
            counts: Counts::default(),
            bases: at,
            frames: bases.len(),
            each,
            turn,
            frame: None,
            past: None,
            future: None,
            sent: false,
            under: None,
            queue: [(0, 0); MOST_FRAMES],
            queued: 0,
            on: [None; 2],
            times,
            from: 0,
            met: 0,
            owed: 0,
            start: i64::MIN,
            from_start: false,
            row: 0,
            over: false,
            lost: None,
            looked: i64::MIN / 2,
            first: true,
        })
    }

    /// Its pictures drawn `turn`ed from here on: a [`Self::seek`] must
    /// follow at once, no picture drawn the other way being of use. What is
    /// on the plane stays there.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn turned(&mut self, turn: Turn) {
        self.turn = turn;
        self.frame = None;
        self.queued = 0;
    }

    /// The decoder's own part of what the player was lent.
    #[must_use]
    pub fn work(&self) -> &[u8] {
        self.ahead.work()
    }

    /// The memory its clip and its ring were lent, back.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn release(self) -> (&'a mut [u8], &'a mut [u8]) {
        (self.clip.release(), self.ahead.release())
    }

    /// The film's picture and its frame's layout, once a picture was met.
    #[must_use]
    pub const fn picture(&self) -> Option<(Shape, Frame420)> {
        self.frame
    }

    /// One packet read ahead; with the ring full, a little of what makes a
    /// later seek quick ([`Clip::survey`]).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn fetch(&mut self, file: &mut impl Source) -> Fetch {
        if let Some(now) = self.lost.take()
            && now - self.looked >= AGAIN
        {
            self.looked = now;
            let held = self.ahead.pictures();
            if self.ahead.leap(&mut self.clip, file, now) {
                self.counts.jumped += held;
                self.forget();
            }
        }
        if self.ahead.is_apart() {
            // (before a place sought, it only takes up the room)
            while self.sound().is_some_and(|s| s.0 < self.start) {
                self.sound_used();
            }
        }
        let did = self.ahead.fetch(&mut self.clip, file);
        if did == Fetch::Full {
            self.clip.survey(file);
        }
        did
    }

    /// Whether the sound runs out soon after `now` unless more of it is read
    /// first: then no picture is begun.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn sound_short(&self, now: i64) -> bool {
        self.ahead.short(now, SHORT)
    }

    /// The next sound packet and its time ([`Self::sound_used`] after).
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn sound(&self) -> Option<(i64, &[u8])> {
        self.ahead.peek(Stream::Sound, 0)
    }

    /// The sound packet was taken.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn sound_used(&mut self) {
        self.ahead.used(Stream::Sound);
    }

    /// To the picture that is up at `time`: from the key picture before it, whose
    /// time comes back. The picture on the plane stays until the new one
    /// is due. `key`: that key picture itself is shown, nothing after it
    /// drawn first. None where the film can't.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn seek(&mut self, file: &mut impl Source, time: i64, key: bool) -> Option<i64> {
        let to = self.clip.seek(file, time)?;
        self.ahead.clear(if key { to } else { time });
        (self.lost, self.looked) = (None, i64::MIN / 2);
        self.ahead.unseen(false);
        self.forget();
        self.queued = 0;
        self.start = if key { to } else { time.max(to) };
        (self.over, self.first, self.from_start) = (false, true, true);
        self.times.last = to - self.times.each;
        Some(to)
    }

    /// The anchors and the pictures not out yet, given up.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn forget(&mut self) {
        (self.past, self.future) = (None, None);
        self.sent = false;
        self.times.clear();
        (self.from, self.met, self.owed) = (0, 0, 0);
        // The unit's own picture still finishes; nobody waits for it.
        if let Some(u) = &mut self.under {
            u.time = None;
        }
    }

    /// Nobody sees the film now: its pictures are neither read nor drawn,
    /// its sound goes on. Its frames are given up, the one on the plane
    /// too, and the decoder is left alone (its owner has it still). A
    /// [`Self::seek`] brings the pictures back, exact; without one, a
    /// [`Self::draw`] does from the next key picture on.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn unseen(&mut self) {
        if !self.ahead.unseen(true) {
            self.forget();
            (self.under, self.row, self.queued, self.on) = (None, 0, 0, [None; 2]);
        }
        while self.ahead.peek(Stream::Video, 0).is_some() {
            self.next_packet();
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn free(&self) -> Option<usize> {
        (0..self.frames).find(|&k| {
            let this = Some(k);
            this != self.past
                && this != self.future
                && !self.on.contains(&this)
                && self.under.is_none_or(|u| u.frame != k)
                && self.queue[..self.queued].iter().all(|q| q.0 != k)
        })
    }

    /// A whole picture into the queue.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn put(&mut self, frame: usize, time: i64) {
        if self.from_start && time + self.times.each <= self.start {
            return;
        }
        // Room always: the queue is as long as there are frames.
        self.queue[self.queued] = (frame, time);
        self.queued += 1;
    }

    /// Takes the unit's picture if it is whole.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn settle<P: Painter>(&mut self, unit: &mut P) -> Result<bool, Stop> {
        let Some(u) = self.under else {
            return Ok(true);
        };
        match unit.whole() {
            Ok(false) => return Ok(false),
            Ok(true) => self.there(),
            // What is drawn of it is what there is of it.
            Err(e) => {
                self.fault(unit, e)?;
                self.under = None;
                if let Some(t) = u.time {
                    self.put(u.frame, t);
                }
            }
        }
        Ok(true)
    }

    /// The picture under way is whole.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn there(&mut self) {
        if let Some(u) = self.under.take() {
            self.row = 0;
            self.counts.drawn += 1;
            if let Some(t) = u.time {
                self.put(u.frame, t);
            }
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn fault<P: Painter>(&mut self, unit: &mut P, e: Fault) -> Result<(), Stop> {
        unit.restart();
        self.counts.faults += 1;
        self.row += 1;
        if self.row >= FAULTS {
            return Err(Stop::Unit(e));
        }
        Ok(())
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn next_packet(&mut self) {
        self.ahead.used(Stream::Video);
        (self.from, self.met) = (0, 0);
    }

    /// If the film is far behind `now` and a key picture is read ahead,
    /// up to it.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn jump(&mut self, decoder: &Decoder, now: i64) {
        // The run-up to a place sought is not late: it is before `start`.
        if self.times.least().max(self.start) + BEHIND > now {
            return;
        }
        // The newest key picture not ahead of the time.
        let mut to = None;
        let mut n = 1;
        while let Some((time, data)) = self.ahead.peek(Stream::Video, n) {
            if time > now {
                break;
            }
            if decoder.is_key(data) {
                to = Some(n);
            }
            n += 1;
        }
        if let Some(n) = to {
            for _ in 0..n {
                self.next_packet();
            }
            self.counts.jumped += n as u32;
            self.forget();
        } else if self.times.least().max(self.start) + LOST < now {
            self.lost = Some(now);
        }
    }

    /// The newer anchor to the screen, if it isn't on its way.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn send(&mut self) {
        if let (Some(f), false) = (self.future, self.sent) {
            let t = self.times.take();
            self.put(f, t);
            self.sent = true;
        }
    }

    /// The next picture to the decoder, if it is free and there is a
    /// frame for it; `now` is the film's time. Never waits but for room
    /// in the unit's queues.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn draw<P: Painter>(
        &mut self,
        decoder: &mut Decoder,
        unit: &mut P,
        vram_len: usize,
        now: i64,
    ) -> Result<Drawn, Stop> {
        self.ahead.unseen(false);
        self.from_start &= now <= self.start;
        // (one the CPU made goes to its frame by itself: the next is made
        // meanwhile)
        if !self.settle(unit)? && !(unit.overlaps() && decoder.makes_all()) {
            return Ok(Drawn::Busy);
        }
        let did = self.draw_next(decoder, unit, vram_len, now)?;
        // Nothing to make now, but one is on its way yet.
        if self.under.is_some() && did != Drawn::Sent {
            return Ok(Drawn::Busy);
        }
        Ok(did)
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn draw_next<P: Painter>(
        &mut self,
        decoder: &mut Decoder,
        unit: &mut P,
        vram_len: usize,
        now: i64,
    ) -> Result<Drawn, Stop> {
        self.jump(decoder, now);
        loop {
            let Some((time, data)) = self.ahead.peek(Stream::Video, 0) else {
                if !self.ahead.over() {
                    return Ok(Drawn::Starved);
                }
                // The last anchor waited for a later one.
                if !self.over {
                    self.over = true;
                    self.send();
                }
                return Ok(Drawn::End);
            };
            let free = self.free();
            if free.is_none() {
                return Ok(Drawn::Full);
            }
            let vop = match decoder.find(data, &mut self.from) {
                Ok(Some(vop)) => vop,
                Ok(None) => {
                    self.next_packet();
                    continue;
                }
                Err(e @ Error::Refused(_)) => return Err(Stop::Refused(e)),
                // A header lost: the packet with it.
                Err(_) => {
                    self.next_packet();
                    continue;
                }
            };
            self.met += 1;
            if !vop.coded {
                // The empty picture after a packet that had two carries
                // that packet's second time; any other repeats a picture.
                if self.owed > 0 {
                    self.owed -= 1;
                    self.times.put(time);
                }
                continue;
            }
            if self.met == 1 {
                self.times.put(time);
            } else {
                self.owed += 1;
            }
            let anchor = vop.kind != Kind::B && !vop.spare;
            // A picture whose anchors were never drawn (after a seek, a
            // jump or a cut) can't be.
            let whole = match vop.kind {
                Kind::I => true,
                Kind::P => self.future.is_some(),
                Kind::B => self.past.is_some() && self.future.is_some(),
            };
            if !whole {
                let _ = self.times.take();
                self.counts.jumped += 1;
                continue;
            }
            if vop.spare {
                // It comes after the anchor, and is drawn from it.
                self.send();
            }
            if !anchor {
                let due = self.times.least();
                // Late, or before a seek's place: nothing needs it.
                let before = due + self.times.each <= self.start;
                if due + self.times.each <= now || before {
                    let _ = self.times.take();
                    self.counts.passed += u32::from(!before);
                    continue;
                }
            }
            let Some(shape) = decoder.shape() else {
                return Err(Stop::Size);
            };
            let frame = match self.frame {
                Some((v, f)) if (v.width, v.height) == (shape.width, shape.height) => f,
                // A film that changes its size in the middle is damaged.
                Some(_) => return Err(Stop::Size),
                None => {
                    let (cols, rows) = shape.blocks;
                    let (w, h) = self.turn.size(cols as u32 * 16, rows as u32 * 16);
                    let f = Frame420::new(w, h)
                        .filter(|f| f.bytes() <= self.each)
                        .ok_or(Stop::Size)?;
                    self.frame = Some((shape, f));
                    f
                }
            };
            let Some(out) = free else {
                return Ok(Drawn::Full);
            };
            let time = if anchor {
                // The anchor before it is due now that this one is here.
                self.send();
                self.sent = false;
                (self.past, self.future) = (self.future, Some(out));
                None
            } else {
                Some(self.times.take())
            };
            // An anchor that isn't there is never read (a key picture has
            // none), but the unit takes no frame as its own reference.
            let other = if out == 0 { 1 } else { 0 };
            let at = |k: Option<usize>| self.bases[k.unwrap_or(other)];
            let frames = Frames {
                frame,
                turn: self.turn,
                out: self.bases[out],
                past: at(if vop.spare { self.future } else { self.past }),
                future: at(if anchor { self.past } else { self.future }),
            };
            // Borrowed again: the queue above changed the player.
            let Some((data, work)) = self.ahead.for_drawing() else {
                return Ok(Drawn::Starved);
            };
            let made = decoder.picture(unit, data, &vop, &frames, vram_len, work);
            // (this one handed over: the one before it is there)
            self.there();
            match made {
                Ok((report, fed)) => {
                    self.counts.waited += u64::from(fed.waited);
                    self.counts.concealed += report.concealed;
                    // (one that goes to its frame by itself has its place in
                    // the queue now, before the anchor the next one sends;
                    // `show` waits for it)
                    let time = time.filter(|&t| {
                        let waits = !unit.overlaps();
                        if !waits {
                            self.put(out, t);
                        }
                        waits
                    });
                    self.under = Some(Under { frame: out, time });
                }
                Err(e) => {
                    self.fault(unit, e)?;
                    if let Some(t) = time {
                        self.put(out, t);
                    }
                }
            }
            return Ok(Drawn::Sent);
        }
    }

    /// The picture due at `now`, once: the newest, any before it passed
    /// by; after an opening or a seek the first there is. The one it takes
    /// over from stays untouched until the next call that gives a picture.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn show(&mut self, now: i64) -> Option<Shown> {
        let due = self.queue[..self.queued]
            .iter()
            .take_while(|q| (q.1 <= now || self.first) && !self.is_under(q.0))
            .count();
        let due = if self.first {
            let late = self.queue[..due].iter().take_while(|q| q.1 <= now).count();
            late.max(due.min(1))
        } else {
            due
        };
        let (frame, time) = self.queue[due.checked_sub(1)?];
        self.queue.copy_within(due..self.queued, 0);
        self.queued -= due;
        self.counts.unseen += due as u32 - 1;
        self.counts.shown += 1;
        self.first = false;
        self.on = [Some(frame), self.on[0]];
        Some(Shown {
            at: self.bases[frame],
            time,
        })
    }

    /// Whether frame `k` is still on its way.
    fn is_under(&self, k: usize) -> bool {
        self.under.is_some_and(|u| u.frame == k)
    }

    /// When [`Self::show`] next has a picture, as far as is known: what
    /// its owner sleeps to.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn next(&self) -> Option<i64> {
        self.queue[..self.queued].first().map(|q| q.1)
    }

    /// Whether every picture was drawn and shown.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.over && self.queued == 0 && self.under.is_none()
    }
}

/// The whole film as fast as it can be drawn, every picture given to
/// `each` once it is whole and before anything is drawn over it: how a
/// run on the device and one on the PC hold each other's pictures against
/// one another. Never late, so nothing is passed over. How many there
/// were.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn through<P: Painter>(
    player: &mut Player<'_>,
    decoder: &mut Decoder,
    unit: &mut P,
    vram_len: usize,
    file: &mut impl Source,
    mut each: impl FnMut(&mut P, &Frame420, Shown),
) -> Result<u32, Stop> {
    let mut count = 0;
    let mut now = i64::MIN / 2;
    while !player.done() {
        while player.fetch(file) == Fetch::Read {}
        while player.sound().is_some() {
            player.sound_used();
        }
        let sent = player.draw(decoder, unit, vram_len, now)?;
        // Its time comes when nothing more fits before it.
        if matches!(sent, Drawn::Full | Drawn::End)
            && let Some(next) = player.next()
        {
            now = next;
            if let (Some(s), Some((_, f))) = (player.show(now), player.picture()) {
                each(unit, &f, s);
                count += 1;
            }
        }
    }
    Ok(count)
}
