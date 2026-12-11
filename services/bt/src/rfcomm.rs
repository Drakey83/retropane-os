//! RFCOMM (Bluetooth's adaptation of ETSI TS 07.10), only as HFP and HSP
//! need it: one multiplexer on one L2CAP channel, a few data channels,
//! credit-based flow control, every frame's FCS checked. No allocation
//! and no I/O: frames come in whole (one per L2CAP packet) and go out
//! through the caller's `send`.
//!
//! Rule 0. Windows Mobile's stack turns RFCOMM into virtual COM ports any
//! program may open (serial port, dial-up, OBEX), so every server channel
//! a profile registered is open to a stranger in range. Ours has no
//! serial ports: a channel opens only to a server channel the caller
//! registered (the headset profiles' own, ADR-0033 R11) or one it asked
//! for itself, everything else is refused with DM at its SABM; credit
//! flow control is always asked for and a peer sending past its credits
//! is cut off; the multiplexer's commands are read with their lengths
//! checked against the frame, and an unknown one is answered NSC.

/// The longest information field this side takes (L2CAP's 672 less the
/// frame's six bytes of header, credit and FCS).
pub const MAX_INFO: usize = 666;
/// Data channels open at most (HFP and HSP: one each, and a spare).
pub const CHANNELS: usize = 3;
/// Credits given at a time (PN's K field holds at most 7).
pub const CREDITS: u8 = 7;

/// Frame types (the control field with the P/F bit clear).
pub mod ctl {
    /// Set asynchronous balanced mode: open a channel.
    pub const SABM: u8 = 0x2F;
    /// Unnumbered acknowledgement.
    pub const UA: u8 = 0x63;
    /// Disconnected mode: refused or not open.
    pub const DM: u8 = 0x0F;
    /// Disconnect.
    pub const DISC: u8 = 0x43;
    /// Unnumbered information with header check: data.
    pub const UIH: u8 = 0xEF;
    /// The poll/final bit.
    pub const PF: u8 = 0x10;
}

/// The multiplexer's commands (type octet, C/R and EA bits clear).
pub mod mux {
    /// Parameter negotiation.
    pub const PN: u8 = 0x80;
    /// Test (echo).
    pub const TEST: u8 = 0x20;
    /// Flow control on (aggregate).
    pub const FCON: u8 = 0xA0;
    /// Flow control off (aggregate).
    pub const FCOFF: u8 = 0x60;
    /// Modem status.
    pub const MSC: u8 = 0xE0;
    /// Not supported.
    pub const NSC: u8 = 0x10;
    /// Remote port negotiation.
    pub const RPN: u8 = 0x90;
    /// Remote line status.
    pub const RLS: u8 = 0x50;
}

/// The modem status this side sends: ready to communicate and ready to
/// receive, the bits a headset waits for (EA, RTC, RTR, DV).
const MSC_READY: u8 = 0x8D;

const fn table() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u8;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xE0 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}
/// TS 07.10's CRC-8 (x^8 + x^2 + x + 1, reflected), made at compile time.
static CRC: [u8; 256] = table();

/// The FCS of `bytes`.
#[must_use]
pub fn fcs(bytes: &[u8]) -> u8 {
    0xFF - bytes.iter().fold(0xFF, |c, &b| CRC[usize::from(c ^ b)])
}

fn fcs_ok(bytes: &[u8], got: u8) -> bool {
    CRC[usize::from(bytes.iter().fold(0xFF, |c, &b| CRC[usize::from(c ^ b)]) ^ got)] == 0xCF
}

/// A frame read whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Frame<'a> {
    /// Its DLCI.
    pub dlci: u8,
    /// The address's C/R bit.
    pub cr: bool,
    /// Its type ([`ctl`]), P/F clear.
    pub kind: u8,
    /// The P/F bit.
    pub pf: bool,
    /// Credits it carried (a UIH with P/F set, credit flow on).
    pub credits: u8,
    /// Its information.
    pub info: &'a [u8],
}

/// Why a frame or a command was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Too short, a length that disagrees with the frame, or a field
    /// without its EA bit.
    Malformed,
    /// The FCS didn't match.
    Fcs,
    /// Longer than this side takes.
    TooLong,
    /// Nowhere to put it (every channel in use) or no credit to send.
    Busy,
    /// No such channel open.
    NotOpen,
}

