//! Wi-Fi above the chip (Phase 6, R569): the station's side of
//! WPA2-Personal's 4-way handshake (IEEE 802.11-2020 §12.7.6), CCMP with
//! HMAC-SHA1 MICs (key descriptor version 2).
//!
//! The handshake as the standard runs it: message 1 brings the access
//! point's nonce; message 2 answers with ours, our RSN element and a MIC;
//! message 3 proves the access point knows the key too, repeats the RSN
//! element it advertised and carries the group key, wrapped; message 4
//! confirms. A frame that fails any check is dropped and the state kept:
//! nothing is ever answered on a check that failed.
//!
//! Rule 0 (vendor way; ours; why it wins): Windows Mobile's driver and old
//! wpa_supplicant versions installed keys on any retransmitted message 3,
//! which is KRACK (2017: a replayed message 3 reinstalls the key and
//! resets its nonces); the 2017 fixes added a flag beside the old code.
//! Ours has no path that installs twice: [`Handshake::message3`] hands the
//! keys out exactly once, a later message 3 is answered (message 4 again,
//! as the standard asks) but returns no keys. Every comparison of a MIC is
//! constant-time ([`rp_crypto::ct_eq`]), and the replay counter only rises.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[cfg(any(test, feature = "authenticator"))]
pub mod authenticator;
pub mod ccmp;
pub mod pmf;
pub mod rate;
pub mod sae;

use rp_crypto::{aes, ct_eq, wpa};

/// EAPOL's header: version, type (3: Key), the body's length.
const HEAD: usize = 4;
/// The key frame's fixed part after the header (descriptor type to the
/// key data's length).
const FIXED: usize = 95;
/// Where each field starts in a frame (header included).
mod at {
    pub const DESC: usize = 4;
    pub const INFO: usize = 5;
    pub const KEY_LEN: usize = 7;
    pub const REPLAY: usize = 9;
    pub const NONCE: usize = 17;
    pub const MIC: usize = 81;
    pub const DATA_LEN: usize = 97;
    pub const DATA: usize = 99;
}

/// Key information bits (§12.7.2).
pub mod info {
    /// Key descriptor version 2: HMAC-SHA1 MIC, AES key wrap.
    pub const VERSION2: u16 = 2;
    /// A pairwise key.
    pub const PAIRWISE: u16 = 1 << 3;
    /// The key's index in frames of the first drafts (reserved since).
    pub const INDEX: u16 = 3 << 4;
    /// Install the key.
    pub const INSTALL: u16 = 1 << 6;
    /// The access point wants an answer.
    pub const ACK: u16 = 1 << 7;
    /// The frame carries a MIC.
    pub const MIC: u16 = 1 << 8;
    /// The keys are in place.
    pub const SECURE: u16 = 1 << 9;
    /// The key data is encrypted.
    pub const ENCRYPTED: u16 = 1 << 12;
}

/// The RSN descriptor type.
const RSN_DESC: u8 = 2;

/// The network's key management (its RSN element's AKM suite), as a
/// type: an image links only the derivations it names (a WPA2-only test
/// image carries no CMAC), and the choice is never a value to get wrong
/// at run time.
pub trait KeyMgmt {
    /// The key information's version bits.
    const VERSION: u16;
    /// Whether message 3 must carry protected management frames' IGTK.
    const PMF_REQUIRED: bool;
    /// The pairwise keys (KCK, KEK, TK).
    fn ptk(
        pmk: &[u8; 32],
        aa: &[u8; 6],
        spa: &[u8; 6],
        anonce: &[u8; 32],
        snonce: &[u8; 32],
    ) -> [u8; 48];
    /// A key frame's MIC (over the frame with its MIC field zeroed).
    fn mic(kck: &[u8; 16], frame: &[u8]) -> [u8; 16];
}

/// WPA2-Personal (AKM 2): key descriptor version 2, the SHA-1 PRF,
/// HMAC-SHA1 MICs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wpa2;

impl KeyMgmt for Wpa2 {
    const VERSION: u16 = info::VERSION2;
    const PMF_REQUIRED: bool = false;
    fn ptk(
        pmk: &[u8; 32],
        aa: &[u8; 6],
        spa: &[u8; 6],
        anonce: &[u8; 32],
        snonce: &[u8; 32],
    ) -> [u8; 48] {
        wpa::ptk(pmk, aa, spa, anonce, snonce)
    }
    fn mic(kck: &[u8; 16], frame: &[u8]) -> [u8; 16] {
        wpa::mic(kck, frame)
    }
}

