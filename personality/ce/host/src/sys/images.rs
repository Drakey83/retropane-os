//! Picture lists (`ImageList_...`): small pictures all one size, side by
//! side in as few bitmaps as they came in.
//!
//! Rule 0. Windows keeps a list as one long strip, made again and copied
//! each time it grows, with a second strip of one bit a pixel for what is
//! seen through, whether anything is. Here each bitmap added is kept as it
//! came, and a picture is a place in it: adding never copies the others, and
//! a list with no mask is drawn in one pass.

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::desk::desk;
use super::{Cx, gdi, library, res};
use crate::windows::Rect;

/// The first list's number less one: no address of anything.
const FIRST: u32 = 0xCE03_0000;
/// `CLR_NONE`; `CLR_DEFAULT`: the color of its first pixel.
const NO_COLOR: u32 = 0xFFFF_FFFF;
const FIRST_PIXEL: u32 = 0xFF00_0000;
const FAILED: u64 = 0xFFFF_FFFF;

/// One picture: its bitmap, the bitmap of what is seen through (0: none),
/// or the color that is, and how far along both it lies.
#[derive(Clone, Copy, Debug)]
struct One {
    bitmap: u32,
    mask: u32,
    key: Option<u32>,
    x: i32,
}

/// A list.
#[derive(Clone, Debug, Default)]
pub struct Images {
    h: u32,
    side: (i32, i32),
    all: Vec<One>,
    /// The bitmaps, ours to end.
    own: Vec<u32>,
    back: Option<u32>,
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn make(cx: &Cx<'_>, side: (i32, i32)) -> u32 {
    desk(cx, |d| {
        let h = d.images.last().map_or(FIRST, |i| i.h) + 1;
        d.images.push(Images {
            h,
            side,
            ..Images::default()
        });
        h
    })
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn of<R>(cx: &Cx<'_>, f: impl FnOnce(&mut Images) -> R) -> Option<R> {
    desk(cx, |d| d.images.iter_mut().find(|i| i.h == cx.n(0)).map(f))
}

/// A bitmap's pictures put at the end of list `h`: the first one's place.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn add(cx: &Cx<'_>, h: u32, bitmap: u32, mask: u32, key: Option<u32>) -> u64 {
    let Some((ours, wide)) = gdi::double(cx, bitmap) else {
        return FAILED;
    };
    let mask = gdi::double(cx, mask).map_or(0, |m| m.0);
    let key = match key {
        Some(FIRST_PIXEL) => gdi::pixel(cx, ours, 0, 0),
        Some(NO_COLOR) => None,
        k => k,
    };
    let at = desk(cx, |d| {
        let i = d.images.iter_mut().find(|i| i.h == h)?;
        let at = i.all.len();
        let n = wide / i.side.0.max(1);
        i.own.push(ours);
        if mask != 0 {
            i.own.push(mask);
        }
        i.all.extend((0..n).map(|k| One {
            bitmap: ours,
            mask,
            key,
            x: k * i.side.0,
        }));
        Some(at)
    });
    at.map_or_else(
        || {
            gdi::drop_picture(cx, ours);
            gdi::drop_picture(cx, mask);
            FAILED
        },
        |at| at as u64,
    )
}

/// `ImageList_Draw...`: a list, which, a context, where, how much of it (0:
/// all).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn draw(cx: &Cx<'_>, (w, h): (i32, i32)) -> u64 {
    let k = cx.n(1) as usize;
    let Some(Some((one, side, back))) = of(cx, |i| i.all.get(k).map(|&o| (o, i.side, i.back)))
    else {
        return 0;
    };
    let (dc, x, y) = (cx.n(2), cx.i(3), cx.i(4));
    let w = if w <= 0 { side.0 } else { w.min(side.0) };
    let h = if h <= 0 { side.1 } else { h.min(side.1) };
    let to = Rect::new(x, y, x + w, y + h);
    let area = Rect::new(one.x, 0, one.x + w, h);
    let seen_through = one.mask != 0 || one.key.is_some();
    if let Some(c) = back.filter(|_| seen_through) {
        gdi::put_box(cx, dc, to, c);
    }
    let put = |bitmap, way, key| gdi::put_picture(cx, dc, to, (bitmap, area), way, key);
    if one.mask == 0 {
        put(one.bitmap, COPY, one.key);
    } else {
        // (the mask's ones leave what is there, its zeros the picture)
        put(one.bitmap, XOR, None);
        put(one.mask, AND, None);
        put(one.bitmap, XOR, None);
    }
    1
}

const COPY: u8 = 0xCC;
const XOR: u8 = 0x66;
const AND: u8 = 0x88;

/// `ImageList_LoadImageW`: a module, a name, how wide each, room, the color
/// seen through, a kind (0: a bitmap).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn load(cx: &Cx<'_>) -> u64 {
    let bitmap = if cx.n(5) == 0 {
        res::bitmap(cx) as u32
    } else {
        0
    };
    let Some((w, h)) = gdi::size(cx, bitmap) else {
        return 0;
    };
    let each = if cx.i(2) > 0 { cx.i(2) } else { w.min(h) };
    let list = make(cx, (each, h));
    add(cx, list, bitmap, 0, Some(cx.n(4)));
    gdi::drop_picture(cx, bitmap);
    list.into()
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn close(cx: &Cx<'_>) -> u64 {
    let gone = desk(cx, |d| {
        let at = d.images.iter().position(|i| i.h == cx.n(0))?;
        Some(d.images.remove(at))
    });
    let there = gone.is_some();
    for b in gone.into_iter().flat_map(|i| i.own) {
        gdi::drop_picture(cx, b);
    }
    there.into()
}

