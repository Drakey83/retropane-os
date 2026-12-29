//! The link through a serial cradle (docs/hw/serial.md "The serial port"):
//! a stream of bytes each way, whole and in order, over a line that may lose
//! or spoil any of them. The same code at both ends.
//!
//! Rule 0. ActiveSync ran a modem's protocol (PPP) under the internet's own
//! over this cradle, at the one speed set in the registry on both sides:
//! forty bytes of headers a packet, and nothing at all when the two speeds
//! differ. Ours has eight, begins at a speed every port has, and climbs by
//! trying: a faster speed is kept only while whole frames come through it.
//! What was sent is sent again from the first byte missing, so the PC's USB
//! adapters, slow to answer, don't leave the line idle.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The speeds, slowest first: every port has the first, and the X51v's own
/// divides its clock to each.
pub const SPEEDS: [u32; 4] = [115_200, 230_400, 460_800, 921_600];

/// Bytes on their way, each way, at most: 44 ms of the fastest line, longer
/// than an adapter takes to answer. A power of two.
pub const RING: usize = 4096;
/// The most data in a frame: at the slowest speed a page waits 23 ms for the
/// one ahead of it.
const MOST: usize = 256;
/// The kind, the place, the answer, the length (less one), two of check sum.
const HEAD: usize = 6;
const FRAME: usize = HEAD + MOST + 2;

const EDGE: u8 = 0xC0;
const ESCAPE: u8 = 0xDB;

/// An answer wanted (a sign of life, and how the other end is found).
const HELLO: u8 = 1;
const ANSWER: u8 = 2;
const DATA: u8 = 3;
/// A speed asked for, and agreed: the last thing said at the old one.
const FASTER: u8 = 4;
const AGREED: u8 = 5;
/// A piece is missing: the answer's place on is wanted again at once.
const GAP: u8 = 6;

/// Looked for this often while nobody is there.
const LOOK_MS: u32 = 500;
/// With nothing to say, a hello this often.
const IDLE_MS: u32 = 2_000;
/// Nothing whole heard for this long: nobody is there.
const GONE_MS: u32 = 5_000;
/// A new speed proves itself in this time or is let go.
const TRIAL_MS: u32 = 600;
/// What is not answered this long after the last of it went is sent again:
/// an adapter's 16 ms each way, and the frame being sent there.
const AGAIN_MS: u32 = 80;
/// Tried and failed this often, a speed is let go for good (once may be the
/// one frame lost).
const TRIES: u8 = 2;
/// Asked for and not agreed this often, it is one the other end hasn't.
const ASKS: u8 = 6;
/// Bad frames in a row that say a speed is too fast after all.
const BAD: u8 = 6;

/// The line at one end.
pub trait Line {
    /// A byte that came, if there is one.
    fn read(&mut self) -> Option<u8>;
    /// Whether a byte may be sent now.
    fn fits(&mut self) -> bool;
    /// Sends a byte, [`fits`](Self:fits) having said yes.
    fn send(&mut self, b: u8);
    /// Whether everything sent has left (a speed is changed only then).
    fn drained(&mut self) -> bool;
    /// Whether the port has this speed of [`SPEEDS`].
    fn has(&self, baud: u32) -> bool;
    /// Another speed, one it [`has`](Self:has).
    fn speed(&mut self, baud: u32);
}

const fn over(now: u32, since: u32, ms: u32) -> bool {
    now.wrapping_sub(since) >= ms
}

fn sum(bytes: impl Iterator<Item = u8>) -> u16 {
    bytes.fold(0xFFFF, |s, b| {
        // the X.25 sum, a byte at a time without a table
        let x = (s ^ u16::from(b)) as u8;
        let x = x ^ x << 4;
        s >> 8 ^ u16::from(x) << 8 ^ u16::from(x) << 3 ^ u16::from(x) >> 4
    })
}

/// Bytes kept in order, by their place in the stream.
#[derive(Debug)]
struct Ring {
    b: [u8; RING],
    /// The place of the first kept, and of the next to come.
    from: u16,
    to: u16,
}

impl Ring {
    const NEW: Self = Self {
        b: [0; RING],
        from: 0,
        to: 0,
    };

    const fn len(&self) -> usize {
        self.to.wrapping_sub(self.from) as usize
    }

