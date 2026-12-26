//! H1 (R894 (3)): LegacySync's connection over the dock's cable while the
//! X51v is docked, Wi-Fi only away from it.
//!
//! Iterate: ActiveSync carried its partnership over the cradle's USB as a
//! network (RNDIS, a whole IP stack both ends, Windows' own); Linux's
//! usbnet likewise. Ours keeps the one connection the X51v already has
//! (the station's, sealed end to end by the dock's key, `rp_hublink::near`)
//! and moves only its bytes: the near call and the TCP stream's bytes go
//! as questions on the dock's existing link (the relay's `RPNET PIPE`), and
//! the relay on the PC opens LegacySync on that PC alone. No IP over USB,
//! no second stack, no new USB function; the seal still proves LegacySync
//! (the relay only carries bytes it can't read or forge), and a recording
//! goes at the cable's speed, the air left to the headset's music.
//!
//! [`Net`] stands where the station's stack stood: everything goes to the
//! stack ([`Stack`]) unless this connection is the dock's ([`Net::dock`]),
//! then the call, its answer and the socket are the [`Pipe`]'s. The OS's
//! relay pass moves the pipe's bytes ([`Pipe::ask`], [`Pipe::answered`]).

use rp_net::stack::{CALL_MAX, Sock, Stack};
use rp_net::tcp::Heard;

/// Bytes held each way: a question's worth to the PC, an answer's from it.
pub const ROOM: usize = 4096;

/// The longest host the dock's relay dials (R1046).
pub const HOST_MAX: usize = 128;

/// The dock's socket's handle (never one of the stack's: it has one).
const DOCK_SOCK: usize = usize::MAX;

/// Where the pipe is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Nothing over the dock.
    Idle,
    /// The call to send ([`Pipe::call`]), then sent and awaited.
    Call(bool),
    /// LegacySync's port to open, then asked.
    Open(u16, bool),
    /// The stream open: bytes both ways (a question in flight or not).
    Up(bool),
    /// The PC closed it, or the dock went.
    Closed,
    /// Closed by the X51v: the relay told once.
    Shut(bool),
}

/// The connection's bytes over the dock.
pub struct Pipe {
    /// The dock's link is up (the relay heard lately).
    pub docked: bool,
    state: State,
    call: [u8; CALL_MAX],
    call_n: usize,
    heard: Option<([u8; CALL_MAX], usize)>,
    out: [u8; ROOM],
    out_n: usize,
    inb: [u8; ROOM],
    in_at: usize,
    in_n: usize,
    /// R1046: the internet host the relay dials for an open (none: the
    /// open is LegacySync's, on the relay's own PC).
    host: [u8; HOST_MAX],
    host_n: usize,
    /// R1051: the dock's second pipe (`RPNET PIPE2`), the side connection
    /// beside the station's (covers and lists while a station plays).
    pub lane2: bool,
    /// The room the last question for bytes gave, and whether its answer
    /// filled it (R1098: more waits at the PC).
    gave: usize,
    behind: bool,
}

