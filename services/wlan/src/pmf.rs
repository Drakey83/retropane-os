//! Protected management frames (IEEE 802.11-2020 12.6.19; WPA3-Personal
//! requires them): the broadcast ones checked by BIP-CMAC-128 under the
//! IGTK, the unicast ones opened by CCMP under the pairwise key
//! ([`ccmp::Key::open`]), and what a station does with a deauthentication
//! or disassociation once keys are in place.
//!
//! Rule 0 (vendor way; ours; why it wins): without PMF any radio nearby
//! can send a forged deauthentication and the station obeys it (the
//! oldest Wi-Fi denial of service, and the first step of most evil-twin
//! attacks); Windows Mobile's driver had no PMF at all. wpa_supplicant
//! starts an SA Query only for an unprotected deauthentication naming
//! reasons 6 or 7. Ours answers every unprotected one from the network
//! with an SA Query (a router that really lost our keys is found within
//! one query, whatever reason it gave), obeys only a frame that proves
//! itself, and checks BIP's MIC in constant time with its packet number
//! only ever rising.

use rp_crypto::aes::{self, Aes128};
use rp_crypto::ct_eq;

use crate::Igtk;
use crate::ccmp;

/// The MMIE (BIP's element): its ID.
const MMIE: u8 = 76;
/// Its length: the element's header, key ID, IPN, MIC.
const MMIE_LEN: usize = 2 + 2 + 6 + 8;
/// The header of a management frame.
const HEADER: usize = 24;
/// Action category 8: SA Query.
const SA_QUERY: u8 = 8;

/// Why a protected management frame was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not a frame BIP covers, or no MMIE at its end.
    Malformed,
    /// Another key ID than the IGTK's.
    OtherKey,
    /// The IPN didn't rise.
    Replayed,
    /// The MIC was wrong.
    Forged,
}

/// The receive side of the IGTK: BIP-CMAC-128.
pub struct Bip {
    aes: Aes128,
    id: u16,
    /// The last IPN accepted (the KDE's at first).
    seen: u64,
}

impl Bip {
    /// From the IGTK the 4-way handshake handed out.
    #[must_use]
    pub fn new(igtk: &Igtk) -> Self {
        Self {
            aes: Aes128::new(&igtk.key),
            id: igtk.id,
            seen: igtk.ipn,
        }
    }

    /// A group-addressed management frame `f` checked: its MMIE's key
    /// ID, IPN and MIC (over frame control with retry, power management
    /// and more data cleared, the three addresses, and the body with the
    /// MIC zeroed). The body's end (before the MMIE) once it checks out.
    pub fn check(&mut self, f: &[u8]) -> Result<usize, Refused> {
        if f.len() < HEADER + MMIE_LEN || f[0] & 0x0C != 0 || f[4] & 1 == 0 {
            return Err(Refused::Malformed);
        }
        let end = f.len() - MMIE_LEN;
        let m = &f[end..];
        if m[0] != MMIE || usize::from(m[1]) != MMIE_LEN - 2 {
            return Err(Refused::Malformed);
        }
        if u16::from_le_bytes([m[2], m[3]]) != self.id {
            return Err(Refused::OtherKey);
        }
        let mut ipn = [0u8; 8];
        ipn[..6].copy_from_slice(&m[4..10]);
        let ipn = u64::from_le_bytes(ipn);
        if ipn <= self.seen {
            return Err(Refused::Replayed);
        }
        // AAD (frame control with retry, power management and more data
        // cleared, the three addresses), then the body and the MMIE with
        // its MIC zeroed: fed in pieces, no copy of the frame
        let mut c = aes::Cmac::new(&self.aes);
        c.update(&[f[0], f[1] & !0x38]);
        c.update(&f[4..22]);
        c.update(&f[HEADER..f.len() - 8]);
        c.update(&[0; 8]);
        let mic = c.finish();
        if !ct_eq(&mic[..8], &f[f.len() - 8..]) {
            return Err(Refused::Forged);
        }
        self.seen = ipn;
        Ok(end)
    }
}

/// What a station with keys in place does with a deauthentication or
/// disassociation from its network.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// It proved itself: leave, for this reason.
    Leave(u16),
    /// Unprotected, to this station: ask the network ([`sa_query`]) and
    /// leave only if no protected answer comes.
    Query,
    /// Forged, replayed or malformed: nothing changes.
    Ignore,
}

/// A deauthentication (0xC0) or disassociation (0xA0) `f` from the
/// network the station holds keys with, judged under PMF: unicast and
/// protected, opened by the pairwise key; group-addressed, checked by
/// BIP; unprotected to this station, an SA Query. `f` is opened in place.
pub fn judge(f: &mut [u8], pairwise: &mut ccmp::Key, bip: &mut Bip) -> Verdict {
    if f.len() < HEADER + 2 || !matches!(f[0], 0xA0 | 0xC0) {
        return Verdict::Ignore;
    }
    let reason = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    if f[4] & 1 != 0 {
        return match bip.check(f) {
            Ok(end) if end >= HEADER + 2 => Verdict::Leave(reason(&f[HEADER..])),
            _ => Verdict::Ignore,
        };
    }
    if f[1] & 0x40 == 0 {
        return Verdict::Query;
    }
    match pairwise.open(f) {
        Ok(body) if body.len() >= 2 => Verdict::Leave(reason(&f[body])),
        _ => Verdict::Ignore,
    }
}

/// An SA Query action frame (9.6.9) from `sta` to `bssid`, unsealed (the
/// caller seals it with the pairwise key before sending): `response`
/// false for a request, true for a response, with its transaction ID. Its
/// length (28), or `None` if `out` is shorter.
#[must_use]
pub fn sa_query(
    sta: &[u8; 6],
    bssid: &[u8; 6],
    seq: u16,
    response: bool,
    id: u16,
    out: &mut [u8],
) -> Option<usize> {
    let f = out.get_mut(..HEADER + 4)?;
    f.fill(0);
    f[0] = 0xD0;
    f[4..10].copy_from_slice(bssid);
    f[10..16].copy_from_slice(sta);
    f[16..22].copy_from_slice(bssid);
    f[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
    f[HEADER] = SA_QUERY;
    f[HEADER + 1] = u8::from(response);
    f[HEADER + 2..].copy_from_slice(&id.to_le_bytes());
    Some(HEADER + 4)
}

/// An opened SA Query frame's body read: (response, transaction ID).
#[must_use]
pub fn sa_query_of(body: &[u8]) -> Option<(bool, u16)> {
    match body {
        [SA_QUERY, a @ (0 | 1), lo, hi] => Some((*a == 1, u16::from_le_bytes([*lo, *hi]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
