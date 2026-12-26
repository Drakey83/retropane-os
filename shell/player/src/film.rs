//! The film being played, in the shell (R1111, ADR-0042 rules 10 to 13):
//! its state, its clock, the picture due and where it lies on the panel.
//! No register and no card in it: the film engine behind the wall is an
//! [`Engine`], the decoder a [`Port`], the file a closure, so the PC's
//! tests play whole films through it.
//!
//! Two threads share it under one lock. The film's own thread, above the
//! shell's loop, has [`Film::turn`]: the next picture to the decoder, the
//! one due to the display. The loop, which owns the card, has
//! [`Film::work`]: seeks and reading ahead, never when a picture is due
//! before the card would have answered.
//!
//! Rule 0. A player's clock is usually its sound's, and a seek a stop and a
//! start of everything. Ours holds its clock until the sought picture is
//! on the panel, starts sound and picture together, and takes only the
//! newest place a dragging finger asks for, so the picture follows the
//! finger as fast as the decoder draws, never a queue of places passed.

use rp_drv_mved::unit::{Port, Unit};
use rp_video::{
    call::{Desk, Engine, Fetched, Guard, OUT, Op, Reading, Reply, Turned, Why, mail},
    draw::Turn,
    play::{Clock, Counts},
};

/// The card takes at most this long to answer (us): with a picture due
/// sooner, it is not asked.
const READING: i64 = 9_000;
/// The sound not heard this long after it was let go (us): the film runs
/// by the wall's clock without it.
const SILENT: i64 = 1_500_000;
/// Left within this of its end (us), a film starts over the next time.
const NEARLY_OVER: i64 = 5_000_000;
/// The thread's look at a film nobody sees (us): its end, and no more.
const HIDDEN: u32 = 200_000;

/// Whether the film's time runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    /// Held up by the owner.
    Held,
    /// Waiting for the first picture after an opening or a seek.
    Picture,
    /// The picture is up; the sound was let go then (the wall's time) and
    /// has not been heard yet.
    Sound(i64),
    /// It runs.
    On,
    /// Its last picture is up.
    Over,
}

/// A picture to put on the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Show {
    /// Its frame's first byte in 2700G memory.
    pub at: usize,
    /// Its time in the film (us).
    pub time: i64,
    /// Which way up it is.
    pub turn: Turn,
}

/// What a turn of the film's thread came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Next {
    /// The picture due.
    pub show: Option<Show>,
    /// How long the thread may sleep (us); 0: there is more to do now.
    pub sleep: u32,
}

/// The film's sound for the Music player: a stream begun anew at each
/// opening and seek.
#[derive(Clone, Copy, Debug, Default)]
struct Sound {
    /// Which stream this is.
    number: u32,
    /// The film's time where it starts, once its first bytes were taken.
    from: Option<i64>,
    /// All of it was taken.
    over: bool,
}

/// One film.
struct On {
    length: i64,
    each: i64,
    sounds: bool,
    size: (u16, u16),
    pixel: (u8, u8),
    /// Which way up its pictures are drawn, and the one on the panel is.
    turn: Turn,
    shown: Option<Show>,
    clock: Clock,
    run: Run,
    /// The owner wants it to play.
    playing: bool,
    seek: Option<i64>,
    turning: Option<Turn>,
    sound: Sound,
    /// The next picture's time, and whether the ring wants more.
    next: Option<i64>,
    full: bool,
    all_read: bool,
    counts: Counts,
    /// Where it was at the last look while nobody saw it.
    heard_at: Option<i64>,
}

/// The player's part the shell holds.
pub struct Film<P> {
    unit: Unit<P>,
    guard: Guard,
    buffer: &'static mut [u8],
    vram: usize,
    on: Option<On>,
    /// Streams so far: a new film's first is another's next.
    streams: u32,
    /// Nobody sees the film ([`Self::hide`]): it has no frames, and the
    /// decoder is not to be touched (its clock may be off).
    hidden: bool,
}

