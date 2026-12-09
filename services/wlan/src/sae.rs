//! WPA3-Personal's SAE (IEEE 802.11-2020 12.4) on group 19 (P-256) with
//! hash-to-element (12.4.4.2.3): the password's element from the SWU map,
//! commit and confirm, the PMK and PMKID. No I/O (the caller sends and
//! receives the Authentication frames), no allocation; the random scalars
//! come from the caller (ADR-0029's generator on the device).
//!
//! Rule 0. hostapd and wpa_supplicant carry both derivations and, for
//! older networks, run hunting and pecking first; ours runs
//! hash-to-element (no loop, no choice on the password; Dragonblood's
//! timing and cache leaks have nothing to read) and checks every peer
//! value before use: the scalar in (1, r), the element on the curve and
//! not the identity, a commit equal to ours (a reflection) refused, the
//! shared point's identity refused.

use rp_crypto::p256::{self, Point};
use rp_crypto::{HmacSha256, ct_eq};

/// The group: 19 (NIST P-256).
pub const GROUP: u16 = 19;
/// Authentication algorithm 3: SAE.
pub const ALGORITHM: u16 = 3;
/// Status 126: SAE with hash-to-element (IEEE 802.11-2020 9.4.1.9).
pub const STATUS_H2E: u16 = 126;
/// A commit's body after the algorithm, sequence and status: the group,
/// the scalar, the element.
pub const COMMIT_LEN: usize = 2 + 32 + 64;
/// A confirm's body after them: the send-confirm counter and the confirm.
pub const CONFIRM_LEN: usize = 2 + 32;

/// Why a peer's message was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not group 19, or the wrong length.
    Malformed,
    /// The scalar not in (1, r).
    Scalar,
    /// The element off the curve or the identity.
    Element,
    /// The peer's commit is ours sent back.
    Reflected,
    /// The shared point was the identity.
    Shared,
    /// The confirm doesn't match (the wrong password, or tampering).
    Confirm,
}

/// HKDF-Expand with one info string into 48 bytes (RFC 5869).
fn expand48(prk: &[u8; 32], info: &[u8]) -> [u8; 48] {
    let mut out = [0u8; 48];
    let ok = rp_crypto::hkdf::expand(prk, &[info], &mut out);
    debug_assert!(ok);
    out
}

/// The password's element PT for a network (12.4.4.2.3): computed once
/// per SSID and password (and identifier) and kept; `pwd-seed` is
/// HKDF-Extract with the SSID as salt over the password and identifier.
#[must_use]
pub fn pt(ssid: &[u8], password: &[u8], identifier: Option<&[u8]>) -> Point {
    let mut h = HmacSha256::new(ssid);
    h.update(password);
    if let Some(id) = identifier {
        h.update(id);
    }
    let mut seed = h.finish();
    let mut u1 = expand48(&seed, b"SAE Hash to Element u1 P1");
    let mut u2 = expand48(&seed, b"SAE Hash to Element u2 P2");
    let p = Point::map_to_curve(&u1).add(&Point::map_to_curve(&u2));
    seed.fill(0);
    u1.fill(0);
    u2.fill(0);
    p
}

/// The password element for these two stations: `val` = H(0, the larger
/// address then the smaller), reduced to [1, r - 1], times PT.
#[must_use]
pub fn pwe(pt: &Point, a: &[u8; 6], b: &[u8; 6]) -> Point {
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    let mut h = HmacSha256::new(&[0u8; 32]);
    h.update(hi);
    h.update(lo);
    let val = p256::scalar_from_hash(&h.finish());
    pt.mul(&val)
}

/// Rounds of hunting and pecking, all always run.
pub const ROUNDS: u8 = 40;

