//! L2CAP's signalling channel (CID 1; Bluetooth 1.2, Volume 3 Part A 4):
//! channels opened, configured and closed, each way, on one link. No
//! allocation and no I/O: `signal` reads what the remote sent and writes
//! the answers into the caller's buffer, which the caller sends on CID 1.
//!
//! Rule 0. Windows Mobile's stack opens a channel for any PSM a profile
//! registered and parses configuration options it doesn't know by their
//! lengths alone. Ours refuses a PSM outside the transport's allowlist
//! ([`crate::allow`]) before anything else, answers an unknown option it
//! must understand with "unknown option" (a hint is passed over), never
//! reads a command past its stated length or a length past the packet,
//! and holds its channels in a fixed table: a stranger can neither make
//! it allocate nor reach a profile the owner didn't allow.

use crate::allow::{Transport, psm_allowed};

/// The signalling channel's CID.
pub const SIGNALLING: u16 = 0x0001;
/// The first CID this host gives a channel.
pub const FIRST_CID: u16 = 0x0040;
/// The largest payload this host takes on a channel (its MTU): the
/// specification's default, 672. Claude's call (the owner's delegation
/// 2026-11-30): everything this radio may receive (HID reports, SDP's
/// answers in pieces, AVDTP's and AVRCP's signals) fits, so the remote
/// needn't be asked and each link's reassembly stays small.
pub const IN_MTU: u16 = 672;
/// The smallest MTU the specification lets a remote set.
pub const MIN_MTU: u16 = 48;

/// Signalling command codes.
pub mod code {
    /// Command reject.
    pub const REJECT: u8 = 0x01;
    /// Connection request.
    pub const CONN_REQ: u8 = 0x02;
    /// Connection response.
    pub const CONN_RSP: u8 = 0x03;
    /// Configuration request.
    pub const CONF_REQ: u8 = 0x04;
    /// Configuration response.
    pub const CONF_RSP: u8 = 0x05;
    /// Disconnection request.
    pub const DISC_REQ: u8 = 0x06;
    /// Disconnection response.
    pub const DISC_RSP: u8 = 0x07;
    /// Echo request.
    pub const ECHO_REQ: u8 = 0x08;
    /// Echo response.
    pub const ECHO_RSP: u8 = 0x09;
    /// Information request.
    pub const INFO_REQ: u8 = 0x0A;
    /// Information response.
    pub const INFO_RSP: u8 = 0x0B;
}

/// Connection results.
pub mod result {
    /// Success.
    pub const OK: u16 = 0x0000;
    /// Pending.
    pub const PENDING: u16 = 0x0001;
    /// The PSM isn't supported (the allowlist's refusal).
    pub const NO_PSM: u16 = 0x0002;
    /// No resources (the table is full).
    pub const NO_ROOM: u16 = 0x0004;
}

/// What happened to a channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// Open both ways: this host's CID, its PSM, the remote's MTU.
    Opened {
        /// This host's CID.
        cid: u16,
        /// The protocol.
        psm: u16,
        /// The most the remote takes in one payload.
        mtu: u16,
    },
    /// Closed (by either side).
    Closed {
        /// This host's CID.
        cid: u16,
    },
    /// Refused (by the remote, or by this host's allowlist): the PSM and
    /// the result.
    Refused {
        /// The protocol.
        psm: u16,
        /// The connection or configuration result.
        result: u16,
    },
}

/// Why a call failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The answers didn't fit the caller's buffer.
    NoRoom,
    /// The PSM isn't on this transport's allowlist.
    NotAllowed,
    /// No free channel.
    Full,
    /// No such channel.
    NoChannel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// This host asked; the remote hasn't answered.
    WaitConnect,
    /// Connected; configuring.
    Config,
    /// Open.
    Open,
    /// This host asked to close.
    Closing,
}

#[derive(Clone, Copy, Debug)]
struct Chan {
    state: State,
    psm: u16,
    remote: u16,
    mtu: u16,
    /// The remote's configuration taken (ours answered).
    conf_in: bool,
    /// Ours accepted by the remote.
    conf_out: bool,
    /// Our configuration request's identifier.
    conf_id: u8,
}

