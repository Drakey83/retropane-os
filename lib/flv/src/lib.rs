//! Flash Video, the files of `.flv` films.
//!
//! Our own code, from the format as its maker published it: a file is a row
//! of tags, each with its kind, its size and its time before it and its size
//! again after it.
//!
//! **What others do.** FFmpeg reads the index of key pictures into memory,
//! and where there is none remembers each one as it is met. **Here** nothing
//! is kept: the index's numbers are all nine bytes long, so a place in it is
//! found by a multiplication and a time by halving, where it lies; without
//! one the film itself is halved, a tag's beginning known by the two that
//! follow it. A frame's bytes are told by where they lie, for the caller to
//! read straight to where it wants them.
//!
//! **Damage.** A tag that makes no sense is looked past for the next three
//! in a row that do. A file cut short plays to its last whole tag.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

mod told;
use told::Told;

/// The file.
pub trait Source {
    /// Fills `out` from byte `at`; false if it could not, all of it.
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool;
    /// Its length in bytes.
    fn size(&self) -> u64;
}

impl Source for &[u8] {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let part = usize::try_from(at)
            .ok()
            .and_then(|at| self.get(at..)?.get(..out.len()));
        part.map(|p| out.copy_from_slice(p)).is_some()
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

/// Why a file can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It is no FLV.
    Kind,
    /// Its bytes could not be read.
    Read,
    /// There is neither a picture nor a sound in it.
    Broken,
    /// It is copy-protected.
    Locked,
}

const SOUND: u8 = 8;
const VIDEO: u8 = 9;
const SCRIPT: u8 = 18;
/// A tag's bytes before its insides, and the size again after them.
const HEAD: u64 = 11;
const AFTER: u64 = 4;
/// Tags looked at for the film's first picture and first sound.
const START: usize = 256;
/// Bytes looked through for the next tag after damage.
const LOST: u64 = 4 << 20;
/// Guesses at where a time is, and how close (us) one has to come.
const GUESSES: u32 = 24;
const CLOSE: i64 = 4_000_000;
/// An index whose last place is this long (us) before the time is not whole.
const STALE: i64 = 20_000_000;
/// A film that starts later than this (ms) is a piece of a broadcast.
const LATE: i64 = 1000;
/// Steps with no frame in them before a film counts as over: more than
/// [`LOST`] takes.
const IDLE: u32 = 40_000;
/// A span this short (bytes) is walked, not halved.
const SHORT: u64 = 1 << 18;

/// What pictures or sound are coded as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    /// Sorenson's H.263.
    Sorenson,
    /// Screen pictures, version 1 or 2.
    Screen,
    /// VP6.
    Vp6,
    /// VP6 with a second picture of how clear each place is.
    Vp6Alpha,
    /// H.264.
    Avc,
    /// Pictures named by four letters, in newer files (`hvc1`, `av01`,
    /// `vp09`).
    Letters([u8; 4]),
    /// MP3.
    Mp3,
    /// AAC.
    Aac,
    /// Whole samples, the low byte first (8-bit ones from 0 to 255).
    Pcm,
    /// Flash's own ADPCM.
    Adpcm,
    /// Nellymoser.
    Nellymoser,
    /// Speex.
    Speex,
    /// A telephone's 8 bits, A-law.
    ALaw,
    /// A telephone's 8 bits, mu-law.
    MuLaw,
    /// Another, by its number.
    Other(u8),
}

/// A decoder's own description, where it lies in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// Its first byte.
    pub at: u64,
    /// Its bytes; 0: none.
    pub len: u32,
}

impl Setup {
    /// Reads its start, as much as `out` holds; how many bytes there are.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn read(&self, file: &mut dyn Source, out: &mut [u8]) -> usize {
        let n = out.len().min(self.len as usize);
        if file.read(self.at, &mut out[..n]) {
            n
        } else {
            0
        }
    }
}

/// The film's pictures.
#[derive(Clone, Copy, Debug)]
pub struct Pictures {
    /// Their coding.
    pub coding: Coding,
    /// The decoder's own description (H.264's).
    pub setup: Setup,
    /// Their width as the file says; 0: it doesn't.
    pub width: u32,
    /// Their height.
    pub height: u32,
    /// How long one stays, in microseconds; 0: not said.
    pub each: u32,
}