impl Pipe {
    /// Nothing over the dock, the dock not known.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            docked: false,
            state: State::Idle,
            call: [0; CALL_MAX],
            call_n: 0,
            heard: None,
            out: [0; ROOM],
            out_n: 0,
            inb: [0; ROOM],
            in_at: 0,
            in_n: 0,
            host: [0; HOST_MAX],
            host_n: 0,
            lane2: false,
            gave: 0,
            behind: false,
        }
    }

    /// The second pipe's: nothing over the dock yet.
    #[must_use]
    pub const fn second() -> Self {
        let mut p = Self::new();
        p.lane2 = true;
        p
    }

    fn clear(&mut self) {
        (self.out_n, self.in_at, self.in_n, self.call_n) = (0, 0, 0, 0);
        (self.gave, self.behind) = (0, false);
        self.heard = None;
    }

    /// The relay's next question for the pipe into `out` (its line, then
    /// its body), if one is due: its length. `poll`: a stream's bytes
    /// asked for even with none to send.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn ask(&mut self, out: &mut [u8], poll: bool) -> Option<usize> {
        let mut line = Line {
            b: out,
            n: 0,
            lane2: self.lane2,
        };
        let body: &[u8] = match self.state {
            State::Call(false) => {
                self.state = State::Call(true);
                line.put(b"RPNET PIPE CALL ", &[self.call_n]);
                &self.call[..self.call_n]
            }
            // R1046: an internet host dialed by the relay (the X51v's own
            // connection, its TLS end to end: the relay only carries bytes)
            State::Open(port, false) if self.host_n > 0 => {
                self.state = State::Open(port, true);
                line.put(b"RPNET PIPE DIAL ", &[usize::from(port), self.host_n]);
                &self.host[..self.host_n]
            }
            State::Open(port, false) => {
                self.state = State::Open(port, true);
                line.put(b"RPNET PIPE OPEN ", &[usize::from(port)]);
                &[]
            }
            State::Up(false) if self.out_n > 0 || poll => {
                self.state = State::Up(true);
                let room = line.b.len().saturating_sub(32);
                let n = self.out_n.min(room);
                // (the answer's most: the room for the PC's bytes)
                self.gave = self.room_in();
                line.put(b"RPNET PIPE DATA ", &[n, self.gave]);
                &self.out[..n]
            }
            State::Shut(false) => {
                self.state = State::Shut(true);
                line.put(b"RPNET PIPE SHUT ", &[0]);
                &[]
            }
            _ => return None,
        };
        let (n, k) = (line.n, body.len());
        let b = out.get_mut(n..n + k)?;
        b.copy_from_slice(body);
        if matches!(self.state, State::Up(true)) {
            // sent: what is left moves up
            self.out.copy_within(k..self.out_n, 0);
            self.out_n -= k;
        }
        Some(n + k)
    }

    /// The relay's answer to the pipe's question: `ok` (its 200) and its
    /// bytes.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn answered(&mut self, ok: bool, body: &[u8]) {
        self.state = match self.state {
            State::Call(true) => {
                if ok && body.len() <= CALL_MAX {
                    let mut m = [0; CALL_MAX];
                    m[..body.len()].copy_from_slice(body);
                    self.heard = Some((m, body.len()));
                }
                State::Idle
            }
            State::Open(_, true) if ok => State::Up(false),
            State::Up(true) if ok => {
                // (the relay sends at most the room: [`Self::room_in`])
                self.inb.copy_within(self.in_at..self.in_n, 0);
                self.in_n -= self.in_at;
                self.in_at = 0;
                self.behind = self.gave > 0 && body.len() >= self.gave;
                let k = body.len().min(ROOM - self.in_n);
                self.inb[self.in_n..self.in_n + k].copy_from_slice(&body[..k]);
                self.in_n += k;
                State::Up(false)
            }
            State::Shut(true) => State::Idle,
            State::Idle => State::Idle,
            _ => State::Closed,
        };
    }

    /// The room for the PC's bytes in the next answer.
    #[must_use]
    pub const fn room_in(&self) -> usize {
        ROOM - (self.in_n - self.in_at)
    }

    /// R1098: the last answer filled the room it was given: more of the
    /// stream waits at the PC.
    #[must_use]
    pub const fn behind(&self) -> bool {
        self.behind && matches!(self.state, State::Up(_))
    }

    /// Whether the stream is open and waits for no answer.
    #[must_use]
    pub const fn streaming(&self) -> bool {
        matches!(self.state, State::Up(false))
    }

    /// The near call queued and not yet taken by the relay pass (R1033:
    /// a busy relay holds it, and that wait is not LegacySync's).
    #[must_use]
    pub const fn unsent(&self) -> bool {
        matches!(self.state, State::Call(false))
    }

    /// The dock went (the relay's link down): an open stream is lost.
    pub fn gone(&mut self) {
        self.docked = false;
        if !matches!(self.state, State::Idle) {
            self.state = State::Closed;
        }
    }
}

impl Default for Pipe {
    fn default() -> Self {
        Self::new()
    }
}

/// A question's line written in place.
struct Line<'a> {
    b: &'a mut [u8],
    n: usize,
    /// R1051: the second pipe's lines say `PIPE2`.
    lane2: bool,
}

