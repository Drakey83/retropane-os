//! The PCs the user allowed (docs/legacysync/device-link.md K3, the
//! pick A of 2026-12-25): each one's public key, name and permissions,
//! kept across resets in one small file sealed with a key only this
//! X51v has.
//!
//! The seal is HMAC-SHA256, not a signature: the X51v both writes and
//! checks the list, so nobody else needs a public key to check it with, and
//! the key is made from the device's secret *and* its own address. A file
//! edited, cut, or taken to another Axim doesn't open; every PC then pairs
//! again, and the caller tells the user ([`Refused`] is never an empty
//! list passed off as a good one).
//!
//! What it can't stop, said plainly: an older copy of the file, put back
//! whole, is genuine. Keeping the PC from writing the file is the store's
//! work (the drive's write guard on a card, the OS's own store in ROM).

use rp_crypto::{HmacSha256, ct_eq, hkdf};

use crate::noise::Key;

/// PCs kept (one more takes the place of the one unseen longest).
pub const MOST: usize = 8;
/// A PC's name's bytes.
pub const NAME: usize = 32;
/// One PC in the file: key, when last seen, permissions, name.
const EACH: usize = 32 + 4 + 1 + NAME;
const MAGIC: &[u8; 8] = b"RPPAIR1\0";
const BODY: usize = MAGIC.len() + 1 + MOST * EACH;
/// The file's length, always the same.
pub const FILE: usize = BODY + 32;

/// What a PC may do, each switched by the user on the X51v.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed(u8);

impl Allowed {
    /// Nothing but the session itself.
    pub const NOTHING: Self = Self(0);
    /// Install programs.
    pub const INSTALL: Self = Self(1);
    /// Read and write files.
    pub const FILES: Self = Self(2);
    /// Contacts, calendar, tasks and notes.
    pub const SYNC: Self = Self(4);
    /// Set the clock.
    pub const TIME: Self = Self(8);
    /// Back up and restore.
    pub const BACKUP: Self = Self(16);
    /// The PC's internet connection (never on unasked).
    pub const INTERNET: Self = Self(32);
    const ALL: u8 = 63;

    /// Both.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// This without `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Whether everything in `other` is allowed.
    #[must_use]
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// A PC the user allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partner {
    /// Its lasting public key, proven by the handshake.
    pub key: Key,
    /// When it last connected (seconds since 1970; 0: the date unknown).
    pub seen: u32,
    /// What it may do.
    pub allowed: Allowed,
    name: [u8; NAME],
}

impl Partner {
    /// A PC by the name it gave, cut to [`NAME`] bytes on a character's
    /// edge, its control characters left out (it is shown to the user).
    #[must_use]
    pub fn new(key: Key, name: &str, allowed: Allowed, seen: u32) -> Self {
        let (mut b, mut n) = ([0; NAME], 0);
        for c in name.chars().filter(|c| !c.is_control()) {
            let k = c.len_utf8();
            if n + k > NAME {
                break;
            }
            c.encode_utf8(&mut b[n..]);
            n += k;
        }
        Self {
            key,
            seen,
            allowed,
            name: b,
        }
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        let n = self.name.iter().position(|&c| c == 0).unwrap_or(NAME);
        core::str::from_utf8(&self.name[..n]).unwrap_or("")
    }
}

/// The key the list is sealed with.
pub struct SealKey(Key);

impl SealKey {
    /// From the device's own `secret` (ADR-0029's generator made it, once)
    /// and its Wi-Fi `address`, so the secret copied along with the list
    /// still opens nothing on another Axim.
    #[must_use]
    pub fn new(secret: &Key, address: &[u8; 6]) -> Self {
        let mut k = [0; 32];
        // (32 bytes are far inside HKDF's limit: never `false`)
        let _ = hkdf::expand(
            &hkdf::extract(b"RetroPane partners", secret),
            &[b"seal 1", address],
            &mut k,
        );
        Self(k)
    }
}

impl Drop for SealKey {
    fn drop(&mut self) {
        self.0.fill(0);
        core::hint::black_box(&self.0);
    }
}

/// The file isn't this X51v's list as it wrote it: every PC pairs again,
/// and the user is told why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// The PCs allowed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Partners {
    list: [Option<Partner>; MOST],
}

impl Partners {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { list: [None; MOST] }
    }

    /// Each PC, for Settings.
    pub fn iter(&self) -> impl Iterator<Item = &Partner> {
        self.list.iter().flatten()
    }

    /// The PC with `key`, if it is allowed.
    #[must_use]
    pub fn get(&self, key: &Key) -> Option<&Partner> {
        self.iter().find(|p| p.key == *key)
    }

    /// The same, to change its permissions or when it was seen.
    pub fn get_mut(&mut self, key: &Key) -> Option<&mut Partner> {
        self.list.iter_mut().flatten().find(|p| p.key == *key)
    }

    /// The user tapped Allow for `p`: kept in its old entry, a free one,
    /// or that of the PC unseen longest, which is returned to be named to
    /// the user.
    pub fn allow(&mut self, p: Partner) -> Option<Partner> {
        let same = |e: &Option<Partner>| e.is_some_and(|e| e.key == p.key);
        let at = self
            .list
            .iter()
            .position(same)
            .or_else(|| self.list.iter().position(Option::is_none));
        if let Some(k) = at {
            self.list[k] = Some(p);
            return None;
        }
        let old = self
            .list
            .iter_mut()
            .min_by_key(|e| e.map_or(0, |e| e.seen))?;
        old.replace(p)
    }

    /// The user tapped Remove: whether it was there.
    pub fn remove(&mut self, key: &Key) -> bool {
        let mut found = false;
        for e in &mut self.list {
            if e.is_some_and(|p| p.key == *key) {
                *e = None;
                found = true;
            }
        }
        found
    }

    /// The list as its file.
    #[must_use]
    pub fn seal(&self, key: &SealKey) -> [u8; FILE] {
        let mut f = [0; FILE];
        f[..8].copy_from_slice(MAGIC);
        let mut n = 0;
        for (p, e) in self.iter().zip(f[9..BODY].as_chunks_mut::<EACH>().0) {
            e[..32].copy_from_slice(&p.key);
            e[32..36].copy_from_slice(&p.seen.to_le_bytes());
            e[36] = p.allowed.0;
            e[37..].copy_from_slice(&p.name);
            n += 1;
        }
        f[8] = n;
        let tag = HmacSha256::mac(&key.0, &f[..BODY]);
        f[BODY..].copy_from_slice(&tag);
        f
    }

    /// A file read back; the seal is checked before a byte is believed.
    ///
    /// # Errors
    /// Not as this X51v wrote it.
    pub fn open(file: &[u8], key: &SealKey) -> Result<Self, Refused> {
        if file.len() != FILE {
            return Err(Refused);
        }
        let (body, tag) = file.split_at(BODY);
        if !ct_eq(&HmacSha256::mac(&key.0, body), tag) || &body[..8] != MAGIC {
            return Err(Refused);
        }
        let n = usize::from(body[8]);
        if n > MOST {
            return Err(Refused);
        }
        let mut s = Self::new();
        for (e, b) in s
            .list
            .iter_mut()
            .zip(body[9..].as_chunks::<EACH>().0)
            .take(n)
        {
            let mut p = Partner {
                key: [0; 32],
                seen: u32::from_le_bytes([b[32], b[33], b[34], b[35]]),
                allowed: Allowed(b[36] & Allowed::ALL),
                name: [0; NAME],
            };
            p.key.copy_from_slice(&b[..32]);
            p.name.copy_from_slice(&b[37..]);
            *e = Some(p);
        }
        Ok(s)
    }
}