    fn at(&self, place: u16) -> u8 {
        self.b[usize::from(place) % RING]
    }

    fn push(&mut self, bytes: &[u8]) -> usize {
        let n = bytes.len().min(RING - self.len());
        for &b in &bytes[..n] {
            self.b[usize::from(self.to) % RING] = b;
            self.to = self.to.wrapping_add(1);
        }
        n
    }
}

/// A frame on its way out.
#[derive(Clone, Copy, Debug)]
struct Out {
    b: [u8; FRAME],
    len: usize,
    at: usize,
    half: Option<u8>,
}

/// How the end stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Nobody heard.
    Alone,
    Up,
    /// At a new speed since then, nothing whole heard at it yet.
    Trial(u32),
}

/// One end of the link.
#[derive(Debug)]
pub struct Link {
    stage: Stage,
    /// This end asks for the speeds (one of the two does: the device).
    leads: bool,
    /// The speed now, and the fastest still worth trying (indices).
    speed: usize,
    top: usize,
    out: Ring,
    into: Ring,
    /// The next place to send from.
    next: u16,
    /// Since the last of what is out was sent, or part of it answered.
    sent_at: u32,
    heard: u32,
    said: u32,
    /// Owed: a hello, an answer, a speed asked for or agreed.
    owes: Option<u8>,
    asked: u32,
    asks: u8,
    failed: [u8; SPEEDS.len()],
    /// The gap at this place has been sent again already.
    filled: Option<u16>,
    frame: Out,
    /// A speed to change to once the frame agreeing has left.
    change: Option<usize>,
    rx: [u8; FRAME],
    n: usize,
    escaped: bool,
    bad: u8,
    /// Bytes sent again, for the log.
    again: u32,
    began: bool,
}

impl Link {
    /// An end nobody has spoken to; the device's `leads`.
    #[must_use]
    pub const fn new(leads: bool) -> Self {
        Self {
            stage: Stage::Alone,
            leads,
            speed: 0,
            top: SPEEDS.len() - 1,
            out: Ring::NEW,
            into: Ring::NEW,
            next: 0,
            sent_at: 0,
            heard: 0,
            said: 0,
            owes: None,
            asked: 0,
            asks: 0,
            failed: [0; SPEEDS.len()],
            filled: None,
            frame: Out {
                b: [0; FRAME],
                len: 0,
                at: 0,
                half: None,
            },
            change: None,
            rx: [0; FRAME],
            n: 0,
            escaped: false,
            bad: 0,
            again: 0,
            began: false,
        }
    }

    /// Whether the other end is there.
    #[must_use]
    pub fn up(&self) -> bool {
        self.stage != Stage::Alone
    }

    /// The line's speed now.
    #[must_use]
    pub const fn baud(&self) -> u32 {
        SPEEDS[self.speed]
    }

    /// Bytes sent a second time, so far.
    #[must_use]
    pub const fn again(&self) -> u32 {
        self.again
    }

    /// As much of `bytes` as there is room for goes on its way: how many
    /// (none while nobody is there).
    pub fn write(&mut self, bytes: &[u8]) -> usize {
        if self.up() { self.out.push(bytes) } else { 0 }
    }

    /// Whether everything written has reached the other end.
    #[must_use]
    pub const fn settled(&self) -> bool {
        self.out.len() == 0
    }

    /// What came, into `to`: how many bytes.
    pub fn read(&mut self, to: &mut [u8]) -> usize {
        let n = to.len().min(self.into.len());
        for t in &mut to[..n] {
            *t = self.into.at(self.into.from);
            self.into.from = self.into.from.wrapping_add(1);
        }
        n
    }

    /// Everything as it was before anyone was heard; what waited is gone, as
    /// on a cable pulled out.
    fn alone(&mut self, line: &mut impl Line) {
        let (leads, again) = (self.leads, self.again);
        *self = Self::new(leads);
        self.again = again;
        self.began = true;
        line.speed(SPEEDS[0]);
    }

    fn change_speed(&mut self, k: usize, now: u32, line: &mut impl Line) {
        line.speed(SPEEDS[k]);
        self.speed = k;
        self.asks = 0;
        self.filled = None;
        self.stage = Stage::Trial(now);
        (self.n, self.escaped, self.bad) = (0, false, 0);
        self.next = self.out.from;
        self.owes = Some(HELLO);
    }

