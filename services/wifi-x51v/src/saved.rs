//! The networks joined from the X51v itself (the Wireless app's JOIN, a
//! password typed on its keyboard), kept between boots as one sealed file
//! beside the owner's own `network.txt`.
//!
//! Iterate, don't imitate (rule 0). Windows Mobile 5 kept each preferred
//! network's key in the registry (`HKLM\Comm\...\Configs`), its WPA
//! passphrase obscured but readable by any program; Android keeps them in
//! `WifiConfigStore.xml` in the clear, guarded by file permissions; a card
//! read on a PC gives either away. Ours: ChaCha20-Poly1305 under the
//! device's own key (ADR-0029's random bytes, made once, the key the
//! Bluetooth bonds use), a fresh nonce every write, the header bound in:
//! a card read elsewhere gives nothing, and a file changed by anything but
//! this code fails its tag and is refused whole. The passphrase lives in
//! memory only while a join's secret is made, then is wiped.

use rp_crypto::aead;

/// The sealed file on the card.
pub const PATH: &str = "RetroPane/wifi/saved.bin";
/// Networks kept (Windows Mobile's preferred list showed about this many
/// on a 240-line screen; the oldest gives way to a new one).
pub const MAX: usize = 8;
/// A network's name, at most.
pub const NAME: usize = 32;
/// A passphrase, at most (WPA's 63 characters).
pub const PASS: usize = 63;
const MAGIC: &[u8; 8] = b"RPWIFI1\0";
const NONCE: usize = aead::NONCE;
const TAG: usize = 16;
/// One network's bytes: name length, name, pass length, pass.
const ENTRY: usize = 1 + NAME + 1 + PASS;
const BODY: usize = MAX * ENTRY;
/// The file's length.
pub const FILE: usize = MAGIC.len() + NONCE + BODY + TAG;

/// One kept network.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Net {
    name: [u8; NAME],
    name_len: u8,
    pass: [u8; PASS],
    pass_len: u8,
    hidden: bool,
}

/// The name length byte's top bit: a hidden network (a name is 32 bytes at
/// most, so the bit is free and the file's size unchanged).
const HIDDEN: u8 = 0x80;

impl core::fmt::Debug for Net {
    /// The name only: never the passphrase, never its bytes.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "Net({:?}, a passphrase of {} characters{})",
            core::str::from_utf8(self.name()).unwrap_or("?"),
            self.pass_len,
            if self.hidden { ", hidden" } else { "" }
        )
    }
}

impl Net {
    /// `name` with `pass` (empty for an open network), if each fits and
    /// the passphrase is empty or 8-63 printable characters.
    #[must_use]
    pub fn new(name: &[u8], pass: &[u8]) -> Option<Self> {
        let ok_pass = pass.is_empty()
            || ((8..=PASS).contains(&pass.len())
                && pass.iter().all(|&b| (0x20..0x7F).contains(&b)));
        if name.is_empty() || name.len() > NAME || !ok_pass {
            return None;
        }
        let mut n = Self {
            name: [0; NAME],
            name_len: name.len() as u8,
            pass: [0; PASS],
            pass_len: pass.len() as u8,
            hidden: false,
        };
        n.name[..name.len()].copy_from_slice(name);
        n.pass[..pass.len()].copy_from_slice(pass);
        Some(n)
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len)]
    }

    /// Its passphrase (empty: open).
    #[must_use]
    pub fn pass(&self) -> &[u8] {
        &self.pass[..usize::from(self.pass_len)]
    }

    /// Hidden: its access points broadcast no name, so the OS asks for it
    /// by name (and for no other network: a probe by name tells anyone
    /// listening which networks this X51v knows).
    #[must_use]
    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Marked hidden (or not).
    #[must_use]
    pub fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }
}

