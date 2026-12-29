//! MPEG program streams (`.mpg`, `.vob`): MPEG-1's and MPEG-2's system
//! layer, from ITU-T H.222.0.
//!
//! **What others do.** FFmpeg reads the whole file's packs to know its
//! length and builds an index as it plays. **Here** nothing is kept: the
//! packs carry times, so the length is read near the file's end, and a
//! place sought is found by halving the file, some twenty small reads, then
//! read on to its key picture.
//!
//! A picture's time is the one it is *decoded* at, one picture on where the
//! film has B pictures: given out smallest first (`crate::play`) those are
//! the times the file shows its pictures at, and a picture that says none is
//! simply one later than the last.

use super::{Coding, Packet, Source, Stream};

mod transport;
pub(super) use transport::Packets;

/// One piece as the file has it.
pub(super) struct Piece {
    /// The stream's number: its own, or a private one's with its kind.
    pub id: u8,
    /// Where its own header starts: what a read is taken up again from.
    pub head: u64,
    /// Its stream's bytes.
    pub at: u64,
    pub len: u32,
    /// Its time in microseconds, not yet from the film's start.
    pub time: Option<i64>,
    /// Shown later than it is decoded: the film has B pictures.
    pub early: bool,
}

pub(super) struct Program {
    pub next: u64,
    pub end: u64,
    pub video: Option<u8>,
    pub sound: Option<u8>,
    /// The first time met.
    pub start: i64,
    /// Where a film that was cut out of a longer one has its first key
    /// picture.
    pub first: u64,
    /// Its packets, where it is a transport stream.
    pub packets: Packets,
    /// Something of it was scrambled.
    pub locked: bool,
    pub each: u32,
    /// From a picture's time in the file to ours ([`Self::each`] or 0).
    pub delay: i64,
    /// Sound bytes a second.
    pub byte_rate: u32,
    /// The time of the next sound byte.
    pub heard: i64,
}

/// How far on a lost place is looked for: a pack is 2 KB on discs, and one
/// of 64 KB is the most there is.
const LOST: u64 = 256 * 1024;

impl Program {
    pub const NONE: Self = Self {
        next: 0,
        end: 0,
        video: None,
        sound: None,
        start: i64::MAX,
        first: 0,
        packets: Packets::NONE,
        locked: false,
        each: 0,
        delay: 0,
        byte_rate: 0,
        heard: 0,
    };

    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn go(&mut self, at: u64) {
        (self.next, self.heard) = (at, 0);
    }

    /// A time in the file from the film's start. The file's clock starts
    /// again after 26.5 hours, which a recording can fall across.
    #[cfg_attr(target_os = "none", optimize(size))]
    const fn since(&self, t: i64) -> i64 {
        const AGAIN: i64 = (1 << 33) * 100 / 9;
        let d = t.saturating_sub(self.start);
        if d < -AGAIN / 2 { d + AGAIN } else { d }
    }