impl<P: Port> Film<P> {
    /// Over the decoder `unit`, with frames of `each` bytes at `bases` in
    /// `vram` bytes of 2700G memory; `buffer` is where bytes are on their
    /// way ([`rp_video::call::WINDOW`]).
    pub fn new(
        unit: Unit<P>,
        bases: &[usize],
        each: usize,
        vram: usize,
        buffer: &'static mut [u8],
    ) -> Self {
        Self {
            unit,
            guard: Guard::new(bases, each),
            buffer,
            vram,
            on: None,
            streams: 0,
            hidden: false,
        }
    }

    /// The decoder and the buffer back.
    pub fn release(self) -> (Unit<P>, &'static mut [u8]) {
        (self.unit, self.buffer)
    }

    /// Other frames, `each` bytes at `bases`, for the next film opened.
    pub fn frames(&mut self, bases: &[usize], each: usize) {
        if self.on.is_none() {
            self.guard = Guard::new(bases, each);
        }
    }

    /// The decoder's machine.
    pub fn port(&mut self) -> &mut P {
        self.unit.port()
    }

    fn call(
        &mut self,
        engine: &mut impl Engine<P>,
        op: Op,
        file: Option<&mut Reading<'_>>,
    ) -> Option<Reply> {
        let draws = matches!(op, Op::Turn { .. });
        // (a closure over it: the desk's own lifetime, not the caller's)
        let mut file = file.map(|f| move |at: u64, out: &mut [u8]| f(at, out));
        engine.call(
            op,
            &mut Desk {
                guard: &mut self.guard,
                unit: draws.then_some(&mut self.unit),
                file: file.as_mut().map(|f| f as &mut Reading<'_>),
                buffer: &mut *self.buffer,
                vram: self.vram,
            },
        )
    }

    /// The film of `len` bytes opened, its pictures drawn `turn`ed, from
    /// `place` (us) on; it plays if `playing`, else shows its picture.
    ///
    /// # Errors
    /// Why it can't be played.
    pub fn open(
        &mut self,
        engine: &mut impl Engine<P>,
        file: &mut Reading<'_>,
        (len, turn, place, playing): (u64, Turn, i64, bool),
    ) -> Result<(), Why> {
        self.on = None;
        if !self.hidden {
            self.unit.recover();
        }
        let op = Op::Open {
            len,
            frames: self.guard.frames,
            each: self.guard.each as u32,
            turn,
        };
        let film = match self.call(engine, op, Some(file)) {
            Some(Reply::Opened(film)) => film,
            Some(Reply::Refused(why)) => return Err(why),
            _ => return Err(Why::Broken),
        };
        self.streams = self.streams.wrapping_add(1);
        self.on = Some(On {
            length: film.length,
            each: film.each.into(),
            sounds: film.sound,
            size: (0, 0),
            pixel: (1, 1),
            turn,
            shown: None,
            clock: Clock::at(0),
            run: Run::Picture,
            playing,
            seek: (place > 0).then_some(place),
            turning: None,
            sound: Sound {
                number: self.streams,
                ..Sound::default()
            },
            next: None,
            full: false,
            all_read: false,
            counts: Counts::default(),
            heard_at: None,
        });
        Ok(())
    }

    /// The film closed: where it was (us; 0 when it was over or nearly).
    pub fn close(&mut self, engine: &mut impl Engine<P>) -> i64 {
        let place = self.place();
        if self.on.take().is_some() {
            let _ = self.call(engine, Op::Close, None);
            if !self.hidden {
                self.unit.recover();
            }
        }
        place
    }

    /// Nobody sees the film from here on: its sound goes on in the same
    /// stream, without a gap; no picture is read, drawn or due. The
    /// decoder is still when this is back, its frames and its clock free
    /// to be taken away.
    ///
    /// # Errors
    /// Why the film can't go on: it is closed.
    pub fn hide(&mut self, engine: &mut impl Engine<P>, wall: i64) -> Result<(), Why> {
        if self.hidden {
            return Ok(());
        }
        self.unit.recover();
        self.hidden = true;
        self.unseen(engine, wall)
    }

    /// The engine told so: once, and after each opening and seek since.
    fn unseen(&mut self, engine: &mut impl Engine<P>, wall: i64) -> Result<(), Why> {
        let Some(f) = &self.on else { return Ok(()) };
        let now = f.clock.now(wall);
        let said = self.call(engine, Op::Turn { now, draw: false }, None);
        if !matches!(said, Some(Reply::Turned(_))) {
            return Err(self.lost(engine, said));
        }
        if let Some(f) = &mut self.on {
            (f.shown, f.next, f.heard_at) = (None, None, Some(now));
            (f.full, f.turning) = (false, None);
            // No first picture to wait for.
            if f.run == Run::Picture {
                f.begin(wall);
            }
        }
        Ok(())
    }

    /// Seen again, drawn `turn`ed in frames at `bases`, the decoder's
    /// clock back on: from the picture up at the time now heard. False:
    /// there are fewer frames than it was opened with, and only another
    /// opening shows it.
    pub fn unhide(&mut self, bases: &[usize], turn: Turn, wall: i64) -> bool {
        if core::mem::take(&mut self.hidden) {
            self.unit.recover();
        }
        let Some(f) = &mut self.on else { return true };
        let at = f.clock.now(wall);
        f.heard_at = None;
        f.seek = f.seek.or(Some(at.clamp(0, (f.length - 2 * f.each).max(0))));
        f.turning = (f.turn != turn).then_some(turn);
        let n = usize::from(self.guard.frames);
        let Some(bases) = bases.get(..n) else {
            return false;
        };
        self.guard.bases[..n].copy_from_slice(bases);
        true
    }

    /// Whether nobody sees it.
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// With no film open: the next one is seen.
    pub fn seen(&mut self) {
        if self.on.is_none() {
            self.hidden = false;
        }
    }

    /// Whether a film is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.on.is_some()
    }

