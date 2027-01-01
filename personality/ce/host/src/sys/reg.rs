//! The registry: a program's own, kept beside it.
//!
//! Rule 0. Windows CE keeps one registry for the whole device in its file
//! system's process: a value read is a call into that process, and one
//! damaged entry is everybody's. Here a program has its own, a short list
//! in its own memory: read from one file at the first question, never
//! again, and written back as a key is closed only if something changed.

use alloc::vec::Vec;

use super::desk::desk;
use super::{Cx, Sys, library};

const FILE_NOT_FOUND: u32 = 2;
const BAD_HANDLE: u32 = 6;
const BAD_PARAMETER: u32 = 87;
const MORE_DATA: u32 = 234;
const NO_MORE_ITEMS: u32 = 259;

/// `HKEY_CLASSES_ROOT` to `HKEY_USERS`: 0x8000_0000 and up.
const ROOTS: u32 = 1 << 31;
/// An opened key's handle is this and its place.
const OPENED: u32 = 0x5245_0000;
/// As many as may be open, so a program that never closes one can't take
/// all the memory.
const OPENS: usize = 256;
/// A path's or a name's characters at most (Microsoft's limit is 255 a
/// part), and a value's bytes.
const LONGEST: usize = 1024;
const LARGEST: usize = 64 * 1024;
/// The file's first bytes, and its size at most.
const MARK: [u8; 4] = *b"RPR1";
const FILE_MOST: usize = 512 * 1024;
/// A key itself, not a value of it.
const KEY: u32 = u32::MAX;

/// A key or a value.
#[derive(Debug, PartialEq, Eq)]
struct Item {
    /// The root's number, then the names, `\` between them.
    path: Vec<u16>,
    name: Vec<u16>,
    kind: u32,
    data: Vec<u8>,
}

/// The registry.
pub struct Reg {
    items: Vec<Item>,
    opens: Vec<Option<Vec<u16>>>,
    read: bool,
    changed: bool,
}

impl Default for Reg {
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn default() -> Self {
        Self::new()
    }
}

/// Names are the same whatever the case of A to Z.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn same(a: &[u16], b: &[u16]) -> bool {
    let low = |c: u16| c | u16::from((0x41..=0x5A).contains(&c)) << 5;
    a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| low(a) == low(b))
}

/// Whether `path` is `key` or below it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn within(path: &[u16], key: &[u16]) -> bool {
    path.len() >= key.len()
        && same(&path[..key.len()], key)
        && path.get(key.len()).is_none_or(|&c| c == 0x5C)
}

impl Reg {
    /// Nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            opens: Vec::new(),
            read: false,
            changed: false,
        }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn at(&self, path: &[u16], name: Option<&[u16]>) -> Option<usize> {
        self.items.iter().position(|i| {
            (i.kind == KEY) == name.is_none()
                && same(&i.path, path)
                && same(&i.name, name.unwrap_or(&[]))
        })
    }

    /// Whether the key `path` is there: made, or on the way to one that was.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn there(&self, path: &[u16]) -> bool {
        path.len() == 1 || self.items.iter().any(|i| within(&i.path, path))
    }

    /// The path of key `h`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn path(&self, h: u32) -> Option<Vec<u16>> {
        if (ROOTS..ROOTS + 4).contains(&h) {
            return Some([0x30 + (h - ROOTS) as u16].into());
        }
        let at = h.checked_sub(OPENED)? as usize;
        self.opens.get(at)?.clone()
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn open(&mut self, path: Vec<u16>) -> Option<u32> {
        let free = self.opens.iter().position(Option::is_none);
        let at = free.unwrap_or(self.opens.len());
        if at == OPENS {
            return None;
        }
        if at == self.opens.len() {
            self.opens.push(None);
        }
        self.opens[at] = Some(path);
        Some(OPENED + at as u32)
    }

    /// What the file holds.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::from(MARK);
        for i in &self.items {
            for s in [&i.path, &i.name] {
                b.extend((s.len() as u16).to_le_bytes());
                b.extend(s.iter().flat_map(|c| c.to_le_bytes()));
            }
            b.extend(i.kind.to_le_bytes());
            b.extend((i.data.len() as u32).to_le_bytes());
            b.extend(&i.data);
        }
        b
    }

    /// The same read back: as much of it as is whole.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn from_bytes(b: &[u8]) -> Vec<Item> {
        #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
        fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let (a, rest) = b.split_at_checked(n)?;
            *b = rest;
            Some(a)
        }
        #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
        fn word(b: &mut &[u8]) -> Option<u32> {
            Some(u32::from_le_bytes(take(b, 4)?.try_into().ok()?))
        }
        #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
        fn text(b: &mut &[u8]) -> Option<Vec<u16>> {
            let n = u16::from_le_bytes(take(b, 2)?.try_into().ok()?);
            let s = take(b, 2 * usize::from(n))?;
            let (s, _) = s.as_chunks::<2>();
            (s.len() <= LONGEST).then(|| s.iter().map(|&c| u16::from_le_bytes(c)).collect())
        }
        let mut items = Vec::new();
        let Some(mut b) = b.strip_prefix(&MARK) else {
            return items;
        };
        let mut one = || {
            let (path, name) = (text(&mut b)?, text(&mut b)?);
            let (kind, len) = (word(&mut b)?, word(&mut b)? as usize);
            let data = take(&mut b, len).filter(|_| len <= LARGEST)?.into();
            (!path.is_empty()).then_some(Item {
                path,
                name,
                kind,
                data,
            })
        };
        while let Some(i) = one() {
            items.push(i);
        }
        items
    }
}

