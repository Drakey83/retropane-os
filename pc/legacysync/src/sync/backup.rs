//! The X51v backed up, and put back as it was on any of those days
//! (ADR-0028 L4, R826).
//!
//! - **ActiveSync** wrote one file of the whole device, over the last one
//!   each time, readable by nothing else; putting it back wiped the device
//!   first, and a damaged file was found out then.
//! - **The textbook** adds increments to a full copy: a chain, where one
//!   broken link loses every day after it.
//! - **Ours** keeps each file once, named by what is in it, and a day is a
//!   list of names. A day costs what changed since the last, every day is
//!   whole by itself, and any may go without hurting another. What is
//!   stored is proved by its own name each time it is read, and a day is
//!   put back only once all of it has been.
//!
//! With a password the files, their names and the lists are sealed
//! (ChaCha20-Poly1305 under a key made from it slowly), so the folder can
//! lie on a stick or in a cloud; without it nothing there is readable.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rp_crypto::poly1305::TAG;
use rp_crypto::{HmacSha256, Sha256, aead, ct_eq, hex};

use super::files::{Folder, Item, Side};

/// A file this small is read each time, whatever its time says: the
/// X51v's clock may have stood still.
const ALWAYS: u64 = 4 << 20;
/// How many rounds make a password's key (OWASP's count for
/// PBKDF2-HMAC-SHA256).
pub const ROUNDS: u32 = 600_000;
/// A list's first line.
const HEAD: &str = "LegacySync backup 1";
/// The password's salt and check.
const LOCK: &str = "lock.txt";

/// A day kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day {
    /// When (s since 1970).
    pub when: u64,
    /// Its files.
    pub files: usize,
    /// Their bytes.
    pub size: u64,
}

/// What a password makes.
pub type Key = [u8; 32];

/// The folder of backups.
pub struct Store {
    at: PathBuf,
    key: Option<Key>,
}

/// A list: each file's name there, what it was, its path.
type List = BTreeMap<String, (String, Item)>;

/// PBKDF2-HMAC-SHA256, one block.
fn stretch(password: &str, salt: &[u8], rounds: u32) -> Key {
    let mut first = salt.to_vec();
    first.extend_from_slice(&1u32.to_be_bytes());
    let mut u = HmacSha256::mac(password.as_bytes(), &first);
    let mut out = u;
    for _ in 1..rounds {
        u = HmacSha256::mac(password.as_bytes(), &u);
        for (o, u) in out.iter_mut().zip(&u) {
            *o ^= u;
        }
    }
    out
}

fn name(b: &[u8; 32]) -> String {
    hex(b).iter().map(|&c| c as char).collect()
}

