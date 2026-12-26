//! AVI and MP4 files as packets in the file's own order.
//!
//! **What others do.** FFmpeg and the desktop players load an MP4's whole
//! sample tables (a two-hour film's are over a megabyte) and an AVI's
//! index before the first picture. **Here** a table is a window of 512
//! bytes that moves forward with the film, each part read once, and an AVI
//! is read by its own chunks with no index at all, so a file cut short or
//! with a broken index still plays, and opening any file costs the card a
//! few reads. A seek works out an MP4's place from the tables' own runs,
//! never sample by sample; an AVI's index has no runs, so [`MARKS`] places
//! along it are remembered as it is first read, in 1.5 KB, and a seek reads
//! from the nearest one.
//!
//! **Security.** Every size and place in the file is checked against the
//! file and against the box it lies in; nothing is allocated from them.

/// The file.
pub trait Source {
    /// Fills `out` from byte `at`; false if it could not, all of it.
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool;
    /// Its length in bytes.
    fn len(&self) -> u64;
    /// Whether it has none.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A film already in memory.
impl Source for &[u8] {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let from = usize::try_from(at).ok().and_then(|at| self.get(at..));
        match from.and_then(|b| b.get(..out.len())) {
            Some(b) => {
                out.copy_from_slice(b);
                true
            }
            None => false,
        }
    }
    fn len(&self) -> u64 {
        <[u8]>::len(self) as u64
    }
}

/// Which stream a packet belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// Pictures.
    Video,
    /// Sound.
    Sound,
}

/// One packet: where it is and when it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    /// Its stream.
    pub stream: Stream,
    /// Its first byte in the file.
    pub at: u64,
    /// Its bytes.
    pub len: u32,
    /// Its time in microseconds: a picture's own where the file says, its
    /// place in the stream otherwise ([`crate::play`] puts them in order).
    pub time: i64,
    /// A picture that needs none before it, as far as the file says.
    pub key: bool,
}

/// A stream's coding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coding {
    /// Not there.
    #[default]
    None,
    /// MPEG-4 Part 2.
    Mpeg4,
    /// MP3.
    Mp3,
    /// AAC, its description in [`Clip::sound_setup`].
    Aac,
    /// 16-bit samples as they are.
    Pcm,
    /// Something else: its four letters or its number.
    Other([u8; 4]),
}

/// Why a file is no film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Neither an AVI nor an MP4.
    Kind,
    /// The card could not be read.
    Read,
    /// Its structure makes no sense.
    Broken,
    /// It has no pictures.
    NoVideo,
    /// Less than [`ROOM`] bytes were lent.
    Room,
}

/// The most bytes of a stream's own description kept.
const SETUP: usize = 128;
/// The bytes a [`Clip`] is lent for the parts of the file's tables it
/// reads at a time. Lent, not its own: a clip that held them was 6 KB,
/// and opening one took 19 KB of a 16 KB stack.
pub const ROOM: usize = 2 * TABLES * WINDOW;

/// Places along an AVI's index kept to seek from.
const MARKS: usize = 96;
/// The part of [`ROOM`] an AVI's index is read into; the marks lie after.
const INDEX: usize = ROOM - MARKS * 16;

/// How far one stream of an MP4 may run ahead of the other in the file's
/// order, in microseconds: past it the late one is read first, wherever it
/// lies. Usual files lie closer (a chunk is half a second to one).
const APART: i64 = 1_500_000;

/// The most B pictures in a row an AVI's seek allows for (Xvid and DivX
/// write two or fewer unless told otherwise).
const STORED_EARLY: i64 = 4;

/// A film's file, opened.
pub struct Clip<'a> {
    kind: Kind<'a>,
    /// The pictures' coding.
    pub video: Coding,
    /// The sound's.
    pub sound: Coding,
    /// Samples a second.
    pub rate: u32,
    /// Sound channels.
    pub channels: u8,
    /// Its length in microseconds, as the file says.
    pub length: i64,
    /// A picture's time on screen in microseconds, as the file says.
    pub each: u32,
    video_setup: ([u8; SETUP], usize),
    sound_setup: ([u8; 32], usize),
}

// One a player: its size is the point (no heap), not a cost.
#[allow(clippy::large_enum_variant)]
enum Kind<'a> {
    Avi(Avi, &'a mut [u8]),
    Mp4([Track; 2], &'a mut [u8]),
}

struct Avi {
    first: u64,
    next: u64,
    end: u64,
    /// Which stream number is which.
    streams: [Option<u8>; 2],
    video: (u32, u32),
    pictures: u64,
    sound_bytes: u64,
    /// Sound bytes a second.
    byte_rate: u32,
    /// The index: its first entry, and how many.
    index: (u64, u32),
    /// What the index's places count from, once found.
    base: Option<u64>,
    /// Marks held, and how far the index has been read for them.
    marks: usize,
    read: Mark,
}

/// A place in an AVI's index: the entry, and the pictures and sound bytes
/// before it. One kept as a mark is a key picture's (or the start).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Mark {
    entry: u32,
    pictures: u32,
    bytes: u64,
}

impl Mark {
    fn get(marks: &[u8], n: usize) -> Self {
        let b = &marks[n * 16..][..16];
        Self {
            entry: le32(b),
            pictures: le32(&b[4..]),
            bytes: u64::from(le32(&b[8..])) | u64::from(le32(&b[12..])) << 32,
        }
    }
    fn put(self, marks: &mut [u8], n: usize) {
        let b = &mut marks[n * 16..][..16];
        b[..4].copy_from_slice(&self.entry.to_le_bytes());
        b[4..8].copy_from_slice(&self.pictures.to_le_bytes());
        b[8..].copy_from_slice(&self.bytes.to_le_bytes());
    }
}

