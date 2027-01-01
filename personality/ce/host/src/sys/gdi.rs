//! Drawing, as a program calls it, on the screen and on bitmaps.
//!
//! Rule 0. Windows Mobile draws a window's every call straight on the glass,
//! in another process. Here a call draws on a picture in the program's own
//! memory with no process crossed, a plain copy is a `memmove` a row, and
//! the screen gets what changed, once, as the program rests ([`show`]).

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::desk::{Screen, desk};
use super::draw::{
    self, COPY, Dc, Font, HOLES, Object, On, PATTERN, Picture, color, color_ref, mix, needs_source,
};
use super::user::{put_rect, rect};
use super::{Cx, Sys, letters, library};
use crate::windows::Rect;

const BAD: u32 = 6;

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn int(v: i32) -> u64 {
    u64::from(v.cast_unsigned())
}

/// The things every program finds ready (`GetStockObject`): their handles
/// say which. A closed one stays.
const STOCK: u32 = 0xCD80_0000;
/// The system's own brushes, by their colors' numbers.
const SYSTEM: u32 = 0xCD90_0000;

/// The system's colors, `GetSysColor`'s order: Windows Mobile's defaults,
/// which programs draw their own parts to match.
const COLORS: [u32; 29] = [
    0xC0C0C0, 0x808080, 0x800000, 0x808080, 0xFFFFFF, 0xFFFFFF, 0, 0, 0, 0xFFFFFF, 0xC0C0C0,
    0xC0C0C0, 0x808080, 0x800000, 0xFFFFFF, 0xC0C0C0, 0x808080, 0x808080, 0, 0xC0C0C0, 0xFFFFFF, 0,
    0xC0C0C0, 0, 0xE1FFFF, 0xC0C0C0, 0xC0C0C0, 0, 0,
];

/// The color of the system's number `k` (its marking bit may be set).
fn system_color(k: u32) -> u32 {
    COLORS.get((k & 0xFF) as usize).copied().unwrap_or(0)
}

/// The system's own things, by handle.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn standing(h: u32) -> Option<Object> {
    if h & 0xFFFF_FF00 == SYSTEM {
        return Some(Object::Brush(Some(system_color(h))));
    }
    Some(match h.checked_sub(STOCK)? {
        0 => Object::Brush(Some(0xFF_FFFF)),
        1 => Object::Brush(Some(0xC0_C0C0)),
        2 => Object::Brush(Some(0x80_8080)),
        3 => Object::Brush(Some(0x40_4040)),
        4 => Object::Brush(Some(0)),
        5 => Object::Brush(None),
        6 => Object::Pen(Some((0xFF_FFFF, 1))),
        7 => Object::Pen(Some((0, 1))),
        8 => Object::Pen(None),
        13 | 17 => Object::Font(Font::default()),
        _ => return None,
    })
}

/// The thing `h` stands for.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn thing(cx: &Cx<'_>, h: u32) -> Option<Object> {
    standing(h).or_else(|| desk(cx, |d| d.objects.get(h).cloned()))
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn dc_of(cx: &Cx<'_>, h: u32) -> Option<Dc> {
    desk(cx, |d| match d.objects.get(h) {
        Some(Object::Dc(dc)) => Some(*dc),
        _ => None,
    })
}

/// `f` with context `h`, to change.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn change<R: Default>(cx: &Cx<'_>, h: u32, f: impl FnOnce(&mut Dc) -> R) -> R {
    let got = desk(cx, |d| match d.objects.get_mut(h) {
        Some(Object::Dc(dc)) => Some(f(dc)),
        _ => None,
    });
    got.unwrap_or_else(|| {
        cx.m.error(BAD);
        R::default()
    })
}

/// Bytes of nothing before the screen's memory and after it. On Windows
/// Mobile the display's own memory goes on there, so a game that draws a row
/// too many harms nothing and nobody knew: Pocket Duke3D does at every frame
/// (960 bytes past the last, measured 2026-12-29), and here they fell on its
/// sound's buffers. Four rows of the larger screen.
const SPARE: u32 = 4 * 960;

/// The screen there, made the first time.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn screen(cx: &Cx<'_>) -> Screen {
    let s = desk(cx, |d| d.screen);
    if s.at != 0 {
        return s;
    }
    let (w, h) = cx.m.screen();
    let len = (w * h * 2).cast_unsigned();
    let room = cx.alloc(len + 2 * SPARE);
    if room == 0 {
        cx.m.exit(0xCE00_0004);
    }
    let at = room + SPARE;
    cx.m.system(Sys::Set, [at, 0, len, 0]);
    let made = Screen { at, w, h };
    // (another thread may have come first)
    let kept = desk(cx, |d| {
        if d.screen.at == 0 {
            d.screen = made;
        }
        d.screen
    });
    if kept.at != at {
        cx.free(room);
    }
    kept
}

/// What changed on the screen put on the glass.
pub fn show(cx: &Cx<'_>) {
    sent(cx);
    cx.m.down();
}

/// The same, and it may still be on its way: for a program that says before
/// it draws again, or waits a good while.
pub fn sent(cx: &Cx<'_>) {
    let (s, part, runs) = desk(cx, |d| d.due());
    if !part.is_empty() {
        for r in runs {
            cx.m.show(s, r);
        }
        super::fps::flat(cx, s, part);
        cx.m.seen();
    }
}

/// The same for a program that doesn't come to rest: what it drew is seen
/// 30 times a second at least.
pub fn show_if_due(cx: &Cx<'_>) {
    const MOST: u32 = 33;
    if desk(cx, |d| d.changed.is_empty()) {
        return;
    }
    let now = super::user::now(cx);
    let due = desk(cx, |d| {
        let due = now.wrapping_sub(d.shown) >= MOST;
        if due {
            d.shown = now;
        }
        due
    });
    if due {
        show(cx);
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn open(cx: &Cx<'_>, on: On) -> u32 {
    let dc = Dc {
        on,
        brush: STOCK,
        pen: STOCK + 7,
        font: STOCK + 13,
        ink: 0,
        paper: 0xFF_FFFF,
        clear: false,
        align: 0,
        rop2: 13,
        at: (0, 0),
        zero: (0, 0),
        clip: None,
        within: None,
        holes: [Rect::default(); HOLES],
    };
    desk(cx, |d| d.objects.open(Object::Dc(dc)))
}

/// A context for window `h`'s inside.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn open_window(cx: &Cx<'_>, h: u32) -> u32 {
    screen(cx);
    open(cx, On::Window(h))
}

/// The same to paint `part` of it alone.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn open_within(cx: &Cx<'_>, h: u32, part: Rect) -> u32 {
    let dc = open_window(cx, h);
    change(cx, dc, |d| d.within = Some(part));
    dc
}

/// A context done with.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn close(cx: &Cx<'_>, dc: u32) {
    desk(cx, |d| {
        d.saved.retain(|s| s.0 != dc);
        d.objects.close(dc)
    });
}

/// `SaveDC`: how many of it are kept now.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn save(cx: &Cx<'_>) -> u64 {
    let h = cx.n(0);
    let kept = desk(cx, |d| {
        let Some(&Object::Dc(dc)) = d.objects.get(h) else {
            return None;
        };
        d.saved.push((h, dc));
        Some(d.saved.iter().filter(|s| s.0 == h).count() as u64)
    });
    kept.unwrap_or_else(|| {
        cx.m.error(BAD);
        0
    })
}

/// `RestoreDC`: a context, and which: the n-th kept, or with a minus the
/// n-th last. Those kept after it are gone.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn restore(cx: &Cx<'_>) -> u64 {
    let (h, which) = (cx.n(0), cx.i(1));
    desk(cx, |d| {
        let kept = d.saved.iter().filter(|s| s.0 == h).count() as i32;
        let n = if which < 0 {
            kept.saturating_add(which)
        } else {
            which - 1
        };
        if !(0..kept).contains(&n) {
            return 0;
        }
        let dc = d
            .saved
            .iter()
            .filter(|s| s.0 == h)
            .nth(n as usize)
            .map(|s| s.1);
        let mut seen = 0;
        d.saved.retain(|s| {
            seen += i32::from(s.0 == h);
            s.0 != h || seen <= n
        });
        match (d.objects.get_mut(h), dc) {
            (Some(Object::Dc(to)), Some(dc)) => {
                *to = dc;
                1
            }
            _ => 0,
        }
    })
}

/// Where a context's drawing goes: the picture, its zero on it, and the
/// parts of it that may be drawn on.
struct Place {
    on: Picture,
    zero: (i32, i32),
    parts: Vec<Rect>,
    screen: bool,
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn place(cx: &Cx<'_>, h: u32) -> Option<(Dc, Place)> {
    let got = desk(cx, |d| {
        let Some(Object::Dc(dc)) = d.objects.get(h) else {
            return None;
        };
        let dc = *dc;
        let mut p = match dc.on {
            On::Window(w) | On::Frame(w) => {
                let s = d.screen;
                let (l, t, parts) = if w == 0 {
                    (0, 0, alloc::vec![d.whole()])
                } else {
                    let (f, i) = d.windows.place(w)?;
                    if matches!(dc.on, On::Frame(_)) {
                        (f.l, f.t, d.seen_whole(w))
                    } else {
                        (i.l, i.t, d.seen(w))
                    }
                };
                Place {
                    on: Picture {
                        at: s.at,
                        w: s.w,
                        h: s.h,
                        pitch: Picture::pitch_of(s.w, 16),
                        bits: 16,
                        ..Picture::default()
                    },
                    zero: (l, t),
                    parts,
                    screen: true,
                }
            }
            On::Memory(b) => {
                let Some(Object::Bitmap(on)) = d.objects.get(b) else {
                    return None;
                };
                Place {
                    parts: alloc::vec![on.bounds()],
                    on: on.clone(),
                    zero: (0, 0),
                    screen: false,
                }
            }
        };
        let own = dc.within.map(|r| r.by(p.zero.0, p.zero.1));
        p.zero = (p.zero.0 + dc.zero.0, p.zero.1 + dc.zero.1);
        let clip = dc.clip.map(|c| c.by(p.zero.0, p.zero.1));
        for c in own.into_iter().chain(clip) {
            for r in &mut p.parts {
                *r = r.both(c);
            }
            p.parts.retain(|r| !r.is_empty());
        }
        for h in dc.holes.iter().filter(|h| !h.is_empty()) {
            super::desk::cut(&mut p.parts, h.by(p.zero.0, p.zero.1));
        }
        Some((dc, p))
    });
    if got.is_none() {
        cx.m.error(BAD);
    }
    got
}

/// `r` of `p` was drawn on.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn touched(cx: &Cx<'_>, p: &Place, r: Rect) {
    if p.screen {
        desk(cx, |d| d.touch(r));
    }
}