/// The film's sound.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    /// Its coding.
    pub coding: Coding,
    /// The decoder's own description (AAC's, which knows its rate and
    /// channels better than the two here).
    pub setup: Setup,
    /// Samples a second.
    pub rate: u32,
    /// Channels.
    pub channels: u8,
    /// Bits a sample.
    pub bits: u8,
}

/// Which of the two a frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// Pictures.
    Video,
    /// Sound.
    Sound,
}

/// A film's file, opened.
#[derive(Clone, Copy, Debug)]
pub struct Flv {
    /// The first tag.
    first: u64,
    /// The first frame's time (ms), taken off every one: a recording of a
    /// broadcast may start hours in.
    early: i64,
    /// Its length in microseconds, as the file says, else by its last tags;
    /// 0: neither.
    pub length: i64,
    /// Its pictures.
    pub pictures: Option<Pictures>,
    /// Its sound.
    pub sound: Option<Sound>,
    told: Told,
}

/// Reads up to `out.len()` bytes, fewer only at the file's end; how many.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn peek(file: &mut dyn Source, at: u64, out: &mut [u8]) -> Option<usize> {
    let left = file.size().checked_sub(at)?;
    let n = left.min(out.len() as u64) as usize;
    (n > 0 && file.read(at, &mut out[..n])).then_some(n)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
#[inline(never)]
fn be(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, &b| n << 8 | u64::from(b))
}

/// A tag, and what its first bytes inside say.
#[derive(Clone, Copy, Debug)]
struct Tag {
    kind: u8,
    locked: bool,
    /// Its insides.
    body: u64,
    len: u32,
    /// Its time (ms).
    time: u32,
    /// Its first eight bytes inside, zeros where it has fewer.
    b: [u8; 8],
}

/// What a tag holds.
enum Held {
    /// A frame, so many bytes in; whether it needs none before it, and how
    /// much later than the tag's time it is up (ms).
    Frame(Stream, u32, bool, i32),
    /// A decoder's description, so many bytes in.
    Setup(Stream, u32),
    /// Nothing to play.
    None,
}