fn bytes(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// Whether the backups at `at` have a password.
#[must_use]
pub fn locked(at: &Path) -> bool {
    at.join(LOCK).is_file()
}

/// `password`'s key for the backups at `at`.
///
/// # Errors
/// It is another, or they have none.
pub fn unlock(at: &Path, password: &str) -> Result<Key, String> {
    let t = std::fs::read_to_string(at.join(LOCK)).map_err(|e| e.to_string())?;
    let mut w = t.split_whitespace();
    let mut part = || w.next().unwrap_or_default();
    let (rounds, salt, check) = (part().parse().ok(), bytes(part()), bytes(part()));
    let (Some(rounds @ 1..=10_000_000), Some(salt), Some(check)) = (rounds, salt, check) else {
        return Err("The backups' lock is damaged".into());
    };
    let key = stretch(password, &salt, rounds);
    if ct_eq(&HmacSha256::mac(&key, b"check"), &check) {
        Ok(key)
    } else {
        Err("That isn't the backups' password".into())
    }
}

impl Store {
    /// The backups at `at`, made or opened with `key`.
    #[must_use]
    pub fn new(at: &Path, key: Option<Key>) -> Self {
        Self {
            at: at.into(),
            key: key.filter(|_| locked(at)),
        }
    }

    /// What `b` is called there.
    fn called(&self, b: &[u8]) -> String {
        name(&match &self.key {
            None => Sha256::digest(b),
            Some(k) => HmacSha256::mac(&HmacSha256::mac(k, b"names"), b),
        })
    }

    /// `b` as it lies there. The nonce comes from what is sealed: the same
    /// bytes lie the same way, others never under its nonce.
    fn seal(&self, b: &[u8]) -> Vec<u8> {
        let Some(k) = &self.key else {
            return b.to_vec();
        };
        let n = HmacSha256::mac(&HmacSha256::mac(k, b"nonces"), b);
        let mut nonce = [0; aead::NONCE];
        nonce.copy_from_slice(&n[..aead::NONCE]);
        let mut out = b.to_vec();
        let tag = aead::seal(&HmacSha256::mac(k, b"files"), &nonce, &[], &mut out);
        [&nonce[..], &tag, &out].concat()
    }

    fn open(&self, mut b: Vec<u8>) -> Option<Vec<u8>> {
        let Some(k) = &self.key else {
            return Some(b);
        };
        let head = aead::NONCE + TAG;
        if b.len() < head {
            return None;
        }
        let mut data = b.split_off(head);
        let (nonce, tag) = b.split_at(aead::NONCE);
        let k = HmacSha256::mac(k, b"files");
        aead::open(
            &k,
            nonce.try_into().ok()?,
            &[],
            &mut data,
            tag.try_into().ok()?,
        )
        .then_some(data)
    }

    fn files(&self) -> Folder {
        Folder(self.at.join("files"))
    }

    fn place(n: &str) -> String {
        format!("{}/{n}", n.get(..2).unwrap_or("00"))
    }

    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        let b = self.files().read(&Self::place(n))?;
        self.open(b)
            .filter(|b| self.called(b) == n)
            .ok_or_else(|| "a file in the backup is damaged".into())
    }

    /// `b` kept, if it isn't yet; its name.
    fn put(&self, b: &[u8]) -> Result<String, String> {
        let n = self.called(b);
        if self.get(&n).is_err() {
            self.files().write(&Self::place(&n), &self.seal(b))?;
        }
        Ok(n)
    }

    fn list(&self, when: u64) -> Result<List, String> {
        let b = Folder(self.at.clone()).read(&format!("{when}.day"))?;
        let t = self.open(b).and_then(|b| String::from_utf8(b).ok());
        let t = t.ok_or("That backup is locked or damaged")?;
        // (its last line says it is whole)
        let body = t
            .strip_prefix(HEAD)
            .and_then(|t| t.strip_suffix("end\n"))
            .ok_or("That backup is damaged")?;
        let mut out = List::new();
        for l in body.lines().filter(|l| !l.is_empty()) {
            let mut w = l.splitn(4, '\t');
            let mut part = || w.next().ok_or("That backup is damaged");
            let n = part()?.to_string();
            let num = |s: &str| s.parse::<u64>().map_err(|_| "That backup is damaged");
            let item = Item {
                size: num(part()?)?,
                when: num(part()?)?,
            };
            out.insert(part()?.to_string(), (n, item));
        }
        Ok(out)
    }

    fn write_list(&self, when: u64, l: &List) -> Result<(), String> {
        let mut t = format!("{HEAD}\n");
        for (path, (n, i)) in l {
            t += &format!("{n}\t{}\t{}\t{path}\n", i.size, i.when);
        }
        t += "end\n";
        Folder(self.at.clone())
            .write(&format!("{when}.day"), &self.seal(t.as_bytes()))
            .map(drop)
    }

    fn whens(&self) -> Vec<u64> {
        let all = std::fs::read_dir(&self.at).into_iter().flatten().flatten();
        let mut v: Vec<u64> = all
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".day")?.parse().ok())
            .collect();
        v.sort_unstable();
        v
    }

    /// Every day kept, the newest first (a damaged one left out).
    #[must_use]
    pub fn days(&self) -> Vec<Day> {
        let day = |when| {
            let l = self.list(when).ok()?;
            Some(Day {
                when,
                files: l.len(),
                size: l.values().map(|v| v.1.size).sum(),
            })
        };
        self.whens().into_iter().rev().filter_map(day).collect()
    }

    /// `card` kept as it is now (`now`, s since 1970): of what lies at its
    /// top, what `of` says. `said` is told how far it is, and says whether to go
    /// on.
    ///
    /// # Errors
    /// A file couldn't be read or kept: no day is made.
    pub fn take(
        &self,
        card: &dyn Side,
        of: &dyn Fn(&str) -> bool,
        now: u64,
        said: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Day, String> {
        let all = card.list()?;
        let all: Vec<_> = all
            .into_iter()
            .filter(|(p, _)| of(p.split('/').next().unwrap_or_default()))
            .collect();
        if all.is_empty() {
            return Err("There is nothing on the X51v's card to back up".into());
        }
        let before = self
            .whens()
            .last()
            .and_then(|w| self.list(*w).ok())
            .unwrap_or_default();
        let mut l = List::new();
        for (k, (path, i)) in all.iter().enumerate() {
            if !said(k + 1, all.len()) {
                return Err("stopped".into());
            }
            let held = before
                .get(path)
                .filter(|(n, was)| was == i && i.size > ALWAYS && self.holds(n));
            let n = match held {
                Some((n, _)) => n.clone(),
                None => self.put(&card.read(path)?)?,
            };
            l.insert(path.clone(), (n, *i));
        }
        // (two in one second: the later is the later)
        let when = self.whens().last().map_or(now, |w| now.max(w + 1));
        self.write_list(when, &l)?;
        Ok(Day {
            when,
            files: l.len(),
            size: l.values().map(|v| v.1.size).sum(),
        })
    }

    fn holds(&self, n: &str) -> bool {
        self.at.join("files").join(Self::place(n)).is_file()
    }

    /// `card` put back as it was at `when`; files it has since gained stay,
    /// but in the X51v's own folders (`RP...`: an organizer newer than the
    /// one put back would be read instead of it). How many files changed.
    ///
    /// # Errors
    /// The backup isn't whole (nothing was changed), or the card couldn't
    /// be written.
    pub fn put_back(
        &self,
        when: u64,
        card: &dyn Side,
        said: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<usize, String> {
        let l = self.list(when)?;
        // all of it proved before any of it is written
        let all = 2 * l.len();
        for (k, (path, (n, _))) in l.iter().enumerate() {
            if !said(k + 1, all) {
                return Err("stopped".into());
            }
            self.get(n).map_err(|e| format!("{path}: {e}"))?;
        }
        let there = card.list()?;
        let mut done = 0;
        for (k, (path, (n, i))) in l.iter().enumerate() {
            said(l.len() + k + 1, all);
            let b = self.get(n)?;
            let same = there.get(path).is_some_and(|t| t.size == i.size)
                && card.read(path).is_ok_and(|t| t == b);
            if !same {
                card.write(path, &b)?;
                done += 1;
            }
        }
        let names: BTreeSet<String> = l.keys().map(|p| p.to_lowercase()).collect();
        for path in there.keys() {
            let own = path.split_once('/').is_some_and(|(d, _)| {
                d.starts_with("RP") && l.keys().any(|p| p.starts_with(&format!("{d}/")))
            });
            if own && !names.contains(&path.to_lowercase()) {
                card.remove(path)?;
                done += 1;
            }
        }
        card.settle()?;
        Ok(done)
    }

    /// The day `when` dropped, and what only it held.
    ///
    /// # Errors
    /// Another day can't be read, so what it holds isn't known: nothing is
    /// dropped. Or a file couldn't be.
    pub fn drop_day(&self, when: u64) -> Result<(), String> {
        let mut used = BTreeSet::new();
        for w in self.whens().into_iter().filter(|w| *w != when) {
            used.extend(self.list(w)?.into_values().map(|v| v.0));
        }
        Folder(self.at.clone()).remove(&format!("{when}.day"))?;
        let files = self.files();
        for path in files.list()?.keys() {
            if !used.contains(path.rsplit('/').next().unwrap_or_default()) {
                files.remove(path)?;
            }
        }
        Ok(())
    }

    /// Every day sealed with `password` (empty: with none), `salt` fresh
    /// random bytes. Made whole beside the old folder, then given its
    /// place. The new key.
    ///
    /// # Errors
    /// A day couldn't be read or written: the old ones stand.
    pub fn lock(&self, password: &str, salt: [u8; 16], rounds: u32) -> Result<Option<Key>, String> {
        let beside = |end: &str| {
            let mut p = self.at.clone().into_os_string();
            p.push(end);
            PathBuf::from(p)
        };
        let (new, old) = (beside(" new"), beside(" old"));
        let e = |e: std::io::Error| e.to_string();
        let _ = std::fs::remove_dir_all(&new);
        std::fs::create_dir_all(&new).map_err(e)?;
        let mut key = None;
        if !password.is_empty() {
            let k = stretch(password, &salt, rounds);
            let salt: String = salt.iter().map(|b| format!("{b:02x}")).collect();
            let check = name(&HmacSha256::mac(&k, b"check"));
            std::fs::write(new.join(LOCK), format!("{rounds} {salt} {check}\n")).map_err(e)?;
            key = Some(k);
        }
        let to = Self { at: new, key };
        for when in self.whens() {
            let mut l = self.list(when)?;
            for (path, (n, _)) in &mut l {
                *n = to.put(&self.get(n).map_err(|e| format!("{path}: {e}"))?)?;
            }
            to.write_list(when, &l)?;
        }
        if self.at.is_dir() {
            let _ = std::fs::remove_dir_all(&old);
            std::fs::rename(&self.at, &old).map_err(e)?;
        }
        if let Err(why) = std::fs::rename(&to.at, &self.at) {
            let _ = std::fs::rename(&old, &self.at);
            return Err(why.to_string());
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Room(PathBuf);
    impl Room {
        fn new(n: &str) -> Self {
            let p = std::env::temp_dir().join(format!("rp-backup-{n}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(p.join("card")).unwrap();
            Self(p)
        }
        fn card(&self) -> Folder {
            Folder(self.0.join("card"))
        }
        fn put(&self, path: &str, b: &[u8]) {
            self.card().write(path, b).unwrap();
        }
        fn store(&self, key: Option<Key>) -> Store {
            Store::new(&self.0.join("kept"), key)
        }
        fn kept(&self) -> usize {
            Folder(self.0.join("kept/files")).list().unwrap().len()
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    const GO: fn(usize, usize) -> bool = |_, _| true;

    #[test]
    fn a_password_s_key_is_pbkdf2_s() {
        // (the published PBKDF2-HMAC-SHA256 answers for RFC 6070's inputs)
        for (rounds, want) in [
            (1, "120fb6cffcf8b32c43e7225256c4f837a86548c9"),
            (2, "ae4d0c95af6b46d32d0adff928f06dd02a303f8e"),
            (4096, "c5e478d59288c841aa530db6845c4c8d962893a0"),
        ] {
            let k = stretch("password", b"salt", rounds);
            assert!(name(&k).starts_with(want), "{rounds}");
        }
    }

    #[test]
    fn any_day_comes_back_and_a_day_costs_what_changed() {
        let r = Room::new("days");
        r.put("RPPIM/A.RPP", b"monday");
        r.put("Notes/list.md", b"milk");
        r.put("Music/song.mp3", b"la la");
        let s = r.store(None);
        let not = |d: &str| d != "Music";
        let one = s.take(&r.card(), &not, 100, &mut { GO }).unwrap();
        assert_eq!((one.when, one.files, r.kept()), (100, 2, 2));
        r.put("RPPIM/A.RPP", b"tuesday");
        r.put("RPPIM/B.RPP", b"newer");
        r.put("Notes/new.md", b"milk");
        let two = s.take(&r.card(), &not, 100, &mut { GO }).unwrap();
        assert_eq!((two.when, two.files), (101, 4));
        // (the second "milk" costs nothing)
        assert_eq!(r.kept(), 4);
        assert_eq!(s.days(), [two, one]);
        assert_eq!(s.put_back(100, &r.card(), &mut { GO }), Ok(2));
        let c = r.card();
        assert_eq!(c.read("RPPIM/A.RPP").unwrap(), b"monday");
        assert!(
            c.read("RPPIM/B.RPP").is_err(),
            "a newer organizer left to win"
        );
        assert_eq!(c.read("Notes/new.md").unwrap(), b"milk");
        assert_eq!(c.read("Music/song.mp3").unwrap(), b"la la");
        assert_eq!(s.put_back(101, &r.card(), &mut { GO }), Ok(2));
        assert_eq!(r.card().read("RPPIM/B.RPP").unwrap(), b"newer");
        // a day goes, and only what no other holds
        s.drop_day(101).unwrap();
        assert_eq!((s.days(), r.kept()), (vec![one], 2));
        assert_eq!(s.put_back(100, &r.card(), &mut { GO }), Ok(2));
    }

    #[test]
    fn a_damaged_or_cut_backup_changes_nothing() {
        let r = Room::new("hurt");
        r.put("a.txt", b"one");
        r.put("b.txt", b"two");
        let s = r.store(None);
        s.take(&r.card(), &|_| true, 5, &mut { GO }).unwrap();
        r.put("a.txt", b"1");
        r.put("b.txt", b"2");
        let hurt = Store::place(&s.called(b"two"));
        s.files().write(&hurt, b"twO").unwrap();
        assert!(s.put_back(5, &r.card(), &mut { GO }).is_err());
        assert_eq!(r.card().read("a.txt").unwrap(), b"1", "half put back");
        // taken again, the damaged one is kept afresh
        r.put("b.txt", b"two");
        s.take(&r.card(), &|_| true, 6, &mut { GO }).unwrap();
        assert!(s.put_back(5, &r.card(), &mut { GO }).is_ok());
        // a list cut short is no day
        let list = r.0.join("kept/5.day");
        let t = std::fs::read(&list).unwrap();
        std::fs::write(&list, &t[..t.len() - 9]).unwrap();
        assert_eq!(s.days().len(), 1);
        assert!(s.put_back(5, &r.card(), &mut { GO }).is_err());
        // and with it unread, no file is taken for nobody's
        assert!(s.drop_day(6).is_err());
        // stopped, no day is made
        assert!(s.take(&r.card(), &|_| true, 9, &mut |k, _| k < 2).is_err());
        assert_eq!(s.days().len(), 1);
        std::fs::remove_dir_all(r.0.join("card")).unwrap();
        assert!(s.take(&r.card(), &|_| true, 10, &mut { GO }).is_err());
    }

    #[test]
    fn a_password_hides_all_and_can_change_or_go() {
        let r = Room::new("lock");
        r.put("Notes/secret plan.md", b"the secret plan is tea");
        let s = r.store(None);
        s.take(&r.card(), &|_| true, 5, &mut { GO }).unwrap();
        let k = s.lock("first", [7; 16], 3).unwrap();
        let at = r.0.join("kept");
        assert!(locked(&at));
        for p in Folder(at.clone()).list().unwrap().keys() {
            let b = Folder(at.clone()).read(p).unwrap();
            let t = String::from_utf8_lossy(&b).to_string() + p;
            assert!(!t.contains("secret") && !t.contains("tea"), "{p}");
            assert!(!p.contains(&name(&Sha256::digest(b"the secret plan is tea"))));
        }
        assert_eq!(unlock(&at, "first").ok(), k);
        assert!(unlock(&at, "First").is_err());
        assert!(r.store(None).days().is_empty(), "read without its key");
        let s = r.store(k);
        r.put("Notes/more.md", b"and cake");
        s.take(&r.card(), &|_| true, 6, &mut { GO }).unwrap();
        assert_eq!(s.days().len(), 2);
        // a sealed file changed is found out
        let k2 = s.lock("second", [8; 16], 2).unwrap();
        assert!(unlock(&at, "first").is_err());
        let s = r.store(k2);
        r.put("Notes/secret plan.md", b"gone");
        assert_eq!(s.put_back(5, &r.card(), &mut { GO }), Ok(1));
        assert_eq!(
            r.card().read("Notes/secret plan.md").unwrap(),
            b"the secret plan is tea"
        );
        assert_eq!(s.lock("", [0; 16], 1), Ok(None));
        assert!(!locked(&at));
        assert_eq!(r.store(None).days().len(), 2);
        assert!(!r.0.join("kept new").exists() && !r.0.join("kept old").exists());
    }
}