impl Line<'_> {
    /// `head`, then `nums` in decimal with a space between, then the line's
    /// end (no `core::fmt`: its machinery is a kilobyte in the image).
    fn put(&mut self, head: &[u8], nums: &[usize]) {
        match head.strip_prefix(b"RPNET PIPE ") {
            Some(verb) if self.lane2 => {
                self.bytes(b"RPNET PIPE2 ");
                self.bytes(verb);
            }
            _ => self.bytes(head),
        }
        for (i, &v) in nums.iter().enumerate() {
            if i > 0 {
                self.bytes(b" ");
            }
            let mut d = [0u8; 20];
            let mut k = d.len();
            let mut v = v;
            loop {
                k -= 1;
                d[k] = b'0' + (v % 10) as u8;
                v /= 10;
                if v == 0 {
                    break;
                }
            }
            self.bytes(&d[k..]);
        }
        self.bytes(b"\n");
    }

    fn bytes(&mut self, b: &[u8]) {
        if let Some(d) = self.b.get_mut(self.n..self.n + b.len()) {
            d.copy_from_slice(b);
            self.n += b.len();
        }
    }
}

/// A connection: the stack's socket or the dock's stream.
pub enum Conn<'a, const RX: usize> {
    /// Over the air.
    Air(&'a mut rp_net::tcp::Tcp<512, RX>),
    /// Over the dock.
    Dock(&'a mut Pipe),
}

impl<const RX: usize> Conn<'_, RX> {
    /// Bytes received into `out`: how many.
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        match self {
            Self::Air(t) => t.read(out),
            Self::Dock(p) => {
                let k = (p.in_n - p.in_at).min(out.len());
                out[..k].copy_from_slice(&p.inb[p.in_at..p.in_at + k]);
                p.in_at += k;
                k
            }
        }
    }

    /// `b` queued to send: how much was taken.
    pub fn write(&mut self, b: &[u8]) -> usize {
        match self {
            Self::Air(t) => t.write(b),
            Self::Dock(p) => {
                // (R1046: queued while it opens too, a plain request
                // written at once; sent once the relay has it open)
                if !matches!(p.state, State::Up(_) | State::Open(..)) {
                    return 0;
                }
                let k = (ROOM - p.out_n).min(b.len());
                p.out[p.out_n..p.out_n + k].copy_from_slice(&b[..k]);
                p.out_n += k;
                k
            }
        }
    }

    /// Room to send now.
    pub fn room(&mut self) -> usize {
        match self {
            Self::Air(t) => t.room(),
            Self::Dock(p) if matches!(p.state, State::Up(_) | State::Open(..)) => ROOM - p.out_n,
            Self::Dock(_) => 0,
        }
    }

    /// Closed by the X51v.
    pub fn close(&mut self) {
        match self {
            Self::Air(t) => t.close(),
            Self::Dock(p) => {
                if matches!(p.state, State::Up(_) | State::Open(..)) {
                    p.state = State::Shut(false);
                }
            }
        }
    }

    /// Over: the peer finished, or the connection closed (its bytes read).
    pub fn gone(&mut self) -> bool {
        match self {
            Self::Air(t) => t.finished() || matches!(t.state(), rp_net::tcp::State::Closed(_)),
            Self::Dock(p) => matches!(p.state, State::Closed) && p.in_at == p.in_n,
        }
    }

    /// What the connection heard (the dock's: nothing lost).
    pub fn heard(&mut self) -> Heard {
        match self {
            Self::Air(t) => t.heard(),
            Self::Dock(_) => Heard::default(),
        }
    }

    /// Counted from now.
    pub fn heard_afresh(&mut self) {
        if let Self::Air(t) = self {
            t.heard_afresh();
        }
    }
}

/// The station's network: its own stack, or the dock's pipe for this
/// connection.
pub struct Net<const RX: usize> {
    stack: Stack<1, 512, RX>,
    /// The dock's pipe.
    pub pipe: Pipe,
    /// This connection goes over the dock.
    pub dock: bool,
}

impl<const RX: usize> Net<RX> {
    /// The stack at `mac`, the dock unused.
    #[must_use]
    pub const fn new(mac: rp_net::Mac) -> Self {
        Self {
            stack: Stack::new(mac),
            pipe: Pipe::new(),
            dock: false,
        }
    }

    /// R1051: the side connection's network, its dock pipe the second
    /// (`RPNET PIPE2`).
    #[must_use]
    pub const fn second(mac: rp_net::Mac) -> Self {
        let mut n = Self::new(mac);
        n.pipe = Pipe::second();
        n
    }

    /// The link's address.
    pub fn set_mac(&mut self, mac: rp_net::Mac) {
        self.stack.set_mac(mac);
    }

