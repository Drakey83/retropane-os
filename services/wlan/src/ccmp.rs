//! CCMP (IEEE 802.11-2020 §12.5.3): WPA2's data frames sealed and opened
//! in place under the handshake's temporal key, and the LLC/SNAP header
//! that carries EAPOL and IP inside them; with protected management frames
//! (WPA3), the robust management frames too (a deauthentication,
//! disassociation or action frame sent to this station alone: the nonce's
//! management flag set, the subtype kept in the AAD, their own replay
//! counter).
//!
//! Rule 0 (vendor way; ours; why it wins): the ACX100 has no AES engine
//! (its firmware does WEP and TKIP), so Windows Mobile's driver offered no
//! WPA2 at all; Linux's mac80211 does CCMP in software with a buffer copy
//! per frame and per-TID replay counters. Ours seals and opens in place in
//! the frame the ring hands over (no copy, no allocation), keeps the
//! per-TID counters (17 words), refuses to send once the packet number
//! would wrap (a reused nonce breaks CCM outright, so the counter is never
//! reset under one key), and wipes a forged frame before anything reads
//! it ([`aes::ccm_open`]).

use rp_crypto::aes::{self, Aes128, CCM_TAG};

/// The CCMP header's length (the packet number and key ID).
pub const HEADER: usize = 8;
/// Its MIC's length.
pub const MIC: usize = CCM_TAG;
/// What CCMP adds to a frame.
pub const OVERHEAD: usize = HEADER + MIC;
/// The largest packet number (48 bits).
const PN_MAX: u64 = (1 << 48) - 1;

/// Frame control bits (byte 1).
mod fc1 {
    pub const TO_DS: u8 = 0x01;
    pub const FROM_DS: u8 = 0x02;
    pub const PROTECTED: u8 = 0x40;
}

/// Why a frame was not sealed or opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not a data frame, too short, or without the protected bit or the
    /// extended IV.
    Malformed,
    /// Another key ID than this key's.
    OtherKey,
    /// The packet number didn't rise (a replay).
    Replayed,
    /// The MIC was wrong: the frame is wiped.
    Forged,
    /// This key has sent its last packet number: rekey.
    Exhausted,
    /// The frame doesn't fit the buffer.
    NoRoom,
}

/// The replay counters' slot for robust management frames.
const MGMT: usize = 17;

/// Whether frame control's first byte is a robust management frame's
/// (802.11-2020 12.6.19: disassociation, deauthentication, action, action
/// no-ack).
fn robust_mgmt(fc0: u8) -> bool {
    fc0 & 0x0C == 0 && matches!(fc0 & 0xF0, 0xA0 | 0xC0 | 0xD0 | 0xE0)
}

/// A frame's MAC header length (a data frame's 24, 30 with a fourth
/// address, +2 with QoS; a robust management frame's 24), and its replay
/// slot (the TID, 16 for data without QoS, [`MGMT`]).
fn layout(f: &[u8]) -> Option<(usize, usize)> {
    if f.len() < 24 {
        return None;
    }
    if robust_mgmt(f[0]) {
        return Some((24, MGMT));
    }
    if f[0] & 0x0C != 0x08 {
        return None;
    }
    let mut n = 24;
    if f[1] & (fc1::TO_DS | fc1::FROM_DS) == fc1::TO_DS | fc1::FROM_DS {
        n += 6;
    }
    let mut tid = 16;
    if f[0] & 0x80 != 0 {
        if f.len() < n + 2 {
            return None;
        }
        tid = usize::from(f[n] & 0x0F);
        n += 2;
    }
    Some((n, tid))
}