/// One link's channels (`C` at most).
pub struct Link<const C: usize> {
    transport: Transport,
    /// Its first channel's number.
    base: u16,
    chans: [Option<Chan>; C],
    id: u8,
}

/// Writes commands into a buffer.
struct Out<'a> {
    buf: &'a mut [u8],
    n: usize,
}

impl Out<'_> {
    fn cmd(&mut self, code: u8, id: u8, parts: &[&[u8]]) -> Result<(), Error> {
        let len: usize = parts.iter().map(|p| p.len()).sum();
        let end = self.n + 4 + len;
        if end > self.buf.len() {
            return Err(Error::NoRoom);
        }
        self.buf[self.n] = code;
        self.buf[self.n + 1] = id;
        self.buf[self.n + 2..self.n + 4].copy_from_slice(&(len as u16).to_le_bytes());
        let mut at = self.n + 4;
        for p in parts {
            self.buf[at..at + p.len()].copy_from_slice(p);
            at += p.len();
        }
        self.n = end;
        Ok(())
    }
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn le(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

impl<const C: usize> Link<C> {
    /// No channels yet, on `transport`.
    #[must_use]
    pub const fn new(transport: Transport) -> Self {
        Self::numbered(transport, FIRST_CID)
    }

    /// As [`Link::new`], its channels numbered from `base`: two links'
    /// numbers kept apart, so a channel says which link it is on.
    #[must_use]
    pub const fn numbered(transport: Transport, base: u16) -> Self {
        Self {
            transport,
            base,
            chans: [None; C],
            id: 0,
        }
    }

    /// Open channels.
    pub fn open(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.chans.iter().enumerate().filter_map(|(i, c)| {
            c.filter(|c| c.state == State::Open)
                .map(|c| (self.base + i as u16, c.psm))
        })
    }

    /// The remote's CID and MTU for this host's open channel `cid`.
    #[must_use]
    pub fn remote(&self, cid: u16) -> Option<(u16, u16)> {
        let c = self.chan(cid)?;
        (c.state == State::Open).then_some((c.remote, c.mtu))
    }

    fn next_id(&mut self) -> u8 {
        self.id = if self.id == 0xFF { 1 } else { self.id + 1 };
        self.id
    }

    fn slot(&self, cid: u16) -> Option<usize> {
        Some(usize::from(cid.checked_sub(self.base)?))
    }

    fn chan(&self, cid: u16) -> Option<&Chan> {
        self.chans.get(self.slot(cid)?)?.as_ref()
    }

    fn chan_mut(&mut self, cid: u16) -> Option<&mut Chan> {
        let i = self.slot(cid)?;
        self.chans.get_mut(i)?.as_mut()
    }

    fn free(&mut self, c: Chan) -> Option<u16> {
        let i = self.chans.iter().position(Option::is_none)?;
        self.chans[i] = Some(c);
        Some(self.base + i as u16)
    }

    /// Asks the remote for a channel to `psm` (refused here if the
    /// allowlist doesn't have it): this host's CID and the request's
    /// length in `out`.
    pub fn connect(&mut self, psm: u16, out: &mut [u8]) -> Result<(u16, usize), Error> {
        if !psm_allowed(self.transport, psm) {
            return Err(Error::NotAllowed);
        }
        let cid = self
            .free(Chan {
                state: State::WaitConnect,
                psm,
                remote: 0,
                mtu: 672,
                conf_in: false,
                conf_out: false,
                conf_id: 0,
            })
            .ok_or(Error::Full)?;
        let id = self.next_id();
        let mut o = Out { buf: out, n: 0 };
        if let Err(e) = o.cmd(code::CONN_REQ, id, &[&le(psm), &le(cid)]) {
            self.chans[usize::from(cid - self.base)] = None;
            return Err(e);
        }
        Ok((cid, o.n))
    }

    /// Asks the remote to close this host's channel `cid`.
    pub fn disconnect(&mut self, cid: u16, out: &mut [u8]) -> Result<usize, Error> {
        let id = self.next_id();
        let c = self.chan_mut(cid).ok_or(Error::NoChannel)?;
        c.state = State::Closing;
        let remote = c.remote;
        let mut o = Out { buf: out, n: 0 };
        o.cmd(code::DISC_REQ, id, &[&le(remote), &le(cid)])?;
        Ok(o.n)
    }

    fn conf_req(&mut self, cid: u16, o: &mut Out<'_>) -> Result<(), Error> {
        let id = self.next_id();
        let Some(c) = self.chan_mut(cid) else {
            return Ok(());
        };
        c.conf_id = id;
        let remote = c.remote;
        // The MTU option (type 1, 2 bytes).
        o.cmd(
            code::CONF_REQ,
            id,
            &[&le(remote), &le(0), &[1, 2], &le(IN_MTU)],
        )
    }

    fn opened(&mut self, cid: u16, note: &mut dyn FnMut(Note)) {
        if let Some(c) = self.chan_mut(cid)
            && c.conf_in
            && c.conf_out
            && c.state == State::Config
        {
            c.state = State::Open;
            let (psm, mtu) = (c.psm, c.mtu);
            note(Note::Opened { cid, psm, mtu });
        }
    }

    /// Reads a signalling packet from the remote, writing the answers into
    /// `out` (to send on [`SIGNALLING`]): their length. A command whose
    /// length runs past the packet ends the reading with a reject.
    pub fn signal(
        &mut self,
        packet: &[u8],
        out: &mut [u8],
        note: &mut dyn FnMut(Note),
    ) -> Result<usize, Error> {
        let mut o = Out { buf: out, n: 0 };
        let mut at = 0;
        while at < packet.len() {
            let Some(h) = packet.get(at..at + 4) else {
                o.cmd(code::REJECT, 0, &[&le(0)])?;
                break;
            };
            let (code, id) = (h[0], h[1]);
            let len = usize::from(u16::from_le_bytes([h[2], h[3]]));
            let Some(d) = packet.get(at + 4..at + 4 + len) else {
                o.cmd(code::REJECT, id, &[&le(0)])?;
                break;
            };
            at += 4 + len;
            self.command(code, id, d, &mut o, note)?;
        }
        Ok(o.n)
    }

    fn command(
        &mut self,
        code: u8,
        id: u8,
        d: &[u8],
        o: &mut Out<'_>,
        note: &mut dyn FnMut(Note),
    ) -> Result<(), Error> {
        let short = |o: &mut Out<'_>| o.cmd(code::REJECT, id, &[&le(0)]);
        match code {
            code::CONN_REQ => {
                let (Some(psm), Some(scid)) = (u16_at(d, 0), u16_at(d, 2)) else {
                    return short(o);
                };
                if !psm_allowed(self.transport, psm) {
                    note(Note::Refused {
                        psm,
                        result: result::NO_PSM,
                    });
                    return o.cmd(
                        code::CONN_RSP,
                        id,
                        &[&le(0), &le(scid), &le(result::NO_PSM), &le(0)],
                    );
                }
                let Some(cid) = self.free(Chan {
                    state: State::Config,
                    psm,
                    remote: scid,
                    mtu: 672,
                    conf_in: false,
                    conf_out: false,
                    conf_id: 0,
                }) else {
                    note(Note::Refused {
                        psm,
                        result: result::NO_ROOM,
                    });
                    return o.cmd(
                        code::CONN_RSP,
                        id,
                        &[&le(0), &le(scid), &le(result::NO_ROOM), &le(0)],
                    );
                };
                o.cmd(
                    code::CONN_RSP,
                    id,
                    &[&le(cid), &le(scid), &le(result::OK), &le(0)],
                )?;
                self.conf_req(cid, o)
            }
            code::CONN_RSP => {
                let (Some(dcid), Some(scid), Some(res)) =
                    (u16_at(d, 0), u16_at(d, 2), u16_at(d, 4))
                else {
                    return short(o);
                };
                let Some(c) = self
                    .chan_mut(scid)
                    .filter(|c| c.state == State::WaitConnect)
                else {
                    return Ok(());
                };
                match res {
                    result::OK => {
                        c.remote = dcid;
                        c.state = State::Config;
                        self.conf_req(scid, o)
                    }
                    result::PENDING => Ok(()),
                    _ => {
                        let psm = c.psm;
                        self.chans[usize::from(scid - self.base)] = None;
                        note(Note::Refused { psm, result: res });
                        Ok(())
                    }
                }
            }
            code::CONF_REQ => {
                let (Some(dcid), Some(flags)) = (u16_at(d, 0), u16_at(d, 2)) else {
                    return short(o);
                };
                let Some(c) = self.chan_mut(dcid).filter(|c| c.state == State::Config) else {
                    return o.cmd(code::REJECT, id, &[&le(2), &le(dcid), &le(0)]);
                };
                let remote = c.remote;
                let mut opts = &d[4..];
                let mut mtu = c.mtu;
                let mut unknown: Option<u8> = None;
                while let [t, l, rest @ ..] = opts {
                    let l = usize::from(*l);
                    let Some(v) = rest.get(..l) else {
                        return short(o);
                    };
                    match t & 0x7F {
                        1 if l == 2 => mtu = u16::from_le_bytes([v[0], v[1]]),
                        // Flush timeout and QoS: noted, nothing this host
                        // changes for them.
                        2 | 3 => {}
                        _ if t & 0x80 != 0 => {}
                        _ => unknown = unknown.or(Some(*t)),
                    }
                    opts = &rest[l..];
                }
                if let Some(t) = unknown {
                    return o.cmd(code::CONF_RSP, id, &[&le(remote), &le(0), &le(3), &[t, 0]]);
                }
                if mtu < MIN_MTU {
                    return o.cmd(
                        code::CONF_RSP,
                        id,
                        &[&le(remote), &le(0), &le(1), &[1, 2], &le(MIN_MTU)],
                    );
                }
                c.mtu = mtu;
                let more = flags & 1;
                if more == 0 {
                    c.conf_in = true;
                }
                o.cmd(code::CONF_RSP, id, &[&le(remote), &le(more), &le(0)])?;
                self.opened(dcid, note);
                Ok(())
            }
            code::CONF_RSP => {
                let (Some(scid), Some(res)) = (u16_at(d, 0), u16_at(d, 4)) else {
                    return short(o);
                };
                let Some(c) = self
                    .chan_mut(scid)
                    .filter(|c| c.state == State::Config && c.conf_id == id)
                else {
                    return Ok(());
                };
                if res == 0 {
                    c.conf_out = true;
                    self.opened(scid, note);
                    Ok(())
                } else {
                    let psm = c.psm;
                    note(Note::Refused { psm, result: res });
                    let n = o.n;
                    let len = self.disconnect(scid, &mut o.buf[n..])?;
                    o.n += len;
                    Ok(())
                }
            }
            code::DISC_REQ => {
                let (Some(dcid), Some(scid)) = (u16_at(d, 0), u16_at(d, 2)) else {
                    return short(o);
                };
                if self.chan(dcid).is_none_or(|c| c.remote != scid) {
                    return o.cmd(code::REJECT, id, &[&le(2), &le(dcid), &le(scid)]);
                }
                self.chans[usize::from(dcid - self.base)] = None;
                note(Note::Closed { cid: dcid });
                o.cmd(code::DISC_RSP, id, &[&le(dcid), &le(scid)])
            }
            code::DISC_RSP => {
                if let Some(scid) = u16_at(d, 2)
                    && self.chan(scid).is_some_and(|c| c.state == State::Closing)
                {
                    self.chans[usize::from(scid - self.base)] = None;
                    note(Note::Closed { cid: scid });
                }
                Ok(())
            }
            code::ECHO_REQ => o.cmd(code::ECHO_RSP, id, &[d]),
            code::INFO_REQ => match u16_at(d, 0) {
                // Extended features: none.
                Some(2) => o.cmd(code::INFO_RSP, id, &[&le(2), &le(0), &[0; 4]]),
                Some(t) => o.cmd(code::INFO_RSP, id, &[&le(t), &le(1)]),
                None => short(o),
            },
            code::REJECT | code::ECHO_RSP | code::INFO_RSP => Ok(()),
            _ => short(o),
        }
    }
}