    /// Where it is, to go on from another time (us).
    #[must_use]
    pub fn place(&self) -> i64 {
        self.on.as_ref().map_or(0, |on| {
            let at = on.seek.unwrap_or(match (on.run, on.heard_at, on.shown) {
                (Run::Over, ..) => 0,
                (_, Some(t), _) => t,
                (_, _, Some(s)) => s.time,
                _ => 0,
            });
            if at > on.length - NEARLY_OVER.min(on.length / 8) {
                0
            } else {
                at
            }
        })
    }

    /// The film's time to show (us): a place asked for at once, else the
    /// picture's on the panel.
    #[must_use]
    pub fn time(&self) -> i64 {
        self.on.as_ref().map_or(0, |on| {
            on.seek
                .or(on.heard_at)
                .or(on.shown.map(|s| s.time))
                .unwrap_or(0)
                .clamp(0, on.length)
        })
    }

    /// Its length (us) and a picture's time (us).
    #[must_use]
    pub fn length(&self) -> (i64, i64) {
        self.on.as_ref().map_or((0, 0), |on| (on.length, on.each))
    }

    /// Its picture's size in pixels and a pixel's shape, once one was met.
    #[must_use]
    pub fn size(&self) -> Option<((u16, u16), (u8, u8))> {
        self.on
            .as_ref()
            .filter(|on| on.size.0 != 0)
            .map(|on| (on.size, on.pixel))
    }

    /// The picture on the panel.
    #[must_use]
    pub fn shown(&self) -> Option<Show> {
        self.on.as_ref()?.shown
    }

    /// Whether the owner has it playing, and it is not over.
    #[must_use]
    pub fn playing(&self) -> bool {
        self.on
            .as_ref()
            .is_some_and(|on| on.playing && on.run != Run::Over)
    }

    /// Whether its last picture is up.
    #[must_use]
    pub fn over(&self) -> bool {
        self.on.as_ref().is_some_and(|on| on.run == Run::Over)
    }

    /// Whether a place asked for is not up yet.
    #[must_use]
    pub fn seeking(&self) -> bool {
        self.on
            .as_ref()
            .is_some_and(|on| on.seek.is_some() || on.turning.is_some() || on.run == Run::Picture)
    }

    /// What became of its pictures, for the run log.
    #[must_use]
    pub fn counts(&self) -> (Counts, u32) {
        (
            self.on
                .as_ref()
                .map_or_else(Counts::default, |on| on.counts),
            self.guard.refused,
        )
    }

