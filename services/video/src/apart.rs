//! A Windows Media film's sound, read on its own.
//!
//! Such a file is made for a link that sends it steadily, so a second of
//! sound may lie seconds after the pictures it is heard with: 1.5 s in one
//! 320 x 240 film. One ring in the file's order then has to hold all the
//! pictures between, and a film whose pictures the CPU makes keeps those in
//! the ring's memory too. On the X51v 125 KB were left, one second: the ring
//! full of pictures not due yet, the sound behind them unread, the film's
//! clock held up for it ("no sound ready 6 (4651 ms)" in 10 s, the CPU at
//! rest a third of the time, no picture late).
//!
//! Rule 0. A player of the time buffers more: five seconds before the first
//! picture, and again after each seek. Ours reads the file at two places.
//! The pictures' walk takes what sound it meets; where that is not enough
//! the sound has a walk of its own, ahead of the pictures', that reads
//! nothing else, into a ring no picture can fill. A file that keeps them
//! together is read once, as before.

use rp_asf::Walk;

use crate::{
    ahead::Fetch,
    clip::{Clip, Packet, Source, Stream},
    feed::{HEAD, Ring, head},
};

/// The sound's part of the memory: three seconds of the most a film has
/// (128 kbit/s), and never more than a third.
const ROOM: usize = 48 * 1024;
/// Sound held to less than this past the picture that is next (us) is read
/// on its own: what the player has decoded ahead, and as much again.
const SHORT: i64 = 1_500_000;
/// ... and until it is held this far past it.
const FAR: i64 = 3_000_000;
/// The player takes its sound about this long (us) before it is heard: where
/// the film is, for one whose pictures are late.
const TAKEN: i64 = 1_000_000;

/// The sound's ring and walk.
pub(crate) struct Apart {
    ring: Ring,
    /// Its own walk, where it needs one.
    walk: Option<Walk>,
    /// It is being read until there is enough.
    filling: bool,
    /// The file's bytes up to here have given their sound; the pictures'
    /// walk has met some, and left it, up to there.
    took: u64,
    met: u64,
    /// The frame whose parts are coming: its bytes, and those here.
    part: Option<(u32, u32)>,
    /// The newest whole frame's time.
    newest: Option<i64>,
    /// The last one taken by the player: its time.
    used: Option<i64>,
    /// Its walk has come to the file's end.
    ended: bool,
}

