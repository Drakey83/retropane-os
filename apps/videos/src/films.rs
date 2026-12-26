//! The films as the shell lists them, and the one playing, read from its
//! answers (`rp_player::filmwords` writes them; docs/design/videos-rule0.md).

use rp_app::Text;

/// Films held: as many as the shell lists.
pub const MOST: usize = 200;

/// What a row says of its film.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Known {
    /// Not looked at yet.
    NotYet,
    /// It plays: its picture's size, pictures a second, its length (s).
    Plays((u16, u16), u16, u32),
    /// It can't, and why.
    No(Text<48>),
}

/// One film.
#[derive(Clone, Copy)]
pub struct Film {
    /// The shell's number for it.
    pub n: u8,
    /// Its small picture is kept.
    pub pictured: bool,
    /// What is known of it.
    pub known: Known,
    /// Its name, without the file's ending.
    pub name: Text<48>,
}

impl Film {
    pub const NONE: Self = Self {
        n: 0,
        pictured: false,
        known: Known::NotYet,
        name: Text::EMPTY,
    };

    /// A line of the list: `n|+|seconds|w|h|a second|name`, `n|-|?|name`,
    /// `n|-|!why|name`.
    fn read(line: &[u8]) -> Option<Self> {
        let mut parts = line.splitn(4, |&c| c == b'|');
        let n = number(parts.next()?)?.try_into().ok()?;
        let pictured = parts.next()? == b"+";
        let what = parts.next()?;
        let rest = parts.next()?;
        let (known, name) = match what.split_first()? {
            (b'?', _) => (Known::NotYet, rest),
            (b'!', why) => (Known::No(Text::of(why)), rest),
            _ => {
                let mut more = rest.splitn(4, |&c| c == b'|');
                let mut small = || number(more.next()?)?.try_into().ok();
                let (w, h, rate) = (small()?, small()?, small()?);
                (Known::Plays((w, h), rate, number(what)?), more.next()?)
            }
        };
        let end = name.iter().rposition(|&c| c == b'.').filter(|&k| k > 0);
        Some(Self {
            n,
            pictured,
            known,
            name: Text::of(&name[..end.unwrap_or(name.len())]),
        })
    }
}

/// The list, read a part at a time.
pub struct Films {
    pub films: [Film; MOST],
    pub n: usize,
    /// The shell still looks for films.
    pub looking: bool,
    /// The list's version read, and the row the next part starts at (None:
    /// all read).
    version: u32,
    next: Option<usize>,
    /// The first part has been answered.
    pub read: bool,
}

impl Films {
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Films {
            films: @each Film::NONE,
            n: 0,
            looking: true,
            version: 0,
            next: Some(0),
            read: false,
        })
    }

    /// The part to ask for.
    pub const fn wants(&self) -> Option<usize> {
        self.next
    }

    /// The shell's list is at `version`: read again when it moved on.
    pub fn at_version(&mut self, version: u32) {
        if self.next.is_none() && version != self.version {
            self.next = Some(0);
        }
    }

    /// A part: `total looking version`, then the films from the row asked.
    pub fn take(&mut self, from: usize, body: &[u8]) {
        let mut lines = body.split(|&c| c == b'\n');
        let mut head = lines.next().unwrap_or(&[]).split(|&c| c == b' ');
        let mut word = || head.next().and_then(number).unwrap_or(0);
        let total = (word() as usize).min(MOST);
        self.looking = word() != 0;
        self.version = word();
        self.read = true;
        let mut at = from;
        for f in lines.filter_map(Film::read) {
            if at < total {
                self.films[at] = f;
                at += 1;
            }
        }
        self.n = total.min(if at > from { at.max(self.n) } else { from });
        self.next = (at > from && at < total).then_some(at);
    }

    /// The part asked for did not come: not asked for again until the list
    /// moves on.
    pub fn failed(&mut self) {
        self.next = None;
        self.looking = false;
        self.read = true;
    }

    /// The row of film `n`.
    pub fn row_of(&self, n: u8) -> Option<usize> {
        self.films[..self.n].iter().position(|f| f.n == n)
    }

    /// Film `n`.
    pub fn film(&self, n: u8) -> Option<&Film> {
        self.films[..self.n].iter().find(|f| f.n == n)
    }
}

/// How the film stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// None is open.
    None,
    /// Being opened, or sought in.
    Opening,
    Playing,
    Held,
    /// Its end is up.
    Over,
    /// It can't be played.
    Failed,
}

/// The film as the shell last said: `phase n ms length full version`, and
/// on a second line why it failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub phase: Phase,
    pub n: u8,
    /// Where it is and how long it is (ms).
    pub at: u32,
    pub length: u32,
    /// The full screen is up.
    pub full: bool,
    pub version: u32,
    pub why: Text<48>,
}

impl State {
    pub const NONE: Self = Self {
        phase: Phase::None,
        n: 0,
        at: 0,
        length: 0,
        full: false,
        version: 0,
        why: Text::EMPTY,
    };

    pub fn read(body: &[u8]) -> Option<Self> {
        let mut lines = body.splitn(2, |&c| c == b'\n');
        let mut words = lines.next()?.split(|&c| c == b' ');
        let phase = match words.next()? {
            b"-" => Phase::None,
            b"o" => Phase::Opening,
            b"p" => Phase::Playing,
            b"h" => Phase::Held,
            b"e" => Phase::Over,
            b"x" => Phase::Failed,
            _ => return None,
        };
        let mut word = || words.next().and_then(number);
        Some(Self {
            phase,
            n: word()?.try_into().ok()?,
            at: word()?,
            length: word()?,
            full: word()? != 0,
            version: word()?,
            why: Text::of(lines.next().unwrap_or(b"")),
        })
    }
}

/// `s` as a number.
pub fn number(s: &[u8]) -> Option<u32> {
    core::str::from_utf8(s).ok()?.parse().ok()
}

/// Words put together, cut at `N` bytes.
pub struct Line<const N: usize>(pub Text<N>);

impl<const N: usize> Line<N> {
    pub const NEW: Self = Self(Text::EMPTY);

    pub fn s(mut self, s: &[u8]) -> Self {
        self.0.push(s);
        self
    }
    pub fn n(mut self, n: u32) -> Self {
        let mut d = [0u8; 10];
        let mut at = d.len();
        let mut n = n;
        loop {
            at -= 1;
            d[at] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        self.0.push(&d[at..]);
        self
    }
    fn two(self, n: u32) -> Self {
        let s = if n < 10 { self.s(b"0") } else { self };
        s.n(n)
    }
    /// `secs` as 4:52 or 1:04:52.
    pub fn time(self, secs: u32) -> Self {
        let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        let l = if h > 0 {
            self.n(h).s(b":").two(m)
        } else {
            self.n(m)
        };
        l.s(b":").two(s)
    }
}
