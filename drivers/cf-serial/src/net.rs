//! A network card in the CompactFlash slot: the NE2000 kind, a DP8390 with
//! 16 KB of its own and one port its bytes go through (docs/hw/cf.md).
//!
//! Rule 0. Windows Mobile's driver tries four places for the card, sleeps
//! two seconds to see whether it is one, takes its address only from a
//! memory with Novell's mark in it, and sleeps again whenever the card's
//! memory runs over. Ours reads place and address from the card's own
//! description, asks its memory a question only such a card can answer, and
//! never sleeps: a wait is a time that [`Nic::receive`] looks at.

use crate::Card;
use rp_hal_api::{RegisterBus8, RegisterBus16};

/// A hardware address.
pub type Mac = [u8; 6];

/// The longest and shortest frame, without its checksum.
pub const LONGEST: usize = 1514;
const SHORTEST: usize = 60;

/// The card's memory, in pages of 256 bytes: two frames going out, then the
/// ring of those coming in.
const OUT: [u8; 2] = [0x40, 0x46];
const RING: u8 = 0x4C;
const END: u8 = 0x80;

mod reg {
    pub const COMMAND: usize = 0x00;
    pub const RING_START: usize = 0x01;
    pub const RING_END: usize = 0x02;
    /// The last page the CPU has emptied.
    pub const EMPTIED: usize = 0x03;
    pub const OUT_PAGE: usize = 0x04;
    pub const OUT_COUNT: usize = 0x05;
    pub const EVENTS: usize = 0x07;
    pub const MOVE_AT: usize = 0x08;
    pub const MOVE_COUNT: usize = 0x0A;
    pub const HEARS: usize = 0x0C;
    pub const SENDS: usize = 0x0D;
    pub const WIDTH: usize = 0x0E;
    pub const INTERRUPTS: usize = 0x0F;
    pub const DATA: usize = 0x10;
    pub const RESET: usize = 0x1F;
    // the second page of registers
    pub const ADDRESS: usize = 0x01;
    pub const FILLING: usize = 0x07;
    pub const HASH: usize = 0x08;
}

/// Commands: every one says no move or which; page 1 for [`reg::FILLING`].
const STOP: u8 = 0x21;
const RUN: u8 = 0x22;
const RUN_PAGE1: u8 = 0x62;
const SEND: u8 = 0x26;
const TAKE: u8 = 0x0A;
const GIVE: u8 = 0x12;
/// In the command register: a frame is going out.
const GOING: u8 = 0x04;

/// Events: a frame sent, or given up; the ring full; a move over; reset.
const SENT: u8 = 0x0A;
const OVER: u8 = 0x10;
const MOVED: u8 = 0x40;
const RESET: u8 = 0x80;

/// Looks at an event that comes within microseconds, or 1.6 ms for a
/// reset (a look at the slot is 0.1 us and more): a card pulled out in the
/// middle must not hold the system.
const LOOKS: u32 = 50_000;
/// The chip finishes the frame it is on within this after a stop, ms.
const SETTLES_MS: u32 = 3;
/// A frame that hasn't gone out by now never will, ms.
const STUCK_MS: u32 = 200;

/// What the chip is doing about its ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    On,
    /// It ran over and was stopped then; `true`: a frame going out was cut.
    Stopped(u32, bool),
    /// Emptied with the line closed.
    Emptying(bool),
}

/// The card.
#[derive(Debug)]
pub struct Nic<B> {
    bus: B,
    io: usize,
    mac: Mac,
    hash: [u8; 8],
    /// The page the next frame starts at.
    next: u8,
    /// The two frames going out: how long, 0 for none.
    out: [u16; 2],
    /// Which is on its way, and since when.
    going: Option<(usize, u32)>,
    flow: Flow,
    lost: u32,
}