/// One row of a picture, `len` pixels from `x`, given to `f` as bytes that
/// start at the row.
fn row(cx: &Cx<'_>, p: &Picture, y: i32, f: &mut dyn FnMut(&mut [u8])) {
    cx.m.bytes(p.row(y), p.pitch as usize, f);
}

/// `r` (in the context's numbers) filled with one color.
fn fill(cx: &Cx<'_>, p: &Place, r: Rect, c: u16) {
    let r = r.by(p.zero.0, p.zero.1);
    for part in &p.parts {
        let b = part.both(r);
        if b.is_empty() {
            continue;
        }
        let line = alloc::vec![c; (b.r - b.l) as usize];
        for y in b.t..b.b {
            row(cx, &p.on, y, &mut |bytes| {
                p.on.pack(bytes, b.l as usize, &line)
            });
        }
        touched(cx, p, b);
    }
}

/// `r` with a pattern put on what is there, as `way` says.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn pattern(cx: &Cx<'_>, p: &Place, r: Rect, c: u16, way: u8) {
    if way == PATTERN {
        return fill(cx, p, r, c);
    }
    let r = r.by(p.zero.0, p.zero.1);
    for part in &p.parts {
        let b = part.both(r);
        if b.is_empty() {
            continue;
        }
        let mut line = alloc::vec![0; (b.r - b.l) as usize];
        for y in b.t..b.b {
            row(cx, &p.on, y, &mut |bytes| {
                p.on.unpack(bytes, b.l as usize, &mut line);
                for d in &mut line {
                    *d = mix(way, c, 0, *d);
                }
                p.on.pack(bytes, b.l as usize, &line);
            });
        }
        touched(cx, p, b);
    }
}

/// What a copy takes from where, and how.
struct Copy<'a> {
    from: &'a Picture,
    /// Where from, in the picture's own numbers; may be turned round.
    area: Rect,
    way: u8,
    /// The brush's color.
    brush: u16,
    /// This one is left out.
    key: Option<u16>,
    /// Laid through at what `AlphaBlend` says: how much of it all in the
    /// third byte, each pixel's own share in its fourth if that byte is 1.
    through: Option<u32>,
}

/// `s` over `d`: `all` of 255 parts of it, `own` its own share (`s` has that
/// in it already, as Windows has it).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn laid(s: u16, d: u16, all: u32, own: u32) -> u16 {
    let left = 255 - own * all / 255;
    let part = |shift: u32, most: u32| {
        let of = |c: u16| u32::from(c) >> shift & most;
        ((of(s) * all + of(d) * left + 127) / 255).min(most) << shift
    };
    (part(0, 31) | part(5, 63) | part(11, 31)) as u16
}

/// `c` put on `to` (in the context's numbers), made larger or smaller to it.
fn copy(cx: &Cx<'_>, p: &Place, to: Rect, c: &Copy<'_>) {
    let to = to.by(p.zero.0, p.zero.1);
    let (tw, th) = (to.r - to.l, to.b - to.t);
    let (fw, fh) = (c.area.r - c.area.l, c.area.b - c.area.t);
    if tw <= 0 || th <= 0 || fw == 0 || fh == 0 {
        return;
    }
    let same = (tw, th) == (fw, fh);
    // (from the middle of each pixel, in 1/65536ths)
    let step = |f: i32, t: i32| (i64::from(f) << 16) / i64::from(t);
    let (sx, sy) = (step(fw, tw), step(fh, th));
    let at = |k: i32, s: i64| ((i64::from(k) * s + s / 2) >> 16) as i32;
    let alike = p.on.bits == 16 && c.from.bits == 16 && p.on.five == c.from.five;
    for part in &p.parts {
        let mut b = part.both(to);
        if same {
            // only what the source has
            let has = c.from.bounds().by(to.l - c.area.l, to.t - c.area.t);
            b = b.both(has);
        }
        if b.is_empty() {
            continue;
        }
        let n = (b.r - b.l) as usize;
        let (mut line, mut wide) = (alloc::vec![0u16; n], Vec::new());
        let own = c.through.is_some_and(|t| t >> 24 == 1) && c.from.bits == 32;
        let mut shares = Vec::new();
        // (a picture copied down onto itself: from the bottom)
        let down = c.from.at == p.on.at && to.t > c.area.t;
        let mut last = i32::MIN;
        for k in 0..b.b - b.t {
            let y = if down { b.b - 1 - k } else { b.t + k };
            let from = if same {
                c.area.t + y - to.t
            } else {
                c.area.t + at(y - to.t, sy)
            };
            if from < 0 || from >= c.from.h {
                continue;
            }
            if same && alike && c.way == COPY && c.key.is_none() && c.through.is_none() {
                let x = (c.area.l + b.l - to.l).cast_unsigned();
                let to = p.on.row(y) + 2 * b.l.cast_unsigned();
                let from = c.from.row(from) + 2 * x;
                let mut same = false;
                if p.screen && c.from.at != p.on.at {
                    cx.m.lend(from, 2 * n, &mut |f| {
                        cx.m.bytes(to, 2 * n, &mut |t| same = t == f);
                    });
                }
                if !same {
                    cx.m.copy(to, from, 2 * n as u32);
                }
                seen(cx, p, y, same);
                continue;
            }
            if from != last || down {
                last = from;
                if own {
                    shares.clear();
                    row(cx, c.from, from, &mut |r| {
                        shares.extend((0..n as i32).map(|k| {
                            let x = if same {
                                k + b.l - to.l
                            } else {
                                at(b.l - to.l + k, sx)
                            };
                            let x = (c.area.l + x).max(0) as usize;
                            r.get(4 * x + 3).copied().unwrap_or(0)
                        }));
                    });
                }
                if same {
                    let x = (c.area.l + b.l - to.l) as usize;
                    row(cx, c.from, from, &mut |r| c.from.unpack(r, x, &mut line));
                } else {
                    wide.resize(c.from.w as usize, 0);
                    row(cx, c.from, from, &mut |r| c.from.unpack(r, 0, &mut wide));
                    for (k, l) in line.iter_mut().enumerate() {
                        let x = c.area.l + at(b.l - to.l + k as i32, sx);
                        *l = wide.get(x.max(0) as usize).copied().unwrap_or(0);
                    }
                }
            }
            let mut same = false;
            row(cx, &p.on, y, &mut |r| {
                if c.way == COPY && c.key.is_none() && c.through.is_none() {
                    let had = r.get(2 * b.l as usize..2 * b.r as usize);
                    let is = rp_hal_mem::pixels_as_bytes(&line);
                    same = p.screen && had == Some(is);
                    if !same {
                        p.on.pack(r, b.l as usize, &line);
                    }
                    return;
                }
                let mut there = alloc::vec![0; n];
                p.on.unpack(r, b.l as usize, &mut there);
                for (k, (d, &s)) in there.iter_mut().zip(&line).enumerate() {
                    if let Some(t) = c.through {
                        let own = shares.get(k).map_or(255, |&a| a.into());
                        *d = laid(s, *d, t >> 16 & 0xFF, own);
                    } else if c.key != Some(s) {
                        *d = mix(c.way, c.brush, s, *d);
                    }
                }
                p.on.pack(r, b.l as usize, &there);
            });
            seen(cx, p, y, same);
        }
        if p.screen {
            desk(cx, |d| d.changed = d.changed.around(b));
        }
    }
}

/// Row `y` of the screen was drawn on: `same`, as it was already.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn seen(cx: &Cx<'_>, p: &Place, y: i32, same: bool) {
    if p.screen {
        let not = if same { super::desk::KNOWN } else { 0 };
        desk(cx, |d| d.drawn(y, y + 1, not));
    }
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn brush(cx: &Cx<'_>, h: u32) -> Option<u32> {
    match thing(cx, h) {
        Some(Object::Brush(c)) => c,
        _ => None,
    }
}

/// `r`, or all a context has, filled with a brush, or a system color's
/// number and one.
fn fill_with(cx: &Cx<'_>, dc: u32, r: Option<Rect>, back: u32) -> bool {
    let c = if back <= 0xFF {
        Some(system_color(back.wrapping_sub(1)))
    } else {
        brush(cx, back)
    };
    let Some((_, p)) = place(cx, dc) else {
        return false;
    };
    let all = || p.on.bounds().by(-p.zero.0, -p.zero.1);
    if let Some(c) = c {
        fill(cx, &p, r.unwrap_or_else(all), color(c));
    }
    true
}

/// A window's wiping.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn wipe(cx: &Cx<'_>, dc: u32, back: u32) {
    fill_with(cx, dc, None, back);
}

