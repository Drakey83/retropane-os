//! The Wi-Fi service's link layer (ADR-0041 step S1): every data frame
//! between this station and its access point goes through one [`Link`],
//! which opens what arrives (the pairwise key, or the group key for
//! broadcast and multicast), seals what leaves, hands the stack
//! (`rp_net`) its payloads, and **answers ARP requests for our address
//! itself, in every state** (R661).
//!
//! Why the link answers ARP, not the stack (R658's cause, the class): the
//! gateway asks "who has our address?" by broadcast, sealed with the
//! group key. `rp-wifistart`'s power-save step opened only pairwise frames
//! and answered nothing, so the gateway's entry for us expired, its
//! replies had nowhere to go, and the link looked broken while the radio
//! was fine. Here no caller can make that mistake: a frame for us or a
//! group is opened and an ARP request for our address is answered before
//! the payload reaches anyone, whatever the station is doing (idle, power
//! save, a burst). The ARP is still delivered, for the stack's cache.
//!
//! Rule 0 (vendor way; ours; why it wins): Windows Mobile's NDIS stack
//! answers ARP in TCP/IP, above the miniport, and only while the stack's
//! receive path runs; a power-save path that delays or drops group
//! frames starves it (the class R658 found in our own image). Linux puts
//! ARP in the IP layer too, and offloads it to the firmware in suspend.
//! Ours answers in the link layer, beside the key that opened the frame,
//! so every receive path answers by construction, and a host test
//! (`a_gateways_broadcast_arp_request_mid_idle_is_answered`) holds it.
//!
//! The receive ring's pacing (R652): the ACX100's firmware restarts itself
//! when its receive ring stays unread for about 150 ms. The service reads
//! the ring on the chip's interrupt, and [`Link::due_us`] says how long it
//! may sleep at most before reading anyway ([`MAX_UNREAD_US`]).
//!
//! Every frame is untrusted input (docs/security.md): every parse is
//! bounds-checked, a frame that fails a check is dropped and counted, and
//! nothing is answered on a check that failed.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use core::ops::Range;

use rp_net::arp::{self, Arp};
use rp_net::{Ip, Mac};
use rp_wlan::ccmp::{self, snap};

/// The longest the receive ring may go unread, interrupt or not (R652:
/// the firmware restarts itself after ~150 ms unread; a third kept as
/// margin).
pub const MAX_UNREAD_US: u64 = 100_000;

/// The keys of the association.
#[allow(
    clippy::large_enum_variant,
    reason = "one Link lives for the association, in the service's static memory (no heap to box into); an open network's spare bytes cost nothing"
)]
pub enum Keys {
    /// An open network: frames go unsealed.
    Open,
    /// CCMP (WPA2 or WPA3): the pairwise key seals and opens frames to
    /// and from us, the group key opens broadcast and multicast.
    Ccmp {
        /// The pairwise key.
        pairwise: ccmp::Key,
        /// The group key.
        group: ccmp::Key,
    },
}

/// Why a frame was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// Not a data frame from the access point (to-DS, another BSS, a
    /// management frame).
    NotFromOurs,
    /// Addressed to another station.
    NotForUs,
    /// Unprotected on a sealed link.
    Unprotected,
    /// Its key's check failed (forged, replayed, another key ID,
    /// malformed).
    Refused(ccmp::Refused),
    /// Not RFC 1042 framing.
    NotSnap,
}

/// What one received frame gave.
#[derive(Debug, PartialEq, Eq)]
pub struct Received {
    /// An answer written into the caller's reply buffer, sealed, to send
    /// now: its length.
    pub reply: Option<usize>,
    /// The payload for the stack: its ethertype and where it lies in the
    /// frame.
    pub deliver: Option<(u16, Range<usize>)>,
    /// Whether it came to a group address.
    pub group: bool,
}

/// Counts kept for the logs and the service's status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames opened and delivered.
    pub delivered: u32,
    /// Frames dropped (any reason).
    pub dropped: u32,
    /// ARP requests for our address answered.
    pub arp_answered: u32,
    /// Frames sent.
    pub sent: u32,
}

/// The association's data link.
pub struct Link {
    sta: Mac,
    bssid: Mac,
    keys: Keys,
    /// The group key before the last renewal: the access point goes on
    /// sending under it until every station has the new one.
    old_group: Option<ccmp::Key>,
    me: Option<Ip>,
    seq: u16,
    read_at: u64,
    /// The counts so far.
    pub stats: Stats,
}

impl Link {
    /// The link of station `sta` associated with `bssid`, keyed by `keys`,
    /// with no address yet; the ring last read at `now_us`.
    #[must_use]
    pub fn new(sta: Mac, bssid: Mac, keys: Keys, now_us: u64) -> Self {
        Self {
            sta,
            bssid,
            keys,
            old_group: None,
            me: None,
            seq: 0,
            read_at: now_us,
            stats: Stats::default(),
        }
    }

    /// Our address (from DHCP or a static setting), answered for from now
    /// on; `None` while there is none.
    pub fn set_address(&mut self, me: Option<Ip>) {
        self.me = me;
    }

