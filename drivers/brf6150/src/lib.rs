//! TI BRF6150 Bluetooth (Bluetooth 1.2) on the PXA27x BTUART: TI's set-up
//! script checked whole and run, and HCI's packets framed over the UART
//! (H4). Phase 9's line, started with Wi-Fi (2026-12-08).
//!
//! Written from `docs/hw/bluetooth.md` (Dell's ROM read for facts, TI's
//! published script layout; nothing copied). The script is the user's own
//! (`TIInit_3_3_48.bts` from their ROM by `tools/romdump`); the OS never
//! ships it.
//!
//! Rule 0, per part (vendor way; ours; why it wins):
//! - **The script.** Microsoft's transport sends TI's script action by
//!   action and finds a bad one only when it reaches it, the chip already
//!   half set up. Ours checks the whole file first ([`Script::parse`]: the
//!   header, every length ending at the file's end, every command a whole
//!   HCI command, every wait's answer whole), so a damaged or foreign file
//!   is refused before a byte reaches the radio.
//! - **The answers.** Each command's answer is compared with the one the
//!   script waits for, byte for byte; a different answer stops the set-up
//!   and says which command and what came ([`Error::Answer`]), never
//!   carried on past.
//! - **The framing** ([`Framer`]): bytes in any pieces, packets out whole;
//!   an unknown packet type or a length past the room is an error, the
//!   stream resynchronised by the caller (a reset), never a read past a
//!   buffer (security first: the radio's bytes are input like any other).
//! - **Sleep** ([`ll`], TI's low-power protocol, HCILL: the single bytes
//!   `0x30`-`0x33` between packets, read from Dell's `BTHCI.dll`,
//!   docs/hw/bluetooth.md). Dell's transport keeps a wake timer; ours
//!   answers the radio's "going to sleep" at once, never holds it awake,
//!   and sends everything queued while it slept on one wake, so the radio
//!   is asleep whenever nothing is being said.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// H4's packet types: the first byte of each packet on the UART.
pub mod h4 {
    /// A command, host to radio.
    pub const COMMAND: u8 = 0x01;
    /// ACL data, both ways.
    pub const ACL: u8 = 0x02;
    /// SCO (voice) data, both ways.
    pub const SCO: u8 = 0x03;
    /// An event, radio to host.
    pub const EVENT: u8 = 0x04;
}

/// TI's low-power UART protocol (HCILL): single bytes between packets
/// that put the radio to sleep and wake it, each side answering the other
/// (docs/hw/bluetooth.md). [`Framer`] hands each one on as a one-byte
/// packet; [`ll::Link`] says what to answer and when a packet may go.
pub mod ll {
    /// The radio (or host) going to sleep.
    pub const SLEEP_IND: u8 = 0x30;
    /// Going to sleep answered.
    pub const SLEEP_ACK: u8 = 0x31;
    /// Waking the other side.
    pub const WAKE_IND: u8 = 0x32;
    /// Waking answered.
    pub const WAKE_ACK: u8 = 0x33;
    /// The bytes' range.
    pub const FIRST: u8 = SLEEP_IND;
    /// The bytes' range's end.
    pub const LAST: u8 = WAKE_ACK;

