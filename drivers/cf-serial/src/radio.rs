//! A Bluetooth radio on a serial card (docs/hw/other-attachments.md
//! "Bluetooth on a card"): the standard's plain framing (H4), or the CSR
//! chips' own numbered and answered one (BCSP).
//!
//! Rule 0. Windows Mobile has a driver for each and a registry entry to say
//! which a card needs, at which speed; a card nobody wrote an entry for does
//! nothing. Ours asks the card: [`Finder`] tries each way until one answers.

use rp_drv_brf6150::{Framer, h4};

/// The longest packet either way: the type, a data header and the most a
/// radio of the time takes in one piece.
pub const MOST: usize = 1 + 4 + 1024;

/// The line to the card.
pub trait Line {
    /// A byte that came, if there is one.
    fn read(&mut self) -> Option<u8>;
    /// Whether a byte may be sent now.
    fn fits(&mut self) -> bool;
    /// Sends a byte, [`fits`](Self:fits) having said yes.
    fn send(&mut self, b: u8);
    /// Another speed, and whether the bytes carry an even parity bit:
    /// `None` when the line can't.
    fn set(&mut self, baud: u32, even: bool) -> Option<()>;
}

impl<B: rp_hal_api::RegisterBus8> Line for crate::Port<B> {
    fn read(&mut self) -> Option<u8> {
        crate::Port::read(self)
    }
    fn fits(&mut self) -> bool {
        crate::Port::fits(self)
    }
    fn send(&mut self, b: u8) {
        crate::Port::send(self, b);
    }
    fn set(&mut self, baud: u32, even: bool) -> Option<()> {
        self.set_line(baud, even)
    }
}

/// `ms` or more have passed since `since`.
const fn over(now: u32, since: u32, ms: u32) -> bool {
    now.wrapping_sub(since) >= ms
}

// BCSP's bytes and channels.
const EDGE: u8 = 0xC0;
const ESCAPE: u8 = 0xDB;
const RELIABLE: u8 = 0x80;
const SUMMED: u8 = 0x40;
const LINK: u8 = 1;
const COMMANDS: u8 = 5;
const DATA: u8 = 6;
const VOICE: u8 = 7;
/// The link's four words: a start, its answer, the settings, their answer.
const SYNC: [u8; 4] = [0xDA, 0xDC, 0xED, 0xED];
const SYNCED: [u8; 4] = [0xAC, 0xAF, 0xEF, 0xEE];
const CONF: [u8; 4] = [0xAD, 0xEF, 0xAC, 0xED];
const CONFED: [u8; 4] = [0xDE, 0xAD, 0xD0, 0xD0];
/// An unanswered packet or link word is sent again after this.
const AGAIN_MS: u32 = 250;
/// Sent so often without an answer, the radio is gone (5 s).
const TRIES: u8 = 20;

/// BCSP's check sum over `bytes`: the CCITT one, sent highest bit first.
fn sum(bytes: &[u8]) -> [u8; 2] {
    let mut s = 0xFFFFu16;
    for &b in bytes {
        s ^= u16::from(b);
        for _ in 0..8 {
            s = if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 };
        }
    }
    s.reverse_bits().to_be_bytes()
}

/// A packet on its way out, its bytes escaped as they go.
#[derive(Clone, Copy, Debug)]
struct Out<const N: usize> {
    buf: [u8; N],
    len: usize,
    /// Bytes gone, the frame's two edges counted.
    at: usize,
    half: Option<u8>,
}

impl<const N: usize> Out<N> {
    const NONE: Self = Self {
        buf: [0; N],
        len: 0,
        at: 0,
        half: None,
    };

    /// Whether some of it is on the line and some not.
    const fn going(&self) -> bool {
        self.at > 0
    }

    /// Bytes to the line while they fit: `true` once it is all out.
    fn pump(&mut self, line: &mut impl Line) -> bool {
        while line.fits() {
            if let Some(b) = self.half.take() {
                line.send(b);
                continue;
            }
            let k = self.at;
            if k == self.len + 2 {
                self.at = 0;
                return true;
            }
            self.at += 1;
            if k == 0 || k > self.len {
                line.send(EDGE);
                continue;
            }
            match self.buf[k - 1] {
                b @ (EDGE | ESCAPE) => {
                    line.send(ESCAPE);
                    self.half = Some(if b == EDGE { 0xDC } else { 0xDD });
                }
                b => line.send(b),
            }
        }
        false
    }