/// `ImageList_Remove`: one, or all (-1).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn remove(cx: &Cx<'_>) -> u64 {
    let gone = of(cx, |i| {
        if cx.n(1) == u32::MAX {
            i.all.clear();
            return Some(core::mem::take(&mut i.own));
        }
        let k = cx.n(1) as usize;
        (k < i.all.len()).then(|| {
            i.all.remove(k);
            Vec::new()
        })
    })
    .flatten();
    let there = gone.is_some();
    for b in gone.into_iter().flatten() {
        gdi::drop_picture(cx, b);
    }
    there.into()
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "ImageList_Create" => |c| u64::from(make(c, (c.i(0), c.i(1)))),
    "ImageList_Destroy" => close,
    "ImageList_Add" => |c| add(c, c.n(0), c.n(1), c.n(2), None),
    "ImageList_AddMasked" => |c| add(c, c.n(0), c.n(1), 0, Some(c.n(2))),
    "ImageList_LoadImage" => load,
    "ImageList_Remove" => remove,
    "ImageList_GetImageCount" => |c| of(c, |i| i.all.len() as u64).unwrap_or(0),
    "ImageList_GetIconSize" => |c| {
        let side = of(c, |i| i.side);
        if let Some((w, h)) = side {
            c.put(c.n(1), &[w.cast_unsigned()]);
            c.put(c.n(2), &[h.cast_unsigned()]);
        }
        side.is_some().into()
    },
    "ImageList_Draw" => |c| draw(c, (0, 0)),
    "ImageList_DrawEx" => |c| draw(c, (c.i(5), c.i(6))),
    "ImageList_SetBkColor" => |c| {
        let new = Some(c.n(1)).filter(|&k| k != NO_COLOR);
        let was = of(c, |i| core::mem::replace(&mut i.back, new)).flatten();
        was.unwrap_or(NO_COLOR).into()
    },
    "ImageList_GetBkColor" => |c| of(c, |i| i.back).flatten().unwrap_or(NO_COLOR).into(),
    // (a program's icons aren't read yet: none is added)
    "ImageList_ReplaceIcon" => |_| FAILED,
});

#[cfg(test)]
mod tests {
    use super::super::pretend::Pretend;

    /// A bitmap of `w` by 2, column `k` of color `f(k)`.
    fn strip(p: &Pretend, w: u32, f: impl Fn(u32) -> u32) -> u32 {
        let b = p.core("CreateBitmap", &[w, 2, 1, 16, 0]);
        let dc = p.core("CreateCompatibleDC", &[0]);
        p.core("SelectObject", &[dc, b]);
        for x in 0..w {
            p.core("SetPixel", &[dc, x, 0, f(x)]);
            p.core("SetPixel", &[dc, x, 1, f(x)]);
        }
        p.core("DeleteDC", &[dc]);
        b
    }

    #[test]
    fn pictures_are_added_drawn_seen_through_and_ended() {
        const PINK: u32 = 0xFF_00FF;
        const RED: u32 = 0xFF;
        const WHITE: u32 = 0xFF_FFFF;
        const BLUE: u32 = 0xFF_0000;
        let p = Pretend::new();
        let on = strip(&p, 4, |_| BLUE);
        let dc = p.core("CreateCompatibleDC", &[0]);
        p.core("SelectObject", &[dc, on]);
        let at = |x| p.core("GetPixel", &[dc, x, 1]);

        let l = p.core("ImageList_Create", &[2, 2, 0, 1, 1]);
        let b = strip(&p, 4, |x| if x & 1 == 0 { PINK } else { RED });
        assert_eq!(p.core("ImageList_AddMasked", &[l, b, PINK]), 0);
        assert_eq!(p.core("ImageList_GetImageCount", &[l]), 2);
        // the list has its own: the program's may go
        p.core("DeleteObject", &[b]);
        assert_eq!(p.core("ImageList_Draw", &[l, 1, dc, 1, 0, 0]), 1);
        assert_eq!([at(0), at(1), at(2), at(3)], [BLUE, BLUE, RED, BLUE]);
        // a mask: where it is white, what was there stays
        let b = strip(&p, 2, |_| RED);
        let m = strip(&p, 2, |x| if x == 0 { WHITE } else { 0 });
        assert_eq!(p.core("ImageList_Add", &[l, b, m]), 2);
        assert_eq!(p.core("ImageList_Draw", &[l, 2, dc, 0, 0, 0]), 1);
        assert_eq!([at(0), at(1)], [BLUE, RED]);
        assert_eq!(p.core("ImageList_Draw", &[l, 3, dc, 0, 0, 0]), 0);
        assert_eq!(p.core("ImageList_Remove", &[l, 0]), 1);
        assert_eq!(p.core("ImageList_GetImageCount", &[l]), 2);
        assert_eq!(p.core("ImageList_Destroy", &[l]), 1);
        assert_eq!(p.core("ImageList_Destroy", &[l]), 0);
    }
}
