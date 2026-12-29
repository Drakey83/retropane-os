//! The bond store (ADR-0033 R6): the devices paired with this radio, each
//! with its link key, its kind and (for a controller) its report
//! descriptor, kept between boots as one sealed file. The file is
//! ChaCha20-Poly1305 under the device's own key (ADR-0029's random
//! numbers, made once), a fresh random nonce every time it is written, the
//! header bound in as associated data: a file changed by anything but this
//! code (a damaged card, a hand edit, an attacker's swap) fails its tag
//! and is refused whole, never half read.
//!
//! Rule 0. Windows Mobile's Widcomm keeps link keys in the registry in the
//! clear (the v0.5 package's `platform.reg` carries them,
//! docs/hw/bluetooth.md); Linux's BlueZ keeps them in plain files under
//! `/var/lib/bluetooth`, guarded only by file permissions. Ours are
//! sealed, so a card read on a PC gives nothing, and a bond carries the
//! controller's layout so a reconnecting controller works at once with no
//! SDP query (BlueZ queries SDP again on every connection).

use crate::Addr;
use crate::conn::Bonds;

/// The most devices kept (the radio holds at most three links; one spare
/// so a fourth can be paired without first forgetting one).
pub const MAX: usize = 4;
/// The longest report descriptor kept whole. A longer one keeps its first
/// [`DESC_MAX`] bytes: a PS4 controller's is 356 (docs/hw/bluetooth.md),
/// its report 1 (sticks, buttons, hat, triggers) in the first hundred, its
/// vendor reports after (R945: until 2026-12-21 a longer one kept
/// nothing, and a reconnected controller's buttons were read as keys).
pub const DESC_MAX: usize = 256;
/// The file's first bytes and version.
/// Version 3 (R670) keeps a controller's vendor and product IDs (its
/// Device ID record), so a reconnect finds its map in the controller list
/// with no SDP. A version 2 file (R667: each device's name) still opens,
/// its devices' IDs unknown, and is written as version 3 at the next
/// save: no device has to be paired again. A version 1 file is another
/// store's (refused whole, the radio left off until a pairing makes a new
/// one).
///
/// Version 4 (ADR-0033, M2) keeps each headset's music level: the bitpool
/// it played steadily and its run of clean plays, so the next song starts
/// at that headset's own best (a version 2 or 3 file opens with none
/// learned, and is written as version 4 at the next save).
///
/// Version 5 keeps the services turned off on each device ([`BUTTONS_OFF`]:
/// a headset's buttons left alone by the player); a version 2, 3 or 4 file
/// opens with every service on, and is written as version 5.
///
/// Version 6 (R866, 2026-12-18: the headset's music) keeps a second level
/// for music played while Wi-Fi is on the air: one level for both had the
/// busy air's failures pull the quiet air's level to the floor for good
/// (today-0174/0175: bitpool 19 every play). A version 2-5 file opens
/// with none learned for the busy air, and is written as version 6.
pub const MAGIC: &[u8; 8] = b"RPBOND6\0";
/// Version 5's first bytes.
const MAGIC_V5: &[u8; 8] = b"RPBOND5\0";
/// Version 4's first bytes.
const MAGIC_V4: &[u8; 8] = b"RPBOND4\0";
/// Version 3's first bytes.
const MAGIC_V3: &[u8; 8] = b"RPBOND3\0";
/// Version 2's first bytes.
const MAGIC_V2: &[u8; 8] = b"RPBOND2\0";
/// The longest name kept (UTF-8, cut at a character's start).
pub const NAME: usize = 32;
/// The device key's length (ChaCha20's).
pub const KEY: usize = 32;
/// The nonce's length.
pub const NONCE: usize = 12;
/// The authentication tag's length.
pub const TAG: usize = 16;

/// One record's length in the sealed body: address, link key, kind,
/// descriptor length, descriptor, name length, name, then (version 3)
/// vendor and product IDs.
const RECORD: usize = RECORD_V5 + 2;
const RECORD_V5: usize = RECORD_V4 + 1;
const RECORD_V4: usize = RECORD_V3 + 2;
const RECORD_V3: usize = RECORD_V2 + 4;
const RECORD_V2: usize = 6 + 16 + 1 + 2 + DESC_MAX + 1 + NAME;
/// Where a record's name starts.
const NAME_AT: usize = 25 + DESC_MAX;
/// The sealed body's length: a used mask, then the records.
const BODY: usize = 1 + MAX * RECORD;
const BODY_V2: usize = 1 + MAX * RECORD_V2;
const BODY_V3: usize = 1 + MAX * RECORD_V3;
const BODY_V4: usize = 1 + MAX * RECORD_V4;
const BODY_V5: usize = 1 + MAX * RECORD_V5;
/// The whole file's length.
pub const FILE: usize = MAGIC.len() + NONCE + BODY + TAG;
/// A version 2 file's length.
const FILE_V2: usize = MAGIC.len() + NONCE + BODY_V2 + TAG;
/// A version 3 file's length.
const FILE_V3: usize = MAGIC.len() + NONCE + BODY_V3 + TAG;
/// A version 4 file's length.
const FILE_V4: usize = MAGIC.len() + NONCE + BODY_V4 + TAG;
/// A version 5 file's length.
const FILE_V5: usize = MAGIC.len() + NONCE + BODY_V5 + TAG;

/// A service turned off on a device (Wireless's switch under it): a
/// headset's buttons (play, pause, next, previous) left alone by the
/// player.
pub const BUTTONS_OFF: u8 = 1;
/// Every service bit known: another set is a file this code didn't write.
const OFF_KNOWN: u8 = BUTTONS_OFF;

/// What a bond is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A keyboard.
    Keyboard,
    /// A mouse.
    Mouse,
    /// A game controller.
    Controller,
    /// A headset, headphones or a speaker.
    Audio,
    /// A phone or a computer: files sent and browsed over OBEX (R677).
    Peer,
}

