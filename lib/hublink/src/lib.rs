//! LegacySync's one connection for Music (K12, R786;
//! docs/design/spotify.md "One connection"): the PC sends the sound, the
//! library's pages, covers and what is playing; the X51v sends short lines
//! (a page wanted, play this, pause). The same code at both ends.
//!
//! Rule 0. A streaming app opens a connection a purpose: the sound, the
//! library, the remote control, the covers, and a secure one costs the
//! X51v a handshake's curve sums and a session's RAM each. Ours carries all
//! of it in one, the sound ahead of the rest in pieces small enough that a
//! page or a cover never holds a frame of it back, and the X51v takes the
//! pieces where they lie, copying nothing and holding no whole message.

#![forbid(unsafe_code)]
#![no_std]

pub mod live;
pub mod near;
pub mod raw;
pub mod screen;

/// [`Do::Able`]: its screen ([`Kind::Screen`]).
pub const ABLE_SCREEN: u8 = 2;

/// What a piece carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// ADTS frames of AAC, whole ones.
    Sound,
    /// A library page's lines (LegacySync's `library::lines`).
    Page,
    /// What is playing ([`State`]'s line).
    State,
    /// A cover, a JPEG.
    Cover,
    /// An ask refused: why, in words for the screen.
    No,
    /// The organizer's log wanted from this place ([`live`]).
    Want,
    /// What the PC added to the organizer's log ([`live`]).
    Log,
    /// What the PC holds of the recording last offered (`rec`): its
    /// count of bytes, four, little-endian; the size offered: all of it.
    Have,
    /// The X51v's screen wanted ([`screen`]), or not any more: one byte.
    /// Said only to an X51v that said it is able ([`Do::Able`]).
    Screen,
}

impl Kind {
    const fn byte(self) -> u8 {
        match self {
            Self::Sound => b'A',
            Self::Page => b'L',
            Self::State => b'S',
            Self::Cover => b'C',
            Self::No => b'E',
            Self::Want => b'W',
            Self::Log => b'G',
            Self::Have => b'H',
            Self::Screen => b'V',
        }
    }

    const fn of(b: u8) -> Option<Self> {
        Some(match b {
            b'A' => Self::Sound,
            b'L' => Self::Page,
            b'S' => Self::State,
            b'C' => Self::Cover,
            b'E' => Self::No,
            b'W' => Self::Want,
            b'G' => Self::Log,
            b'H' => Self::Have,
            b'V' => Self::Screen,
            _ => return None,
        })
    }
}

/// A piece's header: its kind, the ask it answers (0: none), whether the
/// message ends with it, its length.
pub const HEAD: usize = 5;

/// The longest piece: 40 ms of the sound at 192 kbit/s, so nothing holds
/// the sound back longer than that on a link just fast enough for it.
pub const PIECE: usize = 1024;

/// The header of a piece of `len` bytes (at most [`PIECE`]).
#[must_use]
pub const fn head(kind: Kind, ask: u8, last: bool, len: usize) -> [u8; HEAD] {
    debug_assert!(len <= PIECE);
    let l = (len as u16).to_le_bytes();
    [kind.byte(), ask, last as u8, l[0], l[1]]
}

/// The stream was not one of ours (or lost its place): the connection is
/// over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad;

/// Part of a message, where it lies in the bytes received.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part<'a> {
    /// What it carries.
    pub kind: Kind,
    /// The ask it answers (0: none).
    pub ask: u8,
    /// Its bytes (none: an empty message's end).
    pub data: &'a [u8],
    /// Whether the message ends with them.
    pub end: bool,
}

/// The receiving end: bytes in as they come, parts of messages out.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    head: [u8; HEAD],
    n: usize,
    left: usize,
}

impl Parts {
    /// Nothing received yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            head: [0; HEAD],
            n: 0,
            left: 0,
        }
    }

    /// The next part in `b`, and how many of its bytes are done with
    /// (`None`: all of them, no part whole yet).
    ///
    /// # Errors
    /// Not our stream.
    pub fn next<'a>(&mut self, b: &'a [u8]) -> Result<(usize, Option<Part<'a>>), Bad> {
        let mut at = 0;
        while self.n < HEAD {
            let Some(&v) = b.get(at) else {
                return Ok((at, None));
            };
            self.head[self.n] = v;
            (self.n, at) = (self.n + 1, at + 1);
            if self.n == HEAD {
                let h = self.head;
                self.left = usize::from(u16::from_le_bytes([h[3], h[4]]));
                if Kind::of(h[0]).is_none() || h[2] > 1 || self.left > PIECE {
                    // (stays bad: the place in the stream is lost)
                    self.n = HEAD - 1;
                    return Err(Bad);
                }
            }
        }
        let kind = Kind::of(self.head[0]).ok_or(Bad)?;
        let k = self.left.min(b.len() - at);
        if k == 0 && self.left > 0 {
            return Ok((at, None));
        }
        self.left -= k;
        let done = self.left == 0;
        if done {
            self.n = 0;
        }
        Ok((
            at + k,
            Some(Part {
                kind,
                ask: self.head[1],
                data: &b[at..at + k],
                end: done && self.head[2] == 1,
            }),
        ))
    }
}