/// The file's name: beside the program.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn file(cx: &Cx<'_>, how: &str) -> u32 {
    const NAME: &[u8] = b"registry.rp\0";
    let at = cx.alloc(2 * 280 + 8);
    if at == 0 {
        return 0;
    }
    let n = cx.m.system(Sys::OwnPath, [0, at, 260, 0]);
    let own = cx.wide(at);
    let cut = own.iter().rposition(|&c| c == 0x5C).map_or(0, |k| k + 1);
    let mut f = 0;
    if n != 0 {
        for (k, &c) in NAME.iter().enumerate() {
            let to = at + 2 * (cut + k) as u32;
            cx.m.write(to, &u16::from(c).to_le_bytes());
        }
        let mode = at + 2 * 280;
        for (k, c) in how.bytes().chain([0]).enumerate() {
            cx.m.write(mode + 2 * k as u32, &u16::from(c).to_le_bytes());
        }
        f = cx.m.system(Sys::OpenFile, [at, mode, 0, 0]);
    }
    cx.free(at);
    f
}

/// `f` with the registry, read from its file at the first question.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn reg<R>(cx: &Cx<'_>, f: impl FnOnce(&mut Reg) -> R) -> R {
    if !desk(cx, |d| d.reg.read) {
        let mut all = Vec::new();
        let h = file(cx, "rb");
        if h != 0 {
            const PIECE: u32 = 4096;
            let room = cx.alloc(PIECE);
            while room != 0 && all.len() < FILE_MOST {
                let n = cx.m.system(Sys::ReadFile, [room, 1, PIECE, h]).min(PIECE);
                if n == 0 {
                    break;
                }
                cx.m.bytes(room, n as usize, &mut |b| all.extend_from_slice(b));
            }
            cx.free(room);
            cx.m.system(Sys::CloseFile, [h, 0, 0, 0]);
        }
        let items = Reg::from_bytes(&all);
        desk(cx, |d| {
            // (another thread may have asked meanwhile)
            if !d.reg.read {
                d.reg.read = true;
                d.reg.items = items;
            }
        });
    }
    desk(cx, |d| f(&mut d.reg))
}

/// The file written again if something changed: whether it is as it was
/// asked to be.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn keep(cx: &Cx<'_>) -> bool {
    let all = desk(cx, |d| {
        core::mem::take(&mut d.reg.changed).then(|| d.reg.bytes())
    });
    let Some(all) = all else {
        return true;
    };
    let len = all.len() as u32;
    let (room, h) = (cx.alloc(len), file(cx, "wb"));
    let mut done = room != 0 && h != 0;
    if done {
        cx.m.write(room, &all);
        done = cx.m.system(Sys::WriteFile, [room, 1, len, h]) == len;
    }
    if h != 0 {
        done &= cx.m.system(Sys::CloseFile, [h, 0, 0, 0]) == 0;
    }
    cx.free(room);
    if !done {
        // (tried again as the next key is closed)
        desk(cx, |d| d.reg.changed = true);
    }
    done
}