impl Kind {
    /// The kind a Class of Device names, if this X51v has a profile for
    /// it: major class 5 (peripheral) with the keyboard bit a keyboard,
    /// the pointer bit alone a mouse, a joystick or gamepad minor class a
    /// controller (a PS4 controller says `0x002508`); major class 4 (audio)
    /// a headset; major class 1 (computer) or 2 (phone) a peer for files.
    #[must_use]
    pub const fn of_class(class: u32) -> Option<Self> {
        match ((class >> 8) & 0x1F, (class >> 6) & 3, (class >> 2) & 0xF) {
            (5, 1 | 3, _) => Some(Self::Keyboard),
            (5, 2, _) => Some(Self::Mouse),
            (5, 0, 1 | 2) => Some(Self::Controller),
            (4, _, _) => Some(Self::Audio),
            (1 | 2, _, _) => Some(Self::Peer),
            _ => None,
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Keyboard => 1,
            Self::Mouse => 2,
            Self::Controller => 3,
            Self::Audio => 4,
            Self::Peer => 5,
        }
    }

    const fn from_code(c: u8) -> Option<Self> {
        match c {
            1 => Some(Self::Keyboard),
            2 => Some(Self::Mouse),
            3 => Some(Self::Controller),
            4 => Some(Self::Audio),
            5 => Some(Self::Peer),
            _ => None,
        }
    }
}

/// One paired device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bond {
    /// Its address.
    pub addr: Addr,
    /// The link key pairing made.
    pub key: [u8; 16],
    /// What it is.
    pub kind: Kind,
    /// Its report descriptor's length (0: none kept, the boot protocol).
    pub desc_len: u16,
    /// Its report descriptor.
    pub desc: [u8; DESC_MAX],
    /// Its name's length.
    pub name_len: u8,
    /// Its name (what its inquiry answered).
    pub name: [u8; NAME],
    /// Its Device ID's vendor and product (a controller's: the
    /// controller list's key), once read.
    pub ids: Option<(u16, u16)>,
    /// Its music level as learned (`rp_bt::a2dp`'s per-headset level):
    /// the bitpool it played steadily (0: none learned yet) and how many
    /// plays in a row ran clean at it.
    pub level: (u8, u8),
    /// The same, for music played while Wi-Fi is on the air (version 6).
    pub level_busy: (u8, u8),
    /// Its services turned off ([`BUTTONS_OFF`]; 0: all on).
    pub off: u8,
}

impl Bond {
    /// A bond with no descriptor kept.
    #[must_use]
    pub const fn new(addr: Addr, key: [u8; 16], kind: Kind) -> Self {
        Self {
            addr,
            key,
            kind,
            desc_len: 0,
            desc: [0; DESC_MAX],
            name_len: 0,
            name: [0; NAME],
            ids: None,
            level: (0, 0),
            level_busy: (0, 0),
            off: 0,
        }
    }

    /// Its descriptor, if one is kept.
    #[must_use]
    pub fn descriptor(&self) -> &[u8] {
        &self.desc[..usize::from(self.desc_len).min(DESC_MAX)]
    }

    /// Its name (empty when none was kept).
    #[must_use]
    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len).min(NAME)]
    }

    /// Keeps `n` as its name, cut to [`NAME`] bytes at a character's start.
    pub fn set_name(&mut self, n: &[u8]) {
        let mut len = n.len().min(NAME);
        while len > 0 && len < n.len() && n[len] & 0xC0 == 0x80 {
            len -= 1;
        }
        self.name = [0; NAME];
        self.name[..len].copy_from_slice(&n[..len]);
        self.name_len = len as u8;
    }

    /// Keeps `d` as its descriptor; `false` if it was longer than
    /// [`DESC_MAX`] and only its first [`DESC_MAX`] bytes are kept.
    pub fn set_descriptor(&mut self, d: &[u8]) -> bool {
        let whole = d.len() <= DESC_MAX;
        let d = &d[..d.len().min(DESC_MAX)];
        self.desc[..d.len()].copy_from_slice(d);
        self.desc[d.len()..].fill(0);
        self.desc_len = d.len() as u16;
        whole
    }
}

/// Why a file was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not this store's length or first bytes (another file, another
    /// version).
    NotOurs,
    /// Its tag doesn't match: changed, damaged, or sealed with another
    /// device's key.
    NotGenuine,
    /// Genuine but its contents break the store's own rules (a kind or
    /// length out of range): refused, not trusted.
    Malformed,
}