/// A rectangle from argument `i`: x, y, how wide, how high; turned round if
/// it is given so.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn box_at(cx: &Cx<'_>, i: u32) -> Rect {
    let [x, y, w, h] = cx.words::<4>(cx.at(i)).map(u32::cast_signed);
    Rect::new(x, y, x.saturating_add(w), y.saturating_add(h))
}

/// `ROP4` and `ROP3`: the byte that says the way.
const fn way(rop: u32) -> u8 {
    (rop >> 16) as u8
}

/// `BitBlt` and `StretchBlt` once their arguments are told apart.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn blt(cx: &Cx<'_>, to: Rect, from: Option<(u32, Rect)>, rop: u32, key: Option<u32>) -> u64 {
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let way = way(rop);
    let paint = color(brush(cx, dc.brush).unwrap_or(0));
    let Some((h, area)) = from.filter(|_| needs_source(way)) else {
        pattern(cx, &p, to, paint, way);
        return 1;
    };
    let Some((_, f)) = place(cx, h) else {
        return 0;
    };
    let c = Copy {
        area: area.by(f.zero.0, f.zero.1),
        from: &f.on,
        way,
        brush: paint,
        key: key.map(color),
        through: None,
    };
    copy(cx, &p, to, &c);
    1
}

/// `AlphaBlend`: `StretchBlt`'s arguments, then how it is laid.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn through(cx: &Cx<'_>) -> u64 {
    let (Some((_, p)), Some((_, f))) = (place(cx, cx.n(0)), place(cx, cx.n(5))) else {
        return 0;
    };
    let c = Copy {
        area: box_at(cx, 6).by(f.zero.0, f.zero.1),
        from: &f.on,
        way: COPY,
        brush: 0,
        key: None,
        through: Some(cx.n(10)),
    };
    copy(cx, &p, box_at(cx, 1), &c);
    1
}

/// From corner `a` to corner `b` (`GradientFill`'s), `down` or across: a
/// line at a time, each its own color.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn fade(cx: &Cx<'_>, dc: u32, down: bool, a: [u32; 4], b: [u32; 4]) {
    let Some((_, p)) = place(cx, dc) else { return };
    let i = |v: u32| v.cast_signed().clamp(-8192, 8192);
    let (a, b) = if i(a[usize::from(down)]) > i(b[usize::from(down)]) {
        (b, a)
    } else {
        (a, b)
    };
    let r = Rect::new(i(a[0]), i(a[1]), i(b[0]), i(b[1]));
    let n = if down { r.b - r.t } else { r.r - r.l };
    // (red and green in the third word, blue in the fourth's lower half)
    let of = |c: [u32; 4], k: u32| (c[2 + k as usize / 2] >> (16 * (k & 1)) & 0xFFFF) as i32 >> 8;
    for k in 0..n {
        let c = [0, 1, 2].map(|m| (of(a, m) + (of(b, m) - of(a, m)) * k / n) as u8);
        let line = if down {
            Rect::new(r.l.min(r.r), r.t + k, r.l.max(r.r), r.t + k + 1)
        } else {
            Rect::new(r.l + k, r.t.min(r.b), r.l + k + 1, r.t.max(r.b))
        };
        fill(cx, &p, line, draw::pack(c[0], c[1], c[2]));
    }
}

/// The edge of `r` turned over.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn turn_over(cx: &Cx<'_>, dc: u32, r: Rect) {
    const OVER: u8 = 0x55;
    let Some((_, p)) = place(cx, dc) else { return };
    for side in r.without(Rect::new(r.l + 1, r.t + 1, r.r - 1, r.b - 1)) {
        pattern(cx, &p, side, 0, OVER);
    }
}

/// A bitmap's header as programs and files give it, its pixels at `bits`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn picture(cx: &Cx<'_>, info: u32, bits: u32) -> Option<Picture> {
    const FIELDS: u32 = 3;
    let [size, w, h, planes, packed] = cx.words::<5>(info);
    let depth = (planes >> 16) as u8;
    if size < 40 || !matches!(depth, 1 | 2 | 4 | 8 | 16 | 24 | 32) || packed & !FIELDS != 0 {
        return None;
    }
    let (w, h) = (w.cast_signed(), h.cast_signed());
    if !(1..=8192).contains(&w) || h == 0 || h.unsigned_abs() > 8192 {
        return None;
    }
    let table = info + size;
    let mut colors = Vec::new();
    if depth <= 8 {
        let most = 1 << depth;
        let used = cx.word(info + 32);
        let n = if used == 0 { most } else { used.min(most) };
        // (blue, green, red)
        let of = |k| {
            let c = cx.word(table + 4 * k);
            draw::pack((c >> 16) as u8, (c >> 8) as u8, c as u8)
        };
        colors.extend((0..n).map(of));
    }
    Some(Picture {
        at: bits,
        w,
        h: h.abs(),
        pitch: Picture::pitch_of(w, depth),
        bits: depth,
        up: h > 0,
        // (with no masks 16 bits are 5-5-5; with them green says)
        five: depth == 16 && (packed != FIELDS || cx.word(table + 4) == 0x3E0),
        colors,
        ours: false,
    })
}

/// A bitmap of ours, its memory found; `None`: there is none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn new_picture(cx: &Cx<'_>, mut p: Picture) -> Option<Picture> {
    let len = p.pitch.checked_mul(p.h.unsigned_abs())?;
    p.at = cx.alloc(len);
    p.ours = true;
    cx.m.system(Sys::Set, [p.at, 0, if p.at == 0 { 0 } else { len }, 0]);
    (p.at != 0).then_some(p)
}

/// `p` kept, by a handle.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn keep(cx: &Cx<'_>, p: Picture) -> u32 {
    desk(cx, |d| d.objects.open(Object::Bitmap(p)))
}

/// `CreateCompatibleBitmap`: 16-bit, as the screen is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn plain_bitmap(cx: &Cx<'_>, w: i32, h: i32, bits: u8) -> Option<Picture> {
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return None;
    }
    let colors = if bits == 1 {
        alloc::vec![0, 0xFFFF]
    } else {
        Vec::new()
    };
    let p = Picture {
        w,
        h,
        pitch: Picture::pitch_of(w, bits),
        bits,
        colors,
        ..Picture::default()
    };
    new_picture(cx, p)
}

/// `CreateBitmap`: how wide, how high, planes, bits a pixel, its pixels
/// (rows in whole halves, not words).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn create_bitmap(cx: &Cx<'_>) -> u64 {
    let (w, h, bits, from) = (cx.i(0), cx.i(1), cx.n(3) as u8, cx.n(4));
    let Some(p) = plain_bitmap(cx, w, h, bits) else {
        return 0;
    };
    if from != 0 {
        let pitch = (w.unsigned_abs() * u32::from(bits)).div_ceil(16) * 2;
        for y in 0..h {
            cx.m.copy(p.row(y), from + y.unsigned_abs() * pitch, pitch);
        }
    }
    u64::from(keep(cx, p))
}

/// `CreateDIBSection`: a context, a header, its colors' kind, where to say
/// where the pixels are.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn section(cx: &Cx<'_>) -> u64 {
    let made = picture(cx, cx.n(1), 0).and_then(|p| new_picture(cx, p));
    let Some(p) = made else {
        cx.m.error(8);
        return 0;
    };
    cx.put(cx.n(3), &[p.at]);
    u64::from(keep(cx, p))
}

/// `StretchDIBits` and `SetDIBitsToDevice`: pixels of the program's own,
/// `area` counted from the bottom, as their documentation has it.
fn bits(cx: &Cx<'_>, to: Rect, area: Rect, bits: u32, info: u32, rop: u32) -> u64 {
    let Some(from) = picture(cx, info, bits) else {
        return 0;
    };
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let area = if from.up {
        Rect::new(area.l, from.h - area.b, area.r, from.h - area.t)
    } else {
        area
    };
    let c = Copy {
        from: &from,
        area,
        way: way(rop),
        brush: color(brush(cx, dc.brush).unwrap_or(0)),
        key: None,
        through: None,
    };
    copy(cx, &p, to, &c);
    int(area.b - area.t)
}

/// `SelectObject`: what was chosen before.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn select(cx: &Cx<'_>) -> u64 {
    let (dc, h) = (cx.n(0), cx.n(1));
    let Some(o) = thing(cx, h) else {
        cx.m.error(BAD);
        return 0;
    };
    u64::from(change(cx, dc, |d| {
        let at = match (o, &mut d.on) {
            (Object::Brush(_), _) => &mut d.brush,
            (Object::Pen(_), _) => &mut d.pen,
            (Object::Font(_), _) => &mut d.font,
            (Object::Bitmap(_), On::Memory(b)) => b,
            (Object::Region(r), _) => {
                (d.clip, d.holes) = (Some(r), Default::default());
                return 2;
            }
            _ => return 0,
        };
        let was = core::mem::replace(at, h);
        // (a new memory context has a bitmap of one point; there is none)
        if was == 0 { NO_BITMAP } else { was }
    }))
}

/// What a memory context starts with; chosen again, it has none.
const NO_BITMAP: u32 = STOCK + 0xFF;

/// The one palette: the screen has none, so none is kept.
pub(super) const PALETTE: u32 = STOCK + 15;

/// `DeleteObject` and `DeleteDC`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn delete(cx: &Cx<'_>) -> u64 {
    let h = cx.n(0);
    if standing(h).is_some() || h == NO_BITMAP || h == PALETTE {
        return 1;
    }
    let gone = desk(cx, |d| {
        d.saved.retain(|s| s.0 != h);
        d.objects.close(h)
    });
    if let Some(Object::Bitmap(p)) = &gone
        && p.ours
    {
        cx.free(p.at);
    }
    u64::from(gone.is_some())
}

