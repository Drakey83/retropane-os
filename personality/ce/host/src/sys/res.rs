//! What a program carries in its own file: strings, bitmaps, its marks.
//!
//! Rule 0. Windows CE finds a resource in the file system's process and
//! maps it. The image is in the program's memory already, so each is found
//! there: a walk of three short lists, nothing copied.

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::draw::Picture;
use super::{Cx, gdi, library};

/// Where a program lies (`crate::load`'s): module 0.
const BASE: u32 = 0x1_0000;
/// A list's word that points at a further list, or at a name.
const FAR: u32 = 1 << 31;
/// `ERROR_RESOURCE_NAME_NOT_FOUND`.
const NOT_FOUND: u32 = 1814;

/// Data directory 2 of the image at `base`: where its resources start.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn root(cx: &Cx<'_>, base: u32) -> Option<u32> {
    let pe = base + cx.word(base + 0x3C);
    let at = cx.word(pe + 24 + 96 + 16);
    (cx.half(base) == 0x5A4D && at != 0).then_some(base + at)
}

/// The program's lowest system, as its file says: 4.20 is `(4, 20)`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn system(cx: &Cx<'_>, base: u32) -> (u16, u16) {
    let at = base + cx.word(base + 0x3C) + 24 + 48;
    (cx.half(at), cx.half(at + 2))
}

/// A name as resources have it: a number, or letters.
enum Name {
    Number(u32),
    Letters(Vec<u16>),
}

impl Name {
    /// As a program gives it: a number under 0x1_0000, `#123`, or letters.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn new(cx: &Cx<'_>, at: u32) -> Self {
        if at >> 16 == 0 {
            return Self::Number(at);
        }
        let mut s = cx.wide(at);
        if s.first() == Some(&0x23) {
            let of = |n: u32, &c: &u16| n * 10 + u32::from(c.wrapping_sub(0x30) % 10);
            return Self::Number(s[1..].iter().take(5).fold(0, of));
        }
        upper(&mut s);
        Self::Letters(s)
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn is(&self, cx: &Cx<'_>, root: u32, said: u32) -> bool {
        match self {
            Self::Number(n) => said == *n,
            Self::Letters(s) if said & FAR != 0 => {
                let at = root + (said & !FAR);
                let n = u32::from(cx.half(at));
                let mut have: Vec<u16> = (0..n).map(|k| cx.half(at + 2 + 2 * k)).collect();
                upper(&mut have);
                have == *s
            }
            Self::Letters(_) => false,
        }
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn upper(s: &mut [u16]) {
    for c in s {
        if (0x61..0x7B).contains(c) {
            *c -= 0x20;
        }
    }
}

/// The first of list `at` that `wanted` says yes to: what it points at.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn pick(cx: &Cx<'_>, at: u32, wanted: impl Fn(u32) -> bool) -> Option<u32> {
    let n = u32::from(cx.half(at + 12)) + u32::from(cx.half(at + 14));
    let entry = |k| cx.words::<2>(at + 16 + 8 * k);
    (0..n).map(entry).find(|e| wanted(e[0])).map(|e| e[1])
}

/// Resource `name` of `kind` in the image at `base`, the first of its
/// languages: where its place and size are said.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn find(cx: &Cx<'_>, base: u32, kind: &Name, name: &Name) -> Option<u32> {
    let root = root(cx, base)?;
    let mut at = root;
    for n in [kind, name] {
        let to = pick(cx, at, |said| n.is(cx, root, said))?;
        at = (to & FAR != 0).then_some(root + (to & !FAR))?;
    }
    let to = pick(cx, at, |_| true)?;
    (to & FAR == 0).then_some(root + to)
}

/// Whether the program draws for the screen as it is; one that doesn't is
/// for 240 by 320, and is shown twice as large (Windows Mobile's own rule:
/// made for 4.20 or older, and no `HI_RES_AWARE`).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn sees_all(cx: &Cx<'_>) -> bool {
    let mark = Name::Letters("HI_RES_AWARE".encode_utf16().collect());
    let kind = Name::Letters("CEUX".encode_utf16().collect());
    system(cx, BASE) > (4, 20) || find(cx, BASE, &kind, &mark).is_some()
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn module(cx: &Cx<'_>) -> u32 {
    match cx.n(0) {
        0 => BASE,
        m => m,
    }
}