impl Tag {
    /// The tag at `at`. None: it can't be read; Some(None): it makes no
    /// sense, or is longer than the file.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    #[inline(never)]
    fn read(file: &mut dyn Source, at: u64) -> Option<Option<Self>> {
        let mut h = [0; HEAD as usize + 8];
        let n = peek(file, at, &mut h)?;
        if n < HEAD as usize {
            return None;
        }
        let len = be(&h[1..4]) as u32;
        let kind = h[0] & 0x1F;
        let sense = h[0] & 0xC0 == 0
            && [SOUND, VIDEO, SCRIPT].contains(&kind)
            && h[8..11] == [0; 3]
            && at + HEAD + u64::from(len) <= file.size();
        let mut b = [0; 8];
        let has = (len as usize).min(8);
        if sense {
            b[..has].copy_from_slice(&h[HEAD as usize..][..has]);
        }
        Some(sense.then_some(Self {
            kind,
            locked: h[0] & 0x20 != 0,
            body: at + HEAD,
            len,
            time: (be(&h[4..7]) as u32) | u32::from(h[7]) << 24,
            b,
        }))
    }

    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn next(&self) -> u64 {
        self.body + self.len as u64 + AFTER
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn coding(&self) -> Coding {
        let b = &self.b;
        if self.kind == VIDEO {
            if b[0] & 0x80 != 0 {
                return match [b[1], b[2], b[3], b[4]] {
                    [b'a', b'v', b'c', b'1'] => Coding::Avc,
                    n => Coding::Letters(n),
                };
            }
            return match b[0] & 0xF {
                2 => Coding::Sorenson,
                3 | 6 => Coding::Screen,
                4 => Coding::Vp6,
                5 => Coding::Vp6Alpha,
                7 => Coding::Avc,
                n => Coding::Other(n),
            };
        }
        match b[0] >> 4 {
            0 | 3 => Coding::Pcm,
            1 => Coding::Adpcm,
            2 | 14 => Coding::Mp3,
            4..=6 => Coding::Nellymoser,
            7 => Coding::ALaw,
            8 => Coding::MuLaw,
            10 => Coding::Aac,
            11 => Coding::Speex,
            n => Coding::Other(n),
        }
    }

    /// What it holds, its first bytes there to say.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn held(&self) -> Held {
        let b = &self.b;
        let later = |k: usize| (be(&b[k..k + 3]) as i32) << 8 >> 8;
        if self.locked || self.len == 0 {
            return Held::None;
        }
        let held = match (self.kind, self.coding()) {
            (SOUND, Coding::Aac) => match b[1] {
                0 => Held::Setup(Stream::Sound, 2),
                1 => Held::Frame(Stream::Sound, 2, true, 0),
                _ => Held::None,
            },
            (SOUND, _) => Held::Frame(Stream::Sound, 1, true, 0),
            (VIDEO, coding) => {
                let (new, key) = (b[0] & 0x80 != 0, b[0] >> 4 & 7);
                match (key, coding, if new { b[0] & 0xF } else { b[1] }) {
                    // (5: no picture, a word to the player)
                    (0 | 5.., ..) => Held::None,
                    (_, _, 0) if new => Held::Setup(Stream::Video, 5),
                    (_, Coding::Avc | Coding::Letters(_), 1)
                        if new && matches!(&b[1..5], b"avc1" | b"hvc1") =>
                    {
                        Held::Frame(Stream::Video, 8, key == 1, later(5))
                    }
                    (_, _, 1 | 3) if new => Held::Frame(Stream::Video, 5, key == 1, 0),
                    _ if new => Held::None,
                    (_, Coding::Avc, 0) => Held::Setup(Stream::Video, 5),
                    (_, Coding::Avc, 1) => Held::Frame(Stream::Video, 5, key == 1, later(2)),
                    (_, Coding::Avc, _) => Held::None,
                    // (a byte of how its edges are cut comes first)
                    (_, Coding::Vp6 | Coding::Vp6Alpha, _) => {
                        Held::Frame(Stream::Video, 2, key == 1, 0)
                    }
                    _ => Held::Frame(Stream::Video, 1, key == 1, 0),
                }
            }
            _ => Held::None,
        };
        match held {
            Held::Frame(_, n, ..) | Held::Setup(_, n) if n >= self.len => Held::None,
            _ => held,
        }
    }
}