    /// The link's state.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum State {
        /// Packets go both ways.
        Awake,
        /// The radio sleeps: a packet waits for a wake.
        Asleep,
        /// The host sent [`WAKE_IND`] and waits for its answer.
        Waking,
    }

    /// The link's sleep, both sides.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Link {
        state: State,
    }

    impl Default for Link {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Link {
        /// Awake (as after the radio's reset).
        #[must_use]
        pub const fn new() -> Self {
            Self {
                state: State::Awake,
            }
        }

        /// Asleep, as another system may have left the radio (Windows
        /// Mobile's driver lets it sleep when idle): the first send wakes
        /// it.
        #[must_use]
        pub const fn asleep() -> Self {
            Self {
                state: State::Asleep,
            }
        }

        /// The state.
        #[must_use]
        pub const fn state(&self) -> State {
            self.state
        }

        /// A sleep byte from the radio: the byte to answer with, if any.
        /// Going to sleep is answered at once (never held awake); a wake
        /// is answered while asleep, and is the answer itself when both
        /// sides woke the link at once.
        pub fn on_byte(&mut self, b: u8) -> Option<u8> {
            match (self.state, b) {
                (State::Awake, SLEEP_IND) => {
                    self.state = State::Asleep;
                    Some(SLEEP_ACK)
                }
                (State::Asleep, WAKE_IND) => {
                    self.state = State::Awake;
                    Some(WAKE_ACK)
                }
                (State::Waking, WAKE_IND | WAKE_ACK) => {
                    self.state = State::Awake;
                    None
                }
                // the radio's ack of a sleep the host asked for
                (_, SLEEP_ACK) => {
                    self.state = State::Asleep;
                    None
                }
                _ => None,
            }
        }

        /// Before a packet goes: `Ok(())` to send it now; `Err(Some(b))`
        /// to send `b` (the wake) first and wait; `Err(None)` to wait
        /// (the wake already sent). Packets queued meanwhile all go on
        /// the one wake.
        pub fn before_send(&mut self) -> Result<(), Option<u8>> {
            match self.state {
                State::Awake => Ok(()),
                State::Asleep => {
                    self.state = State::Waking;
                    Err(Some(WAKE_IND))
                }
                State::Waking => Err(None),
            }
        }

        /// A whole packet from the radio (not a sleep byte): it sends only
        /// awake, so the link is awake whatever byte was missed (R949,
        /// today-0201's second game: 463,775 bytes of the controller's
        /// reports heard while the game's line waited on a wake answer it
        /// never read, 3 wakes lost, and the headset's sound stopped).
        pub fn packet_heard(&mut self) {
            self.state = State::Awake;
        }

        /// The wake went unanswered (the caller's timeout): asleep again,
        /// so the next send wakes it afresh.
        pub fn wake_lost(&mut self) {
            if self.state == State::Waking {
                self.state = State::Asleep;
            }
        }
    }
}

/// HCI commands and events this driver names (the Bluetooth
/// specification's, version 1.2).
pub mod hci {
    /// HCI_Reset.
    pub const RESET: u16 = 0x0C03;
    /// HCI_Read_Local_Version_Information.
    pub const READ_LOCAL_VERSION: u16 = 0x1001;
    /// HCI_Read_BD_ADDR.
    pub const READ_BD_ADDR: u16 = 0x1009;
    /// The Command Complete event.
    pub const EV_COMMAND_COMPLETE: u8 = 0x0E;
    /// Hardware Error (its code the radio's own).
    pub const EV_HARDWARE_ERROR: u8 = 0x10;
    /// The Command Status event.
    pub const EV_COMMAND_STATUS: u8 = 0x0F;
}

/// What went wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The script isn't TI's layout, or an action runs past its end, or a
    /// command or answer in it isn't whole (the byte offset of the action).
    BadScript(usize),
    /// The radio answered a script's command with something else: the
    /// command's opcode, and the event's first bytes as they came.
    Answer {
        /// The command's opcode.
        opcode: u16,
        /// The event's code (0: no event before the timeout).
        event: u8,
        /// Its status byte, if it carried one.
        status: u8,
    },
    /// The port: a send or a read failed, or nothing came in time.
    Port,
    /// A packet from the radio of an unknown type, or longer than the room.
    Framing(u8),
}

/// The script's header: `BTSB`, a version, then 24 bytes to the first
/// action (TI's published layout; bluetooth.md "TI's set-up script").
const MAGIC: [u8; 4] = *b"BTSB";
const HEADER: usize = 32;

/// The action types in the script.
mod action {
    pub const SEND: u16 = 1;
    pub const WAIT: u16 = 2;
    pub const SERIAL: u16 = 3;
    pub const DELAY: u16 = 4;
    pub const REMARKS: u16 = 5;
    pub const COMMENT: u16 = 6;
}