/// `GetObjectW`: a handle, how much room, where to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn about(cx: &Cx<'_>) -> u64 {
    let (room, to) = (cx.n(1), cx.n(2));
    let words: Vec<u32> = match thing(cx, cx.n(0)) {
        Some(Object::Bitmap(p)) => {
            let (w, h) = (p.w.cast_unsigned(), p.h.cast_unsigned());
            let kind = u32::from(p.bits) << 16 | 1;
            let len = p.pitch * h;
            let mut all = alloc::vec![0, w, h, p.pitch, kind, p.at];
            // `DIBSECTION`, if there is room for it
            if room >= 84 {
                let high = if p.up { p.h } else { -p.h }.cast_unsigned();
                let packed = if p.bits == 16 && !p.five { 3 } else { 0 };
                all.extend([40, w, high, kind, packed, len, 0, 0, 0, 0]);
                all.extend(if packed == 3 {
                    [0xF800, 0x7E0, 0x1F]
                } else {
                    [0; 3]
                });
                all.extend([0, 0]);
            }
            all
        }
        Some(Object::Brush(c)) => alloc::vec![u32::from(c.is_none()), c.unwrap_or(0), 0],
        Some(Object::Pen(c)) => {
            let (c, w) = c.unwrap_or_default();
            alloc::vec![0, w.cast_unsigned(), 0, c]
        }
        Some(Object::Font(f)) => {
            let mut all = alloc::vec![0; 23];
            all[0] = f.height.cast_unsigned();
            all[4] = f.weight.cast_unsigned();
            all[5] = u32::from(f.slant) | u32::from(f.under) << 8;
            all
        }
        _ => return 0,
    };
    let len = 4 * words.len() as u32;
    if to == 0 {
        return u64::from(len);
    }
    let n = len.min(room) / 4;
    cx.put(to, &words[..n as usize]);
    u64::from(4 * n)
}

/// `CreateFontIndirectW`: a `LOGFONT`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn font(cx: &Cx<'_>) -> u64 {
    let [height, _, _, _, weight, kind] = cx.words::<6>(cx.n(0));
    let f = Font {
        height: height.cast_signed(),
        weight: weight.cast_signed(),
        slant: kind & 0xFF != 0,
        under: kind >> 8 & 0xFF != 0,
    };
    u64::from(desk(cx, |d| d.objects.open(Object::Font(f))))
}

/// A context's font, and its size on this screen in pixels.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn font_of(cx: &Cx<'_>, dc: &Dc) -> (Font, i32) {
    let f = match thing(cx, dc.font) {
        Some(Object::Font(f)) => f,
        _ => Font::default(),
    };
    let plain = if screen(cx).w > 240 { 26 } else { 13 };
    let size = match f.height {
        0 => plain,
        // (a line's height; the letters are a sixth less)
        h @ 1.. => h * 5 / 6,
        h => -h,
    };
    (f, size.clamp(6, 128))
}

/// `s` written, its top left at `x`, `y` in the context's numbers; only
/// inside `within`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn write(cx: &Cx<'_>, dc: &Dc, p: &Place, s: &[u16], (x, y): (i32, i32), within: Option<Rect>) {
    let (f, size) = font_of(cx, dc);
    let ink = color(dc.ink);
    let (mut pen, top) = (x + p.zero.0, y + p.zero.1);
    let within = within.map(|r| r.by(p.zero.0, p.zero.1));
    let line = letters::line(size);
    if !dc.clear {
        let r = Rect::new(x, y, x + width(cx, dc, s), y + line);
        let r = within.map_or(r, |w| r.both(w.by(-p.zero.0, -p.zero.1)));
        fill(cx, p, r, color(dc.paper));
    }
    let start = pen;
    for &c in s {
        let g = desk(cx, |d| d.letters.get(c, size, f.weight >= 600));
        let area = Rect::new(
            pen + g.left,
            top + g.top,
            pen + g.left + g.w,
            top + g.top + g.h,
        );
        for part in &p.parts {
            let b = within.map_or(*part, |w| part.both(w)).both(area);
            if b.is_empty() {
                continue;
            }
            let mut there = alloc::vec![0; (b.r - b.l) as usize];
            for y in b.t..b.b {
                let from = ((y - area.t) * g.w + b.l - area.l) as usize;
                row(cx, &p.on, y, &mut |r| {
                    p.on.unpack(r, b.l as usize, &mut there);
                    for (d, &a) in there.iter_mut().zip(&g.cover[from..]) {
                        *d = blend(*d, ink, a);
                    }
                    p.on.pack(r, b.l as usize, &there);
                });
            }
            touched(cx, p, b);
        }
        pen += g.advance;
    }
    if f.under {
        let y = y + line - 1 - line / 12;
        let r = Rect::new(start - p.zero.0, y, pen - p.zero.0, y + 1);
        fill(cx, p, r, ink);
    }
}

/// `to` with `ink` over it, `a` of 255.
fn blend(to: u16, ink: u16, a: u8) -> u16 {
    match a {
        0 => to,
        255 => ink,
        _ => {
            // (all three at once, each with room beside it; 32 steps)
            const APART: u32 = 0x07E0_F81F;
            let wide = |c: u16| (u32::from(c) | u32::from(c) << 16) & APART;
            let (t, i, a) = (wide(to), wide(ink), (u32::from(a) + 4) >> 3);
            let v = (t * (32 - a) + i * a) >> 5 & APART;
            (v | v >> 16) as u16
        }
    }
}

/// How wide `s` is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn width(cx: &Cx<'_>, dc: &Dc, s: &[u16]) -> i32 {
    let (f, size) = font_of(cx, dc);
    let bold = f.weight >= 600;
    desk(cx, |d| {
        s.iter()
            .map(|&c| d.letters.get(c, size, bold).advance)
            .sum()
    })
}

/// `n` characters at `at` (negative: to its end).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn string(cx: &Cx<'_>, at: u32, n: i32) -> Vec<u16> {
    if n < 0 {
        cx.wide(at)
    } else {
        (0..n.cast_unsigned())
            .map(|k| cx.half(at + 2 * k))
            .collect()
    }
}

/// `s` in lines no wider than `most`, broken between words.
pub fn lines(s: &[u16], most: Option<i32>, wide: &dyn Fn(&[u16]) -> i32) -> Vec<Vec<u16>> {
    let mut all = Vec::new();
    for line in s.split(|&c| c == 10) {
        let line = line.strip_suffix(&[13]).unwrap_or(line);
        let Some(most) = most else {
            all.push(line.to_vec());
            continue;
        };
        let mut now: Vec<u16> = Vec::new();
        for word in line.split(|&c| c == 0x20) {
            let mut longer = now.clone();
            if !now.is_empty() {
                longer.push(0x20);
            }
            longer.extend(word);
            if !now.is_empty() && wide(&longer) > most {
                all.push(core::mem::replace(&mut now, word.to_vec()));
            } else {
                now = longer;
            }
        }
        all.push(now);
    }
    all
}

/// `DrawTextW`: a context, text, how long, a rectangle, how.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn draw_text(cx: &Cx<'_>) -> u64 {
    const MEASURE: u32 = 0x400;
    let how = cx.n(4);
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let Some(r) = rect(cx, cx.n(3)) else {
        return 0;
    };
    let s = string(cx, cx.n(1), cx.i(2));
    let (w, high) = lay(cx, dc, &p, s, r, how);
    if how & MEASURE != 0 {
        put_rect(cx, cx.n(3), Rect::new(r.l, r.t, r.l + w, r.t + high));
    }
    int(high)
}

/// `s` laid out in `r` as `DrawText`'s `how` says, and written unless it is
/// only to be measured: how wide (then alone) and how high it is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn lay(cx: &Cx<'_>, mut dc: Dc, p: &Place, mut s: Vec<u16>, r: Rect, how: u32) -> (i32, i32) {
    const RIGHT: u32 = 2;
    const CENTER: u32 = 1;
    const MIDDLE: u32 = 4;
    const BOTTOM: u32 = 8;
    const BREAK: u32 = 0x10;
    const SINGLE: u32 = 0x20;
    const NO_CLIP: u32 = 0x100;
    const MEASURE: u32 = 0x400;
    const NO_PREFIX: u32 = 0x800;
    if how & NO_PREFIX == 0 {
        // (`&` marks the letter after it; two are one)
        let mut was = false;
        s.retain(|&c| {
            was = c == 0x26 && !was;
            !was
        });
    }
    let wide = |s: &[u16]| width(cx, &dc, s);
    let most = (how & BREAK != 0).then_some(r.r - r.l);
    let all = if how & SINGLE != 0 {
        alloc::vec![s]
    } else {
        lines(&s, most, &wide)
    };
    let line = letters::line(font_of(cx, &dc).1);
    let high = line * all.len() as i32;
    if how & MEASURE != 0 {
        return (all.iter().map(|l| wide(l)).max().unwrap_or(0), high);
    }
    let mut y = match how & (SINGLE | MIDDLE | BOTTOM) {
        h if h & SINGLE != 0 && h & MIDDLE != 0 => (r.t + r.b - high) / 2,
        h if h & SINGLE != 0 && h & BOTTOM != 0 => r.b - high,
        _ => r.t,
    };
    dc.align = 0;
    for l in &all {
        let x = match how & (CENTER | RIGHT) {
            CENTER => (r.l + r.r - width(cx, &dc, l)) / 2,
            RIGHT => r.r - width(cx, &dc, l),
            _ => r.l,
        };
        let within = (how & NO_CLIP == 0).then_some(r);
        write(cx, &dc, p, l, (x, y), within);
        y += line;
    }
    (0, high)
}