impl Flv {
    /// Whether a file that starts with `head` is one.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub fn is(head: &[u8]) -> bool {
        head.starts_with(b"FLV\x01")
    }

    /// A file not read yet.
    pub const NONE: Self = Self {
        first: 0,
        early: 0,
        length: 0,
        pictures: None,
        sound: None,
        told: Told::NONE,
    };

    /// Reads what `file` says of itself, and its first tags till there is a
    /// picture and a sound: what the file's own first bytes say of the two
    /// is often wrong.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn open(file: &mut dyn Source) -> Result<Self, Error> {
        let mut h = [0; 9];
        if peek(file, 0, &mut h).ok_or(Error::Read)? < 9 || !Self::is(&h) {
            return Err(Error::Kind);
        }
        let mut flv = Self::NONE;
        flv.first = be(&h[5..9]).max(9) + AFTER;
        let (mut walk, mut early, mut locked) = (flv.walk(), None, false);
        for _ in 0..START {
            let Some(met) = walk.tag(file) else { break };
            let Some(t) = met else { continue };
            locked |= t.locked;
            if t.kind == SCRIPT && !t.locked && flv.told.empty() {
                flv.told = Told::read(file, t.body, t.body + u64::from(t.len));
            }
            let (stream, setup) = match t.held() {
                Held::None => continue,
                Held::Frame(s, _, _, later) => {
                    early = early.or(Some(i64::from(t.time) + i64::from(later)));
                    (s, Setup::default())
                }
                Held::Setup(s, n) => {
                    let (at, len) = (t.body + u64::from(n), t.len - n);
                    (s, Setup { at, len })
                }
            };
            flv.stream(&t, stream, setup);
            let whole = |coding: Coding, s: Setup| {
                s.len > 0 || !matches!(coding, Coding::Avc | Coding::Aac | Coding::Letters(_))
            };
            if early.is_some()
                && flv.pictures.is_some_and(|p| whole(p.coding, p.setup))
                && flv.sound.is_some_and(|s| whole(s.coding, s.setup))
            {
                break;
            }
        }
        if flv.pictures.is_none() && flv.sound.is_none() {
            return Err(if locked { Error::Locked } else { Error::Broken });
        }
        flv.early = early.unwrap_or(0).max(0);
        if let Some(p) = flv.pictures.as_mut() {
            (p.width, p.height, p.each) = (flv.told.width, flv.told.height, flv.told.each);
        }
        flv.length = flv.told.length;
        if flv.length == 0 || flv.early > LATE {
            // (some writers count the length from 0, some from the start)
            flv.length = flv.measure(file);
        }
        Ok(flv)
    }

    /// Takes what a tag says of its stream; the first to say it is believed.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn stream(&mut self, t: &Tag, stream: Stream, setup: Setup) {
        let coding = t.coding();
        let kept = match stream {
            Stream::Video => {
                let p = self.pictures.get_or_insert(Pictures {
                    coding,
                    setup,
                    width: 0,
                    height: 0,
                    each: 0,
                });
                (p.coding == coding).then_some(&mut p.setup)
            }
            Stream::Sound => {
                let rate = match (coding, t.b[0] >> 4) {
                    (Coding::Speex, _) | (_, 4) => 16_000,
                    (_, 5 | 7 | 8 | 14) => 8_000,
                    _ => [5_512, 11_025, 22_050, 44_100][usize::from(t.b[0] >> 2 & 3)],
                };
                let one = matches!(t.b[0] >> 4, 4 | 5 | 11);
                let s = self.sound.get_or_insert(Sound {
                    coding,
                    setup,
                    rate,
                    channels: if one { 1 } else { 1 + (t.b[0] & 1) },
                    bits: 8 + 8 * (t.b[0] >> 1 & 1),
                });
                (s.coding == coding).then_some(&mut s.setup)
            }
        };
        if let Some(kept) = kept.filter(|k| k.len == 0) {
            *kept = setup;
        }
    }

    /// The film's frames from its first on.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub const fn walk(&self) -> Walk {
        Walk::at(self.first)
    }

    /// `ms` of the file's own in microseconds.
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn time(&self, ms: i64) -> i64 {
        (ms - self.early) * 1000
    }

    /// The film's length in microseconds by its last tags; 0: not found.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn measure(&self, file: &mut dyn Source) -> i64 {
        let file = &mut Limited::new(file);
        let (size, mut span) = (file.size(), SHORT);
        loop {
            let from = size.saturating_sub(span).max(self.first);
            let (mut walk, mut last) = (Walk::lost(from), None);
            while let Some(p) = walk.next(self, file) {
                last = last.max(Some(p.time));
            }
            if last.is_some() || from <= self.first {
                return last.unwrap_or(0);
            }
            span *= 4;
        }
    }

    /// The last picture that needs none before it and is up at `time`
    /// (microseconds) or before, else the first there is: a walk that tells
    /// it first, and its time. In a film without pictures, a sound. A whole
    /// index is believed to name every such picture. None: none was found in
    /// a second's reading or so.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn key(&self, file: &mut dyn Source, time: i64) -> Option<(Walk, i64)> {
        let file = &mut Limited::new(file);
        // (the index has the times pictures are read at: one may be up only
        // a little later, and the place before is the one)
        for back in 0..2 {
            if let Some(key) = self.indexed(file, time, back) {
                return Some(key);
            }
        }
        let (mut from, mut end, mut span) = (self.find(file, time), u64::MAX, SHORT);
        loop {
            if let Some(key) = self.key_in(file, time, from, end) {
                return Some(key);
            }
            if from.at <= self.first {
                break;
            }
            // None there: from further back, twice as far with every try.
            end = from.at;
            let back = end.saturating_sub(span);
            from = if back <= self.first {
                self.walk()
            } else {
                Walk::lost(back)
            };
            span *= 2;
        }
        // Before the first there is: that one.
        let mut walk = self.walk();
        loop {
            let before = walk;
            let p = walk.next(self, file)?;
            if p.key && p.stream == self.leads() {
                return Some((before, p.time));
            }
        }
    }

    /// The stream a place in time is looked for in.
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn leads(&self) -> Stream {
        match self.pictures {
            Some(_) => Stream::Video,
            None => Stream::Sound,
        }
    }

    /// [`Self::key`] from `walk` to `end`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn key_in(
        &self,
        file: &mut dyn Source,
        time: i64,
        mut walk: Walk,
        end: u64,
    ) -> Option<(Walk, i64)> {
        let mut found = None;
        loop {
            let before = walk;
            let Some(p) = walk.next(self, file).filter(|p| p.at < end) else {
                return found;
            };
            if p.stream == self.leads() {
                // (whatever comes after a picture in the file and needs none
                // before it is shown after it)
                if p.time > time {
                    return found;
                }
                if p.key {
                    found = Some((before, p.time));
                }
            }
        }
    }

    /// The next frame places are looked for by.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn lead(&self, file: &mut dyn Source, walk: &mut Walk) -> Option<Piece> {
        loop {
            let p = walk.next(self, file)?;
            if p.stream == self.leads() {
                return Some(p);
            }
        }
    }

    /// A place a little before `time`: by a guess where in the file it would
    /// be, made better by each frame met.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn find(&self, file: &mut dyn Source, time: i64) -> Walk {
        // Where the place is after, and before; their times.
        let (mut low, mut high) = ((self.first, 0), (file.size(), self.length));
        for n in 0..GUESSES {
            let wide = high.0.saturating_sub(low.0);
            if wide <= SHORT || time - low.1 <= CLOSE {
                break;
            }
            // Films are uneven: every third is the middle. The others aim a
            // little early.
            let guess = low.0
                + if n % 3 == 2 || high.1 <= low.1 {
                    wide / 2
                } else {
                    share(wide, time - low.1 - CLOSE / 2, high.1 - low.1)
                };
            let met = if empty(file, guess) {
                None
            } else {
                self.lead(file, &mut Walk::lost(guess))
            };
            match met {
                Some(p) if p.at < high.0 && p.time <= time => low = (p.tag, p.time),
                Some(p) if p.at < high.0 => high = (guess, p.time),
                _ => high = (guess, 0),
            }
        }
        Walk::at(low.0)
    }

    /// The key picture the file's index names for `time`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn indexed(&self, file: &mut dyn Source, time: i64, back: u32) -> Option<(Walk, i64)> {
        self.pictures?;
        let at = self.told.place(file, time / 1000 + self.early, back)?;
        // (many a file was cut or joined after its index was written)
        let walk = Walk::at(at);
        if at < self.first || Tag::read(file, at)?.is_none() {
            return None;
        }
        // (a decoder's description may come before it)
        let p = self.lead(file, &mut { walk })?;
        let here = p.key && p.time <= time && time.saturating_sub(p.time) < STALE;
        here.then_some((walk, p.time))
    }
}