/// One step of the script.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action<'a> {
    /// A whole HCI command packet (H4: `01`, opcode, length, parameters).
    Send(&'a [u8]),
    /// The answer to wait for, whole (an H4 event packet), and how long.
    Wait {
        /// The time allowed, in milliseconds.
        ms: u32,
        /// The event expected.
        event: &'a [u8],
    },
    /// The port's speed and flow control from here on.
    Serial {
        /// Baud.
        baud: u32,
        /// Hardware flow control (CTS and RTS) on.
        flow: bool,
    },
    /// A pause, in milliseconds.
    Delay(u32),
}

/// A script checked whole ([`Script::parse`]).
#[derive(Clone, Copy, Debug)]
pub struct Script<'a> {
    body: &'a [u8],
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

impl<'a> Script<'a> {
    /// The file checked: TI's header, then every action whole and of a
    /// known type, every command a whole HCI command, every wait's event a
    /// whole HCI event of the length it says, the last action ending at the
    /// file's end.
    pub fn parse(file: &'a [u8]) -> Result<Self, Error> {
        if file.len() < HEADER || file[..4] != MAGIC {
            return Err(Error::BadScript(0));
        }
        let body = &file[HEADER..];
        let mut o = 0;
        while o < body.len() {
            let at = HEADER + o;
            if body.len() - o < 4 {
                return Err(Error::BadScript(at));
            }
            let kind = u16_at(body, o);
            let len = usize::from(u16_at(body, o + 2));
            let Some(d) = body.get(o + 4..o + 4 + len) else {
                return Err(Error::BadScript(at));
            };
            let whole = match kind {
                action::SEND => is_command(d),
                action::WAIT => {
                    d.len() >= 8 && {
                        let n = u32_at(d, 4) as usize;
                        d.len() == 8 + n && is_event(&d[8..])
                    }
                }
                action::SERIAL => d.len() == 8,
                action::DELAY => d.len() == 4,
                action::REMARKS | action::COMMENT => true,
                _ => false,
            };
            if !whole {
                return Err(Error::BadScript(at));
            }
            o += 4 + len;
        }
        Ok(Self { body })
    }

    /// The script's steps in order (comments left out).
    pub fn actions(&self) -> impl Iterator<Item = Action<'a>> + 'a {
        let script = Script { body: self.body };
        let mut o = 0;
        core::iter::from_fn(move || {
            let (a, next) = script.from(o)?;
            o = next;
            Some(a)
        })
    }

    /// The action at `o` or the first after it that does something, and
    /// where the next starts.
    fn from(&self, mut o: usize) -> Option<(Action<'a>, usize)> {
        let body = self.body;
        while o < body.len() {
            let kind = u16_at(body, o);
            let len = usize::from(u16_at(body, o + 2));
            let d = &body[o + 4..o + 4 + len];
            o += 4 + len;
            let a = match kind {
                action::SEND => Action::Send(d),
                action::WAIT => Action::Wait {
                    ms: u32_at(d, 0),
                    event: &d[8..],
                },
                action::SERIAL => Action::Serial {
                    baud: u32_at(d, 0),
                    flow: u32_at(d, 4) != 0,
                },
                action::DELAY => Action::Delay(u32_at(d, 0)),
                _ => continue,
            };
            return Some((a, o));
        }
        None
    }
}

/// A whole H4 command: `01`, the opcode, the parameters' length, them.
fn is_command(d: &[u8]) -> bool {
    d.len() >= 4 && d[0] == h4::COMMAND && usize::from(d[3]) == d.len() - 4
}

/// A whole H4 event: `04`, the code, the parameters' length, them.
fn is_event(d: &[u8]) -> bool {
    d.len() >= 3 && d[0] == h4::EVENT && usize::from(d[2]) == d.len() - 3
}

/// The UART to the radio, as the set-up needs it.
pub trait Port {
    /// Sends `bytes` whole.
    fn send(&mut self, bytes: &[u8]) -> Result<(), Error>;
    /// The next packet from the radio into `out` (its H4 type first), in
    /// at most `ms` milliseconds: its length, or [`Error::Port`] on time
    /// out.
    fn packet(&mut self, out: &mut [u8], ms: u32) -> Result<usize, Error>;
    /// The port's speed and flow control from now on.
    fn serial(&mut self, baud: u32, flow: bool) -> Result<(), Error>;
    /// A pause.
    fn delay(&mut self, ms: u32);
}

