//! AVI and MP4 files as packets in the file's own order.
//!
//! **What others do.** FFmpeg and the desktop players load an MP4's whole
//! sample tables (a two-hour film's are over a megabyte) and an AVI's
//! index before the first picture. **Here** a table is a window of 512
//! bytes that moves forward with the film, each part read once, and an AVI
//! is read by its own chunks with no index at all, so a file cut short or
//! with a broken index still plays, and opening any file costs the card a
//! few reads.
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
}

/// The most bytes of a stream's own description kept.
const SETUP: usize = 128;

/// A film's file, opened.
pub struct Clip {
    kind: Kind,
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
enum Kind {
    Avi(Avi),
    Mp4([Track; 2]),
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
    (count as u128 * u128::from(scale) * 1_000_000 / u128::from(rate.max(1))) as i64
}

impl Clip {
    /// Reads what the file says of itself.
    pub fn open(file: &mut impl Source) -> Result<Self, Error> {
        let mut head = [0; 12];
        if !file.read(0, &mut head) {
            return Err(Error::Read);
        }
        let mut clip = Self {
            kind: Kind::Mp4([Track::NONE; 2]),
            video: Coding::None,
            sound: Coding::None,
            rate: 0,
            channels: 0,
            length: 0,
            each: 0,
            video_setup: ([0; SETUP], 0),
            sound_setup: ([0; 32], 0),
        };
        if &head[..4] == b"RIFF" && &head[8..] == b"AVI " {
            clip.open_avi(file)?;
        } else if &head[4..8] == b"ftyp" {
            clip.open_mp4(file)?;
        } else {
            return Err(Error::Kind);
        }
        if clip.video == Coding::None {
            return Err(Error::NoVideo);
        }
        Ok(clip)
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

    /// The next packet of either stream, in the file's order.
    pub fn next(&mut self, file: &mut impl Source) -> Option<Packet> {
        match &mut self.kind {
            Kind::Avi(avi) => avi.next(file),
            Kind::Mp4(tracks) => {
                let at = |t: &mut Track, file: &mut _| t.peek(file).map(|p| p.0);
                let (video, sound) = tracks.split_at_mut(1);
                let which = match (at(&mut video[0], file), at(&mut sound[0], file)) {
                    (Some(v), Some(s)) => usize::from(s < v),
                    (Some(_), None) => 0,
                    (None, Some(_)) => 1,
                    (None, None) => return None,
                };
                let stream = [Stream::Video, Stream::Sound][which];
                tracks[which].take(file, stream)
            }
        }
    }

    /// Back to the start.
    pub fn rewind(&mut self) {
        match &mut self.kind {
            Kind::Avi(a) => {
                a.next = a.first;
                a.pictures = 0;
                a.sound_bytes = 0;
            }
            Kind::Mp4(tracks) => tracks.iter_mut().for_each(Track::rewind),
        }
    }

    // ------------------------------------------------------------- AVI

    fn open_avi(&mut self, file: &mut impl Source) -> Result<(), Error> {
        let mut avi = Avi {
            first: 0,
            next: 0,
            end: file.len(),
            streams: [None; 2],
            video: (1, 25),
            pictures: 0,
            sound_bytes: 0,
            byte_rate: 0,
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
        self.kind = Kind::Avi(avi);
        Ok(())
    }
}

impl Avi {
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

// ----------------------------------------------------------------- MP4

/// Bytes of a table read at a time.
const WINDOW: usize = 512;

/// One of an MP4's sample tables: entries of `each` bytes, a window of
/// them in memory.
struct Table {
    at: u64,
    count: u32,
    each: u8,
    from: u32,
    held: u32,
    window: [u8; WINDOW],
}

impl Table {
    const NONE: Self = Self {
        at: 0,
        count: 0,
        each: 4,
        from: 0,
        held: 0,
        window: [0; WINDOW],
    };

    /// Entry `n`'s bytes.
    fn get(&mut self, file: &mut impl Source, n: u32) -> Option<&[u8]> {
        if n >= self.count {
            return None;
        }
        if n < self.from || n >= self.from + self.held {
            let many = (WINDOW as u32 / u32::from(self.each)).min(self.count - n);
            let bytes = many as usize * usize::from(self.each);
            self.held = 0;
            if !file.read(
                self.at + u64::from(n) * u64::from(self.each),
                &mut self.window[..bytes],
            ) {
                return None;
            }
            (self.from, self.held) = (n, many);
        }
        let at = (n - self.from) as usize * usize::from(self.each);
        self.window.get(at..at + usize::from(self.each))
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
    fn step(&mut self, table: &mut Table, file: &mut impl Source) -> Option<u32> {
        while self.left == 0 {
            let e = table.get(file, self.entry)?;
            (self.left, self.value) = (be32(e), be32(&e[4..]));
            self.entry += 1;
        }
        self.left -= 1;
        Some(self.value)
    }
}

/// One stream's tables and the place in them.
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
    // The place.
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
    };

    fn rewind(&mut self) {
        self.sample = 0;
        self.chunk = 0;
        self.in_chunk = 0;
        self.now = (0, 0);
        self.time = 0;
        self.duration = Run::default();
        self.offset = Run::default();
        self.key = 0;
    }

    /// Where the next sample is, and its size.
    fn peek(&mut self, file: &mut impl Source) -> Option<(u64, u32)> {
        if self.sample >= self.samples {
            return None;
        }
        if self.in_chunk == 0 {
            // The chunk's own place, and how many samples it has: the
            // last entry whose first chunk is this one or before.
            while let Some(e) = self.per_chunk.get(file, self.now.1) {
                if be32(e) > self.chunk + 1 {
                    break;
                }
                self.now = (be32(&e[4..]), self.now.1 + 1);
            }
            if self.now.0 == 0 {
                return None;
            }
            let wide = self.chunks.each == 8;
            let e = self.chunks.get(file, self.chunk)?;
            self.at = if wide {
                u64::from(be32(e)) << 32 | u64::from(be32(&e[4..]))
            } else {
                be32(e).into()
            };
        }
        let len = match self.size {
            0 => be32(self.sizes.get(file, self.sample)?),
            n => n,
        };
        Some((self.at, len))
    }

    fn take(&mut self, file: &mut impl Source, stream: Stream) -> Option<Packet> {
        let (at, len) = self.peek(file)?;
        if at.checked_add(len.into())? > file.len() {
            self.samples = 0;
            return None;
        }
        let shift = if self.offsets.count == 0 {
            0
        } else {
            self.offset.step(&mut self.offsets, file)? as i32
        };
        let time = self.time.saturating_add_signed(shift.into());
        let key = if self.keys.count == 0 {
            true
        } else {
            let hit = self
                .keys
                .get(file, self.key)
                .is_some_and(|e| be32(e) == self.sample + 1);
            self.key += u32::from(hit);
            hit
        };
        self.time += u64::from(self.duration.step(&mut self.durations, file)?);
        self.sample += 1;
        self.at = at + u64::from(len);
        self.in_chunk += 1;
        if self.in_chunk >= self.now.0 {
            self.in_chunk = 0;
            self.chunk += 1;
        }
        Some(Packet {
            stream,
            at,
            len,
            time: ticks(time, 1, self.scale),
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

impl Clip {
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
        let mut length = 0;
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
            let table = |each: u8, head: u64| {
                let count = be32(&b[head as usize - 4..]);
                let most = to.saturating_sub(from + head) / u64::from(each);
                Table {
                    at: from + head,
                    count: count.min(most.min(u32::MAX.into()) as u32),
                    each,
                    ..Table::NONE
                }
            };
            match &name {
                b"moov" | b"mdia" | b"minf" | b"stbl" | b"trak" => {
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
                b"hdlr" => kind.copy_from_slice(&b[8..12]),
                b"stts" => track.durations = table(8, 8),
                b"ctts" => track.offsets = table(8, 8),
                b"stss" => track.keys = table(4, 8),
                b"stsc" => track.per_chunk = table(12, 8),
                b"stco" => track.chunks = table(4, 8),
                b"co64" => track.chunks = table(8, 8),
                b"stsz" => {
                    track.sizes = table(4, 12);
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
        self.kind = Kind::Mp4(tracks);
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