/// A frame, where it lies in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Which of the two it is.
    pub stream: Stream,
    /// When it is up, in microseconds.
    pub time: i64,
    /// It needs none before it, as far as the file says.
    pub key: bool,
    /// Its first byte in the file.
    pub at: u64,
    /// Its bytes.
    pub len: u32,
    /// Its tag.
    tag: u64,
}

/// A search's reads, counted: a place in time that takes more than this is
/// not found, and the player stays where it is.
struct Limited<'a> {
    file: &'a mut dyn Source,
    /// The part of the file last read, and parts and reads left.
    part: u64,
    parts: u32,
    reads: u32,
}

impl<'a> Limited<'a> {
    /// The parts are as large as those the player keeps of the card.
    const PART: u64 = 1 << 14;

    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    fn new(file: &'a mut dyn Source) -> Self {
        Self {
            file,
            part: u64::MAX,
            // (2.5 MB, a second or so of a card's)
            parts: 160,
            reads: 12_000,
        }
    }
}

impl Source for Limited<'_> {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let part = at / Self::PART;
        if part != self.part {
            if self.parts == 0 {
                return false;
            }
            (self.part, self.parts) = (part, self.parts - 1);
        }
        if self.reads == 0 {
            return false;
        }
        self.reads -= 1;
        self.file.read(at, out)
    }
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    fn size(&self) -> u64 {
        self.file.size()
    }
}