    /// Played or held up.
    pub fn play(&mut self, on: bool, wall: i64) {
        let Some(f) = &mut self.on else { return };
        f.playing = on;
        match (on, f.run) {
            // From the start again.
            (true, Run::Over) => f.seek = Some(0),
            (true, Run::Held) => f.go(wall),
            (false, Run::On | Run::Sound(_)) => {
                f.clock.hold(wall);
                f.run = Run::Held;
            }
            _ => {}
        }
    }

    /// To `time` (us): done by the next [`Self::work`], the newest only.
    pub fn seek(&mut self, time: i64) {
        if let Some(f) = &mut self.on {
            // Never past the last picture: there would be none to show.
            f.seek = Some(time.clamp(0, (f.length - 2 * f.each).max(0)));
        }
    }

    /// Its pictures drawn `turn`ed from here on.
    pub fn turned(&mut self, turn: Turn) {
        if let Some(f) = &mut self.on {
            f.turning = (f.turn != turn).then_some(turn);
        }
    }

    /// The loop's part: a seek asked for, or a little read ahead. Whether
    /// anything was done (call again, if there is time).
    ///
    /// # Errors
    /// Why the film can't go on: it is closed.
    pub fn work(
        &mut self,
        engine: &mut impl Engine<P>,
        file: &mut Reading<'_>,
        wall: i64,
    ) -> Result<bool, Why> {
        let Some(f) = &mut self.on else {
            return Ok(false);
        };
        if f.seek.is_some() || (f.turning.is_some() && !self.hidden) {
            let time = f.seek.unwrap_or_else(|| f.shown.map_or(0, |s| s.time));
            let turn = f.turning.unwrap_or(f.turn);
            let said = self.call(engine, Op::Seek { time, turn }, Some(file));
            return match said {
                Some(Reply::Sought(to)) => {
                    self.sought(time, turn, to.is_some(), wall);
                    Ok(true)
                }
                _ => Err(self.lost(engine, said)),
            };
        }
        if self.hidden {
            if f.run == Run::Picture {
                self.unseen(engine, wall)?;
                return Ok(true);
            }
            if !f.sounds {
                // Neither seen nor heard: its time alone goes on.
                return Ok(false);
            }
        }
        let soon = f.run == Run::On && f.next.is_some_and(|t| t - f.clock.now(wall) < READING);
        if soon || f.full || f.all_read {
            return Ok(false);
        }
        let said = self.call(engine, Op::Fetch, Some(file));
        let Some(Reply::Fetched(did)) = said else {
            return Err(self.lost(engine, said));
        };
        if let Some(f) = &mut self.on {
            f.full = did == Fetched::Full;
            f.all_read = did == Fetched::End;
        }
        Ok(did == Fetched::Read)
    }

    fn sought(&mut self, time: i64, turn: Turn, went: bool, wall: i64) {
        let Some(f) = &mut self.on else { return };
        f.seek = None;
        f.turning = None;
        if !went {
            // No index to go by: it plays on from where it is.
            return;
        }
        f.turn = turn;
        f.clock = Clock::at(time);
        f.run = Run::Picture;
        (f.next, f.full, f.all_read) = (None, false, false);
        self.streams = self.streams.wrapping_add(1);
        f.sound = Sound {
            number: self.streams,
            ..Sound::default()
        };
        let _ = wall;
    }

    /// The film can't go on: why.
    fn lost(&mut self, engine: &mut impl Engine<P>, said: Option<Reply>) -> Why {
        self.on = None;
        let _ = self.call(engine, Op::Close, None);
        match said {
            Some(Reply::Refused(why)) => why,
            _ => Why::Broken,
        }
    }

