//! 802.11 management frames for a scan: the probe request out, beacons and
//! probe responses in (IEEE 802.11-2020 9.3.3, 9.4.2; facts from the
//! standard, nothing copied).
//!
//! Rule 0 (vendor way; ours; why it wins): Windows Mobile's driver and
//! Linux's mac80211 copy each received beacon's elements into an allocated
//! table and parse them again as they are asked for; ours reads a frame
//! once, in place, into a fixed [`Bss`] (no allocation, so a flood of
//! beacons cannot grow memory), and refuses a frame whose elements run
//! past its end rather than reading what it can (security.md: a parser
//! answers whole or not at all).

/// A management frame's header length (frame control to sequence control).
pub const HEADER: usize = 24;
/// Frame control, first byte: a probe request.
pub const PROBE_REQUEST: u8 = 0x40;
/// A probe response.
pub const PROBE_RESPONSE: u8 = 0x50;
/// A beacon.
pub const BEACON: u8 = 0x80;
/// An association request.
pub const ASSOC_REQUEST: u8 = 0x00;
/// An association response.
pub const ASSOC_RESPONSE: u8 = 0x10;
/// A disassociation.
pub const DISASSOC: u8 = 0xA0;
/// An authentication.
pub const AUTH: u8 = 0xB0;
/// A deauthentication.
pub const DEAUTH: u8 = 0xC0;
/// The capability field's ESS bit (a station of an access point's network).
pub const CAP_ESS: u16 = 0x0001;
/// The capability field's short-preamble bit.
pub const CAP_SHORT_PREAMBLE: u16 = 0x0020;
/// The broadcast address.
pub const BROADCAST: [u8; 6] = [0xFF; 6];

/// Element IDs read or written.
mod eid {
    pub const SSID: u8 = 0;
    pub const RATES: u8 = 1;
    pub const DS: u8 = 3;
    pub const TIM: u8 = 5;
    pub const RSN: u8 = 48;
    pub const EXT_RATES: u8 = 50;
    pub const VENDOR: u8 = 221;
    pub const RSNXE: u8 = 244;
}

/// Authentication algorithm 3: SAE (WPA3-Personal).
pub const ALG_SAE: u16 = 3;
/// SAE's status for a commit by hash-to-element (802.11-2020 9.4.1.9).
pub const STATUS_H2E: u16 = 126;
/// The access point asks for its anti-clogging token back.
pub const STATUS_TOKEN: u16 = 76;
/// Where an authentication frame's body starts after the algorithm,
/// transaction and status (SAE's commit or confirm).
pub const AUTH_BODY: usize = HEADER + 6;

/// BSS membership selectors (9.4.2.3): values in a rates element that
/// name a requirement, not a rate. Hash-to-element only (WPA3).
const SELECTOR_H2E: u8 = 123;
/// The lowest selector value (EHT 121, HE 122, H2E 123, GLK 124, VHT
/// 126, HT 127).
const SELECTOR_MIN: u8 = 121;

/// The capability field's privacy bit (WEP or better).
const CAP_PRIVACY: u16 = 0x0010;
/// Microsoft's WPA vendor element: OUI 00:50:F2, type 1.
const WPA_OUI: [u8; 4] = [0x00, 0x50, 0xF2, 0x01];

/// How a network protects itself, as its beacon says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Protection {
    /// Open.
    Open,
    /// The privacy bit alone: WEP.
    Wep,
    /// A WPA element (TKIP era).
    Wpa,
    /// An RSN element: WPA2 or later.
    Rsn,
}

/// One network heard: a beacon or a probe response read whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bss {
    /// The access point's address.
    pub bssid: [u8; 6],
    /// The network's name (up to 32 bytes; `ssid_len` of them).
    pub ssid: [u8; 32],
    /// Its length; 0 for a hidden network.
    pub ssid_len: u8,
    /// The channel from the DS element; 0 if none was sent.
    pub channel: u8,
    /// The fastest rate offered, in 500 kbit/s (22 = 11 Mbit/s).
    pub top_rate: u8,
    /// Whether any rate above 11 Mbit/s is offered (802.11g).
    pub ofdm: bool,
    /// Whether an 802.11b radio (this one: 1-11 Mbit/s) may join: every
    /// basic (required) rate is one it has. wireless.md's rule 0 row: a
    /// network that requires 802.11g rates is shown with why, never left
    /// to fail silently.
    pub b_joins: bool,
    /// Its protection.
    pub protection: Protection,
    /// The beacon interval, in time units (1.024 ms).
    pub interval: u16,
    /// The capability field as sent.
    pub cap: u16,
    /// The 802.11b rates offered ([`rate`] bits: 1, 2, 5.5, 11 Mbit/s).
    pub rates: u8,
    /// Those of them the network requires (its basic rates).
    pub basic: u8,
    /// The DTIM period from a beacon's TIM element (0: none heard).
    pub dtim: u8,
    /// The network's RSN element whole, as it advertised it (message 3 of
    /// the handshake must repeat it byte for byte); `rsn_len` bytes.
    pub rsn: [u8; RSN_MAX],
    /// Its length (0: none, or longer than [`RSN_MAX`]).
    pub rsn_len: u8,
    /// Whether this station can join it as WPA2-Personal: pairwise and
    /// group CCMP, PSK, and management frame protection not required.
    pub psk_ccmp: bool,
    /// Whether this station can join it as WPA3-Personal: pairwise and
    /// group CCMP, SAE, management frame protection offered, and BIP-CMAC
    /// for it (preferred over [`Self::psk_ccmp`] when both are offered).
    pub sae_ccmp: bool,
    /// Whether it speaks SAE's hash-to-element (its RSNXE, or the
    /// selector that requires it).
    pub h2e: bool,
}

/// The longest RSN element kept (a network's with PMKIDs or more suites
/// is longer; such a network isn't offered).
pub const RSN_MAX: usize = 64;

/// This station's RSN element: version 1, group CCMP, pairwise CCMP, PSK,
/// no capabilities (IEEE 802.11-2020 §9.4.2.24).
pub const STA_RSN: [u8; 22] = [
    eid::RSN,
    20,
    1,
    0,
    0x00,
    0x0F,
    0xAC,
    4,
    1,
    0,
    0x00,
    0x0F,
    0xAC,
    4,
    1,
    0,
    0x00,
    0x0F,
    0xAC,
    2,
    0,
    0,
];

/// WPA3-Personal's RSN element: version 1, group CCMP, pairwise CCMP,
/// SAE, management frame protection capable and required (capabilities
/// 0x00C0; the group management cipher left to its default, BIP-CMAC-128).
pub const STA_RSN_SAE: [u8; 22] = [
    eid::RSN,
    20,
    1,
    0,
    0x00,
    0x0F,
    0xAC,
    4,
    1,
    0,
    0x00,
    0x0F,
    0xAC,
    4,
    1,
    0,
    0x00,
    0x0F,
    0xAC,
    8,
    0xC0,
    0,
];