/// What the X51v asks or tells the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do<'a> {
    /// The sound wanted, or not (a page is read in silence).
    Sound(bool),
    /// A library page, by its query (`l=songs&from=50`).
    Page(&'a str),
    /// A cover, by its address.
    Cover(&'a str),
    /// Something played: its URI, from its place in `of` ("": alone).
    Play {
        /// What to play.
        uri: &'a str,
        /// The album or playlist it is one of.
        of: &'a str,
    },
    /// On from a pause.
    Resume,
    /// Held.
    Pause,
    /// The next song.
    Next,
    /// The one before.
    Prev,
    /// To this many ms into the song.
    Seek(u32),
    /// Songs in any order, or in theirs.
    Shuffle(bool),
    /// 0 off, 1 the whole list, 2 the one song.
    Repeat(u8),
    /// Added to what plays next.
    Queue(&'a str),
    /// A song kept: in the playlist `to`, or the liked songs (`liked`).
    /// Answered with the page of that list it stands on.
    Add {
        /// The song.
        uri: &'a str,
        /// The playlist's URI, or `liked`.
        to: &'a str,
    },
    /// The X51v's organizer stands here, on the card of this number
    /// ([`live`]).
    Stand {
        /// Its place.
        at: live::Stand,
        /// The card's serial number.
        card: u32,
    },
    /// Its log from this byte on ([`live::words`]).
    Tail {
        /// Where these bytes start.
        from: u32,
        /// They, as text.
        data: &'a str,
    },
    /// What this X51v can be asked for unasked, said at each connection, a
    /// bit each ([`ABLE_SCREEN`]; 1 is kept for its files, R828). An older LegacySync refuses the
    /// line by its number, and nothing waits for that.
    Able(u8),
    /// A screen recording on the X51v's card offered (R842): its name
    /// with each space as `%20`, its size. Answered by [`Kind::Have`].
    Rec {
        /// Its name.
        name: &'a str,
        /// Its size in bytes.
        size: u32,
    },
    /// Its bytes from this one on ([`live::words`], [`live::BITE`] at
    /// most), after the PC said it has up to there.
    Bit {
        /// Where these bytes start.
        from: u32,
        /// They, as text.
        data: &'a str,
    },
    /// The X51v's battery.
    Battery {
        /// In percent.
        level: u8,
        /// On the dock's power.
        dock: bool,
    },
}

/// The longest line [`Do::line`] writes.
pub const LINE: usize = 384;

/// Text put into a fixed buffer, refused whole past its end.
struct Put<'a>(&'a mut [u8], usize);

impl Put<'_> {
    fn text(&mut self, s: &str) -> Option<()> {
        let to = self.0.get_mut(self.1..self.1 + s.len())?;
        to.copy_from_slice(s.as_bytes());
        self.1 += s.len();
        Some(())
    }

    fn num(&mut self, mut v: u32) -> Option<()> {
        let (mut b, mut i) = ([0u8; 10], 10);
        loop {
            i -= 1;
            b[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.text(core::str::from_utf8(&b[i..]).ok()?)
    }
}

impl<'a> Do<'a> {
    /// The line for ask `n` into `out`: its length (`None`: it doesn't fit,
    /// or a word of it holds a space or a control byte).
    #[must_use]
    pub fn line(&self, n: u8, out: &mut [u8]) -> Option<usize> {
        let mut p = Put(out, 0);
        p.num(n.into())?;
        if let Self::Stand { at, card } = *self {
            p.text(" stand")?;
            for v in [at[0], at[1], at[2], card] {
                p.text(" ")?;
                p.num(v)?;
            }
            p.text("\n")?;
            return Some(p.1);
        }
        let (verb, words, num) = match *self {
            Self::Sound(on) => (" sound", [""; 2], Some(on.into())),
            Self::Page(q) => (" page", [q, ""], None),
            Self::Cover(u) => (" cover", [u, ""], None),
            Self::Play { uri, of } => (" play", [uri, of], None),
            Self::Resume => (" resume", [""; 2], None),
            Self::Pause => (" pause", [""; 2], None),
            Self::Next => (" next", [""; 2], None),
            Self::Prev => (" prev", [""; 2], None),
            Self::Seek(ms) => (" seek", [""; 2], Some(ms)),
            Self::Shuffle(on) => (" shuffle", [""; 2], Some(on.into())),
            Self::Repeat(how) => (" repeat", [""; 2], Some(how.into())),
            Self::Able(what) => (" able", [""; 2], Some(what.into())),
            Self::Queue(u) => (" queue", [u, ""], None),
            Self::Add { uri, to } => (" add", [uri, to], None),
            Self::Tail { from, data } => (" tail", [data, ""], Some(from)),
            Self::Rec { name, size } => (" rec", [name, ""], Some(size)),
            Self::Bit { from, data } => (" bit", [data, ""], Some(from)),
            Self::Battery { level, dock } => (
                " battery",
                [if dock { "dock" } else { "own" }, ""],
                Some(level.into()),
            ),
            Self::Stand { .. } => return None,
        };
        p.text(verb)?;
        for w in words {
            if w.bytes().any(|b| b <= b' ' || b == 0x7F) {
                return None;
            }
            if !w.is_empty() {
                p.text(" ")?;
                p.text(w)?;
            }
        }
        if let Some(v) = num {
            p.text(" ")?;
            p.num(v)?;
        }
        p.text("\n")?;
        Some(p.1)
    }

    /// Ask `n` read back from its line (without the line's end).
    #[must_use]
    pub fn read(line: &'a str) -> Option<(u8, Self)> {
        let mut f = line.split(' ');
        let n = f.next()?.parse().ok()?;
        let verb = f.next()?;
        let mut word = || f.next().filter(|w| !w.is_empty());
        let on = |w: Option<&str>| match w {
            Some("0") => Some(false),
            Some("1") => Some(true),
            _ => None,
        };
        let d = match verb {
            "sound" => Self::Sound(on(word())?),
            "page" => Self::Page(word()?),
            "cover" => Self::Cover(word()?),
            "play" => Self::Play {
                uri: word()?,
                of: word().unwrap_or(""),
            },
            "resume" => Self::Resume,
            "pause" => Self::Pause,
            "next" => Self::Next,
            "prev" => Self::Prev,
            "seek" => Self::Seek(word()?.parse().ok()?),
            "shuffle" => Self::Shuffle(on(word())?),
            "repeat" => Self::Repeat(word()?.parse().ok().filter(|&r: &u8| r < 3)?),
            "able" => Self::Able(word()?.parse().ok()?),
            "queue" => Self::Queue(word()?),
            "add" => Self::Add {
                uri: word()?,
                to: word()?,
            },
            "stand" => {
                let mut num = || word()?.parse().ok();
                Self::Stand {
                    at: [num()?, num()?, num()?],
                    card: num()?,
                }
            }
            "tail" => Self::Tail {
                data: word()?,
                from: word()?.parse().ok()?,
            },
            "rec" => Self::Rec {
                name: word()?,
                size: word()?.parse().ok()?,
            },
            "bit" => Self::Bit {
                data: word()?,
                from: word()?.parse().ok()?,
            },
            "battery" => Self::Battery {
                dock: match word()? {
                    "dock" => true,
                    "own" => false,
                    _ => return None,
                },
                level: word()?.parse().ok().filter(|&l: &u8| l <= 100)?,
            },
            _ => return None,
        };
        f.next().is_none().then_some((n, d))
    }
}

/// What is playing, as one line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State<'a> {
    /// Whether the player is signed in and there.
    pub there: bool,
    /// Whether it plays (else: paused or stopped).
    pub playing: bool,
    /// Where in the song, ms, as the line was written.
    pub at: u32,
    /// The song's length, ms.
    pub long: u32,
    /// Songs in any order.
    pub shuffle: bool,
    /// As [`Do::Repeat`].
    pub repeat: u8,
    /// The song's URI ("": none).
    pub uri: &'a str,
    /// Its name.
    pub name: &'a str,
    /// Its artists.
    pub by: &'a str,
    /// Its album.
    pub album: &'a str,
    /// Its cover's address.
    pub cover: &'a str,
}

impl<'a> State<'a> {
    /// The line into `out`: its length (`None`: it doesn't fit, or a text
    /// holds a tab or a line's end).
    #[must_use]
    pub fn line(&self, out: &mut [u8]) -> Option<usize> {
        let mut p = Put(out, 0);
        for v in [
            self.there.into(),
            self.playing.into(),
            self.at,
            self.long,
            self.shuffle.into(),
            self.repeat.into(),
        ] {
            p.num(v)?;
            p.text("\t")?;
        }
        for (i, t) in [self.uri, self.name, self.by, self.album, self.cover]
            .into_iter()
            .enumerate()
        {
            if t.bytes().any(|b| b < b' ') {
                return None;
            }
            if i > 0 {
                p.text("\t")?;
            }
            p.text(t)?;
        }
        Some(p.1)
    }

    /// The state read back from its line.
    #[must_use]
    pub fn read(line: &'a str) -> Option<Self> {
        let mut f = line.split('\t');
        let mut num = || f.next()?.parse::<u32>().ok();
        let (there, playing, at, long) = (num()?, num()?, num()?, num()?);
        let (shuffle, repeat) = (num()?, num()?);
        let mut text = || f.next();
        let s = Self {
            there: there != 0,
            playing: playing != 0,
            at,
            long,
            shuffle: shuffle != 0,
            repeat: u8::try_from(repeat).ok().filter(|&r| r < 3)?,
            uri: text()?,
            name: text()?,
            by: text()?,
            album: text()?,
            cover: text()?,
        };
        f.next().is_none().then_some(s)
    }
}

#[cfg(test)]
extern crate std;
#[cfg(test)]
mod tests;