/// The script run on `port`: each command sent, each answer compared with
/// the one the script waits for (packets that aren't events, and events
/// the script doesn't wait for such as a vendor's notice, are let pass
/// until the time is up), the port changed when it says. The number of
/// commands sent.
pub fn run(script: &Script<'_>, port: &mut dyn Port) -> Result<u32, Error> {
    run_except(script, port, None)
}

/// [`run`] with the command `skip` (and its wait) left out: for a device
/// test that isolates one command, never for the OS's own set-up.
pub fn run_except(
    script: &Script<'_>,
    port: &mut dyn Port,
    skip: Option<u16>,
) -> Result<u32, Error> {
    let mut r = Run {
        skip,
        ..Run::default()
    };
    loop {
        if let Went::Done(n) = r.step(script, port, None)? {
            return Ok(n);
        }
    }
}

/// How far a [`Run`] got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Went {
    /// An action done: the next can start.
    On,
    /// The radio's answer or a pause is waited for: call again.
    Waiting,
    /// The whole script, so many commands.
    Done(u32),
}

/// The script under way, a step at a time (R805: TI's, like Linux's and
/// Dell's, is run in one go, 242 ms on the X51v with the caller held; the
/// radio's own work is in those waits, so the OS draws through them).
/// [`run`] is this with its waits sat out.
#[derive(Default)]
pub struct Run {
    /// The action to do next, or the one whose wait is on.
    at: usize,
    /// When the wait began, once it has (ms).
    since: Option<u32>,
    /// Packets passed over while waiting for this answer.
    tries: u8,
    /// The waiting command was sent a second time.
    resent: bool,
    /// Settling after a speed change: 0 not, 1 the pause, then the
    /// packets passed over.
    settling: u8,
    /// The last command's place in the script.
    last: usize,
    sent: u32,
    skip: Option<u16>,
    skipping: bool,
}

impl Run {
    /// Whether the wait, begun at its first call, has lasted `ms`.
    fn over(&mut self, now: Option<u32>, ms: u32) -> bool {
        let Some(now) = now else { return true };
        now.wrapping_sub(*self.since.get_or_insert(now)) >= ms
    }

    /// The wait done, what waits next starting its own.
    fn next(&mut self, at: usize) -> Went {
        (self.at, self.since, self.tries, self.resent) = (at, None, 0, false);
        Went::On
    }