impl<B: RegisterBus8 + RegisterBus16> Nic<B> {
    /// The card described by `card`, chosen already, its registers in I/O
    /// space `bus`; listening for its own address and for everybody's.
    /// `None` when it isn't of this kind, or has no address.
    pub fn new(bus: B, card: &Card) -> Option<Self> {
        let mut n = Self {
            bus,
            io: card.io,
            mac: [0; 6],
            hash: [0; 8],
            next: RING,
            out: [0; 2],
            going: None,
            flow: Flow::On,
            lost: 0,
        };
        let v = n.get(reg::RESET);
        n.put(reg::RESET, v);
        n.wait(RESET)?;
        n.quiet(0x48);
        n.put(reg::COMMAND, RUN);
        let own = n.own_address();
        n.mac = card.address.filter(good).or(own)?;
        // its memory, the first page and the last: other cards, and those
        // with less, answer something else
        n.quiet(0x49);
        n.put(reg::COMMAND, RUN);
        for (page, says) in [
            (OUT[0], [0xAA, 0x55, 0xFF, 0]),
            (END - 1, [0x12, 0, 0x5A, 0xC3]),
        ] {
            n.give(u16::from(page) << 8, &says, 4)?;
        }
        for (page, says) in [
            (OUT[0], [0xAA, 0x55, 0xFF, 0]),
            (END - 1, [0x12, 0, 0x5A, 0xC3]),
        ] {
            let mut back = [0; 4];
            n.take(u16::from(page) << 8, &mut back)?;
            if back != says {
                return None;
            }
        }
        n.start();
        Some(n)
    }

    fn put(&mut self, at: usize, v: u8) {
        self.bus.write8(self.io + at, v);
    }

    fn get(&mut self, at: usize) -> u8 {
        self.bus.read8(self.io + at)
    }

    /// Looks for an event, and takes it away.
    fn wait(&mut self, event: u8) -> Option<()> {
        for _ in 0..LOOKS {
            let e = self.get(reg::EVENTS);
            if e == 0xFF {
                // the card has left the slot (or never was one)
                return None;
            }
            if e & event != 0 {
                self.put(reg::EVENTS, event);
                return Some(());
            }
        }
        None
    }

    /// Stopped, hearing nothing, its line closed on itself; bytes moved one
    /// (`0x48`) or two (`0x49`) at a time.
    fn quiet(&mut self, width: u8) {
        self.put(reg::COMMAND, STOP);
        self.put(reg::WIDTH, width);
        self.put(reg::MOVE_COUNT, 0);
        self.put(reg::MOVE_COUNT + 1, 0);
        self.put(reg::HEARS, 0x20);
        self.put(reg::SENDS, 0x02);
        self.put(reg::INTERRUPTS, 0);
        self.put(reg::EVENTS, 0x7F);
    }

    /// The address in the card's own small memory: each byte twice, and a
    /// mark after, as such a card has it.
    fn own_address(&mut self) -> Option<Mac> {
        let mut says = [0; 32];
        self.aim(0, 32, TAKE);
        for b in &mut says {
            *b = self.bus.read8(self.io + reg::DATA);
        }
        self.wait(MOVED)?;
        let twice = says.as_chunks::<2>().0.iter().all(|p| p[0] == p[1]);
        let mark = says[28] == 0x57 && says[30] == 0x57;
        let mac = core::array::from_fn(|k| says[2 * k]);
        (twice && mark).then_some(mac).filter(good)
    }

    /// The ring empty, the filter set, the line open.
    fn start(&mut self) {
        self.quiet(0x49);
        self.put(reg::RING_START, RING);
        self.put(reg::RING_END, END);
        self.put(reg::EMPTIED, RING);
        self.put(reg::COMMAND, STOP | 0x40);
        for k in 0..6 {
            self.put(reg::ADDRESS + k, self.mac[k]);
        }
        for k in 0..8 {
            self.put(reg::HASH + k, self.hash[k]);
        }
        self.put(reg::FILLING, RING + 1);
        self.put(reg::COMMAND, RUN);
        self.next = RING + 1;
        self.out = [0; 2];
        self.going = None;
        self.flow = Flow::On;
        // its own address, everybody's, and the groups in the filter
        self.put(reg::HEARS, 0x0C);
        self.put(reg::SENDS, 0);
    }

    /// The address it answers to.
    #[must_use]
    pub const fn mac(&self) -> Mac {
        self.mac
    }

    /// Frames thrown away for damage, and times the ring was started anew.
    #[must_use]
    pub const fn lost(&self) -> u32 {
        self.lost
    }

    /// Whether the card still answers.
    pub fn there(&mut self) -> bool {
        self.get(reg::COMMAND) != 0xFF
    }

