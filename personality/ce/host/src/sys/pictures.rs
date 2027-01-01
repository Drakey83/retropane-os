//! `imgdecmp.dll` and the shell's picture loaders: a GIF, JPEG, PNG or BMP
//! made into a bitmap.
//!
//! Rule 0. Windows CE has a library for each kind and hands the picture over
//! in bands; here `rp-still` reads all of them by their first bytes, once,
//! straight into the bitmap the program is given.

use alloc::vec::Vec;

use rp_ce_api::Dll;
use rp_still::Still;

use super::draw::{self, Picture};
use super::{Cx, Sys, gdi, library, res};

/// The longest picture file read.
const MOST: u32 = 8 << 20;
/// `E_FAIL`, `E_INVALIDARG`.
const FAILED: u64 = 0x8000_4005;
const BAD: u64 = 0x8007_0057;

/// `s` as a bitmap `w` x `h`, what is clear in it `under` (none: its own
/// color); 0: no memory. In 24 bits a pixel if a program asked for that, the
/// screen's 16 if not, its bottom row first as Windows' own have it: some
/// read the pixels themselves (Bug Lord).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn made(cx: &Cx<'_>, s: &Still, (w, h): (i32, i32), under: Option<u32>, bits: u32) -> u32 {
    let bits = if bits == 24 { 24 } else { 16 };
    let Some(mut p) = gdi::plain_bitmap(cx, w, h, bits) else {
        return 0;
    };
    p.up = true;
    let size = usize::from(bits / 8);
    let (dw, dh) = (w.unsigned_abs() as usize, h.unsigned_abs() as usize);
    for y in 0..dh {
        let from = &s.px[y * s.h / dh * s.w..][..s.w];
        cx.m.bytes(p.row(y as i32), size * dw, &mut |to| {
            for (x, to) in to.chunks_exact_mut(size).enumerate() {
                let c = from[x * s.w / dw];
                let a = c >> 24;
                let on = under.unwrap_or(if a == 0 { c } else { 0 });
                let mix = |k: u32| {
                    let (c, u) = (c >> k & 0xFF, on >> k & 0xFF);
                    ((c * a + u * (255 - a) + 127) / 255) as u8
                };
                let [b, g, r] = [mix(0), mix(8), mix(16)];
                if size == 3 {
                    to.copy_from_slice(&[b, g, r]);
                } else {
                    to.copy_from_slice(&draw::pack(r, g, b).to_le_bytes());
                }
            }
        });
    }
    gdi::keep(cx, p)
}

/// The size a picture is given: `scale` in a hundred, then no more than
/// `most` across and down (0: any).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn fitted((w, h): (usize, usize), scale: u32, most: (i32, i32)) -> (i32, i32) {
    let (w, h) = (w as u64, h as u64);
    let scale = if scale == 0 {
        100
    } else {
        u64::from(scale.min(1000))
    };
    // (a hundredth's numerator and denominator, the tightest of three)
    let mut by = (scale, 100);
    for (is, most) in [(w, most.0), (h, most.1)] {
        if most > 0 && is * by.0 > most as u64 * by.1 {
            by = (most as u64, is);
        }
    }
    let of = |v: u64| (v * by.0 / by.1).clamp(1, 8192) as i32;
    (of(w), of(h))
}