    /// The next start code at or after `at` that begins a pack or a piece.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn resume(&self, file: &mut impl Source, mut at: u64) -> Option<u64> {
        let last = at.saturating_add(LOST).min(self.end);
        let mut b = [0; 256];
        while at + 4 <= last {
            let n = (last - at).min(b.len() as u64) as usize;
            if !file.read(at, &mut b[..n]) {
                return None;
            }
            let found = b[..n]
                .windows(4)
                .position(|w| w[..3] == [0, 0, 1] && w[3] >= 0xBA);
            if let Some(k) = found {
                return Some(at + k as u64);
            }
            at += n as u64 - 3;
        }
        None
    }

    /// The next piece of any stream of sound or pictures.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn step(&mut self, file: &mut impl Source) -> Option<Piece> {
        if self.packets.any() {
            return self.step_packets(file);
        }
        // Every turn moves on by 4 bytes or more; most by 2 KB.
        loop {
            let at = self.next;
            let mut h = [0; 14];
            let n = self.end.saturating_sub(at).min(14) as usize;
            if n < 6 || !file.read(at, &mut h[..n]) {
                return None;
            }
            if h[..3] != [0, 0, 1] || h[3] < 0xB9 {
                self.next = self.resume(file, at + 1)?;
                continue;
            }
            match h[3] {
                // The stream's end code; another may follow it.
                0xB9 => self.next = at + 4,
                0xBA => {
                    self.next = at
                        + if h[4] >> 6 == 1 {
                            14 + u64::from(h[13] & 7)
                        } else {
                            12
                        };
                }
                id => {
                    let len = u32::from(h[4]) << 8 | u32::from(h[5]);
                    self.next = at + 6 + u64::from(len);
                    if matches!(id, 0xBD | 0xC0..=0xEF)
                        && self.next <= self.end
                        && let Some(p) = piece(file, id, at + 6, len, &mut self.locked)
                    {
                        return Some(p);
                    }
                }
            }
        }
    }

    /// The next piece of the film's two streams.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn next(&mut self, file: &mut impl Source) -> Option<Packet> {
        loop {
            let p = self.step(file)?;
            let time = p.time.map(|t| self.since(t));
            if Some(p.id) == self.video {
                let time = time.map(|t| t + self.delay);
                return Some(Packet {
                    stream: Stream::Video,
                    at: p.at,
                    len: p.len,
                    time: time.unwrap_or(Packet::NO_TIME),
                    key: false,
                    of: (0, 0),
                    lead: 0,
                });
            }
            if Some(p.id) == self.sound {
                let time = time.unwrap_or(self.heard);
                self.heard = time.saturating_add(super::ticks(p.len.into(), 1, self.byte_rate));
                return Some(Packet {
                    stream: Stream::Sound,
                    at: p.at,
                    len: p.len,
                    time,
                    key: false,
                    of: (0, 0),
                    lead: 0,
                });
            }
        }
    }

    /// The first time a picture's piece has from `at` on, from the film's
    /// start.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn time_at(&mut self, file: &mut impl Source, at: u64) -> Option<i64> {
        self.next = at;
        // (a few pictures of any size: 1 MB of packets)
        for _ in 0..if self.packets.any() { 6000 } else { 512 } {
            let p = self.step(file)?;
            if Some(p.id) == self.video
                && let Some(t) = p.time
            {
                return Some(self.since(t) + self.delay);
            }
        }
        None
    }

    /// The last time in the file.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn last(&mut self, file: &mut impl Source) -> Option<i64> {
        self.video?;
        let mut back = 128 * 1024;
        loop {
            self.next = self.end.saturating_sub(back);
            let mut last = None;
            while let Some(p) = self.step(file) {
                if Some(p.id) == self.video
                    && let Some(t) = p.time
                {
                    last = Some(self.since(t) + self.delay);
                }
            }
            if last.is_some() || back >= self.end || back > 4 << 20 {
                return last;
            }
            back *= 4;
        }
    }

    /// To the last key picture at or before `time`: its time.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn seek(&mut self, file: &mut impl Source, time: i64, length: i64) -> Option<i64> {
        let was = (self.next, self.heard);
        // A key picture may be shown after B pictures that need the one
        // before it: the key wanted is that much sooner, as in an AVI.
        let time = time - super::STORED_EARLY * i64::from(self.each);
        // A key picture is half a second apart on discs; a file may have
        // them ten and more apart.
        let mut back = 1_000_000;
        loop {
            let from = time.min(length).saturating_sub(back);
            let at = if from <= 0 {
                self.first
            } else {
                self.place(file, from)
            };
            if let Some((at, t)) = self.key(file, at, time) {
                self.go(at);
                return Some(t);
            }
            if at <= self.first {
                // Before the first that is sure: from the start.
                let Some(first) = self.time_at(file, self.first) else {
                    (self.next, self.heard) = was;
                    return None;
                };
                self.go(self.first);
                return Some(first);
            }
            back *= 4;
        }
    }

    /// A place whose pictures are at or before `time`, near it.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn place(&mut self, file: &mut impl Source, time: i64) -> u64 {
        let (mut low, mut high) = (0, self.end);
        while high - low > 64 * 1024 {
            let half = low + (high - low) / 2;
            match self.time_at(file, half) {
                Some(t) if t <= time => low = half,
                _ => high = half,
            }
        }
        low
    }

    /// The last piece from `at` on in which a key picture starts, not after
    /// `time`, and the picture's time. A picture is keyed by its sequence
    /// header, or its own that says it needs none.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn key(&mut self, file: &mut impl Source, at: u64, time: i64) -> Option<(u64, i64)> {
        self.next = at;
        let mut found = None;
        // As in the ring: a picture with no time is one after the last.
        let mut then: Option<i64> = None;
        let mut b = [0; 512];
        // Whether the picture whose header comes next has begun, maybe in
        // the piece before.
        let (mut begun, mut keyed) = (false, false);
        loop {
            let Some(p) = self.step(file) else {
                return found;
            };
            if Some(p.id) != self.video {
                continue;
            }
            let mut own = p.time.map(|t| self.since(t) + self.delay);
            let mut done = 0;
            while done < p.len {
                let n = (p.len - done).min(b.len() as u32) as usize;
                if !file.read(p.at + u64::from(done), &mut b[..n]) {
                    return found;
                }
                for w in b[..n].windows(6) {
                    if w[..3] != [0, 0, 1] || !matches!(w[3], 0 | 0xB3 | 0xB8) {
                        continue;
                    }
                    if !begun {
                        then = own.take().or(then.map(|t| t + i64::from(self.each)));
                        begun = true;
                        keyed = false;
                    }
                    if w[3] == 0 {
                        keyed |= w[5] >> 3 & 7 == 1;
                        begun = false;
                    } else {
                        keyed |= w[3] == 0xB3;
                    }
                    if let Some(t) = then {
                        if t > time {
                            return found;
                        }
                        if keyed {
                            found = Some((p.head, t));
                        }
                    }
                }
                if n < b.len() {
                    break;
                }
                // A header across two reads is seen by the next.
                done += n as u32 - 5;
            }
        }
    }
}

