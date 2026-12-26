//! TCP, the client side (RFC 9293), one connection as a machine with no
//! I/O and no allocation: `input` takes the peer's segments, `poll` gives
//! the next IPv4 packet to send, `timer` says when to call `poll` again.
//! Connect only: this OS opens no listening port (ADR-0020's tools, the
//! dock relay and the apps all connect out).
//!
//! Rule 0 (Windows Mobile 5's TCP, CE's 2005 Reno; ours; why it wins):
//! - **Start:** CE sends 2 segments before the first ACK. Ours sends 10
//!   (RFC 6928): a page's first 14 KB in one round trip, not three.
//! - **ACKs:** CE delays every ACK up to 200 ms. Ours acknowledges every
//!   second segment at once and a lone one after 40 ms: the sender's
//!   window opens as fast as the data comes.
//! - **Loss:** CE's minimum retransmit time is a second. Ours is RFC
//!   6298's estimate with a 200 ms floor (as Linux), and NewReno fast
//!   recovery (RFC 6582) resends each hole on the duplicate ACKs without
//!   waiting for a timer.
//! - **Resets:** CE takes any RST inside the window, so anyone who can
//!   guess a port pair and land in the window ends the connection. Ours
//!   takes only an RST at exactly the next sequence and answers one
//!   inside the window, or a SYN, with a challenge ACK (RFC 5961).
//! - **The first sequence** is the caller's, from ADR-0029's generator
//!   (RFC 6528), never a clock.
//!
//! - **Out of order:** CE keeps segments past a hole on a list and copies
//!   them in later. Ours writes each straight to its final place in the
//!   receive buffer (inside the window already offered: no second
//!   buffer, no copy when the hole fills), remembers up to [`HELD`] runs,
//!   and names the newest four in its ACKs as SACK blocks (RFC 2018,
//!   offered in the SYN), so a server resends only the holes, not
//!   everything after the first. A lost segment on 802.11b's lossy air
//!   costs one segment, not a window.
//!
//! - **Sending after a loss:** CE's Reno, and NewReno alone, resend one
//!   hole a round trip. Ours keeps the peer's SACK blocks as a scoreboard
//!   and, once in recovery, sends the next hole on each further duplicate
//!   ACK (RFC 6675's idea, in a few words of state), every resend cut at
//!   the next SACKed edge so nothing the peer holds is sent twice: the
//!   dock relay's uploads lose one round trip a loss, not one a hole.
//!
//! - **A shut window:** CE probes it with a byte of data, which the peer
//!   must drop and we must send again. Ours asks with an empty ACK one
//!   sequence back (as Linux): the peer has to answer with its window, no
//!   byte goes out twice, and only a peer that stops answering is given up.
//! - **Forged segments:** an ACK older than any window the peer offered is
//!   refused (RFC 5961 5.2), which CE takes; and an empty segment out of
//!   place is answered at most once in [`STRAY_ACK_MS`], so two ends that
//!   disagree can't answer each other without end.
//!
//! Not yet: window scaling (the windows here are under 64 KB).

use crate::ip::{self, HEADER, Packet};
use crate::{Ip, fold, sum};

/// TCP's protocol number.
pub const PROTO: u8 = 6;
/// The header without options.
pub const TCP_HEADER: usize = 20;
/// The segment size this host takes (a 1500-byte link less 40).
pub const MSS: u16 = 1460;
/// The segment size assumed when the peer names none (RFC 9293).
pub const DEFAULT_MSS: u16 = 536;
/// The initial window, in segments (RFC 6928).
pub const INITIAL_WINDOW: u32 = 10;
/// The retransmit time's floor, ms.
pub const RTO_MIN: u64 = 200;
/// Its ceiling, ms.
pub const RTO_MAX: u64 = 60_000;
/// Before the first measurement, ms (RFC 6298).
pub const RTO_INITIAL: u64 = 1_000;
/// A lone segment's ACK waits this long, ms.
pub const ACK_DELAY: u64 = 40;
/// TIME-WAIT, ms (twice a 30 s segment lifetime).
pub const TIME_WAIT: u64 = 60_000;
/// Retransmits before a connection is given up.
pub const RETRIES: u8 = 8;
/// Empty segments out of place are answered at most this often, ms (RFC
/// 5961 7; Linux's `tcp_invalid_ratelimit`).
pub const STRAY_ACK_MS: u64 = 500;
/// The congestion window's ceiling, bytes: far past any window a peer can
/// offer without scaling, so ACKs without end can't overflow it.
const CWND_MAX: u32 = 1 << 20;
/// Runs of out-of-order data remembered (the newest four are reported).
pub const HELD: usize = 8;
/// SACK blocks an ACK carries (no timestamps: 4 fit the 40 option bytes).
pub const SACK_BLOCKS: usize = 4;

/// What the data received went through, for a stream's health in the log
/// (R873/R875: a live stream that runs dry tells whether the air lost
/// segments, the peer resent them, the buffer filled, or nothing came).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Segments that came past a hole: each a segment lost on the way
    /// (or reordered).
    pub past_hole: u32,
    /// Segments wholly received before: the peer resent them (its timer
    /// or its recovery).
    pub again: u32,
    /// Segments cut for a full receive buffer.
    pub cut: u32,
    /// The longest quiet between two segments with new data, ms.
    pub quiet_ms: u32,
    /// Quiets past 250 ms.
    pub quiets: u32,
    /// When new data last came, ms.
    last: Option<u64>,
}