    /// The header for what is in `buf` from its fifth byte on.
    fn head(&mut self, flags: u8, channel: u8, data: usize) {
        self.buf[0] = flags;
        self.buf[1] = channel | (data as u8) << 4;
        self.buf[2] = (data >> 4) as u8;
        let s = self.buf[0]
            .wrapping_add(self.buf[1])
            .wrapping_add(self.buf[2]);
        self.buf[3] = !s;
        self.len = 4 + data;
    }
}

/// How the link stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Asking the radio to start.
    Sync,
    /// It started: agreeing.
    Conf,
    Up,
    /// It began again by itself, or answers no more.
    Lost,
}

/// The CSR radios' link: every packet numbered, held and sent again until
/// answered. One at a time: a card's line is no faster for more.
#[derive(Debug)]
pub struct Bcsp {
    stage: Stage,
    since: u32,
    tries: u8,
    /// The packet held until answered: its channel, 0 when there is none.
    channel: u8,
    data: usize,
    big: Out<{ MOST + 6 }>,
    /// It is all out and its answer is awaited.
    waits: bool,
    small: Out<8>,
    /// Link words owed, a bit each: [`SYNC`]'s order.
    owes: u8,
    /// An answer is owed.
    answer: bool,
    mine: u8,
    theirs: u8,
    /// What comes in, unescaped.
    rx: [u8; MOST + 6],
    n: usize,
    escaped: bool,
    /// This many of `rx` are a packet for the caller (its type first).
    ready: usize,
}

impl Bcsp {
    /// A link to be started.
    #[must_use]
    pub const fn new(now: u32) -> Self {
        Self {
            stage: Stage::Sync,
            since: now,
            tries: 0,
            channel: 0,
            data: 0,
            big: Out::NONE,
            waits: false,
            small: Out::NONE,
            owes: 1,
            answer: false,
            mine: 0,
            theirs: 0,
            rx: [0; MOST + 6],
            n: 0,
            escaped: false,
            ready: 0,
        }
    }

    fn send(&mut self, packet: &[u8]) -> bool {
        let Some((&kind, data)) = packet.split_first() else {
            return false;
        };
        let channel = match kind {
            h4::COMMAND => COMMANDS,
            h4::ACL => DATA,
            h4::SCO => VOICE,
            _ => return false,
        };
        if self.stage != Stage::Up || self.channel != 0 || data.len() >= MOST {
            return false;
        }
        self.big.buf[4..4 + data.len()].copy_from_slice(data);
        (self.channel, self.data) = (channel, data.len());
        (self.waits, self.tries) = (false, 0);
        true
    }

    /// The bytes that wait go out and what came is taken in.
    fn run(&mut self, now: u32, line: &mut impl Line) {
        // no more is read while a packet waits: the line's own flow control
        // holds the radio
        while self.ready == 0
            && let Some(b) = line.read()
        {
            self.byte(b, now);
        }
        if over(now, self.since, AGAIN_MS) {
            let due = match self.stage {
                Stage::Sync => 1,
                Stage::Conf => 4,
                Stage::Up if self.waits => {
                    self.waits = false;
                    0
                }
                _ => return self.write(now, line),
            };
            self.owes |= due;
            self.since = now;
            self.tries += 1;
            if self.tries > TRIES {
                self.stage = Stage::Lost;
            }
        }
        self.write(now, line);
    }

    fn write(&mut self, now: u32, line: &mut impl Line) {
        loop {
            if self.big.going() {
                if !self.big.pump(line) {
                    return;
                }
                self.since = now;
                if self.channel == VOICE {
                    self.channel = 0;
                } else {
                    self.waits = true;
                }
            } else if self.small.going() {
                if !self.small.pump(line) {
                    return;
                }
            } else if self.owes != 0 {
                let k = self.owes.trailing_zeros();
                self.owes &= self.owes - 1;
                let word = [SYNC, SYNCED, CONF, CONFED][k as usize & 3];
                self.small.buf[4..].copy_from_slice(&word);
                self.small.head(0, LINK, 4);
                if !self.small.pump(line) {
                    return;
                }
            } else if self.channel != 0 && !self.waits && self.stage == Stage::Up {
                let flags = match self.channel {
                    VOICE => SUMMED | self.theirs << 3,
                    _ => RELIABLE | SUMMED | self.theirs << 3 | self.mine,
                };
                self.big.head(flags, self.channel, self.data);
                let end = self.big.len;
                let s = sum(&self.big.buf[..end]);
                self.big.buf[end..end + 2].copy_from_slice(&s);
                self.big.len += 2;
                self.answer = false;
                if !self.big.pump(line) {
                    return;
                }
                // out whole at once: as the first branch has it
                self.since = now;
                if self.channel == VOICE {
                    self.channel = 0;
                } else {
                    self.waits = true;
                }
            } else if self.answer {
                self.answer = false;
                self.small.head(self.theirs << 3, 0, 0);
                if !self.small.pump(line) {
                    return;
                }
            } else {
                return;
            }
        }
    }