// ---- for the controls ([`super::dialog`]) ----

/// A context for all of window `h`, its edge too (`GetWindowDC`).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn open_frame(cx: &Cx<'_>, h: u32) -> u32 {
    screen(cx);
    let on = if h == 0 { On::Window(0) } else { On::Frame(h) };
    open(cx, on)
}

/// `f` as a font's handle.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn keep_font(cx: &Cx<'_>, f: Font) -> u32 {
    desk(cx, |d| d.objects.open(Object::Font(f)))
}

/// A font done with; 0 is none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn drop_font(cx: &Cx<'_>, font: u32) {
    desk(cx, |d| d.objects.close(font));
}

/// Context `dc` made ready to write: a font (0: the system's), a color,
/// nothing behind the letters.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn ready(cx: &Cx<'_>, dc: u32, font: u32, ink: u32) {
    change(cx, dc, |d| {
        d.font = if font == 0 { STOCK + 13 } else { font };
        (d.ink, d.clear) = (ink, true);
    });
}

/// How wide a font's letters are, taken together, and its line's height:
/// what a dialog is measured in.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn units(cx: &Cx<'_>, font: u32) -> (i32, i32) {
    let dc = open(cx, On::Memory(0));
    ready(cx, dc, font, 0);
    let got = dc_of(cx, dc).map(|d| {
        let all: Vec<u16> = (0x41..0x5B).chain(0x61..0x7B).collect();
        let line = letters::line(font_of(cx, &d).1);
        ((width(cx, &d, &all) + 26) / 52, line)
    });
    close(cx, dc);
    got.unwrap_or((6, 13))
}

/// `s` written in `r`, as `DrawText`'s `how` says.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn put_text(cx: &Cx<'_>, dc: u32, s: &[u16], r: Rect, how: u32) {
    if let Some((d, p)) = place(cx, dc) {
        lay(cx, d, &p, s.to_vec(), r, how);
    }
}

/// How wide `s` is on one line, its `&` marks left out.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn text_wide(cx: &Cx<'_>, dc: u32, s: &[u16], how: u32) -> i32 {
    const MEASURE: u32 = 0x420;
    let r = Rect::default();
    place(cx, dc).map_or(0, |(d, p)| lay(cx, d, &p, s.to_vec(), r, how | MEASURE).0)
}

/// Bitmap `h`, or none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn bitmap(cx: &Cx<'_>, h: u32) -> Option<Picture> {
    match thing(cx, h)? {
        Object::Bitmap(p) => Some(p),
        _ => None,
    }
}

/// How wide and high bitmap `h` is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn size(cx: &Cx<'_>, h: u32) -> Option<(i32, i32)> {
    bitmap(cx, h).map(|p| (p.w, p.h))
}

/// A copy of bitmap `h` of our own, and how wide it is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn double(cx: &Cx<'_>, h: u32) -> Option<(u32, i32)> {
    let p = bitmap(cx, h)?;
    let (from, len, w) = (p.at, p.pitch * p.h.unsigned_abs(), p.w);
    let new = new_picture(cx, p)?;
    cx.m.copy(new.at, from, len);
    Some((keep(cx, new), w))
}

/// Our bitmap `h` ended; 0 is none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn drop_picture(cx: &Cx<'_>, h: u32) {
    if let Some(Object::Bitmap(p)) = desk(cx, |d| d.objects.close(h))
        && p.ours
    {
        cx.free(p.at);
    }
}

/// The color of bitmap `h` at `x`, `y`.
pub fn pixel(cx: &Cx<'_>, h: u32, x: i32, y: i32) -> Option<u32> {
    size(cx, h)?;
    let dc = open(cx, On::Memory(h));
    let args = cx.alloc(12);
    cx.put(args, &[dc, x.cast_unsigned(), y.cast_unsigned()]);
    let c = get_pixel(&Cx::new(cx.m, args)) as u32;
    cx.free(args);
    close(cx, dc);
    Some(c)
}

/// The part `area` of bitmap `h` put at `to`, joined with what is there the
/// `way` a `ROP3` says; not where it is `key`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn put_picture(
    cx: &Cx<'_>,
    dc: u32,
    to: Rect,
    (h, area): (u32, Rect),
    way: u8,
    key: Option<u32>,
) {
    let (Some((_, p)), Some(from)) = (place(cx, dc), bitmap(cx, h)) else {
        return;
    };
    let c = Copy {
        area,
        from: &from,
        way,
        brush: 0,
        key: key.map(color),
        through: None,
    };
    copy(cx, &p, to, &c);
}

/// `r` filled with a color.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn put_box(cx: &Cx<'_>, dc: u32, r: Rect, c: u32) {
    if let Some((_, p)) = place(cx, dc) {
        fill(cx, &p, r, color(c));
    }
}

/// `r` filled with a brush.
pub fn fill_box(cx: &Cx<'_>, dc: u32, r: Rect, back: u32) {
    fill_with(cx, dc, Some(r), back);
}

/// A thin line round the inside of `r`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn put_edge(cx: &Cx<'_>, dc: u32, r: Rect, c: u32) {
    let Some((_, p)) = place(cx, dc) else { return };
    for side in r.without(Rect::new(r.l + 1, r.t + 1, r.r - 1, r.b - 1)) {
        fill(cx, &p, side, color(c));
    }
}

/// The round that fills `r`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn put_round(cx: &Cx<'_>, dc: u32, r: Rect, c: u32) {
    let Some((_, p)) = place(cx, dc) else { return };
    let s = (r.r - r.l).min(r.b - r.t);
    for y in 0..s {
        // (twice each measure, so that the middle of a pixel is a number)
        let up = 2 * y + 1 - s;
        let half = (s * s - up * up).max(0).isqrt();
        let from = (s - half + 1) / 2;
        fill(
            cx,
            &p,
            Rect::new(r.l + from, r.t + y, r.l + s - from, r.t + y + 1),
            color(c),
        );
    }
}

/// `dc` draws only inside `r` from here on.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn cut_to(cx: &Cx<'_>, dc: u32, r: Rect) {
    change(cx, dc, |d| d.clip = Some(d.clip.map_or(r, |c| c.both(r))));
}

/// `ExtTextOutW`: a context, where, how, a rectangle, text, its length.
fn text_out(cx: &Cx<'_>) -> u64 {
    const OPAQUE: u32 = 2;
    const CLIPPED: u32 = 4;
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let (mut x, mut y, how, r) = (cx.i(1), cx.i(2), cx.n(3), rect(cx, cx.n(4)));
    if let Some(r) = r.filter(|_| how & OPAQUE != 0) {
        fill(cx, &p, r, color(dc.paper));
    }
    let s = if cx.n(5) == 0 {
        Vec::new()
    } else {
        string(cx, cx.n(5), cx.i(6))
    };
    match dc.align & 6 {
        6 => x -= width(cx, &dc, &s) / 2,
        2 => x -= width(cx, &dc, &s),
        _ => {}
    }
    let size = font_of(cx, &dc).1;
    match dc.align & 24 {
        24 => y -= letters::ascent(size),
        8 => y -= letters::line(size),
        _ => {}
    }
    write(cx, &dc, &p, &s, (x, y), r.filter(|_| how & CLIPPED != 0));
    1
}

/// `GetTextExtentExPointW`: a context, text, its length, the most width,
/// where to say how many fit, each one's end, and the size.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn extent(cx: &Cx<'_>) -> u64 {
    let Some(dc) = dc_of(cx, cx.n(0)) else {
        return 0;
    };
    let s = string(cx, cx.n(1), cx.i(2));
    let (f, size) = font_of(cx, &dc);
    let bold = f.weight >= 600;
    let mut end = 0;
    let ends: Vec<i32> = desk(cx, |d| {
        let mut next = |&c| {
            end += d.letters.get(c, size, bold).advance;
            end
        };
        s.iter().map(&mut next).collect()
    });
    if cx.n(4) != 0 {
        let fit = ends.iter().take_while(|&&e| e <= cx.i(3)).count();
        cx.put(cx.n(4), &[fit as u32]);
    }
    if cx.n(5) != 0 {
        for (k, e) in ends.iter().enumerate() {
            cx.put(cx.n(5) + 4 * k as u32, &[e.cast_unsigned()]);
        }
    }
    let size = [ends.last().copied().unwrap_or(0), letters::line(size)];
    cx.put(cx.n(6), &size.map(i32::cast_unsigned));
    1
}

/// `GetTextMetricsW`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn metrics(cx: &Cx<'_>) -> u64 {
    let Some(dc) = dc_of(cx, cx.n(0)) else {
        return 0;
    };
    let (f, size) = font_of(cx, &dc);
    let (line, up) = (letters::line(size), letters::ascent(size));
    let x = width(cx, &dc, &[0x78]);
    let widest = width(cx, &dc, &[0x57]);
    let weight = if f.weight >= 600 { 700 } else { 400 };
    let all = [
        line,
        up,
        line - up,
        line - size,
        0,
        x,
        widest,
        weight,
        0,
        96,
        96,
    ];
    cx.put(cx.n(1), &all.map(i32::cast_unsigned));
    // first, last, what stands for none, what breaks; then the kinds
    for (k, c) in [0x20u16, 0xFF, 0x3F, 0x20].iter().enumerate() {
        cx.m.write(cx.n(1) + 44 + 2 * k as u32, &c.to_le_bytes());
    }
    cx.m.write(
        cx.n(1) + 52,
        &[u8::from(f.slant), u8::from(f.under), 0, 0x27, 0],
    );
    1
}