    /// The film's thread's part: a picture to the decoder and the one due
    /// ([`Next::show`]), unless `held`: the display hasn't taken the last
    /// one yet.
    ///
    /// # Errors
    /// Why the film can't go on: it is closed.
    pub fn turn(&mut self, engine: &mut impl Engine<P>, wall: i64) -> Result<Next, Why> {
        const IDLE: u32 = 20_000;
        let idle = Next {
            show: None,
            sleep: IDLE,
        };
        let Some(f) = &mut self.on else {
            return Ok(idle);
        };
        if let Run::Sound(since) = f.run
            && wall - since > SILENT
        {
            f.clock.run(wall);
            f.run = Run::On;
        }
        if self.hidden {
            let now = f.clock.now(wall);
            f.heard_at = Some(now);
            if f.run == Run::On && now >= f.length {
                f.clock.hold(wall);
                f.run = Run::Over;
            }
            return Ok(Next {
                show: None,
                sleep: HIDDEN,
            });
        }
        // A seek comes first: what would be drawn now is given up by it.
        if f.seek.is_some() || f.turning.is_some() || f.run == Run::Over {
            return Ok(idle);
        }
        let now = f.clock.now(wall);
        let said = self.call(engine, Op::Turn { now, draw: true }, None);
        let Some(Reply::Turned(t)) = said else {
            return Err(self.lost(engine, said));
        };
        let base = t
            .shown
            .map(|(k, time)| (self.guard.bases[usize::from(k)], time));
        let Some(f) = &mut self.on else {
            return Ok(idle);
        };
        let show = base.map(|(at, time)| Show {
            at,
            time,
            turn: f.turn,
        });
        Ok(Next {
            show,
            sleep: f.after(&t, show, now, wall),
        })
    }

    /// Which of the film's streams its sound is, once its first picture is
    /// up and it plays; None: nothing to be heard.
    #[must_use]
    pub fn stream(&self) -> Option<u32> {
        self.on
            .as_ref()
            .filter(|f| f.sounds && !matches!(f.run, Run::Picture | Run::Over) && f.seek.is_none())
            .map(|f| f.sound.number)
    }

    /// Whether a film with a sound is open, heard now or not: held up,
    /// sought or turned for the full screen it has no [`Self::stream`] for a
    /// while, and soon has one again.
    #[must_use]
    pub fn has_sound(&self) -> bool {
        self.on.as_ref().is_some_and(|f| f.sounds)
    }

    /// The stream's next bytes into `out` ([`OUT`] at least); None when
    /// there are no more.
    pub fn sound(&mut self, engine: &mut impl Engine<P>, out: &mut [u8]) -> Option<usize> {
        self.on.as_ref().filter(|f| f.sounds && !f.sound.over)?;
        let out = out.get_mut(..OUT)?;
        let Some(Reply::Sound { len, time, over }) = self.call(engine, Op::Sound, None) else {
            return Some(0);
        };
        let n = len as usize;
        let read = engine.read(mail::OUT, &mut out[..n]);
        let f = self.on.as_mut()?;
        if n > 0 {
            f.sound.from.get_or_insert(time);
            // The ring has room again.
            f.full = false;
        }
        f.sound.over = over;
        Some(if read { n } else { 0 })
    }

    /// Stream `number` has been heard for `played` us.
    pub fn heard(&mut self, number: u32, played: i64, wall: i64) {
        let Some(f) = &mut self.on else { return };
        let Some(from) = f.sound.from.filter(|_| f.sound.number == number) else {
            return;
        };
        if played <= 0 {
            return;
        }
        if let Run::Sound(_) = f.run {
            f.clock.run(wall);
            f.run = Run::On;
        }
        f.clock.heard(wall, from + played);
    }
}

impl On {
    /// What it waited for is there.
    fn begin(&mut self, wall: i64) {
        if self.playing {
            self.go(wall);
        } else {
            self.run = Run::Held;
        }
    }

    /// The clock let go: at once, or with the sound's first note.
    fn go(&mut self, wall: i64) {
        if self.sounds && !self.sound.over {
            self.run = Run::Sound(wall);
        } else {
            self.clock.run(wall);
            self.run = Run::On;
        }
    }