    fn byte(&mut self, b: u8, now: u32) {
        if b == EDGE {
            self.frame(now);
            (self.n, self.escaped) = (0, false);
            return;
        }
        let b = match (core::mem::replace(&mut self.escaped, false), b) {
            (false, ESCAPE) => {
                self.escaped = true;
                return;
            }
            (true, 0xDC) => EDGE,
            (true, 0xDD) => ESCAPE,
            (_, b) => b,
        };
        // one too long is counted on and refused at its end
        if let Some(to) = self.rx.get_mut(self.n) {
            *to = b;
        }
        self.n = self.n.saturating_add(1);
    }

    /// A frame has ended: used if it is whole.
    fn frame(&mut self, now: u32) {
        let Some(f) = self.rx.get(..self.n) else {
            return;
        };
        let [flags, a, b, c, ..] = *f else { return };
        if flags.wrapping_add(a).wrapping_add(b).wrapping_add(c) != 0xFF {
            return;
        }
        let data = usize::from(a >> 4) | usize::from(b) << 4;
        let summed = if flags & SUMMED != 0 { 2 } else { 0 };
        if f.len() != 4 + data + summed || summed == 2 && sum(&f[..4 + data]) != f[4 + data..] {
            return;
        }
        let channel = a & 15;
        if channel == LINK {
            let word = f.get(4..8).and_then(|w| w.try_into().ok());
            return self.word(word, now);
        }
        if self.stage != Stage::Up {
            return;
        }
        if self.waits && flags >> 3 & 7 == (self.mine + 1) & 7 {
            self.mine = (self.mine + 1) & 7;
            (self.waits, self.channel, self.tries) = (false, 0, 0);
        }
        if flags & RELIABLE != 0 {
            self.answer = true;
            if flags & 7 != self.theirs {
                return;
            }
            self.theirs = (self.theirs + 1) & 7;
        }
        let kind = match channel {
            COMMANDS => h4::EVENT,
            DATA => h4::ACL,
            VOICE => h4::SCO,
            _ => return,
        };
        if data > 0 && data < MOST {
            self.rx[3] = kind;
            self.ready = 1 + data;
        }
    }

    fn word(&mut self, word: Option<[u8; 4]>, now: u32) {
        match (word, self.stage) {
            // it started again by itself: what both had counted is gone
            (Some(SYNC), Stage::Up) => self.stage = Stage::Lost,
            (Some(SYNC), _) => self.owes |= 2,
            (Some(SYNCED), Stage::Sync) => {
                self.stage = Stage::Conf;
                self.owes = self.owes & !1 | 4;
                (self.since, self.tries) = (now, 0);
            }
            (Some(CONF), Stage::Conf | Stage::Up) => self.owes |= 8,
            (Some(CONFED), Stage::Conf) => {
                self.stage = Stage::Up;
                self.owes &= !4;
                self.tries = 0;
            }
            _ => {}
        }
    }
}

/// A radio found on a card, and the way it speaks.
#[allow(clippy::large_enum_variant)] // one lives, in the caller's own place
pub enum Radio {
    /// The standard's plain framing.
    Plain {
        /// What comes in.
        framer: Framer<MOST>,
        /// What goes out: its length and how much is gone.
        out: ([u8; MOST], usize, usize),
        /// A whole packet's length, not taken yet.
        ready: usize,
        /// Bytes that began no packet.
        lost: u32,
    },
    /// CSR's.
    Csr(Bcsp),
}

impl Radio {
    /// One that speaks the plain way.
    #[must_use]
    pub fn plain() -> Self {
        Self::Plain {
            framer: Framer::default(),
            out: ([0; MOST], 0, 0),
            ready: 0,
            lost: 0,
        }
    }