/// The kept networks, newest last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Store {
    nets: [Option<Net>; MAX],
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl Store {
    /// None kept.
    #[must_use]
    pub const fn new() -> Self {
        Self { nets: [None; MAX] }
    }

    /// The kept networks, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Net> {
        self.nets.iter().flatten()
    }

    /// The network named `name`.
    #[must_use]
    pub fn get(&self, name: &[u8]) -> Option<&Net> {
        self.iter().find(|n| n.name() == name)
    }

    /// `net` kept newest: one of its name replaced, the oldest given way
    /// when full.
    pub fn put(&mut self, net: Net) {
        self.remove(net.name());
        if self.nets[MAX - 1].is_some() {
            self.nets.copy_within(1.., 0);
            self.nets[MAX - 1] = None;
        }
        if let Some(slot) = self.nets.iter_mut().find(|s| s.is_none()) {
            *slot = Some(net);
        }
    }

    /// The network named `name` forgotten (its bytes wiped); whether one
    /// was.
    pub fn remove(&mut self, name: &[u8]) -> bool {
        let Some(i) = self
            .nets
            .iter()
            .position(|n| n.is_some_and(|n| n.name() == name))
        else {
            return false;
        };
        self.nets[i] = None;
        // closed up, oldest first still
        let mut k = 0;
        for j in 0..MAX {
            if let Some(n) = self.nets[j].take() {
                self.nets[k] = Some(n);
                k += 1;
            }
        }
        true
    }

    /// Sealed into `out` under `key` with `nonce`.
    pub fn seal(&self, key: &[u8; aead::KEY], nonce: &[u8; NONCE], out: &mut [u8; FILE]) {
        out.fill(0);
        let (head, rest) = out.split_at_mut(MAGIC.len() + NONCE);
        head[..MAGIC.len()].copy_from_slice(MAGIC);
        head[MAGIC.len()..].copy_from_slice(nonce);
        let (body, tag) = rest.split_at_mut(BODY);
        for (e, n) in body
            .as_chunks_mut::<ENTRY>()
            .0
            .iter_mut()
            .zip(self.nets.iter())
        {
            if let Some(n) = n {
                e[0] = n.name_len | if n.hidden { HIDDEN } else { 0 };
                e[1..=NAME].copy_from_slice(&n.name);
                e[1 + NAME] = n.pass_len;
                e[2 + NAME..].copy_from_slice(&n.pass);
            }
        }
        tag.copy_from_slice(&aead::seal(key, nonce, head, body));
    }

    /// `file` opened under `key`: `None` if it isn't ours whole (the
    /// wrong length, magic or key, or changed).
    #[must_use]
    pub fn open(key: &[u8; aead::KEY], file: &[u8]) -> Option<Self> {
        let f: &[u8; FILE] = file.try_into().ok()?;
        let mut copy = *f;
        Self::open_in(key, &mut copy)
    }

    /// [`Self::open`] in place: `file` decrypted where it lies (no copy
    /// on the stack: the join's path to the card is deep, R681's stack
    /// rule), then wiped.
    #[must_use]
    pub fn open_in(key: &[u8; aead::KEY], file: &mut [u8]) -> Option<Self> {
        let got = body_in(key, file).and_then(|body| {
            let mut s = Self::new();
            let mut k = 0;
            for e in body.as_chunks::<ENTRY>().0 {
                match entry(e) {
                    Err(()) => return None,
                    Ok(None) => {}
                    Ok(Some(n)) => {
                        s.nets[k] = Some(n);
                        k += 1;
                    }
                }
            }
            Some(s)
        });
        file.fill(0);
        got
    }

    /// The passphrase kept for `name`, read from `file` decrypted in place
    /// (the caller wipes `file`): no store made, nothing copied (the join
    /// reads one passphrase; R681's stack rule). `None`: not ours whole,
    /// or `name` not kept.
    #[must_use]
    pub fn find<'f>(key: &[u8; aead::KEY], file: &'f mut [u8], name: &[u8]) -> Option<&'f [u8]> {
        let body = body_in(key, file)?;
        let mut at = None;
        for (i, e) in body.as_chunks::<ENTRY>().0.iter().enumerate() {
            let nl = usize::from(e[0] & !HIDDEN);
            if nl > NAME || usize::from(e[1 + NAME]) > PASS {
                return None;
            }
            if nl > 0 && &e[1..=nl] == name {
                at = Some(i);
            }
        }
        let e = &body[at? * ENTRY..][..ENTRY];
        Some(&e[2 + NAME..2 + NAME + usize::from(e[1 + NAME])])
    }

    /// Every passphrase's bytes wiped.
    pub fn wipe(&mut self) {
        for n in self.nets.iter_mut().flatten() {
            // black_box: the wipe isn't optimized away as a dead store (as
            // rp-crypto's ChaCha::wipe)
            n.pass = [0; PASS];
            n.pass_len = 0;
            core::hint::black_box(&n.pass);
        }
        self.nets = [None; MAX];
    }
}