    /// The last command sent, again.
    fn last_command<'a>(&self, script: &Script<'a>) -> &'a [u8] {
        match script.from(self.last) {
            Some((Action::Send(c), _)) if self.sent > 0 => c,
            _ => &[],
        }
    }

    /// One action done, or the wait it is at looked at. `now` in ms: with
    /// it nothing is waited for; without, each wait is sat out in `port`.
    pub fn step(
        &mut self,
        script: &Script<'_>,
        port: &mut dyn Port,
        now: Option<u32>,
    ) -> Result<Went, Error> {
        let mut buf = [0u8; 260];
        let sit = |ms| if now.is_none() { ms } else { 0 };
        if self.settling > 0 {
            return Ok(self.settle(port, now, &mut buf));
        }
        let Some((action, next)) = script.from(self.at) else {
            return Ok(Went::Done(self.sent));
        };
        match action {
            Action::Send(c) => {
                self.skipping = Some(u16_at(c, 1)) == self.skip;
                if !self.skipping {
                    port.send(c)?;
                    self.last = self.at;
                    self.sent += 1;
                }
            }
            Action::Wait { .. } if self.skipping => self.skipping = false,
            Action::Wait { ms, event } => {
                let cmd = self.last_command(script);
                let opcode = if cmd.len() >= 3 { u16_at(cmd, 1) } else { 0 };
                let over = self.over(now, ms);
                let Ok(n) = port.packet(&mut buf, sit(ms)) else {
                    if !over {
                        return Ok(Went::Waiting);
                    }
                    return Err(Error::Answer {
                        opcode,
                        event: 0,
                        status: 0,
                    });
                };
                let got = &buf[..n];
                self.tries += 1;
                if !same_answer(got, event) {
                    // the radio's Hardware Error while a command waits:
                    // that command was lost (the X51v 2026-12-09, the first
                    // after the speed change): sent once more
                    if got.get(1) == Some(&hci::EV_HARDWARE_ERROR) && !self.resent {
                        self.resent = true;
                        self.since = None;
                        port.send(cmd)?;
                        return Ok(Went::On);
                    }
                    // the answer to this command, but not the one wanted
                    if answers(got, opcode) || self.tries > 16 {
                        return Err(Error::Answer {
                            opcode,
                            event: got.get(1).copied().unwrap_or(0),
                            status: status_of(got),
                        });
                    }
                    // each packet let pass starts the wait again
                    self.since = None;
                    return Ok(Went::On);
                }
            }
            Action::Serial { baud, flow } => {
                port.serial(baud, flow)?;
                self.settling = 1;
            }
            Action::Delay(ms) => {
                if !self.over(now, ms) {
                    return Ok(Went::Waiting);
                }
                port.delay(sit(ms));
            }
        }
        Ok(self.next(next))
    }

    /// After a speed change: the line left to settle ([`SETTLE_MS`] with
    /// nothing heard, at most [`SETTLE_MAX`] tries), what the radio said
    /// meanwhile (a Hardware Error, the X51v 2026-12-09) passed over, so the
    /// next command meets a radio at the new speed.
    fn settle(&mut self, port: &mut dyn Port, now: Option<u32>, buf: &mut [u8]) -> Went {
        let over = self.over(now, SETTLE_MS);
        let sit = if now.is_none() { SETTLE_MS } else { 0 };
        let heard = if self.settling == 1 {
            if over {
                port.delay(sit);
            }
            over
        } else {
            port.packet(buf, sit).is_ok()
        };
        if heard && self.settling <= SETTLE_MAX {
            self.settling += 1;
        } else if heard || over {
            self.settling = 0;
        } else {
            return Went::Waiting;
        }
        self.next(self.at)
    }
}

/// The quiet a speed change waits for, ms.
pub const SETTLE_MS: u32 = 50;
/// The most packets passed over while settling.
const SETTLE_MAX: u8 = 4;

/// Whether `got` is the answer `want`: every byte the same but the
/// command credit (Command Complete's and Command Status's count of
/// commands the radio takes next: HCI's flow control, not the answer;
/// TI's script waits for 0 where a radio may say 1).
fn same_answer(got: &[u8], want: &[u8]) -> bool {
    let credit = match want {
        [h4::EVENT, hci::EV_COMMAND_COMPLETE, ..] => Some(3),
        [h4::EVENT, hci::EV_COMMAND_STATUS, ..] => Some(4),
        _ => None,
    };
    got.len() == want.len()
        && got
            .iter()
            .zip(want)
            .enumerate()
            .all(|(i, (a, b))| a == b || Some(i) == credit)
}

/// Whether event packet `e` answers the command `opcode` (Command
/// Complete or Command Status naming it).
fn answers(e: &[u8], opcode: u16) -> bool {
    match e {
        [h4::EVENT, hci::EV_COMMAND_COMPLETE, _, _, lo, hi, ..] => {
            u16::from_le_bytes([*lo, *hi]) == opcode
        }
        [h4::EVENT, hci::EV_COMMAND_STATUS, _, _, _, lo, hi, ..] => {
            u16::from_le_bytes([*lo, *hi]) == opcode
        }
        _ => false,
    }
}

/// The status an answering event carries (0 if none).
fn status_of(e: &[u8]) -> u8 {
    match e {
        [h4::EVENT, hci::EV_COMMAND_COMPLETE, _, _, _, _, s, ..] => *s,
        [h4::EVENT, hci::EV_COMMAND_STATUS, _, s, ..] => *s,
        _ => 0,
    }
}