    /// Takes a packet to send (its type first): `false` when one is still on
    /// its way, or it is not one a radio takes.
    pub fn send(&mut self, packet: &[u8]) -> bool {
        match self {
            Self::Csr(b) => b.send(packet),
            Self::Plain { out, .. } => {
                let ours = matches!(packet, [h4::COMMAND | h4::ACL | h4::SCO, _, ..]);
                if out.1 != out.2 || packet.len() > MOST || !ours {
                    return false;
                }
                out.0[..packet.len()].copy_from_slice(packet);
                (out.1, out.2) = (packet.len(), 0);
                true
            }
        }
    }

    /// Moves what waits, both ways: called often (at 115,200 baud a byte
    /// takes 87 us, and the common part holds sixteen).
    pub fn run(&mut self, now: u32, line: &mut impl Line) {
        match self {
            Self::Csr(b) => b.run(now, line),
            Self::Plain {
                framer,
                out,
                ready,
                lost,
            } => {
                while out.2 < out.1 && line.fits() {
                    line.send(out.0[out.2]);
                    out.2 += 1;
                }
                while *ready == 0
                    && let Some(b) = line.read()
                {
                    match framer.push(b) {
                        Ok(Some(n)) if n > 1 => *ready = n,
                        Ok(_) => {}
                        Err(_) => *lost += 1,
                    }
                }
            }
        }
    }

    /// The packet that came, its type first; [`taken`](Self:taken) makes
    /// room for the next.
    #[must_use]
    pub fn packet(&self) -> Option<&[u8]> {
        match self {
            Self::Csr(b) => (b.ready > 0).then(|| &b.rx[3..3 + b.ready]),
            Self::Plain { framer, ready, .. } => (*ready > 0).then(|| framer.packet()),
        }
    }

    /// The packet has been used.
    pub const fn taken(&mut self) {
        match self {
            Self::Csr(b) => b.ready = 0,
            Self::Plain { ready, .. } => *ready = 0,
        }
    }

    /// Whether the radio may be spoken to.
    #[must_use]
    pub fn up(&self) -> bool {
        match self {
            Self::Csr(b) => b.stage == Stage::Up,
            Self::Plain { .. } => true,
        }
    }

    /// Whether it began again by itself, or answers no more: to be found
    /// again from the start.
    #[must_use]
    pub fn lost(&self) -> bool {
        matches!(self, Self::Csr(b) if b.stage == Stage::Lost)
    }
}

/// The ways tried, in turn: the speed, an even parity bit, CSR's framing.
/// The first two are Windows Mobile's own defaults.
const WAYS: [(u32, bool, bool); 6] = [
    (115_200, false, false),
    (115_200, false, true),
    (115_200, true, true),
    (57_600, false, false),
    (57_600, false, true),
    (38_400, false, false),
];
/// How long each is given: three asks of the slower kind.
const EACH_MS: u32 = 3 * AGAIN_MS;
/// The standard's reset, which every radio answers.
const RESET: [u8; 4] = [h4::COMMAND, 0x03, 0x0C, 0];

/// Looks for the way a card's radio speaks.
pub struct Finder {
    way: usize,
    since: Option<u32>,
    radio: Radio,
}

/// How the search stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Still looking.
    Looking,
    /// The radio answered, at this speed.
    Yes(u32),
    /// No radio answers any way.
    No,
}

impl Default for Finder {
    fn default() -> Self {
        Self {
            way: 0,
            since: None,
            radio: Radio::plain(),
        }
    }
}

impl Finder {
    /// A step of the search.
    pub fn run(&mut self, now: u32, line: &mut impl Line) -> Found {
        let Some(&(baud, even, csr)) = WAYS.get(self.way) else {
            return Found::No;
        };
        let since = *self.since.get_or_insert_with(|| {
            // (a speed the line can't make goes by like one unanswered)
            let _ = line.set(baud, even);
            self.radio = if csr {
                Radio::Csr(Bcsp::new(now))
            } else {
                let mut r = Radio::plain();
                r.send(&RESET);
                r
            };
            now
        });
        self.radio.run(now, line);
        let yes = match self.radio.packet() {
            // the reset's own answer, whatever its credit
            Some(p) => !csr && matches!(p, [h4::EVENT, 0x0E, _, _, 0x03, 0x0C, ..]),
            None => csr && self.radio.up(),
        };
        if self.radio.packet().is_some() {
            self.radio.taken();
        }
        if yes {
            return Found::Yes(baud);
        }
        if over(now, since, EACH_MS) {
            self.way += 1;
            self.since = None;
        }
        Found::Looking
    }

    /// The radio found, ready to be spoken to.
    #[must_use]
    pub fn found(self) -> Radio {
        self.radio
    }
}
