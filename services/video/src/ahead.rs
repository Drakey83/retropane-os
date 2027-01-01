//! The film's bytes read ahead of the picture and the sound.
//!
//! Two parts: [`Near`], one window over the file, so a container's small
//! headers cost the card one read a window; and [`Ahead`], one ring of
//! whole packets for both streams, in the file's order, each read once
//! straight into its place and parsed there.
//!
//! A program stream cuts a picture into 2 KB pieces with the sound between
//! them ([`Clip::in_pieces`]). Its pieces are joined where they are read:
//! the picture under way grows at the ring's head, and the sound met before
//! its end waits in [`STASH`] bytes beside the ring. One ring, not one a
//! stream: a file has its own order, so with a fixed split one could be full
//! while the other starves (ADR-0042 A7).

use crate::{
    apart::Apart,
    clip::{Clip, Packet, Source, Stream},
};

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
    #[cfg_attr(target_os = "none", optimize(size))]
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
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn release(self) -> &'a mut [u8] {
        self.window
    }
}

impl<S: Source> Source for Near<'_, S> {
    #[cfg_attr(target_os = "none", optimize(size))]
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
    #[cfg_attr(target_os = "none", optimize(size))]
    fn len(&self) -> u64 {
        self.file.len()
    }
}

/// Bytes for the sound met inside one picture, where the file is in
/// pieces: 0.6 s of the most MPEG sound has (384 kbit/s).
const STASH: usize = 32 * 1024;
/// What the stash keeps before each sound piece: its length and time.
const NOTE: usize = 12;

/// The picture under way at the ring's head, its pieces joined.
#[derive(Clone, Copy)]
struct Open {
    at: usize,
    len: usize,
    time: i64,
    /// Its first header was met (before: bytes of a picture cut off).
    begun: bool,
    /// Its slices have started, so the next header is the next picture's.
    slices: bool,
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
    #[cfg_attr(target_os = "none", optimize(size))]
    fn pack(self) -> Slot {
        let len = self.len | (self.stream as u32) << 30 | u32::from(self.done) << 31;
        let mut b = [0; 16];
        b[..4].copy_from_slice(&self.at.to_le_bytes());
        b[4..8].copy_from_slice(&len.to_le_bytes());
        b[8..].copy_from_slice(&self.time.to_le_bytes());
        b
    }
    #[cfg_attr(target_os = "none", optimize(size))]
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

/// Pictures held before the sound has a walk of its own: the first ones up
/// come first after an opening or a seek.
const FIRST: u32 = 8;

/// The ring.
pub struct Ahead<'a> {
    /// The packets' bytes, then their list from `list` on.
    bytes: &'a mut [u8],
    list: usize,
    /// Where the list ends, and the decoder's part begins: what lies
    /// between is the sound's own ring.
    stop: usize,
    work: usize,
    /// The sound where it is read apart.
    apart: Option<Apart>,
    /// Where the packets' bytes end: `list`, or the stash before it.
    ring: usize,
    open: Option<Open>,
    /// Each stream's frame of which parts are still to come: its number and
    /// the bytes it has.
    part: [Option<(u32, u32)>; 2],
    /// Bytes in the stash, and that it is to go into the ring first.
    stash: usize,
    flush: bool,
    /// The time after the last picture's, for one that says none.
    then: i64,
    /// The oldest packet held and the one after the newest, counted from
    /// the film's (or the seek's) start.
    first: u32,
    end: u32,
    /// Each stream's next packet to use, at or after `first`.
    next: [u32; 2],
    waiting: Option<Packet>,
    over: bool,
    /// The place last sought: no sound before it is wanted.
    from: i64,
    /// The pictures' walk is at the file's end ([`Self::over`] waits for
    /// the sound's).
    read: bool,
    /// Nobody sees the film: its pictures' packets are passed over unread,
    /// so the card brings its sound alone and the ring is all sound's.
    pub unseen: bool,
    /// Packets too big for the ring or unreadable, passed by.
    pub lost: u32,
}