    /// A new group key (the access point's renewal). The one before stays
    /// for frames that still name it (the access point changes over once
    /// its last station has answered), unless the new one took its ID.
    pub fn set_group_key(&mut self, group: ccmp::Key) {
        if let Keys::Ccmp { group: g, .. } = &mut self.keys {
            let old = core::mem::replace(g, group);
            self.old_group = (old.id() != g.id()).then_some(old);
        }
    }

    /// The last sequence number sent (12 bits), so a caller that sent
    /// frames of its own before the link carries on from it.
    #[must_use]
    pub fn seq(&self) -> u16 {
        self.seq.wrapping_sub(1) & 0x0FFF
    }

    /// Carries on after sequence number `last` (sent by someone else on
    /// this association): the next frame is `last + 1`.
    pub fn set_seq(&mut self, last: u16) {
        self.seq = (last + 1) & 0x0FFF;
    }

    /// The keys back (the association goes on without the link: a test
    /// image's next step), their packet numbers where they are.
    #[must_use]
    pub fn into_keys(self) -> Keys {
        self.keys
    }

    /// The ring was read at `now_us` (every pass over it, frames or not).
    pub fn read_ring(&mut self, now_us: u64) {
        self.read_at = now_us;
    }

    /// How long the service may sleep from `now_us` before it must read
    /// the ring even without an interrupt (0: now).
    #[must_use]
    pub fn due_us(&self, now_us: u64) -> u64 {
        MAX_UNREAD_US.saturating_sub(now_us.saturating_sub(self.read_at))
    }

    /// Frame `f` as received (opened in place): an ARP request for our
    /// address answered into `reply` (sealed, ready to send), the payload
    /// for the stack, or why it was dropped.
    pub fn receive(&mut self, f: &mut [u8], reply: &mut [u8]) -> Result<Received, Dropped> {
        let r = self.open(f);
        if r.is_err() {
            self.stats.dropped += 1;
        }
        let (group, body) = r?;
        let Some((ethertype, payload)) = snap::parse(&f[body.clone()]) else {
            self.stats.dropped += 1;
            return Err(Dropped::NotSnap);
        };
        let start = body.start + snap::LEN;
        let deliver = Some((ethertype, start..start + payload.len()));
        let mut answer = None;
        if ethertype == snap::ARP
            && let Some(me) = self.me
            && let Some(a) = Arp::parse(payload)
            && let Some(ans) = a.answer(self.sta, me)
        {
            let mut b = [0u8; arp::LEN];
            ans.write(&mut b);
            if let Ok(n) = self.send(a.sha, snap::ARP, &b, reply) {
                self.stats.arp_answered += 1;
                answer = Some(n);
            }
        }
        self.stats.delivered += 1;
        Ok(Received {
            reply: answer,
            deliver,
            group,
        })
    }

    /// A data frame to `da` carrying `payload` of `ethertype`, built and
    /// sealed in `out`: its length.
    pub fn send(
        &mut self,
        da: Mac,
        ethertype: u16,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, ccmp::Refused> {
        let n = ccmp::to_ds(
            &self.sta,
            &self.bssid,
            &da,
            self.seq,
            ethertype,
            payload,
            out,
        )
        .ok_or(ccmp::Refused::NoRoom)?;
        let n = match &mut self.keys {
            Keys::Open => n,
            Keys::Ccmp { pairwise, .. } => pairwise.seal(out, n)?,
        };
        self.seq = (self.seq + 1) & 0x0FFF;
        self.stats.sent += 1;
        Ok(n)
    }

    /// The pairwise key (sealed links only), for the protected management
    /// frames of WPA3 (an SA Query sealed, a deauthentication opened).
    pub fn pairwise_mut(&mut self) -> Option<&mut ccmp::Key> {
        match &mut self.keys {
            Keys::Open => None,
            Keys::Ccmp { pairwise, .. } => Some(pairwise),
        }
    }

    /// Frame `f` checked and opened: whether it came to a group, and its
    /// body's range.
    fn open(&mut self, f: &mut [u8]) -> Result<(bool, Range<usize>), Dropped> {
        let (da, ap) = ccmp::from_ds(f).ok_or(Dropped::NotFromOurs)?;
        if ap != self.bssid {
            return Err(Dropped::NotFromOurs);
        }
        let group = da[0] & 1 != 0;
        if !group && da != self.sta {
            return Err(Dropped::NotForUs);
        }
        let protected = f[1] & 0x40 != 0;
        let body = match &mut self.keys {
            Keys::Open => {
                if protected {
                    return Err(Dropped::Refused(ccmp::Refused::Malformed));
                }
                let n = ccmp::header_len(f).ok_or(Dropped::NotFromOurs)?;
                n..f.len()
            }
            Keys::Ccmp { pairwise, group: g } => {
                if !protected {
                    return Err(Dropped::Unprotected);
                }
                let key = if !group {
                    pairwise
                } else if let Some(old) = self
                    .old_group
                    .as_mut()
                    .filter(|o| ccmp::Key::id_of(f) == Some(o.id()))
                {
                    old
                } else {
                    g
                };
                key.open(f).map_err(Dropped::Refused)?
            }
        };
        Ok((group, body))
    }
}

pub mod last;
pub mod low;
pub mod manual;
pub mod proxy;
pub mod radio;
pub mod session;

#[cfg(test)]
mod tests;