/// The additional authenticated data (§12.5.3.3.3) and the nonce for a
/// frame whose MAC header is `h` (length `n`, TID `tid`).
fn aad_nonce(h: &[u8], tid: usize, pn: u64, aad: &mut [u8; 30]) -> (usize, [u8; 13]) {
    let mgmt = tid == MGMT;
    // frame control: subtype bits 4-6 zeroed for data (a management
    // frame's kept), retry, power management and more data zeroed,
    // protected set
    aad[0] = if mgmt { h[0] } else { h[0] & 0x8F };
    aad[1] = (h[1] & !0x38) | fc1::PROTECTED;
    aad[2..20].copy_from_slice(&h[4..22]);
    // sequence control: only the fragment number
    aad[20] = h[22] & 0x0F;
    aad[21] = 0;
    let mut k = 22;
    let mut at = 24;
    // a fourth address and QoS: data frames' only (an action frame's
    // subtype also sets bit 7)
    if !mgmt && h[1] & (fc1::TO_DS | fc1::FROM_DS) == fc1::TO_DS | fc1::FROM_DS {
        aad[k..k + 6].copy_from_slice(&h[24..30]);
        k += 6;
        at = 30;
    }
    if !mgmt && h[0] & 0x80 != 0 {
        aad[k] = h[at] & 0x0F;
        aad[k + 1] = 0;
        k += 2;
    }
    // the nonce's flags: the priority (TID) for data, the management bit
    // (4) for a management frame
    let mut nonce = [0u8; 13];
    nonce[0] = if mgmt {
        0x10
    } else if tid < 16 {
        tid as u8
    } else {
        0
    };
    nonce[1..7].copy_from_slice(&h[10..16]);
    nonce[7..].copy_from_slice(&pn.to_be_bytes()[2..]);
    (k, nonce)
}

/// One CCMP key: the pairwise key (sends and receives) or the group key
/// (receives).
pub struct Key {
    aes: Aes128,
    id: u8,
    /// The last packet number sent.
    sent: u64,
    /// The last received, per TID (16: frames without QoS; 17: robust
    /// management frames).
    seen: [Option<u64>; 18],
}

impl Key {
    /// The key `tk` with key ID `id` (0 for the pairwise key, the
    /// handshake's group key ID for the group key).
    #[must_use]
    pub fn new(tk: &[u8; 16], id: u8) -> Self {
        Self {
            aes: Aes128::new(tk),
            id: id & 3,
            sent: 0,
            seen: [None; 18],
        }
    }

    /// The key's ID.
    #[must_use]
    pub fn id(&self) -> u8 {
        self.id
    }

    /// The key ID a protected frame names in its CCMP header (`None`: not
    /// one).
    #[must_use]
    pub fn id_of(f: &[u8]) -> Option<u8> {
        let (n, _) = layout(f)?;
        (f[1] & fc1::PROTECTED != 0)
            .then(|| f.get(n + 3).map(|b| b >> 6))
            .flatten()
    }

    /// Seals the data frame in `buf[..len]` (its MAC header, then the
    /// body) in place: the CCMP header goes after the MAC header and the
    /// MIC at the end, the protected bit is set. The frame's new length.
    pub fn seal(&mut self, buf: &mut [u8], len: usize) -> Result<usize, Refused> {
        let f = buf.get(..len).ok_or(Refused::NoRoom)?;
        let (n, tid) = layout(f).ok_or(Refused::Malformed)?;
        if len + OVERHEAD > buf.len() {
            return Err(Refused::NoRoom);
        }
        if self.sent >= PN_MAX {
            return Err(Refused::Exhausted);
        }
        let pn = self.sent + 1;
        self.sent = pn;
        buf.copy_within(n..len, n + HEADER);
        buf[1] |= fc1::PROTECTED;
        let p = pn.to_le_bytes();
        buf[n..n + HEADER].copy_from_slice(&[
            p[0],
            p[1],
            0,
            0x20 | (self.id << 6),
            p[2],
            p[3],
            p[4],
            p[5],
        ]);
        let mut aad = [0u8; 30];
        let (k, nonce) = aad_nonce(&buf[..n], tid, pn, &mut aad);
        let body = n + HEADER..len + HEADER;
        let tag = aes::ccm_seal(&self.aes, &nonce, &aad[..k], &mut buf[body.clone()]);
        buf[body.end..body.end + MIC].copy_from_slice(&tag);
        Ok(len + OVERHEAD)
    }

