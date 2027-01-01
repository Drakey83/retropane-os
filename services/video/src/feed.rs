//! A film that comes from somewhere else, packet by packet
//! (docs/design/film-stream.md): two rings, one for the sound and one for
//! the pictures, filled by whoever has the link and used by the player.
//!
//! The sender may send what a ring has room for and no more: its credit,
//! counted in bytes from the stream's start. A ring gives every byte it has:
//! a packet may lie across its end, and the ring is turned once a lap to
//! make that one whole, so no room is kept back for one that doesn't fit.
//!
//! On the wire a packet is its length (4 bytes, the top bit a key picture),
//! its time in microseconds (8), then its bytes, all little-endian; the
//! link may cut it anywhere.

use crate::{
    ahead::{Ahead, Fetch},
    apart::Apart,
    clip::{Clip, Source, Stream},
};

/// Bytes before each packet's own.
pub const HEAD: usize = 12;
const KEY: u32 = 1 << 31;

/// A packet's [`HEAD`].
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn head(len: u32, key: bool, time: i64) -> [u8; HEAD] {
    let mut b = [0; HEAD];
    b[..4].copy_from_slice(&(len | if key { KEY } else { 0 }).to_le_bytes());
    b[4..].copy_from_slice(&time.to_le_bytes());
    b
}

/// What a stream has next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// A whole packet.
    Packet {
        /// Its time in microseconds.
        time: i64,
        /// Whether a film can start from it.
        key: bool,
        /// Its bytes.
        data: &'a [u8],
    },
    /// Not here yet.
    Wait,
    /// The film has no more.
    Over,
    /// The link is gone, or sent what is no stream.
    Lost,
}

/// One kind's packets.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ring {
    /// The oldest byte, and how many are held.
    tail: usize,
    held: usize,
    /// Of those, the bytes of whole packets.
    whole: usize,
    /// Bytes come since the stream's start.
    come: u64,
}

impl Ring {
    /// The head `from` bytes after the oldest: length, key, time.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn head(&self, bytes: &[u8], from: usize) -> (usize, bool, i64) {
        let b: [u8; HEAD] = core::array::from_fn(|k| bytes[(self.tail + from + k) % bytes.len()]);
        let [l0, l1, l2, l3, time @ ..] = b;
        let len = u32::from_le_bytes([l0, l1, l2, l3]);
        (
            (len & !KEY) as usize,
            len & KEY != 0,
            i64::from_le_bytes(time),
        )
    }

    /// `data` after what is held; false if there is no room for it or it
    /// is no stream of packets.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn push(&mut self, bytes: &mut [u8], data: &[u8]) -> bool {
        let size = bytes.len();
        if data.len() > size - self.held {
            return false;
        }
        if !data.is_empty() {
            let at = (self.tail + self.held) % size;
            let (now, rest) = data.split_at(data.len().min(size - at));
            bytes[at..at + now.len()].copy_from_slice(now);
            bytes[..rest.len()].copy_from_slice(rest);
        }
        self.held += data.len();
        self.come += data.len() as u64;
        while self.held - self.whole >= HEAD {
            let (len, ..) = self.head(bytes, self.whole);
            if len == 0 || len > size - HEAD {
                return false;
            }
            if self.held - self.whole < HEAD + len {
                break;
            }
            let at = self.tail + self.whole;
            if at < size && at + HEAD + len > size {
                bytes.rotate_left(self.tail);
                self.tail = 0;
            }
            self.whole += HEAD + len;
        }
        true
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn packet<'b>(&self, bytes: &'b [u8], skip: usize) -> Option<(i64, bool, &'b [u8])> {
        let mut from = 0;
        for _ in 0..skip {
            if from >= self.whole {
                return None;
            }
            from += HEAD + self.head(bytes, from).0;
        }
        if from >= self.whole {
            return None;
        }
        let (len, key, time) = self.head(bytes, from);
        let at = (self.tail + from) % bytes.len() + HEAD;
        Some((time, key, &bytes[at..at + len]))
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn used(&mut self, bytes: &[u8]) {
        if self.whole > 0 {
            let n = HEAD + self.head(bytes, 0).0;
            self.tail = (self.tail + n) % bytes.len();
            self.held -= n;
            self.whole -= n;
        }
    }

    /// Bytes held, and those of whole packets.
    pub(crate) const fn holds(&self) -> (usize, usize) {
        (self.held, self.whole)
    }

    /// The packet that is still coming, given up.
    pub(crate) const fn cut(&mut self) {
        self.held = self.whole;
    }

    /// The newest whole packet's `len` bytes: in one piece, as every whole
    /// one's are.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn last<'b>(&self, bytes: &'b mut [u8], len: usize) -> Option<&'b mut [u8]> {
        let at = (self.tail + self.whole.checked_sub(len)?) % bytes.len();
        bytes.get_mut(at..at + len)
    }
}