impl<'a> Ahead<'a> {
    /// A ring in `bytes`, the list of its packets at their end.
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self::beside(bytes, 0, 0)
    }

    /// The same, the last `work` bytes left out of it: where a decoder that
    /// makes its pictures itself has them ([`Self::for_drawing`]); the
    /// `sound` before them are the sound's own ([`Apart::room`]).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn beside(bytes: &'a mut [u8], work: usize, sound: usize) -> Self {
        let work = bytes.len() - work;
        let stop = work - sound;
        let packets = (stop / PER_PACKET).min(PACKETS);
        let list = stop - packets * size_of::<Slot>();
        Self {
            bytes,
            list,
            stop,
            work,
            apart: (sound > 0).then(Apart::new),
            ring: list,
            open: None,
            part: [None; 2],
            stash: 0,
            flush: false,
            then: 0,
            first: 0,
            end: 0,
            next: [0; 2],
            waiting: None,
            over: false,
            from: 0,
            read: false,
            unseen: false,
            lost: 0,
        }
    }

    /// Whether the sound is read apart.
    #[must_use]
    pub const fn is_apart(&self) -> bool {
        self.apart.is_some()
    }

    /// Empty again (a seek to `time`).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn clear(&mut self, time: i64) {
        self.from = time;
        (self.first, self.end, self.next) = (0, 0, [0; 2]);
        self.waiting = None;
        self.part = [None; 2];
        (self.over, self.read) = (false, false);
        (self.open, self.stash, self.flush, self.then) = (None, 0, false, 0);
        self.apart = self.apart.is_some().then(Apart::new);
    }

    /// Whether the sound will run out within `by` of `time` unless some is
    /// read now.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn short(&self, time: i64, by: i64) -> bool {
        !self.over && self.apart.as_ref().is_some_and(|a| a.short(time, by))
    }

    /// The pictures given up, up to the key picture that is up at `time`,
    /// where that is after those held; the sound is not touched. Whether
    /// there is one.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn leap(&mut self, clip: &mut Clip<'_>, file: &mut impl Source, time: i64) -> bool {
        let walk = clip.walk();
        let last = (self.first..self.end)
            .map(|n| self.held(n).time)
            .max()
            .unwrap_or(i64::MIN);
        let Some((_, to)) = clip.leap(file, (last, time)) else {
            return false;
        };
        if let Some(a) = &mut self.apart {
            a.left(walk, to);
        }
        (self.first, self.end, self.next) = (0, 0, [0; 2]);
        (self.waiting, self.part) = (None, [None; 2]);
        true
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

    #[cfg_attr(target_os = "none", optimize(size))]
    fn slots(&self) -> &[Slot] {
        self.bytes[self.list..self.stop].as_chunks().0
    }

    /// The next picture's bytes, and the decoder's own part of the memory.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn for_drawing(&mut self) -> Option<(&[u8], &mut [u8])> {
        let (_, from, to) = self.packet(Stream::Video, 0)?;
        let (ring, work) = self.bytes.split_at_mut(self.work);
        Some((&ring[from..to], work))
    }

    /// The decoder's own part of the memory.
    #[must_use]
    pub fn work(&self) -> &[u8] {
        &self.bytes[self.work..]
    }

    /// The memory it was lent, back.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn release(self) -> &'a mut [u8] {
        self.bytes
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn held(&self, n: u32) -> Held {
        Held::unpack(&self.slots()[n as usize % self.slots().len()])
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn hold(&mut self, n: u32, h: Held) {
        let slots = self.bytes[self.list..self.stop].as_chunks_mut().0;
        let count = slots.len();
        slots[n as usize % count] = h.pack();
    }

    /// Where `len` bytes fit in one piece.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn room(&self, len: usize) -> Option<usize> {
        if self.first == self.end {
            return (len <= self.ring).then_some(0);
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
            if head + len <= self.ring {
                Some(head)
            } else {
                (len < tail).then_some(0)
            }
        } else {
            (head + len < tail).then_some(head)
        }
    }

    /// Reads the next packet, if there is room.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn fetch(&mut self, clip: &mut Clip<'_>, file: &mut impl Source) -> Fetch {
        if clip.in_pieces() {
            return self.fetch_piece(clip, file);
        }
        if self.apart.is_some() {
            return self.fetch_apart(clip, file);
        }
        self.fetch_next(clip, file)
    }

    /// [`Self::fetch`] where the sound is read apart: that first, whenever
    /// it is short.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn fetch_apart(&mut self, clip: &mut Clip<'_>, file: &mut impl Source) -> Fetch {
        let next = self.peek(Stream::Video, 0).map(|p| p.0.max(self.from));
        let many = self.waiting.is_some() || self.count() >= FIRST || self.read;
        let Some(a) = &mut self.apart else {
            return Fetch::Full;
        };
        if self.unseen {
            if let Some(w) = a.alone() {
                clip.go(w);
                (self.waiting, self.read) = (None, false);
            }
        } else if let Some(did) = a.fetch(
            &mut self.bytes[self.stop..self.work],
            clip,
            file,
            (next, many),
        ) {
            return did;
        }
        let did = if self.read {
            Fetch::End
        } else {
            self.fetch_next(clip, file)
        };
        // (the pictures all read, the sound may not be)
        if did == Fetch::End {
            self.read = true;
            self.over = !self.apart.as_ref().is_some_and(Apart::owes);
            if !self.over {
                return Fetch::Full;
            }
        }
        did
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn fetch_next(&mut self, clip: &mut Clip<'_>, file: &mut impl Source) -> Fetch {
        loop {
            if self.unseen {
                self.part[Stream::Video as usize] = None;
            }
            // (where the sound's own walk begins, if this is sound there is
            // no room for)
            let before = clip.walk().filter(|_| self.apart.is_some());
            let packet = match self.waiting.take() {
                Some(p) => p,
                None => match clip.next(file) {
                    Some(p) => p,
                    None => {
                        (0..2).for_each(|k| self.give_up(k));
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
            if let (Stream::Sound, Some(a)) = (packet.stream, &mut self.apart) {
                let bytes = &mut self.bytes[self.stop..self.work];
                a.met(bytes, clip, (&packet, before), file);
                if self.unseen && a.owes() {
                    // (the only walk there is: it waits here)
                    if let Some(w) = a.alone() {
                        clip.go(w);
                    }
                    return Fetch::Full;
                }
                return Fetch::Read;
            }
            if packet.of.1 != 0 {
                return self.fetch_part(clip, packet, file);
            }
            if len >= self.ring / 2 {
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

    /// Reads a part of a frame into the frame's own place: room for all of
    /// it was made with its first, so a frame of the other stream begun in
    /// between moves nothing. One that lacks a part is given up.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn fetch_part(&mut self, clip: &Clip<'_>, p: Packet, file: &mut impl Source) -> Fetch {
        let (from, size) = p.of;
        let which = p.stream as usize;
        if from == 0 {
            self.give_up(which);
            if size as usize >= self.ring / 2 {
                self.lost += 1;
                return Fetch::Read;
            }
            let Some(at) = self.room(size as usize) else {
                self.waiting = Some(p);
                // Full of a frame whose rest comes after this one, nothing
                // whole to use up: no real file's.
                let usable = |s| self.peek(s, 0).is_some();
                if !usable(Stream::Video) && !usable(Stream::Sound) {
                    self.give_up(1 - which);
                    return Fetch::Read;
                }
                return Fetch::Full;
            };
            let held = Held {
                stream: p.stream,
                at: at as u32,
                len: size,
                time: p.time,
                done: false,
            };
            self.hold(self.end, held);
            self.part[which] = Some((self.end, 0));
            self.end += 1;
        }
        // (its first part goes after what the file leaves out)
        let lead = u32::from(p.lead);
        let Some((n, got)) = self.part[which] else {
            return Fetch::Read;
        };
        let held = self.held(n);
        if got != from || held.len != size || p.len + lead > size - got {
            self.give_up(which);
            return Fetch::Read;
        }
        let at = (held.at + got + lead) as usize;
        if !file.read(p.at, &mut self.bytes[at..at + p.len as usize]) {
            (0..2).for_each(|k| self.give_up(k));
            self.over = true;
            return Fetch::End;
        }
        let got = got + lead + p.len;
        self.part[which] = Some((n, got));
        if got == size {
            self.part[which] = None;
            let at = held.at as usize;
            clip.settle(p.stream, &mut self.bytes[at..at + size as usize]);
        }
        Fetch::Read
    }

    /// A stream's frame that will not be whole, passed by.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn give_up(&mut self, which: usize) {
        if let Some((n, _)) = self.part[which].take() {
            self.lost += 1;
            let held = self.held(n);
            self.hold(n, Held { done: true, ..held });
            self.passed();
        }
    }

    /// Reads the next piece of a file cut into them.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn fetch_piece(&mut self, clip: &mut Clip<'_>, file: &mut impl Source) -> Fetch {
        self.ring = self.list.saturating_sub(STASH);
        if self.unseen {
            // Its pictures are given up; the sound kept aside goes in.
            self.open = None;
            self.flush |= self.stash > 0;
        }
        if self.flush && !self.unstash() {
            return Fetch::Full;
        }
        let piece = match self.waiting.take() {
            Some(p) => p,
            None => match clip.next(file) {
                Some(p) => p,
                None => return self.finish(clip),
            },
        };
        let len = piece.len as usize;
        if len == 0 || (self.unseen && piece.stream == Stream::Video) {
            return Fetch::Read;
        }
        if piece.stream == Stream::Sound {
            return self.sound_piece(piece, file);
        }
        // The picture's next bytes go after the ones it has.
        let Some(mut open) = self.grow(len) else {
            if self.first == self.end && self.stash == 0 {
                // Alone and still too big: no picture of any use. Its
                // piece starts another, unless that is what doesn't fit.
                self.waiting = self.open.take().map(|_| piece);
                self.lost += 1;
                return Fetch::Read;
            }
            self.waiting = Some(piece);
            return Fetch::Full;
        };
        let new = open.at + open.len;
        if !file.read(piece.at, &mut self.bytes[new..new + len]) {
            self.lost += 1;
            return self.finish(clip);
        }
        open.len += len;
        let end = new + len;
        let mut time = piece.time;
        // From three bytes back: a start code may lie across two pieces.
        let mut at = open.at.max(new.saturating_sub(3));
        while at + 4 <= end {
            let [a, b, c, code] = [0, 1, 2, 3].map(|k| self.bytes[at + k]);
            if (a, b, c) != (0, 0, 1) {
                at += if c > 1 { 3 } else { 1 };
                continue;
            }
            match code {
                0x01..=0xAF => open.slices = open.begun,
                0x00 | 0xB3 | 0xB8 if open.slices || !open.begun => {
                    if open.begun {
                        self.close(Open {
                            len: at - open.at,
                            ..open
                        });
                        self.then += stay(&self.bytes[open.at..at], clip.each);
                        self.flush = self.stash > 0;
                    }
                    // A piece's time is that of the first picture that
                    // starts in it.
                    if at >= new && time != Packet::NO_TIME {
                        self.then = core::mem::replace(&mut time, Packet::NO_TIME);
                    }
                    open = Open {
                        at,
                        len: end - at,
                        time: self.then,
                        begun: true,
                        slices: false,
                    };
                }
                _ => {}
            }
            at += 4;
        }
        if !open.begun {
            // The end of a picture whose start is not here.
            let keep = open.len.min(3);
            (open.at, open.len) = (end - keep, keep);
        }
        self.open = Some(open);
        Fetch::Read
    }

    /// The picture under way with room for `len` more, moved to the ring's
    /// start where its end is near; None if there is none.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn grow(&mut self, len: usize) -> Option<Open> {
        let empty = self.first == self.end;
        let tail = if empty {
            self.ring
        } else {
            self.held(self.first).at as usize
        };
        let head = if empty {
            0
        } else {
            let last = self.held(self.end - 1);
            (last.at + last.len) as usize
        };
        let open = self.open.unwrap_or(Open {
            at: head,
            len: 0,
            time: 0,
            begun: false,
            slices: false,
        });
        if self.end - self.first + 2 >= self.slots().len() as u32 {
            return None;
        }
        // Past the oldest packet the ring's end is the limit, before it
        // the packet is.
        let past = empty || open.at >= tail;
        let limit = if past { self.ring } else { tail - 1 };
        if open.at + open.len + len <= limit {
            return Some(open);
        }
        let room = if empty {
            self.ring
        } else {
            tail.saturating_sub(1)
        };
        if !past || open.len + len > room {
            return None;
        }
        self.bytes.copy_within(open.at..open.at + open.len, 0);
        let open = Open { at: 0, ..open };
        self.open = Some(open);
        Some(open)
    }

    /// A whole picture held.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn close(&mut self, o: Open) {
        self.hold(
            self.end,
            Held {
                stream: Stream::Video,
                at: o.at as u32,
                len: o.len as u32,
                time: o.time,
                done: false,
            },
        );
        self.end += 1;
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn sound_piece(&mut self, piece: Packet, file: &mut impl Source) -> Fetch {
        let len = piece.len as usize;
        if self.open.is_none_or(|o| o.len == 0) && self.stash == 0 {
            let Some(at) = self.room(len) else {
                if len >= self.ring / 2 {
                    self.lost += 1;
                    return Fetch::Read;
                }
                self.waiting = Some(piece);
                return Fetch::Full;
            };
            if !file.read(piece.at, &mut self.bytes[at..at + len]) {
                self.lost += 1;
                self.over = true;
                return Fetch::End;
            }
            self.hold(
                self.end,
                Held {
                    stream: Stream::Sound,
                    at: at as u32,
                    len: len as u32,
                    time: piece.time,
                    done: false,
                },
            );
            self.end += 1;
            return Fetch::Read;
        }
        let at = self.ring + self.stash;
        if at + NOTE + len > self.list {
            // More sound inside one picture than any real file has.
            self.lost += 1;
            return Fetch::Read;
        }
        let (note, bytes) = self.bytes[at..at + NOTE + len].split_at_mut(NOTE);
        note[..4].copy_from_slice(&piece.len.to_le_bytes());
        note[4..].copy_from_slice(&piece.time.to_le_bytes());
        if !file.read(piece.at, bytes) {
            self.lost += 1;
            return Fetch::Read;
        }
        self.stash += NOTE + len;
        Fetch::Read
    }

    /// The stash into the ring, before the picture under way: that one has
    /// only just begun, so little is moved. False: no room yet.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn unstash(&mut self) -> bool {
        let stash = self.stash;
        if self.first == self.end && self.open.is_none_or(|o| o.len + stash > self.ring) {
            self.open = None;
        }
        let Some(open) = self.grow(stash) else {
            return false;
        };
        let moved = open.at + open.len;
        self.bytes.copy_within(open.at..moved, open.at + stash);
        let from = self.ring;
        self.bytes.copy_within(from..from + stash, open.at);
        // Each piece's note stays before it in the ring: 12 bytes unused.
        let (mut at, end) = (open.at, open.at + stash);
        while at + NOTE <= end {
            let b = &self.bytes[at..at + NOTE];
            let len = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let time = i64::from_le_bytes([b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11]]);
            if self.end - self.first + 1 < self.slots().len() as u32 {
                self.hold(
                    self.end,
                    Held {
                        stream: Stream::Sound,
                        at: (at + NOTE) as u32,
                        len,
                        time,
                        done: false,
                    },
                );
                self.end += 1;
            } else {
                self.lost += 1;
            }
            at += NOTE + len as usize;
        }
        self.open = Some(Open {
            at: open.at + stash,
            ..open
        });
        (self.stash, self.flush) = (0, false);
        true
    }

    /// The file's end: what is under way is whole.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn finish(&mut self, clip: &Clip<'_>) -> Fetch {
        if let Some(o) = self.open.take().filter(|o| o.slices) {
            self.close(o);
            self.then += i64::from(clip.each);
            let at = o.at + o.len;
            self.open = Some(Open {
                at,
                len: 0,
                time: 0,
                begun: false,
                slices: false,
            });
            self.flush = self.stash > 0;
            return Fetch::Read;
        }
        if self.stash > 0 {
            self.open = None;
            return if self.unstash() {
                Fetch::Read
            } else {
                Fetch::Full
            };
        }
        self.over = true;
        Fetch::End
    }

    /// The `skip`th packet of `stream` not used yet: its time and bytes.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn peek(&self, stream: Stream, skip: usize) -> Option<(i64, &[u8])> {
        if let (Stream::Sound, Some(a)) = (stream, &self.apart) {
            return a.peek(&self.bytes[self.stop..self.work], skip);
        }
        let (time, from, to) = self.packet(stream, skip)?;
        Some((time, &self.bytes[from..to]))
    }

    /// Its time and where it lies.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn packet(&self, stream: Stream, skip: usize) -> Option<(i64, usize, usize)> {
        let h = (self.next[stream as usize]..self.end)
            .map(|n| (n, self.held(n)))
            .filter(|(_, h)| h.stream == stream && !h.done)
            .nth(skip)
            .filter(|(n, _)| self.part[stream as usize].is_none_or(|p| p.0 != *n))?
            .1;
        Some((h.time, h.at as usize, (h.at + h.len) as usize))
    }

    /// `stream`'s next packet has been used: its bytes are free once all
    /// before them are.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn used(&mut self, stream: Stream) {
        if let (Stream::Sound, Some(a)) = (stream, &mut self.apart) {
            a.used(&self.bytes[self.stop..self.work]);
            return;
        }
        while self.next[stream as usize] < self.end {
            let n = self.next[stream as usize];
            self.next[stream as usize] += 1;
            let h = self.held(n);
            if h.stream == stream && !h.done {
                self.hold(n, Held { done: true, ..h });
                break;
            }
        }
        self.passed();
    }

    /// The bytes of the oldest packets, free once those are done with.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn passed(&mut self) {
        while self.first < self.end && self.held(self.first).done {
            self.first += 1;
        }
        for n in &mut self.next {
            *n = (*n).max(self.first);
        }
    }
}

/// How long an MPEG picture stays, in microseconds: `each`, or half as long
/// again where a field of it is shown twice (film at television's rate).
#[cfg_attr(target_os = "none", optimize(size))]
fn stay(picture: &[u8], each: u32) -> i64 {
    let each = i64::from(each);
    // Its extension comes right after its header.
    let head = &picture[..picture.len().min(512)];
    let twice = head
        .windows(8)
        .find(|w| w[..4] == [0, 0, 1, 0xB5] && w[4] >> 4 == 8)
        .is_some_and(|w| w[7] & 2 != 0);
    if twice { each + each / 2 } else { each }
}