/// The points of a line from `a` to `b`, the last left out.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn along(a: (i32, i32), b: (i32, i32), mut f: impl FnMut(i32, i32)) {
    let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
    let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let (mut x, mut y, mut off) = (a.0, a.1, dx + dy);
    while (x, y) != b {
        f(x, y);
        let twice = 2 * off;
        if twice >= dy {
            off += dy;
            x += sx;
        }
        if twice <= dx {
            off += dx;
            y += sy;
        }
    }
}

/// A line with a context's pen.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn stroke(cx: &Cx<'_>, dc: &Dc, p: &Place, a: (i32, i32), b: (i32, i32)) {
    let Some(Object::Pen(Some((c, thick)))) = thing(cx, dc.pen) else {
        return;
    };
    let (c, t) = (color(c), thick.max(1));
    // (`SetROP2`'s number less one, its bits as a pattern's way)
    let two = dc.rop2.wrapping_sub(1) as u8 & 15;
    let way = two & 3 | (two & 3) << 2 | (two >> 2) << 4 | (two >> 2) << 6;
    let o = t / 2;
    if a.0 == b.0 || a.1 == b.1 {
        // straight: one rectangle
        let (l, r) = (a.0.min(b.0), a.0.max(b.0));
        let (u, d) = (a.1.min(b.1), a.1.max(b.1));
        // (its last point is left out, whichever end that is)
        let (l, r) = if b.0 < a.0 { (l + 1, r + 1) } else { (l, r) };
        let (u, d) = if b.1 < a.1 { (u + 1, d + 1) } else { (u, d) };
        let all = if a.1 == b.1 {
            Rect::new(l, u - o, r, u - o + t)
        } else {
            Rect::new(l - o, u, l - o + t, d)
        };
        return pattern(cx, p, all, c, way);
    }
    along(a, b, |x, y| {
        pattern(cx, p, Rect::new(x - o, y - o, x - o + t, y - o + t), c, way);
    });
}

/// `Rectangle`: filled with the brush, its edge the pen's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn rectangle(cx: &Cx<'_>) -> u64 {
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let [l, t, r, b] = cx.words::<4>(cx.at(1)).map(u32::cast_signed);
    if let Some(c) = brush(cx, dc.brush) {
        fill(cx, &p, Rect::new(l, t, r, b), color(c));
    }
    let c = [(l, t), (r - 1, t), (r - 1, b - 1), (l, b - 1), (l, t)];
    for w in c.windows(2) {
        stroke(cx, &dc, &p, w[0], w[1]);
    }
    1
}

/// `RoundRect` (`round` the wide and high of its corners' round) and
/// `Ellipse` (the box's own): filled with the brush, its edge the pen's, a
/// row at a time.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn round_box(cx: &Cx<'_>, round: Option<(i32, i32)>) -> u64 {
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let [l, t, r, b] = cx.words::<4>(cx.at(1)).map(u32::cast_signed);
    let (l, r, t, b) = (l.min(r), l.max(r), t.min(b), t.max(b));
    let (w, h) = (r - l, b - t);
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return 1;
    }
    let (rw, rh) = round.map_or((w, h), |(x, y)| (x.abs().min(w), y.abs().min(h)));
    // (how far in row `y` of a box `w` by `h` starts, its corners' round
    // `rw` by `rh`)
    let inset = |y: i32, h: i32, rw: i32, rh: i32| {
        let from = y.min(h - 1 - y);
        if rw <= 0 || rh <= 0 || 2 * from + 1 >= rh {
            return 0;
        }
        let up = i64::from(rh - 2 * from - 1);
        let (rw, rh) = (i64::from(rw), i64::from(rh));
        let half = (rw * rw * (rh * rh - up * up) / (rh * rh)).isqrt();
        ((rw - half + 1) / 2) as i32
    };
    let pen = match thing(cx, dc.pen) {
        Some(Object::Pen(Some((c, thick)))) => Some((color(c), thick.max(1))),
        _ => None,
    };
    let inside = brush(cx, dc.brush).map(color);
    let o = pen.map_or(0, |p| p.1);
    for y in 0..h {
        let a = inset(y, h, rw, rh);
        let row = |x0: i32, x1: i32, c: u16| {
            fill(cx, &p, Rect::new(l + x0, t + y, l + x1, t + y + 1), c);
        };
        if a >= w - a {
            continue;
        }
        let within = y >= o && y < h - o && w > 2 * o;
        // (the edge: what a box `o` smaller all round leaves)
        let i = if within {
            o + inset(y - o, h - 2 * o, rw - 2 * o, rh - 2 * o)
        } else {
            w
        };
        let i = i.max(a);
        if i < w - i {
            if let Some(c) = inside {
                row(i, w - i, c);
            }
            if let Some((c, _)) = pen {
                row(a, i, c);
                row(w - i, w - a, c);
            }
        } else if let Some((c, _)) = pen {
            row(a, w - a, c);
        }
    }
    1
}

/// `Polyline` (`shut`: `Polygon`'s edge): a context, points, how many.
fn polyline(cx: &Cx<'_>, shut: bool) -> u64 {
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let point = |k| {
        let [x, y] = cx.words::<2>(cx.n(1) + 8 * k).map(u32::cast_signed);
        (x, y)
    };
    let n = cx.n(2);
    for k in 1..n {
        stroke(cx, &dc, &p, point(k - 1), point(k));
    }
    if shut && n > 2 {
        stroke(cx, &dc, &p, point(n - 1), point(0));
    }
    1
}

fn line_to(cx: &Cx<'_>) -> u64 {
    let to = (cx.i(1), cx.i(2));
    let Some((dc, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    stroke(cx, &dc, &p, dc.at, to);
    change(cx, cx.n(0), |d| d.at = to);
    1
}

/// `GetPixel`.
fn get_pixel(cx: &Cx<'_>) -> u64 {
    let none = u64::from(u32::MAX);
    let Some((_, p)) = place(cx, cx.n(0)) else {
        return none;
    };
    let (x, y) = (cx.i(1) + p.zero.0, cx.i(2) + p.zero.1);
    if !p.parts.iter().any(|r| r.has(x, y)) {
        return none;
    }
    let mut c = [0];
    row(cx, &p.on, y, &mut |r| p.on.unpack(r, x as usize, &mut c));
    u64::from(color_ref(c[0]))
}

/// `GetDeviceCaps`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn caps(cx: &Cx<'_>) -> u64 {
    let s = screen(cx);
    int(match cx.n(1) {
        // millimetres, pixels, a pixel's bits and planes
        4 => 56,
        6 => 75,
        8 | 118 => s.w,
        10 | 117 => s.h,
        12 => 16,
        14 => 1,
        24 => -1,
        // copies, stretches, DIBs, brushes
        38 => 0x7E99,
        88 | 90 => {
            if s.w > 240 {
                192
            } else {
                96
            }
        }
        _ => 0,
    })
}

/// `GetClipBox`: a context, where to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn clip_box(cx: &Cx<'_>) -> u64 {
    let Some((_, p)) = place(cx, cx.n(0)) else {
        return 0;
    };
    let empty = Rect::new(0, 0, 0, 0);
    let all = p.parts.iter().fold(empty, |a, &r| a.around(r));
    put_rect(cx, cx.n(1), all.by(-p.zero.0, -p.zero.1));
    (p.parts.len() as u64).min(2) + 1
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn clip_to(cx: &Cx<'_>) -> u64 {
    let [l, t, r, b] = cx.words::<4>(cx.at(1)).map(u32::cast_signed);
    let r = Rect::new(l, t, r, b);
    change(cx, cx.n(0), |d| {
        d.clip = Some(d.clip.map_or(r, |c| c.both(r)))
    });
    2
}

/// `ExcludeClipRect`: a frame is drawn, then what is in it, and neither over
/// the other. Past as many as are kept one more is let go: it is drawn over.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn clip_out(cx: &Cx<'_>) -> u64 {
    let [l, t, r, b] = cx.words::<4>(cx.at(1)).map(u32::cast_signed);
    change(cx, cx.n(0), |d| {
        if let Some(h) = d.holes.iter_mut().find(|h| h.is_empty()) {
            *h = Rect::new(l, t, r, b);
        }
    });
    3
}

/// A context's word `f` picks, changed: what it was.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn swap(cx: &Cx<'_>, f: impl FnOnce(&mut Dc) -> &mut u32) -> u64 {
    let v = cx.n(1);
    u64::from(change(cx, cx.n(0), |d| core::mem::replace(f(d), v)))
}

/// The arithmetic on a program's rectangle at argument 0.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn on_rect(cx: &Cx<'_>, f: impl FnOnce(Rect) -> Rect) -> u64 {
    let Some(r) = rect(cx, cx.n(0)) else {
        return 0;
    };
    put_rect(cx, cx.n(0), f(r));
    1
}