fn le32(b: &[u8]) -> u32 {
    b.get(..4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn le16(b: &[u8]) -> u16 {
    b.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn be32(b: &[u8]) -> u32 {
    le32(b).swap_bytes()
}

fn ticks(count: u64, scale: u32, rate: u32) -> i64 {
    let t = u128::from(count) * u128::from(scale) * 1_000_000 / u128::from(rate.max(1));
    // A broken file's: kept where sums of a few can't wrap.
    t.min(1 << 60) as i64
}

/// An MP4's two tracks' rooms.
fn halves(room: &mut [u8]) -> [&mut [u8]; 2] {
    let (video, sound) = room.split_at_mut(ROOM / 2);
    [video, sound]
}

impl<'a> Clip<'a> {
    /// Reads what the file says of itself, in [`ROOM`] bytes of `room`.
    pub fn open(file: &mut impl Source, room: &'a mut [u8]) -> Result<Self, Error> {
        Self::open_in(file, room).map_err(|(e, _)| e)
    }

    /// [`Self::open`], the room back with a file that is no film.
    pub fn open_in(
        file: &mut impl Source,
        room: &'a mut [u8],
    ) -> Result<Self, (Error, &'a mut [u8])> {
        if room.len() < ROOM {
            return Err((Error::Room, room));
        }
        let mut head = [0; 12];
        if !file.read(0, &mut head) {
            return Err((Error::Read, room));
        }
        let avi = &head[..4] == b"RIFF" && &head[8..] == b"AVI ";
        if !avi && &head[4..8] != b"ftyp" {
            return Err((Error::Kind, room));
        }
        let kind = if avi {
            Kind::Avi(Avi::NONE, room)
        } else {
            Kind::Mp4([Track::NONE; 2], room)
        };
        let mut clip = Self {
            kind,
            video: Coding::None,
            sound: Coding::None,
            rate: 0,
            channels: 0,
            length: 0,
            each: 0,
            video_setup: ([0; SETUP], 0),
            sound_setup: ([0; 32], 0),
        };
        let read = if avi {
            clip.open_avi(file)
        } else {
            clip.open_mp4(file)
        };
        match read {
            Err(e) => Err((e, clip.release())),
            Ok(()) if clip.video == Coding::None => Err((Error::NoVideo, clip.release())),
            Ok(()) => Ok(clip),
        }
    }

    /// The pictures' own description (MPEG-4's headers), where the file
    /// keeps it apart from them.
    #[must_use]
    pub fn video_setup(&self) -> &[u8] {
        &self.video_setup.0[..self.video_setup.1]
    }

    /// The sound's (AAC's two bytes and more).
    #[must_use]
    pub fn sound_setup(&self) -> &[u8] {
        &self.sound_setup.0[..self.sound_setup.1]
    }

    /// The room it was lent, back for the next film.
    #[must_use]
    pub fn release(self) -> &'a mut [u8] {
        match self.kind {
            Kind::Avi(_, room) | Kind::Mp4(_, room) => room,
        }
    }

    /// The next packet of either stream, in the file's order.
    pub fn next(&mut self, file: &mut impl Source) -> Option<Packet> {
        match &mut self.kind {
            Kind::Avi(avi, _) => avi.next(file),
            Kind::Mp4(tracks, room) => {
                let rooms = halves(room);
                let mut at = |k: usize| tracks[k].peek(file, rooms[k]).map(|p| p.0);
                let which = match (at(0), at(1)) {
                    (Some(v), Some(s)) => {
                        let ahead = tracks[0].now() - tracks[1].now();
                        if ahead.abs() > APART {
                            usize::from(ahead > 0)
                        } else {
                            usize::from(s < v)
                        }
                    }
                    (Some(_), None) => 0,
                    (None, Some(_)) => 1,
                    (None, None) => return None,
                };
                let stream = [Stream::Video, Stream::Sound][which];
                tracks[which].take(file, rooms[which], stream)
            }
        }
    }

    /// To the last key picture at or before `time` (microseconds), the
    /// sound with it: the time there. None where the file has no index to
    /// go by (the place is then unchanged).
    pub fn seek(&mut self, file: &mut impl Source, time: i64) -> Option<i64> {
        match &mut self.kind {
            // An AVI counts its pictures as they are stored, and a key
            // picture is stored ahead of the B pictures shown before it,
            // which need the one before: the key that is up in time is one
            // stored that much sooner (found by `rp-film`'s seeks).
            Kind::Avi(a, room) => a.seek(file, room, time - STORED_EARLY * i64::from(self.each)),
            Kind::Mp4([video, sound], room) => {
                let rooms = halves(room);
                let to = video.seek(file, rooms[0], time, true)?;
                if sound.seek(file, rooms[1], to, false).is_none() {
                    // Nothing there to hear: silent, not from the start.
                    sound.place.sample = sound.samples;
                }
                Some(to)
            }
        }
    }

    /// Reads a little more of what makes seeks quick, for a moment with
    /// nothing else to read; false when there is no more. An MP4 needs none.
    pub fn survey(&mut self, file: &mut impl Source) -> bool {
        match &mut self.kind {
            Kind::Avi(a, room) => a.survey(file, room),
            Kind::Mp4(..) => false,
        }
    }

    /// Back to the start.
    pub fn rewind(&mut self) {
        match &mut self.kind {
            Kind::Avi(a, _) => {
                a.next = a.first;
                a.pictures = 0;
                a.sound_bytes = 0;
            }
            Kind::Mp4(tracks, _) => tracks.iter_mut().for_each(Track::rewind),
        }
    }

    // ------------------------------------------------------------- AVI

    fn open_avi(&mut self, file: &mut impl Source) -> Result<(), Error> {
        let mut avi = Avi {
            end: file.len(),
            ..Avi::NONE
        };
        let (mut at, mut stream, mut this) = (12u64, 0u8, None);
        // Headers before the pictures: a few dozen chunks at most.
        for _ in 0..256 {
            let mut h = [0; 12];
            if !file.read(at, &mut h) {
                break;
            }
            let len = u64::from(le32(&h[4..]));
            match (&h[..4], &h[8..]) {
                (b"LIST", b"movi") => {
                    avi.first = at + 12;
                    let end = at + 8 + len + (len & 1);
                    let mut h = [0; 8];
                    if file.read(end, &mut h) && &h[..4] == b"idx1" {
                        let room = file.len().saturating_sub(end + 8);
                        let bytes = u64::from(le32(&h[4..])).min(room);
                        avi.index = (end + 8, (bytes / 16) as u32);
                    }
                    break;
                }
                (b"LIST", b"hdrl" | b"strl") => {
                    at += 12;
                    continue;
                }
                (b"strh", kind) => {
                    this = match kind {
                        b"vids" if avi.streams[0].is_none() => Some(Stream::Video),
                        b"auds" if avi.streams[1].is_none() => Some(Stream::Sound),
                        _ => None,
                    };
                    let mut s = [0; 48];
                    if !file.read(at + 8, &mut s) {
                        return Err(Error::Read);
                    }
                    let (scale, rate, count) = (le32(&s[20..]), le32(&s[24..]), le32(&s[32..]));
                    if this == Some(Stream::Video) {
                        if scale == 0 || rate == 0 {
                            return Err(Error::Broken);
                        }
                        avi.streams[0] = Some(stream);
                        avi.video = (scale, rate);
                        self.length = ticks(count.into(), scale, rate);
                        self.each = ticks(1, scale, rate).clamp(1, 10_000_000) as u32;
                    } else if this == Some(Stream::Sound) {
                        avi.streams[1] = Some(stream);
                    }
                    stream = stream.saturating_add(1);
                }
                (b"strf", _) => {
                    let mut f = [0; 40];
                    let n = (len as usize).min(40);
                    if !file.read(at + 8, &mut f[..n]) {
                        return Err(Error::Read);
                    }
                    match this {
                        Some(Stream::Video) => {
                            let letters = [f[16], f[17], f[18], f[19]];
                            self.video = match &letters.map(|c| c.to_ascii_uppercase()) {
                                b"XVID" | b"DIVX" | b"DX50" | b"FMP4" | b"MP4V" | b"3IV2"
                                | b"M4S2" | b"MP4S" => Coding::Mpeg4,
                                _ => Coding::Other(letters),
                            };
                            let extra = (len as usize).saturating_sub(40).min(SETUP);
                            if extra > 0 && file.read(at + 48, &mut self.video_setup.0[..extra]) {
                                self.video_setup.1 = extra;
                            }
                        }
                        Some(Stream::Sound) => {
                            let tag = le16(&f);
                            self.channels = le16(&f[2..]).min(8) as u8;
                            self.rate = le32(&f[4..]);
                            avi.byte_rate = le32(&f[8..]);
                            self.sound = match (tag, le16(&f[14..])) {
                                (0x55, _) => Coding::Mp3,
                                (0xFF | 0x1610, _) => Coding::Aac,
                                (1, 16) => Coding::Pcm,
                                _ => Coding::Other([f[0], f[1], 0, 0]),
                            };
                            let extra = usize::from(le16(&f[16..])).min(22);
                            self.sound_setup.0[..extra].copy_from_slice(&f[18..18 + extra]);
                            self.sound_setup.1 = extra;
                        }
                        None => {}
                    }
                }
                _ => {}
            }
            at += 8 + len + (len & 1);
        }
        if avi.first == 0 {
            return Err(Error::Broken);
        }
        avi.next = avi.first;
        if let Kind::Avi(a, _) = &mut self.kind {
            *a = avi;
        }
        Ok(())
    }
}

impl Avi {
    const NONE: Self = Self {
        first: 0,
        next: 0,
        end: 0,
        streams: [None; 2],
        video: (1, 25),
        pictures: 0,
        sound_bytes: 0,
        byte_rate: 0,
        index: (0, 0),
        base: None,
        marks: 0,
        read: Mark {
            entry: 0,
            pictures: 0,
            bytes: 0,
        },
    };

    /// Reads the index on from `from`, calling `each` with every picture's
    /// place, whether it is a key, and its chunk, until it says stop, one
    /// window is read (`once`) or the index ends; marks are set on the way.
    /// The place reached.
    fn walk(
        &mut self,
        file: &mut impl Source,
        room: &mut [u8],
        from: Mark,
        once: bool,
        mut each: impl FnMut(Mark, bool, [u8; 4], u32) -> bool,
    ) -> Mark {
        let number = |s: Option<u8>| s.map(|n| [b'0' + n / 10, b'0' + n % 10]);
        let (video, sound) = (number(self.streams[0]), number(self.streams[1]));
        let (window, marks) = room.split_at_mut(INDEX);
        let apart = self.index.1 / MARKS as u32 + 1;
        let mut here = from;
        while here.entry < self.index.1 {
            let many = (self.index.1 - here.entry).min((INDEX / 16) as u32);
            let held = &mut window[..many as usize * 16];
            if !file.read(self.index.0 + u64::from(here.entry) * 16, held) {
                break;
            }
            for e in held.as_chunks::<16>().0 {
                let name = [e[0], e[1], e[2], e[3]];
                let (flags, at, len) = (le32(&e[4..]), le32(&e[8..]), le32(&e[12..]));
                let stream = Some([name[0], name[1]]);
                if stream == video && matches!(&name[2..], b"dc" | b"db") {
                    let key = flags & 0x10 != 0;
                    if !each(here, key, name, at) {
                        return here;
                    }
                    // Every walk starts at a mark or where the last one
                    // for marks ended, so none is passed unseen.
                    let next = match self.marks {
                        0 => 0,
                        n => Mark::get(marks, n - 1).entry + apart,
                    };
                    if key && self.marks < MARKS && here.entry >= next {
                        here.put(marks, self.marks);
                        self.marks += 1;
                    }
                    here.pictures += 1;
                } else if sound.is_some() && stream == sound && &name[2..] == b"wb" {
                    here.bytes += u64::from(len);
                }
                here.entry += 1;
            }
            if once {
                break;
            }
        }
        here
    }

    /// Reads one more window of the index for its marks; false when they
    /// are all there.
    fn survey(&mut self, file: &mut impl Source, room: &mut [u8]) -> bool {
        // A seek may have been further.
        if let Some(n) = self.marks.checked_sub(1) {
            let last = Mark::get(&room[INDEX..], n);
            if last.entry > self.read.entry {
                self.read = last;
            }
        }
        if self.read.entry >= self.index.1 || self.marks >= MARKS {
            return false;
        }
        let to = self.walk(file, room, self.read, true, |_, _, _, _| true);
        // The card would not read: not asked again.
        if to == self.read {
            self.read.entry = self.index.1;
            return false;
        }
        self.read = to;
        true
    }

    /// What the index's places count from: the list's own name or the
    /// file's start, whichever finds the first chunk.
    fn base(&mut self, file: &mut impl Source) -> Option<u64> {
        if self.base.is_none() {
            let mut e = [0; 16];
            if self.index.1 == 0 || !file.read(self.index.0, &mut e) {
                return None;
            }
            let at = u64::from(le32(&e[8..]));
            self.base = [self.first - 4, 0]
                .into_iter()
                .find(|b| named(file, b + at, &e[..4]));
        }
        self.base
    }

    /// To the last key picture at or before `time`, by the index. None
    /// without one, or where it disagrees with the file.
    fn seek(&mut self, file: &mut impl Source, room: &mut [u8], time: i64) -> Option<i64> {
        self.streams[0]?;
        let base = self.base(file)?;
        let (scale, rate) = self.video;
        let when = |m: Mark| ticks(m.pictures.into(), scale, rate);
        // The last mark in time.
        let marks = &room[INDEX..];
        let (mut low, mut high) = (0, self.marks);
        while low < high {
            let mid = (low + high) / 2;
            if when(Mark::get(marks, mid)) <= time {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let from = match low {
            0 => Mark::default(),
            n => Mark::get(marks, n - 1),
        };
        let mut found = None;
        self.walk(file, room, from, false, |here, key, name, at| {
            if found.is_some() && when(here) > time {
                return false;
            }
            if key || found.is_none() {
                found = Some((here, name, at));
            }
            true
        });
        let (here, name, at) = found?;
        let at = base + u64::from(at);
        if at < self.first || !named(file, at, &name) {
            return None;
        }
        self.next = at;
        (self.pictures, self.sound_bytes) = (here.pictures.into(), here.bytes);
        Some(when(here))
    }

    fn next(&mut self, file: &mut impl Source) -> Option<Packet> {
        loop {
            let mut h = [0; 12];
            if self.next + 8 > self.end {
                return None;
            }
            let whole = self.next + 12 <= self.end;
            if !file.read(self.next, &mut h[..if whole { 12 } else { 8 }]) {
                return None;
            }
            let len = le32(&h[4..]);
            let at = self.next + 8;
            // A later part of a long file, or a cluster: into it.
            if matches!(&h[..4], b"LIST" | b"RIFF")
                && matches!(&h[8..], b"movi" | b"rec " | b"AVIX")
            {
                self.next += 12;
                continue;
            }
            self.next = at + u64::from(len) + u64::from(len & 1);
            let digit = |c: u8| c.is_ascii_digit().then(|| c - b'0');
            let (Some(a), Some(b)) = (digit(h[0]), digit(h[1])) else {
                // An index, padding, or nonsense: a chunk is stepped over
                // whatever it is, always forward.
                continue;
            };
            let number = Some(a * 10 + b);
            if at + u64::from(len) > self.end {
                return None;
            }
            match &h[2..4] {
                b"dc" | b"db" if number == self.streams[0] => {
                    let time = ticks(self.pictures, self.video.0, self.video.1);
                    self.pictures += 1;
                    return Some(Packet {
                        stream: Stream::Video,
                        at,
                        len,
                        time,
                        key: self.pictures == 1,
                    });
                }
                b"wb" if number == self.streams[1] => {
                    let time = ticks(self.sound_bytes, 1, self.byte_rate);
                    self.sound_bytes += u64::from(len);
                    return Some(Packet {
                        stream: Stream::Sound,
                        at,
                        len,
                        time,
                        key: true,
                    });
                }
                _ => {}
            }
        }
    }
}

/// Whether the chunk at `at` has this name.
fn named(file: &mut impl Source, at: u64, name: &[u8]) -> bool {
    let mut h = [0; 4];
    file.read(at, &mut h) && h == name
}

// ----------------------------------------------------------------- MP4

/// Bytes of a table read at a time.
const WINDOW: usize = 512;

/// How many tables a track has.
const TABLES: usize = 6;

/// One of an MP4's sample tables: entries of `each` bytes, a window of
/// them in memory (the `kept`th of the track's room).
#[derive(Clone, Copy)]
struct Table {
    kept: u8,
    at: u64,
    count: u32,
    each: u8,
    from: u32,
    held: u32,
}

impl Table {
    const NONE: Self = Self {
        kept: 0,
        at: 0,
        count: 0,
        each: 4,
        from: 0,
        held: 0,
    };

    /// Entry `n`'s bytes.
    fn get<'r>(&mut self, file: &mut impl Source, room: &'r mut [u8], n: u32) -> Option<&'r [u8]> {
        if n >= self.count {
            return None;
        }
        let window = room
            .get_mut(usize::from(self.kept) * WINDOW..)?
            .get_mut(..WINDOW)?;
        if n < self.from || n >= self.from + self.held {
            let many = (WINDOW as u32 / u32::from(self.each)).min(self.count - n);
            let bytes = many as usize * usize::from(self.each);
            self.held = 0;
            if !file.read(
                self.at + u64::from(n) * u64::from(self.each),
                &mut window[..bytes],
            ) {
                return None;
            }
            (self.from, self.held) = (n, many);
        }
        let at = (n - self.from) as usize * usize::from(self.each);
        window.get(at..at + usize::from(self.each))
    }
}

/// A run-length table's reader: (entries left in this run, its value).
#[derive(Clone, Copy, Default)]
struct Run {
    entry: u32,
    left: u32,
    value: u32,
}

impl Run {
    fn step(&mut self, table: &mut Table, file: &mut impl Source, room: &mut [u8]) -> Option<u32> {
        while self.left == 0 {
            let e = table.get(file, room, self.entry)?;
            (self.left, self.value) = (be32(e), be32(&e[4..]));
            self.entry += 1;
        }
        self.left -= 1;
        Some(self.value)
    }

    /// `n` steps at once, and what their values come to.
    fn skip(
        &mut self,
        table: &mut Table,
        file: &mut impl Source,
        room: &mut [u8],
        mut n: u32,
    ) -> Option<u64> {
        let mut sum = 0u64;
        while n > 0 {
            if self.left == 0 {
                let e = table.get(file, room, self.entry)?;
                (self.left, self.value) = (be32(e), be32(&e[4..]));
                self.entry += 1;
            }
            let now = n.min(self.left);
            sum = sum.saturating_add(u64::from(now) * u64::from(self.value));
            self.left -= now;
            n -= now;
        }
        Some(sum)
    }
}

/// One stream's tables and the place in them.
#[derive(Clone, Copy)]
struct Track {
    scale: u32,
    sizes: Table,
    /// Every sample's size, or 0: each its own.
    size: u32,
    samples: u32,
    chunks: Table,
    per_chunk: Table,
    durations: Table,
    offsets: Table,
    keys: Table,
    /// The time its edit list starts at, in its own scale, and how long
    /// before it begins, in microseconds.
    start: i64,
    delay: i64,
    place: Place,
}

/// A place in a track's tables: copied to come back to it.
#[derive(Clone, Copy, Default)]
struct Place {
    sample: u32,
    chunk: u32,
    in_chunk: u32,
    /// Samples a chunk now, and the table's entry after this one.
    now: (u32, u32),
    at: u64,
    time: u64,
    duration: Run,
    offset: Run,
    key: u32,
}

impl Track {
    const NONE: Self = Self {
        scale: 0,
        sizes: Table::NONE,
        size: 0,
        samples: 0,
        chunks: Table::NONE,
        per_chunk: Table::NONE,
        durations: Table::NONE,
        offsets: Table::NONE,
        keys: Table::NONE,
        start: 0,
        delay: 0,
        place: Place {
            sample: 0,
            chunk: 0,
            in_chunk: 0,
            now: (0, 0),
            at: 0,
            time: 0,
            duration: Run {
                entry: 0,
                left: 0,
                value: 0,
            },
            offset: Run {
                entry: 0,
                left: 0,
                value: 0,
            },
            key: 0,
        },
    };

    fn rewind(&mut self) {
        self.place = Place::default();
    }

    /// A time of its tables in microseconds of the film.
    fn time(&self, count: u64) -> i64 {
        signed_ticks(count.min(1 << 60) as i64 - self.start, self.scale) + self.delay
    }

    /// When the next sample is decoded.
    fn now(&self) -> i64 {
        self.time(self.place.time)
    }

    /// To the last sample at or before `time` (the last key one, where
    /// `key`), worked out from the tables' runs; the time there. None, and
    /// the place unchanged, where there is none.
    fn seek(
        &mut self,
        file: &mut impl Source,
        room: &mut [u8],
        time: i64,
        key: bool,
    ) -> Option<i64> {
        let mut sample = self.sample_at(file, room, time)?;
        // How far back the next try goes: a place past the end of a file
        // cut short is far from the last good one.
        let mut back = 1;
        let mut tried = 0u32;
        loop {
            let mut next_key = 0;
            if self.keys.count != 0 {
                next_key = self.keys_before(file, room, sample + 1)?;
                if key {
                    // None before: the start, whatever it is.
                    sample = match next_key.checked_sub(1) {
                        Some(k) => {
                            next_key = k;
                            be32(self.keys.get(file, room, k)?).saturating_sub(1)
                        }
                        None => 0,
                    };
                } else if next_key > 0 {
                    let last = be32(self.keys.get(file, room, next_key - 1)?);
                    next_key -= u32::from(last == sample + 1);
                }
            }
            tried += 1;
            let was = self.place;
            let place = self.place_of(file, room, sample, next_key);
            if let Some(place) = place {
                self.place = place;
                let whole = self
                    .peek(file, room)
                    .is_some_and(|(at, len)| at.saturating_add(len.into()) <= file.len());
                let mut shift = self.place.offset;
                let shift = if self.offsets.count == 0 {
                    0
                } else {
                    shift.step(&mut self.offsets, file, room).unwrap_or(0) as i32
                };
                let at = self.time(self.place.time.saturating_add_signed(shift.into()));
                if whole && (at <= time || !key || sample == 0) {
                    return Some(at);
                }
                if whole {
                    back = 1;
                }
                self.place = was;
            }
            if sample == 0 || tried > 64 {
                return None;
            }
            sample = sample.saturating_sub(back);
            back = back.saturating_mul(2);
        }
    }

    /// The last sample decoded at or before `time`, or the first.
    fn sample_at(&mut self, file: &mut impl Source, room: &mut [u8], time: i64) -> Option<u32> {
        let last = self.samples.checked_sub(1)?;
        let (mut sample, mut at) = (0u32, 0u64);
        let mut n = 0;
        while let Some(e) = self.durations.get(file, room, n) {
            let (count, each) = (be32(e), be32(&e[4..]));
            let end = at.saturating_add(u64::from(count) * u64::from(each));
            if self.time(end) > time || sample.saturating_add(count) > last {
                // In this run: how many of it are in time.
                let (mut low, mut high) = (0, count);
                while low < high {
                    let mid = low + (high - low) / 2;
                    if self.time(at + u64::from(mid) * u64::from(each)) <= time {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                sample = sample.saturating_add(low);
                break;
            }
            (sample, at, n) = (sample + count, end, n + 1);
        }
        Some(sample.saturating_sub(1).min(last))
    }

    /// How many key samples are numbered `number` (from 1) or less.
    fn keys_before(&mut self, file: &mut impl Source, room: &mut [u8], number: u32) -> Option<u32> {
        let (mut low, mut high) = (0, self.keys.count);
        while low < high {
            let mid = low + (high - low) / 2;
            if be32(self.keys.get(file, room, mid)?) <= number {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        Some(low)
    }

    /// The place `sample` steps of [`Self::take`] from the start end at.
    fn place_of(
        &mut self,
        file: &mut impl Source,
        room: &mut [u8],
        sample: u32,
        key: u32,
    ) -> Option<Place> {
        let mut to = Place {
            sample,
            key,
            ..Place::default()
        };
        to.time = to.duration.skip(&mut self.durations, file, room, sample)?;
        if self.offsets.count != 0 {
            // One run a picture where there are B pictures: read on from
            // here when the place is ahead.
            let mut left = sample;
            if self.place.sample <= sample {
                to.offset = self.place.offset;
                left -= self.place.sample;
            }
            to.offset.skip(&mut self.offsets, file, room, left)?;
        }
        // The run of chunks it lies in.
        let mut left = sample;
        let mut n = 0;
        loop {
            let e = self.per_chunk.get(file, room, n)?;
            let (first, many) = (be32(e).checked_sub(1)?, be32(&e[4..]));
            let end = match self.per_chunk.get(file, room, n + 1) {
                Some(e) => be32(e).checked_sub(1)?,
                None => u32::MAX,
            };
            if first != to.chunk || many == 0 {
                return None;
            }
            n += 1;
            let held = u64::from(end.checked_sub(first)?) * u64::from(many);
            if u64::from(left) < held {
                (to.chunk, to.in_chunk) = (first + left / many, left % many);
                to.now = (many, n);
                break;
            }
            left -= held as u32;
            to.chunk = end;
        }
        if to.in_chunk > 0 {
            let wide = self.chunks.each == 8;
            let e = self.chunks.get(file, room, to.chunk)?;
            to.at = if wide {
                u64::from(be32(e)) << 32 | u64::from(be32(&e[4..]))
            } else {
                be32(e).into()
            };
            to.at = to.at.checked_add(match self.size {
                0 => {
                    let mut sum = 0;
                    for n in sample - to.in_chunk..sample {
                        sum += u64::from(be32(self.sizes.get(file, room, n)?));
                    }
                    sum
                }
                n => u64::from(n) * u64::from(to.in_chunk),
            })?;
        }
        Some(to)
    }

    /// What [`Self::seek`] must agree with: every sample from the start,
    /// to the last for which `stay` says it is at or before the one looked
    /// for; the time there. `past` ends the walk.
    #[cfg(test)]
    fn walk(
        &mut self,
        file: &mut impl Source,
        room: &mut [u8],
        stream: Stream,
        stay: impl Fn(&Packet) -> bool,
        past: impl Fn(&Packet) -> bool,
    ) -> Option<i64> {
        self.rewind();
        let mut found = None;
        loop {
            let here = self.place;
            let Some(p) = self.take(file, room, stream) else {
                break;
            };
            if stay(&p) || found.is_none() {
                found = Some((here, p.time));
            }
            if past(&p) {
                break;
            }
        }
        let (place, time) = found?;
        self.place = place;
        Some(time)
    }

    /// Where the next sample is, and its size.
    fn peek(&mut self, file: &mut impl Source, room: &mut [u8]) -> Option<(u64, u32)> {
        if self.place.sample >= self.samples {
            return None;
        }
        if self.place.in_chunk == 0 {
            // The chunk's own place, and how many samples it has: the
            // last entry whose first chunk is this one or before.
            while let Some(e) = self.per_chunk.get(file, room, self.place.now.1) {
                if be32(e) > self.place.chunk + 1 {
                    break;
                }
                self.place.now = (be32(&e[4..]), self.place.now.1 + 1);
            }
            if self.place.now.0 == 0 {
                return None;
            }
            let wide = self.chunks.each == 8;
            let e = self.chunks.get(file, room, self.place.chunk)?;
            self.place.at = if wide {
                u64::from(be32(e)) << 32 | u64::from(be32(&e[4..]))
            } else {
                be32(e).into()
            };
        }
        let len = match self.size {
            0 => be32(self.sizes.get(file, room, self.place.sample)?),
            n => n,
        };
        Some((self.place.at, len))
    }

    fn take(&mut self, file: &mut impl Source, room: &mut [u8], stream: Stream) -> Option<Packet> {
        let (at, len) = self.peek(file, room)?;
        if at.checked_add(len.into())? > file.len() {
            self.samples = 0;
            return None;
        }
        let shift = if self.offsets.count == 0 {
            0
        } else {
            self.place.offset.step(&mut self.offsets, file, room)? as i32
        };
        let time = self.place.time.saturating_add_signed(shift.into());
        let key = if self.keys.count == 0 {
            true
        } else {
            let hit = self
                .keys
                .get(file, room, self.place.key)
                .is_some_and(|e| be32(e) == self.place.sample + 1);
            self.place.key += u32::from(hit);
            hit
        };
        self.place.time += u64::from(self.place.duration.step(&mut self.durations, file, room)?);
        self.place.sample += 1;
        self.place.at = at + u64::from(len);
        self.place.in_chunk += 1;
        if self.place.in_chunk >= self.place.now.0 {
            self.place.in_chunk = 0;
            self.place.chunk += 1;
        }
        Some(Packet {
            stream,
            at,
            len,
            time: self.time(time),
            key,
        })
    }
}

/// A box: its name, where its contents start and end.
fn inner(file: &mut impl Source, at: u64, end: u64) -> Option<([u8; 4], u64, u64)> {
    let mut h = [0; 16];
    if at + 8 > end || !file.read(at, &mut h[..8]) {
        return None;
    }
    let name = [h[4], h[5], h[6], h[7]];
    let (from, to) = match be32(&h) {
        0 => (at + 8, end),
        1 => {
            if !file.read(at + 8, &mut h[8..]) {
                return None;
            }
            let len = u64::from(be32(&h[8..])) << 32 | u64::from(be32(&h[12..]));
            (at + 16, at.checked_add(len)?)
        }
        n => (at + 8, at + u64::from(n)),
    };
    (from <= to && to <= end).then_some((name, from, to))
}

/// The length of a descriptor, in up to four bytes of seven bits.
fn descriptor(b: &[u8], at: &mut usize) -> Option<(u8, usize)> {
    let tag = *b.get(*at)?;
    *at += 1;
    let mut len = 0;
    for _ in 0..4 {
        let v = *b.get(*at)?;
        *at += 1;
        len = len << 7 | usize::from(v & 0x7F);
        if v & 0x80 == 0 {
            break;
        }
    }
    Some((tag, len))
}

fn signed_ticks(count: i64, rate: u32) -> i64 {
    let t = ticks(count.unsigned_abs(), 1, rate);
    if count < 0 { -t } else { t }
}

impl Clip<'_> {
    fn open_mp4(&mut self, file: &mut impl Source) -> Result<(), Error> {
        // The boxes that hold others, entered; a track's tables noted.
        let mut ends = [0u64; 8];
        let mut deep = 0;
        ends[0] = file.len();
        let mut at = 0;
        let mut track = Track::NONE;
        let mut coding = Coding::None;
        let mut kind = [0; 4];
        let mut tracks = [Track::NONE; 2];
        let (mut length, mut film_scale) = (0, 0);
        for _ in 0..4_096 {
            while deep > 0 && at >= ends[deep] {
                deep -= 1;
            }
            let Some((name, from, to)) = inner(file, at, ends[deep]) else {
                if deep == 0 {
                    break;
                }
                at = ends[deep];
                continue;
            };
            at = to;
            let mut b = [0; 24];
            let n = (to - from).min(24) as usize;
            if !matches!(&name, b"mdat" | b"free" | b"moov") && !file.read(from, &mut b[..n]) {
                return Err(Error::Read);
            }
            let table = |kept: u8, each: u8, head: u64| {
                let count = be32(&b[head as usize - 4..]);
                let most = to.saturating_sub(from + head) / u64::from(each);
                Table {
                    kept,
                    at: from + head,
                    count: count.min(most.min(u32::MAX.into()) as u32),
                    each,
                    ..Table::NONE
                }
            };
            match &name {
                b"moov" | b"mdia" | b"minf" | b"stbl" | b"trak" | b"edts" => {
                    if &name == b"trak" {
                        track = Track::NONE;
                        coding = Coding::None;
                        kind = [0; 4];
                        length = 0;
                    }
                    if deep + 1 < ends.len() {
                        deep += 1;
                        ends[deep] = to;
                        at = from;
                    }
                }
                b"mdhd" => {
                    let long = b[0] == 1;
                    let mut d = [0; 12];
                    if !file.read(from + if long { 20 } else { 12 }, &mut d) {
                        return Err(Error::Read);
                    }
                    track.scale = be32(&d);
                    let count = if long {
                        u64::from(be32(&d[4..])) << 32 | u64::from(be32(&d[8..]))
                    } else {
                        be32(&d[4..]).into()
                    };
                    length = ticks(count, 1, track.scale);
                }
                b"mvhd" => {
                    let at = from + if b[0] == 1 { 20 } else { 12 };
                    let mut d = [0; 4];
                    if !file.read(at, &mut d) {
                        return Err(Error::Read);
                    }
                    film_scale = be32(&d);
                }
                // Where the track really begins: an empty edit waits, the
                // first real one starts inside it (B pictures and AAC's
                // own run-in are stored before time 0). Left out, picture
                // and sound are frames apart.
                b"elst" => {
                    let long = b[0] == 1;
                    let each = if long { 20 } else { 12 };
                    for n in 0..u64::from(be32(&b[4..]).min(4)) {
                        let mut e = [0; 20];
                        let e = &mut e[..each];
                        let at = from + 8 + n * each as u64;
                        if at + each as u64 > to || !file.read(at, e) {
                            break;
                        }
                        let wide = |b: &[u8]| u64::from(be32(b)) << 32 | u64::from(be32(&b[4..]));
                        let (lasts, starts) = if long {
                            (wide(e), wide(&e[8..]) as i64)
                        } else {
                            (be32(e).into(), i64::from(be32(&e[4..]) as i32))
                        };
                        if starts >= 0 {
                            // A year, at most: past it the file is broken.
                            track.start = starts.min(1 << 48);
                            break;
                        }
                        track.delay = ticks(lasts.min(1 << 40), 1, film_scale);
                    }
                }
                b"hdlr" => kind.copy_from_slice(&b[8..12]),
                b"stts" => track.durations = table(0, 8, 8),
                b"ctts" => track.offsets = table(1, 8, 8),
                b"stss" => track.keys = table(2, 4, 8),
                b"stsc" => track.per_chunk = table(3, 12, 8),
                b"stco" => track.chunks = table(4, 4, 8),
                b"co64" => track.chunks = table(4, 8, 8),
                b"stsz" => {
                    track.sizes = table(5, 4, 12);
                    track.size = be32(&b[4..]);
                    track.samples = if track.size == 0 {
                        track.sizes.count
                    } else {
                        be32(&b[8..])
                    };
                }
                b"stsd" => coding = self.description(file, from + 8, to, &kind)?,
                _ => {}
            }
            // The track's last table read: kept, if it is the first of its
            // kind (the tables come in any order inside `stbl`).
            let done = deep > 0 && at >= ends[deep];
            if done && track.samples != 0 && track.chunks.count != 0 && track.scale != 0 {
                let which = match &kind {
                    b"vide" if self.video == Coding::None => {
                        self.video = coding;
                        self.length = length;
                        self.each = (length / i64::from(track.samples)).clamp(1, 10_000_000) as u32;
                        Some(0)
                    }
                    b"soun" if self.sound == Coding::None => {
                        self.sound = coding;
                        Some(1)
                    }
                    _ => None,
                };
                if let Some(which) = which {
                    tracks[which] = core::mem::replace(&mut track, Track::NONE);
                }
            }
        }
        if let Kind::Mp4(held, _) = &mut self.kind {
            *held = tracks;
        }
        Ok(())
    }

    /// A track's sample description: its coding, and its own set-up kept.
    fn description(
        &mut self,
        file: &mut impl Source,
        at: u64,
        end: u64,
        kind: &[u8; 4],
    ) -> Result<Coding, Error> {
        let Some((name, from, to)) = inner(file, at, end) else {
            return Err(Error::Broken);
        };
        let sound = kind == b"soun";
        let coding = match &name {
            b"mp4v" => Coding::Mpeg4,
            b"mp4a" => Coding::Aac,
            _ => return Ok(Coding::Other(name)),
        };
        if sound {
            let mut b = [0; 28];
            if !file.read(from, &mut b) {
                return Err(Error::Read);
            }
            self.channels = b[17];
            self.rate = be32(&b[24..]) >> 16;
        }
        // The `esds` box after the fixed part.
        let mut at = from + if sound { 28 } else { 78 };
        while let Some((name, from, to)) = inner(file, at, to) {
            at = to;
            if &name != b"esds" {
                continue;
            }
            let mut b = [0; 192];
            let n = (to - from).min(192) as usize;
            if !file.read(from, &mut b[..n]) {
                return Err(Error::Read);
            }
            let b = &b[..n];
            let mut at = 4;
            let mut object = 0;
            while let Some((tag, len)) = descriptor(b, &mut at) {
                match tag {
                    3 => at += 3,
                    4 => {
                        object = b.get(at).copied().unwrap_or(0);
                        at += 13;
                    }
                    5 => {
                        let out: &mut [u8] = if sound {
                            &mut self.sound_setup.0
                        } else {
                            &mut self.video_setup.0
                        };
                        let len = len.min(out.len()).min(n.saturating_sub(at));
                        out[..len].copy_from_slice(&b[at..at + len]);
                        if sound {
                            self.sound_setup.1 = len;
                        } else {
                            self.video_setup.1 = len;
                        }
                        break;
                    }
                    _ => at += len,
                }
            }
            // MP3 in MP4 has its own object numbers.
            if sound && matches!(object, 0x69 | 0x6B) {
                return Ok(Coding::Mp3);
            }
        }
        Ok(coding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file whose first bytes are given and the rest empty, counting
    /// what is read of it.
    struct File {
        head: Vec<u8>,
        len: u64,
        reads: u32,
        bytes: u64,
    }

    impl File {
        fn new(head: Vec<u8>, len: u64) -> Self {
            Self {
                len: len.max(head.len() as u64),
                head,
                reads: 0,
                bytes: 0,
            }
        }
        fn count(&mut self) -> (u32, u64) {
            (
                core::mem::take(&mut self.reads),
                core::mem::take(&mut self.bytes),
            )
        }
    }

    impl Source for File {
        fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
            if at + out.len() as u64 > self.len {
                return false;
            }
            self.reads += 1;
            self.bytes += out.len() as u64;
            for (k, b) in out.iter_mut().enumerate() {
                *b = self.head.get(at as usize + k).copied().unwrap_or(0);
            }
            true
        }
        fn len(&self) -> u64 {
            self.len
        }
    }

    fn random(seed: &mut u32) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed
    }

    /// Two hours at 24 a second.
    const LONG: u32 = 2 * 3_600 * 24;

    /// An AVI of `pictures` pictures, a key every 100 to 300, two sound
    /// packets after each; and each key's (picture, place, sound before).
    fn avi(pictures: u32) -> (File, Vec<(u32, u64, u64)>) {
        let chunk = |name: &[u8], body: &[u8]| {
            let mut b = name.to_vec();
            b.extend((body.len() as u32).to_le_bytes());
            b.extend(body);
            b
        };
        let list = |name: &[u8], body: &[u8]| chunk(b"LIST", &[name, body].concat());
        let stream = |kind: &[u8], scale: u32, rate: u32, strf: &[u8]| {
            let mut h = vec![0; 56];
            h[..4].copy_from_slice(kind);
            h[20..24].copy_from_slice(&scale.to_le_bytes());
            h[24..28].copy_from_slice(&rate.to_le_bytes());
            h[32..36].copy_from_slice(&pictures.to_le_bytes());
            list(
                b"strl",
                &[chunk(b"strh", &h), chunk(b"strf", strf)].concat(),
            )
        };
        let mut video = [0; 40];
        video[16..20].copy_from_slice(b"XVID");
        let mut sound = [0; 18];
        sound[0] = 0x55;
        sound[2] = 2;
        sound[4..8].copy_from_slice(&44_100u32.to_le_bytes());
        sound[8..12].copy_from_slice(&16_000u32.to_le_bytes());
        let head = [
            stream(b"vids", 1, 24, &video),
            stream(b"auds", 1, 16_000, &sound),
        ]
        .concat();
        let mut file = b"RIFF\0\0\0\0AVI ".to_vec();
        file.extend(list(b"hdrl", &head));
        let movi = file.len() + 8;
        let (mut body, mut index, mut keys) = (b"movi".to_vec(), Vec::new(), Vec::new());
        let (mut seed, mut next, mut heard) = (7, 0, 0u64);
        for n in 0..pictures {
            let key = n == next;
            if key {
                next += 100 + random(&mut seed) % 200;
                keys.push((n, (movi + body.len()) as u64, heard));
            }
            let mut put = |name: &[u8], flags: u32, len: usize| {
                index.extend(name);
                for v in [flags, body.len() as u32, len as u32] {
                    index.extend(v.to_le_bytes());
                }
                body.extend(chunk(name, &[0; 8][..len]));
            };
            put(b"00dc", if key { 0x10 } else { 0 }, 4);
            for _ in 0..2 {
                let len = 2 + 2 * (random(&mut seed) as usize % 3);
                put(b"01wb", 0x10, len);
                heard += len as u64;
            }
        }
        file.extend(chunk(b"LIST", &body));
        file.extend(chunk(b"idx1", &index));
        (File::new(file, 0), keys)
    }

    #[test]
    fn a_long_avi_seeks_right_and_reads_little() {
        let (mut file, keys) = avi(LONG);
        let whole = u64::from(LONG) * 3 * 16;
        for surveyed in [false, true] {
            let mut room = vec![0; ROOM];
            let mut clip = Clip::open(&mut file, &mut room).unwrap();
            if surveyed {
                file.count();
                let mut calls = 0;
                while clip.survey(&mut file) {
                    calls += 1;
                }
                let (_, bytes) = file.count();
                assert!(
                    calls > 1_000 && bytes <= whole,
                    "{calls} calls, {bytes} bytes"
                );
            }
            let mut seed = 99;
            for round in 0..300 {
                // The end first: nothing is known on the way yet.
                let picture = match round {
                    0 => LONG - 1,
                    _ => random(&mut seed) % LONG,
                };
                let to = ticks(picture.into(), 1, 24);
                // A key stored a few pictures late could be the wrong one.
                let last = picture.saturating_sub(STORED_EARLY as u32);
                let want = keys[keys.partition_point(|k| k.0 <= last) - 1];
                file.count();
                let got = clip.seek(&mut file, to + 20);
                let (reads, bytes) = file.count();
                assert_eq!(got, Some(ticks(want.0.into(), 1, 24)), "to {picture}");
                let p = clip.next(&mut file).unwrap();
                assert_eq!((p.stream, p.at), (Stream::Video, want.1 + 8));
                let s = clip.next(&mut file).unwrap();
                assert_eq!(s.time, ticks(want.2, 1, 16_000), "the sound at {picture}");
                if round > 0 || surveyed {
                    assert!(
                        reads <= 24 && bytes <= whole / 40,
                        "{reads} reads, {bytes} bytes of {whole}"
                    );
                }
            }
        }
    }

    /// An MP4's boxes for a film of `pictures` pictures in runs as `seed`
    /// says, B pictures or not, its sound beside it or all after it.
    fn mp4(pictures: u32, mut seed: u32, b: bool, apart: bool) -> File {
        fn boxed(name: &[u8], body: &[u8]) -> Vec<u8> {
            let mut b = (body.len() as u32 + 8).to_be_bytes().to_vec();
            b.extend(name);
            b.extend(body);
            b
        }
        fn table(name: &[u8], each: usize, words: &[u32]) -> Vec<u8> {
            let mut b = vec![0; 4];
            b.extend((words.len() as u32 / each as u32).to_be_bytes());
            b.extend(words.iter().flat_map(|w| w.to_be_bytes()));
            boxed(name, &b)
        }
        // Chunks of about half a second each, by turns.
        let sounds = (u64::from(pictures) * 43 / 24) as u32;
        let (mut at, mut left, mut offs) = (4_000_000u32, [pictures, sounds], [vec![], vec![]]);
        let mut runs: [Vec<u32>; 2] = [vec![], vec![]];
        let mut sizes: [Vec<u32>; 2] = [vec![], vec![]];
        let turns: Vec<usize> = if apart {
            [vec![0; pictures as usize], vec![1; sounds as usize]].concat()
        } else {
            (0..pictures as usize).flat_map(|_| [0, 1]).collect()
        };
        for k in turns {
            let n = ([12, 21][k] + random(&mut seed) % 2).min(left[k]);
            if n == 0 {
                continue;
            }
            left[k] -= n;
            offs[k].push(at);
            if runs[k].len() < 3 || runs[k][runs[k].len() - 2] != n {
                runs[k].extend([offs[k].len() as u32, n, 1]);
            }
            for _ in 0..n {
                sizes[k].push(20 + random(&mut seed) % 90);
                at += sizes[k][sizes[k].len() - 1];
            }
        }
        let mut keys = vec![1];
        while let Some(&k) = keys.last().filter(|&&k| k + 300 < pictures) {
            keys.push(k + 100 + random(&mut seed) % 200);
        }
        let mut shifts = Vec::new();
        for n in 0..pictures {
            // I or P two pictures late, the B pictures between them.
            shifts.extend([1, [3_000, 1_000, 1_000][n as usize % 3]]);
        }
        let head = |scale: u32| {
            let mut b = [0; 24];
            b[12..16].copy_from_slice(&scale.to_be_bytes());
            boxed(b"mdhd", &b)
        };
        let track = |k: usize| {
            let coding = [&b"mp4v"[..], b"mp4a"][k];
            let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
            stsd.extend(boxed(coding, &[0; 90]));
            let mut sized = vec![0; 8];
            sized.extend((sizes[k].len() as u32).to_be_bytes());
            sized.extend(sizes[k].iter().flat_map(|w| w.to_be_bytes()));
            let half = pictures / 2;
            let mut stbl = vec![
                boxed(b"stsd", &stsd),
                match k {
                    // Uneven times, as a capture's.
                    0 => table(
                        b"stts",
                        2,
                        &[half, 1_000, 5, 1_700, pictures - half - 5, 1_001],
                    ),
                    _ => table(b"stts", 2, &[sounds, 1_024]),
                },
                table(b"stsc", 3, &runs[k]),
                table(b"stco", 1, &offs[k]),
                boxed(b"stsz", &sized),
            ];
            if k == 0 {
                stbl.push(table(b"stss", 1, &keys));
                if b {
                    stbl.push(table(b"ctts", 2, &shifts));
                }
            }
            let mut hdlr = [0; 24];
            hdlr[8..12].copy_from_slice([b"vide", b"soun"][k]);
            let minf = boxed(b"minf", &boxed(b"stbl", &stbl.concat()));
            let mdia = [head([24_000, 44_100][k]), boxed(b"hdlr", &hdlr), minf].concat();
            boxed(b"trak", &boxed(b"mdia", &mdia))
        };
        let mut file = boxed(b"ftyp", b"isom");
        file.extend(boxed(b"moov", &[track(0), track(1)].concat()));
        assert!(file.len() < 4_000_000);
        File::new(file, at.into())
    }

    fn both<'c>(clip: &'c mut Clip<'_>) -> (&'c mut [Track; 2], [&'c mut [u8]; 2]) {
        match &mut clip.kind {
            Kind::Mp4(t, room) => (t, halves(room)),
            Kind::Avi(..) => panic!("an MP4"),
        }
    }

    /// Both streams' next packets, to the places' own ends.
    fn ahead(clip: &mut Clip<'_>, file: &mut File) -> Vec<Packet> {
        (0..90).map_while(|_| clip.next(file)).collect()
    }

    #[test]
    fn an_mp4_seeks_where_every_sample_from_the_start_leads() {
        for (seed, b) in [(3, false), (4, true), (5, true)] {
            let pictures = 2_000;
            let mut file = mp4(pictures, seed, b, false);
            let mut rooms = [vec![0; ROOM], vec![0; ROOM]];
            let [r0, r1] = &mut rooms;
            let mut clip = Clip::open(&mut file, r0).unwrap();
            let mut slow = Clip::open(&mut file, r1).unwrap();
            let mut seed = 1_234;
            for round in 0..400i64 {
                // Every way round, past both ends too.
                let time = match round {
                    0 => -5,
                    1 => 1 << 40,
                    _ => i64::from(random(&mut seed) % 86_000_000),
                };
                let got = clip.seek(&mut file, time);
                let (tracks, [ra, rb]) = both(&mut slow);
                let to = tracks[0].walk(
                    &mut file,
                    ra,
                    Stream::Video,
                    |p| p.key && p.time <= time,
                    |p| p.time > time + 1_000_000,
                );
                let sound = to.and_then(|to| {
                    tracks[1].walk(
                        &mut file,
                        rb,
                        Stream::Sound,
                        |p| p.time <= to,
                        |p| p.time > to,
                    )
                });
                assert_eq!(got, to, "{time}");
                assert!(sound.is_some());
                assert_eq!(
                    ahead(&mut clip, &mut file),
                    ahead(&mut slow, &mut file),
                    "after {time}"
                );
            }
        }
    }

    #[test]
    fn a_long_mp4_seeks_with_few_reads() {
        for b in [false, true] {
            let mut file = mp4(LONG, 11, b, false);
            let mut room = vec![0; ROOM];
            let mut clip = Clip::open(&mut file, &mut room).unwrap();
            file.count();
            clip.seek(&mut file, 7_100_000_000).unwrap();
            let (reads, bytes) = file.count();
            let shifts = if b { u64::from(LONG) * 8 } else { 0 };
            assert!(
                bytes <= 200_000 + shifts,
                "B {b}: {reads} reads, {bytes} bytes"
            );
        }
    }

    #[test]
    fn a_file_cut_short_seeks_into_what_there_is() {
        let mut file = mp4(5_000, 8, true, false);
        file.len = 4_000_000 + (file.len - 4_000_000) / 3;
        let mut room = vec![0; ROOM];
        let mut clip = Clip::open(&mut file, &mut room).unwrap();
        let to = clip.seek(&mut file, 200_000_000).unwrap();
        assert!((20_000_000..75_000_000).contains(&to), "{to}");
        assert!(clip.next(&mut file).is_some());
    }

    #[test]
    fn streams_far_apart_come_out_together() {
        let mut file = mp4(3_000, 9, false, true);
        let mut room = vec![0; ROOM];
        let mut clip = Clip::open(&mut file, &mut room).unwrap();
        for from in [None, Some(60_000_000)] {
            if let Some(t) = from {
                clip.seek(&mut file, t).unwrap();
            }
            let mut last = [None; 2];
            for _ in 0..2_000 {
                let p = clip.next(&mut file).unwrap();
                last[p.stream as usize] = Some(p.time);
                if let [Some(v), Some(s)] = last {
                    assert!((v - s).abs() < APART + 200_000, "{v} and {s}");
                }
            }
            assert!(last.iter().all(Option::is_some));
        }
    }
}