/// `DecompressImageIndirect`: one structure says all.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn decompress(cx: &Cx<'_>) -> u64 {
    let at = cx.n(0);
    if at == 0 {
        return BAD;
    }
    let r = decompressed(cx, at);
    if r != 0 {
        // (its structure isn't published: what a program gave says why)
        for w in cx.words::<15>(at) {
            cx.m.note("ce: a picture not made, its structure", w);
        }
    }
    r
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn decompressed(cx: &Cx<'_>, at: u32) -> u64 {
    let [
        size,
        room,
        most,
        has,
        to,
        _,
        bits,
        own,
        _,
        scale,
        wide,
        high,
        give,
        _,
        clear,
    ] = cx.words::<15>(at);
    if size < 52 || to == 0 {
        return BAD;
    }
    cx.put(to, &[0]);
    let mut file = Vec::new();
    let mut n = has;
    // (what is in the buffer already, then what the program gives)
    loop {
        let n1 = n.min(most.max(has));
        if file.len() as u32 + n1 > MOST || file.try_reserve(n1 as usize).is_err() {
            return FAILED;
        }
        // (a program with the whole file in its buffer says so each time it is
        // asked: no picture's second part is its first again)
        let mut again = false;
        cx.m.lend(room, n1 as usize, &mut |b| {
            again = !b.is_empty() && *b == *file;
            if !again {
                file.extend_from_slice(b);
            }
        });
        if again || give == 0 || room == 0 || most == 0 {
            break;
        }
        n = cx.m.call(give, [room, most, own, 0]);
        if n == 0 || n > most {
            break;
        }
    }
    let Some(s) = rp_still::read(&file) else {
        cx.m.note("ce: a picture of no kind known, bytes", file.len() as u32);
        return FAILED;
    };
    drop(file);
    let most = (wide.cast_signed(), high.cast_signed());
    // (red is a color's low byte here; with every bit set there is none)
    let under = (size >= 60 && clear != u32::MAX).then(|| clear.swap_bytes() >> 8);
    let h = made(cx, &s, fitted((s.w, s.h), scale, most), under, bits);
    cx.put(to, &[h]);
    if h == 0 { FAILED } else { 0 }
}

/// The picture file at `at` as a bitmap; 0: it is none.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn of_memory(cx: &Cx<'_>, at: u32, len: u32) -> u32 {
    if len >= 54 && cx.half(at) == 0x4D42 {
        let Some(from) = gdi::picture(cx, at + 14, 0) else {
            return 0;
        };
        let bits = cx.byte(at + 10) as u32 | u32::from(cx.half(at + 11)) << 8;
        let bytes = from.pitch * from.h.unsigned_abs();
        if bits > len || bytes > len - bits {
            return 0;
        }
        return gdi::new_picture(cx, from).map_or(0, |p: Picture| {
            cx.m.copy(p.at, at + bits, bytes);
            gdi::keep(cx, p)
        });
    }
    let mut s = None;
    cx.m.lend(at, len as usize, &mut |b| s = rp_still::read(b));
    s.map_or(0, |s| made(cx, &s, (s.w as i32, s.h as i32), None, 16))
}

/// `SHLoadImageFile` and `SHLoadDIBitmap`: a file's name.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn of_file(cx: &Cx<'_>) -> u64 {
    let mode = cx.alloc(8);
    cx.put(mode, &[0x62_0072, 0]); // "rb"
    let f = cx.m.system(Sys::OpenFile, [cx.n(0), mode, 0, 0]);
    cx.free(mode);
    if f == 0 {
        return 0;
    }
    cx.m.system(Sys::Fseek, [f, 0, 2, 0]);
    let len = cx.m.system(Sys::Ftell, [f, 0, 0, 0]);
    cx.m.system(Sys::Fseek, [f, 0, 0, 0]);
    let mut h = 0;
    if (1..=MOST).contains(&len) {
        let at = cx.alloc(len);
        if at != 0 {
            let got = cx.m.system(Sys::ReadFile, [at, 1, len, f]);
            h = of_memory(cx, at, got.min(len));
            cx.free(at);
        }
    }
    cx.m.system(Sys::CloseFile, [f, 0, 0, 0]);
    h.into()
}

/// `SHLoadImageResource`: a module and a number of its `GIF`s.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn of_resource(cx: &Cx<'_>) -> u64 {
    res::named(cx, cx.n(0), "GIF", cx.n(1)).map_or(0, |(at, len)| of_memory(cx, at, len).into())
}

library!(Dll::Imgdecmp, LIST, FUNS, 0, {
    "DecompressImageIndirect" => decompress,
});

/// The two loaders `coredll` and `aygshell` have.
pub mod files {
    use super::super::library;

    library!(rp_ce_api::Dll::Coredll, LIST, FUNS, 0, {
        "SHLoadDIBitmap" => super::of_file,
    });

    /// The shell's.
    pub mod shell {
        use super::super::super::library;

        library!(rp_ce_api::Dll::Aygshell, LIST, FUNS, 0, {
            "SHLoadImageFile" => super::super::of_file,
            "SHLoadImageResource" => super::super::of_resource,
        });
    }
}

/// No telephone and no browser's store in it: what asks is told so.
pub mod none {
    use super::super::{Cx, library};