    /// What a turn changes: how long there is nothing more to do (us).
    fn after(&mut self, t: &Turned, show: Option<Show>, now: i64, wall: i64) -> u32 {
        self.next = t.next;
        self.counts = t.counts;
        if t.size.0 != 0 {
            (self.size, self.pixel) = (t.size, t.pixel);
        }
        // Drawing takes from the ring.
        self.full = false;
        if show.is_some() {
            self.shown = show;
            if self.run == Run::Picture {
                self.begin(wall);
            }
        }
        if t.done {
            self.clock.hold(wall);
            self.run = Run::Over;
            return 20_000;
        }
        if t.more {
            return 0;
        }
        let due = match (self.run, t.next) {
            (Run::On, Some(next)) => (next - now).max(0),
            _ => 20_000,
        };
        // The decoder's done with a picture in a few milliseconds, the card
        // with a read in as many.
        let soon = if t.busy {
            2_000
        } else if t.starved {
            4_000
        } else {
            20_000
        };
        due.min(soon) as u32
    }
}

/// Where a film's picture lies: a part of its frame and a place on the
/// panel, all in pixels, all even.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lay {
    /// The part of the frame shown: its first row and its size.
    pub row: u16,
    /// Its size.
    pub part: (u16, u16),
    /// On the panel: where, and how large.
    pub at: (u16, u16),
    /// How large.
    pub out: (u16, u16),
}

/// The panel.
pub const PANEL: (u16, u16) = (480, 640);

/// A film of `size` pixels, each `pixel` in shape, as large as `room` (its
/// place and size on the panel) holds, in the middle of it, `turn`ed.
#[must_use]
pub fn lay(
    size: (u16, u16),
    pixel: (u8, u8),
    turn: Turn,
    (x, y, w, h): (u16, u16, u16, u16),
) -> Option<Lay> {
    let (fw, fh) = (size.0 & !1, size.1 & !1);
    if fw < 16 || fh < 16 {
        return None;
    }
    // Its shape as it is to look: the pixel's own taken in.
    let look = (
        u32::from(fw) * u32::from(pixel.0.max(1)),
        u32::from(fh) * u32::from(pixel.1.max(1)),
    );
    let (part, look) = match turn {
        Turn::Upright => ((fw, fh), look),
        _ => ((fh, fw), (look.1, look.0)),
    };
    let (rw, rh) = (u32::from(w), u32::from(h));
    let (ow, oh) = if u64::from(rw) * u64::from(look.1) <= u64::from(rh) * u64::from(look.0) {
        (rw, rw * look.1 / look.0)
    } else {
        (rh * look.0 / look.1, rh)
    };
    // The scaler halves at most and makes eight times as large.
    let held = |o: u32, p: u16| {
        o.clamp(
            u32::from(p).div_ceil(2).next_multiple_of(2),
            u32::from(p) * 8,
        )
    };
    let (ow, oh) = (held(ow, part.0) & !1, held(oh, part.1) & !1);
    if ow > rw || oh > rh || ow == 0 || oh == 0 {
        return None;
    }
    // Drawn with its top at the panel's left, the film's right edge is its
    // frame's first row: what fills its last macroblocks lies before it.
    let row = match turn {
        Turn::Left => size.0.div_ceil(16) * 16 - fw,
        _ => 0,
    };
    Some(Lay {
        row,
        part,
        at: (
            (x + ((rw - ow) / 2) as u16) & !1,
            (y + ((rh - oh) / 2) as u16) & !1,
        ),
        out: (ow as u16, oh as u16),
    })
}

impl Lay {
    /// What of it lies in the panel's rows `free`: the plane's window cut
    /// to them, the picture not moved. None where nothing does.
    #[must_use]
    pub fn cut(self, free: core::ops::Range<u16>) -> Option<Self> {
        let (top, end) = (self.at.1, self.at.1 + self.out.1);
        let (a, b) = (free.start.max(top), free.end.min(end));
        if (a, b) == (top, end) {
            return Some(self);
        }
        if a >= b {
            return None;
        }
        // Whole pairs of the film's rows (its chroma's), and what they
        // cover: a row or two short of the edge, never over it.
        let (src, out) = (u32::from(self.part.1), u32::from(self.out.1));
        let first = (u32::from(a - top) * src).div_ceil(out).next_multiple_of(2);
        let last = (u32::from(b - top) * src / out) & !1;
        if last < first + 16 {
            return None;
        }
        let y = (first * out / src).next_multiple_of(2);
        let high = (last * out / src).checked_sub(y)? & !1;
        // (the scaler halves at most: a row less, where rounding asks)
        let rows = (last - first).min(2 * high);
        if high < 8 {
            return None;
        }
        Some(Self {
            row: self.row + first as u16,
            part: (self.part.0, rows as u16),
            at: (self.at.0, top + y as u16),
            out: (self.out.0, high as u16),
        })
    }
}