impl Heard {
    /// New data came at `now`.
    fn data(&mut self, now: u64) {
        if let Some(t) = self.last {
            let q = u32::try_from(now.saturating_sub(t)).unwrap_or(u32::MAX);
            self.quiet_ms = self.quiet_ms.max(q);
            self.quiets += u32::from(q > 250);
        }
        self.last = Some(now);
    }
}

/// Header flags.
pub mod flag {
    /// No more data from the sender.
    pub const FIN: u8 = 0x01;
    /// Synchronise sequence numbers.
    pub const SYN: u8 = 0x02;
    /// Reset.
    pub const RST: u8 = 0x04;
    /// Push.
    pub const PSH: u8 = 0x08;
    /// The acknowledgment field counts.
    pub const ACK: u8 = 0x10;
}

/// Where a connection is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// SYN sent.
    SynSent,
    /// Open both ways.
    Established,
    /// Our FIN sent.
    FinWait1,
    /// Our FIN acknowledged; theirs awaited.
    FinWait2,
    /// Theirs received; ours not yet sent.
    CloseWait,
    /// Both sent at once; ours not yet acknowledged.
    Closing,
    /// Theirs received, ours sent and not yet acknowledged.
    LastAck,
    /// Both done; waiting out stray segments.
    TimeWait,
    /// Over.
    Closed(End),
}

/// How a connection ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// Both sides closed.
    Done,
    /// The peer reset it (refused, when connecting).
    Reset,
    /// No answer after [`RETRIES`].
    TimedOut,
}

/// A segment read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Segment<'a> {
    /// Source port.
    pub sport: u16,
    /// Destination port.
    pub dport: u16,
    /// Sequence number.
    pub seq: u32,
    /// Acknowledgment number.
    pub ack: u32,
    /// Flags.
    pub flags: u8,
    /// The window offered.
    pub window: u16,
    /// The MSS option, when present.
    pub mss: Option<u16>,
    /// SACK permitted (in a SYN).
    pub sack_ok: bool,
    /// SACK blocks (left, right), the first `sacks` of them.
    pub sack: [(u32, u32); SACK_BLOCKS],
    /// How many SACK blocks.
    pub sacks: u8,
    /// The data.
    pub data: &'a [u8],
}

/// Reads a TCP segment from an IPv4 packet, its checksum checked.
pub fn parse<'a>(p: &Packet<'a>) -> Result<Segment<'a>, ip::Bad> {
    let t = p.payload;
    if p.proto != PROTO || t.len() < TCP_HEADER {
        return Err(ip::Bad::Malformed);
    }
    let off = usize::from(t[12] >> 4) * 4;
    if off < TCP_HEADER || off > t.len() {
        return Err(ip::Bad::Malformed);
    }
    if fold(sum(ip::pseudo(p.src, p.dst, PROTO, t.len()), t)) != 0 {
        return Err(ip::Bad::Checksum);
    }
    let mut mss = None;
    let mut sack_ok = false;
    let mut sack = [(0u32, 0u32); SACK_BLOCKS];
    let mut sacks = 0u8;
    let mut o = &t[TCP_HEADER..off];
    while let [k, rest @ ..] = o {
        match *k {
            0 => break,
            1 => o = rest,
            _ => {
                let [l, rest2 @ ..] = rest else { break };
                let l = usize::from(*l);
                if l < 2 || l - 2 > rest2.len() {
                    break;
                }
                let v = &rest2[..l - 2];
                match (*k, l) {
                    (2, 4) => mss = Some(u16::from_be_bytes([v[0], v[1]])),
                    (4, 2) => sack_ok = true,
                    (5, _) if (l - 2) % 8 == 0 => {
                        for (b, c) in sack.iter_mut().zip(v.as_chunks::<8>().0) {
                            let w =
                                |i: usize| u32::from_be_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
                            *b = (w(0), w(4));
                            sacks += 1;
                        }
                    }
                    _ => {}
                }
                o = &rest2[l - 2..];
            }
        }
    }
    let be16 = |i: usize| u16::from_be_bytes([t[i], t[i + 1]]);
    let be32 = |i: usize| u32::from_be_bytes([t[i], t[i + 1], t[i + 2], t[i + 3]]);
    Ok(Segment {
        sport: be16(0),
        dport: be16(2),
        seq: be32(4),
        ack: be32(8),
        flags: t[13],
        window: be16(14),
        mss,
        sack_ok,
        sack,
        sacks,
        data: &t[off..],
    })
}

/// `a` before `b` in sequence space.
const fn lt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

const fn le(a: u32, b: u32) -> bool {
    !lt(b, a)
}