/// The RSN extension element a station using hash-to-element sends: one
/// octet, bit 5 (SAE hash-to-element).
pub const STA_RSNXE: [u8; 3] = [eid::RSNXE, 1, 0x20];

/// What an RSN element's body offers this station: (WPA2-Personal,
/// WPA3-Personal). WPA2: a CCMP group cipher, CCMP among the pairwise
/// ciphers, PSK among the key managements, management frame protection
/// not required. WPA3: the same ciphers, SAE among the key managements,
/// management frame protection offered, and its group cipher BIP-CMAC-128
/// (the default when the element stops before naming it).
fn rsn_offers(b: &[u8]) -> (bool, bool) {
    const CCMP: [u8; 4] = [0x00, 0x0F, 0xAC, 4];
    const PSK: [u8; 4] = [0x00, 0x0F, 0xAC, 2];
    const SAE: [u8; 4] = [0x00, 0x0F, 0xAC, 8];
    const BIP_CMAC: [u8; 4] = [0x00, 0x0F, 0xAC, 6];
    let list = |at: usize| -> Option<(usize, &[u8])> {
        let n = usize::from(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]));
        let l = b.get(at + 2..at + 2 + 4 * n)?;
        Some((at + 2 + 4 * n, l))
    };
    if b.len() < 6 || b[..2] != [1, 0] || b[2..6] != CCMP {
        return (false, false);
    }
    let Some((at, pairwise)) = list(6) else {
        return (false, false);
    };
    let Some((at, akm)) = list(at) else {
        return (false, false);
    };
    if !pairwise.chunks(4).any(|s| s == CCMP) {
        return (false, false);
    }
    // RSN capabilities: bit 6 management frame protection required, bit
    // 7 capable
    let caps = b.get(at).copied().unwrap_or(0);
    let psk = akm.chunks(4).any(|s| s == PSK) && caps & 0x40 == 0;
    // after the capabilities: PMKIDs (count, list), then the group
    // management cipher; an element that stops early means the default
    let mgmt = match b.get(at + 2..) {
        None | Some([]) => Some(BIP_CMAC),
        Some(_) => match list(at + 2) {
            Some((m, _)) if b.len() == m => Some(BIP_CMAC),
            Some((m, _)) => b.get(m..m + 4).and_then(|s| s.try_into().ok()),
            None => None,
        },
    };
    let sae = akm.chunks(4).any(|s| s == SAE) && caps & 0x80 != 0 && mgmt == Some(BIP_CMAC);
    (psk, sae)
}

/// The 802.11b rates as one bit each (the ACX100's JOIN masks: Windows
/// Mobile's `FUN_024f07cc`, acx-mac80211's `RATE111_*`).
pub mod rate {
    /// 1 Mbit/s.
    pub const R1: u8 = 0x01;
    /// 2 Mbit/s.
    pub const R2: u8 = 0x02;
    /// 5.5 Mbit/s.
    pub const R5_5: u8 = 0x04;
    /// 11 Mbit/s.
    pub const R11: u8 = 0x08;

    /// The bit for a rate in 500 kbit/s (as an element carries it, its
    /// basic bit off), or 0 for a rate this radio lacks.
    #[must_use]
    pub const fn bit(r: u8) -> u8 {
        match r {
            2 => R1,
            4 => R2,
            11 => R5_5,
            22 => R11,
            _ => 0,
        }
    }

    /// A bit's rate in 500 kbit/s (`bit`'s inverse; 0 for none).
    #[must_use]
    pub const fn of(bit: u8) -> u8 {
        match bit {
            R1 => 2,
            R2 => 4,
            R5_5 => 11,
            R11 => 22,
            _ => 0,
        }
    }
}

impl Bss {
    /// The name's bytes.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        &self.ssid[..usize::from(self.ssid_len)]
    }

    /// Its RSN element as advertised (empty: none kept).
    #[must_use]
    pub fn rsn(&self) -> &[u8] {
        &self.rsn[..usize::from(self.rsn_len)]
    }
}

/// Why a frame was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Neither a beacon nor a probe response.
    NotABeacon,
    /// Shorter than its fixed fields.
    Short,
    /// An element runs past the frame's end.
    Torn,
    /// An element longer than the standard allows (an SSID over 32, a DS
    /// element not 1 byte).
    Oversized,
}