/// Reads one frame; `cfc` is whether credit flow control is on (a UIH
/// with P/F set then carries a credit byte first).
///
/// # Errors
/// [`Error::Malformed`], [`Error::Fcs`] or [`Error::TooLong`].
pub fn read(f: &[u8], cfc: bool) -> Result<Frame<'_>, Error> {
    if f.len() < 4 || f[0] & 1 == 0 {
        return Err(Error::Malformed);
    }
    let (len, hdr) = if f[2] & 1 == 1 {
        (usize::from(f[2] >> 1), 3)
    } else {
        (usize::from(f[2] >> 1) | usize::from(f[3]) << 7, 4)
    };
    if len > MAX_INFO {
        return Err(Error::TooLong);
    }
    let kind = f[1] & !ctl::PF;
    let pf = f[1] & ctl::PF != 0;
    let credit = usize::from(kind == ctl::UIH && pf && cfc);
    if f.len() != hdr + credit + len + 1 {
        return Err(Error::Malformed);
    }
    let checked = if kind == ctl::UIH { 2 } else { hdr };
    if !fcs_ok(&f[..checked], f[f.len() - 1]) {
        return Err(Error::Fcs);
    }
    Ok(Frame {
        dlci: f[0] >> 2,
        cr: f[0] & 2 != 0,
        kind,
        pf,
        credits: if credit == 1 { f[hdr] } else { 0 },
        info: &f[hdr + credit..hdr + credit + len],
    })
}

/// Writes one frame into `out`: its length. `credits`, if any, goes in a
/// UIH with P/F set (credit flow on).
fn write(
    out: &mut [u8],
    dlci: u8,
    cr: bool,
    kind: u8,
    pf: bool,
    credits: Option<u8>,
    info: &[u8],
) -> usize {
    out[0] = dlci << 2 | u8::from(cr) << 1 | 1;
    out[1] = kind | if pf || credits.is_some() { ctl::PF } else { 0 };
    let len = info.len();
    let hdr = if len < 128 {
        out[2] = (len as u8) << 1 | 1;
        3
    } else {
        out[2] = (len as u8) << 1;
        out[3] = (len >> 7) as u8;
        4
    };
    let mut at = hdr;
    if let Some(c) = credits {
        out[at] = c;
        at += 1;
    }
    out[at..at + len].copy_from_slice(info);
    at += len;
    let checked = if kind == ctl::UIH { 2 } else { hdr };
    out[at] = fcs(&out[..checked]);
    at + 1
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Asked for (PN or SABM sent), not yet answered.
    Opening,
    /// Open: data flows.
    Open,
}

#[derive(Clone, Copy, Debug)]
struct Chan {
    dlci: u8,
    state: State,
    /// Credits the peer gave this side (frames it may send).
    tx: u16,
    /// Credits this side gave the peer, not yet used.
    rx: u8,
    /// The information field's agreed size.
    n1: u16,
}

/// What a frame meant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Got<'a> {
    /// Nothing for the caller.
    Nothing,
    /// The multiplexer is open (both ways).
    MuxOpen,
    /// A data channel opened: its server channel.
    Open(u8),
    /// Data on a channel.
    Data(u8, &'a [u8]),
    /// A channel closed (or was refused): its server channel.
    Closed(u8),
    /// The peer refused a channel (DM), or one it asked for was refused
    /// here: its server channel.
    Refused(u8),
    /// The multiplexer closed: every channel with it.
    MuxClosed,
    /// The peer broke the rules (a bad frame, data past its credits):
    /// the caller closes the L2CAP channel.
    Broken,
}

/// One RFCOMM session.
#[derive(Clone, Debug)]
pub struct Mux<'s> {
    initiator: bool,
    open: bool,
    /// Server channels a peer may open here.
    servers: &'s [u8],
    chans: [Option<Chan>; CHANNELS],
}

impl<'s> Mux<'s> {
    /// A session; `initiator` if this side opens it (sends SABM on DLCI
    /// 0); `servers`, the server channels (1-30) a peer may open here.
    #[must_use]
    pub const fn new(initiator: bool, servers: &'s [u8]) -> Self {
        Self {
            initiator,
            open: false,
            servers,
            chans: [None; CHANNELS],
        }
    }