/// WPA3-Personal (AKM 8, the PMK from [`sae`]): key descriptor version 0,
/// the SHA-256 KDF, AES-CMAC MICs, and protected management frames' IGTK
/// required in message 3.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wpa3;

impl KeyMgmt for Wpa3 {
    const VERSION: u16 = 0;
    const PMF_REQUIRED: bool = true;
    fn ptk(
        pmk: &[u8; 32],
        aa: &[u8; 6],
        spa: &[u8; 6],
        anonce: &[u8; 32],
        snonce: &[u8; 32],
    ) -> [u8; 48] {
        wpa::ptk_sha256(pmk, aa, spa, anonce, snonce)
    }
    fn mic(kck: &[u8; 16], frame: &[u8]) -> [u8; 16] {
        wpa::mic_cmac(kck, frame)
    }
}

/// Protected management frames' group key (BIP-CMAC-128): its index (4
/// or 5), the packet number it starts from, the key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Igtk {
    /// The key's index.
    pub id: u16,
    /// The packet number it starts from (IPN, 48 bits).
    pub ipn: u64,
    /// The key.
    pub key: [u8; 16],
}

/// The keys a finished handshake hands out (once).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Keys {
    /// The pairwise temporal key (CCMP's).
    pub tk: [u8; 16],
    /// The group key and its index.
    pub gtk: [u8; 16],
    /// The group key's index (1 to 3).
    pub gtk_id: u8,
    /// Protected management frames' group key (always, under SAE).
    pub igtk: Option<Igtk>,
}

/// What a group key renewal brought: only what isn't in place already (a
/// key sent again is answered, and named here no second time).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Renewed {
    /// The new group key's index (1 to 3) and the key.
    pub gtk: Option<(u8, [u8; 16])>,
    /// Protected management frames' new group key.
    pub igtk: Option<Igtk>,
}

/// Why a frame was dropped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Drop {
    /// Too short, a wrong type or descriptor, a length that disagrees.
    Malformed,
    /// Not the message expected now.
    Unexpected,
    /// The replay counter didn't rise.
    Replayed,
    /// The MIC was wrong (or the access point used another nonce).
    BadMic,
    /// The RSN element in message 3 isn't the one the access point
    /// advertised (a downgrade).
    RsnMismatch,
    /// The key data wouldn't unwrap, or held no group key.
    BadKeyData,
    /// The answer doesn't fit the buffer given.
    NoRoom,
}

/// The handshake's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Waiting for message 1.
    Start,
    /// Message 2 sent; waiting for message 3.
    Sent2,
    /// Done: keys handed out.
    Done,
}

/// The longest RSN element: its ID, its length byte and 255 bytes.
pub const RSN_ELEMENT_MAX: usize = 257;

/// The station's side of one handshake, under key management `K`.
pub struct Handshake<'a, K: KeyMgmt = Wpa2> {
    pmk: [u8; 32],
    aa: [u8; 6],
    spa: [u8; 6],
    snonce: [u8; 32],
    /// Our RSN element, as sent in our association request.
    our_rsn: &'a [u8],
    /// The access point's RSN element, as in its beacon or probe answer:
    /// kept whole (a service that joins again holds no borrow of the
    /// network), at most [`RSN_ELEMENT_MAX`] bytes.
    ap_rsn: [u8; RSN_ELEMENT_MAX],
    /// Its length.
    ap_len: u16,
    anonce: [u8; 32],
    ptk: [u8; 48],
    replay: Option<u64>,
    state: State,
    /// The group keys in place (the pairwise handshake's, then each
    /// renewal's): one of these sent again is never named as new.
    gtk: Gtk,
    igtk: Option<Igtk>,
    akm: core::marker::PhantomData<K>,
}

impl<K: KeyMgmt> core::ops::Drop for Handshake<'_, K> {
    fn drop(&mut self) {
        self.pmk = core::hint::black_box([0; 32]);
        self.gtk = core::hint::black_box((0, [0; 16]));
        self.igtk = core::hint::black_box(None);
        self.ptk = core::hint::black_box([0; 48]);
    }
}