    /// The groups to hear, instead of those before: the chip itself passes
    /// over most of the rest, so the CPU never reads them. What was on
    /// its way in or out is lost.
    pub fn hear(&mut self, groups: &[Mac]) {
        self.hash = [0; 8];
        for g in groups {
            let bit = hash(g);
            self.hash[usize::from(bit >> 3)] |= 1 << (bit & 7);
        }
        self.start();
    }

    /// A move of `n` bytes set up at `at` in the card's memory.
    fn aim(&mut self, at: u16, n: u16, way: u8) {
        self.put(reg::COMMAND, RUN);
        self.put(reg::EVENTS, MOVED);
        self.put(reg::MOVE_COUNT, n as u8);
        self.put(reg::MOVE_COUNT + 1, (n >> 8) as u8);
        self.put(reg::MOVE_AT, at as u8);
        self.put(reg::MOVE_AT + 1, (at >> 8) as u8);
        self.put(reg::COMMAND, way);
    }

    /// `bytes` into the card's memory, then zeros up to `n`.
    fn give(&mut self, at: u16, bytes: &[u8], n: usize) -> Option<()> {
        let n = n.next_multiple_of(2);
        self.aim(at, n as u16, GIVE);
        let (pairs, last) = bytes.as_chunks::<2>();
        for p in pairs {
            self.bus
                .write16(self.io + reg::DATA, u16::from_le_bytes(*p));
        }
        if let [b] = last {
            self.bus.write16(self.io + reg::DATA, u16::from(*b));
        }
        for _ in bytes.len().div_ceil(2)..n / 2 {
            self.bus.write16(self.io + reg::DATA, 0);
        }
        self.wait(MOVED)
    }

    /// The card's memory from an even place into `buf`.
    fn take(&mut self, at: u16, buf: &mut [u8]) -> Option<()> {
        self.aim(at, buf.len().next_multiple_of(2) as u16, TAKE);
        let (pairs, last) = buf.as_chunks_mut::<2>();
        for p in pairs {
            *p = self.bus.read16(self.io + reg::DATA).to_le_bytes();
        }
        if let [b] = last {
            *b = self.bus.read16(self.io + reg::DATA) as u8;
        }
        self.wait(MOVED)
    }

    /// Sends a frame (its addresses first, no checksum). `false`: no room
    /// now, or no frame; nothing was taken.
    pub fn send(&mut self, frame: &[u8], now_ms: u32) -> bool {
        self.pass(now_ms);
        if self.flow != Flow::On || !(14..=LONGEST).contains(&frame.len()) {
            return false;
        }
        let Some(k) = self.out.iter().position(|&n| n == 0) else {
            return false;
        };
        let n = frame.len().max(SHORTEST);
        if self.give(u16::from(OUT[k]) << 8, frame, n).is_none() {
            return false;
        }
        self.out[k] = n as u16;
        if self.going.is_none() {
            self.go(k, now_ms);
        }
        true
    }

    /// Frame `k` on its way.
    fn go(&mut self, k: usize, now_ms: u32) {
        self.put(reg::OUT_PAGE, OUT[k]);
        self.put(reg::OUT_COUNT, self.out[k] as u8);
        self.put(reg::OUT_COUNT + 1, (self.out[k] >> 8) as u8);
        self.put(reg::COMMAND, SEND);
        self.going = Some((k, now_ms));
    }

    /// What the chip has to say: a frame gone, its ring run over.
    fn pass(&mut self, now_ms: u32) {
        let events = self.get(reg::EVENTS);
        if events == 0xFF {
            return;
        }
        match self.flow {
            Flow::Stopped(at, cut) => {
                if now_ms.wrapping_sub(at) >= SETTLES_MS {
                    self.put(reg::SENDS, 0x02);
                    self.put(reg::COMMAND, RUN);
                    self.flow = Flow::Emptying(cut);
                }
                return;
            }
            Flow::Emptying(_) => return,
            Flow::On => {}
        }
        if events & OVER != 0 {
            let going = self.get(reg::COMMAND) & GOING != 0;
            self.put(reg::COMMAND, STOP);
            self.put(reg::MOVE_COUNT, 0);
            self.put(reg::MOVE_COUNT + 1, 0);
            self.flow = Flow::Stopped(now_ms, going && events & SENT == 0);
            return;
        }
        if let Some((k, since)) = self.going {
            if events & SENT != 0 {
                self.put(reg::EVENTS, SENT);
                self.sent(k, now_ms);
            } else if now_ms.wrapping_sub(since) >= STUCK_MS {
                self.lost += 1;
                self.start();
            }
        }
    }