/// Where resource `name` of number `kind` lies in `module` (0: the
/// program), and its length.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn place(cx: &Cx<'_>, module: u32, kind: u32, name: u32) -> Option<(u32, u32)> {
    let base = if module == 0 { BASE } else { module };
    let at = find(cx, base, &Name::Number(kind), &Name::new(cx, name))?;
    Some((base + cx.word(at), cx.word(at + 4)))
}

/// The same, its kind by letters.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn named(cx: &Cx<'_>, module: u32, kind: &str, name: u32) -> Option<(u32, u32)> {
    let base = if module == 0 { BASE } else { module };
    let kind = Name::Letters(kind.encode_utf16().collect());
    let at = find(cx, base, &kind, &Name::new(cx, name))?;
    Some((base + cx.word(at), cx.word(at + 4)))
}

/// String `id` of `module`; none: empty.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn words(cx: &Cx<'_>, module: u32, id: u32) -> Vec<u16> {
    const STRINGS: u32 = 6;
    let Some((mut at, _)) = place(cx, module, STRINGS, (id >> 4) + 1) else {
        return Vec::new();
    };
    for _ in 0..id & 15 {
        at += 2 + 2 * u32::from(cx.half(at));
    }
    let n = u32::from(cx.half(at));
    (0..n).map(|k| cx.half(at + 2 + 2 * k)).collect()
}

/// `FindResourceW`: a module, a name, a kind.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn find_resource(cx: &Cx<'_>) -> u64 {
    let (name, kind) = (Name::new(cx, cx.n(1)), Name::new(cx, cx.n(2)));
    let at = find(cx, module(cx), &kind, &name);
    if at.is_none() {
        cx.m.error(NOT_FOUND);
    }
    at.map_or(0, u64::from)
}

/// `LoadStringW`: a module, a number, where to, its room (null: where the
/// string itself is). Sixteen strings lie together.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn string(cx: &Cx<'_>) -> u64 {
    const STRINGS: u32 = 6;
    let (id, to, room) = (cx.n(1), cx.n(2), cx.n(3) as usize);
    let block = Name::Number((id >> 4) + 1);
    let Some(at) = find(cx, module(cx), &Name::Number(STRINGS), &block) else {
        cx.m.error(NOT_FOUND);
        return 0;
    };
    let mut at = module(cx) + cx.word(at);
    for _ in 0..id & 15 {
        at += 2 + 2 * u32::from(cx.half(at));
    }
    let n = u32::from(cx.half(at));
    if to == 0 {
        return if n == 0 { 0 } else { u64::from(at + 2) };
    }
    let s: Vec<u16> = (0..n).map(|k| cx.half(at + 2 + 2 * k)).collect();
    cx.put_wide(to, room, &s) as u64
}

/// `LoadBitmapW`: a copy, which the program may draw on.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn bitmap(cx: &Cx<'_>) -> u64 {
    u64::from(bitmap_of(cx, module(cx), cx.n(1)))
}

/// The bitmap `name` says in `module` (0: the program), a copy; 0: none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn bitmap_of(cx: &Cx<'_>, module: u32, name: u32) -> u32 {
    const BITMAPS: u32 = 2;
    let module = if module == 0 { BASE } else { module };
    let name = Name::new(cx, name);
    let made = find(cx, module, &Name::Number(BITMAPS), &name).and_then(|at| {
        let info = module + cx.word(at);
        let from = gdi::picture(cx, info, 0)?;
        // (the pixels lie after the header and its colors)
        let more = match from.colors.len() {
            0 if cx.word(info + 16) == 3 => 12,
            n => 4 * n as u32,
        };
        let bits = info + cx.word(info) + more;
        let len = from.pitch * from.h.unsigned_abs();
        let at = cx.alloc(len);
        (at != 0).then(|| {
            cx.m.copy(at, bits, len);
            gdi::keep(
                cx,
                Picture {
                    at,
                    ours: true,
                    ..from
                },
            )
        })
    });
    if made.is_none() {
        cx.m.error(NOT_FOUND);
    }
    made.unwrap_or(0)
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "FindResourceW" => find_resource,
    // (where it lies is all there is to it)
    "LoadResource" => |c| if c.n(1) == 0 { 0 } else { u64::from(module(c) + c.word(c.n(1))) },
    "SizeofResource" => |c| if c.n(1) == 0 { 0 } else { u64::from(c.word(c.n(1) + 4)) },
    "LoadStringW" => string,
    "LoadBitmapW" => bitmap,
    "LoadImageW" => |c| if c.n(2) == 0 { bitmap(c) } else { 0 },
});