/// So much of `whole` as `part` is of `all`, near enough for a guess.
#[inline(never)]
#[cfg_attr(target_os = "none", instruction_set(arm::t32))]
fn share(whole: u64, part: i64, all: i64) -> u64 {
    let of = (part / 1000).max(0) * 4096 / (all / 1000).max(1);
    whole / 4096 * of.clamp(0, 4095) as u64
}

/// A walk through the film, frame by frame.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    /// The next tag.
    at: u64,
    /// Bytes looked through for the next tag so far; None: not lost.
    lost: Option<u64>,
}

impl Walk {
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn at(at: u64) -> Self {
        Self { at, lost: None }
    }

    /// From the first tag there is at `at` or after it.
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    const fn lost(at: u64) -> Self {
        Self { at, lost: Some(0) }
    }

    /// The next frame; None at the end, and where the file can't be read any
    /// more.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn next(&mut self, flv: &Flv, file: &mut dyn Source) -> Option<Piece> {
        // (a film never has so much between two frames; a bad file could
        // have millions of empty tags)
        for _ in 0..IDLE {
            if let Some(p) = self.step(flv, file)? {
                return Some(p);
            }
        }
        None
    }

    /// Where the next step starts to read.
    #[must_use]
    #[cfg_attr(target_os = "none", instruction_set(arm::t32))]
    pub const fn place(&self) -> u64 {
        self.at
    }

    /// One step of [`Self::next`], which may meet no frame. A file that comes
    /// a piece at a time: where a read failed, the walk is as it was before
    /// the step, and goes on once the bytes are there.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn step(&mut self, flv: &Flv, file: &mut dyn Source) -> Option<Option<Piece>> {
        let tag = self.at;
        let Some(t) = self.tag(file)? else {
            return Some(None);
        };
        let Held::Frame(stream, n, key, later) = t.held() else {
            return Some(None);
        };
        Some(Some(Piece {
            stream,
            time: flv.time(i64::from(t.time) + i64::from(later)),
            key,
            at: t.body + u64::from(n),
            len: t.len - n,
            tag,
        }))
    }

    /// The tag here; Some(None): none, and the walk is past it.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn tag(&mut self, file: &mut dyn Source) -> Option<Option<Tag>> {
        if let Some(gone) = self.lost {
            let (found, next) = sync(file, self.at).filter(|_| gone < LOST)?;
            self.lost = (!found).then_some(gone + (next - self.at));
            self.at = next;
            return Some(None);
        }
        let met = Tag::read(file, self.at)?;
        match met {
            Some(t) => self.at = t.next(),
            None => *self = Self::lost(self.at),
        }
        Some(met)
    }
}

/// Whether there is nothing but zeros at `at`: a film whose copying was
/// broken off may end in gigabytes of them.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn empty(file: &mut dyn Source, at: u64) -> bool {
    let mut b = [0; 64];
    peek(file, at, &mut b).is_none_or(|n| n == b.len() && b == [0; 64])
}

/// Looks for a tag's beginning in a few bytes from `at`: whether one was
/// found, and where it is or the search goes on. None: the file ends.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn sync(file: &mut dyn Source, at: u64) -> Option<(bool, u64)> {
    const N: usize = HEAD as usize;
    let mut b = [0; 256];
    let n = peek(file, at, &mut b)?;
    for k in 0..n.saturating_sub(N - 1) {
        if ![SOUND, VIDEO, SCRIPT].contains(&(b[k] & 0xDF)) || b[k + 8..k + N] != [0; 3] {
            continue;
        }
        // Three in a row, or as many as the file has left.
        let from = at + k as u64;
        let (mut next, mut good) = (from, true);
        for _ in 0..3 {
            match Tag::read(file, next) {
                Some(Some(t)) => next = t.next(),
                None => break,
                Some(None) => {
                    good = false;
                    break;
                }
            }
        }
        if good {
            return Some((true, from));
        }
    }
    // (the last few again: a tag may lie across the edge)
    (n >= N).then(|| (false, at + (n - N) as u64 + 1))
}

#[cfg(test)]
mod tests;