/// How a feed stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Coming,
    Over,
    Lost,
}

/// A film's packets as they come.
pub struct Feed<'a> {
    /// The pictures', then the sound's.
    bytes: &'a mut [u8],
    split: usize,
    /// By [`Stream`].
    rings: [Ring; 2],
    number: u32,
    state: State,
    unseen: bool,
}

impl<'a> Feed<'a> {
    /// A feed in `bytes`, `sound` of them the sound's.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new(bytes: &'a mut [u8], sound: usize) -> Self {
        Self {
            split: bytes.len() - sound.min(bytes.len()),
            bytes,
            rings: [Ring::default(); 2],
            number: 0,
            state: State::Coming,
            unseen: false,
        }
    }

    /// The memory it was lent, back.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn release(self) -> &'a mut [u8] {
        self.bytes
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn part(&self, stream: Stream) -> (Ring, &[u8]) {
        let (video, sound) = self.bytes.split_at(self.split);
        let bytes = if stream == Stream::Video {
            video
        } else {
            sound
        };
        (self.rings[stream as usize], bytes)
    }

    /// Whether no more comes, all sent or the link gone.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn over(&self) -> bool {
        self.state != State::Coming
    }

    /// Whether the link was lost before the film's end.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn lost(&self) -> bool {
        self.state == State::Lost
    }

    /// The stream's number: what comes under another is dropped.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub const fn number(&self) -> u32 {
        self.number
    }

    /// Empty, for a stream from another time: its number.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn restart(&mut self) -> u32 {
        self.rings = [Ring::default(); 2];
        self.state = State::Coming;
        self.number = self.number.wrapping_add(1);
        self.number
    }

    /// How far `stream` may come, in bytes from its start. It never falls.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn credit(&self, stream: Stream) -> u64 {
        let (r, bytes) = self.part(stream);
        r.come + (bytes.len() - r.held) as u64
    }

    /// The next bytes of stream `number`. More than the credit, or no
    /// packets, and the feed is lost.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn push(&mut self, number: u32, stream: Stream, data: &[u8]) {
        if number != self.number || data.is_empty() || self.state == State::Lost {
            return;
        }
        let (video, sound) = self.bytes.split_at_mut(self.split);
        let bytes = if stream == Stream::Video {
            video
        } else {
            sound
        };
        if self.state == State::Over || !self.rings[stream as usize].push(bytes, data) {
            self.state = State::Lost;
        }
    }

    /// Stream `number` has all been sent.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn end(&mut self, number: u32) {
        if number == self.number && self.state == State::Coming {
            let cut = self.rings.iter().any(|r| r.held != r.whole);
            self.state = if cut { State::Lost } else { State::Over };
        }
    }

    /// The link is gone. What is held still plays.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub const fn lose(&mut self) {
        self.state = State::Lost;
    }

    /// The `skip`th packet of `stream` not used yet.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn peek(&self, stream: Stream, skip: usize) -> Next<'_> {
        let (ring, bytes) = self.part(stream);
        match (ring.packet(bytes, skip), self.state) {
            (Some((time, key, data)), _) => Next::Packet { time, key, data },
            (None, State::Coming) => Next::Wait,
            (None, State::Over) => Next::Over,
            (None, State::Lost) => Next::Lost,
        }
    }

    /// `stream`'s next packet has been used: its bytes are credit again.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn used(&mut self, stream: Stream) {
        let (mut ring, bytes) = self.part(stream);
        ring.used(bytes);
        self.rings[stream as usize] = ring;
    }
}