    /// The link's lease.
    pub fn set_lease(&mut self, lease: Option<rp_net::dhcp::Lease>) {
        self.stack.set_lease(lease);
    }

    /// A payload from the link.
    pub fn input(&mut self, et: u16, p: &[u8], now: u64) {
        self.stack.input(et, p, now);
    }

    /// The next packet for the link.
    pub fn poll(&mut self, now: u64, out: &mut [u8]) -> Option<(rp_net::Mac, u16, usize)> {
        self.stack.poll(now, out)
    }

    /// A name looked up.
    ///
    /// # Errors
    /// As the stack's.
    pub fn resolve(
        &mut self,
        name: &str,
        ask: (u16, u64, u16),
    ) -> Result<(), rp_net::stack::Error> {
        self.stack.resolve(name, ask)
    }

    /// The lookup's answer.
    pub fn resolved(&mut self) -> Option<Result<rp_net::Ip, rp_net::stack::Error>> {
        self.stack.resolved()
    }

    /// LegacySync called (the near call): over the dock when this
    /// connection is the dock's.
    pub fn call(&mut self, msg: &[u8], port: u16, to: u16) {
        if self.dock {
            let n = msg.len().min(CALL_MAX);
            self.pipe.clear();
            self.pipe.host_n = 0;
            self.pipe.call[..n].copy_from_slice(&msg[..n]);
            self.pipe.call_n = n;
            self.pipe.state = State::Call(false);
        } else {
            self.stack.call(msg, port, to);
        }
    }

    /// The call's answer: who answered (the dock's: this PC) and its bytes.
    pub fn heard(&mut self) -> Option<(rp_net::Ip, [u8; CALL_MAX], usize)> {
        if self.dock {
            return self.pipe.heard.take().map(|(m, n)| ([127, 0, 0, 1], m, n));
        }
        self.stack.heard()
    }

    /// The call given up.
    pub fn hush(&mut self) {
        self.stack.hush();
        if matches!(self.pipe.state, State::Call(_)) {
            self.pipe.state = State::Idle;
        }
        self.pipe.heard = None;
    }

    /// R1046 (the owner, 2026-12-24: radio on the dock with no LegacySync):
    /// the next [`Self::connect`] over the dock dials `host` on the
    /// internet (the relay connects; nothing looked up here), not
    /// LegacySync. False: too long for the relay's line.
    pub fn dial(&mut self, host: &[u8]) -> bool {
        let n = host.len();
        if n == 0 || n > HOST_MAX {
            return false;
        }
        self.pipe.host[..n].copy_from_slice(host);
        self.pipe.host_n = n;
        true
    }

    /// A connection opened to `remote` (over the dock: LegacySync's port
    /// on the PC the relay runs on, or the host [`Self::dial`] named).
    pub fn connect(&mut self, remote: (rp_net::Ip, u16), port: u16, iss: u32) -> Option<Sock> {
        if self.dock {
            self.pipe.clear();
            self.pipe.state = State::Open(remote.1, false);
            return Some(Sock::from_raw(DOCK_SOCK));
        }
        self.stack.connect(remote, port, iss)
    }

    /// The connection `s`.
    pub fn tcp(&mut self, s: Sock) -> Option<Conn<'_, RX>> {
        if s == Sock::from_raw(DOCK_SOCK) {
            return Some(Conn::Dock(&mut self.pipe));
        }
        self.stack.tcp(s).map(Conn::Air)
    }

    /// The connection `s` let go.
    pub fn release(&mut self, s: Sock) {
        if s == Sock::from_raw(DOCK_SOCK) {
            if matches!(self.pipe.state, State::Closed) {
                self.pipe.state = State::Idle;
            }
            self.pipe.clear();
            self.pipe.host_n = 0;
            self.dock = false;
        } else {
            self.stack.release(s);
        }
    }
}

/// The station's turns to the side's one while it is behind (R1098).
pub const BEHIND_TURNS: u8 = 3;