    /// Opens the protected data frame `f` in place: the body's range in
    /// `f` (between the CCMP header and the MIC) once its MIC and packet
    /// number check out. A forged frame is wiped; a replayed one is left
    /// unread.
    pub fn open(&mut self, f: &mut [u8]) -> Result<core::ops::Range<usize>, Refused> {
        let (n, tid) = layout(f).ok_or(Refused::Malformed)?;
        if f[1] & fc1::PROTECTED == 0 || f.len() < n + OVERHEAD || f[n + 3] & 0x20 == 0 {
            return Err(Refused::Malformed);
        }
        if f[n + 3] >> 6 != self.id {
            return Err(Refused::OtherKey);
        }
        let h = &f[n..n + HEADER];
        let pn = u64::from_le_bytes([h[0], h[1], h[4], h[5], h[6], h[7], 0, 0]);
        if self.seen[tid].is_some_and(|s| pn <= s) {
            return Err(Refused::Replayed);
        }
        let mut aad = [0u8; 30];
        let (k, nonce) = aad_nonce(&f[..n], tid, pn, &mut aad);
        let end = f.len() - MIC;
        let mut tag = [0u8; MIC];
        tag.copy_from_slice(&f[end..]);
        if !aes::ccm_open(&self.aes, &nonce, &aad[..k], &mut f[n + HEADER..end], &tag) {
            return Err(Refused::Forged);
        }
        // the counter moves only for a frame that proved itself
        self.seen[tid] = Some(pn);
        Ok(n + HEADER..end)
    }
}

/// LLC/SNAP (RFC 1042): how a data frame's body names what it carries.
pub mod snap {
    /// EAPOL (the 4-way handshake).
    pub const EAPOL: u16 = 0x888E;
    /// IPv4.
    pub const IPV4: u16 = 0x0800;
    /// ARP.
    pub const ARP: u16 = 0x0806;
    /// The header's length.
    pub const LEN: usize = 8;

    /// The header for `ethertype`.
    #[must_use]
    pub fn header(ethertype: u16) -> [u8; LEN] {
        let t = ethertype.to_be_bytes();
        [0xAA, 0xAA, 0x03, 0, 0, 0, t[0], t[1]]
    }

    /// The ethertype and payload of a body, `None` if it isn't RFC 1042's.
    #[must_use]
    pub fn parse(body: &[u8]) -> Option<(u16, &[u8])> {
        if body.len() < LEN || body[..6] != [0xAA, 0xAA, 0x03, 0, 0, 0] {
            return None;
        }
        Some((u16::from_be_bytes([body[6], body[7]]), &body[LEN..]))
    }
}