    /// Frame `k` has gone: the other one, if it waits.
    fn sent(&mut self, k: usize, now_ms: u32) {
        self.out[k] = 0;
        self.going = None;
        if self.out[1 - k] != 0 {
            self.go(1 - k, now_ms);
        }
    }

    /// The next frame that came, into `buf` ([`LONGEST`] bytes hold any):
    /// its length. To be asked until it says `None`, at least every 9 ms
    /// while the line is busy: the ring holds eight of the longest.
    pub fn receive(&mut self, buf: &mut [u8], now_ms: u32) -> Option<usize> {
        self.pass(now_ms);
        if matches!(self.flow, Flow::Stopped(..)) {
            return None;
        }
        // as many as the ring can hold, so a chip gone mad can't keep us
        for _ in RING..END {
            self.put(reg::COMMAND, RUN_PAGE1);
            let filling = self.get(reg::FILLING);
            self.put(reg::COMMAND, RUN);
            if filling == self.next {
                self.reopen(now_ms);
                return None;
            }
            let mut head = [0; 4];
            let page = u16::from(self.next) << 8;
            let whole = self.take(page, &mut head).is_some();
            let [status, next, low, high] = head;
            let long = usize::from(u16::from_le_bytes([low, high]));
            // where a frame that long ends: a head that says another place
            // is not one, and nothing after it can be trusted
            let after = usize::from(self.next) + (long + 4).div_ceil(256);
            let wrap = |p: usize| {
                if p >= usize::from(END) {
                    p - usize::from(END - RING)
                } else {
                    p
                }
            };
            let ends = usize::from(next);
            if !whole
                || !(RING..END).contains(&filling)
                || !(SHORTEST + 4..=LONGEST + 4).contains(&long)
                || (ends != wrap(after) && ends != wrap(after + 1))
            {
                if filling != 0xFF {
                    self.lost += 1;
                    self.start();
                }
                return None;
            }
            // without the checksum, which the chip has looked at
            let n = long - 4;
            let mut got = None;
            if status & 1 != 0 && n <= buf.len() {
                let (first, rest) =
                    buf[..n].split_at_mut(n.min((usize::from(END) << 8) - usize::from(page) - 4));
                got = self.take(page + 4, first);
                if got.is_some() && !rest.is_empty() {
                    got = self.take(u16::from(RING) << 8, rest);
                }
            }
            self.next = next;
            self.put(reg::EMPTIED, if next == RING { END - 1 } else { next - 1 });
            if got.is_some() {
                return Some(n);
            }
            self.lost += 1;
        }
        None
    }

    /// The line open again once the ring that ran over is empty.
    fn reopen(&mut self, now_ms: u32) {
        let Flow::Emptying(cut) = self.flow else {
            return;
        };
        self.put(reg::EVENTS, OVER);
        self.put(reg::SENDS, 0);
        self.flow = Flow::On;
        // a frame the stop cut short goes out again, whole
        if let Some((k, _)) = self.going {
            if cut {
                self.go(k, now_ms);
            } else {
                self.put(reg::EVENTS, SENT);
                self.sent(k, now_ms);
            }
        }
    }

    /// The card silent, its place in I/O space given back.
    pub fn off(mut self) -> B {
        self.quiet(0x49);
        self.bus
    }
}

/// An address one card may have: not a group's, not nothing.
fn good(a: &Mac) -> bool {
    a[0] & 1 == 0 && *a != [0; 6]
}

/// Which of the filter's 64 bits a group's address falls on: the top six
/// of its checksum.
fn hash(a: &Mac) -> u8 {
    let mut crc = u32::MAX;
    for b in a {
        for k in 0..8 {
            let top = crc >> 31 ^ u32::from(b >> k & 1);
            crc = crc << 1 ^ if top != 0 { 0x04C1_1DB7 } else { 0 };
        }
    }
    (crc >> 26) as u8
}
