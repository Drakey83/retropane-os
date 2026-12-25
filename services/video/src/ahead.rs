//! The film's bytes read ahead of the picture and the sound.
//!
//! Two parts: [`Near`], one window over the file, so a container's small
//! headers cost the card one read a window; and [`Ahead`], one ring of
//! whole packets for both streams, in the file's order, each read once
//! straight into its place and parsed there.

use crate::clip::{Clip, Packet, Source, Stream};

/// A [`Source`] through a window: small reads are answered from it, a
/// read as big as the window goes to the file itself.
pub struct Near<'a, S> {
    file: S,
    window: &'a mut [u8],
    at: u64,
    held: usize,
    /// Reads the file itself was asked for.
    pub reads: u32,
}

impl<'a, S: Source> Near<'a, S> {
    /// `file` through `window` (a card's cluster or more is best).
    pub fn new(file: S, window: &'a mut [u8]) -> Self {
        Self {
            file,
            window,
            at: 0,
            held: 0,
            reads: 0,
        }
    }
}

impl<'a, S> Near<'a, S> {
    /// The window it was lent, back.
    #[must_use]
    pub fn release(self) -> &'a mut [u8] {
        self.window
    }
}

impl<S: Source> Source for Near<'_, S> {
    fn read(&mut self, mut at: u64, mut out: &mut [u8]) -> bool {
        if at
            .checked_add(out.len() as u64)
            .is_none_or(|end| end > self.file.len())
        {
            return false;
        }
        while !out.is_empty() {
            let skip = at.wrapping_sub(self.at);
            if at >= self.at && skip < self.held as u64 {
                let have = &self.window[skip as usize..self.held];
                let n = have.len().min(out.len());
                let (now, rest) = out.split_at_mut(n);
                now.copy_from_slice(&have[..n]);
                out = rest;
                at += n as u64;
                continue;
            }
            self.reads += 1;
            if out.len() >= self.window.len() {
                return self.file.read(at, out);
            }
            // On a 512-byte sector, so the card's reads stay whole.
            let from = at & !511;
            let n = (self.file.len() - from).min(self.window.len() as u64) as usize;
            self.held = 0;
            if !self.file.read(from, &mut self.window[..n]) {
                return false;
            }
            (self.at, self.held) = (from, n);
        }
        true
    }
    fn len(&self) -> u64 {
        self.file.len()
    }
}

/// Packets held at most: both streams' for 8 seconds of a film.
const PACKETS: usize = 512;
/// Bytes of the ring for each packet its list has room for.
const PER_PACKET: usize = 256;

/// What the ring keeps of a packet, in [`Slot`]'s 16 bytes.
#[derive(Clone, Copy)]
struct Held {
    stream: Stream,
    at: u32,
    len: u32,
    time: i64,
    done: bool,
}

/// A [`Held`] as bytes. The list lies in the memory lent for the ring, so
/// a player is a small value: with the list in it, it was 16 KB, as much
/// as an image's whole stack.
type Slot = [u8; 16];

impl Held {
    fn pack(self) -> Slot {
        let len = self.len | (self.stream as u32) << 30 | u32::from(self.done) << 31;
        let mut b = [0; 16];
        b[..4].copy_from_slice(&self.at.to_le_bytes());
        b[4..8].copy_from_slice(&len.to_le_bytes());
        b[8..].copy_from_slice(&self.time.to_le_bytes());
        b
    }
    fn unpack(b: &Slot) -> Self {
        let [a0, a1, a2, a3, l0, l1, l2, l3, time @ ..] = *b;
        let len = u32::from_le_bytes([l0, l1, l2, l3]);
        Self {
            stream: if len >> 30 & 1 == 0 {
                Stream::Video
            } else {
                Stream::Sound
            },
            at: u32::from_le_bytes([a0, a1, a2, a3]),
            len: len & 0x3FFF_FFFF,
            time: i64::from_le_bytes(time),
            done: len >> 31 != 0,
        }
    }
}

/// What [`Ahead::fetch`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetch {
    /// Read a packet.
    Read,
    /// No room until one is used.
    Full,
    /// The film has no more.
    End,
}

/// The ring.
pub struct Ahead<'a> {
    /// The packets' bytes, then their list from `list` on.
    bytes: &'a mut [u8],
    list: usize,
    /// The oldest packet held and the one after the newest, counted from
    /// the film's (or the seek's) start.
    first: u32,
    end: u32,
    /// Each stream's next packet to use, at or after `first`.
    next: [u32; 2],
    waiting: Option<Packet>,
    over: bool,
    /// Nobody sees the film: its pictures' packets are passed over unread,
    /// so the card brings its sound alone and the ring is all sound's.
    pub unseen: bool,
    /// Packets too big for the ring or unreadable, passed by.
    pub lost: u32,
}

