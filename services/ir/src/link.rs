//! Finding the other device, the link to it, and frames that arrive once
//! and in order. One end asks (the one that beams), the other answers; the
//! line is only ever one end's.

use crate::frame::{DATA, Receiver, Sender};
use crate::passed;
use crate::qos::{Agreed, OURS, Qos, START};

/// Everyone's address, asked and answered.
const ALL: u8 = 0xFE;
/// The address's bit of the end that asks.
const ASKS: u8 = 0x01;

/// The control bytes, each with the bit that hands the line over.
mod control {
    /// Who is there? (asked), and the answer.
    pub const FIND: u8 = 0x3F;
    pub const HERE: u8 = 0xBF;
    /// Make a link.
    pub const CALL: u8 = 0x93;
    /// Agreed (to a link, or its end).
    pub const YES: u8 = 0x73;
    /// End the link (asked); please end it (answered).
    pub const END: u8 = 0x53;
    /// There is no link.
    pub const NONE: u8 = 0x1F;
    /// The hand-over bit.
    pub const TURN: u8 = 0x10;
    /// Nothing to say, ready; and not ready.
    pub const READY: u8 = 0x01;
    pub const BUSY: u8 = 0x05;
}

/// The line quiet this long is free (the standard's 500 ms).
const FREE_MS: u32 = 500;
/// An answer to a question begins within this.
const SLOT_MS: u32 = 110;
/// The questions' settling bytes at the starting speed.
const START_FILLS: u16 = 10;
/// A reply past the other end's longest turn is lost.
const REPLY_MS: u32 = 550;
/// A frame half in, its next byte this late, has been cut off.
const CUT_MS: u32 = 50;
/// With nothing to say the asker hands the line over this often.
const IDLE_MS: u32 = 40;
/// A link on which nothing was heard yet is given up after this.
const UNSURE_MS: u32 = 1_500;
/// Calls made to a device found before looking again.
const CALLS: u8 = 3;

/// What runs over the link.
pub trait Upper {
    /// The link is up; `asked`: by this end.
    fn up(&mut self, asked: bool);
    /// The line is this end's: the next packet into `out` (all of which the
    /// other end takes), or 0.
    fn next(&mut self, out: &mut [u8]) -> usize;
    /// A packet, once and in order.
    fn input(&mut self, packet: &[u8]);
    /// All is said: the link may end.
    fn finished(&self) -> bool;
    /// The link ended.
    fn down(&mut self, why: Down);
}

/// Why a link ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Down {
    /// By agreement.
    Ended,
    /// The other end is not heard any more.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Listening for a question.
    Listen,
    /// Asking wanted: the line watched until free.
    Wait,
    /// The question asked for slot `slot` of `slots` (`slots`: the last word).
    Find { slot: u8, slots: u8 },
    /// Calling the device found, the n-th time.
    Call(u8),
    /// Called, and agreeing to it: the link begins once that has gone.
    Agree(Agreed),
    /// The link, this end asking or answering.
    Up { asks: bool },
    /// The end asked for, the n-th time.
    End(u8),
}

/// The frame going out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Going {
    /// The short one.
    Short(usize),
    /// The held data.
    Held,
}

/// One device's end of the line.
#[derive(Debug)]
pub struct Station {
    address: u32,
    /// What it is and its name, as told to who asks.
    info: [u8; 24],
    info_len: usize,
    state: State,
    rx: Receiver,
    /// Frames without data, built here.
    short: [u8; 64],
    /// The data frame sent and not yet acknowledged.
    held: [u8; DATA + 2],
    held_len: usize,
    going: Option<(Going, Sender)>,
    /// A frame is due when the other end can hear again.
    due: Option<(Going, u32)>,
    /// Since when a reply is waited for, or the line is ours to use.
    since: u32,
    waiting: bool,
    /// The last byte heard, the last good frame.
    heard: u32,
    alive: u32,
    peer: u32,
    found: bool,
    /// The slot this end answers in, and whether it has.
    slot: Option<u8>,
    channel: u8,
    agreed: Agreed,
    speed: u32,
    /// The other end heard on this link: the speed is right.
    firm: bool,
    /// The next number to send and to hear.
    ns: u8,
    nr: u8,
    peer_busy: bool,
}

const BEFORE: Agreed = Agreed {
    speed: START,
    size: 64,
    fills: START_FILLS,
    rest: 10,
    lost: 3_000,
};

