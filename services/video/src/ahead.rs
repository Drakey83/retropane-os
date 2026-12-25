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

#[derive(Clone, Copy)]
struct Held {
    stream: Stream,
    at: u32,
    len: u32,
    time: i64,
    done: bool,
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
    bytes: &'a mut [u8],
    held: [Held; PACKETS],
    /// The oldest packet held and the one after the newest, counted from
    /// the film's (or the seek's) start.
    first: u32,
    end: u32,
    /// Each stream's next packet to use, at or after `first`.
    next: [u32; 2],
    waiting: Option<Packet>,
    over: bool,
    /// Packets too big for the ring or unreadable, passed by.
    pub lost: u32,
}

impl<'a> Ahead<'a> {
    /// A ring in `bytes`.
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self {
            bytes,
            held: [Held {
                stream: Stream::Video,
                at: 0,
                len: 0,
                time: 0,
                done: true,
            }; PACKETS],
            first: 0,
            end: 0,
            next: [0; 2],
            waiting: None,
            over: false,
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

    /// Where `len` bytes fit in one piece.
    fn room(&self, len: usize) -> Option<usize> {
        if self.first == self.end {
            return (len <= self.bytes.len()).then_some(0);
        }
        if self.end - self.first >= PACKETS as u32 {
            return None;
        }
        let last = self.held[(self.end - 1) as usize % PACKETS];
        let (head, tail) = (
            (last.at + last.len) as usize,
            self.held[self.first as usize % PACKETS].at as usize,
        );
        // Strictly before the oldest, so head = tail is never "full".
        if last.at as usize >= tail {
            if head + len <= self.bytes.len() {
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
            if len >= self.bytes.len() / 2 {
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
            self.held[self.end as usize % PACKETS] = Held {
                stream: packet.stream,
                at: at as u32,
                len: len as u32,
                time: packet.time,
                done: false,
            };
            self.end += 1;
            return Fetch::Read;
        }
    }

    /// The `skip`th packet of `stream` not used yet: its time and bytes.
    #[must_use]
    pub fn peek(&self, stream: Stream, skip: usize) -> Option<(i64, &[u8])> {
        let h = (self.next[stream as usize]..self.end)
            .map(|n| &self.held[n as usize % PACKETS])
            .filter(|h| h.stream == stream)
            .nth(skip)?;
        Some((h.time, &self.bytes[h.at as usize..][..h.len as usize]))
    }

    /// `stream`'s next packet has been used: its bytes are free once all
    /// before them are.
    pub fn used(&mut self, stream: Stream) {
        let next = &mut self.next[stream as usize];
        while *next < self.end {
            let h = &mut self.held[*next as usize % PACKETS];
            *next += 1;
            if h.stream == stream {
                h.done = true;
                break;
            }
        }
        while self.first < self.end && self.held[self.first as usize % PACKETS].done {
            self.first += 1;
        }
        for n in &mut self.next {
            *n = (*n).max(self.first);
        }
    }
}