/// A data frame from station `sta` to its access point `bssid`, for `da`
/// (to-DS), carrying `payload` of `ethertype`, in `out`: its length, or
/// `None` if it doesn't fit (room for [`OVERHEAD`] is left to the caller).
#[must_use]
pub fn to_ds(
    sta: &[u8; 6],
    bssid: &[u8; 6],
    da: &[u8; 6],
    seq: u16,
    ethertype: u16,
    payload: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let n = 24 + snap::LEN + payload.len();
    if n > out.len() {
        return None;
    }
    out[0] = 0x08;
    out[1] = fc1::TO_DS;
    out[2] = 0;
    out[3] = 0;
    out[4..10].copy_from_slice(bssid);
    out[10..16].copy_from_slice(sta);
    out[16..22].copy_from_slice(da);
    out[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
    out[24..32].copy_from_slice(&snap::header(ethertype));
    out[32..n].copy_from_slice(payload);
    Some(n)
}

/// A data frame's addresses from the access point (from-DS): its
/// destination (us or a group), and the access point that sent it
/// (address 2, its BSSID); `None` if it isn't from-DS. Address 3, the
/// frame's original source, is the router's wired side or another
/// station, not the access point: matched against the BSSID it dropped
/// every DHCP offer (wifistart-80: 63 sealed frames from the access
/// point, none kept).
#[must_use]
pub fn from_ds(f: &[u8]) -> Option<([u8; 6], [u8; 6])> {
    let (n, _) = layout(f)?;
    if f[1] & (fc1::TO_DS | fc1::FROM_DS) != fc1::FROM_DS || n > f.len() {
        return None;
    }
    let mut da = [0u8; 6];
    let mut ta = [0u8; 6];
    da.copy_from_slice(&f[4..10]);
    ta.copy_from_slice(&f[10..16]);
    Some((da, ta))
}

/// The MAC header's length of a data frame, `None` if it isn't one.
#[must_use]
pub fn header_len(f: &[u8]) -> Option<usize> {
    layout(f).map(|(n, _)| n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    const TK: &str = "c9 7c 1f 67 ce 37 11 85 51 4a 8a 19 f2 bd d5 2f";
    const HDR: &str = "08 48 c3 2c 0f d2 e1 28 a5 7c 50 30 f1 84 44 08 ab ae a5 b8 fc ba 80 33";
    const PLAIN: &str = "f8 ba 1a 55 d0 2f 85 ae 96 7b b6 2f b6 cd a8 eb 7e 78 a0 50";
    const SEALED: &str = "08 48 c3 2c 0f d2 e1 28 a5 7c 50 30 f1 84 44 08 ab ae a5 b8 fc ba 80 33
        0c e7 00 20 76 97 03 b5 f3 d0 a2 fe 9a 3d bf 23 42 a6 43 e4 32 46 e8 0c 3c 04 d0 19
        78 45 ce 0b 16 f9 76 23";
    const PN: u64 = 0xB503_9776_E70C;

    fn key() -> Key {
        Key::new(&unhex(TK).try_into().unwrap(), 0)
    }

    #[test]
    fn the_aad_and_nonce_match_the_ieees_vector() {
        // IEEE 802.11-2020 Annex J.6.4
        let mut aad = [0u8; 30];
        let (k, nonce) = aad_nonce(&unhex(HDR), 16, PN, &mut aad);
        assert_eq!(
            aad[..k],
            unhex("08 40 0f d2 e1 28 a5 7c 50 30 f1 84 44 08 ab ae a5 b8 fc ba 00 00")[..]
        );
        assert_eq!(
            nonce[..],
            unhex("00 50 30 f1 84 44 08 b5 03 97 76 e7 0c")[..]
        );
    }

    #[test]
    fn sealing_matches_the_ieees_vector_and_opening_gives_the_body_back() {
        let mut k = key();
        k.sent = PN - 1;
        let mut buf = [0u8; 64];
        let (h, p) = (unhex(HDR), unhex(PLAIN));
        buf[..24].copy_from_slice(&h);
        buf[24..44].copy_from_slice(&p);
        let n = k.seal(&mut buf, 44).unwrap();
        assert_eq!(buf[..n], unhex(SEALED)[..]);
        let mut rx = key();
        let mut f = unhex(SEALED);
        let r = rx.open(&mut f).unwrap();
        assert_eq!(f[r], p[..]);
    }

    #[test]
    fn a_replayed_frame_is_refused_and_a_forged_one_wiped() {
        let mut rx = key();
        let mut f = unhex(SEALED);
        assert!(rx.open(&mut f).is_ok());
        let mut again = unhex(SEALED);
        assert_eq!(rx.open(&mut again), Err(Refused::Replayed));
        // a forged frame (one bit of its body) with a higher number
        let mut rx = key();
        let mut f = unhex(SEALED);
        f[30] = 0x04; // PN5 up
        assert_eq!(rx.open(&mut f), Err(Refused::Forged));
        assert!(f[32..f.len() - MIC].iter().all(|&b| b == 0), "wiped");
        // the forged number never moved the counter: the real frame opens
        let mut f = unhex(SEALED);
        assert!(rx.open(&mut f).is_ok());
    }

    #[test]
    fn another_key_or_an_unprotected_frame_is_refused() {
        let mut rx = Key::new(&unhex(TK).try_into().unwrap(), 1);
        assert_eq!(rx.open(&mut unhex(SEALED)), Err(Refused::OtherKey));
        let mut plain = unhex(SEALED);
        plain[1] &= !fc1::PROTECTED;
        assert_eq!(key().open(&mut plain), Err(Refused::Malformed));
        let mut no_ext = unhex(SEALED);
        no_ext[27] = 0;
        assert_eq!(key().open(&mut no_ext), Err(Refused::Malformed));
        assert_eq!(
            key().open(&mut unhex(SEALED)[..30].to_vec()),
            Err(Refused::Malformed)
        );
        let mut mgmt = unhex(SEALED);
        mgmt[0] = 0x40;
        assert_eq!(key().open(&mut mgmt), Err(Refused::Malformed));
    }

    #[test]
    fn qos_and_four_address_frames_round_trip_with_their_own_counters() {
        let (sta, ap) = ([2, 0, 0, 0, 0, 9], [2, 0x52, 0x50, 0, 0, 1]);
        for (fc0, fc1v, extra) in [(0x88u8, 0x02u8, 2usize), (0x08, 0x03, 6), (0x88, 0x03, 8)] {
            let mut tx = key();
            let mut rx = key();
            let mut buf = [0u8; 96];
            buf[0] = fc0;
            buf[1] = fc1v;
            buf[4..10].copy_from_slice(&sta);
            buf[10..16].copy_from_slice(&ap);
            buf[16..22].copy_from_slice(&ap);
            let n = 24 + extra;
            if fc0 & 0x80 != 0 {
                buf[n - 2] = 5; // TID 5
            }
            buf[n..n + 4].copy_from_slice(b"ping");
            let len = tx.seal(&mut buf, n + 4).unwrap();
            assert_eq!(len, n + 4 + OVERHEAD);
            let mut f = buf[..len].to_vec();
            let r = rx.open(&mut f).unwrap();
            assert_eq!(&f[r], b"ping");
            if fc0 & 0x80 != 0 {
                assert_eq!(rx.seen[5], Some(1));
                assert_eq!(rx.seen[16], None, "TID 5's own counter");
            }
        }
    }

    #[test]
    fn the_last_packet_number_is_never_reused() {
        let mut k = key();
        k.sent = PN_MAX - 1;
        let mut buf = [0u8; 64];
        buf[0] = 0x08;
        assert!(k.seal(&mut buf, 24).is_ok());
        assert_eq!(k.seal(&mut buf, 24), Err(Refused::Exhausted));
        let mut small = [0u8; 30];
        small[0] = 0x08;
        assert_eq!(key().seal(&mut small, 24), Err(Refused::NoRoom));
    }

    #[test]
    fn snap_and_to_ds_frames_carry_eapol() {
        let (sta, ap) = ([2, 0, 0, 0, 0, 9], [2, 0x52, 0x50, 0, 0, 1]);
        let mut out = [0u8; 64];
        let n = to_ds(&sta, &ap, &ap, 3, snap::EAPOL, b"key", &mut out).unwrap();
        assert_eq!(n, 24 + 8 + 3);
        assert_eq!(out[1], 0x01);
        assert_eq!(&out[4..10], &ap);
        assert_eq!(&out[10..16], &sta);
        assert_eq!(u16::from_le_bytes([out[22], out[23]]) >> 4, 3);
        assert_eq!(snap::parse(&out[24..n]), Some((snap::EAPOL, &b"key"[..])));
        assert_eq!(snap::parse(&[0xAA, 0xAA, 3, 0, 0, 0xF8, 0x88, 0x8E]), None);
        assert_eq!(
            to_ds(&sta, &ap, &ap, 3, snap::EAPOL, &[0; 40], &mut out),
            None
        );
        // from the access point
        let mut f = [0u8; 24];
        f[0] = 0x08;
        f[1] = 0x02;
        f[4..10].copy_from_slice(&sta);
        f[10..16].copy_from_slice(&ap);
        // the original source, the router's wired side: not the sender
        f[16..22].copy_from_slice(&[2, 0x52, 0x50, 0, 0, 7]);
        assert_eq!(from_ds(&f), Some((sta, ap)));
        f[1] = 0x01;
        assert_eq!(from_ds(&f), None);
        assert_eq!(header_len(&f), Some(24));
    }
}