/// Whether the program's setup library was run already (`now` false), or
/// that it was, from now on (`now` true): a key of ours among its settings,
/// which stay as it is installed over.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn was_set_up(cx: &Cx<'_>, now: bool) -> bool {
    let p: Vec<u16> = "2\\RetroPane\\Setup".encode_utf16().collect();
    let was = reg(cx, |r| {
        let was = r.at(&p, None).is_some();
        if now && !was {
            r.changed = true;
            r.items.push(Item {
                path: p,
                name: Vec::new(),
                kind: KEY,
                data: Vec::new(),
            });
        }
        was
    });
    keep(cx);
    was
}

/// Key `h` and the names below it at `sub`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn path(cx: &Cx<'_>, h: u32, sub: u32) -> Result<Vec<u16>, u32> {
    let mut p = reg(cx, |r| r.path(h)).ok_or(BAD_HANDLE)?;
    for part in cx.wide(sub).split(|&c| c == 0x5C).filter(|s| !s.is_empty()) {
        p.push(0x5C);
        p.extend(part);
    }
    if p.len() > LONGEST {
        return Err(BAD_PARAMETER);
    }
    Ok(p)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn name(cx: &Cx<'_>, at: u32) -> Result<Vec<u16>, u32> {
    let n = cx.wide(at);
    if n.len() > LONGEST {
        return Err(BAD_PARAMETER);
    }
    Ok(n)
}