    /// `ERROR_NO_MORE_ITEMS`: nothing is kept.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn empty(cx: &Cx<'_>) -> u64 {
        cx.m.error(259);
        0
    }

    library!(rp_ce_api::Dll::Wininet, LIST, FUNS, 0, {
        "FindFirstUrlCacheEntryW" => empty,
        "FindFirstUrlCacheEntryExW" => empty,
        "FindNextUrlCacheEntryW" => empty,
        "FindNextUrlCacheEntryExW" => empty,
        "FindCloseUrlCache" => |_| 1,
    });

    /// Text messages.
    pub mod sms {
        use super::super::super::library;

        // (`E_FAIL`: there is no radio)
        library!(rp_ce_api::Dll::Sms, LIST, FUNS, 0, {
            "SmsOpen" => |_| 0x8000_4005,
            "SmsClose" => |_| 0,
            "SmsSendMessage" => |_| 0x8000_4005,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Machine, pretend::Pretend};
    use super::*;

    const GIF: &[u8] = include_bytes!("../../../../../lib/still/tests-data/flat.gif");

    #[test]
    fn sizes_follow_the_scale_and_the_most() {
        assert_eq!(fitted((640, 480), 100, (0, 0)), (640, 480));
        assert_eq!(fitted((640, 480), 50, (0, 0)), (320, 240));
        assert_eq!(fitted((640, 480), 100, (240, 320)), (240, 180));
        assert_eq!(fitted((640, 480), 100, (10_000, 10_000)), (640, 480));
        assert_eq!(fitted((4000, 1), 100, (40, 40)), (40, 1));
    }

    #[test]
    fn a_picture_in_the_buffer_becomes_a_bitmap() {
        let p = Pretend::new();
        let s = rp_still::read(GIF).unwrap();
        let (buffer, out) = (p.put(GIF), p.room(4));
        let n = GIF.len() as u32;
        let info = p.room(60);
        p.write_words(
            info,
            &[60, buffer, n, n, out, 0, 0, 0, 0, 100, 0, 0, 0, 0, u32::MAX],
        );
        assert_eq!(p.ask(Dll::Imgdecmp, "DecompressImageIndirect", &[info]), 0);
        let h = p.word(out);
        let cx = Cx::new(&p, 0);
        assert_eq!(gdi::size(&cx, h), Some((s.w as i32, s.h as i32)));
        // one that is no picture is told as such, and no handle left
        p.write(buffer, &[0; 8]);
        assert_eq!(
            p.ask(Dll::Imgdecmp, "DecompressImageIndirect", &[info]),
            FAILED
        );
        assert_eq!(p.word(out), 0);
    }

    #[test]
    fn a_program_that_gives_the_whole_file_each_time_is_asked_twice() {
        let mut p = Pretend::new();
        // (it says "all of it" for ever, as PocketHAL's do)
        p.script = Box::new(|_, _, _| GIF.len() as u32);
        let (buffer, out, info) = (p.put(GIF), p.room(4), p.room(60));
        let n = GIF.len() as u32;
        p.write_words(
            info,
            &[
                60,
                buffer,
                n,
                0,
                out,
                0,
                24,
                0,
                0,
                100,
                8192,
                8192,
                0x1000,
                0,
                u32::MAX,
            ],
        );
        assert_eq!(p.ask(Dll::Imgdecmp, "DecompressImageIndirect", &[info]), 0);
        assert_ne!(p.word(out), 0);
        // the 24 bits it asked for, each red, green and blue where Windows
        // has them, the bottom row first
        let s = rp_still::read(GIF).unwrap();
        let about = p.room(24);
        assert_eq!(p.core("GetObjectW", &[p.word(out), 24, about]), 24);
        let [_, w, h, pitch, bits, at] = Cx::new(&p, 0).words::<6>(about);
        assert_eq!((w as usize, h as usize, bits), (s.w, s.h, 24 << 16 | 1));
        assert_eq!(pitch, (3 * w).next_multiple_of(4));
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w / 2, h / 3)] {
            let mut px = [0; 4];
            p.read(at + (h - 1 - y) * pitch + 3 * x, &mut px[..3]);
            let is = s.px[(y * w + x) as usize];
            assert_eq!(u32::from_le_bytes(px), is & 0xFF_FFFF, "{x},{y}");
        }
    }
}