#[cfg(test)]
mod tests {
    use super::super::pretend::Pretend;
    use super::*;

    /// An image with string 17 "Eight", and the mark if `mark`.
    fn image(p: &Pretend, minor: u16, mark: bool) -> u32 {
        let mut b = vec![0u8; 0x400];
        let mut w = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        w(0, 0x5A4D);
        w(0x3C, 0x40);
        w(0x40 + 24 + 48, u32::from(minor) << 16 | 4);
        w(0x40 + 24 + 96 + 16, 0x100);
        let r = 0x100;
        // kinds: letters first, then numbers, as linkers lay them
        w(r + 12, if mark { 0x1_0001 } else { 0x1_0000 });
        let mut at = r + 16;
        if mark {
            w(at, FAR | 0x200);
            w(at + 4, FAR | 0x80);
            at += 8;
            w(r + 0x80 + 12, 1);
            w(r + 0x80 + 16, FAR | 0x210);
            w(r + 0x80 + 20, FAR | 0xA0);
            w(r + 0xA0 + 12, 0x1_0000);
            w(r + 0xA0 + 20, 0xC0);
        }
        w(at, 6);
        w(at + 4, FAR | 0x30);
        w(r + 0x30 + 12, 0x1_0000);
        w(r + 0x30 + 16, 2);
        w(r + 0x30 + 20, FAR | 0x50);
        w(r + 0x50 + 12, 0x1_0000);
        w(r + 0x50 + 16, 0x409);
        w(r + 0x50 + 20, 0x70);
        w(r + 0x70, 0x380);
        w(r + 0x74, 14);
        let mut s = |at: usize, t: &str| {
            let all = [t.len() as u16].into_iter().chain(t.encode_utf16());
            for (k, c) in all.enumerate() {
                b[at + 2 * k..at + 2 * k + 2].copy_from_slice(&c.to_le_bytes());
            }
        };
        s(r + 0x200, "CEUX");
        s(r + 0x210, "HI_RES_AWARE");
        // (string 16 is empty, 17 is it)
        s(0x382, "Eight");
        p.put(&b)
    }

    #[test]
    fn a_string_is_found_by_its_number() {
        let p = Pretend::new();
        let m = image(&p, 20, true);
        let to = p.room(32);
        assert_eq!(p.core("LoadStringW", &[m, 17, to, 16]), 5);
        assert_eq!(
            Cx::new(&p, to).wide(to),
            "Eight".encode_utf16().collect::<Vec<_>>()
        );
        assert_eq!(p.core("LoadStringW", &[m, 17, to, 3]), 2);
        assert_eq!(p.core("LoadStringW", &[m, 99, to, 16]), 0);
        let h = p.core("FindResourceW", &[m, p.wide("#2"), 6]);
        assert_eq!(p.core("SizeofResource", &[m, h]), 14);
        assert_eq!(p.core("LoadResource", &[m, h]), m + 0x380);
    }

    #[test]
    fn the_mark_and_the_system_say_how_large_its_screen_is() {
        let p = Pretend::new();
        let find = |m| {
            let kind = Name::new(&Cx::new(&p, m), p.wide("ceux"));
            let name = Name::new(&Cx::new(&p, m), p.wide("hi_res_aware"));
            find(&Cx::new(&p, m), m, &kind, &name).is_some()
        };
        assert!(find(image(&p, 20, true)));
        assert!(!find(image(&p, 20, false)));
        let m = image(&p, 21, false);
        assert_eq!(system(&Cx::new(&p, m), m), (4, 21));
    }
}