/// R1051 (kit 8's relay log: the side's search sent once, then never
/// asked for its answer while a playing station had a question every
/// turn): the relay's turn between the station's pipe and the side's, the
/// one asked last going second; a pipe with nothing to ask gives its turn
/// to the other. `since`: the station's questions since the side's last,
/// kept between turns; the answer: the question's length, and whether it
/// is the side's.
///
/// R1098 (kit 15, the owner: "radio started breaking up a bit"; a 320K
/// station ran dry while its song's cover came on the side): a station
/// with more waiting at the PC (`behind`) has [`BEHIND_TURNS`] turns to the
/// side's one, so its sound goes first and the cover still comes.
pub fn take_turns(
    since: &mut u8,
    behind: bool,
    out: &mut [u8],
    station: impl FnOnce(&mut [u8]) -> Option<usize>,
    side: impl FnOnce(&mut [u8]) -> Option<usize>,
) -> Option<(usize, bool)> {
    let got = if *since < if behind { BEHIND_TURNS } else { 1 } {
        match station(out) {
            Some(n) => Some((n, false)),
            None => side(out).map(|n| (n, true)),
        }
    } else {
        match side(out) {
            Some(n) => Some((n, true)),
            None => station(out).map(|n| (n, false)),
        }
    };
    if let Some((_, side)) = got {
        *since = if side { 0 } else { since.saturating_add(1) };
    }
    got
}

#[cfg(test)]
mod tests {
    /// R1051: a station with a question every turn still lets the side's
    /// through every other turn; an idle side never costs the station one.
    #[test]
    fn the_two_pipes_take_turns() {
        let mut last = 1;
        let mut out = [0u8; 4];
        let mut seen = std::vec::Vec::new();
        for _ in 0..6 {
            let (_, side) =
                super::take_turns(&mut last, false, &mut out, |_| Some(1), |_| Some(2)).unwrap();
            seen.push(side);
        }
        assert_eq!(seen, [true, false, true, false, true, false]);
        // R1098: behind, three of the station's to one of the side's
        seen.clear();
        for _ in 0..8 {
            let (_, side) =
                super::take_turns(&mut last, true, &mut out, |_| Some(1), |_| Some(2)).unwrap();
            seen.push(side);
        }
        let one = [false, false, true, false, false, false, true, false];
        assert_eq!(seen, one, "the side's still comes, one in four");
        for _ in 0..4 {
            let (_, side) =
                super::take_turns(&mut last, true, &mut out, |_| Some(1), |_| None).unwrap();
            assert!(!side, "an idle side gives every turn to the station");
        }
        assert!(super::take_turns(&mut last, true, &mut out, |_| None, |_| None).is_none());
    }

    use super::*;

    fn ask(p: &mut Pipe, poll: bool) -> Option<std::vec::Vec<u8>> {
        let mut out = [0u8; 600];
        p.ask(&mut out, poll).map(|n| out[..n].to_vec())
    }

    /// R1098: an answer that filled its room says more waits; a shorter one
    /// says the stream is caught up, and a full buffer is not behind.
    #[test]
    fn a_full_answer_says_more_waits() {
        let mut net = Net::<1024>::new([0; 6]);
        net.dock = true;
        assert!(net.dial(b"example.com"));
        let s = net.connect(([0; 4], 80), 1, 2).unwrap();
        ask(&mut net.pipe, false).unwrap();
        net.pipe.answered(true, b"");
        assert!(!net.pipe.behind());
        ask(&mut net.pipe, true).unwrap();
        net.pipe.answered(true, &[7; ROOM]);
        assert!(net.pipe.behind());
        ask(&mut net.pipe, true).unwrap();
        net.pipe.answered(true, &[]);
        assert!(!net.pipe.behind(), "no room given: full, not behind");
        let mut b = [0u8; ROOM];
        assert_eq!(net.tcp(s).unwrap().read(&mut b), ROOM);
        ask(&mut net.pipe, true).unwrap();
        net.pipe.answered(true, &[7; 100]);
        assert!(!net.pipe.behind(), "all there was");
    }

    /// R1046: an internet host dialed over the dock (no lookup, no call):
    /// the relay is told the host and port, then bytes flow as LegacySync's.
    #[test]
    fn a_dock_connection_dials_an_internet_host() {
        let mut net = Net::<1024>::new([0; 6]);
        net.dock = true;
        assert!(net.dial(b"de1.api.radio-browser.info"));
        let s = net.connect(([0; 4], 443), 1, 2).unwrap();
        assert_eq!(
            ask(&mut net.pipe, false).unwrap(),
            b"RPNET PIPE DIAL 443 26\nde1.api.radio-browser.info"
        );
        net.pipe.answered(true, b"");
        assert!(net.pipe.streaming());
        assert_eq!(net.tcp(s).unwrap().write(b"hi"), 2);
        // a near call after it is LegacySync's again
        net.call(b"hello", 1, 2);
        assert_eq!(net.pipe.host_n, 0);
        assert!(!net.dial(&[b'a'; HOST_MAX + 1]));
    }