/// An HCI command packet for `opcode` with `params`, into `out`: its
/// length.
pub fn command(opcode: u16, params: &[u8], out: &mut [u8]) -> Option<usize> {
    let n = 4 + params.len();
    if params.len() > 255 || out.len() < n {
        return None;
    }
    out[0] = h4::COMMAND;
    out[1..3].copy_from_slice(&opcode.to_le_bytes());
    out[3] = params.len() as u8;
    out[4..n].copy_from_slice(params);
    Some(n)
}

/// TI's script name for a radio from its LMP subversion (HCI's local
/// version): `TIInit_<chip>_<major>_<minor>.bts`, the numbers packed in
/// the subversion's bits (TI's published convention; Claim on the X51v
/// until its radio answers): chip bits 10-14, major bits 7-9 (8 more with
/// bit 15), minor bits 0-6.
#[must_use]
pub fn script_numbers(lmp_subversion: u16) -> (u16, u16, u16) {
    let chip = (lmp_subversion >> 10) & 0x1F;
    let major = ((lmp_subversion >> 7) & 0x7) | if lmp_subversion & 0x8000 != 0 { 8 } else { 0 };
    let minor = lmp_subversion & 0x7F;
    (chip, major, minor)
}

/// H4's framer: the UART's bytes in any pieces, whole packets out.
pub struct Framer<const N: usize> {
    buf: [u8; N],
    n: usize,
}

impl<const N: usize> Default for Framer<N> {
    fn default() -> Self {
        Self { buf: [0; N], n: 0 }
    }
}

impl<const N: usize> Framer<N> {
    /// One byte in; `Ok(Some(len))` when a whole packet is in
    /// [`Framer::packet`] (taken by the next byte), [`Error::Framing`] on
    /// an unknown type or a packet longer than `N` (the framer starts over).
    pub fn push(&mut self, b: u8) -> Result<Option<usize>, Error> {
        if self.n == N {
            self.n = 0;
        }
        if let Some(whole) = self.whole()
            && self.n == whole
        {
            self.n = 0;
        }
        if self.n == 0 && !matches!(b, h4::ACL | h4::SCO | h4::EVENT | ll::FIRST..=ll::LAST) {
            return Err(Error::Framing(b));
        }
        self.buf[self.n] = b;
        self.n += 1;
        match self.whole() {
            Some(w) if w > N => {
                let t = self.buf[0];
                self.n = 0;
                Err(Error::Framing(t))
            }
            Some(w) if w == self.n => Ok(Some(w)),
            _ => Ok(None),
        }
    }

    /// The whole packet just framed (its H4 type first).
    #[must_use]
    pub fn packet(&self) -> &[u8] {
        &self.buf[..self.n]
    }

    /// A packet begun and not yet whole (a line handed on should finish
    /// it first: the next reader would start mid-packet).
    #[must_use]
    pub fn partial(&self) -> bool {
        self.n > 0 && self.whole() != Some(self.n)
    }

    /// The whole packet's length, once its header is in.
    fn whole(&self) -> Option<usize> {
        let b = &self.buf[..self.n];
        match *b.first()? {
            // a sleep byte is a whole packet (TI's HCILL)
            ll::FIRST..=ll::LAST => Some(1),
            h4::EVENT if b.len() >= 3 => Some(3 + usize::from(b[2])),
            h4::SCO if b.len() >= 4 => Some(4 + usize::from(b[3])),
            h4::ACL if b.len() >= 5 => Some(5 + usize::from(u16::from_le_bytes([b[3], b[4]]))),
            _ => None,
        }
    }
}

/// Letting the radio sleep between packets (bluetooth.md "The radio must be
/// told it may sleep"): Dell's `BTHCI.dll` sends both after TI's script,
/// which holds neither. The sleep itself is HCILL's, answered by [`ll`].
pub mod sleep {
    /// TI's vendor command with the timer, sent first.
    pub const TIMER: u16 = 0xFF6C;
    /// TI's vendor command that allows sleep, sent second.
    pub const ALLOW: u16 = 0xFF0C;
    /// The timer a test build names (`RP_BT_SLEEP=<number>`; docs/hw/
    /// bluetooth.md has Dell's). Its unit isn't in Dell's code, so runs on
    /// the X51v that time the sleep it brings choose ours.
    #[must_use]
    pub const fn timer(named: Option<&str>) -> Option<u16> {
        match named {
            Some(n) => match u16::from_str_radix(n, 10) {
                Ok(t) => Some(t),
                Err(_) => panic!("RP_BT_SLEEP is the radio's sleep timer, a number to 65535"),
            },
            None => None,
        }
    }