/// The password element by hunting and pecking (12.4.4.2.2), for routers
/// that speak no hash-to-element: each round's seed is HMAC keyed by the
/// larger address then the smaller over the password, identifier and the
/// counter, its value the KDF of it labelled "SAE Hunting and Pecking"
/// over p; the first value below p on the curve wins, y's lowest bit the
/// seed's. Every one of the [`ROUNDS`] runs whatever is found and the
/// winner is kept by mask, so the time says nothing of the password.
/// `None` when no round lands (about once in 2^40).
#[must_use]
pub fn pwe_hunting(
    password: &[u8],
    identifier: Option<&[u8]>,
    a: &[u8; 6],
    b: &[u8; 6],
) -> Option<Point> {
    const PRIME: [u8; 32] = [
        0xff, 0xff, 0xff, 0xff, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    ];
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    let mut key = [0u8; 12];
    key[..6].copy_from_slice(hi);
    key[6..].copy_from_slice(lo);
    let mut found = 0u32;
    let mut pwe = Point::identity();
    for counter in 1..=ROUNDS {
        let mut h = HmacSha256::new(&key);
        h.update(password);
        if let Some(id) = identifier {
            h.update(id);
        }
        h.update(&[counter]);
        let mut seed = h.finish();
        let mut value = [0u8; 32];
        kdf(&seed, b"SAE Hunting and Pecking", &PRIME, &mut value);
        let (ok, p) = Point::lift_x(&value, seed[31] & 1);
        // the first that lands: taken only while nothing is found yet
        let take = ok & !found;
        pwe = Point::select(take, &p, &pwe);
        found |= ok;
        seed.fill(0);
        value.fill(0);
    }
    (found != 0).then_some(pwe)
}

/// 802.11's KDF-Hash-Length with SHA-256 (12.7.1.6.2): blocks of
/// HMAC(key, i || label || context || length in bits), i and the length
/// 16-bit little-endian.
fn kdf(key: &[u8; 32], label: &[u8], context: &[u8], out: &mut [u8]) {
    let bits = (out.len() * 8) as u16;
    for (i, chunk) in out.chunks_mut(32).enumerate() {
        let mut h = HmacSha256::new(key);
        h.update(&(i as u16 + 1).to_le_bytes());
        h.update(label);
        h.update(context);
        h.update(&bits.to_le_bytes());
        let block = h.finish();
        chunk.copy_from_slice(&block[..chunk.len()]);
    }
}

/// An element as the frames carry it: x then y, 32 bytes each.
fn element_bytes(p: &Point) -> Option<[u8; 64]> {
    let (x, y) = p.to_affine()?;
    let mut b = [0u8; 64];
    b[..32].copy_from_slice(&x);
    b[32..].copy_from_slice(&y);
    Some(b)
}

/// The keys an exchange agrees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    /// The key that confirms.
    pub kck: [u8; 32],
    /// The pairwise master key, for the 4-way handshake.
    pub pmk: [u8; 32],
    /// Its identifier (the scalars' sum's first 16 bytes).
    pub pmkid: [u8; 16],
}

/// One side's commit, kept until the peer's arrives.
pub struct Commit {
    pwe: Point,
    rand: [u8; 32],
    scalar: [u8; 32],
    element: [u8; 64],
}

impl Drop for Commit {
    fn drop(&mut self) {
        self.rand.fill(0);
    }
}

impl Commit {
    /// From the password element and two random scalars in [1, r - 1]
    /// (`None` if either is out of range or the commit scalar would be 0
    /// or 1: the caller draws again).
    #[must_use]
    pub fn new(pwe: &Point, rand: &[u8; 32], mask: &[u8; 32]) -> Option<Self> {
        if !p256::scalar_ok(rand) || !p256::scalar_ok(mask) {
            return None;
        }
        let scalar = p256::scalar_add(rand, mask);
        if !scalar_above_one(&scalar) {
            return None;
        }
        let element = element_bytes(&pwe.mul(mask).neg())?;
        Some(Self {
            pwe: *pwe,
            rand: *rand,
            scalar,
            element,
        })
    }

    /// The commit's body after algorithm, sequence and status: the group
    /// (little-endian), the scalar, the element.
    #[must_use]
    pub fn body(&self) -> [u8; COMMIT_LEN] {
        let mut b = [0u8; COMMIT_LEN];
        b[..2].copy_from_slice(&GROUP.to_le_bytes());
        b[2..34].copy_from_slice(&self.scalar);
        b[34..].copy_from_slice(&self.element);
        b
    }