/// One connection, with `TX` bytes to send and `RX` received.
pub struct Tcp<const TX: usize, const RX: usize> {
    state: State,
    local: (Ip, u16),
    remote: (Ip, u16),
    iss: u32,
    snd_una: u32,
    snd_nxt: u32,
    snd_max: u32,
    snd_wnd: u32,
    /// The widest window the peer has offered.
    snd_wnd_max: u32,
    wl: (u32, u32),
    rcv_nxt: u32,
    /// Unacknowledged and unsent data, from `snd_una` (the SYN aside).
    tx: [u8; TX],
    tx_len: usize,
    rx: [u8; RX],
    rx_len: usize,
    mss: u32,
    cwnd: u32,
    ssthresh: u32,
    dupacks: u8,
    recover: Option<u32>,
    resend_hole: bool,
    srtt: Option<(u64, u64)>,
    rto: u64,
    timing: Option<(u32, u64)>,
    rto_at: Option<u64>,
    /// The peer's window is shut with data waiting: when to ask again, and
    /// the wait after that.
    persist: Option<(u64, u64)>,
    /// When an empty segment out of place was last answered.
    stray_at: Option<u64>,
    retries: u8,
    ack_now: bool,
    ack_at: Option<u64>,
    unacked_segs: u8,
    fin_queued: bool,
    time_wait_end: u64,
    id: u16,
    /// The peer took SACK in its SYN.
    sack_ok: bool,
    /// Out-of-order data held in `rx` past `rx_len` (sequence runs), the
    /// most recently grown first.
    held: [(u32, u32); HELD],
    held_n: usize,
    /// The peer's SACKed runs of our data (above `snd_una`).
    sacked: [(u32, u32); HELD],
    sacked_n: usize,
    /// In recovery: holes before this are resent already.
    rxt_next: u32,
    /// A duplicate ACK in recovery lets one more hole go.
    sack_send: bool,
    heard: Heard,
    /// The window's right edge (`rcv_nxt` + window) last said to the
    /// peer: a read that moves it on by [`WINDOW_SAY`] says so at once.
    told_edge: u32,
}

/// How far the window must open past what the peer was last told before
/// a read says so at once (bytes): RFC 1122 4.2.3.3's receiver side, as
/// Linux's `tcp_cleanup_rbuf` does it (two segments' worth, or half the
/// buffer when that is less).
///
/// Before (R873, kit e6f4914a): only a window opened from entirely shut
/// was said. A buffer filled to within a segment (a long pass of the
/// loop: 814 ms at 20 KB/s is 16 KB) left the sender a window too small
/// to use, and it waited for its persist timer, doubling each time: the
/// Spotify stream went quiet up to 5 s with nothing lost on the air.
const fn window_say(rx: usize) -> u32 {
    let two = 2 * MSS as usize;
    (if rx / 2 < two { rx / 2 } else { two }) as u32
}

impl<const TX: usize, const RX: usize> Tcp<TX, RX> {
    /// A connection from `local` to `remote`, its first sequence `iss`
    /// (random, ADR-0029): the next `poll` sends the SYN.
    #[must_use]
    pub fn connect(local: (Ip, u16), remote: (Ip, u16), iss: u32) -> Self {
        Self {
            state: State::SynSent,
            local,
            remote,
            iss,
            snd_una: iss,
            snd_nxt: iss,
            snd_max: iss,
            snd_wnd: 0,
            snd_wnd_max: 0,
            wl: (0, 0),
            rcv_nxt: 0,
            tx: [0; TX],
            tx_len: 0,
            rx: [0; RX],
            rx_len: 0,
            mss: u32::from(DEFAULT_MSS),
            cwnd: 0,
            ssthresh: u32::MAX,
            dupacks: 0,
            recover: None,
            resend_hole: false,
            srtt: None,
            rto: RTO_INITIAL,
            timing: None,
            rto_at: None,
            persist: None,
            stray_at: None,
            retries: 0,
            ack_now: false,
            ack_at: None,
            unacked_segs: 0,
            told_edge: 0,
            fin_queued: false,
            time_wait_end: 0,
            id: (iss >> 16) as u16,
            sack_ok: false,
            held: [(0, 0); HELD],
            held_n: 0,
            sacked: [(0, 0); HELD],
            sacked_n: 0,
            rxt_next: iss,
            sack_send: false,
            heard: Heard {
                past_hole: 0,
                again: 0,
                cut: 0,
                quiet_ms: 0,
                quiets: 0,
                last: None,
            },
        }
    }

    /// What the data received went through since the last
    /// [`Tcp::heard_afresh`].
    #[must_use]
    pub const fn heard(&self) -> Heard {
        self.heard
    }

    /// [`Tcp::heard`] counted from now (a song's start: its quiets from
    /// its first data).
    pub fn heard_afresh(&mut self) {
        self.heard = Heard::default();
    }

    /// Where it is.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// The peer (its address and port).
    #[must_use]
    pub const fn remote(&self) -> (Ip, u16) {
        self.remote
    }

    /// The retransmit time now, ms.
    #[must_use]
    pub const fn rto(&self) -> u64 {
        self.rto
    }

    /// The congestion window, bytes.
    #[must_use]
    pub const fn cwnd(&self) -> u32 {
        self.cwnd
    }

    /// How much [`Self::write`] would take.
    #[must_use]
    pub const fn room(&self) -> usize {
        TX - self.tx_len
    }

    /// Queues data to send: how much was taken (the buffer's room).
    pub fn write(&mut self, data: &[u8]) -> usize {
        if !matches!(
            self.state,
            State::SynSent | State::Established | State::CloseWait
        ) || self.fin_queued
        {
            return 0;
        }
        let n = data.len().min(TX - self.tx_len);
        self.tx[self.tx_len..self.tx_len + n].copy_from_slice(&data[..n]);
        self.tx_len += n;
        n
    }