/// A broadcast probe request from `sta` for `ssid` (empty: any network)
/// into `out`, offering `rates` (500 kbit/s each, basic bit as sent);
/// its length, or `None` if `out` is too small or a field too long.
#[must_use]
pub fn probe_request(
    sta: &[u8; 6],
    ssid: &[u8],
    rates: &[u8],
    seq: u16,
    out: &mut [u8],
) -> Option<usize> {
    if ssid.len() > 32 || rates.is_empty() || rates.len() > 8 {
        return None;
    }
    let n = HEADER + 2 + ssid.len() + 2 + rates.len();
    let f = out.get_mut(..n)?;
    f.fill(0);
    f[0] = PROBE_REQUEST;
    f[4..10].copy_from_slice(&BROADCAST);
    f[10..16].copy_from_slice(sta);
    f[16..22].copy_from_slice(&BROADCAST);
    f[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
    let mut at = HEADER;
    f[at] = eid::SSID;
    f[at + 1] = ssid.len() as u8;
    f[at + 2..at + 2 + ssid.len()].copy_from_slice(ssid);
    at += 2 + ssid.len();
    f[at] = eid::RATES;
    f[at + 1] = rates.len() as u8;
    f[at + 2..at + 2 + rates.len()].copy_from_slice(rates);
    Some(n)
}

/// The vendor elements' organization ID ours carries: locally
/// administered (bit 1 of its first byte), "RP".
pub const OUI: [u8; 3] = [0x02, 0x52, 0x50];

/// The frame of `n` bytes in `out` grown to `to` bytes with vendor
/// elements (ID 221, [`OUI`], type 0, then bytes counting up), each at
/// most 255 bytes long; the new length, or `None` if `out` is shorter
/// than `to` or the last element would be too short to carry its OUI and
/// type (`to - n` of 1 to 5, or 0 is no element at all). Access points
/// skip vendor elements they don't know (802.11's rule for unknown
/// elements), so a probe can be made any size: the transmit chain's
/// check on the air (R627).
pub fn pad_vendor(out: &mut [u8], n: usize, to: usize) -> Option<usize> {
    let mut at = n;
    let f = out.get_mut(..to)?;
    while at < to {
        let left = to - at;
        // an element of 2 + len bytes; never leave a tail too short for one
        let mut len = (left - 2).min(255);
        if left - 2 - len > 0 && left - 2 - len < 6 {
            len -= 6;
        }
        if left < 6 || len < 4 {
            return None;
        }
        f[at] = eid::VENDOR;
        f[at + 1] = len as u8;
        f[at + 2..at + 5].copy_from_slice(&OUI);
        f[at + 5] = 0;
        for (k, b) in f[at + 6..at + 2 + len].iter_mut().enumerate() {
            *b = k as u8;
        }
        at += 2 + len;
    }
    Some(at)
}

/// A beacon or probe response read whole into a [`Bss`].
///
/// # Errors
/// [`Refused`] for anything else or anything malformed; nothing of a
/// refused frame is kept.
pub fn parse_bss(f: &[u8]) -> Result<Bss, Refused> {
    let fc = *f.first().ok_or(Refused::Short)?;
    if fc != BEACON && fc != PROBE_RESPONSE {
        return Err(Refused::NotABeacon);
    }
    // header, timestamp 8, interval 2, capability 2
    let fixed = HEADER + 12;
    if f.len() < fixed {
        return Err(Refused::Short);
    }
    let mut b = Bss {
        bssid: [0; 6],
        ssid: [0; 32],
        ssid_len: 0,
        channel: 0,
        top_rate: 0,
        ofdm: false,
        b_joins: true,
        protection: Protection::Open,
        interval: u16::from_le_bytes([f[HEADER + 8], f[HEADER + 9]]),
        cap: u16::from_le_bytes([f[HEADER + 10], f[HEADER + 11]]),
        rates: 0,
        basic: 0,
        dtim: 0,
        rsn: [0; RSN_MAX],
        rsn_len: 0,
        psk_ccmp: false,
        sae_ccmp: false,
        h2e: false,
    };
    b.bssid.copy_from_slice(&f[16..22]);
    let cap = u16::from_le_bytes([f[HEADER + 10], f[HEADER + 11]]);
    let (mut rsn, mut wpa) = (false, false);
    let mut at = fixed;
    while at < f.len() {
        let id = f[at];
        let len = usize::from(*f.get(at + 1).ok_or(Refused::Torn)?);
        let body = f.get(at + 2..at + 2 + len).ok_or(Refused::Torn)?;
        match id {
            eid::SSID => {
                if len > 32 {
                    return Err(Refused::Oversized);
                }
                b.ssid[..len].copy_from_slice(body);
                b.ssid_len = len as u8;
            }
            eid::RATES | eid::EXT_RATES => {
                for &raw in body {
                    let r = raw & 0x7F;
                    // a membership selector: a requirement, not a rate
                    // (WPA3's hash-to-element only; HT, VHT, HE, EHT
                    // required: none of them this radio's)
                    if r >= SELECTOR_MIN && raw & 0x80 != 0 {
                        if r == SELECTOR_H2E {
                            b.h2e = true;
                        } else {
                            b.b_joins = false;
                        }
                        continue;
                    }
                    b.top_rate = b.top_rate.max(r);
                    b.ofdm |= r > 22;
                    // a basic rate this radio lacks (1, 2, 5.5, 11 Mbit/s)
                    if raw & 0x80 != 0 && !matches!(r, 2 | 4 | 11 | 22) {
                        b.b_joins = false;
                    }
                    b.rates |= rate::bit(r);
                    if raw & 0x80 != 0 {
                        b.basic |= rate::bit(r);
                    }
                }
            }
            eid::DS => {
                if len != 1 {
                    return Err(Refused::Oversized);
                }
                b.channel = body[0];
            }
            // count, period, ...: the period
            eid::TIM if len >= 2 => b.dtim = body[1],
            eid::RSN => {
                rsn = true;
                if 2 + len <= RSN_MAX {
                    b.rsn[..2 + len].copy_from_slice(&f[at..at + 2 + len]);
                    b.rsn_len = (2 + len) as u8;
                    (b.psk_ccmp, b.sae_ccmp) = rsn_offers(body);
                }
            }
            // RSNXE: its first octet's bit 5 is SAE hash-to-element
            eid::RSNXE => b.h2e |= body.first().is_some_and(|o| o & 0x20 != 0),
            eid::VENDOR if body.starts_with(&WPA_OUI) => wpa = true,
            _ => {}
        }
        at += 2 + len;
    }
    b.protection = if rsn {
        Protection::Rsn
    } else if wpa {
        Protection::Wpa
    } else if cap & CAP_PRIVACY != 0 {
        Protection::Wep
    } else {
        Protection::Open
    };
    Ok(b)
}

/// A management frame's header into `f` (at least [`HEADER`] bytes):
/// `fc`, to `da`, from `sa`, of network `bssid`, sequence number `seq`.
fn header(f: &mut [u8], fc: u8, da: &[u8; 6], sa: &[u8; 6], bssid: &[u8; 6], seq: u16) {
    f[..HEADER].fill(0);
    f[0] = fc;
    f[4..10].copy_from_slice(da);
    f[10..16].copy_from_slice(sa);
    f[16..22].copy_from_slice(bssid);
    f[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
}

/// An open-system authentication request (802.11-2020 9.3.3.12: algorithm
/// 0, transaction 1, status 0) from `sta` to `bssid` into `out`: its
/// length (30), or `None` if `out` is shorter.
#[must_use]
pub fn auth_request(sta: &[u8; 6], bssid: &[u8; 6], seq: u16, out: &mut [u8]) -> Option<usize> {
    let f = out.get_mut(..HEADER + 6)?;
    header(f, AUTH, bssid, sta, bssid, seq);
    f[HEADER..].copy_from_slice(&[0, 0, 1, 0, 0, 0]);
    Some(HEADER + 6)
}

/// An SAE authentication frame (9.3.3.12: algorithm 3) from `sta` to
/// `bssid` into `out`: `transaction` 1 (a commit) or 2 (a confirm), its
/// `status` (a commit's: 0, or [`STATUS_H2E`] for hash-to-element), then
/// `parts` in order (a commit: the group, any anti-clogging token, the
/// scalar and element; a confirm: the counter and the confirm). Its
/// length, or `None` if `out` is shorter.
#[must_use]
pub fn sae_auth(
    sta: &[u8; 6],
    bssid: &[u8; 6],
    seq: u16,
    transaction: u16,
    status: u16,
    parts: &[&[u8]],
    out: &mut [u8],
) -> Option<usize> {
    let n = AUTH_BODY + parts.iter().map(|p| p.len()).sum::<usize>();
    let f = out.get_mut(..n)?;
    header(f, AUTH, bssid, sta, bssid, seq);
    f[HEADER..HEADER + 2].copy_from_slice(&ALG_SAE.to_le_bytes());
    f[HEADER + 2..HEADER + 4].copy_from_slice(&transaction.to_le_bytes());
    f[HEADER + 4..AUTH_BODY].copy_from_slice(&status.to_le_bytes());
    let mut at = AUTH_BODY;
    for p in parts {
        f[at..at + p.len()].copy_from_slice(p);
        at += p.len();
    }
    Some(n)
}

/// An association request (9.3.3.6) from `sta` to `bss` into `out`: the
/// capability (ESS, and short preamble when the network offers it), the
/// listen interval in beacons, the network's name, and the 802.11b rates
/// both sides have, each marked basic as the network marks it, then the
/// RSN element of the key management joined by (`wpa3`: SAE's, and the
/// RSNXE when the network speaks hash-to-element; else WPA2's). Its
/// length, or `None` if `out` is too small, no rate is shared, or the
/// network doesn't offer that key management.
#[must_use]
pub fn assoc_request(
    sta: &[u8; 6],
    bss: &Bss,
    wpa3: bool,
    listen: u16,
    seq: u16,
    out: &mut [u8],
) -> Option<usize> {
    assoc_request_with(sta, bss, wpa3, None, listen, seq, out)
}

/// [`assoc_request`] for a WPA3 network rejoined from a kept SAE key
/// (PMKSA caching, 802.11-2020 12.6.10.3): our RSN element carries
/// `pmkid`, so the access point that still holds it skips SAE (an open
/// authentication before, the 4-way handshake after). One it no longer
/// holds answers status 53, and the caller runs SAE.
#[must_use]
pub fn assoc_request_cached(
    sta: &[u8; 6],
    bss: &Bss,
    pmkid: &[u8; 16],
    listen: u16,
    seq: u16,
    out: &mut [u8],
) -> Option<usize> {
    assoc_request_with(sta, bss, true, Some(pmkid), listen, seq, out)
}

/// SAE's RSN element ([`STA_RSN_SAE`]) with a PMKID list of one after
/// its capabilities: a cached rejoin's association carries it, and the
/// 4-way handshake's message 2 must repeat it byte for byte.
#[must_use]
pub fn sta_rsn_sae_cached(pmkid: &[u8; 16]) -> [u8; STA_RSN_SAE.len() + 18] {
    let mut e = [0u8; STA_RSN_SAE.len() + 18];
    e[..STA_RSN_SAE.len()].copy_from_slice(&STA_RSN_SAE);
    e[1] += 18;
    e[STA_RSN_SAE.len()..STA_RSN_SAE.len() + 2].copy_from_slice(&1u16.to_le_bytes());
    e[STA_RSN_SAE.len() + 2..].copy_from_slice(pmkid);
    e
}

/// The access point's status for a PMKID it doesn't hold.
pub const STATUS_INVALID_PMKID: u16 = 53;

fn assoc_request_with(
    sta: &[u8; 6],
    bss: &Bss,
    wpa3: bool,
    pmkid: Option<&[u8; 16]>,
    listen: u16,
    seq: u16,
    out: &mut [u8],
) -> Option<usize> {
    let shared = bss.rates & (rate::R1 | rate::R2 | rate::R5_5 | rate::R11);
    if shared == 0 {
        return None;
    }
    let name = bss.name();
    let n_rates = shared.count_ones() as usize;
    // the RSN element after the rates, for a network that offers its key
    // management
    let cached = sta_rsn_sae_cached(pmkid.unwrap_or(&[0; 16]));
    let sae_rsn: &[u8] = if pmkid.is_some() {
        &cached
    } else {
        &STA_RSN_SAE
    };
    let (rsn, rsnxe): (&[u8], &[u8]) = match (bss.protection, wpa3) {
        (Protection::Rsn, true) if bss.sae_ccmp => {
            (sae_rsn, if bss.h2e { &STA_RSNXE } else { &[] })
        }
        (Protection::Rsn, false) if bss.psk_ccmp => (&STA_RSN, &[]),
        (Protection::Rsn, _) | (_, true) => return None,
        _ => (&[], &[]),
    };
    let n = HEADER + 4 + 2 + name.len() + 2 + n_rates + rsn.len() + rsnxe.len();
    let f = out.get_mut(..n)?;
    header(f, ASSOC_REQUEST, &bss.bssid, sta, &bss.bssid, seq);
    let cap = CAP_ESS | (bss.cap & CAP_SHORT_PREAMBLE);
    f[HEADER..HEADER + 2].copy_from_slice(&cap.to_le_bytes());
    f[HEADER + 2..HEADER + 4].copy_from_slice(&listen.to_le_bytes());
    let mut at = HEADER + 4;
    f[at] = eid::SSID;
    f[at + 1] = name.len() as u8;
    f[at + 2..at + 2 + name.len()].copy_from_slice(name);
    at += 2 + name.len();
    f[at] = eid::RATES;
    f[at + 1] = n_rates as u8;
    at += 2;
    for bit in [rate::R1, rate::R2, rate::R5_5, rate::R11] {
        if shared & bit != 0 {
            f[at] = rate::of(bit) | if bss.basic & bit != 0 { 0x80 } else { 0 };
            at += 1;
        }
    }
    f[at..at + rsn.len()].copy_from_slice(rsn);
    at += rsn.len();
    f[at..at + rsnxe.len()].copy_from_slice(rsnxe);
    Some(n)
}

/// What an access point said to a station joining it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// An authentication's second transaction: its status (0: success).
    Auth(u16),
    /// An SAE authentication frame: its transaction (1 commit, 2 confirm)
    /// and status; its body from [`AUTH_BODY`].
    Sae(u16, u16),
    /// An association response: its status and, on success, the
    /// association ID (its top two bits cleared).
    Assoc(u16, u16),
    /// A deauthentication: its reason.
    Deauth(u16),
    /// A disassociation: its reason.
    Disassoc(u16),
}

/// Frame `f` read as `bssid`'s answer to `sta` ([`Answer`]); `None` for
/// any other frame (another sender, another station, another kind, or
/// shorter than its fixed fields: never read past its end).
#[must_use]
pub fn parse_answer(f: &[u8], sta: &[u8; 6], bssid: &[u8; 6]) -> Option<Answer> {
    if f.len() < HEADER + 2 || &f[4..10] != sta || &f[10..16] != bssid {
        return None;
    }
    let u = |at: usize| -> Option<u16> {
        let b = f.get(HEADER + at..HEADER + at + 2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    };
    match f[0] {
        // open system's second transaction only
        AUTH if u(0)? == 0 && u(2)? == 2 => Some(Answer::Auth(u(4)?)),
        AUTH if u(0)? == ALG_SAE => Some(Answer::Sae(u(2)?, u(4)?)),
        ASSOC_RESPONSE => Some(Answer::Assoc(u(2)?, u(4)? & 0x3FFF)),
        DEAUTH => Some(Answer::Deauth(u(0)?)),
        DISASSOC => Some(Answer::Disassoc(u(0)?)),
        _ => None,
    }
}

/// The status that means "refused for now" (802.11-2020 9.4.1.9: the
/// station is still associated here under protected management frames).
pub const STATUS_LATER: u16 = 30;

/// How long the association response `f` asks to be left before the next
/// request, in ms: its Timeout Interval element (56) of the kind
/// "association comeback" (3), in 1,024 us units; 1 s where it names none,
/// and never more than 10 s (a hostile value can't put the network off).
#[must_use]
pub fn later_ms(f: &[u8]) -> u16 {
    let mut at = HEADER + 6;
    while let Some(&[id, len]) = f.get(at..at + 2) {
        let Some(v) = f.get(at + 2..at + 2 + usize::from(len)) else {
            break;
        };
        if let (56, &[3, a, b, c, d]) = (id, v) {
            let ms = u64::from(u32::from_le_bytes([a, b, c, d])) * 1024 / 1000;
            return ms.clamp(50, 10_000) as u16;
        }
        at += 2 + usize::from(len);
    }
    1000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_for_now_says_how_long_and_can_t_say_for_ever() {
        let mut f = vec![0u8; HEADER];
        f[0] = ASSOC_RESPONSE;
        f.extend_from_slice(&[1, 0, 30, 0, 0, 0]);
        assert_eq!(later_ms(&f), 1000, "none named");
        f.extend_from_slice(&[1, 2, 0x82, 0x84]);
        let bare = f.clone();
        f.extend_from_slice(&[56, 5, 3, 0xC8, 0, 0, 0]);
        assert_eq!(later_ms(&f), 204, "200 units");
        let n = f.len();
        f[n - 1] = 0xFF;
        assert_eq!(later_ms(&f), 10_000);
        f.truncate(n - 1);
        assert_eq!(later_ms(&f), 1000, "cut short: not read past its end");
        let mut other = bare;
        other.extend_from_slice(&[56, 5, 1, 0xC8, 0, 0, 0]);
        assert_eq!(later_ms(&other), 1000, "another kind of interval");
    }

    fn heard(rates: &[u8], cap: u16) -> Bss {
        let mut el = vec![0, 4];
        el.extend_from_slice(b"Home");
        el.push(1);
        el.push(rates.len() as u8);
        el.extend_from_slice(rates);
        el.extend_from_slice(&[3, 1, 6, 5, 4, 0, 3, 0, 0]);
        parse_bss(&beacon(cap, &el)).unwrap()
    }

    #[test]
    fn a_beacon_gives_the_join_its_rates_capability_and_dtim() {
        let b = heard(&[0x82, 0x84, 0x0B, 0x16, 0x0C], 0x0021);
        assert_eq!(b.rates, rate::R1 | rate::R2 | rate::R5_5 | rate::R11);
        assert_eq!(b.basic, rate::R1 | rate::R2);
        assert_eq!(b.cap, 0x0021);
        assert_eq!(b.dtim, 3);
        assert_eq!((rate::bit(22), rate::of(rate::R5_5)), (rate::R11, 11));
        assert_eq!(rate::bit(12), 0, "6 Mbit/s: not this radio's");
    }

    #[test]
    fn an_auth_request_is_open_system_transaction_one() {
        let (sta, ap) = ([2, 0x52, 0, 0, 0, 9], [2, 0x52, 0x50, 0, 0, 1]);
        let mut f = [0u8; 40];
        assert_eq!(auth_request(&sta, &ap, 3, &mut f), Some(30));
        assert_eq!(f[0], AUTH);
        assert_eq!(
            (&f[4..10], &f[10..16], &f[16..22]),
            (&ap[..], &sta[..], &ap[..])
        );
        assert_eq!(&f[22..24], &[0x30, 0], "sequence 3");
        assert_eq!(&f[24..30], &[0, 0, 1, 0, 0, 0]);
        assert_eq!(auth_request(&sta, &ap, 0, &mut [0u8; 29]), None);
    }

    #[test]
    fn an_assoc_request_offers_the_shared_rates_marked_as_the_network_marks_them() {
        let sta = [2, 0x52, 0, 0, 0, 9];
        // 1 and 2 basic, 5.5 and 11 offered, 6 (802.11g) not ours
        let b = heard(&[0x82, 0x84, 0x0B, 0x16, 0x0C], 0x0021);
        let mut f = [0u8; 80];
        let n = assoc_request(&sta, &b, false, 10, 1, &mut f).unwrap();
        assert_eq!(f[0], ASSOC_REQUEST);
        assert_eq!(&f[4..10], &b.bssid);
        assert_eq!(&f[24..26], &(CAP_ESS | CAP_SHORT_PREAMBLE).to_le_bytes());
        assert_eq!(&f[26..28], &[10, 0], "listen every 10 beacons");
        assert_eq!(&f[28..34], &[0, 4, b'H', b'o', b'm', b'e']);
        assert_eq!(&f[34..n], &[1, 4, 0x82, 0x84, 0x0B, 0x16]);
        assert_eq!(n, 40);
        // no short preamble offered: none asked for
        let long = heard(&[0x82], 0x0001);
        let n = assoc_request(&sta, &long, false, 10, 1, &mut f).unwrap();
        assert_eq!(&f[24..26], &CAP_ESS.to_le_bytes());
        assert_eq!(&f[n - 3..n], &[1, 1, 0x82]);
        // nothing shared: nothing to ask
        let g = heard(&[0x8C, 0x12], 0x0001);
        assert_eq!(assoc_request(&sta, &g, false, 10, 1, &mut f), None);
        assert_eq!(assoc_request(&sta, &b, false, 10, 1, &mut [0u8; 39]), None);
    }

    #[test]
    fn answers_are_read_only_from_the_network_to_this_station() {
        let (sta, ap) = ([2, 0x52, 0, 0, 0, 9], [2, 0x52, 0x50, 0, 0, 1]);
        let frame = |fc: u8, da: [u8; 6], sa: [u8; 6], body: &[u8]| {
            let mut f = vec![0u8; HEADER];
            f[0] = fc;
            f[4..10].copy_from_slice(&da);
            f[10..16].copy_from_slice(&sa);
            f[16..22].copy_from_slice(&sa);
            f.extend_from_slice(body);
            f
        };
        let ok = frame(AUTH, sta, ap, &[0, 0, 2, 0, 0, 0]);
        assert_eq!(parse_answer(&ok, &sta, &ap), Some(Answer::Auth(0)));
        let refused = frame(AUTH, sta, ap, &[0, 0, 2, 0, 13, 0]);
        assert_eq!(parse_answer(&refused, &sta, &ap), Some(Answer::Auth(13)));
        // our own request echoed, or shared key's transactions: not an answer
        assert_eq!(
            parse_answer(&frame(AUTH, sta, ap, &[0, 0, 1, 0, 0, 0]), &sta, &ap),
            None
        );
        assert_eq!(
            parse_answer(&frame(AUTH, sta, ap, &[1, 0, 2, 0, 0, 0]), &sta, &ap),
            None
        );
        let assoc = frame(ASSOC_RESPONSE, sta, ap, &[0x21, 0, 0, 0, 0x01, 0xC0, 1, 4]);
        assert_eq!(parse_answer(&assoc, &sta, &ap), Some(Answer::Assoc(0, 1)));
        assert_eq!(
            parse_answer(&frame(DEAUTH, sta, ap, &[7, 0]), &sta, &ap),
            Some(Answer::Deauth(7))
        );
        assert_eq!(
            parse_answer(&frame(DISASSOC, sta, ap, &[8, 0]), &sta, &ap),
            Some(Answer::Disassoc(8))
        );
        // to another station, from another network, or cut short
        assert_eq!(
            parse_answer(&frame(AUTH, ap, ap, &[0, 0, 2, 0, 0, 0]), &sta, &ap),
            None
        );
        assert_eq!(
            parse_answer(&frame(AUTH, sta, sta, &[0, 0, 2, 0, 0, 0]), &sta, &ap),
            None
        );
        assert_eq!(parse_answer(&ok[..28], &sta, &ap), None);
        assert_eq!(parse_answer(&assoc[..28], &sta, &ap), None);
    }

    fn beacon(cap: u16, elements: &[u8]) -> Vec<u8> {
        let mut f = vec![0u8; HEADER + 12];
        f[0] = BEACON;
        f[16..22].copy_from_slice(&[2, 0x52, 0x50, 0, 0, 1]);
        f[HEADER + 8] = 100;
        f[HEADER + 10..HEADER + 12].copy_from_slice(&cap.to_le_bytes());
        f.extend_from_slice(elements);
        f
    }

    #[test]
    fn vendor_padding_reaches_any_size_as_whole_elements() {
        let mut f = vec![0u8; 3000];
        let n = probe_request(&[2, 0x52, 0, 0, 0, 1], b"", &[0x82], 0, &mut f).unwrap();
        for to in [
            n + 6,
            n + 100,
            n + 257,
            n + 258,
            n + 262,
            n + 263,
            1400,
            2346,
        ] {
            let mut g = f.clone();
            assert_eq!(pad_vendor(&mut g, n, to), Some(to), "to {to}");
            // the elements walk to exactly the end, each a vendor one
            let mut at = HEADER + 2 + 2 + 1;
            assert_eq!(at, n);
            while at < to {
                assert_eq!(g[at], eid::VENDOR);
                assert_eq!(&g[at + 2..at + 5], &OUI);
                at += 2 + usize::from(g[at + 1]);
            }
            assert_eq!(at, to, "to {to}");
        }
        assert_eq!(pad_vendor(&mut f.clone(), n, n), Some(n), "nothing to add");
        assert_eq!(
            pad_vendor(&mut f.clone(), n, n + 3),
            None,
            "too short for one"
        );
        assert_eq!(pad_vendor(&mut f.clone(), n, 3001), None, "past the buffer");
    }

    #[test]
    fn a_probe_request_is_broadcast_with_its_name_and_rates() {
        let mut out = [0u8; 64];
        let n = probe_request(
            &[1, 2, 3, 4, 5, 6],
            b"",
            &[0x82, 0x84, 0x8B, 0x96],
            7,
            &mut out,
        )
        .unwrap();
        assert_eq!(n, HEADER + 2 + 2 + 4);
        assert_eq!(out[0], PROBE_REQUEST);
        assert_eq!(&out[4..10], &BROADCAST);
        assert_eq!(&out[10..16], &[1, 2, 3, 4, 5, 6]);
        assert_eq!(u16::from_le_bytes([out[22], out[23]]), 7 << 4);
        assert_eq!(&out[HEADER..n], &[0, 0, 1, 4, 0x82, 0x84, 0x8B, 0x96]);
        assert_eq!(
            probe_request(&[0; 6], &[b'x'; 33], &[2], 0, &mut out),
            None,
            "name over 32"
        );
        assert_eq!(
            probe_request(&[0; 6], b"", &[2], 0, &mut out[..20]),
            None,
            "no room"
        );
        assert_eq!(
            probe_request(&[0; 6], b"", &[], 0, &mut out),
            None,
            "no rates"
        );
    }

    #[test]
    fn a_beacon_is_read_whole() {
        let mut e = vec![0, 4];
        e.extend_from_slice(b"Home");
        e.extend_from_slice(&[1, 4, 0x82, 0x84, 0x8B, 0x96, 3, 1, 11]);
        e.extend_from_slice(&[50, 4, 0x0C, 0x12, 0x18, 0x6C]);
        let b = parse_bss(&beacon(0x0001, &e)).unwrap();
        assert_eq!(b.name(), b"Home");
        assert_eq!(b.channel, 11);
        assert_eq!(b.top_rate, 108, "54 Mbit/s from the extended rates");
        assert!(b.ofdm);
        assert_eq!(b.protection, Protection::Open);
        assert_eq!(b.interval, 100);
        assert_eq!(b.bssid, [2, 0x52, 0x50, 0, 0, 1]);
    }

    #[test]
    fn a_network_requiring_g_rates_says_802_11b_cannot_join() {
        // 1-11 basic, 6-54 offered: b joins
        let mixed = [1, 8, 0x82, 0x84, 0x8B, 0x96, 0x0C, 0x12, 0x18, 0x24];
        assert!(parse_bss(&beacon(0, &mixed)).unwrap().b_joins);
        // g only: 6, 12, 24 basic
        let g = [1, 8, 0x8C, 0x12, 0x98, 0x24, 0xB0, 0x48, 0x60, 0x6C];
        assert!(!parse_bss(&beacon(0, &g)).unwrap().b_joins);
        // a basic g rate in the extended rates counts too
        let ext = [1, 4, 0x82, 0x84, 0x8B, 0x96, 50, 1, 0x8C];
        assert!(!parse_bss(&beacon(0, &ext)).unwrap().b_joins);
    }

    #[test]
    fn wpa2_personal_is_offered_only_for_ccmp_and_psk_without_mfp_required() {
        let ok = parse_bss(&beacon(CAP_PRIVACY, &STA_RSN)).unwrap();
        assert!(ok.psk_ccmp);
        assert_eq!(ok.rsn(), &STA_RSN[..], "kept whole for message 3");
        let with = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut e = STA_RSN.to_vec();
            f(&mut e);
            e[1] = (e.len() - 2) as u8;
            parse_bss(&beacon(CAP_PRIVACY, &e)).unwrap().psk_ccmp
        };
        // a TKIP group (mixed WPA/WPA2): its broadcasts would need TKIP
        assert!(!with(&|e| e[7] = 2));
        // SAE only (WPA3-Personal): no PSK
        assert!(!with(&|e| e[19] = 8));
        // management frame protection required
        assert!(!with(&|e| e[20] = 0x40));
        // capable but not required: joinable
        assert!(with(&|e| e[20] = 0x80));
        // two pairwise ciphers, CCMP second; two AKMs, PSK second
        assert!(with(&|e| {
            e.splice(8..14, [2, 0, 0x00, 0x0F, 0xAC, 2, 0x00, 0x0F, 0xAC, 4]);
            e.splice(18..24, [2, 0, 0x00, 0x0F, 0xAC, 8, 0x00, 0x0F, 0xAC, 2]);
        }));
        // a list longer than the element
        assert!(!with(&|e| e[8] = 9));
        // an element longer than kept: shown, never offered
        let mut long = STA_RSN.to_vec();
        long.extend_from_slice(&[0; 50]);
        long[1] = (long.len() - 2) as u8;
        let b = parse_bss(&beacon(CAP_PRIVACY, &long)).unwrap();
        assert_eq!(
            (b.protection, b.rsn_len, b.psk_ccmp),
            (Protection::Rsn, 0, false)
        );
    }

    #[test]
    fn the_association_carries_our_rsn_element_only_to_a_wpa2_network() {
        let mut out = [0u8; 128];
        let mut e = vec![1, 1, 0x82];
        e.extend_from_slice(&STA_RSN);
        let b = parse_bss(&beacon(CAP_PRIVACY, &e)).unwrap();
        let n = assoc_request(&[2, 0, 0, 0, 0, 9], &b, false, 10, 1, &mut out).unwrap();
        assert_eq!(&out[n - STA_RSN.len()..n], &STA_RSN[..]);
        let open = parse_bss(&beacon(0, &[1, 1, 0x82])).unwrap();
        let m = assoc_request(&[2, 0, 0, 0, 0, 9], &open, false, 10, 1, &mut out).unwrap();
        assert_eq!(m, n - STA_RSN.len());
        let tkip = Bss {
            psk_ccmp: false,
            ..b
        };
        assert_eq!(
            assoc_request(&[2, 0, 0, 0, 0, 9], &tkip, false, 10, 1, &mut out),
            None
        );
    }

    #[test]
    fn protection_is_rsn_over_wpa_over_wep() {
        let wpa = [221, 4, 0x00, 0x50, 0xF2, 0x01];
        let rsn = [48, 2, 1, 0];
        assert_eq!(
            parse_bss(&beacon(0, &[])).unwrap().protection,
            Protection::Open
        );
        assert_eq!(
            parse_bss(&beacon(CAP_PRIVACY, &[])).unwrap().protection,
            Protection::Wep
        );
        assert_eq!(
            parse_bss(&beacon(CAP_PRIVACY, &wpa)).unwrap().protection,
            Protection::Wpa
        );
        let both: Vec<u8> = wpa.iter().chain(rsn.iter()).copied().collect();
        assert_eq!(
            parse_bss(&beacon(CAP_PRIVACY, &both)).unwrap().protection,
            Protection::Rsn
        );
        // another vendor's element is not WPA
        let other = [221, 4, 0x00, 0x10, 0x18, 0x01];
        assert_eq!(
            parse_bss(&beacon(0, &other)).unwrap().protection,
            Protection::Open
        );
    }

    #[test]
    fn a_malformed_frame_is_refused_whole() {
        assert_eq!(parse_bss(&[]), Err(Refused::Short));
        assert_eq!(parse_bss(&[PROBE_REQUEST; 40]), Err(Refused::NotABeacon));
        assert_eq!(parse_bss(&beacon(0, &[])[..30]), Err(Refused::Short));
        assert_eq!(
            parse_bss(&beacon(0, &[0, 5, b'a'])),
            Err(Refused::Torn),
            "runs past"
        );
        assert_eq!(parse_bss(&beacon(0, &[0])), Err(Refused::Torn), "no length");
        let mut long = vec![0, 33];
        long.extend_from_slice(&[b'a'; 33]);
        assert_eq!(parse_bss(&beacon(0, &long)), Err(Refused::Oversized));
        assert_eq!(
            parse_bss(&beacon(0, &[3, 2, 6, 6])),
            Err(Refused::Oversized)
        );
    }

    #[test]
    fn every_cut_of_a_good_beacon_is_refused_or_read_never_a_panic() {
        let mut e = vec![0, 4];
        e.extend_from_slice(b"Home");
        e.extend_from_slice(&[1, 2, 0x82, 0x84, 3, 1, 6, 48, 2, 1, 0]);
        let f = beacon(0, &e);
        for n in 0..=f.len() {
            let r = parse_bss(&f[..n]);
            if n == f.len() {
                assert!(r.is_ok());
            } else if n > HEADER + 12 {
                // a cut inside an element is torn; at an element's end, read
                assert!(r.is_ok() || r == Err(Refused::Torn), "cut {n}: {r:?}");
            }
        }
        // every byte flipped to each extreme: never a panic
        for i in 0..f.len() {
            for v in [0u8, 0xFF] {
                let mut g = f.clone();
                g[i] = v;
                let _ = parse_bss(&g);
            }
        }
    }

    #[test]
    fn wpa3_personal_is_offered_for_ccmp_sae_and_pmf_with_bip_cmac() {
        let offers = |e: &[u8]| {
            let b = parse_bss(&beacon(CAP_PRIVACY, e)).unwrap();
            (b.psk_ccmp, b.sae_ccmp)
        };
        assert_eq!(offers(&STA_RSN_SAE), (false, true));
        // transition mode: PSK and SAE, PMF capable
        let mut t = STA_RSN.to_vec();
        t.splice(14..20, [2, 0, 0x00, 0x0F, 0xAC, 2, 0x00, 0x0F, 0xAC, 8]);
        let n = t.len();
        t[n - 2] = 0x80;
        t[1] = (t.len() - 2) as u8;
        assert_eq!(offers(&t), (true, true));
        // SAE without PMF capable: not WPA3 as the standard has it
        let mut e = STA_RSN_SAE.to_vec();
        e[20] = 0;
        assert_eq!(offers(&e), (false, false));
        // PMKIDs none, then the group management cipher: BIP-CMAC-128 yes,
        // BIP-GMAC-256 (00-0F-AC:12) no
        for (suite, ok) in [(6u8, true), (12, false)] {
            let mut e = STA_RSN_SAE.to_vec();
            e.extend_from_slice(&[0, 0, 0x00, 0x0F, 0xAC, suite]);
            e[1] = (e.len() - 2) as u8;
            assert_eq!(offers(&e).1, ok, "suite {suite}");
        }
        // a PMKID count running past the element
        let mut e = STA_RSN_SAE.to_vec();
        e.extend_from_slice(&[5, 0]);
        e[1] = (e.len() - 2) as u8;
        assert!(!offers(&e).1);
    }

    #[test]
    fn membership_selectors_are_requirements_not_rates() {
        // 1, 2, 5.5, 11 basic and H2E-only's selector (123 | 0x80)
        let h2e = parse_bss(&beacon(0, &[1, 5, 0x82, 0x84, 0x8B, 0x96, 0xFB])).unwrap();
        assert!(h2e.h2e && h2e.b_joins && !h2e.ofdm);
        assert_eq!(h2e.top_rate, 22, "not 61.5 Mbit/s");
        // HT required (127): an 802.11b radio can't join
        let ht = parse_bss(&beacon(0, &[1, 5, 0x82, 0x84, 0x8B, 0x96, 0xFF])).unwrap();
        assert!(!ht.b_joins && !ht.h2e);
        // the RSNXE's bit 5 says hash-to-element too; bit 4 alone doesn't
        assert!(parse_bss(&beacon(0, &[244, 1, 0x20])).unwrap().h2e);
        assert!(!parse_bss(&beacon(0, &[244, 1, 0x10])).unwrap().h2e);
        assert!(!parse_bss(&beacon(0, &[244, 0])).unwrap().h2e);
    }

    #[test]
    fn sae_frames_are_written_and_read_as_algorithm_3() {
        let (sta, ap) = ([2, 0x52, 0, 0, 0, 9], [2, 0x52, 0x50, 0, 0, 1]);
        let mut f = [0u8; 64];
        let n = sae_auth(
            &sta,
            &ap,
            2,
            1,
            STATUS_H2E,
            &[&[19, 0], &[7; 4], &[9; 3]],
            &mut f,
        )
        .unwrap();
        assert_eq!(n, AUTH_BODY + 9);
        assert_eq!((f[0], &f[4..10], &f[10..16]), (AUTH, &ap[..], &sta[..]));
        assert_eq!(
            &f[HEADER..n],
            &[3, 0, 1, 0, 126, 0, 19, 0, 7, 7, 7, 7, 9, 9, 9]
        );
        assert_eq!(sae_auth(&sta, &ap, 2, 1, 0, &[&[0; 40]], &mut f), None);
        // the access point's: from it to us, algorithm 3
        let mut g = [0u8; 40];
        g[0] = AUTH;
        g[4..10].copy_from_slice(&sta);
        g[10..16].copy_from_slice(&ap);
        g[HEADER..HEADER + 6].copy_from_slice(&[3, 0, 2, 0, 0, 0]);
        assert_eq!(parse_answer(&g, &sta, &ap), Some(Answer::Sae(2, 0)));
        assert_eq!(parse_answer(&g[..HEADER + 4], &sta, &ap), None, "cut short");
    }

    #[test]
    fn the_association_carries_saes_element_only_to_a_wpa3_network() {
        let mut out = [0u8; 128];
        let mut e = std::vec![1, 1, 0x82];
        e.extend_from_slice(&STA_RSN_SAE);
        let b = parse_bss(&beacon(CAP_PRIVACY, &e)).unwrap();
        let n = assoc_request(&[2, 0, 0, 0, 0, 9], &b, true, 10, 1, &mut out).unwrap();
        assert_eq!(&out[n - 22..n], &STA_RSN_SAE[..], "no RSNXE without H2E");
        // a WPA3-only network has no WPA2 join, and WPA2 none of SAE's
        assert_eq!(
            assoc_request(&[2, 0, 0, 0, 0, 9], &b, false, 10, 1, &mut out),
            None
        );
        let mut e2 = std::vec![1, 1, 0x82];
        e2.extend_from_slice(&STA_RSN);
        let w2 = parse_bss(&beacon(CAP_PRIVACY, &e2)).unwrap();
        assert_eq!(
            assoc_request(&[2, 0, 0, 0, 0, 9], &w2, true, 10, 1, &mut out),
            None
        );
        let open = parse_bss(&beacon(0, &[1, 1, 0x82])).unwrap();
        assert_eq!(
            assoc_request(&[2, 0, 0, 0, 0, 9], &open, true, 10, 1, &mut out),
            None
        );
    }

    #[test]
    fn a_cached_rejoin_carries_one_pmkid_after_the_capabilities() {
        let mut rsn = [0u8; RSN_MAX];
        rsn[..22].copy_from_slice(&STA_RSN_SAE);
        let b = Bss {
            protection: Protection::Rsn,
            rsn,
            rsn_len: 22,
            sae_ccmp: true,
            ..bss_for_cache()
        };
        let id = [0xA5u8; 16];
        let mut out = [0u8; 160];
        let n = assoc_request_cached(&[2, 0, 0, 0, 0, 9], &b, &id, 10, 1, &mut out).unwrap();
        let e = &out[n - 40..n];
        assert_eq!(e[0], eid::RSN);
        assert_eq!(e[1], 38, "20 + a count of one and 16 bytes");
        assert_eq!(&e[2..22], &STA_RSN_SAE[2..], "the rest as SAE's");
        assert_eq!(&e[22..24], &[1, 0]);
        assert_eq!(&e[24..40], &id);
        // the element parses back with its PMKID (our parser skips the list)
        let plain = assoc_request(&[2, 0, 0, 0, 0, 9], &b, true, 10, 1, &mut [0u8; 160]).unwrap();
        assert_eq!(n, plain + 18);
        // not for a WPA2-only or open network
        let w2 = Bss {
            sae_ccmp: false,
            psk_ccmp: true,
            ..b
        };
        assert_eq!(
            assoc_request_cached(&[2, 0, 0, 0, 0, 9], &w2, &id, 10, 1, &mut out),
            None
        );
    }

    fn bss_for_cache() -> Bss {
        let mut ssid = [0u8; 32];
        ssid[..4].copy_from_slice(b"Axim");
        Bss {
            bssid: [2, 0x52, 0x50, 0, 0, 1],
            ssid,
            ssid_len: 4,
            channel: 11,
            top_rate: 22,
            ofdm: false,
            b_joins: true,
            protection: Protection::Open,
            interval: 100,
            cap: 0x0021,
            rates: rate::R1 | rate::R2 | rate::R5_5 | rate::R11,
            basic: rate::R1 | rate::R2,
            dtim: 3,
            rsn: [0; RSN_MAX],
            rsn_len: 0,
            psk_ccmp: false,
            sae_ccmp: false,
            h2e: false,
        }
    }
}