impl<'a> Ahead<'a> {
    /// A ring in `bytes`, the list of its packets at their end.
    pub fn new(bytes: &'a mut [u8]) -> Self {
        let packets = (bytes.len() / PER_PACKET).min(PACKETS);
        let list = bytes.len() - packets * size_of::<Slot>();
        Self {
            bytes,
            list,
            first: 0,
            end: 0,
            next: [0; 2],
            waiting: None,
            over: false,
            unseen: false,
            lost: 0,
        }
    }

    /// Empty again (a seek).
    pub fn clear(&mut self) {
        (self.first, self.end, self.next) = (0, 0, [0; 2]);
        self.waiting = None;
        self.over = false;
    }

    /// Whether the file has been read to its end.
    #[must_use]
    pub const fn over(&self) -> bool {
        self.over
    }

    /// Packets held.
    #[must_use]
    pub const fn count(&self) -> u32 {
        self.end - self.first
    }

    fn slots(&self) -> &[Slot] {
        self.bytes[self.list..].as_chunks().0
    }

    /// The memory it was lent, back.
    #[must_use]
    pub fn release(self) -> &'a mut [u8] {
        self.bytes
    }

    fn held(&self, n: u32) -> Held {
        Held::unpack(&self.slots()[n as usize % self.slots().len()])
    }

    fn hold(&mut self, n: u32, h: Held) {
        let slots = self.bytes[self.list..].as_chunks_mut().0;
        let count = slots.len();
        slots[n as usize % count] = h.pack();
    }

    /// Where `len` bytes fit in one piece.
    fn room(&self, len: usize) -> Option<usize> {
        if self.first == self.end {
            return (len <= self.list).then_some(0);
        }
        if self.end - self.first >= self.slots().len() as u32 {
            return None;
        }
        let last = self.held(self.end - 1);
        let (head, tail) = (
            (last.at + last.len) as usize,
            self.held(self.first).at as usize,
        );
        // Strictly before the oldest, so head = tail is never "full".
        if last.at as usize >= tail {
            if head + len <= self.list {
                Some(head)
            } else {
                (len < tail).then_some(0)
            }
        } else {
            (head + len < tail).then_some(head)
        }
    }

    /// Reads the next packet, if there is room.
    pub fn fetch(&mut self, clip: &mut Clip<'_>, file: &mut impl Source) -> Fetch {
        loop {
            let packet = match self.waiting.take() {
                Some(p) => p,
                None => match clip.next(file) {
                    Some(p) => p,
                    None => {
                        self.over = true;
                        return Fetch::End;
                    }
                },
            };
            let len = packet.len as usize;
            if len == 0 {
                continue;
            }
            if self.unseen && packet.stream == Stream::Video {
                // (one a call: the caller counts what it has read)
                return Fetch::Read;
            }
            if len >= self.list / 2 {
                self.lost += 1;
                continue;
            }
            let Some(at) = self.room(len) else {
                self.waiting = Some(packet);
                return Fetch::Full;
            };
            if !file.read(packet.at, &mut self.bytes[at..at + len]) {
                // The card is gone or the file is cut: its end is here.
                self.lost += 1;
                self.over = true;
                return Fetch::End;
            }
            let held = Held {
                stream: packet.stream,
                at: at as u32,
                len: len as u32,
                time: packet.time,
                done: false,
            };
            self.hold(self.end, held);
            self.end += 1;
            return Fetch::Read;
        }
    }

    /// The `skip`th packet of `stream` not used yet: its time and bytes.
    #[must_use]
    pub fn peek(&self, stream: Stream, skip: usize) -> Option<(i64, &[u8])> {
        let h = (self.next[stream as usize]..self.end)
            .map(|n| self.held(n))
            .filter(|h| h.stream == stream)
            .nth(skip)?;
        Some((h.time, &self.bytes[h.at as usize..][..h.len as usize]))
    }

    /// `stream`'s next packet has been used: its bytes are free once all
    /// before them are.
    pub fn used(&mut self, stream: Stream) {
        while self.next[stream as usize] < self.end {
            let n = self.next[stream as usize];
            self.next[stream as usize] += 1;
            let h = self.held(n);
            if h.stream == stream {
                self.hold(n, Held { done: true, ..h });
                break;
            }
        }
        while self.first < self.end && self.held(self.first).done {
            self.first += 1;
        }
        for n in &mut self.next {
            *n = (*n).max(self.first);
        }
    }
}