/// `RegOpenKeyExW` (`make` no), `RegCreateKeyExW`: the handle, and whether
/// it was made.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn open(cx: &Cx<'_>, make: bool) -> Result<(u32, bool), u32> {
    let p = path(cx, cx.n(0), cx.n(1))?;
    reg(cx, |r| {
        let there = r.there(&p);
        if !there && !make {
            return Err(FILE_NOT_FOUND);
        }
        let h = r.open(p.clone()).ok_or(NO_MORE_ITEMS)?;
        if !there {
            r.changed = true;
            r.items.push(Item {
                path: p,
                name: Vec::new(),
                kind: KEY,
                data: Vec::new(),
            });
        }
        Ok((h, !there))
    })
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn code(r: Result<(), u32>) -> u64 {
    u64::from(r.err().unwrap_or(0))
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn open_key(cx: &Cx<'_>) -> u64 {
    code(open(cx, false).map(|(h, _)| cx.put(cx.n(4), &[h])))
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn create_key(cx: &Cx<'_>) -> u64 {
    code(open(cx, true).map(|(h, made)| {
        cx.put(cx.n(7), &[h]);
        // (made new: 1; it was there: 2)
        cx.put(cx.n(8), &[if made { 1 } else { 2 }]);
    }))
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn close_key(cx: &Cx<'_>) -> u64 {
    let h = cx.n(0);
    let known = reg(cx, |r| {
        let known = r.path(h).is_some();
        if let Some(o) = r.opens.get_mut(h.wrapping_sub(OPENED) as usize) {
            *o = None;
        }
        known
    });
    keep(cx);
    if known { 0 } else { u64::from(BAD_HANDLE) }
}

/// `kind`, `data` and its length given back to the three places a program
/// asks for them at, each of which may be null.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn give(cx: &Cx<'_>, (kind, data): &(u32, Vec<u8>), to: [u32; 3]) -> Result<(), u32> {
    let [kind_at, data_at, len_at] = to;
    cx.put(kind_at, &[*kind]);
    if len_at == 0 {
        return if data_at == 0 {
            Ok(())
        } else {
            Err(BAD_PARAMETER)
        };
    }
    let room = cx.word(len_at);
    cx.put(len_at, &[data.len() as u32]);
    if data_at != 0 {
        if (room as usize) < data.len() {
            return Err(MORE_DATA);
        }
        cx.m.write(data_at, data);
    }
    Ok(())
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn query(cx: &Cx<'_>) -> u64 {
    let got = || {
        let (p, n) = (path(cx, cx.n(0), 0)?, name(cx, cx.n(1))?);
        let v = reg(cx, |r| {
            let i = &r.items[r.at(&p, Some(&n))?];
            Some((i.kind, i.data.clone()))
        });
        give(cx, &v.ok_or(FILE_NOT_FOUND)?, [cx.n(3), cx.n(4), cx.n(5)])
    };
    code(got())
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn set(cx: &Cx<'_>) -> u64 {
    let done = || {
        let (p, n) = (path(cx, cx.n(0), 0)?, name(cx, cx.n(1))?);
        let (kind, from, len) = (cx.n(3), cx.n(4), cx.n(5) as usize);
        if len > LARGEST || kind == KEY || (from == 0 && len != 0) {
            return Err(BAD_PARAMETER);
        }
        let mut data = alloc::vec![0; len];
        cx.m.read(from, &mut data);
        reg(cx, |r| match r.at(&p, Some(&n)) {
            // (the same again is no change: nothing to write)
            Some(k) if r.items[k].kind == kind && r.items[k].data == data => {}
            Some(k) => {
                r.changed = true;
                r.items[k].kind = kind;
                r.items[k].data = data;
            }
            None => {
                r.changed = true;
                r.items.push(Item {
                    path: p,
                    name: n,
                    kind,
                    data,
                });
            }
        });
        Ok(())
    };
    code(done())
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn delete_value(cx: &Cx<'_>) -> u64 {
    let done = || {
        let (p, n) = (path(cx, cx.n(0), 0)?, name(cx, cx.n(1))?);
        reg(cx, |r| {
            let k = r.at(&p, Some(&n)).ok_or(FILE_NOT_FOUND)?;
            r.items.remove(k);
            // (its key stays, empty)
            if r.at(&p, None).is_none() && p.len() > 1 {
                r.items.push(Item {
                    path: p,
                    name: Vec::new(),
                    kind: KEY,
                    data: Vec::new(),
                });
            }
            r.changed = true;
            Ok(())
        })
    };
    code(done())
}

/// `RegDeleteKeyW`: on Windows CE what is below it goes too.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn delete_key(cx: &Cx<'_>) -> u64 {
    let done = || {
        let p = path(cx, cx.n(0), cx.n(1))?;
        reg(cx, |r| {
            let had = r.items.len();
            if p.len() > 1 {
                r.items.retain(|i| !within(&i.path, &p));
            }
            if r.items.len() == had {
                return Err(FILE_NOT_FOUND);
            }
            r.changed = true;
            Ok(())
        })
    };
    code(done())
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn enum_value(cx: &Cx<'_>) -> u64 {
    let got = || {
        let p = path(cx, cx.n(0), 0)?;
        let v = reg(cx, |r| {
            let mut all = r
                .items
                .iter()
                .filter(|i| i.kind != KEY && same(&i.path, &p));
            let i = all.nth(cx.n(1) as usize)?;
            Some((i.name.clone(), (i.kind, i.data.clone())))
        });
        let (n, v) = v.ok_or(NO_MORE_ITEMS)?;
        put_name(cx, &n)?;
        give(cx, &v, [cx.n(5), cx.n(6), cx.n(7)])
    };
    code(got())
}

/// The name for the two that list: arguments 2 and 3 are its place and room.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn put_name(cx: &Cx<'_>, n: &[u16]) -> Result<(), u32> {
    let room = cx.word(cx.n(3)) as usize;
    if room <= n.len() {
        return Err(MORE_DATA);
    }
    cx.put_wide(cx.n(2), room, n);
    cx.put(cx.n(3), &[n.len() as u32]);
    Ok(())
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn enum_key(cx: &Cx<'_>) -> u64 {
    let got = || {
        let p = path(cx, cx.n(0), 0)?;
        let n = reg(cx, |r| {
            let mut seen: Vec<&[u16]> = Vec::new();
            for i in r.items.iter().filter(|i| within(&i.path, &p)) {
                let below = i.path.get(p.len() + 1..).unwrap_or(&[]);
                let one = below.split(|&c| c == 0x5C).next().unwrap_or(&[]);
                if !one.is_empty() && !seen.iter().any(|s| same(s, one)) {
                    seen.push(one);
                }
            }
            seen.get(cx.n(1) as usize).map(|s| s.to_vec())
        });
        put_name(cx, &n.ok_or(NO_MORE_ITEMS)?)
    };
    code(got())
}

/// `RegQueryInfoKeyW`: a key; its class's place and room; 0; then where go
/// how many keys are below it, their longest name, their classes', how many
/// values, their longest name, their most bytes, and two not kept here.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn about_key(cx: &Cx<'_>) -> u64 {
    let got = || {
        let p = path(cx, cx.n(0), 0)?;
        let all = reg(cx, |r| {
            let (mut n, mut longest) = ([0u32; 2], [0usize; 3]);
            let mut seen: Vec<&[u16]> = Vec::new();
            for i in r.items.iter().filter(|i| within(&i.path, &p)) {
                let below = i.path.get(p.len() + 1..).unwrap_or(&[]);
                let one = below.split(|&c| c == 0x5C).next().unwrap_or(&[]);
                if one.is_empty() {
                    if i.kind != KEY {
                        n[1] += 1;
                        longest[1] = longest[1].max(i.name.len());
                        longest[2] = longest[2].max(i.data.len());
                    }
                } else if !seen.iter().any(|s| same(s, one)) {
                    seen.push(one);
                    n[0] += 1;
                    longest[0] = longest[0].max(one.len());
                }
            }
            let [k, v, d] = longest.map(|l| l as u32);
            [n[0], k, 0, n[1], v, d, 0]
        });
        if cx.n(2) != 0 {
            cx.put_wide(cx.n(1), 1, &[]);
            cx.put(cx.n(2), &[0]);
        }
        for (k, v) in all.iter().enumerate() {
            cx.put(cx.n(4 + k as u32), &[*v]);
        }
        cx.put(cx.n(11), &[0, 0]);
        Ok(())
    };
    code(got())
}

library!(small rp_ce_api::Dll::Coredll, LIST, FUNS, 0, {
    "RegQueryInfoKeyW" => about_key,
    "RegOpenKeyExW" => open_key,
    "RegCreateKeyExW" => create_key,
    "RegCloseKey" => close_key,
    "RegQueryValueExW" => query,
    "RegSetValueExW" => set,
    "RegDeleteValueW" => delete_value,
    "RegDeleteKeyW" => delete_key,
    "RegEnumValueW" => enum_value,
    "RegEnumKeyExW" => enum_key,
    "RegFlushKey" => |c| u64::from(!keep(c)),
});

#[cfg(test)]
mod tests {
    use super::super::Machine;
    use super::super::pretend::Pretend;
    use super::*;

    const HKCU: u32 = ROOTS + 1;

    fn create(p: &Pretend, sub: &str) -> (u32, u32) {
        let (s, to) = (p.wide(sub), p.room(8));
        let a = [HKCU, s, 0, 0, 0, 0, 0, to, to + 4];
        assert_eq!(p.core("RegCreateKeyExW", &a), 0);
        (p.word(to), p.word(to + 4))
    }

    fn put(p: &Pretend, h: u32, name: &str, data: &[u8]) {
        let (n, d) = (p.wide(name), p.put(data));
        let a = [h, n, 0, 3, d, data.len() as u32];
        assert_eq!(p.core("RegSetValueExW", &a), 0);
    }

    fn get(p: &Pretend, h: u32, name: &str, room: u32) -> (u32, Vec<u8>, u32) {
        let (n, d, l) = (p.wide(name), p.room(64), p.put(&room.to_le_bytes()));
        let r = p.core("RegQueryValueExW", &[h, n, 0, 0, d, l]);
        let mut b = vec![0; if r == 0 { p.word(l) as usize } else { 0 }];
        p.read(d, &mut b);
        (r, b, p.word(l))
    }

    #[test]
    fn a_value_is_kept_and_found_whatever_its_case() {
        let p = Pretend::new();
        let (h, how) = create(&p, "Software\\Celeris\\VPool");
        assert_eq!(how, 1);
        put(&p, h, "Volume", &[7, 0, 0, 0]);
        let (again, how) = create(&p, "SOFTWARE\\celeris\\vpool\\");
        assert_eq!(how, 2);
        assert_eq!(get(&p, again, "VOLUME", 4), (0, vec![7, 0, 0, 0], 4));
        // too little room: how much it needs; not there; no such key
        assert_eq!(get(&p, again, "volume", 3), (MORE_DATA, vec![], 4));
        assert_eq!(get(&p, again, "other", 4).0, FILE_NOT_FOUND);
        assert_eq!(get(&p, 77, "volume", 4).0, BAD_HANDLE);
        let (s, to) = (p.wide("Software\\Cel"), p.room(4));
        let open = p.core("RegOpenKeyExW", &[HKCU, s, 0, 0, to]);
        assert_eq!(open, FILE_NOT_FOUND);
    }

    #[test]
    fn it_is_read_once_and_written_only_when_changed() {
        let p = Pretend::new();
        let (h, _) = create(&p, "Software\\Game");
        put(&p, h, "Level", &[3]);
        p.core("RegCloseKey", &[h]);
        assert_eq!((p.opened.get(), p.kept.borrow().is_empty()), (2, false));
        // the same value again, read and closed: the card isn't touched
        let (h, _) = create(&p, "Software\\Game");
        put(&p, h, "Level", &[3]);
        assert_eq!(get(&p, h, "Level", 1).1, [3]);
        p.core("RegCloseKey", &[h]);
        assert_eq!(p.opened.get(), 2);
        // another day
        let next = Pretend::new();
        *next.kept.borrow_mut() = p.kept.borrow().clone();
        let (h, how) = create(&next, "software\\game");
        assert_eq!((how, get(&next, h, "Level", 9).1), (2, vec![3]));
    }

    #[test]
    fn a_damaged_file_gives_what_is_whole_and_never_stops_a_program() {
        let p = Pretend::new();
        let (h, _) = create(&p, "Software\\Game");
        put(&p, h, "Level", &[3]);
        p.core("RegCloseKey", &[h]);
        let good = p.kept.borrow().clone();
        for cut in 0..good.len() {
            assert!(Reg::from_bytes(&good[..cut]).len() < 2, "{cut}");
            let mut b = good.clone();
            b[cut] = 0xFF;
            let _ = Reg::from_bytes(&b);
        }
        assert_eq!(Reg::from_bytes(&good).len(), 2);
    }

    #[test]
    fn keys_and_values_are_listed_and_taken_away() {
        let p = Pretend::new();
        let (h, _) = create(&p, "Software");
        for s in ["Software\\One\\Deep", "Software\\Two", "Software\\one"] {
            create(&p, s);
        }
        put(&p, h, "V", &[1]);
        let name = |f: &str, k: u32| {
            let (to, n) = (p.room(64), p.put(&32u32.to_le_bytes()));
            let r = p.core(f, &[h, k, to, n, 0, 0, 0, 0]);
            let cx = Cx::new(&p, 0);
            (r, String::from_utf16(&cx.wide(to)).expect("a name"))
        };
        assert_eq!(name("RegEnumKeyExW", 0), (0, "One".into()));
        assert_eq!(name("RegEnumKeyExW", 1), (0, "Two".into()));
        assert_eq!(name("RegEnumKeyExW", 2).0, NO_MORE_ITEMS);
        assert_eq!(name("RegEnumValueW", 0), (0, "V".into()));
        assert_eq!(name("RegEnumValueW", 1).0, NO_MORE_ITEMS);
        let one = p.wide("One");
        assert_eq!(p.core("RegDeleteKeyW", &[h, one]), 0);
        assert_eq!(p.core("RegDeleteKeyW", &[h, one]), FILE_NOT_FOUND);
        assert_eq!(name("RegEnumKeyExW", 0), (0, "Two".into()));
        let v = p.wide("v");
        assert_eq!(p.core("RegDeleteValueW", &[h, v]), 0);
        assert_eq!(p.core("RegDeleteValueW", &[h, v]), FILE_NOT_FOUND);
    }
}