/// The sealed file edited where it lies (the OS's JOIN and FORGET): opened
/// in place, entries put and removed in its body, sealed in place under a
/// fresh nonce. No [`Store`] on the stack: the OS's path from here to the
/// card's write is deep (R681's stack rule).
pub struct Edit<'f> {
    file: &'f mut [u8; FILE],
}

impl<'f> Edit<'f> {
    /// `file` (`len` bytes read from the card, `None` if none) opened under
    /// `key`; one not ours whole is started empty, as a lost store is.
    #[must_use]
    pub fn open(key: &[u8; aead::KEY], file: &'f mut [u8; FILE], len: Option<usize>) -> Self {
        if len != Some(FILE) || body_in(key, file).is_none() {
            file.fill(0);
        }
        Self { file }
    }

    fn body(&mut self) -> &mut [u8] {
        &mut self.file[MAGIC.len() + NONCE..][..BODY]
    }

    /// The network named `name` forgotten, the rest closed up oldest
    /// first; whether one was.
    pub fn remove(&mut self, name: &[u8]) -> bool {
        let body = self.body();
        let Some(i) = body.as_chunks::<ENTRY>().0.iter().position(|e| {
            let nl = usize::from(e[0] & !HIDDEN);
            nl > 0 && nl <= NAME && &e[1..=nl] == name
        }) else {
            return false;
        };
        body.copy_within((i + 1) * ENTRY.., i * ENTRY);
        body[BODY - ENTRY..].fill(0);
        true
    }

    /// `net` kept newest: one of its name replaced, the oldest given way
    /// when full ([`Store::put`]'s order).
    pub fn put(&mut self, net: &Net) {
        self.remove(net.name());
        let body = self.body();
        if body[BODY - ENTRY] != 0 {
            body.copy_within(ENTRY.., 0);
            body[BODY - ENTRY..].fill(0);
        }
        if let Some(e) = body
            .as_chunks_mut::<ENTRY>()
            .0
            .iter_mut()
            .find(|e| e[0] == 0)
        {
            e[0] = net.name_len | if net.hidden { HIDDEN } else { 0 };
            e[1..=NAME].copy_from_slice(&net.name);
            e[1 + NAME] = net.pass_len;
            e[2 + NAME..].copy_from_slice(&net.pass);
        }
    }

    /// Sealed in place under `key` with `nonce`: the file to write.
    pub fn seal(self, key: &[u8; aead::KEY], nonce: &[u8; NONCE]) -> &'f [u8; FILE] {
        let (head, rest) = self.file.split_at_mut(MAGIC.len() + NONCE);
        head[..MAGIC.len()].copy_from_slice(MAGIC);
        head[MAGIC.len()..].copy_from_slice(nonce);
        let (body, tag) = rest.split_at_mut(BODY);
        tag.copy_from_slice(&aead::seal(key, nonce, head, body));
        self.file
    }
}

/// `file`'s body decrypted in place under `key`, if `file` is ours whole.
fn body_in<'f>(key: &[u8; aead::KEY], file: &'f mut [u8]) -> Option<&'f mut [u8]> {
    let f: &mut [u8; FILE] = file.try_into().ok()?;
    let (head, rest) = f.split_at_mut(MAGIC.len() + NONCE);
    if &head[..MAGIC.len()] != MAGIC {
        return None;
    }
    let nonce: [u8; NONCE] = head[MAGIC.len()..].try_into().ok()?;
    let (body, tag) = rest.split_at_mut(BODY);
    let tag: [u8; TAG] = (&*tag).try_into().ok()?;
    aead::open(key, &nonce, head, body, &tag).then_some(body)
}