impl<'a> Handshake<'a> {
    /// A WPA2-Personal handshake ([`Self::with`] for another key
    /// management).
    #[must_use]
    pub fn new(
        pmk: [u8; 32],
        aa: [u8; 6],
        spa: [u8; 6],
        snonce: [u8; 32],
        our_rsn: &'a [u8],
        ap_rsn: &[u8],
    ) -> Self {
        Self::with(pmk, aa, spa, snonce, our_rsn, ap_rsn)
    }
}

impl<'a, K: KeyMgmt> Handshake<'a, K> {
    /// A handshake with the access point `aa` (its RSN element `ap_rsn`)
    /// for the station `spa` (its RSN element `our_rsn`), under the network
    /// key `pmk` ([`wpa::psk`]). `snonce` must come from ADR-0029's
    /// generator, once it is ready (its rule 4): never a counter or a
    /// clock.
    #[must_use]
    pub fn with(
        pmk: [u8; 32],
        aa: [u8; 6],
        spa: [u8; 6],
        snonce: [u8; 32],
        our_rsn: &'a [u8],
        ap_rsn: &[u8],
    ) -> Self {
        Self {
            pmk,
            aa,
            spa,
            snonce,
            our_rsn,
            ap_rsn: {
                let mut k = [0u8; RSN_ELEMENT_MAX];
                let n = ap_rsn.len().min(RSN_ELEMENT_MAX);
                k[..n].copy_from_slice(&ap_rsn[..n]);
                k
            },
            // an element longer than any can be (257 bytes) never matches
            ap_len: if ap_rsn.len() <= RSN_ELEMENT_MAX {
                ap_rsn.len() as u16
            } else {
                u16::MAX
            },
            anonce: [0; 32],
            ptk: [0; 48],
            replay: None,
            state: State::Start,
            gtk: (0, [0; 16]),
            igtk: None,
            akm: core::marker::PhantomData,
        }
    }

    /// Whether the keys are in place.
    #[must_use]
    pub fn done(&self) -> bool {
        self.state == State::Done
    }

    /// Message 1 taken: message 2 written into `out`, its length returned.
    /// A repeated message 1 (the access point didn't hear ours) is taken
    /// again while message 3 hasn't come.
    pub fn message1(&mut self, frame: &[u8], out: &mut [u8]) -> Result<usize, Drop> {
        let f = Frame::parse(frame)?;
        let want = K::VERSION | info::PAIRWISE | info::ACK;
        if f.info & !info::INSTALL != want || self.state == State::Done {
            return Err(Drop::Unexpected);
        }
        if self.replay.is_some_and(|r| f.replay <= r) {
            return Err(Drop::Replayed);
        }
        self.replay = Some(f.replay);
        self.anonce = f.nonce;
        self.ptk = K::ptk(&self.pmk, &self.aa, &self.spa, &self.anonce, &self.snonce);
        let n = self.answer(
            out,
            K::VERSION | info::PAIRWISE | info::MIC,
            f.replay,
            Some(self.snonce),
            self.our_rsn,
        )?;
        self.state = State::Sent2;
        Ok(n)
    }

    /// Message 3 taken: message 4 written into `out`. The keys are
    /// returned the first time only (a repeated message 3 is answered and
    /// returns `None`: no key is ever installed twice).
    pub fn message3(
        &mut self,
        frame: &[u8],
        out: &mut [u8],
    ) -> Result<(usize, Option<Keys>), Drop> {
        let f = Frame::parse(frame)?;
        let want = K::VERSION
            | info::PAIRWISE
            | info::INSTALL
            | info::ACK
            | info::MIC
            | info::SECURE
            | info::ENCRYPTED;
        if f.info != want || self.state == State::Start {
            return Err(Drop::Unexpected);
        }
        if self.replay.is_some_and(|r| f.replay <= r) {
            return Err(Drop::Replayed);
        }
        // The MIC first: nothing else in the frame is believed before it.
        let kck: [u8; 16] = self.ptk[..16].try_into().unwrap_or([0; 16]);
        if !mic_ok::<K>(&kck, frame) || !ct_eq(&f.nonce, &self.anonce) {
            return Err(Drop::BadMic);
        }
        self.replay = Some(f.replay);
        let mut plain = [0u8; 256];
        let (rsn, gtk, igtk) = kdes(self.key_data(f.data, &mut plain)?);
        // The RSN element must be byte for byte the advertised one.
        if rsn != self.ap_rsn.get(..usize::from(self.ap_len)) {
            return Err(Drop::RsnMismatch);
        }
        let Some((gtk_id, gtk)) = gtk else {
            return Err(Drop::BadKeyData);
        };
        // WPA3-Personal requires protected management frames: no IGTK, no
        // join (a network that strips it is a downgrade)
        if K::PMF_REQUIRED && igtk.is_none() {
            return Err(Drop::BadKeyData);
        }
        let n = self.answer(
            out,
            K::VERSION | info::PAIRWISE | info::MIC | info::SECURE,
            f.replay,
            None,
            &[],
        )?;
        let first = self.state != State::Done;
        self.state = State::Done;
        if first {
            (self.gtk, self.igtk) = ((gtk_id, gtk), igtk);
        }
        let keys = first.then(|| Keys {
            tk: self.ptk[32..48].try_into().unwrap_or([0; 16]),
            gtk,
            gtk_id,
            igtk,
        });
        Ok((n, keys))
    }