    /// The address C/R bit for a command (and every UIH) from this side.
    fn cmd(&self) -> bool {
        self.initiator
    }

    fn send(
        &mut self,
        dlci: u8,
        kind: u8,
        pf: bool,
        credits: Option<u8>,
        info: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) {
        let cr = if kind == ctl::UA || kind == ctl::DM {
            !self.cmd()
        } else {
            self.cmd()
        };
        let mut out = [0u8; MAX_INFO + 6];
        let n = write(&mut out, dlci, cr, kind, pf, credits, info);
        send(&out[..n]);
    }

    /// A multiplexer command (or response) on DLCI 0.
    fn mux_send(&mut self, ty: u8, command: bool, value: &[u8], send: &mut dyn FnMut(&[u8])) {
        let mut b = [0u8; 16];
        b[0] = ty | u8::from(command) << 1 | 1;
        b[1] = (value.len() as u8) << 1 | 1;
        b[2..2 + value.len()].copy_from_slice(value);
        self.send(0, ctl::UIH, false, None, &b[..2 + value.len()], send);
    }

    /// The DLCI of `channel`: on the peer's side when `theirs`.
    fn dlci(&self, channel: u8, theirs: bool) -> u8 {
        // A server on the session's responder has D = 0, on its
        // initiator D = 1 (RFCOMM 1.1, 5.4).
        let on_initiator = if theirs {
            !self.initiator
        } else {
            self.initiator
        };
        channel << 1 | u8::from(on_initiator)
    }

    fn chan(&mut self, dlci: u8) -> Option<&mut Chan> {
        self.chans.iter_mut().flatten().find(|c| c.dlci == dlci)
    }

    /// Opens the session (initiator only): SABM on DLCI 0.
    pub fn start(&mut self, send: &mut dyn FnMut(&[u8])) {
        self.send(0, ctl::SABM, true, None, &[], send);
    }

    /// Asks the peer for its server `channel` (found by SDP as an HFP or
    /// HSP service): PN first, then SABM once it answers.
    ///
    /// # Errors
    /// [`Error::Busy`] with every channel in use; [`Error::NotOpen`] before
    /// the session is open or for a channel outside 1-30.
    pub fn connect(&mut self, channel: u8, send: &mut dyn FnMut(&[u8])) -> Result<(), Error> {
        if !self.open || !(1..=30).contains(&channel) {
            return Err(Error::NotOpen);
        }
        let dlci = self.dlci(channel, true);
        let slot = self
            .chans
            .iter_mut()
            .find(|c| c.is_none())
            .ok_or(Error::Busy)?;
        *slot = Some(Chan {
            dlci,
            state: State::Opening,
            tx: 0,
            rx: CREDITS,
            n1: MAX_INFO as u16,
        });
        let pn = pn_value(dlci, 0xF0, MAX_INFO as u16, CREDITS);
        self.mux_send(mux::PN, true, &pn, send);
        Ok(())
    }