impl Station {
    /// A device listening as `name` (its first 21 letters), at `address`:
    /// any number the caller draws anew at each start.
    #[must_use]
    pub fn new(address: u32, name: &[u8]) -> Self {
        let mut info = [0u8; 24];
        // a handheld that takes objects; plain ASCII
        info[..3].copy_from_slice(&[0x82, 0x20, 0x00]);
        let n = name.len().min(21);
        info[3..3 + n].copy_from_slice(&name[..n]);
        Self {
            address,
            info,
            info_len: 3 + n,
            state: State::Listen,
            rx: Receiver::default(),
            short: [0; 64],
            held: [0; DATA + 2],
            held_len: 0,
            going: None,
            due: None,
            since: 0,
            waiting: false,
            heard: 0,
            alive: 0,
            peer: 0,
            found: false,
            slot: None,
            channel: 0,
            agreed: BEFORE,
            speed: START,
            firm: false,
            ns: 0,
            nr: 0,
            peer_busy: false,
        }
    }

    /// Looks for a device and links to the first that answers, until
    /// [`stop`](Self::stop).
    pub fn beam(&mut self, now: u32) {
        if self.state == State::Listen {
            self.state = State::Wait;
            self.since = now;
        }
    }

    /// Whether this end is looking for a device.
    #[must_use]
    pub const fn looking(&self) -> bool {
        matches!(
            self.state,
            State::Wait | State::Find { .. } | State::Call(_)
        )
    }

    /// Whether nothing is going on: no link, no search. One that wanted to
    /// beam and was called first [`beam`](Self::beam)s again now.
    #[must_use]
    pub fn idle(&self) -> bool {
        self.state == State::Listen && self.going.is_none() && self.due.is_none()
    }

    /// Back to listening at once; a link is dropped without a word.
    pub fn stop(&mut self) {
        self.state = State::Listen;
        (self.going, self.due) = (None, None);
        self.waiting = false;
        self.held_len = 0;
        self.agreed = BEFORE;
        self.speed = START;
        self.slot = None;
        self.rx.reset();
    }

    /// The speed the port must run at now. It changes only between frames:
    /// look after [`sent`](Self::sent), [`byte`](Self::byte) and
    /// [`run`](Self::run).
    #[must_use]
    pub const fn speed(&self) -> u32 {
        self.speed
    }

    /// The next byte for the line, if this end has one. While there is one
    /// the port must not listen: it would hear itself.
    pub fn wire(&mut self) -> Option<u8> {
        let (what, s) = self.going.as_mut()?;
        let raw = match *what {
            Going::Short(n) => &self.short[..n],
            Going::Held => &self.held[..self.held_len],
        };
        s.next(raw)
    }

    /// The last byte has left the port.
    pub fn sent(&mut self, now: u32, up: &mut impl Upper) {
        if self.going.take().is_none() {
            return;
        }
        self.rx.reset();
        if let State::Agree(a) = self.state {
            self.agreed = a;
            self.speed = a.speed;
            self.begin(now, false, up);
        } else if self.state == State::Listen {
            // the link's end agreed to: back to where every link begins
            self.agreed = BEFORE;
            self.speed = START;
        }
        self.since = now;
        self.waiting = true;
    }

    /// A byte off the line at `now`.
    pub fn byte(&mut self, now: u32, b: u8, up: &mut impl Upper) {
        self.heard = now;
        if let Some(n) = self.rx.byte(b) {
            self.frame(now, n, up);
        }
    }