    /// Takes received data: how much.
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.rx_len);
        out[..n].copy_from_slice(&self.rx[..n]);
        // Held data moves with the rest: it sits at its offset from
        // `rcv_nxt` past `rx_len`.
        let extent = self.held[..self.held_n]
            .iter()
            .map(|h| h.1.wrapping_sub(self.rcv_nxt) as usize)
            .max()
            .unwrap_or(0);
        self.rx.copy_within(n..(self.rx_len + extent).min(RX), 0);
        self.rx_len -= n;
        // A window opened by enough to use is said at once ([`window_say`]).
        let edge = self.rcv_nxt.wrapping_add(u32::from(self.window()));
        if n > 0 && edge.wrapping_sub(self.told_edge) as i32 >= window_say(RX) as i32 {
            self.ack_now = true;
        }
        n
    }

    /// Whether the peer has closed its side and every byte has been read.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.rx_len == 0
            && matches!(
                self.state,
                State::CloseWait
                    | State::LastAck
                    | State::Closing
                    | State::TimeWait
                    | State::Closed(_)
            )
    }

    /// Closes our side once the queued data is sent.
    pub fn close(&mut self) {
        self.fin_queued = true;
    }

    /// When `poll` next has something to do (ms), `None` when nothing
    /// waits on time.
    #[must_use]
    pub fn timer(&self) -> Option<u64> {
        if self.state == State::TimeWait {
            return Some(self.time_wait_end);
        }
        [self.rto_at, self.ack_at, self.persist.map(|p| p.0)]
            .into_iter()
            .flatten()
            .min()
    }

    fn window(&self) -> u16 {
        (RX - self.rx_len).min(0xFFFF) as u16
    }

    fn in_flight(&self) -> u32 {
        self.snd_nxt.wrapping_sub(self.snd_una)
    }

    /// Data bytes from `snd_una` (the SYN's sequence not counted).
    fn syn_unacked(&self) -> u32 {
        u32::from(self.snd_una == self.iss)
    }

    /// Our FIN's sequence while it is queued or unacknowledged (none
    /// once it is acknowledged: FIN-WAIT-2, TIME-WAIT, closed).
    fn fin_seq(&self) -> Option<u32> {
        let acked = matches!(
            self.state,
            State::FinWait2 | State::TimeWait | State::Closed(_)
        );
        (self.fin_queued && !acked).then(|| {
            self.snd_una
                .wrapping_add(self.syn_unacked())
                .wrapping_add(self.tx_len as u32)
        })
    }

    /// Takes a segment from the peer (an IPv4 packet already read).
    pub fn input(&mut self, now: u64, p: &Packet<'_>) {
        if p.src != self.remote.0 || p.dst != self.local.0 {
            return;
        }
        let Ok(s) = parse(p) else { return };
        if s.sport != self.remote.1 || s.dport != self.local.1 {
            return;
        }
        if matches!(self.state, State::Closed(_)) {
            return;
        }
        let has = |f: u8| s.flags & f != 0;
        if self.state == State::SynSent {
            if has(flag::ACK) && s.ack != self.iss.wrapping_add(1) {
                return;
            }
            if has(flag::RST) {
                if has(flag::ACK) {
                    self.end(End::Reset);
                }
                return;
            }
            if has(flag::SYN) && has(flag::ACK) {
                self.rcv_nxt = s.seq.wrapping_add(1);
                self.snd_una = s.ack;
                self.snd_nxt = self.snd_nxt.max(s.ack);
                self.wl = (s.seq, s.ack);
                self.snd_wnd = u32::from(s.window);
                self.snd_wnd_max = self.snd_wnd;
                self.mss = u32::from(s.mss.unwrap_or(DEFAULT_MSS).clamp(64, MSS));
                self.sack_ok = s.sack_ok;
                self.cwnd = INITIAL_WINDOW * self.mss;
                if let Some((at, t0)) = self.timing.take()
                    && at == self.iss
                {
                    self.sample(now.saturating_sub(t0));
                }
                self.retries = 0;
                self.rto_at = None;
                self.state = State::Established;
                self.ack_now = true;
            }
            return;
        }
        let seg_len = s.data.len() as u32 + u32::from(has(flag::SYN)) + u32::from(has(flag::FIN));
        let wnd = u32::from(self.window());
        let acceptable = match (seg_len, wnd) {
            (0, 0) => s.seq == self.rcv_nxt,
            (0, _) => le(self.rcv_nxt, s.seq) && lt(s.seq, self.rcv_nxt.wrapping_add(wnd)),
            (_, 0) => false,
            (_, _) => {
                let last = s.seq.wrapping_add(seg_len - 1);
                (le(self.rcv_nxt, s.seq) && lt(s.seq, self.rcv_nxt.wrapping_add(wnd)))
                    || (le(self.rcv_nxt, last) && lt(last, self.rcv_nxt.wrapping_add(wnd)))
            }
        };
        if has(flag::RST) {
            // RFC 5961 3.2: exactly the next sequence resets; inside the
            // window, a challenge ACK; anything else, nothing.
            if s.seq == self.rcv_nxt {
                self.end(End::Reset);
            } else if acceptable {
                self.ack_now = true;
            }
            return;
        }
        if !acceptable {
            // data had already (the peer resent it), or past the window
            // (the buffer full)
            if !s.data.is_empty() {
                let end = s.seq.wrapping_add(s.data.len() as u32);
                if le(end, self.rcv_nxt) {
                    self.heard.again += 1;
                } else {
                    self.heard.cut += 1;
                }
            }
            if seg_len == 0 {
                self.stray(now);
            } else {
                self.ack_now = true;
            }
            return;
        }
        if has(flag::SYN) {
            // RFC 5961 4.2: a SYN on an open connection gets a challenge
            // ACK, never a reset.
            self.ack_now = true;
            return;
        }
        if !has(flag::ACK) {
            return;
        }
        // An ACK of what was never sent, or older than any window the peer
        // offered: neither is its own (RFC 5961 5.2).
        if lt(self.snd_max, s.ack) || lt(s.ack, self.snd_una.wrapping_sub(self.snd_wnd_max)) {
            self.stray(now);
            return;
        }
        if self.persist.is_some() {
            // the peer answers, its window still shut or not
            self.retries = 0;
        }
        self.take_ack(now, &s);
        if self.state == State::TimeWait || matches!(self.state, State::Closed(_)) {
            if has(flag::FIN) {
                self.ack_now = true;
            }
            return;
        }
        self.take_data(now, &s);
    }

    /// A segment out of place answered, at most once in [`STRAY_ACK_MS`].
    fn stray(&mut self, now: u64) {
        if self
            .stray_at
            .is_none_or(|t| now.saturating_sub(t) >= STRAY_ACK_MS)
        {
            self.stray_at = Some(now);
            self.ack_now = true;
        }
    }

    fn take_ack(&mut self, now: u64, s: &Segment<'_>) {
        if self.sack_ok {
            self.score(s);
        }
        if lt(self.wl.0, s.seq) || (self.wl.0 == s.seq && le(self.wl.1, s.ack)) {
            self.snd_wnd = u32::from(s.window);
            self.snd_wnd_max = self.snd_wnd_max.max(self.snd_wnd);
            self.wl = (s.seq, s.ack);
        }
        if lt(self.snd_una, s.ack) {
            let acked = s.ack.wrapping_sub(self.snd_una);
            let fin_acked = self.fin_seq().is_some_and(|f| s.ack == f.wrapping_add(1));
            let data = (acked - u32::from(fin_acked)) as usize;
            let data = data.min(self.tx_len);
            self.tx.copy_within(data..self.tx_len, 0);
            self.tx_len -= data;
            self.snd_una = s.ack;
            if lt(self.snd_nxt, self.snd_una) {
                self.snd_nxt = self.snd_una;
            }
            if let Some((at, t0)) = self.timing
                && lt(at, s.ack)
            {
                self.timing = None;
                self.sample(now.saturating_sub(t0));
            }
            self.retries = 0;
            match self.recover {
                Some(r) if lt(s.ack, r) => {
                    // A partial ACK: the next hole, at once (RFC 6582).
                    self.resend_hole = true;
                    self.cwnd = self.cwnd.saturating_sub(acked).max(self.mss) + self.mss;
                }
                Some(_) => {
                    self.recover = None;
                    self.sack_send = false;
                    self.cwnd = self.ssthresh;
                }
                None if self.cwnd < self.ssthresh => self.cwnd += acked.min(self.mss),
                None => self.cwnd += (self.mss * self.mss / self.cwnd.max(1)).max(1),
            }
            self.cwnd = self.cwnd.min(CWND_MAX);
            self.dupacks = 0;
            self.rto_at = (self.in_flight() > 0).then_some(now + self.rto);
            if fin_acked {
                self.state = match self.state {
                    State::FinWait1 => State::FinWait2,
                    State::Closing => {
                        self.time_wait_end = now + TIME_WAIT;
                        State::TimeWait
                    }
                    State::LastAck => State::Closed(End::Done),
                    s => s,
                };
                if matches!(
                    self.state,
                    State::Closed(_) | State::TimeWait | State::FinWait2
                ) {
                    self.rto_at = None;
                }
            }
        } else if s.ack == self.snd_una
            && s.data.is_empty()
            && s.flags & flag::FIN == 0
            && self.in_flight() > 0
            && u32::from(s.window) == self.snd_wnd
        {
            self.dupacks = self.dupacks.saturating_add(1);
            match (self.dupacks, self.recover) {
                (3, None) => {
                    self.ssthresh = (self.in_flight() / 2).max(2 * self.mss);
                    self.recover = Some(self.snd_max);
                    self.cwnd = self.ssthresh + 3 * self.mss;
                    self.resend_hole = true;
                    self.rxt_next = self.snd_una;
                    self.timing = None;
                }
                (d, Some(_)) if d > 3 => {
                    self.cwnd = (self.cwnd + self.mss).min(CWND_MAX);
                    self.sack_send = self.sacked_n > 0;
                }
                _ => {}
            }
        }
    }

    fn take_data(&mut self, now: u64, s: &Segment<'_>) {
        if matches!(
            self.state,
            State::CloseWait | State::Closing | State::LastAck
        ) {
            // past the peer's FIN there is nothing to take (RFC 9293
            // 3.10.7.4)
            self.ack_now |= !s.data.is_empty() || s.flags & flag::FIN != 0;
            return;
        }
        let mut data = s.data;
        let mut seq = s.seq;
        // The part already received is trimmed.
        if lt(seq, self.rcv_nxt) {
            let skip = self.rcv_nxt.wrapping_sub(seq) as usize;
            data = data.get(skip..).unwrap_or(&[]);
            seq = self.rcv_nxt;
        }
        if !data.is_empty() {
            if seq != self.rcv_nxt {
                // Past a hole: held in place; the duplicate ACK (with its
                // SACK blocks) asks for the hole.
                self.heard.past_hole += 1;
                self.heard.data(now);
                self.hold(seq, data);
                self.ack_now = true;
                return;
            }
            let n = data.len().min(RX - self.rx_len);
            self.heard.cut += u32::from(n < data.len());
            if n > 0 {
                self.heard.data(now);
            }
            self.rx[self.rx_len..self.rx_len + n].copy_from_slice(&data[..n]);
            self.rx_len += n;
            self.rcv_nxt = self.rcv_nxt.wrapping_add(n as u32);
            self.unacked_segs += 1;
            // A hole filled is said at once (RFC 5681 4.2).
            let joined = self.join_held();
            if self.unacked_segs >= 2 || n < data.len() || joined {
                self.ack_now = true;
            } else if self.ack_at.is_none() {
                self.ack_at = Some(now + ACK_DELAY);
            }
            if n < data.len() {
                return;
            }
        }
        if s.flags & flag::FIN != 0 && seq.wrapping_add(data.len() as u32) == self.rcv_nxt {
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            // what was held past the end is nobody's
            self.held_n = 0;
            self.ack_now = true;
            self.state = match self.state {
                State::Established => State::CloseWait,
                State::FinWait1 => State::Closing,
                State::FinWait2 => {
                    self.time_wait_end = now + TIME_WAIT;
                    State::TimeWait
                }
                st => st,
            };
        }
    }

    /// The peer's SACK blocks merged into the scoreboard; runs at or
    /// below `snd_una`, or past what was sent, dropped.
    fn score(&mut self, s: &Segment<'_>) {
        for &(l, r) in &s.sack[..usize::from(s.sacks)] {
            if !lt(l, r) || !le(r, self.snd_max) || !lt(self.snd_una, r) {
                continue;
            }
            let (mut l, mut r) = (if lt(l, self.snd_una) { self.snd_una } else { l }, r);
            let mut k = 0;
            while k < self.sacked_n {
                let (hl, hr) = self.sacked[k];
                if le(hl, r) && le(l, hr) {
                    if lt(hl, l) {
                        l = hl;
                    }
                    if lt(r, hr) {
                        r = hr;
                    }
                    self.sacked.copy_within(k + 1..self.sacked_n, k);
                    self.sacked_n -= 1;
                } else {
                    k += 1;
                }
            }
            if self.sacked_n < HELD {
                self.sacked[self.sacked_n] = (l, r);
                self.sacked_n += 1;
            }
        }
        // The cumulative ACK moved past some: those are gone.
        let ack = s.ack;
        let mut k = 0;
        while k < self.sacked_n {
            if le(self.sacked[k].1, ack) {
                self.sacked.copy_within(k + 1..self.sacked_n, k);
                self.sacked_n -= 1;
            } else {
                k += 1;
            }
        }
    }

    /// The nearest SACKed run's left edge past `seq`.
    fn next_sacked_left(&self, seq: u32) -> Option<u32> {
        self.sacked[..self.sacked_n]
            .iter()
            .map(|h| h.0)
            .filter(|&l| lt(seq, l))
            .min_by_key(|&l| l.wrapping_sub(seq))
    }

    /// The next hole to resend: from `rxt_next` (past `snd_una`), skipping
    /// SACKed runs, up to the next SACKed edge and one segment; none past
    /// the highest SACKed byte (beyond it nothing is known lost).
    fn next_hole(&self) -> Option<(u32, u32)> {
        let highest = self.sacked[..self.sacked_n]
            .iter()
            .map(|h| h.1)
            .max_by_key(|&r| r.wrapping_sub(self.snd_una))?;
        let mut at = if lt(self.rxt_next, self.snd_una) {
            self.snd_una
        } else {
            self.rxt_next
        };
        loop {
            if !lt(at, highest) {
                return None;
            }
            match self.sacked[..self.sacked_n]
                .iter()
                .find(|h| le(h.0, at) && lt(at, h.1))
            {
                Some(h) => at = h.1,
                None => break,
            }
        }
        let end = self.next_sacked_left(at).unwrap_or(highest);
        let cap = at.wrapping_add(self.mss);
        Some((at, if lt(cap, end) { cap } else { end }))
    }

    /// Out-of-order `data` at `seq` (past `rcv_nxt`) written to its place
    /// in `rx` and remembered as a run, merged with the runs it touches.
    fn hold(&mut self, seq: u32, data: &[u8]) {
        let off = seq.wrapping_sub(self.rcv_nxt) as usize;
        let room = RX - self.rx_len;
        if off >= room {
            return;
        }
        let n = data.len().min(room - off);
        let at = self.rx_len + off;
        self.rx[at..at + n].copy_from_slice(&data[..n]);
        let (mut l, mut r) = (seq, seq.wrapping_add(n as u32));
        // Merge every run this one touches or overlaps.
        let mut k = 0;
        while k < self.held_n {
            let (hl, hr) = self.held[k];
            if le(hl, r) && le(l, hr) {
                if lt(hl, l) {
                    l = hl;
                }
                if lt(r, hr) {
                    r = hr;
                }
                self.held.copy_within(k + 1..self.held_n, k);
                self.held_n -= 1;
            } else {
                k += 1;
            }
        }
        // The newest first; past [`HELD`] runs the oldest is forgotten (its
        // bytes stay, unreported: the peer resends them).
        let keep = self.held_n.min(HELD - 1);
        self.held.copy_within(0..keep, 1);
        self.held[0] = (l, r);
        self.held_n = keep + 1;
    }

    /// Runs the in-order data has reached joined to it: whether any were.
    fn join_held(&mut self) -> bool {
        let mut any = false;
        loop {
            let mut moved = false;
            let mut k = 0;
            while k < self.held_n {
                let (l, r) = self.held[k];
                if le(l, self.rcv_nxt) {
                    if lt(self.rcv_nxt, r) {
                        let more = r.wrapping_sub(self.rcv_nxt) as usize;
                        self.rx_len += more;
                        self.rcv_nxt = r;
                        any = true;
                        moved = true;
                    }
                    self.held.copy_within(k + 1..self.held_n, k);
                    self.held_n -= 1;
                } else {
                    k += 1;
                }
            }
            if !moved {
                return any;
            }
        }
    }

    fn sample(&mut self, r: u64) {
        let (srtt, var) = match self.srtt {
            None => (r, r / 2),
            Some((s, v)) => {
                let d = s.abs_diff(r);
                ((7 * s + r) / 8, (3 * v + d) / 4)
            }
        };
        self.srtt = Some((srtt, var));
        self.rto = (srtt + (4 * var).max(1)).clamp(RTO_MIN, RTO_MAX);
    }

    fn end(&mut self, e: End) {
        self.state = State::Closed(e);
        self.rto_at = None;
        self.persist = None;
        self.ack_at = None;
    }

    /// The next packet to send into `out` (call until `None`): its length.
    pub fn poll(&mut self, now: u64, out: &mut [u8]) -> Option<usize> {
        match self.state {
            State::Closed(_) => return None,
            State::TimeWait if now >= self.time_wait_end => {
                self.end(End::Done);
                return None;
            }
            _ => {}
        }
        if let Some(t) = self.rto_at
            && now >= t
        {
            self.retries += 1;
            if self.retries > RETRIES {
                self.end(End::TimedOut);
                return None;
            }
            if self.state != State::SynSent {
                self.ssthresh = (self.in_flight() / 2).max(2 * self.mss);
                self.cwnd = self.mss;
                self.recover = None;
                self.dupacks = 0;
            }
            if self.srtt.is_some() || self.retries > 1 {
                self.rto = (self.rto * 2).min(RTO_MAX);
            }
            self.timing = None;
            // After a timeout everything is resent from the oldest byte:
            // the scoreboard is dropped (the peer may have discarded what
            // it held, RFC 2018).
            self.sacked_n = 0;
            self.sack_send = false;
            // Go back to the oldest unacknowledged byte.
            self.snd_nxt = self.snd_una;
            self.rto_at = Some(now + self.rto);
            if self.state == State::SynSent {
                self.snd_nxt = self.iss.wrapping_add(1);
                return self.emit(out, self.iss, flag::SYN, &[], true);
            }
        }
        if self.state == State::SynSent {
            if self.snd_nxt == self.iss {
                self.snd_nxt = self.iss.wrapping_add(1);
                self.snd_max = self.snd_nxt;
                self.timing = Some((self.iss, now));
                self.rto_at = Some(now + self.rto);
                return self.emit(out, self.iss, flag::SYN, &[], true);
            }
            return None;
        }
        if self.resend_hole {
            self.resend_hole = false;
            let upto = self.next_sacked_left(self.snd_una);
            if let Some(n) = self.segment(now, out, self.snd_una, true, upto) {
                // That hole is out: SACK's resends go on from its end.
                let seg = self.snd_una.wrapping_add(self.mss);
                let end = match upto {
                    Some(u) if lt(u, seg) => u,
                    _ => seg,
                };
                if lt(self.rxt_next, end) {
                    self.rxt_next = end;
                }
                return Some(n);
            }
        }
        if self.sack_send && self.recover.is_some() {
            self.sack_send = false;
            if let Some((a, b)) = self.next_hole() {
                self.rxt_next = b;
                if let Some(n) = self.segment(now, out, a, true, Some(b)) {
                    return Some(n);
                }
            }
        }
        // New data within the windows.
        let window = self.snd_wnd.min(self.cwnd);
        let sent = self.snd_nxt.wrapping_sub(self.snd_una) as usize;
        let can = (window as usize).saturating_sub(sent);
        let left = self.tx_len.saturating_sub(sent);
        let open = matches!(
            self.state,
            State::Established
                | State::CloseWait
                | State::FinWait1
                | State::LastAck
                | State::Closing
        );
        if open && left > 0 && can > 0 {
            self.persist = None;
            let seq = self.snd_nxt;
            return self.segment(now, out, seq, false, None);
        }
        // The window shut with data waiting and nothing on its way: the
        // word that it opened may have been lost, so it is asked for.
        if open && left > 0 && sent == 0 && self.snd_wnd == 0 {
            // (a timeout's own timer would count down the connection)
            self.rto_at = None;
            match self.persist {
                None => self.persist = Some((now + self.rto, self.rto)),
                Some((t, wait)) if now >= t => {
                    self.retries += 1;
                    if self.retries > RETRIES {
                        self.end(End::TimedOut);
                        return None;
                    }
                    let wait = (wait * 2).min(RTO_MAX);
                    self.persist = Some((now + wait, wait));
                    let seq = self.snd_una.wrapping_sub(1);
                    return self.emit(out, seq, flag::ACK, &[], false);
                }
                Some(_) => {}
            }
        } else {
            self.persist = None;
        }
        // Our FIN, once everything before it is out.
        if let Some(f) = self.fin_seq()
            && left == 0
            && le(self.snd_nxt, f)
        {
            self.state = match self.state {
                State::Established => State::FinWait1,
                State::CloseWait => State::LastAck,
                s => s,
            };
            self.snd_nxt = f.wrapping_add(1);
            if lt(self.snd_max, self.snd_nxt) {
                self.snd_max = self.snd_nxt;
            }
            if self.rto_at.is_none() {
                self.rto_at = Some(now + self.rto);
            }
            return self.emit(out, f, flag::FIN | flag::ACK, &[], false);
        }
        if self.ack_now || self.ack_at.is_some_and(|t| now >= t) {
            return self.emit(out, self.snd_nxt, flag::ACK, &[], false);
        }
        None
    }

    /// A segment of our data from `seq` (a resend when `resend`), cut at
    /// `upto` when given.
    fn segment(
        &mut self,
        now: u64,
        out: &mut [u8],
        seq: u32,
        resend: bool,
        upto: Option<u32>,
    ) -> Option<usize> {
        let off = seq.wrapping_sub(self.snd_una) as usize;
        if off >= self.tx_len {
            return None;
        }
        let mut n = (self.tx_len - off).min(self.mss as usize);
        if let Some(u) = upto
            && lt(seq, u)
        {
            n = n.min(u.wrapping_sub(seq) as usize);
        }
        let n = if resend {
            n
        } else {
            let window = self.snd_wnd.min(self.cwnd) as usize;
            n.min(window.saturating_sub(off))
        };
        if n == 0 {
            return None;
        }
        let end = seq.wrapping_add(n as u32);
        if lt(self.snd_nxt, end) {
            self.snd_nxt = end;
        }
        if lt(self.snd_max, end) {
            self.snd_max = end;
            if self.timing.is_none() && !resend {
                self.timing = Some((seq, now));
            }
        }
        if self.rto_at.is_none() {
            self.rto_at = Some(now + self.rto);
        }
        let (lo, hi) = (off, off + n);
        let mut tmp = [0u8; MSS as usize];
        tmp[..n].copy_from_slice(&self.tx[lo..hi]);
        self.emit(out, seq, flag::ACK | flag::PSH, &tmp[..n], false)
    }

    fn emit(
        &mut self,
        out: &mut [u8],
        seq: u32,
        flags: u8,
        data: &[u8],
        syn: bool,
    ) -> Option<usize> {
        // The SYN: MSS, then SACK permitted. A pure ACK: the SACK blocks
        // (never on data: 36 bytes of options would push a full segment
        // past the link).
        let blocks = if !syn && data.is_empty() && self.sack_ok && flags & flag::ACK != 0 {
            self.held_n.min(SACK_BLOCKS)
        } else {
            0
        };
        let opt = if syn {
            8
        } else if blocks > 0 {
            4 + 8 * blocks
        } else {
            0
        };
        let tl = TCP_HEADER + opt + data.len();
        let n = HEADER + tl;
        if out.len() < n {
            return None;
        }
        self.id = self.id.wrapping_add(1);
        ip::header(out, (self.local.0, self.remote.0), PROTO, self.id, tl);
        let t = &mut out[HEADER..n];
        t[0..2].copy_from_slice(&self.local.1.to_be_bytes());
        t[2..4].copy_from_slice(&self.remote.1.to_be_bytes());
        t[4..8].copy_from_slice(&seq.to_be_bytes());
        let ack = if flags & flag::ACK != 0 {
            self.rcv_nxt
        } else {
            0
        };
        t[8..12].copy_from_slice(&ack.to_be_bytes());
        t[12] = (((TCP_HEADER + opt) / 4) as u8) << 4;
        t[13] = flags;
        t[14..16].copy_from_slice(&self.window().to_be_bytes());
        if flags & flag::ACK != 0 {
            self.told_edge = self.rcv_nxt.wrapping_add(u32::from(self.window()));
        }
        t[16..20].copy_from_slice(&[0; 4]);
        if syn {
            t[20..28].copy_from_slice(&[2, 4, (MSS >> 8) as u8, MSS as u8, 1, 1, 4, 2]);
        } else if blocks > 0 {
            t[20..24].copy_from_slice(&[1, 1, 5, (2 + 8 * blocks) as u8]);
            for (k, (l, r)) in self.held[..blocks].iter().enumerate() {
                t[24 + 8 * k..28 + 8 * k].copy_from_slice(&l.to_be_bytes());
                t[28 + 8 * k..32 + 8 * k].copy_from_slice(&r.to_be_bytes());
            }
        }
        t[TCP_HEADER + opt..].copy_from_slice(data);
        let c = fold(sum(ip::pseudo(self.local.0, self.remote.0, PROTO, tl), t));
        t[16..18].copy_from_slice(&c.to_be_bytes());
        if flags & flag::ACK != 0 {
            self.ack_now = false;
            self.ack_at = None;
            self.unacked_segs = 0;
        }
        Some(n)
    }
}
