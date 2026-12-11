//! A phone's or a PC's file session (R677 O2, ADR-0033 R11): its lookup
//! of this host's two file services (SDP), the RFCOMM session they run
//! over, and one OBEX session on the channel it opens (Object Push on
//! [`sdp::PUSH_CHANNEL`], File Transfer on [`sdp::BROWSE_CHANNEL`]).
//!
//! Made once in place in a scratch region ([`Share::make`]: 28 KB, the
//! two packets and the reply waiting for credits), so the OS's budgeted
//! RAM holds only a pointer to it; started for each paired peer.
//!
//! An OBEX reply (up to 8 KB) goes out in RFCOMM frames of the size the
//! peer agreed, only as its credits allow: what doesn't fit waits here and
//! goes when the peer's next frame gives credits (Windows Mobile's Widcomm
//! and BlueZ queue whole packets in the kernel; this host has no queue but
//! this one, and nothing is dropped).

use crate::l2cap;
use crate::obex::{self, Event, Files, Name, Profile, Server};
use crate::rfcomm::{self, Mux};
use crate::{allow::psm, sdp};

/// The RFCOMM server channels a peer may open here.
static SERVERS: [u8; 2] = [sdp::PUSH_CHANNEL, sdp::BROWSE_CHANNEL];

/// What a frame meant to the OS.
// Fixed size by design (no heap; a name is held in place).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Got {
    /// Nothing to tell.
    Nothing,
    /// OBEX's news (an offer to ask the owner about, a file kept, ...).
    Event(Event),
    /// The peer broke the rules: the caller closes this L2CAP channel.
    Close(u16),
}

/// One peer's file session.
pub struct Share {
    /// The peer's SDP channel: this host's CID and the peer's MTU.
    sdp: Option<(u16, u16)>,
    /// The peer's RFCOMM channel: this host's CID.
    rf: Option<u16>,
    mux: Mux<'static>,
    /// The RFCOMM channel the OBEX session runs on.
    chan: Option<u8>,
    obex: Server,
    /// Whether the peer may browse (File Transfer).
    trusted: bool,
    /// The Connection ID handed out next.
    conn: u32,
    /// The OBEX reply being sent: its bytes and how far.
    out: [u8; obex::MAX_PACKET],
    out_len: u16,
    out_at: u16,
    /// An SDP answer.
    sdp_out: [u8; 680],
    /// The file offered and waiting for the owner's answer.
    offer: Option<Name>,
}