    /// The time passes: called at least every few milliseconds.
    pub fn run(&mut self, now: u32, up: &mut impl Upper) {
        if self.going.is_some() {
            return;
        }
        if self.rx.busy() && passed(now, self.heard, CUT_MS) {
            self.rx.reset();
        }
        if let Some((what, at)) = self.due {
            if passed(now, at, u32::from(self.agreed.rest)) {
                self.due = None;
                self.go(what);
            }
            return;
        }
        let quiet = !self.rx.busy();
        let late = |ms| quiet && passed(now, self.since, ms);
        match self.state {
            State::Listen => {}
            State::Wait => {
                // two that began together don't ask together again
                let free = FREE_MS + (self.address & 0xFF);
                if late(free) && passed(now, self.heard, free) {
                    self.found = false;
                    self.ask(0, 1);
                }
            }
            State::Find { slot, slots } if late(SLOT_MS) => {
                if slot < slots {
                    self.ask(slot + 1, slots);
                } else if self.found {
                    self.call(now, 1);
                } else if slots == 1 {
                    // nobody, or several at once: shared out over six
                    self.ask(0, 6);
                } else {
                    self.state = State::Wait;
                    self.since = now;
                }
            }
            State::Call(n) if late(REPLY_MS) => {
                if n < CALLS {
                    self.call(now, n + 1);
                } else {
                    self.state = State::Wait;
                    self.since = now;
                }
            }
            State::Up { asks } => {
                // agreed to a call whose caller didn't hear it: soon back
                // where it calls again
                let lost = if self.firm {
                    self.agreed.lost
                } else {
                    UNSURE_MS
                };
                if passed(now, self.alive, lost) {
                    self.stop();
                    up.down(Down::Lost);
                } else if asks && self.waiting && late(REPLY_MS) {
                    // the answer never came: said again
                    self.turn(true, now, up);
                } else if asks && !self.waiting {
                    self.turn(late(IDLE_MS), now, up);
                }
            }
            State::End(n) if late(REPLY_MS) => {
                if n < CALLS {
                    self.end(n + 1);
                } else {
                    self.stop();
                    up.down(Down::Ended);
                }
            }
            _ => {}
        }
    }

    fn go(&mut self, what: Going) {
        self.rx.reset();
        self.going = Some((what, Sender::new(self.agreed.fills)));
    }

    /// A short frame of `parts`, sent now or once the other end can hear.
    fn say(&mut self, head: [u8; 2], parts: &[&[u8]], after: Option<u32>) {
        self.short[..2].copy_from_slice(&head);
        let mut n = 2;
        for p in parts {
            self.short[n..n + p.len()].copy_from_slice(p);
            n += p.len();
        }
        match after {
            Some(now) => self.due = Some((Going::Short(n), now)),
            None => self.go(Going::Short(n)),
        }
    }

    fn ask(&mut self, slot: u8, slots: u8) {
        self.state = State::Find { slot, slots };
        let last = slot == slots;
        let info = self.info;
        self.say(
            [ALL | ASKS, control::FIND],
            &[
                &[0x01],
                &self.address.to_le_bytes(),
                &[0xFF; 4],
                &[u8::from(slots > 1), if last { 0xFF } else { slot }, 0],
                if last { &info[..self.info_len] } else { &[] },
            ],
            None,
        );
    }

    fn call(&mut self, now: u32, n: u8) {
        self.state = State::Call(n);
        // 1 to 0x7E, another at each call
        self.channel = ((now ^ self.address) % 0x7E) as u8 + 1;
        self.say(
            [ALL | ASKS, control::CALL],
            &[
                &self.address.to_le_bytes(),
                &self.peer.to_le_bytes(),
                &[self.channel << 1],
                &OURS.said(),
            ],
            None,
        );
    }

    fn end(&mut self, n: u8) {
        self.state = State::End(n);
        self.say([self.channel << 1 | ASKS, control::END], &[], None);
    }

    fn begin(&mut self, now: u32, asks: bool, up: &mut impl Upper) {
        self.state = State::Up { asks };
        (self.ns, self.nr, self.held_len) = (0, 0, 0);
        (self.peer_busy, self.firm) = (false, false);
        self.alive = now;
        self.since = now;
        self.waiting = !asks;
        up.up(asks);
    }

    /// The line is this end's: data if there is any, else (when `must`) a
    /// word that hands it over.
    fn turn(&mut self, must: bool, now: u32, up: &mut impl Upper) {
        let State::Up { asks } = self.state else {
            return;
        };
        let head = self.channel << 1 | u8::from(asks);
        if self.held_len == 0 && !self.peer_busy {
            let room = self.agreed.size;
            let n = up.next(&mut self.held[2..2 + room]).min(room);
            if n > 0 {
                self.held_len = n + 2;
            } else if up.finished() {
                if asks {
                    self.end(1);
                } else {
                    self.say([head, control::END], &[], Some(now));
                }
                return;
            }
        }
        if self.held_len > 0 && !self.peer_busy {
            self.held[0] = head;
            self.held[1] = self.nr << 5 | control::TURN | self.ns << 1;
            self.due = Some((Going::Held, now));
        } else if must {
            self.say(
                [head, self.nr << 5 | control::TURN | control::READY],
                &[],
                Some(now),
            );
        }
    }