/// One entry read: `Ok(None)` empty, `Err` damaged.
fn entry(e: &[u8; ENTRY]) -> Result<Option<Net>, ()> {
    let hidden = e[0] & HIDDEN != 0;
    let (nl, pl) = (usize::from(e[0] & !HIDDEN), usize::from(e[1 + NAME]));
    if nl == 0 {
        return Ok(None);
    }
    if nl > NAME || pl > PASS {
        return Err(());
    }
    Ok(Net::new(&e[1..=nl], &e[2 + NAME..2 + NAME + pl]).map(|n| n.with_hidden(hidden)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: [u8; aead::KEY] = [7; aead::KEY];
    const N: [u8; NONCE] = [9; NONCE];

    fn net(name: &str, pass: &str) -> Net {
        Net::new(name.as_bytes(), pass.as_bytes()).unwrap()
    }

    #[test]
    fn kept_networks_come_back_whole_and_the_card_shows_no_passphrase() {
        let mut s = Store::new();
        s.put(net("Home", "correct horse battery"));
        s.put(net("Cafe", ""));
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        assert!(
            !f.windows(7).any(|w| w == b"correct"),
            "the passphrase in the clear"
        );
        assert!(!f.windows(4).any(|w| w == b"Home"), "the name in the clear");
        let back = Store::open(&K, &f).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.get(b"Home").unwrap().pass(), b"correct horse battery");
        assert_eq!(back.get(b"Cafe").unwrap().pass(), b"");
    }

    #[test]
    fn a_hidden_mark_is_kept_sealed_and_a_32_byte_name_stays_whole() {
        let mut s = Store::new();
        let long = [b'n'; NAME];
        s.put(Net::new(&long, b"").unwrap().with_hidden(true));
        s.put(net("Home", "correct horse battery"));
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let back = Store::open(&K, &f).unwrap();
        assert_eq!(back, s);
        let h = back.get(&long).unwrap();
        assert!(h.hidden());
        assert_eq!(h.name(), &long[..]);
        assert!(!back.get(b"Home").unwrap().hidden());
        assert!(format!("{h:?}").ends_with(", hidden)"));
    }

    #[test]
    fn one_passphrase_is_found_in_place_and_a_changed_file_gives_none() {
        let mut s = Store::new();
        s.put(net("Home", "correct horse battery"));
        s.put(net("Cafe", ""));
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let mut g = f;
        assert_eq!(
            Store::find(&K, &mut g, b"Home"),
            Some(&b"correct horse battery"[..])
        );
        let mut g = f;
        assert_eq!(Store::find(&K, &mut g, b"Cafe"), Some(&b""[..]));
        let mut g = f;
        assert_eq!(Store::find(&K, &mut g, b"Attic"), None);
        let mut g = f;
        g[30] ^= 1;
        assert_eq!(Store::find(&K, &mut g, b"Home"), None);
        assert_eq!(Store::find(&[1; aead::KEY], &mut f.clone(), b"Home"), None);
        let mut g = f;
        assert_eq!(Store::open_in(&K, &mut g), Some(s));
        assert!(g.iter().all(|&b| b == 0), "wiped after");
    }

    #[test]
    fn an_edit_in_place_seals_what_the_store_would() {
        // the same edits by Store and by Edit: the same sealed bytes
        let mut s = Store::new();
        for i in 0..MAX as u8 {
            s.put(net(&format!("N{i}"), ""));
        }
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        let mut g = f;
        let mut e = Edit::open(&K, &mut g, Some(FILE));
        s.remove(b"N3");
        assert!(e.remove(b"N3"));
        assert!(!e.remove(b"N3"));
        let h = Net::new(b"Attic", b"correct horse")
            .unwrap()
            .with_hidden(true);
        s.put(h);
        e.put(&h);
        s.put(net("Late", "12345678"));
        e.put(&net("Late", "12345678"));
        s.put(net("N5", ""));
        e.put(&net("N5", ""));
        let sealed = *e.seal(&K, &[3; NONCE]);
        let mut want = [0u8; FILE];
        s.seal(&K, &[3; NONCE], &mut want);
        assert_eq!(sealed, want);
        assert_eq!(Store::open(&K, &sealed).unwrap(), s);
        // nothing on the card, or a file not ours: started empty
        let mut g = [7u8; FILE];
        let e = Edit::open(&K, &mut g, None);
        assert_eq!(Store::open(&K, e.seal(&K, &N)).unwrap(), Store::new());
        let mut g = f;
        g[40] ^= 1;
        let e = Edit::open(&K, &mut g, Some(FILE));
        assert_eq!(Store::open(&K, e.seal(&K, &N)).unwrap(), Store::new());
    }

    #[test]
    fn a_changed_file_or_the_wrong_key_is_refused_whole() {
        let mut s = Store::new();
        s.put(net("Home", "correct horse battery"));
        let mut f = [0u8; FILE];
        s.seal(&K, &N, &mut f);
        for i in [0, 8, 20, FILE / 2, FILE - 1] {
            let mut g = f;
            g[i] ^= 1;
            assert!(Store::open(&K, &g).is_none(), "byte {i} changed and taken");
        }
        assert!(Store::open(&[8; aead::KEY], &f).is_none());
        assert!(Store::open(&K, &f[..FILE - 1]).is_none());
        assert!(Store::open(&K, &[]).is_none());
    }

    #[test]
    fn a_passphrase_is_empty_or_8_to_63_printable_characters() {
        assert!(Net::new(b"A", b"").is_some());
        assert!(Net::new(b"A", b"1234567").is_none());
        assert!(Net::new(b"A", b"12345678").is_some());
        assert!(Net::new(b"A", &[b'x'; 63]).is_some());
        assert!(Net::new(b"A", &[b'x'; 64]).is_none());
        assert!(Net::new(b"A", b"1234567\n").is_none());
        assert!(Net::new(b"", b"").is_none());
        assert!(Net::new(&[b'n'; 32], b"").is_some());
        assert!(Net::new(&[b'n'; 33], b"").is_none());
    }

    #[test]
    fn a_full_store_gives_way_oldest_first_and_a_rejoin_moves_to_newest() {
        let mut s = Store::new();
        for i in 0..MAX as u8 {
            s.put(Net::new(&[b'a' + i], b"").unwrap());
        }
        s.put(Net::new(b"a", b"12345678").unwrap());
        assert_eq!(s.iter().last().unwrap().name(), b"a");
        assert_eq!(s.iter().count(), MAX);
        s.put(Net::new(b"z", b"").unwrap());
        assert!(s.get(b"b").is_none(), "the oldest kept");
        assert!(s.get(b"a").is_some());
        assert_eq!(s.iter().count(), MAX);
    }

    #[test]
    fn forget_removes_only_that_one_and_the_rest_keep_their_order() {
        let mut s = Store::new();
        s.put(net("A", ""));
        s.put(net("B", "12345678"));
        s.put(net("C", ""));
        assert!(s.remove(b"B"));
        assert!(!s.remove(b"B"));
        let names: Vec<_> = s.iter().map(Net::name).collect();
        assert_eq!(names, [b"A".as_slice(), b"C"]);
    }

    #[test]
    fn its_debug_never_shows_the_passphrase() {
        let d = format!("{:?}", net("Home", "correct horse battery"));
        assert!(!d.contains("correct"), "{d}");
        assert!(d.contains("Home") && d.contains("21"), "{d}");
    }

    #[test]
    fn wipe_leaves_nothing() {
        let mut s = Store::new();
        s.put(net("Home", "correct horse battery"));
        s.wipe();
        assert_eq!(s.iter().count(), 0);
    }
}