impl Apart {
    /// The bytes it wants of `room`: none for a file that keeps its sound
    /// beside its pictures.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn room(clip: &Clip<'_>, room: usize) -> usize {
        if clip.has_sound_apart() {
            // (whole words: the pictures' list lies before it)
            (room / 3).min(ROOM) & !15
        } else {
            0
        }
    }

    pub(crate) fn new() -> Self {
        Self {
            ring: Ring::default(),
            walk: None,
            filling: false,
            took: 0,
            met: 0,
            part: None,
            newest: None,
            used: None,
            ended: false,
        }
    }

    /// The next frame not used yet but `skip`.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn peek<'b>(&self, bytes: &'b [u8], skip: usize) -> Option<(i64, &'b [u8])> {
        self.ring.packet(bytes, skip).map(|p| (p.0, p.2))
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn used(&mut self, bytes: &[u8]) {
        self.used = self.peek(bytes, 0).map(|p| p.0).or(self.used);
        self.ring.used(bytes);
    }

    /// Whether the pictures' walk has left sound that is still unread.
    pub(crate) const fn owes(&self) -> bool {
        self.took < self.met && !self.ended
    }

    /// Whether the sound held ends less than `far` past `time`.
    fn within(&self, time: i64, far: i64) -> bool {
        self.newest.is_none_or(|n| n < time + far)
    }

    /// Whether the player is about to run out, the picture next being that
    /// of `time`.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn short(&self, time: i64, by: i64) -> bool {
        !self.ended && self.ring.holds().0 == 0 && self.within(time, by)
    }

    /// Reads sound alone, if it is time to: `next` is the oldest picture
    /// held, `many` that there are enough of them to begin with, or no room
    /// for more. None: the pictures' turn.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn fetch(
        &mut self,
        bytes: &mut [u8],
        clip: &mut Clip<'_>,
        file: &mut impl Source,
        (next, many): (Option<i64>, bool),
    ) -> Option<Fetch> {
        let next = next.max(self.used.map(|t| t - TAKEN));
        let begun = many || self.newest.is_some();
        let half = self.ring.holds().0 * 2 <= bytes.len();
        let short = next.is_some_and(|t| self.within(t, SHORT));
        self.filling |= !self.ended && half && begun && (short || self.owes());
        if !self.filling {
            return None;
        }
        let mut walk = self.walk.or_else(|| clip.walk())?;
        let before = walk;
        let Some(p) = clip.next_sound(&mut walk, file) else {
            (self.ended, self.filling, self.walk) = (true, false, Some(walk));
            return Some(Fetch::Read);
        };
        let new = p.at >= self.took;
        if new && !self.take(bytes, clip, &p, file) {
            // (no room: it is met again)
            (self.filling, self.walk) = (false, Some(before));
            return None;
        }
        self.walk = Some(walk);
        if next.is_some_and(|t| !self.within(t, FAR)) && !self.owes() {
            self.filling = false;
        }
        Some(Fetch::Read)
    }

    /// `p`, sound the pictures' walk met; `before`: that walk as it was,
    /// from where it is met again.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn met(
        &mut self,
        bytes: &mut [u8],
        clip: &Clip<'_>,
        (p, before): (&Packet, Option<Walk>),
        file: &mut impl Source,
    ) {
        if p.at < self.took || self.ended {
            return;
        }
        if !self.owes() {
            // All before it was taken: its own walk is of no use any more,
            // unless there is no room now.
            if self.take(bytes, clip, p, file) {
                (self.walk, self.filling) = (None, false);
                return;
            }
            self.walk = before;
        }
        self.met = p.at + u64::from(p.len);
    }

    /// `p`'s bytes into the ring; false: no room for its frame yet.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn take(
        &mut self,
        bytes: &mut [u8],
        clip: &Clip<'_>,
        p: &Packet,
        file: &mut impl Source,
    ) -> bool {
        let (from, size) = p.of;
        let whole = HEAD + size as usize;
        if from == 0 {
            self.ring.cut();
            self.part = None;
            if whole <= bytes.len() / 2 {
                if self.ring.holds().0 + whole > bytes.len() {
                    return false;
                }
                if self.ring.push(bytes, &head(size, false, p.time)) {
                    self.part = Some((size, 0));
                }
            }
        }
        self.took = p.at + u64::from(p.len);
        let Some((all, got)) = self.part.take() else {
            return true;
        };
        // One that lacks a part is given up.
        if (all, got) != (size, from) || p.len > size - got {
            self.ring.cut();
            return true;
        }
        let (mut at, mut left) = (p.at, p.len as usize);
        let mut some = [0; 256];
        while left > 0 {
            let n = left.min(some.len());
            if !file.read(at, &mut some[..n]) || !self.ring.push(bytes, &some[..n]) {
                self.ring.cut();
                return true;
            }
            (at, left) = (at + n as u64, left - n);
        }
        if got + p.len < all {
            self.part = Some((all, got + p.len));
        } else {
            if let Some(b) = self.ring.last(bytes, all as usize) {
                clip.settle(Stream::Sound, b);
            }
            self.newest = Some(p.time);
        }
        true
    }

    /// The pictures' walk is to go on past sound not read yet: `walk` is
    /// where it was, `to` the first byte it goes on from.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn left(&mut self, walk: Option<Walk>, to: u64) {
        if !self.ended {
            self.walk = self.walk.or(walk);
            self.met = self.met.max(to);
        }
    }

    /// Nobody sees the film: one walk is enough, the sound's.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn alone(&mut self) -> Option<Walk> {
        (self.met, self.filling, self.ended) = (0, false, false);
        self.walk.take()
    }
}