/// `IntersectRect` and `UnionRect`: to, and two.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn of_two(cx: &Cx<'_>, f: fn(Rect, Rect) -> Rect) -> u64 {
    let (Some(a), Some(b)) = (rect(cx, cx.n(1)), rect(cx, cx.n(2))) else {
        return 0;
    };
    let r = f(a, b);
    let r = if r.is_empty() {
        Rect::new(0, 0, 0, 0)
    } else {
        r
    };
    put_rect(cx, cx.n(0), r);
    u64::from(!r.is_empty())
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "GetDC" => |c| u64::from(open_window(c, c.n(0))),
    "GetDCEx" => |c| u64::from(open_window(c, c.n(0))),
    "GetWindowDC" => |c| u64::from(open_frame(c, c.n(0))),
    "ReleaseDC" => |c| { close(c, c.n(1)); 1 },
    "CreateCompatibleDC" => |c| u64::from(open(c, On::Memory(0))),
    "DeleteDC" => delete,
    "SaveDC" => save,
    "RestoreDC" => restore,
    "DeleteObject" => delete,
    "SelectObject" => select,
    "GetObjectW" => about,
    "GetStockObject" => |c| u64::from(STOCK + (c.n(0) & 0x1F)),
    "GetCurrentObject" => |c| u64::from(change(c, c.n(0), |d| match c.n(1) {
        1 => d.pen,
        2 => d.brush,
        6 => d.font,
        7 => if let On::Memory(b) = d.on { b } else { 0 },
        _ => 0,
    })),
    "GetSysColor" => |c| u64::from(system_color(c.n(0))),
    "GetSysColorBrush" => |c| u64::from(SYSTEM | c.n(0) & 0xFF),
    "CreateSolidBrush" => |c| u64::from(desk(c, |d| d.objects.open(Object::Brush(Some(c.n(0)))))),
    "CreatePen" => |c| {
        const NONE: u32 = 5;
        let pen = (c.n(0) != NONE).then(|| (c.n(2), c.i(1)));
        u64::from(desk(c, |d| d.objects.open(Object::Pen(pen))))
    },
    "CreatePenIndirect" => |c| {
        let [style, w, _, ink] = c.words::<4>(c.n(0));
        let pen = (style != 5).then(|| (ink, w.cast_signed()));
        u64::from(desk(c, |d| d.objects.open(Object::Pen(pen))))
    },
    "CreateFontIndirectW" => font,
    "CreateCompatibleBitmap" => |c| plain_bitmap(c, c.i(1), c.i(2), 16).map_or(0, |p| u64::from(keep(c, p))),
    "CreateBitmap" => create_bitmap,
    "CreateDIBSection" => section,
    "BitBlt" => |c| {
        let to = box_at(c, 1);
        let (x, y) = (c.i(6), c.i(7));
        let area = Rect::new(x, y, x + to.r - to.l, y + to.b - to.t);
        blt(c, to, Some((c.n(5), area)), c.n(8), None)
    },
    "StretchBlt" => |c| blt(c, box_at(c, 1), Some((c.n(5), box_at(c, 6))), c.n(10), None),
    // (a color left out)
    "TransparentImage" => |c| blt(c, box_at(c, 1), Some((c.n(5), box_at(c, 6))), 0xCC_0020, Some(c.n(10))),
    "PatBlt" => |c| blt(c, box_at(c, 1), None, c.n(5), None),
    "StretchDIBits" => |c| bits(c, box_at(c, 1), box_at(c, 5), c.n(9), c.n(10), c.n(12)),
    "SetDIBitsToDevice" => |c| {
        let to = box_at(c, 1);
        let (x, y) = (c.i(5), c.i(6));
        let area = Rect::new(x, y, x + to.r - to.l, y + to.b - to.t);
        bits(c, to, area, c.n(9), c.n(10), 0xCC_0020)
    },
    "FillRect" => |c| u64::from(fill_with(c, c.n(0), rect(c, c.n(1)), c.n(2))),
    "Rectangle" => rectangle,
    "Ellipse" => |c| round_box(c, None),
    "RoundRect" => |c| round_box(c, Some((c.i(5), c.i(6)))),
    "Polyline" => |c| polyline(c, false),
    "Polygon" => |c| polyline(c, true),
    "LineTo" => line_to,
    "MoveToEx" => |c| {
        let (x, y) = change(c, c.n(0), |d| core::mem::replace(&mut d.at, (c.i(1), c.i(2))));
        c.put(c.n(3), &[x, y].map(i32::cast_unsigned));
        1
    },
    "SetPixel" => |c| {
        let (x, y) = (c.i(1), c.i(2));
        if let Some((_, p)) = place(c, c.n(0)) {
            fill(c, &p, Rect::new(x, y, x + 1, y + 1), color(c.n(3)));
        }
        u64::from(c.n(3))
    },
    "GetPixel" => get_pixel,
    "DrawTextW" => draw_text,
    "ExtTextOutW" => text_out,
    "GetTextExtentExPointW" => extent,
    "GetTextMetricsW" => metrics,
    "SetTextColor" => |c| swap(c, |d| &mut d.ink),
    "GetTextColor" => |c| u64::from(change(c, c.n(0), |d| d.ink)),
    "SetBkColor" => |c| swap(c, |d| &mut d.paper),
    "GetBkColor" => |c| u64::from(change(c, c.n(0), |d| d.paper)),
    "SetBkMode" => |c| 1 + u64::from(!change(c, c.n(0), |d| core::mem::replace(&mut d.clear, c.n(1) == 1))),
    "GetBkMode" => |c| 1 + u64::from(!change(c, c.n(0), |d| d.clear)),
    "SetTextAlign" => |c| swap(c, |d| &mut d.align),
    "GetTextAlign" => |c| u64::from(change(c, c.n(0), |d| d.align)),
    "SetROP2" => |c| swap(c, |d| &mut d.rop2),
    "SetViewportOrgEx" => |c| {
        let (x, y) = change(c, c.n(0), |d| core::mem::replace(&mut d.zero, (c.i(1), c.i(2))));
        c.put(c.n(3), &[x, y].map(i32::cast_unsigned));
        1
    },
    "GetDeviceCaps" => caps,
    "CreateRectRgn" => |c| {
        let [l, t, r, b] = c.words::<4>(c.at(0)).map(u32::cast_signed);
        u64::from(desk(c, |d| d.objects.open(Object::Region(Rect::new(l, t, r, b)))))
    },
    "CreateRectRgnIndirect" => |c| rect(c, c.n(0)).map_or(0, |r| {
        u64::from(desk(c, |d| d.objects.open(Object::Region(r))))
    }),
    "SelectClipRgn" => |c| {
        let r = match thing(c, c.n(1)) { Some(Object::Region(r)) => Some(r), _ => None };
        change(c, c.n(0), |d| (d.clip, d.holes) = (r, Default::default()));
        2
    },
    "IntersectClipRect" => clip_to,
    "ExcludeClipRect" => clip_out,
    "GetClipBox" => clip_box,
    // (the colors of the bitmap a context draws on, from one on)
    "SetDIBColorTable" => |c| {
        let (from, n) = (c.n(1) as usize, c.n(2).min(256));
        let new: Vec<u16> = (0..n)
            .map(|k| {
                let c = c.word(c.n(3) + 4 * k);
                draw::pack((c >> 16) as u8, (c >> 8) as u8, c as u8)
            })
            .collect();
        let Some(Dc { on: On::Memory(b), .. }) = dc_of(c, c.n(0)) else { return 0 };
        desk(c, |d| {
            let Some(Object::Bitmap(p)) = d.objects.get_mut(b) else { return 0 };
            let to = p.colors.iter_mut().skip(from);
            to.zip(new).map(|(t, v)| *t = v).count() as u64
        })
    },
    "RectVisible" => |c| {
        let (Some((_, p)), Some(r)) = (place(c, c.n(0)), rect(c, c.n(1))) else { return 0 };
        let r = r.by(p.zero.0, p.zero.1);
        u64::from(p.parts.iter().any(|&q| !q.both(r).is_empty()))
    },
    "SetRect" => |c| {
        let r = c.words::<4>(c.at(1));
        c.put(c.n(0), &r);
        1
    },
    "SetRectEmpty" => |c| { c.put(c.n(0), &[0; 4]); 1 },
    "CopyRect" => |c| { let r = c.words::<4>(c.n(1)); c.put(c.n(0), &r); 1 },
    "OffsetRect" => |c| on_rect(c, |r| r.by(c.i(1), c.i(2))),
    "InflateRect" => |c| on_rect(c, |r| Rect::new(r.l - c.i(1), r.t - c.i(2), r.r + c.i(1), r.b + c.i(2))),
    "IntersectRect" => |c| of_two(c, Rect::both),
    "UnionRect" => |c| of_two(c, Rect::around),
    "IsRectEmpty" => |c| u64::from(rect(c, c.n(0)).is_none_or(Rect::is_empty)),
    "EqualRect" => |c| u64::from(rect(c, c.n(0)) == rect(c, c.n(1))),
    "PtInRect" => |c| u64::from(rect(c, c.n(0)).is_some_and(|r| r.has(c.i(1), c.i(2)))),
});

#[cfg(test)]
mod tests {
    use super::super::Machine;
    use super::super::pretend::Pretend;
    use super::*;

    fn header(p: &Pretend, w: i32, h: i32, bits: u32, packed: u32, more: &[u32]) -> u32 {
        let (w, h) = (w.cast_unsigned(), h.cast_unsigned());
        let all = [&[40, w, h, bits << 16 | 1, packed, 0, 0, 0, 0, 0], more].concat();
        p.put(
            &all.iter()
                .flat_map(|w: &u32| w.to_le_bytes())
                .collect::<Vec<_>>(),
        )
    }

    /// A section the program draws in, chosen into a context of its own.
    fn section_of(p: &Pretend, info: u32) -> (u32, u32) {
        let to = p.room(4);
        let b = p.core("CreateDIBSection", &[0, info, 0, to, 0, 0]);
        let dc = p.core("CreateCompatibleDC", &[0]);
        assert_ne!(p.core("SelectObject", &[dc, b]), 0);
        (dc, p.word(to))
    }