/// The paired devices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Store {
    bonds: [Option<Bond>; MAX],
    /// Bumped by every change, so a caller knows to write the file.
    changes: u32,
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl Store {
    /// No devices.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bonds: [None; MAX],
            changes: 0,
        }
    }

    /// The devices kept.
    pub fn iter(&self) -> impl Iterator<Item = &Bond> {
        self.bonds.iter().flatten()
    }

    /// Each kept device with its slot: a number that stays the device's
    /// while it is kept (R754: numbered by their place in the list, a
    /// forget or a new pairing renumbered every device after it, and the
    /// Wireless app's rows connected or forgot the wrong one).
    pub fn slots(&self) -> impl Iterator<Item = (usize, &Bond)> {
        self.bonds
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.as_ref().map(|b| (i, b)))
    }

    /// The device kept in slot `i`, if one is.
    #[must_use]
    pub fn at(&self, i: usize) -> Option<&Bond> {
        self.bonds.get(i)?.as_ref()
    }

    /// The device with address `a`.
    #[must_use]
    pub fn get(&self, a: &Addr) -> Option<&Bond> {
        self.iter().find(|b| b.addr == *a)
    }

    /// Whether nothing is kept (ADR-0033 R7: the radio stays off).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bonds.iter().all(Option::is_none)
    }

    /// How many changes since it was made or opened.
    #[must_use]
    pub const fn changes(&self) -> u32 {
        self.changes
    }

    /// Keeps `b`, in place of a bond with its address, else in a free
    /// slot, else in place of the first one kept (the oldest).
    pub fn add(&mut self, b: Bond) {
        let i = self
            .bonds
            .iter()
            .position(|s| s.is_some_and(|s| s.addr == b.addr))
            .or_else(|| self.bonds.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                self.bonds.rotate_left(1);
                MAX - 1
            });
        self.bonds[i] = Some(b);
        self.changes = self.changes.wrapping_add(1);
    }

    /// Forgets the device with address `a`; `true` if one was kept.
    pub fn remove(&mut self, a: &Addr) -> bool {
        let mut gone = false;
        for s in &mut self.bonds {
            if s.is_some_and(|b| b.addr == *a) {
                *s = None;
                gone = true;
            }
        }
        if gone {
            self.changes = self.changes.wrapping_add(1);
        }
        gone
    }

    /// The store sealed into `out` under `key` with `nonce` (fresh random
    /// bytes each time: never reuse one with the same key).
    #[inline(never)]
    pub fn seal(&self, key: &[u8; KEY], nonce: &[u8; NONCE], out: &mut [u8; FILE]) {
        let (head, rest) = out.split_at_mut(MAGIC.len() + NONCE);
        head[..MAGIC.len()].copy_from_slice(MAGIC);
        head[MAGIC.len()..].copy_from_slice(nonce);
        let (body, tag) = rest.split_at_mut(BODY);
        body.fill(0);
        for (i, s) in self.bonds.iter().enumerate() {
            let Some(b) = s else { continue };
            body[0] |= 1 << i;
            let r = &mut body[1 + i * RECORD..1 + (i + 1) * RECORD];
            r[..6].copy_from_slice(&b.addr);
            r[6..22].copy_from_slice(&b.key);
            r[22] = b.kind.code();
            r[23..25].copy_from_slice(&b.desc_len.to_le_bytes());
            r[25..NAME_AT].copy_from_slice(&b.desc);
            r[NAME_AT] = b.name_len;
            r[NAME_AT + 1..RECORD_V2].copy_from_slice(&b.name);
            // 0:0 for none (no maker has vendor ID 0)
            let (v, p) = b.ids.unwrap_or((0, 0));
            r[RECORD_V2..RECORD_V2 + 2].copy_from_slice(&v.to_le_bytes());
            r[RECORD_V2 + 2..RECORD_V3].copy_from_slice(&p.to_le_bytes());
            r[RECORD_V3] = b.level.0;
            r[RECORD_V3 + 1] = b.level.1;
            r[RECORD_V4] = b.off;
            r[RECORD_V5] = b.level_busy.0;
            r[RECORD_V5 + 1] = b.level_busy.1;
        }
        let t = rp_crypto::aead::seal(key, nonce, head, body);
        tag.copy_from_slice(&t);
    }

    /// The store from a sealed file, its tag checked under `key` before a
    /// byte of it is read.
    #[inline(never)]
    pub fn open(key: &[u8; KEY], file: &[u8]) -> Result<Self, Refused> {
        let mut f = [0u8; FILE];
        let Some(to) = f.get_mut(..file.len()) else {
            return Err(Refused::NotOurs);
        };
        to.copy_from_slice(file);
        let s = Self::open_in(key, &mut f[..file.len()]);
        f.fill(0);
        s
    }

    /// [`Store::open`] decrypting in `file` itself (its body left as
    /// plaintext, then wiped): no second copy on the stack (the record's
    /// name made the copy and the store a 4.2 KB frame, the stack rule).
    #[inline(never)]
    pub fn open_in(key: &[u8; KEY], file: &mut [u8]) -> Result<Self, Refused> {
        // the version by its first bytes, and its length must agree
        let record = match (file.get(..MAGIC.len()), file.len()) {
            (Some(m), FILE) if m == MAGIC => RECORD,
            (Some(m), FILE_V5) if m == MAGIC_V5 => RECORD_V5,
            (Some(m), FILE_V4) if m == MAGIC_V4 => RECORD_V4,
            (Some(m), FILE_V3) if m == MAGIC_V3 => RECORD_V3,
            (Some(m), FILE_V2) if m == MAGIC_V2 => RECORD_V2,
            _ => return Err(Refused::NotOurs),
        };
        let (head, rest) = file.split_at_mut(MAGIC.len() + NONCE);
        let mut nonce = [0u8; NONCE];
        nonce.copy_from_slice(&head[MAGIC.len()..]);
        let (body, tag_bytes) = rest.split_at_mut(1 + MAX * record);
        let mut tag = [0u8; TAG];
        tag.copy_from_slice(tag_bytes);
        if !rp_crypto::aead::open(key, &nonce, head, body, &tag) {
            return Err(Refused::NotGenuine);
        }
        let s = Self::read_body(body, record);
        body.fill(0);
        s
    }

    /// The records from a decrypted body of `record`-byte records.
    fn read_body(body: &[u8], record: usize) -> Result<Self, Refused> {
        let mut s = Self::new();
        if body[0] >> MAX != 0 {
            return Err(Refused::Malformed);
        }
        for i in 0..MAX {
            if body[0] & 1 << i == 0 {
                continue;
            }
            let r = &body[1 + i * record..1 + (i + 1) * record];
            let kind = Kind::from_code(r[22]).ok_or(Refused::Malformed)?;
            let desc_len = u16::from_le_bytes([r[23], r[24]]);
            if usize::from(desc_len) > DESC_MAX {
                return Err(Refused::Malformed);
            }
            let mut b = Bond::new([0; 6], [0; 16], kind);
            b.addr.copy_from_slice(&r[..6]);
            b.key.copy_from_slice(&r[6..22]);
            b.desc_len = desc_len;
            b.desc.copy_from_slice(&r[25..NAME_AT]);
            if usize::from(r[NAME_AT]) > NAME {
                return Err(Refused::Malformed);
            }
            b.name_len = r[NAME_AT];
            b.name.copy_from_slice(&r[NAME_AT + 1..RECORD_V2]);
            if let [v0, v1, p0, p1] = r[RECORD_V2..record.min(RECORD_V3)] {
                let (v, p) = (u16::from_le_bytes([v0, v1]), u16::from_le_bytes([p0, p1]));
                b.ids = (v != 0).then_some((v, p));
            }
            if record >= RECORD_V4 {
                b.level = (r[RECORD_V3], r[RECORD_V3 + 1]);
            }
            if record >= RECORD_V5 {
                if r[RECORD_V4] & !OFF_KNOWN != 0 {
                    return Err(Refused::Malformed);
                }
                b.off = r[RECORD_V4];
            }
            if record >= RECORD {
                b.level_busy = (r[RECORD_V5], r[RECORD_V5 + 1]);
            } else {
                // one level for both airs before version 6, learned mostly
                // with Wi-Fi on (today-0174/0175: 19 every play): the busy
                // air's from here; the quiet air's learned afresh from the
                // start (Claude's call: kept as the quiet one it held the
                // music at its floor for 18 clean plays)
                (b.level_busy, b.level) = (b.level, (0, 0));
            }
            s.bonds[i] = Some(b);
        }
        Ok(s)
    }
}