    /// R1051: the side connection's pipe says `PIPE2` in every line, so
    /// the relay keeps it apart from the station's.
    #[test]
    fn the_second_pipe_says_so_in_each_line() {
        let mut net = Net::<1024>::second([0; 6]);
        net.dock = true;
        assert!(net.dial(b"musicbrainz.org"));
        let s = net.connect(([0; 4], 80), 1, 2).unwrap();
        assert_eq!(
            ask(&mut net.pipe, false).unwrap(),
            b"RPNET PIPE2 DIAL 80 15\nmusicbrainz.org"
        );
        net.pipe.answered(true, b"");
        assert_eq!(net.tcp(s).unwrap().write(b"GET"), 3);
        assert_eq!(
            ask(&mut net.pipe, false).unwrap(),
            b"RPNET PIPE2 DATA 3 4096\nGET"
        );
    }

    /// The near call, the open, bytes both ways and the close, as the
    /// relay sees them; a stream the PC closed is over once read.
    #[test]
    fn a_dock_connection_goes_call_open_bytes_and_shut() {
        let mut net = Net::<1024>::new([0; 6]);
        net.dock = true;
        net.call(b"hello", 1, 2);
        assert_eq!(
            ask(&mut net.pipe, false).unwrap(),
            b"RPNET PIPE CALL 5\nhello"
        );
        assert_eq!(ask(&mut net.pipe, true), None, "one question at a time");
        net.pipe.answered(true, b"answer");
        let (ip, m, n) = net.heard().unwrap();
        assert_eq!((ip, &m[..n]), ([127, 0, 0, 1], &b"answer"[..]));
        let s = net.connect(([192, 168, 1, 5], 50_123), 1, 2).unwrap();
        assert_eq!(
            ask(&mut net.pipe, false).unwrap(),
            b"RPNET PIPE OPEN 50123\n"
        );
        // (R1046: queued while it opens, sent once it is)
        assert_eq!(net.tcp(s).unwrap().write(b"a"), 1, "queued while it opens");
        assert_eq!(ask(&mut net.pipe, true), None, "the open still awaited");
        net.pipe.answered(true, b"");
        assert_eq!(net.tcp(s).unwrap().write(b"sk"), 2);
        assert_eq!(
            ask(&mut net.pipe, false).unwrap(),
            b"RPNET PIPE DATA 3 4096\nask"
        );
        net.pipe.answered(true, b"reply");
        let mut got = [0u8; 8];
        assert_eq!(net.tcp(s).unwrap().read(&mut got), 5);
        assert_eq!(&got[..5], b"reply");
        assert_eq!(ask(&mut net.pipe, false), None, "nothing to send, no poll");
        assert_eq!(
            ask(&mut net.pipe, true).unwrap(),
            b"RPNET PIPE DATA 0 4096\n"
        );
        net.pipe.answered(false, b"");
        assert!(net.tcp(s).unwrap().gone(), "the PC closed it");
        net.release(s);
        assert!(!net.dock);
    }

    /// The X51v's close tells the relay once; a lost dock closes the stream.
    #[test]
    fn a_close_is_told_and_a_lost_dock_ends_the_stream() {
        let mut net = Net::<1024>::new([0; 6]);
        net.dock = true;
        let s = net.connect(([127, 0, 0, 1], 9), 1, 2).unwrap();
        let _ = ask(&mut net.pipe, false);
        net.pipe.answered(true, b"");
        net.tcp(s).unwrap().close();
        assert_eq!(ask(&mut net.pipe, false).unwrap(), b"RPNET PIPE SHUT 0\n");
        net.pipe.answered(true, b"");
        let s = net.connect(([127, 0, 0, 1], 9), 1, 2).unwrap();
        let _ = ask(&mut net.pipe, false);
        net.pipe.answered(true, b"");
        net.pipe.gone();
        assert!(net.tcp(s).unwrap().gone());
    }
}