    /// Sends `data` on `channel` (one frame, at most the agreed size).
    ///
    /// # Errors
    /// [`Error::NotOpen`], [`Error::TooLong`], or [`Error::Busy`] with no
    /// credit left (the peer gives more as it reads).
    pub fn write(
        &mut self,
        channel: u8,
        data: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Result<(), Error> {
        let c = self
            .chans
            .iter_mut()
            .flatten()
            .find(|c| c.dlci >> 1 == channel && c.state == State::Open)
            .ok_or(Error::NotOpen)?;
        if data.len() > usize::from(c.n1) {
            return Err(Error::TooLong);
        }
        if c.tx == 0 {
            return Err(Error::Busy);
        }
        c.tx -= 1;
        let dlci = c.dlci;
        self.send(dlci, ctl::UIH, false, None, data, send);
        Ok(())
    }

    /// The most `channel` takes in one frame (agreed by PN), if open.
    #[must_use]
    pub fn n1(&self, channel: u8) -> Option<u16> {
        self.chans
            .iter()
            .flatten()
            .find(|c| c.dlci >> 1 == channel && c.state == State::Open)
            .map(|c| c.n1)
    }

    /// Closes `channel` (DISC); the peer's UA ends it.
    pub fn close(&mut self, channel: u8, send: &mut dyn FnMut(&[u8])) {
        if let Some(dlci) = self
            .chans
            .iter()
            .flatten()
            .find(|c| c.dlci >> 1 == channel)
            .map(|c| c.dlci)
        {
            self.send(dlci, ctl::DISC, true, None, &[], send);
        }
    }

    /// A frame from the peer.
    pub fn input<'f>(&mut self, frame: &'f [u8], send: &mut dyn FnMut(&[u8])) -> Got<'f> {
        let Ok(f) = read(frame, true) else {
            return Got::Broken;
        };
        match (f.dlci, f.kind) {
            (0, ctl::SABM) => {
                if self.initiator {
                    return Got::Broken;
                }
                self.open = true;
                self.send(0, ctl::UA, true, None, &[], send);
                Got::MuxOpen
            }
            (0, ctl::UA) if self.initiator && !self.open => {
                self.open = true;
                Got::MuxOpen
            }
            (0, ctl::DM | ctl::DISC) => {
                if f.kind == ctl::DISC {
                    self.send(0, ctl::UA, true, None, &[], send);
                }
                self.open = false;
                self.chans = [None; CHANNELS];
                Got::MuxClosed
            }
            (0, ctl::UIH) => self.command(f.info, send),
            (_, _) if !self.open => Got::Broken,
            (d, ctl::SABM) => {
                let ch = d >> 1;
                let ours = d & 1 == u8::from(self.initiator);
                let known = self.chan(d).is_some_and(|c| c.state == State::Opening);
                if !ours || !self.servers.contains(&ch) {
                    if let Some(s) = self
                        .chans
                        .iter_mut()
                        .find(|c| c.is_some_and(|c| c.dlci == d))
                    {
                        *s = None;
                    }
                    self.send(d, ctl::DM, true, None, &[], send);
                    return Got::Refused(ch);
                }
                if !known {
                    // No PN came first: TS 07.10's defaults, credit flow
                    // off, which this side doesn't take.
                    self.send(d, ctl::DM, true, None, &[], send);
                    return Got::Refused(ch);
                }
                if let Some(c) = self.chan(d) {
                    c.state = State::Open;
                }
                self.send(d, ctl::UA, true, None, &[], send);
                self.mux_send(mux::MSC, true, &[d << 2 | 3, MSC_READY], send);
                Got::Open(ch)
            }
            (d, ctl::UA) => match self.chan(d) {
                Some(c) if c.state == State::Opening => {
                    c.state = State::Open;
                    self.mux_send(mux::MSC, true, &[d << 2 | 3, MSC_READY], send);
                    Got::Open(d >> 1)
                }
                Some(_) => {
                    // The UA to our DISC.
                    if let Some(s) = self
                        .chans
                        .iter_mut()
                        .find(|c| c.is_some_and(|c| c.dlci == d))
                    {
                        *s = None;
                    }
                    Got::Closed(d >> 1)
                }
                None => Got::Nothing,
            },
            (d, ctl::DM) => {
                if let Some(s) = self
                    .chans
                    .iter_mut()
                    .find(|c| c.is_some_and(|c| c.dlci == d))
                {
                    *s = None;
                    return Got::Refused(d >> 1);
                }
                Got::Nothing
            }
            (d, ctl::DISC) => {
                let had = self
                    .chans
                    .iter_mut()
                    .find(|c| c.is_some_and(|c| c.dlci == d));
                let was = had.is_some();
                if let Some(s) = had {
                    *s = None;
                }
                self.send(
                    d,
                    if was { ctl::UA } else { ctl::DM },
                    true,
                    None,
                    &[],
                    send,
                );
                if was {
                    Got::Closed(d >> 1)
                } else {
                    Got::Nothing
                }
            }
            (d, ctl::UIH) => {
                let Some(c) = self.chan(d) else {
                    self.send(d, ctl::DM, true, None, &[], send);
                    return Got::Nothing;
                };
                if c.state != State::Open {
                    return Got::Broken;
                }
                c.tx = c.tx.saturating_add(u16::from(f.credits));
                if f.info.is_empty() {
                    return Got::Nothing;
                }
                if c.rx == 0 || f.info.len() > usize::from(c.n1) {
                    // Past its credits or its size: the rules broken.
                    return Got::Broken;
                }
                c.rx -= 1;
                if c.rx <= CREDITS / 2 {
                    let give = CREDITS - c.rx;
                    c.rx = CREDITS;
                    self.send(d, ctl::UIH, true, Some(give), &[], send);
                }
                Got::Data(d >> 1, f.info)
            }
            _ => Got::Nothing,
        }
    }

    /// A multiplexer command or response on DLCI 0.
    fn command<'f>(&mut self, info: &'f [u8], send: &mut dyn FnMut(&[u8])) -> Got<'f> {
        if info.len() < 2 || info[0] & 1 == 0 || info[1] & 1 == 0 {
            return Got::Broken;
        }
        let ty = info[0] & 0xFC;
        let command = info[0] & 2 != 0;
        let len = usize::from(info[1] >> 1);
        let Some(v) = info.get(2..2 + len) else {
            return Got::Broken;
        };
        match (ty, command) {
            (mux::PN, _) if len == 8 => self.pn(v, command, send),
            (mux::MSC, true) if len >= 2 => {
                let mut r = [0u8; 2];
                r.copy_from_slice(&v[..2]);
                self.mux_send(mux::MSC, false, &r, send);
                Got::Nothing
            }
            (mux::TEST | mux::RPN | mux::RLS | mux::FCON | mux::FCOFF, true) if len <= 14 => {
                // Echoed (RPN and RLS: the values as asked; flow control
                // by credits makes FCon and FCoff no-ops).
                let mut r = [0u8; 14];
                r[..len].copy_from_slice(v);
                self.mux_send(ty, false, &r[..len], send);
                Got::Nothing
            }
            (_, true) => {
                self.mux_send(mux::NSC, false, &[info[0]], send);
                Got::Nothing
            }
            _ => Got::Nothing,
        }
    }

    /// Parameter negotiation: a peer's request for one of our server
    /// channels, or the answer to ours.
    fn pn<'f>(&mut self, v: &[u8], command: bool, send: &mut dyn FnMut(&[u8])) -> Got<'f> {
        let dlci = v[0] & 0x3F;
        let ch = dlci >> 1;
        let cl = v[1] & 0xF0;
        let n1 = u16::from_le_bytes([v[4], v[5]]).clamp(1, MAX_INFO as u16);
        let k = v[7] & 7;
        if command {
            let ours = dlci & 1 == u8::from(self.initiator);
            // Credit flow control is required: a peer that doesn't ask
            // for it (CL 0xF) is refused.
            if !ours || !self.servers.contains(&ch) || cl != 0xF0 {
                self.send(dlci, ctl::DM, true, None, &[], send);
                return Got::Refused(ch);
            }
            if self.chan(dlci).is_none() {
                let Some(slot) = self.chans.iter_mut().find(|c| c.is_none()) else {
                    self.send(dlci, ctl::DM, true, None, &[], send);
                    return Got::Refused(ch);
                };
                *slot = Some(Chan {
                    dlci,
                    state: State::Opening,
                    tx: 0,
                    rx: CREDITS,
                    n1,
                });
            }
            if let Some(c) = self.chan(dlci) {
                c.tx = u16::from(k);
                c.n1 = n1;
            }
            self.mux_send(mux::PN, false, &pn_value(dlci, 0xE0, n1, CREDITS), send);
            Got::Nothing
        } else {
            let Some(c) = self.chan(dlci) else {
                return Got::Nothing;
            };
            if c.state != State::Opening || cl != 0xE0 {
                // The peer won't do credit flow: closed here.
                if let Some(s) = self
                    .chans
                    .iter_mut()
                    .find(|s| s.is_some_and(|s| s.dlci == dlci))
                {
                    *s = None;
                }
                return Got::Refused(ch);
            }
            c.tx = u16::from(k);
            c.n1 = n1.min(c.n1);
            self.send(dlci, ctl::SABM, true, None, &[], send);
            Got::Nothing
        }
    }
}

/// PN's eight bytes: the DLCI, UIH frames with `cl` (credit flow: 0xF0
/// asked, 0xE0 agreed), priority 0, the timer and retries unused, N1 and
/// the initial credits.
fn pn_value(dlci: u8, cl: u8, n1: u16, k: u8) -> [u8; 8] {
    let n = n1.to_le_bytes();
    [dlci, cl, 0, 0, n[0], n[1], 0, k & 7]
}
