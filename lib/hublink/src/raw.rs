//! A plain stream of bytes both ways on LegacySync's connection, for what
//! is too much for lines and pieces (a film up and its picture back):
//! `/link?k=<key>&to=<what>` in place of `/link?k=<key>`. The key, the seal
//! and the way there are the link's own; after the answer's head every byte
//! is `<what>`'s. The first is the speed test's ([`Way`], R1165).
//!
//! Rule 0. A program that sends at speed opens a port and a protocol of its
//! own, each to be let through and secured apart; ours is the connection
//! that is there, under the same key, with nothing added to a byte.

/// What follows the key in the address.
pub const TO: &str = "&to=";
/// The key's letters.
pub const KEY: usize = 32;

/// The speed test: which way the bytes go. Each end sends as fast as they
/// are taken, until the X51v closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// To the X51v.
    Down,
    /// From it.
    Up,
    /// Both at once.
    Both,
}

impl Way {
    /// Each, in the test's order.
    pub const ALL: [Self; 3] = [Self::Down, Self::Up, Self::Both];

    /// Its name in the address.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Down => "speed-down",
            Self::Up => "speed-up",
            Self::Both => "speed-both",
        }
    }

    /// The one of this name.
    #[must_use]
    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }

    /// The PC sends.
    #[must_use]
    pub const fn down(self) -> bool {
        !matches!(self, Self::Up)
    }

    /// The X51v sends.
    #[must_use]
    pub const fn up(self) -> bool {
        !matches!(self, Self::Down)
    }
}

/// A piece of the test's bytes: its number, then filling. One is sent whole
/// in one frame of the seal.
pub const PIECE: usize = 512;

/// Piece `n`.
#[must_use]
pub fn piece(n: u32) -> [u8; PIECE] {
    let mut b = [0x5A; PIECE];
    b[..4].copy_from_slice(&n.to_le_bytes());
    b
}

/// What has come: its bytes, whether every piece was in its place, and the
/// longest time between two arrivals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Came {
    /// The bytes.
    pub bytes: u64,
    /// A piece had another's number: bytes lost or doubled on the way.
    pub wrong: bool,
    /// The longest gap (the clock's units).
    pub gap: u64,
    /// When the last came.
    last: Option<u64>,
    number: u32,
}

impl Came {
    /// Nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes: 0,
            wrong: false,
            gap: 0,
            last: None,
            number: 0,
        }
    }

    /// `n` bytes went or came at `now`, only counted.
    pub fn count(&mut self, n: usize, now: u64) {
        if n > 0 {
            let last = self.last.replace(now).unwrap_or(now);
            self.gap = self.gap.max(now.saturating_sub(last));
            self.bytes += n as u64;
        }
    }

    /// `b` came at `now`.
    pub fn take(&mut self, b: &[u8], now: u64) {
        let mut at = 0;
        while at < b.len() {
            let here = self.bytes + at as u64;
            let (piece, in_it) = ((here / PIECE as u64) as u32, (here % PIECE as u64) as usize);
            if in_it < 4 {
                self.number = self.number >> 8 | u32::from(b[at]) << 24;
                self.wrong |= in_it == 3 && self.number != piece;
                at += 1;
            } else {
                at += PIECE - in_it;
            }
        }
        self.count(b.len(), now);
    }

    /// Bytes a second over `ms`.
    #[must_use]
    pub const fn rate(&self, ms: u64) -> u64 {
        self.bytes * 1000 / if ms == 0 { 1 } else { ms }
    }
}

/// The key in `url` (`.../link?k=<key>`, alone or with [`TO`] after it).
#[must_use]
pub fn key(url: &[u8]) -> Option<[u8; KEY]> {
    let at = url.windows(8).position(|w| w == b"/link?k=")? + 8;
    let key = <[u8; KEY]>::try_from(url.get(at..at + KEY)?).ok()?;
    let rest = &url[at + KEY..];
    (key.iter().all(u8::is_ascii_hexdigit) && (rest.is_empty() || rest.starts_with(TO.as_bytes())))
        .then_some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_are_counted_however_they_are_cut() {
        for cut in [1, 3, 5, 511, 512, 700] {
            let mut all = [0u8; PIECE * 5];
            for (n, o) in (0..).zip(all.as_chunks_mut::<PIECE>().0) {
                o.copy_from_slice(&piece(n));
            }
            let mut c = Came::new();
            for (t, b) in (0..).zip(all.chunks(cut)) {
                c.take(b, t * 3);
            }
            assert_eq!((c.bytes, c.wrong), (PIECE as u64 * 5, false), "{cut}");
            assert_eq!(c.gap, 3);
        }
    }

    #[test]
    fn a_lost_piece_is_seen() {
        let mut c = Came::new();
        c.take(&piece(0), 0);
        c.take(&piece(2), 1);
        assert!(c.wrong);
    }

    #[test]
    fn the_key_is_read_with_or_without_a_name_after_it() {
        const K: &[u8; 32] = b"0123456789abcdef0123456789abcdef";
        let mut u = [0u8; 80];
        let mut read = |end: &[u8]| {
            let n = 15 + 32 + end.len();
            u[..15].copy_from_slice(b"http://a/link?k");
            u[15] = b'=';
            u[16..48].copy_from_slice(K);
            u[48..48 + end.len()].copy_from_slice(end);
            key(&u[..n + 1])
        };
        assert_eq!(read(b""), Some(*K));
        assert_eq!(read(b"&to=speed-up"), Some(*K));
        assert_eq!(read(b"0"), None);
        assert_eq!(read(b"&x=1"), None);
        assert_eq!(Way::of("speed-up"), Some(Way::Up));
        assert_eq!(Way::of("speed"), None);
    }
}