/// What a piece's own header says, `len` bytes from `at` on.
#[cfg_attr(target_os = "none", optimize(size))]
fn piece(file: &mut impl Source, id: u8, at: u64, len: u32, locked: &mut bool) -> Option<Piece> {
    let mut h = [0; 32];
    let n = (len as usize).min(h.len());
    if !file.read(at, &mut h[..n]) {
        return None;
    }
    let h = &h[..n];
    let time = |b: &[u8]| {
        let &[a, b, c, d, e] = b.get(..5)?.as_array()?;
        let t = i64::from(a >> 1 & 7) << 30
            | i64::from(b) << 22
            | i64::from(c >> 1) << 15
            | i64::from(d) << 7
            | i64::from(e >> 1);
        Some(t * 100 / 9)
    };
    // (its own time, the one it is decoded at), and where its bytes start
    let (shown, decoded, from) = if h.first()? >> 6 == 2 {
        // MPEG-2's. Scrambled: nothing of it can be read.
        if h[0] & 0x30 != 0 {
            *locked = true;
            return None;
        }
        let flags = h.get(1)? >> 6;
        (
            (flags & 2 != 0).then(|| time(&h[3..])).flatten(),
            (flags == 3).then(|| time(h.get(8..)?)).flatten(),
            3 + usize::from(*h.get(2)?),
        )
    } else {
        // MPEG-1's: filling, a buffer's size, then the times.
        let mut k = h.iter().take_while(|&&b| b == 0xFF).count();
        if h.get(k)? >> 6 == 1 {
            k += 2;
        }
        match h.get(k)? >> 4 {
            2 => (time(&h[k..]), None, k + 5),
            3 => (time(&h[k..]), h.get(k + 5..).and_then(time), k + 10),
            _ => (None, None, k + 1),
        }
    };
    let (mut id, mut from) = (id, from as u32);
    if id == 0xBD {
        // A disc's private stream: its first byte says whose it is, and
        // AC-3 has three more before its frames.
        let kind = *h.get(from as usize)?;
        if !(0x80..=0x87).contains(&kind) {
            return None;
        }
        (id, from) = (kind, from + 4);
    }
    if from > len {
        return None;
    }
    let video = id >= 0xE0;
    Some(Piece {
        id,
        head: at - 6,
        at: at + u64::from(from),
        len: len - from,
        time: if video { decoded.or(shown) } else { shown },
        early: decoded.is_some(),
    })
}

/// A sequence header's width and a picture's microseconds.
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn sequence(b: &[u8]) -> Option<(u32, u32)> {
    let at = b.windows(8).position(|w| w[..4] == [0, 0, 1, 0xB3])?;
    let h = &b[at + 4..];
    let each = match h[3] & 15 {
        1 => 41_708,
        2 => 41_667,
        3 => 40_000,
        4 => 33_367,
        5 => 33_333,
        6 => 20_000,
        7 => 16_683,
        8 => 16_667,
        _ => return None,
    };
    Some((u32::from(h[0]) << 4 | u32::from(h[1] >> 4), each))
}

/// A sound stream by its first frame: its coding, samples a second,
/// channels, bytes a second.
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn sound(id: u8, b: &[u8]) -> Option<(Coding, u32, u8, u32)> {
    if let 0x80..=0x87 = id {
        // (a piece that starts inside a frame longer than itself has no
        // header: a disc's are all at 48 kHz, its usual rate 448)
        return Some(
            (0..b.len())
                .find_map(|k| rp_ac3::Header::parse(&b[k..]))
                .map_or((Coding::Ac3, 48_000, 2, 56_000), |h| {
                    (Coding::Ac3, h.rate, h.channels as u8, h.bitrate / 8)
                }),
        );
    }
    let at = b.windows(2).position(|w| w[0] == 0xFF && w[1] >> 5 == 7)?;
    let h = b.get(at..at + 4)?;
    if let Some(m) = rp_mp3::Header::parse([h[0], h[1], h[2], h[3]]) {
        let bytes = m.len() as u32 * m.rate / m.samples().max(1) as u32;
        let channels = if h[3] >> 6 == 3 { 1 } else { 2 };
        return Some((Coding::Mp3, m.rate, channels, bytes));
    }
    // Layer II, not decoded yet.
    const RATES: [u32; 16] = [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 0,
    ];
    if h[1] >> 1 & 15 != 0b1110 {
        return None;
    }
    let rate = [44_100, 48_000, 32_000]
        .get(usize::from(h[2] >> 2 & 3))
        .copied()?;
    let channels = if h[3] >> 6 == 3 { 1 } else { 2 };
    let kilobits = RATES[usize::from(h[2] >> 4)];
    (kilobits != 0).then_some((Coding::Mp2, rate, channels, kilobits * 125))
}