impl Bonds for Store {
    fn key(&self, a: &Addr) -> Option<[u8; 16]> {
        self.get(a).map(|b| b.key)
    }

    /// A pairing's new key: kept as a keyboard until the caller says what
    /// it is (`add` again with the kind and descriptor).
    fn keep(&mut self, a: &Addr, k: &[u8; 16]) {
        let kind = self.get(a).map_or(Kind::Keyboard, |b| b.kind);
        let mut b = self.get(a).copied().unwrap_or(Bond::new(*a, *k, kind));
        b.key = *k;
        self.add(b);
    }
}

/// Where the device key is kept (ADR-0029's random numbers, made once).
pub const KEY_PATH: &str = "RetroPane/bt/device.key";
/// Where the sealed store is kept.
pub const PATH: &str = "RetroPane/bt/bonds.bin";

/// Files for the store, as each image reaches its card (a test image
/// mounts it itself; the OS shares its own mount).
pub trait Keep {
    /// The file at `path` into `buf`: its length, or `None` if absent or
    /// longer than `buf`.
    fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize>;
    /// Replaces or creates the file; `false` if it couldn't.
    fn write(&mut self, path: &str, data: &[u8]) -> bool;
}

/// Fills its buffer with fresh random bytes (ADR-0029's generator).
pub type Fresh<'a> = &'a mut dyn FnMut(&mut [u8]);

/// The device key: read, or (with `fresh`, ADR-0029's random bytes) made
/// and written once. `None` with no key kept and none to make: then there
/// are no bonds either, and the radio stays off (R7). A key file of the
/// wrong length is never replaced (that would orphan every bond): `None`.
#[inline(never)]
pub fn device_key(keep: &mut dyn Keep, fresh: Option<Fresh<'_>>) -> Option<[u8; KEY]> {
    match read_key(keep) {
        Ok(k) => return Some(k),
        Err(true) => return None,
        Err(false) => {}
    }
    let mut k = [0u8; KEY];
    let fill = fresh?;
    fill(&mut k);
    if k == [0; KEY] || !keep.write(KEY_PATH, &k) {
        return None;
    }
    Some(k)
}

/// The device key read, never made: `None` with none kept or one of the
/// wrong length. A reader's call can't reach the card's write, so its
/// stack path stays shallow (R681's stack rule: the OS's Wi-Fi reads the
/// key on deep paths).
#[inline(never)]
pub fn device_key_read(keep: &mut dyn Keep) -> Option<[u8; KEY]> {
    read_key(keep).ok()
}

/// The key file read: `Err(true)` one of the wrong length, `Err(false)`
/// none.
fn read_key(keep: &mut dyn Keep) -> Result<[u8; KEY], bool> {
    let mut buf = [0u8; KEY + 1];
    match keep.read(KEY_PATH, &mut buf) {
        Some(KEY) => {
            let mut k = [0u8; KEY];
            k.copy_from_slice(&buf[..KEY]);
            Ok(k)
        }
        Some(_) => Err(true),
        None => Err(false),
    }
}

/// The store kept under `key`; an empty one if there's no file, and
/// `Err` (the file left alone, for the caller to report) if there's one
/// that is refused.
#[inline(never)]
pub fn load(keep: &mut dyn Keep, key: &[u8; KEY]) -> Result<Store, Refused> {
    let mut f = [0u8; FILE];
    load_in(keep, key, &mut f)
}

/// [`load`] reading into `room` (its first [`FILE`] bytes; the OS lends
/// its radio's scratch so the file is never on its stack), wiped after.
/// A `room` too small refuses as if the file weren't ours.
#[inline(never)]
pub fn load_in(keep: &mut dyn Keep, key: &[u8; KEY], room: &mut [u8]) -> Result<Store, Refused> {
    let Some(f) = room
        .get_mut(..FILE)
        .and_then(|r| <&mut [u8; FILE]>::try_from(r).ok())
    else {
        return Err(Refused::NotOurs);
    };
    let s = match keep.read(PATH, f) {
        None => Ok(Store::new()),
        // this version, or version 4, 3 or 2 (opened, written as 5 at the
        // next save: no device paired again)
        Some(n @ (FILE | FILE_V5 | FILE_V4 | FILE_V3 | FILE_V2)) => {
            Store::open_in(key, &mut f[..n])
        }
        Some(_) => Err(Refused::NotOurs),
    };
    f.fill(0);
    s
}