    /// The group key handshake's message 1 taken (§12.7.7.2: the access
    /// point renews the group key, most routers once an hour): its answer
    /// written into `out`, and the keys that are new. Unanswered, the
    /// access point sends the station away, or leaves it unable to open
    /// one broadcast frame more (ARP among them).
    ///
    /// Only once the pairwise keys are in place, only under their MIC, and
    /// only with a replay counter that rose. A key already in place is
    /// answered and not named again: installing it a second time would set
    /// its replay counters back (KRACK's group key half, CVE-2017-13080).
    pub fn group1(&mut self, frame: &[u8], out: &mut [u8]) -> Result<(usize, Renewed), Drop> {
        let f = Frame::parse(frame)?;
        let want = K::VERSION | info::ACK | info::MIC | info::SECURE | info::ENCRYPTED;
        // the install bit and the old key-index bits are left out: some
        // access points still set them here (802.11i's first draft)
        if f.info & !(info::INSTALL | info::INDEX) != want || self.state != State::Done {
            return Err(Drop::Unexpected);
        }
        if self.replay.is_some_and(|r| f.replay <= r) {
            return Err(Drop::Replayed);
        }
        let kck: [u8; 16] = self.ptk[..16].try_into().unwrap_or([0; 16]);
        if !mic_ok::<K>(&kck, frame) {
            return Err(Drop::BadMic);
        }
        self.replay = Some(f.replay);
        let mut plain = [0u8; 256];
        let (_, gtk, igtk) = kdes(self.key_data(f.data, &mut plain)?);
        let Some(gtk) = gtk else {
            return Err(Drop::BadKeyData);
        };
        let n = self.answer(
            out,
            K::VERSION | info::MIC | info::SECURE,
            f.replay,
            None,
            &[],
        )?;
        let new = gtk != self.gtk;
        // the management key is the same one whatever packet number the
        // access point has reached under it
        let new_i = igtk.filter(|i| self.igtk.is_none_or(|o| (o.id, o.key) != (i.id, i.key)));
        self.gtk = gtk;
        if new_i.is_some() {
            self.igtk = new_i;
        }
        Ok((
            n,
            Renewed {
                gtk: new.then_some(gtk),
                igtk: new_i,
            },
        ))
    }

    /// Key data unwrapped under the pairwise key-encryption key, into
    /// `plain`.
    fn key_data<'p>(&self, data: &[u8], plain: &'p mut [u8; 256]) -> Result<&'p [u8], Drop> {
        let kek: [u8; 16] = self.ptk[16..32].try_into().unwrap_or([0; 16]);
        if data.len() < 24 || data.len() > plain.len() + 8 {
            return Err(Drop::BadKeyData);
        }
        let plain = &mut plain[..data.len() - 8];
        if !aes::unwrap(&kek, data, plain) {
            return Err(Drop::BadKeyData);
        }
        Ok(plain)
    }

    /// An answer (message 2 or 4, or the group key's) written and signed.
    fn answer(
        &self,
        out: &mut [u8],
        info: u16,
        replay: u64,
        nonce: Option<[u8; 32]>,
        data: &[u8],
    ) -> Result<usize, Drop> {
        let len = HEAD + FIXED + data.len();
        let Some(f) = out.get_mut(..len) else {
            return Err(Drop::NoRoom);
        };
        f.fill(0);
        f[0] = 2;
        f[1] = 3;
        f[2..4].copy_from_slice(&((FIXED + data.len()) as u16).to_be_bytes());
        f[at::DESC] = RSN_DESC;
        f[at::INFO..at::INFO + 2].copy_from_slice(&info.to_be_bytes());
        f[at::REPLAY..at::REPLAY + 8].copy_from_slice(&replay.to_be_bytes());
        if let Some(n) = nonce {
            f[at::NONCE..at::NONCE + 32].copy_from_slice(&n);
        }
        f[at::DATA_LEN..at::DATA_LEN + 2].copy_from_slice(&(data.len() as u16).to_be_bytes());
        f[at::DATA..].copy_from_slice(data);
        let kck: [u8; 16] = self.ptk[..16].try_into().unwrap_or([0; 16]);
        let m = K::mic(&kck, f);
        f[at::MIC..at::MIC + 16].copy_from_slice(&m);
        Ok(len)
    }
}