/// A point of the panel in the picture of a film turned with its top at
/// the panel's left: across and down the screen as it is held then.
#[must_use]
pub const fn held_turned((x, y): (i32, i32)) -> (i32, i32) {
    (PANEL.1 as i32 - 1 - y, x)
}

/// A film's small picture ([`crate::films::PICTURE`]): `read` gives a row
/// of the frame at a place in 2700G memory, `stride` bytes a row, its
/// chroma after `rows` rows. Filled edge to edge: what doesn't fit its
/// shape is left off, as a film's page would show it small.
#[inline(never)]
pub fn small_picture(
    read: &mut dyn FnMut(usize, &mut [u8]),
    (at, stride, rows): (usize, usize, usize),
    (w, h): (u16, u16),
    out: &mut [u8],
) {
    const ROW: usize = 720;
    let (pw, ph) = (
        crate::films::PICTURE.0 as usize,
        crate::films::PICTURE.1 as usize,
    );
    let (w, h) = (usize::from(w).min(ROW), usize::from(h));
    if w < 16 || h < 16 {
        return;
    }
    // The part of the film with the small picture's shape.
    let (cw, ch) = if w * ph > h * pw {
        (h * pw / ph, h)
    } else {
        (w, w * ph / pw)
    };
    let (left, top) = ((w - cw) / 2, (h - ch) / 2);
    let mut row = [0; ROW];
    let mut half = [[0; ROW / 2]; 2];
    for y in 0..ph {
        // Three rows of the film for each of ours, and every column.
        let mut sums = [0u32; 96];
        let across = |x: usize| left + x * cw / pw..left + ((x + 1) * cw / pw).max(x * cw / pw + 1);
        for k in 0..3 {
            let from = top + (6 * y + 2 * k + 1) * ch / (6 * ph);
            read(at + from.min(h - 1) * stride, &mut row[..w]);
            for (x, s) in sums.iter_mut().enumerate() {
                let r = across(x);
                let n = r.len() as u32;
                *s += row[r.start..r.end.min(w)]
                    .iter()
                    .map(|&v| u32::from(v))
                    .sum::<u32>()
                    * 16
                    / n;
            }
        }
        let chroma = (top + (2 * y + 1) * ch / (2 * ph)).min(h - 1) / 2;
        for (k, h) in half.iter_mut().enumerate() {
            read(
                at + (rows + chroma) * stride + k * stride / 2,
                &mut h[..w / 2],
            );
        }
        for (x, s) in sums.iter().enumerate() {
            let c = across(x);
            let c = ((c.start + c.end) / 4).min(w / 2 - 1);
            let luma = (s / 3) as i32;
            let (u, v) = (i32::from(half[0][c]) - 128, i32::from(half[1][c]) - 128);
            // BT.601 from studio range, in sixteenths of a step.
            let l = (luma - 256) * 298;
            let rgb = [
                l + 409 * 16 * v,
                l - 100 * 16 * u - 208 * 16 * v,
                l + 516 * 16 * u,
            ]
            .map(|c| (c >> 8).clamp(0, 255 * 16) as u32);
            // Dithered to 5, 6 and 5 bits by a 4 x 4 pattern.
            const PATTERN: [u32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
            let d = PATTERN[(y & 3) * 4 + (x & 3)];
            let part = |c: u32, bits: u32| {
                let most = (1 << bits) - 1;
                ((c * most + (2 * d + 1) * 255 * 16 / 32) / (255 * 16)).min(most)
            };
            let p = part(rgb[0], 5) << 11 | part(rgb[1], 6) << 5 | part(rgb[2], 5);
            let at = 2 * (y * pw + x);
            if let Some(b) = out.get_mut(at..at + 2) {
                b.copy_from_slice(&(p as u16).to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
#[path = "film_tests.rs"]
mod tests;