/// What a player's packets are held in, a file's or a feed's.
// One a player: its size is the point (no heap), not a cost.
#[allow(clippy::large_enum_variant)]
pub enum Held<'a> {
    /// Read ahead from a file.
    File(Ahead<'a>),
    /// Sent.
    Feed(Feed<'a>),
}

impl<'a> Held<'a> {
    /// For `clip`, in `bytes`: of a feed's a sixth are the sound's. A file's
    /// last `work` are its decoder's.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new(clip: &Clip<'_>, bytes: &'a mut [u8], work: usize) -> Self {
        if clip.is_sent() {
            let sound = bytes.len() / 6;
            Self::Feed(Feed::new(bytes, sound))
        } else {
            let sound = Apart::room(clip, bytes.len() - work);
            Self::File(Ahead::beside(bytes, work, sound))
        }
    }

    /// The feed, for whoever has the link.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub const fn feed(&mut self) -> Option<&mut Feed<'a>> {
        match self {
            Self::File(_) => None,
            Self::Feed(f) => Some(f),
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn fetch(&mut self, clip: &mut Clip<'_>, file: &mut impl Source) -> Fetch {
        match self {
            Self::File(a) => a.fetch(clip, file),
            Self::Feed(f) if f.over() => Fetch::End,
            Self::Feed(_) => Fetch::Full,
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn peek(&self, stream: Stream, skip: usize) -> Option<(i64, &[u8])> {
        match self {
            Self::File(a) => a.peek(stream, skip),
            Self::Feed(f) => match f.peek(stream, skip) {
                Next::Packet { time, data, .. } => Some((time, data)),
                _ => None,
            },
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn for_drawing(&mut self) -> Option<(&[u8], &mut [u8])> {
        match self {
            Self::File(a) => a.for_drawing(),
            // (what is sent is a kind the chip draws)
            Self::Feed(_) => self.peek(Stream::Video, 0).map(|p| (p.1, &mut [][..])),
        }
    }

    /// See [`Ahead::work`].
    pub(crate) fn work(&self) -> &[u8] {
        match self {
            Self::File(a) => a.work(),
            Self::Feed(_) => &[],
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn used(&mut self, stream: Stream) {
        match self {
            Self::File(a) => a.used(stream),
            Self::Feed(f) => f.used(stream),
        }
    }

    /// Whether nothing comes after what is held.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn over(&self) -> bool {
        match self {
            Self::File(a) => a.over(),
            Self::Feed(f) => f.over(),
        }
    }

    /// Whether a file's sound is read apart from its pictures: neither can
    /// then stand in the other's way.
    #[must_use]
    pub const fn is_apart(&self) -> bool {
        matches!(self, Self::File(a) if a.is_apart())
    }

    /// Pictures held of a file.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn pictures(&self) -> u32 {
        match self {
            Self::File(a) => a.count(),
            Self::Feed(_) => 0,
        }
    }

    /// See [`Ahead::short`].
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn short(&self, time: i64, by: i64) -> bool {
        matches!(self, Self::File(a) if a.short(time, by))
    }

    /// See [`Ahead::leap`].
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn leap(&mut self, clip: &mut Clip<'_>, file: &mut impl Source, time: i64) -> bool {
        match self {
            Self::File(a) => a.leap(clip, file, time),
            Self::Feed(_) => false,
        }
    }

    /// Empty, for another place in the film: `time`.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn clear(&mut self, time: i64) {
        match self {
            Self::File(a) => a.clear(time),
            Self::Feed(f) => _ = f.restart(),
        }
    }

    /// Whether the film is unseen now; what it was. A file's pictures are
    /// then not read; a feed's come all the same and are passed over.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) const fn unseen(&mut self, now: bool) -> bool {
        match self {
            Self::File(a) => core::mem::replace(&mut a.unseen, now),
            Self::Feed(f) => core::mem::replace(&mut f.unseen, now),
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn release(self) -> &'a mut [u8] {
        match self {
            Self::File(a) => a.release(),
            Self::Feed(f) => f.release(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tests::{MPG, TV, joined};
    use Stream::{Sound, Video};

    pub(crate) type Packets = Vec<(i64, Vec<u8>)>;

    pub(crate) fn wire(packets: &Packets) -> Vec<u8> {
        let one = |(time, d): &(i64, Vec<u8>)| [&head(d.len() as u32, true, *time)[..], d].concat();
        packets.iter().flat_map(one).collect()
    }

    fn dice(mut seed: u32) -> impl FnMut() -> usize {
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize
        }
    }

    /// What `feed` gives of a film sent within its credit, in pieces of up
    /// to 1,024 bytes, used now and then.
    fn through(
        feed: &mut Feed<'_>,
        film: &[Packets; 2],
        mut next: impl FnMut() -> usize,
    ) -> [Packets; 2] {
        let sent = [wire(&film[0]), wire(&film[1])];
        let (mut at, mut out, mut ended) = ([0; 2], [Vec::new(), Vec::new()], false);
        let number = feed.number();
        for turn in 0.. {
            assert!(turn < 2_000_000, "stuck at {at:?}");
            // `joined` gives the pictures first.
            let k = next() % 2;
            let stream = [Video, Sound][k];
            let may = (feed.credit(stream) as usize).min(sent[k].len());
            let n = (may - at[k]).min(1 + next() % 1024);
            feed.push(number, stream, &sent[k][at[k]..at[k] + n]);
            at[k] += n;
            if !ended && at[0] == sent[0].len() && at[1] == sent[1].len() {
                feed.end(number);
                ended = true;
            }
            if next().is_multiple_of(3) {
                match feed.peek(stream, 0) {
                    Next::Packet { time, key, data } => {
                        assert!(key);
                        out[k].push((time, data.to_vec()));
                        feed.used(stream);
                    }
                    Next::Wait => assert!(!ended),
                    Next::Over if feed.peek([Sound, Video][k], 0) == Next::Over => return out,
                    Next::Over => {}
                    Next::Lost => panic!("lost at {at:?}"),
                }
            }
        }
        unreachable!()
    }

    #[test]
    fn a_film_comes_through_whole_and_in_time() {
        for (round, film) in [MPG[0].0, MPG[1].0, TV].into_iter().enumerate() {
            let film = joined(film, 512 * 1024, None);
            let most = |p: &Packets| HEAD + p.iter().map(|p| p.1.len()).max().unwrap();
            let (video, sound) = (most(&film[0]), most(&film[1]));
            // From rings that just hold their biggest packet to the app's.
            for (video, sound) in [
                (video, sound),
                (video + 1, sound + 7),
                (video * 2, sound * 2),
                (320 * 1024, 64 * 1024),
            ] {
                let mut bytes = vec![0xEE; video + sound];
                let mut feed = Feed::new(&mut bytes, sound);
                let got = through(&mut feed, &film, dice(77 + round as u32));
                assert!(got == film, "{video} {sound}");
            }
        }
    }

    #[test]
    fn sound_never_waits_behind_pictures() {
        let film = joined(TV, 512 * 1024, None);
        let (pictures, sound) = (wire(&film[0]), wire(&film[1]));
        let mut bytes = vec![0; 24 * 1024];
        let mut feed = Feed::new(&mut bytes, 8 * 1024);
        // Nobody takes a picture: their ring is full, and stays so.
        let full = feed.credit(Video) as usize;
        feed.push(0, Video, &pictures[..full]);
        assert_eq!(feed.credit(Video), full as u64);
        let (mut at, mut heard) = (0, 0);
        while at < sound.len() {
            let to = (feed.credit(Sound) as usize).min(sound.len());
            feed.push(0, Sound, &sound[at..to]);
            at = to;
            while let Next::Packet { .. } = feed.peek(Sound, 0) {
                feed.used(Sound);
                heard += 1;
            }
        }
        assert_eq!(heard, film[1].len());
    }

    #[test]
    fn a_seek_drops_what_was_on_its_way() {
        let film = joined(TV, 512 * 1024, None);
        let old = wire(&film[0]);
        let mut bytes = vec![0; 384 * 1024];
        let mut feed = Feed::new(&mut bytes, 64 * 1024);
        feed.push(0, Video, &old[..5_000]);
        let number = feed.restart();
        assert_eq!(feed.peek(Video, 0), Next::Wait);
        // The old one's bytes and its end still come.
        feed.push(0, Video, &old[5_000..6_000]);
        feed.end(0);
        assert_eq!(feed.peek(Video, 0), Next::Wait);
        assert_eq!((number, feed.credit(Video)), (1, 320 * 1024));
        assert!(through(&mut feed, &film, dice(5)) == film);
    }

    #[test]
    fn packets_ahead_are_seen_without_being_used() {
        let packets: Packets = (0..5).map(|k| (k, vec![k as u8; 20])).collect();
        let mut bytes = vec![0; 200];
        let mut feed = Feed::new(&mut bytes, 0);
        feed.push(0, Video, &wire(&packets));
        for (k, (time, data)) in packets.iter().enumerate() {
            let key = true;
            let time = *time;
            assert_eq!(feed.peek(Video, k), Next::Packet { time, key, data });
        }
        assert_eq!(feed.peek(Video, 5), Next::Wait);
    }

    #[test]
    fn what_is_no_stream_is_lost_and_never_leaves_its_ring() {
        // Past its credit; no length; a length no ring has; cut short;
        // bytes after the end.
        let cases: [(&[u8], bool); 5] = [
            (&[1; 101], false),
            (&[0; HEAD], false),
            (&head(89, false, 0), false),
            (&head(50, false, 0), true),
            (&[], true),
        ];
        for (k, (sent, end)) in cases.into_iter().enumerate() {
            let mut bytes = vec![0; 100];
            let mut feed = Feed::new(&mut bytes, 0);
            feed.push(0, Video, sent);
            if end {
                feed.end(0);
            }
            if k == 4 {
                assert_eq!(feed.peek(Video, 0), Next::Over);
                feed.push(0, Video, &[1]);
            }
            assert_eq!(feed.peek(Video, 0), Next::Lost, "{k}");
        }
        // The link gone: what is here still plays.
        let mut bytes = vec![0; 100];
        let mut feed = Feed::new(&mut bytes, 0);
        feed.push(0, Video, &wire(&vec![(3, vec![9; 20])]));
        feed.lose();
        assert!(matches!(feed.peek(Video, 0), Next::Packet { time: 3, .. }));
        feed.used(Video);
        assert_eq!(feed.peek(Video, 0), Next::Lost);
        let mut next = dice(0x1357_2468);
        for _ in 0..3_000 {
            let mut bytes = vec![0; 1 + next() % 300];
            let sound = next() % 300;
            let mut feed = Feed::new(&mut bytes, sound);
            for _ in 0..60 {
                let stream = [Video, Sound][next() % 2];
                let mut data = vec![0; next() % 40];
                data.fill_with(|| next() as u8);
                if !next().is_multiple_of(3) {
                    data = [&head(1 + next() as u32 % 60, false, 0)[..], &data].concat();
                }
                feed.push(feed.number(), stream, &data);
                let _ = feed.peek(stream, next() % 4);
                match next() % 9 {
                    0..=4 => feed.used(stream),
                    5 => _ = feed.restart(),
                    _ => {}
                }
            }
        }
    }
}