/// A key frame's fields, checked for shape.
struct Frame<'f> {
    info: u16,
    replay: u64,
    nonce: [u8; 32],
    data: &'f [u8],
}

impl<'f> Frame<'f> {
    fn parse(b: &'f [u8]) -> Result<Self, Drop> {
        if b.len() < HEAD + FIXED || b[1] != 3 || b[at::DESC] != RSN_DESC {
            return Err(Drop::Malformed);
        }
        let body = usize::from(u16::from_be_bytes([b[2], b[3]]));
        let dlen = usize::from(u16::from_be_bytes([b[at::DATA_LEN], b[at::DATA_LEN + 1]]));
        if body != FIXED + dlen || b.len() < HEAD + body {
            return Err(Drop::Malformed);
        }
        let mut replay = [0u8; 8];
        replay.copy_from_slice(&b[at::REPLAY..at::REPLAY + 8]);
        let mut nonce = [0u8; 32];
        nonce.copy_from_slice(&b[at::NONCE..at::NONCE + 32]);
        let _ = u16::from_be_bytes([b[at::KEY_LEN], b[at::KEY_LEN + 1]]);
        Ok(Self {
            info: u16::from_be_bytes([b[at::INFO], b[at::INFO + 1]]),
            replay: u64::from_be_bytes(replay),
            nonce,
            data: &b[at::DATA..at::DATA + dlen],
        })
    }
}

/// Whether `frame`'s MIC is right (computed with the field zeroed).
fn mic_ok<K: KeyMgmt>(kck: &[u8; 16], frame: &[u8]) -> bool {
    let body = usize::from(u16::from_be_bytes([frame[2], frame[3]]));
    let mut copy = [0u8; HEAD + FIXED + 256];
    let Some(c) = copy.get_mut(..HEAD + body) else {
        return false;
    };
    c.copy_from_slice(&frame[..HEAD + body]);
    c[at::MIC..at::MIC + 16].fill(0);
    ct_eq(&K::mic(kck, c), &frame[at::MIC..at::MIC + 16])
}

/// The RSN element and the group key (index, key) among the key data's
/// elements; a malformed element ends the walk.
/// A group key: its index and the key.
type Gtk = (u8, [u8; 16]);

fn kdes(mut d: &[u8]) -> (Option<&[u8]>, Option<Gtk>, Option<Igtk>) {
    let (mut rsn, mut gtk, mut igtk) = (None, None, None);
    while d.len() >= 2 {
        let (id, len) = (d[0], usize::from(d[1]));
        if id == 0xDD && len == 0 {
            break; // the padding
        }
        let Some(e) = d.get(..2 + len) else { break };
        if id == 0x30 && rsn.is_none() {
            rsn = Some(e);
        } else if id == 0xDD && len == 6 + 16 && e[2..6] == [0x00, 0x0F, 0xAC, 0x01] {
            let mut k = [0u8; 16];
            k.copy_from_slice(&e[8..24]);
            gtk = Some((e[6] & 3, k));
        } else if id == 0xDD && len == 4 + 2 + 6 + 16 && e[2..6] == [0x00, 0x0F, 0xAC, 0x09] {
            // the IGTK KDE: key id and IPN (6 bytes) little-endian, the key
            let mut ipn = [0u8; 8];
            ipn[..6].copy_from_slice(&e[8..14]);
            let mut key = [0u8; 16];
            key.copy_from_slice(&e[14..30]);
            igtk = Some(Igtk {
                id: u16::from_le_bytes([e[6], e[7]]),
                ipn: u64::from_le_bytes(ipn),
                key,
            });
        }
        d = &d[2 + len..];
    }
    (rsn, gtk, igtk)
}

#[cfg(test)]
mod tests;