    /// The peer's commit body: checked, then the shared secret and keys.
    pub fn process(&self, peer: &[u8]) -> Result<Exchange, Refused> {
        let peer: &[u8; COMMIT_LEN] = peer.try_into().map_err(|_| Refused::Malformed)?;
        if u16::from_le_bytes([peer[0], peer[1]]) != GROUP {
            return Err(Refused::Malformed);
        }
        let mut ps = [0u8; 32];
        ps.copy_from_slice(&peer[2..34]);
        let mut pe = [0u8; 64];
        pe.copy_from_slice(&peer[34..]);
        if !scalar_above_one(&ps) {
            return Err(Refused::Scalar);
        }
        if ps == self.scalar && pe == self.element {
            return Err(Refused::Reflected);
        }
        let x: &[u8; 32] = pe[..32].try_into().map_err(|_| Refused::Malformed)?;
        let y: &[u8; 32] = pe[32..].try_into().map_err(|_| Refused::Malformed)?;
        let pel = Point::from_affine(x, y).ok_or(Refused::Element)?;
        // K = rand (peer-scalar PWE + peer-element)
        let shared = self.pwe.mul(&ps).add(&pel).mul(&self.rand);
        let mut k = p256::x_of(&shared).ok_or(Refused::Shared)?;
        let mut keyseed = HmacSha256::mac(&[0u8; 32], &k);
        k.fill(0);
        let context = p256::scalar_add(&self.scalar, &ps);
        let mut out = [0u8; 64];
        kdf(&keyseed, b"SAE KCK and PMK", &context, &mut out);
        keyseed.fill(0);
        let mut keys = Keys {
            kck: [0; 32],
            pmk: [0; 32],
            pmkid: [0; 16],
        };
        keys.kck.copy_from_slice(&out[..32]);
        keys.pmk.copy_from_slice(&out[32..]);
        keys.pmkid.copy_from_slice(&context[..16]);
        out.fill(0);
        Ok(Exchange {
            keys,
            own: (self.scalar, self.element),
            peer: (ps, pe),
        })
    }
}

/// `k` in (1, r): a valid scalar and not 1.
fn scalar_above_one(k: &[u8; 32]) -> bool {
    let mut one = [0u8; 32];
    one[31] = 1;
    p256::scalar_ok(k) && !ct_eq(k, &one)
}

/// Both commits exchanged: the keys, and the values the confirms cover.
pub struct Exchange {
    keys: Keys,
    own: ([u8; 32], [u8; 64]),
    peer: ([u8; 32], [u8; 64]),
}

impl Drop for Exchange {
    fn drop(&mut self) {
        self.keys.kck.fill(0);
        self.keys.pmk.fill(0);
    }
}

impl Exchange {
    fn cn(
        &self,
        send_confirm: u16,
        first: &([u8; 32], [u8; 64]),
        second: &([u8; 32], [u8; 64]),
    ) -> [u8; 32] {
        let mut h = HmacSha256::new(&self.keys.kck);
        h.update(&send_confirm.to_le_bytes());
        h.update(&first.0);
        h.update(&first.1);
        h.update(&second.0);
        h.update(&second.1);
        h.finish()
    }

    /// Our confirm body for `send_confirm` (the counter, then the confirm
    /// over our commit and then the peer's).
    #[must_use]
    pub fn confirm(&self, send_confirm: u16) -> [u8; CONFIRM_LEN] {
        let mut b = [0u8; CONFIRM_LEN];
        b[..2].copy_from_slice(&send_confirm.to_le_bytes());
        b[2..].copy_from_slice(&self.cn(send_confirm, &self.own, &self.peer));
        b
    }

    /// The peer's confirm body checked (constant time); the keys if it
    /// matches.
    pub fn accept(&self, peer: &[u8]) -> Result<Keys, Refused> {
        let peer: &[u8; CONFIRM_LEN] = peer.try_into().map_err(|_| Refused::Malformed)?;
        let sc = u16::from_le_bytes([peer[0], peer[1]]);
        let want = self.cn(sc, &self.peer, &self.own);
        if ct_eq(&want, &peer[2..]) {
            Ok(self.keys.clone())
        } else {
            Err(Refused::Confirm)
        }
    }
}

#[cfg(test)]
mod tests;