    /// Back to the first speed: the one now has failed.
    fn slower(&mut self, now: u32, line: &mut impl Line) {
        self.failed[self.speed] += 1;
        if self.failed[self.speed] >= TRIES {
            self.top = self.top.min(self.speed.saturating_sub(1));
        }
        self.change_speed(0, now, line);
    }

    /// Everything due: called every few milliseconds.
    pub fn run(&mut self, now: u32, line: &mut impl Line) {
        if !self.began {
            self.alone(line);
            (self.said, self.heard) = (now.wrapping_sub(LOOK_MS), now);
        }
        while let Some(b) = line.read() {
            self.byte(b, now, line);
        }
        if self.up() && over(now, self.heard, GONE_MS) {
            self.alone(line);
            self.said = now;
            return;
        }
        match self.stage {
            Stage::Trial(since) if self.speed > 0 && over(now, since, TRIAL_MS) => {
                self.slower(now, line);
            }
            Stage::Up if self.speed > 0 && self.bad >= BAD => self.slower(now, line),
            _ => {}
        }
        // the lead's next speed, once the one now is good
        if self.leads
            && self.stage == Stage::Up
            && self.speed < self.top
            && self.change.is_none()
            && self.owes.is_none()
            && over(now, self.asked, 2 * AGAIN_MS)
        {
            self.asked = now;
            self.asks += 1;
            if self.asks > ASKS || !line.has(SPEEDS[self.speed + 1]) {
                self.top = self.speed;
            } else {
                self.owes = Some(FASTER);
            }
        }
        let quiet = match self.stage {
            Stage::Alone => LOOK_MS,
            Stage::Trial(_) => AGAIN_MS,
            Stage::Up => IDLE_MS,
        };
        if self.owes.is_none() && over(now, self.said, quiet) {
            self.owes = Some(HELLO);
        }
        if self.next != self.out.from && over(now, self.sent_at, AGAIN_MS) {
            self.again += u32::from(self.next.wrapping_sub(self.out.from));
            self.next = self.out.from;
        }
        self.pump(now, line);
    }

    fn pump(&mut self, now: u32, line: &mut impl Line) {
        loop {
            while self.frame.len > 0 {
                if !line.fits() {
                    return;
                }
                self.put(line);
                if self.frame.len == 0 {
                    self.sent_at = now;
                }
            }
            if let Some(k) = self.change.filter(|_| self.owes != Some(AGREED)) {
                if !line.drained() {
                    return;
                }
                self.change = None;
                self.change_speed(k, now, line);
            }
            // on the way at most what the line carries in 100 ms
            let most = (SPEEDS[self.speed] / 100).min(RING as u32) as u16;
            let going = self.next.wrapping_sub(self.out.from);
            let left = self
                .out
                .to
                .wrapping_sub(self.next)
                .min(most.saturating_sub(going));
            let kind = match self.owes.take() {
                // data answers too, and proves the line as well
                Some(ANSWER | HELLO) if left > 0 && self.stage == Stage::Up => DATA,
                Some(k) => k,
                None if left > 0 && self.stage == Stage::Up => DATA,
                None => return,
            };
            self.said = now;
            self.make(kind, left);
        }
    }

    /// A frame of `kind` made ready.
    fn make(&mut self, kind: u8, left: u16) {
        let b = &mut self.frame.b;
        b[0] = kind;
        b[1..3].copy_from_slice(&self.next.to_le_bytes());
        b[3..5].copy_from_slice(&self.into.to.to_le_bytes());
        b[5] = match kind {
            FASTER => (self.speed + 1) as u8,
            AGREED => self.change.unwrap_or(0) as u8,
            _ => 0,
        };
        let mut n = HEAD;
        if kind == DATA {
            let k = usize::from(left).min(MOST);
            b[5] = (k - 1) as u8;
            for to in &mut b[HEAD..HEAD + k] {
                *to = self.out.at(self.next);
                self.next = self.next.wrapping_add(1);
            }
            n += k;
        }
        let s = sum(b[..n].iter().copied());
        b[n..n + 2].copy_from_slice(&s.to_le_bytes());
        (self.frame.len, self.frame.at) = (n + 2, 0);
    }