    fn frame(&mut self, now: u32, n: usize, up: &mut impl Upper) {
        let f = self.rx.get(n);
        let (address, control) = (f[0], f[1]);
        let from_asker = address & ASKS != 0;
        if address & !ASKS == ALL {
            if from_asker {
                self.asked(now, n);
            } else if control == control::HERE
                && matches!(self.state, State::Find { .. })
                && !self.found
                && n >= 14
                && four(&f[7..]) == self.address
            {
                self.peer = four(&f[3..]);
                self.found = true;
            }
            return;
        }
        // the answer to a call comes on the channel it named
        if address >> 1 != self.channel {
            return;
        }
        match (self.state, control) {
            (State::Call(_), control::YES) if !from_asker && n >= 10 => {
                self.agreed = OURS.agree(&Qos::read(&f[10..]));
                self.speed = self.agreed.speed;
                self.begin(now, true, up);
            }
            (State::Up { asks: false }, control::END) if from_asker => {
                self.say([address & !ASKS, control::YES], &[], Some(now));
                // answered at the link's speed, then as before it
                self.state = State::Listen;
                self.held_len = 0;
                self.slot = None;
                up.down(Down::Ended);
            }
            (State::Up { asks: true }, control::END) if !from_asker => self.end(1),
            (State::Up { asks: true } | State::End(_), control::NONE) if !from_asker => {
                self.stop();
                up.down(Down::Ended);
            }
            (State::End(_), control::YES) if !from_asker => {
                self.stop();
                up.down(Down::Ended);
            }
            (State::Up { asks }, c) if asks != from_asker => self.numbered(now, n, c, up),
            _ => {}
        }
    }

    /// A question or a call to everyone.
    fn asked(&mut self, now: u32, n: usize) {
        // one about to look itself still answers: two that beam at each
        // other meet, whichever asks first
        if !matches!(self.state, State::Listen | State::Wait) || self.due.is_some() {
            return;
        }
        let f = self.rx.get(n);
        match f[1] {
            control::FIND if n >= 14 => {
                let (from, slots, slot) = (four(&f[3..]), f[11] & 3, f[12]);
                if slot == 0xFF {
                    self.slot = None;
                    return;
                }
                if slot == 0 {
                    let slots = [1, 6, 8, 16][usize::from(slots)];
                    self.slot = Some(((now ^ self.address) % slots) as u8);
                }
                if self.slot.is_some_and(|mine| slot >= mine) {
                    self.slot = None;
                    let info = self.info;
                    let flags = f[11];
                    self.say(
                        [ALL, control::HERE],
                        &[
                            &[0x01],
                            &self.address.to_le_bytes(),
                            &from.to_le_bytes(),
                            &[flags, slot, 0],
                            &info[..self.info_len],
                        ],
                        Some(now),
                    );
                }
            }
            control::CALL if n >= 11 && four(&f[6..]) == self.address => {
                let peer = four(&f[2..]);
                self.channel = f[10] >> 1;
                let agreed = OURS.agree(&Qos::read(&f[11..]));
                self.peer = peer;
                self.say(
                    [self.channel << 1, control::YES],
                    &[
                        &self.address.to_le_bytes(),
                        &peer.to_le_bytes(),
                        &OURS.said(),
                    ],
                    Some(now),
                );
                self.state = State::Agree(agreed);
            }
            _ => {}
        }
    }

    fn numbered(&mut self, now: u32, n: usize, c: u8, up: &mut impl Upper) {
        let data = c & 1 == 0;
        // anything else unnumbered is not for this state
        if !data && c & 3 != 1 {
            return;
        }
        (self.alive, self.firm) = (now, true);
        self.peer_busy = !data && c & 0x0F == control::BUSY;
        // it has all up to its number: what is held arrived
        if self.held_len > 0 && c >> 5 == (self.ns + 1) & 7 {
            self.ns = (self.ns + 1) & 7;
            self.held_len = 0;
        }
        if data && c >> 1 & 7 == self.nr {
            self.nr = (self.nr + 1) & 7;
            up.input(&self.rx.get(n)[2..]);
        }
        if c & control::TURN != 0 {
            self.waiting = false;
            self.since = now;
            // the asker with nothing to say rests a little first (`run`)
            let asks = self.state == State::Up { asks: true };
            self.turn(!asks || data, now, up);
        }
    }
}

/// Four bytes, least first.
fn four(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