    /// Both commands in order, with their parameters.
    #[must_use]
    pub const fn commands(timer: u16) -> [(u16, [u8; 2]); 2] {
        [(TIMER, timer.to_le_bytes()), (ALLOW, [1, 1])]
    }

    #[test]
    fn the_commands_are_dells_and_the_timer_is_the_builds() {
        assert_eq!((timer(None), timer(Some("500"))), (None, Some(500)));
        assert_eq!(commands(2_000), [(0xFF6C, [0xD0, 0x07]), (0xFF0C, [1, 1])]);
    }
}

/// Sharing the air with Wi-Fi (bluetooth.md, acx100.md "Sharing the air
/// with Bluetooth"). Rule 0 is written on `rp_drv_acx100::coexist`: the
/// radio is told whether Wi-Fi is on as Windows Mobile tells it, and also
/// which channel Wi-Fi is on, by Bluetooth 1.2's own channel map, so
/// adaptive hopping stays off Wi-Fi's 22 MHz.
pub mod coexist {
    /// TI's vendor command Dell's `BTHCI.dll` sends on each Wi-Fi power
    /// change (`FUN_021d6b78`; not in TI's script).
    pub const WIFI_STATE: u16 = 0xFE15;
    /// HCI's Set_AFH_Host_Channel_Classification (OGF 3, OCF 0x3F;
    /// Bluetooth 1.2, which this radio is).
    pub const AFH_HOST_CLASSIFICATION: u16 = 0x0C3F;

    /// `WIFI_STATE`'s 18 bytes as Windows Mobile builds them: Wi-Fi on,
    /// `0xE9`, `1`, eleven `0xFF`, then `m, m, 0xFF, m` with `m` zero while
    /// Wi-Fi is on and `0xFF` while it is off (the bytes' meanings are
    /// TI's and not named in anything read; sent exactly as Dell sends
    /// them).
    #[must_use]
    pub const fn wifi_state(wifi_on: bool) -> [u8; 18] {
        let m = if wifi_on { 0 } else { 0xFF };
        let mut p = [0xFF; 18];
        p[0] = wifi_on as u8;
        p[1] = 0xE9;
        p[2] = 1;
        p[14] = m;
        p[15] = m;
        p[17] = m;
        p
    }

    /// Wi-Fi channel `ch`'s centre in MHz (2.4 GHz: 1-13 every 5 MHz from
    /// 2412, 14 at 2484), `None` outside 1-14.
    #[must_use]
    pub const fn wifi_centre(ch: u8) -> Option<u16> {
        match ch {
            1..=13 => Some(2407 + 5 * ch as u16),
            14 => Some(2484),
            _ => None,
        }
    }

    /// The channel map for `AFH_HOST_CLASSIFICATION`: Bluetooth's 79
    /// channels (channel `k` at 2402 + `k` MHz), bit `k` 1 (unknown) or 0
    /// (bad): bad within 11 MHz of Wi-Fi's centre (802.11b's 22 MHz
    /// channel), all unknown with Wi-Fi off or on no 2.4 GHz channel. Bit
    /// 79 is reserved, 0. At most 23 channels are marked, leaving the 20
    /// unknown the specification asks for many times over.
    #[must_use]
    pub const fn afh_map(wifi_channel: Option<u8>) -> [u8; 10] {
        let centre = match wifi_channel {
            Some(ch) => wifi_centre(ch),
            None => None,
        };
        let mut m = [0u8; 10];
        let mut k = 0;
        while k < 79 {
            let f = 2402 + k as u16;
            let bad = match centre {
                Some(c) => f + 11 >= c && f <= c + 11,
                None => false,
            };
            if !bad {
                m[k / 8] |= 1 << (k % 8);
            }
            k += 1;
        }
        m
    }
}

#[cfg(test)]
mod tests;