    /// The frame's next byte to the line.
    fn put(&mut self, line: &mut impl Line) {
        let f = &mut self.frame;
        if let Some(b) = f.half.take() {
            line.send(b);
            return;
        }
        let k = f.at;
        f.at += 1;
        if k == 0 || k > f.len {
            if k > 0 {
                f.len = 0;
            }
            line.send(EDGE);
            return;
        }
        match f.b[k - 1] {
            b @ (EDGE | ESCAPE) => {
                line.send(ESCAPE);
                f.half = Some(b ^ 0x20);
            }
            b => line.send(b),
        }
    }

    fn byte(&mut self, b: u8, now: u32, line: &mut impl Line) {
        match b {
            EDGE => {
                let n = core::mem::take(&mut self.n);
                self.escaped = false;
                if n > 0 && !self.whole(n, now, line) {
                    self.bad = self.bad.saturating_add(1);
                }
            }
            ESCAPE => self.escaped = true,
            _ => {
                let b = if core::mem::take(&mut self.escaped) {
                    b ^ 0x20
                } else {
                    b
                };
                if let Some(to) = self.rx.get_mut(self.n) {
                    *to = b;
                }
                self.n = (self.n + 1).min(FRAME + 1);
            }
        }
    }

    /// `n` bytes between two edges: `false` when they are no frame.
    fn whole(&mut self, n: usize, now: u32, line: &mut impl Line) -> bool {
        if !(HEAD + 2..=FRAME).contains(&n) {
            return false;
        }
        let f = self.rx;
        let body = n - 2;
        if sum(f[..body].iter().copied()) != u16::from_le_bytes([f[body], f[body + 1]]) {
            return false;
        }
        let place = u16::from_le_bytes([f[1], f[2]]);
        let answer = u16::from_le_bytes([f[3], f[4]]);
        let data = if f[0] == DATA {
            usize::from(f[5]) + 1
        } else {
            0
        };
        if body != HEAD + data || !(HELLO..=GAP).contains(&f[0]) {
            return false;
        }
        if self.stage == Stage::Alone && (place, answer) != (0, 0) {
            // in the middle of a talk with one that is gone: it finds out
            // by its own watch, and begins again
            return true;
        }
        let got = answer.wrapping_sub(self.out.from);
        if usize::from(got) > self.out.len() {
            // it has begun again, and what we hold it never asked for
            self.alone(line);
            self.said = now;
            return true;
        }
        if self.stage != Stage::Up {
            self.stage = Stage::Up;
            self.asked = now;
        }
        (self.heard, self.bad) = (now, 0);
        if got > 0 {
            // sent from further on already, unless all of that is answered
            if self.next.wrapping_sub(self.out.from) < got {
                self.next = answer;
            }
            self.out.from = answer;
            self.sent_at = now;
        }
        match f[0] {
            HELLO => self.owe(ANSWER),
            DATA => {
                if place == self.into.to && data <= RING - self.into.len() {
                    self.into.push(&f[HEAD..HEAD + data]);
                }
                // one lost: said at once; doubled or without room: the
                // answer says where
                let ahead = place.wrapping_sub(self.into.to);
                self.owe(if (1..=RING as u16).contains(&ahead) {
                    GAP
                } else {
                    ANSWER
                });
            }
            GAP if self.filled != Some(answer) && self.next != self.out.from => {
                self.filled = Some(answer);
                self.again += u32::from(self.next.wrapping_sub(self.out.from));
                self.next = self.out.from;
            }
            FASTER => {
                let k = usize::from(f[5]);
                // refused by saying nothing: the lead asks no more after a
                // trial that failed, and goes on at this speed
                if k <= self.top && SPEEDS.get(k).is_some_and(|b| line.has(*b)) {
                    self.change = Some(k);
                    self.owes = Some(AGREED);
                }
            }
            AGREED if self.leads && usize::from(f[5]) == self.speed + 1 => {
                self.change = Some(self.speed + 1);
            }
            _ => {}
        }
        true
    }

    /// `kind` owed, unless something weightier is.
    const fn owe(&mut self, kind: u8) {
        if matches!(self.owes, None | Some(HELLO | ANSWER)) {
            self.owes = Some(kind);
        }
    }
}

#[cfg(test)]
mod tests;