/// The store written under `key` with a fresh `nonce`.
#[inline(never)]
pub fn save(keep: &mut dyn Keep, store: &Store, key: &[u8; KEY], nonce: &[u8; NONCE]) -> bool {
    let mut f = [0u8; FILE];
    save_in(keep, store, key, nonce, &mut f)
}

/// [`save`] sealing into `room` (its first [`FILE`] bytes, as
/// [`load_in`]); `false` if `room` is too small.
#[inline(never)]
pub fn save_in(
    keep: &mut dyn Keep,
    store: &Store,
    key: &[u8; KEY],
    nonce: &[u8; NONCE],
    room: &mut [u8],
) -> bool {
    let Some(f) = room
        .get_mut(..FILE)
        .and_then(|r| <&mut [u8; FILE]>::try_from(r).ok())
    else {
        return false;
    };
    store.seal(key, nonce, f);
    keep.write(PATH, f)
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: [u8; KEY] = [7; KEY];
    /// The seal of `what_kit_20_paired_is_still_paired`'s file.
    const KIT_20: [u8; TAG] = [
        89, 185, 187, 6, 193, 189, 55, 167, 187, 196, 20, 142, 114, 138, 52, 243,
    ];

    #[test]
    fn a_phone_or_pc_is_a_peer_kept_as_code_5_and_files_wait_for_the_dongle() {
        // a phone (major 2, smartphone) and a laptop (major 1)
        assert_eq!(Kind::of_class(0x5A_020C), Some(Kind::Peer));
        assert_eq!(Kind::of_class(0x10_010C), Some(Kind::Peer));
        assert_eq!(Kind::from_code(Kind::Peer.code()), Some(Kind::Peer));
        assert_eq!(Kind::Peer.code(), 5);
        // ADR-0033 P3: not on the built-in radio's PIN pairing
        use crate::allow::{Transport, files_allowed};
        assert!(!files_allowed(Transport::BuiltIn));
        assert!(files_allowed(Transport::Dongle));
    }
    const N: [u8; NONCE] = [9; NONCE];

    fn pad() -> Bond {
        let mut b = Bond::new([1, 2, 3, 4, 5, 6], [0xAA; 16], Kind::Controller);
        assert!(b.set_descriptor(&[0x05, 0x01, 0x09, 0x05]));
        b
    }

    /// R754: a device's slot is its number in the Wireless app; forgetting
    /// one leaves the others' numbers as they were.
    #[test]
    fn a_forget_leaves_every_other_device_its_slot() {
        let mut s = Store::new();
        for a in 1..=3u8 {
            s.add(Bond::new([a; 6], [0x33; 16], Kind::Audio));
        }
        let before: std::vec::Vec<(usize, Addr)> = s.slots().map(|(i, b)| (i, b.addr)).collect();
        assert!(s.remove(&[1; 6]));
        let after: std::vec::Vec<(usize, Addr)> = s.slots().map(|(i, b)| (i, b.addr)).collect();
        assert_eq!(after, before[1..].to_vec());
        assert!(s.at(before[0].0).is_none());
        assert_eq!(s.at(before[2].0).map(|b| b.addr), Some([3; 6]));
    }

    /// A headset's learned level kept through a seal and an open; a
    /// version 3 store (before levels) opens with none learned, its IDs
    /// whole, and is written as version 4.
    #[test]
    fn levels_are_kept_and_a_version_3_store_opens_without_one() {
        let mut s = Store::new();
        let mut h = Bond::new([4; 6], [0x33; 16], Kind::Audio);
        h.ids = Some((0x1234, 0x0042));
        h.level = (35, 3);
        s.add(h);
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        assert_eq!(
            Store::open(&K, &f).unwrap().get(&[4; 6]).unwrap().level,
            (35, 3)
        );
        // version 3's body: each record cut to v3's
        let mut body = [0u8; BODY_V3];
        {
            let mut plain = f;
            let tag: [u8; TAG] = f[FILE - TAG..].try_into().unwrap();
            let (head, rest) = plain.split_at_mut(MAGIC.len() + NONCE);
            let (b4, _) = rest.split_at_mut(BODY);
            assert!(rp_crypto::aead::open(&K, &N, head, b4, &tag));
            body[0] = b4[0];
            for i in 0..MAX {
                body[1 + i * RECORD_V3..1 + (i + 1) * RECORD_V3]
                    .copy_from_slice(&b4[1 + i * RECORD..1 + i * RECORD + RECORD_V3]);
            }
        }
        let mut v3 = [0u8; FILE_V3];
        v3[..8].copy_from_slice(MAGIC_V3);
        v3[8..8 + NONCE].copy_from_slice(&N);
        {
            let (head, rest) = v3.split_at_mut(MAGIC.len() + NONCE);
            let (b3, tag) = rest.split_at_mut(BODY_V3);
            b3.copy_from_slice(&body);
            tag.copy_from_slice(&rp_crypto::aead::seal(&K, &N, head, b3));
        }
        let back = Store::open(&K, &v3).unwrap();
        let b = back.get(&[4; 6]).unwrap();
        assert_eq!((b.ids, b.level), (Some((0x1234, 0x0042)), (0, 0)));
        // version 3's magic on version 4's length isn't ours
        let mut wrong = f;
        wrong[..8].copy_from_slice(MAGIC_V3);
        assert_eq!(Store::open(&K, &wrong), Err(Refused::NotOurs));
    }

    /// A headset's services kept through a seal and an open; a version 4
    /// store (before them) opens with every service on and its level
    /// whole; a service bit this code doesn't know is refused.
    #[test]
    fn services_are_kept_and_a_version_4_store_opens_with_all_on() {
        let mut s = Store::new();
        let mut h = Bond::new([4; 6], [0x33; 16], Kind::Audio);
        h.level = (35, 3);
        h.off = BUTTONS_OFF;
        s.add(h);
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let b = *Store::open(&K, &f).unwrap().get(&[4; 6]).unwrap();
        assert_eq!((b.off, b.level), (BUTTONS_OFF, (35, 3)));
        // the body opened, cut to version 4's records, or a bit set
        let reseal = |magic: &[u8; 8], record: usize, bad: bool| {
            let mut plain = f;
            let tag: [u8; TAG] = f[FILE - TAG..].try_into().unwrap();
            let (head, rest) = plain.split_at_mut(MAGIC.len() + NONCE);
            let (b5, _) = rest.split_at_mut(BODY);
            assert!(rp_crypto::aead::open(&K, &N, head, b5, &tag));
            let body_len = 1 + MAX * record;
            let mut out = std::vec![0u8; MAGIC.len() + NONCE + body_len + TAG];
            out[..8].copy_from_slice(magic);
            out[8..8 + NONCE].copy_from_slice(&N);
            let (h2, rest2) = out.split_at_mut(MAGIC.len() + NONCE);
            let (body, t2) = rest2.split_at_mut(body_len);
            body[0] = b5[0];
            for i in 0..MAX {
                body[1 + i * record..1 + (i + 1) * record]
                    .copy_from_slice(&b5[1 + i * RECORD..1 + i * RECORD + record]);
            }
            if bad {
                body[1 + RECORD_V4] |= 0x80;
            }
            t2.copy_from_slice(&rp_crypto::aead::seal(&K, &N, h2, body));
            out
        };
        let v4 = reseal(MAGIC_V4, RECORD_V4, false);
        let b = *Store::open(&K, &v4).unwrap().get(&[4; 6]).unwrap();
        // (its one level the busy air's from version 6)
        assert_eq!((b.off, b.level_busy), (0, (35, 3)), "every service on");
        // read from the card as the OS does: the version 4 file opens, no
        // headset paired again, and is written back as version 5
        let mut m = Mem::default();
        assert!(m.write(PATH, &v4));
        let back = load(&mut m, &K).unwrap();
        assert_eq!(back.get(&[4; 6]).unwrap().level_busy, (35, 3));
        assert!(save(&mut m, &back, &K, &N));
        let mut again = [0u8; FILE + 8];
        assert_eq!(m.read(PATH, &mut again), Some(FILE));
        assert_eq!(&again[..8], MAGIC);
        assert_eq!(
            Store::open(&K, &reseal(MAGIC, RECORD, true)),
            Err(Refused::Malformed)
        );
        // version 4's magic on version 5's length isn't ours
        let mut wrong = f;
        wrong[..8].copy_from_slice(MAGIC_V4);
        assert_eq!(Store::open(&K, &wrong), Err(Refused::NotOurs));
    }

    /// R866: the busy air's level kept beside the quiet air's through a
    /// seal and an open; the version 5 file opens with its level and
    /// services whole and none learned for the busy air, and is written
    /// back as version 6.
    #[test]
    fn the_busy_airs_level_is_kept_and_a_version_5_store_opens_without_it() {
        let mut s = Store::new();
        let mut h = Bond::new([4; 6], [0x33; 16], Kind::Audio);
        (h.level, h.level_busy, h.off) = ((35, 3), (24, 1), BUTTONS_OFF);
        s.add(h);
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let b = *Store::open(&K, &f).unwrap().get(&[4; 6]).unwrap();
        assert_eq!(
            (b.level, b.level_busy, b.off),
            ((35, 3), (24, 1), BUTTONS_OFF)
        );
        // the same body cut to version 5's records, sealed as version 5
        let mut plain = f;
        let tag: [u8; TAG] = f[FILE - TAG..].try_into().unwrap();
        let (head, rest) = plain.split_at_mut(MAGIC.len() + NONCE);
        let (b6, _) = rest.split_at_mut(BODY);
        assert!(rp_crypto::aead::open(&K, &N, head, b6, &tag));
        let mut v5 = [0u8; FILE_V5];
        v5[..8].copy_from_slice(MAGIC_V5);
        v5[8..8 + NONCE].copy_from_slice(&N);
        let (h2, rest2) = v5.split_at_mut(MAGIC.len() + NONCE);
        let (body, t2) = rest2.split_at_mut(BODY_V5);
        body[0] = b6[0];
        for i in 0..MAX {
            body[1 + i * RECORD_V5..1 + (i + 1) * RECORD_V5]
                .copy_from_slice(&b6[1 + i * RECORD..1 + i * RECORD + RECORD_V5]);
        }
        t2.copy_from_slice(&rp_crypto::aead::seal(&K, &N, h2, body));
        let mut m = Mem::default();
        assert!(m.write(PATH, &v5));
        let back = load(&mut m, &K).unwrap();
        let b = *back.get(&[4; 6]).unwrap();
        assert_eq!(
            (b.level, b.level_busy, b.off),
            ((0, 0), (35, 3), BUTTONS_OFF)
        );
        assert!(save(&mut m, &back, &K, &N));
        let mut again = [0u8; FILE + 8];
        assert_eq!(m.read(PATH, &mut again), Some(FILE));
        assert_eq!(&again[..8], MAGIC);
    }

    #[test]
    fn names_are_kept_and_cut_at_a_character() {
        let mut b = pad();
        b.set_name("Wireless Controller".as_bytes());
        let mut s = Store::new();
        s.add(b);
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let back = Store::open(&K, &f).unwrap();
        assert_eq!(
            back.get(&[1, 2, 3, 4, 5, 6]).unwrap().name(),
            b"Wireless Controller"
        );
        // 31 ASCII bytes then a two-byte character: the character dropped
        // whole, never half
        let mut long = [b'a'; 31].to_vec();
        long.extend_from_slice("é".as_bytes());
        b.set_name(&long);
        assert_eq!(b.name(), &[b'a'; 31]);
        assert!(core::str::from_utf8(b.name()).is_ok());
    }

    /// A version 2 store (R667's, before IDs) as it was written, opened:
    /// its bonds whole, no IDs; saved again as version 3 with an ID added,
    /// read back with it. Its tag still guards it (a byte changed is
    /// refused), and a version's magic on the other's length isn't ours.
    #[test]
    fn a_version_2_store_opens_and_is_written_as_version_3() {
        let mut s = Store::new();
        let mut p = pad();
        p.ids = Some((0x054C, 0x09CC));
        s.add(p);
        s.add(Bond::new([9; 6], [0x55; 16], Kind::Keyboard));
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        // version 2's body: the v3 body decrypted, each record cut to v2's
        let mut body = [0u8; BODY_V2];
        {
            let mut plain = f;
            let tag: [u8; TAG] = f[FILE - TAG..].try_into().unwrap();
            let (head, rest) = plain.split_at_mut(MAGIC.len() + NONCE);
            let (b3, _) = rest.split_at_mut(BODY);
            assert!(rp_crypto::aead::open(&K, &N, head, b3, &tag));
            body[0] = b3[0];
            for i in 0..MAX {
                body[1 + i * RECORD_V2..1 + (i + 1) * RECORD_V2]
                    .copy_from_slice(&b3[1 + i * RECORD..1 + i * RECORD + RECORD_V2]);
            }
        }
        let mut v2 = [0u8; FILE_V2];
        v2[..8].copy_from_slice(MAGIC_V2);
        v2[8..8 + NONCE].copy_from_slice(&N);
        {
            let (head, rest) = v2.split_at_mut(MAGIC.len() + NONCE);
            let (b2, tag) = rest.split_at_mut(BODY_V2);
            b2.copy_from_slice(&body);
            tag.copy_from_slice(&rp_crypto::aead::seal(&K, &N, head, b2));
        }
        let back = Store::open(&K, &v2).unwrap();
        let mut want = s;
        if let Some(b) = want.bonds[0].as_mut() {
            b.ids = None;
        }
        assert_eq!(back.bonds, want.bonds);
        // written again: version 3, the ID kept
        let mut again = back;
        if let Some(b) = again.bonds[0].as_mut() {
            b.ids = Some((0x054C, 0x09CC));
        }
        again.seal(&K, &N, &mut f);
        assert_eq!(&f[..8], MAGIC);
        assert_eq!(Store::open(&K, &f).unwrap().bonds, s.bonds);
        let mut bad = v2;
        bad[40] ^= 1;
        assert_eq!(Store::open(&K, &bad), Err(Refused::NotGenuine));
        let mut mixed = f;
        mixed[..8].copy_from_slice(MAGIC_V2);
        assert_eq!(Store::open(&K, &mixed), Err(Refused::NotOurs));
        let mut mixed = v2;
        mixed[..8].copy_from_slice(MAGIC);
        assert_eq!(Store::open(&K, &mixed), Err(Refused::NotOurs));
    }

    #[test]
    fn a_version_1_file_or_a_long_name_is_refused() {
        let mut s = Store::new();
        s.add(pad());
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let mut old = f;
        old[..8].copy_from_slice(b"RPBOND1\0");
        assert_eq!(Store::open(&K, &old), Err(Refused::NotOurs));
        // a genuine file whose name length breaks the rule
        let mut bad = s;
        if let Some(b) = bad.bonds[0].as_mut() {
            b.name_len = NAME as u8 + 1;
        }
        bad.seal(&K, &N, &mut f);
        assert_eq!(Store::open(&K, &f), Err(Refused::Malformed));
    }

    #[test]
    fn a_sealed_store_opens_as_it_was() {
        let mut s = Store::new();
        s.add(pad());
        s.add(Bond::new([9; 6], [0x55; 16], Kind::Keyboard));
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let back = Store::open(&K, &f).unwrap();
        assert_eq!(
            back.get(&[1, 2, 3, 4, 5, 6]).unwrap().descriptor(),
            &[0x05, 0x01, 0x09, 0x05]
        );
        assert_eq!(back.key(&[9; 6]), Some([0x55; 16]));
        assert_eq!(back.iter().count(), 2);
    }

    /// A store as kit 20 (c7a9c17b9) wrote it: one device of every kind,
    /// each with all a bond keeps. The seal is worked out over every byte
    /// of the file, so its 16 bytes pin the whole format: a change to it
    /// fails here, and must keep a reader for the old file.
    #[test]
    fn what_kit_20_paired_is_still_paired() {
        let kinds = [
            Kind::Keyboard,
            Kind::Mouse,
            Kind::Controller,
            Kind::Audio,
            Kind::Peer,
        ];
        let mut s = Store::new();
        for (i, kind) in (1u8..).zip(kinds) {
            let mut b = Bond::new([i; 6], [0x10 + i; 16], kind);
            b.set_name("Käte's own".as_bytes());
            assert!(b.set_descriptor(&[0x05, 0x01, 0x09, i]));
            b.ids = Some((0x054C, 0x09C0 + u16::from(i)));
            b.level = (30 + i, i);
            b.level_busy = (20 + i, i);
            b.off = i & 1;
            s.add(b);
        }
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        assert_eq!(&f[..8], b"RPBOND6\0");
        assert_eq!(f[FILE - TAG..], KIT_20);
        let mut card = Mem::default();
        assert!(card.write("RetroPane/bt/device.key", &K));
        assert!(card.write("RetroPane/bt/bonds.bin", &f));
        let key = device_key_read(&mut card).unwrap();
        let back = load_in(&mut card, &key, &mut [0; FILE]).unwrap();
        assert_eq!(back.bonds, s.bonds);
    }

    #[test]
    fn the_file_holds_no_key_in_the_clear() {
        let mut s = Store::new();
        s.add(Bond::new([1; 6], [0xAA; 16], Kind::Keyboard));
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        assert!(!f.windows(16).any(|w| w == [0xAA; 16]));
        assert!(!f.windows(6).any(|w| w == [1; 6]));
    }

    #[test]
    fn any_changed_byte_another_key_or_length_is_refused() {
        let mut s = Store::new();
        s.add(pad());
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        // every byte after the magic: header (bound in), body, tag
        for i in MAGIC.len()..FILE {
            let mut g = f;
            g[i] ^= 0x01;
            assert_eq!(Store::open(&K, &g), Err(Refused::NotGenuine), "byte {i}");
        }
        assert_eq!(Store::open(&[8; KEY], &f), Err(Refused::NotGenuine));
        assert_eq!(Store::open(&K, &f[..FILE - 1]), Err(Refused::NotOurs));
        let mut g = f;
        g[0] = b'X';
        assert_eq!(Store::open(&K, &g), Err(Refused::NotOurs));
    }

    #[test]
    fn genuine_but_broken_contents_are_refused() {
        // a kind out of range, sealed with the right key (a bug elsewhere,
        // or an old version): refused, not half read
        let mut s = Store::new();
        s.add(pad());
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let (head, rest) = f.split_at_mut(MAGIC.len() + NONCE);
        let (body, tag) = rest.split_at_mut(BODY);
        let mut t = [0u8; TAG];
        t.copy_from_slice(tag);
        assert!(rp_crypto::aead::open(&K, &N, head, body, &t));
        body[1 + 22] = 99;
        let t = rp_crypto::aead::seal(&K, &N, head, body);
        tag.copy_from_slice(&t);
        assert_eq!(Store::open(&K, &f), Err(Refused::Malformed));
    }

    #[test]
    fn adding_replaces_its_own_address_then_the_oldest() {
        let mut s = Store::new();
        for i in 0..MAX as u8 {
            s.add(Bond::new([i; 6], [i; 16], Kind::Keyboard));
        }
        s.add(Bond::new([0; 6], [0x77; 16], Kind::Mouse));
        assert_eq!(s.iter().count(), MAX);
        assert_eq!(s.get(&[0; 6]).unwrap().kind, Kind::Mouse);
        s.add(Bond::new([0xEE; 6], [1; 16], Kind::Audio));
        assert_eq!(s.iter().count(), MAX);
        assert!(s.get(&[0xEE; 6]).is_some());
        assert!(s.remove(&[0xEE; 6]));
        assert!(!s.remove(&[0xEE; 6]));
        assert!(s.changes() >= 6);
    }

    /// Files in memory.
    #[derive(Default)]
    struct Mem(std::vec::Vec<(std::string::String, std::vec::Vec<u8>)>);

    impl Keep for Mem {
        fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize> {
            let (_, d) = self.0.iter().find(|(p, _)| p == path)?;
            buf.get_mut(..d.len())?.copy_from_slice(d);
            Some(d.len())
        }
        fn write(&mut self, path: &str, data: &[u8]) -> bool {
            self.0.retain(|(p, _)| p != path);
            self.0.push((path.into(), data.to_vec()));
            true
        }
    }

    #[test]
    fn the_key_is_made_once_and_the_store_kept_under_it() {
        let mut m = Mem::default();
        // no key and none to make: nothing (the radio stays off)
        assert_eq!(device_key(&mut m, None), None);
        let mut n = 0u8;
        let mut fresh = |b: &mut [u8]| {
            n += 1;
            b.fill(n);
        };
        let k = device_key(&mut m, Some(&mut fresh)).unwrap();
        // made once: the next call reads it, never makes another
        assert_eq!(device_key(&mut m, Some(&mut fresh)), Some(k));
        assert_eq!(device_key(&mut m, None), Some(k));
        assert_eq!(device_key_read(&mut m), Some(k));
        assert_eq!(load(&mut m, &k), Ok(Store::new()));
        let mut s = Store::new();
        s.add(pad());
        assert!(save(&mut m, &s, &k, &N));
        assert_eq!(load(&mut m, &k).unwrap().iter().count(), 1);
        assert_eq!(load(&mut m, &[2; KEY]), Err(Refused::NotGenuine));
    }

    #[test]
    fn a_key_file_of_the_wrong_length_is_never_replaced() {
        let mut m = Mem::default();
        assert!(m.write(KEY_PATH, &[1; 5]));
        let mut fresh = |b: &mut [u8]| b.fill(3);
        assert_eq!(device_key(&mut m, Some(&mut fresh)), None);
        let mut b = [0u8; 8];
        assert_eq!(m.read(KEY_PATH, &mut b), Some(5));
    }

    #[test]
    fn a_descriptor_too_long_keeps_its_start() {
        let mut b = Bond::new([1; 6], [2; 16], Kind::Controller);
        let mut d = [7u8; DESC_MAX + 100];
        d[0] = 5;
        assert!(!b.set_descriptor(&d));
        assert_eq!(b.descriptor(), &d[..DESC_MAX]);
    }

    #[test]
    fn pairing_keeps_the_key_and_the_kind_already_known() {
        let mut s = Store::new();
        s.add(pad());
        s.keep(&[1, 2, 3, 4, 5, 6], &[0x33; 16]);
        let b = s.get(&[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(b.key, [0x33; 16]);
        assert_eq!(b.kind, Kind::Controller);
        assert_eq!(b.descriptor().len(), 4);
    }
}