    #[test]
    fn a_context_is_put_back_as_it_was_kept() {
        let p = Pretend::new();
        let dc = p.core("GetDC", &[0]);
        let ink = |c| p.core("SetTextColor", &[dc, c]);
        ink(1);
        assert_eq!(p.core("SaveDC", &[dc]), 1);
        ink(2);
        assert_eq!(p.core("SaveDC", &[dc]), 2);
        ink(3);
        assert_eq!(p.core("SaveDC", &[dc]), 3);
        ink(4);
        assert_eq!(p.core("RestoreDC", &[dc, u32::MAX]), 1);
        assert_eq!(ink(9), 3);
        // the first kept: the second is gone with it
        assert_eq!(p.core("RestoreDC", &[dc, 1]), 1);
        assert_eq!(ink(9), 1);
        assert_eq!(p.core("RestoreDC", &[dc, u32::MAX]), 0);
        assert_eq!(p.core("SaveDC", &[0x1234]), 0);
        // and nothing of a context that is given back
        assert_eq!(p.core("SaveDC", &[dc]), 1);
        p.core("ReleaseDC", &[0, dc]);
        assert_eq!(p.core("SaveDC", &[p.core("GetDC", &[0])]), 1);
    }

    #[test]
    fn what_is_left_out_is_not_drawn_until_the_clip_is_set_again() {
        let p = Pretend::new();
        let all = p.core("GetDC", &[0]);
        let red = p.core("CreateSolidBrush", &[0xFF]);
        let blue = p.core("CreateSolidBrush", &[0xFF_0000]);
        let area = p.put(&[0u32, 0, 30, 30].map(u32::to_le_bytes).concat());
        // (read by a context with nothing left out: a place that is reads
        // as none, as on Windows)
        let whole = p.core("GetDC", &[0]);
        let at = |x, y| p.core("GetPixel", &[whole, x, y]);
        p.core("FillRect", &[all, area, red]);
        // Two places out, one over the other's corner.
        assert_ne!(p.core("ExcludeClipRect", &[all, 5, 5, 15, 15]), 0);
        assert_ne!(p.core("ExcludeClipRect", &[all, 10, 10, 20, 20]), 0);
        p.core("FillRect", &[all, area, blue]);
        for y in 0..30 {
            for x in 0..30 {
                let is = |a, b| (a..b).contains(&x) && (a..b).contains(&y);
                let out = is(5, 15) || is(10, 20);
                let want = if out { 0xFF } else { 0xFF_0000 };
                assert_eq!(at(x, y), want, "{x},{y}");
            }
        }
        assert_eq!(p.core("GetPixel", &[all, 12, 12]), u32::MAX);
        // No clip: all of it again.
        p.core("SelectClipRgn", &[all, 0]);
        p.core("FillRect", &[all, area, blue]);
        assert_eq!(at(12, 12), 0xFF_0000);
    }

    #[test]
    fn a_program_s_own_pixels_reach_the_screen() {
        let p = Pretend::new();
        let info = header(&p, 4, -2, 16, 3, &[0xF800, 0x7E0, 0x1F]);
        let (dc, bits) = section_of(&p, info);
        p.write_words(bits, &[0x07E0_F800, 0xFFFF_001F, 0x0000_1234, 0]);
        let all = p.core("GetDC", &[0]);
        let copy = 0xCC_0020;
        assert_eq!(p.core("BitBlt", &[all, 10, 10, 4, 2, dc, 0, 0, copy]), 1);
        let at = |x, y| p.core("GetPixel", &[all, x, y]);
        assert_eq!(
            [at(10, 10), at(11, 10), at(12, 10), at(13, 10)],
            [0xFF, 0xFF00, 0xFF_0000, 0xFF_FFFF]
        );
        // twice as large
        p.core("StretchBlt", &[all, 20, 20, 8, 4, dc, 0, 0, 4, 2, copy]);
        assert_eq!(
            [at(20, 20), at(21, 21), at(22, 21), at(27, 20)],
            [0xFF, 0xFF, 0xFF00, 0xFF_FFFF]
        );
        // over the edge: only what is on it
        p.core(
            "BitBlt",
            &[all, 238, (-1i32).cast_unsigned(), 4, 2, dc, 0, 0, copy],
        );
        assert_eq!(p.core("GetPixel", &[all, 238, 0]), color_ref(0x1234));
        assert_eq!(p.core("GetPixel", &[all, 240, 0]), u32::MAX);
    }

    #[test]
    fn a_picture_with_its_rows_bottom_first_is_the_right_way_up() {
        let p = Pretend::new();
        let info = header(&p, 1, 2, 8, 0, &[0x00FF_0000, 0x0000_00FF]);
        let bits = p.put(&[0, 0, 0, 0, 1, 0, 0, 0]);
        let all = p.core("GetDC", &[0]);
        p.core(
            "StretchDIBits",
            &[all, 0, 0, 1, 2, 0, 0, 1, 2, bits, info, 0, 0xCC_0020],
        );
        // (the last row is the top one; its color is blue)
        assert_eq!(p.core("GetPixel", &[all, 0, 0]), 0xFF_0000);
        assert_eq!(p.core("GetPixel", &[all, 0, 1]), 0xFF);
    }

    /// Warcraft II's title: the same picture given over and over.
    #[test]
    fn a_picture_drawn_again_sends_only_the_rows_that_changed() {
        let p = Pretend::new();
        let (w, h) = p.screen();
        let info = header(&p, w, -h, 16, 3, &[0xF800, 0x7E0, 0x1F]);
        let (dc, bits) = section_of(&p, info);
        let all = p.core("GetDC", &[0]);
        let give = |part: Rect| {
            p.shown.borrow_mut().clear();
            let size = [part.l, part.t, part.r - part.l, part.b - part.t].map(i32::cast_unsigned);
            let [x, y, w, h] = size;
            p.core("BitBlt", &[all, x, y, w, h, dc, x, y, 0xCC_0020]);
            super::show(&Cx::new(&p, 0));
            p.shown.borrow().clone()
        };
        let whole = Rect::new(0, 0, w, h);
        // (never on the glass yet: a corner as black as the screen goes too)
        assert_eq!(give(Rect::new(0, 0, 8, 8)), [Rect::new(0, 0, 8, 8)]);
        assert_eq!(give(whole), [whole]);
        assert!(give(whole).is_empty());
        for y in [17, 25, 100] {
            p.write_words(bits + (2 * w * y).cast_unsigned(), &[0xFFFF_FFFF]);
        }
        let want = [Rect::new(0, 16, w, 32), Rect::new(0, 96, w, 104)];
        assert_eq!(give(whole), want);
        assert!(give(whole).is_empty());
        // what is drawn another way goes as it did
        p.core("SetPixel", &[all, 3, 40, 0xFF]);
        super::show(&Cx::new(&p, 0));
        assert_eq!(*p.shown.borrow(), [Rect::new(3, 40, 4, 41)]);
        // and is put right by the picture's next
        assert_eq!(give(whole), [Rect::new(0, 40, w, 48)]);
    }

    #[test]
    fn a_screen_is_scrolled_onto_itself_either_way() {
        let p = Pretend::new();
        let all = p.core("GetDC", &[0]);
        for y in 0..10 {
            p.core("SetPixel", &[all, 0, y, (y + 1) << 3]);
        }
        let row = |y| p.core("GetPixel", &[all, 0, y]);
        let was: Vec<u32> = (0..10).map(row).collect();
        p.core("BitBlt", &[all, 0, 3, 1, 7, all, 0, 0, 0xCC_0020]);
        assert_eq!((3..10).map(row).collect::<Vec<_>>(), was[..7]);
        p.core("BitBlt", &[all, 0, 0, 1, 7, all, 0, 3, 0xCC_0020]);
        assert_eq!((0..7).map(row).collect::<Vec<_>>(), was[..7]);
    }

    #[test]
    fn text_is_written_where_it_was_asked_and_nowhere_else() {
        let p = Pretend::new();
        let all = p.core("GetDC", &[0]);
        p.core("SetBkMode", &[all, 1]);
        p.core("SetTextColor", &[all, 0xFF_FFFF]);
        let s = p.wide("O&K two words");
        let r = p.room(16);
        p.write_words(r, &[100, 100, 160, 200]);
        const CENTER_MIDDLE: u32 = 0x25;
        let high = p.core("DrawTextW", &[all, s, 5, r, 0x400]);
        let wide = p.word(r + 8) - 100;
        assert!(high >= 13 && wide > 13 && wide < 40, "{high} {wide}");
        p.write_words(r, &[100, 100, 160, 200]);
        p.core("DrawTextW", &[all, s, 3, r, CENTER_MIDDLE]);
        let lit = |x, y| p.core("GetPixel", &[all, x, y]) != 0;
        let on: Vec<(u32, u32)> = (0..320)
            .flat_map(|y| (0..240).map(move |x| (x, y)))
            .filter(|&(x, y)| lit(x, y))
            .collect();
        assert!(on.len() > 20);
        assert!(
            on.iter()
                .all(|&(x, y)| (115..145).contains(&x) && (140..160).contains(&y))
        );
        // broken between words
        p.write_words(r, &[0, 0, 60, 0]);
        assert_eq!(p.core("DrawTextW", &[all, s, u32::MAX, r, 0x410]), 2 * high);
    }

    #[test]
    fn a_thing_given_back_is_gone_and_the_system_s_own_stay() {
        let p = Pretend::new();
        let b = p.core("CreateSolidBrush", &[1]);
        assert_eq!(p.core("DeleteObject", &[b]), 1);
        assert_eq!(p.core("DeleteObject", &[b]), 0);
        let white = p.core("GetStockObject", &[0]);
        assert_eq!(p.core("DeleteObject", &[white]), 1);
        let to = p.room(12);
        assert_eq!(p.core("GetObjectW", &[white, 12, to]), 12);
        assert_eq!(p.word(to + 4), 0xFF_FFFF);
    }
}