impl Share {
    /// The session made straight into `slot` (once, in a scratch region),
    /// idle until [`start`](Self::start).
    pub fn make(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Share {
            sdp: None,
            rf: None,
            mux: Mux::new(false, &SERVERS),
            chan: None,
            obex: @with Server::make,
            trusted: false,
            conn: 0,
            out: @each 0,
            out_len: 0,
            out_at: 0,
            sdp_out: @each 0,
            offer: None,
        })
    }

    /// A new peer: nothing of the last one kept. `trusted` lets it browse;
    /// `conn` seeds the Connection IDs handed out (the caller's random).
    pub fn start(&mut self, trusted: bool, conn: u32) {
        self.sdp = None;
        self.rf = None;
        self.mux = Mux::new(false, &SERVERS);
        self.chan = None;
        self.trusted = trusted;
        self.conn = conn | 1;
        self.out_len = 0;
        self.out_at = 0;
        self.offer = None;
    }

    /// The file offered, while the owner is asked.
    #[must_use]
    pub const fn offered(&self) -> Option<&Name> {
        self.offer.as_ref()
    }

    /// The peer's link gone: a file half-received thrown away.
    pub fn end(&mut self, files: &mut dyn Files) {
        if self.chan.take().is_some() {
            self.obex.closed(files);
        }
        self.sdp = None;
        self.rf = None;
        self.out_len = 0;
        self.out_at = 0;
        self.offer = None;
    }

    /// Whether an OBEX session is open (a transfer may be under way).
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.chan.is_some()
    }

    /// A channel's note; `true` when it was this session's.
    pub fn on_channel(&mut self, note: l2cap::Note, files: &mut dyn Files) -> bool {
        match note {
            l2cap::Note::Opened { cid, psm: p, mtu } if p == psm::SDP => {
                self.sdp = Some((cid, mtu));
                true
            }
            l2cap::Note::Opened { cid, psm: p, .. } if p == psm::RFCOMM => {
                self.rf = Some(cid);
                self.mux = Mux::new(false, &SERVERS);
                true
            }
            l2cap::Note::Closed { cid } if self.sdp.is_some_and(|(c, _)| c == cid) => {
                self.sdp = None;
                true
            }
            l2cap::Note::Closed { cid } if self.rf == Some(cid) => {
                self.rf = None;
                if self.chan.take().is_some() {
                    self.obex.closed(files);
                }
                self.out_len = 0;
                self.out_at = 0;
                true
            }
            _ => false,
        }
    }

    /// Whether `cid` is one of this session's channels.
    #[must_use]
    pub fn owns(&self, cid: u16) -> bool {
        self.sdp.is_some_and(|(c, _)| c == cid) || self.rf == Some(cid)
    }

    /// A frame on one of this session's channels (`send`: an L2CAP payload
    /// on this host's CID).
    pub fn on_data(
        &mut self,
        cid: u16,
        frame: &[u8],
        files: &mut dyn Files,
        send: &mut dyn FnMut(u16, &[u8]),
    ) -> Got {
        if let Some((c, mtu)) = self.sdp
            && c == cid
        {
            // a request that won't answer gets SDP's own error, or nothing
            if let Ok(n) = sdp::serve(frame, &sdp::FILES, mtu, &mut self.sdp_out) {
                send(c, &self.sdp_out[..n]);
            }
            return Got::Nothing;
        }
        if self.rf != Some(cid) {
            return Got::Nothing;
        }
        let got = self.mux.input(frame, &mut |b| send(cid, b));
        let back = match got {
            rfcomm::Got::Open(ch) => {
                // one OBEX session at a time: a second channel is closed
                if self.chan.is_some() {
                    self.mux.close(ch, &mut |b| send(cid, b));
                } else {
                    let offers = if ch == sdp::BROWSE_CHANNEL {
                        Profile::Browse
                    } else {
                        Profile::Push
                    };
                    self.conn = self.conn.wrapping_add(2);
                    self.obex.reset(offers, self.trusted, self.conn);
                    self.chan = Some(ch);
                    self.out_len = 0;
                    self.out_at = 0;
                }
                Got::Nothing
            }
            rfcomm::Got::Data(ch, bytes) if self.chan == Some(ch) => {
                let (out, out_len, out_at) = (&mut self.out, &mut self.out_len, &mut self.out_at);
                let mut kept = |p: &[u8]| {
                    out[..p.len()].copy_from_slice(p);
                    *out_len = p.len() as u16;
                    *out_at = 0;
                };
                match self.obex.input(bytes, files, &mut kept) {
                    Ok(Some(e)) => Got::Event(e),
                    Ok(None) => Got::Nothing,
                    // the peer broke OBEX: its channel closed, nothing kept
                    Err(_) => {
                        self.chan = None;
                        self.out_len = 0;
                        self.mux.close(ch, &mut |b| send(cid, b));
                        Got::Nothing
                    }
                }
            }
            rfcomm::Got::Closed(ch) | rfcomm::Got::Refused(ch) if self.chan == Some(ch) => {
                self.chan = None;
                self.obex.closed(files);
                self.out_len = 0;
                Got::Nothing
            }
            rfcomm::Got::MuxClosed => {
                if self.chan.take().is_some() {
                    self.obex.closed(files);
                }
                self.out_len = 0;
                Got::Nothing
            }
            rfcomm::Got::Broken => return Got::Close(cid),
            _ => Got::Nothing,
        };
        self.pump(send);
        match back {
            Got::Event(Event::Offer { name, .. }) => self.offer = Some(name),
            Got::Event(_) => self.offer = None,
            _ if self.chan.is_none() => self.offer = None,
            _ => {}
        }
        back
    }

    /// The owner's answer to an [`Event::Offer`].
    pub fn decide(
        &mut self,
        accept: bool,
        files: &mut dyn Files,
        send: &mut dyn FnMut(u16, &[u8]),
    ) -> Option<Event> {
        let (out, out_len, out_at) = (&mut self.out, &mut self.out_len, &mut self.out_at);
        let mut kept = |p: &[u8]| {
            out[..p.len()].copy_from_slice(p);
            *out_len = p.len() as u16;
            *out_at = 0;
        };
        let e = self.obex.decide(accept, files, &mut kept);
        self.offer = None;
        self.pump(send);
        e
    }

    /// The reply waiting, sent in frames while the peer's credits last.
    fn pump(&mut self, send: &mut dyn FnMut(u16, &[u8])) {
        let (Some(cid), Some(ch)) = (self.rf, self.chan) else {
            return;
        };
        let Some(n1) = self.mux.n1(ch) else { return };
        while self.out_at < self.out_len {
            let at = usize::from(self.out_at);
            let k = (usize::from(self.out_len) - at).min(usize::from(n1));
            match self
                .mux
                .write(ch, &self.out[at..at + k], &mut |b| send(cid, b))
            {
                Ok(()) => self.out_at += k as u16,
                // no credit: the rest goes when the peer gives more
                Err(_) => return,
            }
        }
        self.out_len = 0;
        self.out_at = 0;
    }
}

#[cfg(test)]
mod tests;
