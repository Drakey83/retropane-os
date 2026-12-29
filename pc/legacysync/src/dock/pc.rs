//! What the dock's answers ask of this PC: its clipboard, where it is,
//! whether somebody is at it, its pictures, its folders and its time.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::null_mut;

use super::ask::{Folders, Pc};
use crate::capture::mp4::Guid;

type Ptr = *mut c_void;

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(h: Ptr) -> i32;
    fn CloseClipboard() -> i32;
    fn GetClipboardData(kind: u32) -> Ptr;
    fn OpenInputDesktop(flags: u32, inherit: i32, access: u32) -> Ptr;
    fn GetUserObjectInformationW(h: Ptr, what: i32, out: Ptr, n: u32, need: *mut u32) -> i32;
    fn CloseDesktop(h: Ptr) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(h: Ptr) -> Ptr;
    fn GlobalUnlock(h: Ptr) -> i32;
    fn GlobalSize(h: Ptr) -> usize;
    fn GetDynamicTimeZoneInformation(z: *mut Zone) -> u32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(r: Ptr, how: u32) -> i32;
    fn CoCreateInstance(
        class: *const Guid,
        outer: Ptr,
        ctx: u32,
        id: *const Guid,
        out: *mut Ptr,
    ) -> i32;
}
#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHCreateMemStream(b: *const u8, n: u32) -> Ptr;
}
#[link(name = "gdiplus")]
unsafe extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const Start, out: Ptr) -> i32;
    fn GdipCreateBitmapFromStream(s: Ptr, out: *mut Ptr) -> i32;
    fn GdipCreateBitmapFromScan0(
        w: i32,
        h: i32,
        stride: i32,
        format: i32,
        px: *mut u8,
        out: *mut Ptr,
    ) -> i32;
    fn GdipDisposeImage(i: Ptr) -> i32;
    fn GdipGetImageWidth(i: Ptr, w: *mut u32) -> i32;
    fn GdipGetImageHeight(i: Ptr, h: *mut u32) -> i32;
    fn GdipGetPropertyItemSize(i: Ptr, id: u32, n: *mut u32) -> i32;
    fn GdipGetPropertyItem(i: Ptr, id: u32, n: u32, out: Ptr) -> i32;
    fn GdipImageRotateFlip(i: Ptr, how: i32) -> i32;
    fn GdipGetImageGraphicsContext(i: Ptr, g: *mut Ptr) -> i32;
    fn GdipSetInterpolationMode(g: Ptr, m: i32) -> i32;
    fn GdipSetPixelOffsetMode(g: Ptr, m: i32) -> i32;
    fn GdipDrawImageRectRectI(
        g: Ptr,
        i: Ptr,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        unit: i32,
        attributes: Ptr,
        abort: Ptr,
        ctx: Ptr,
    ) -> i32;
    fn GdipDeleteGraphics(g: Ptr) -> i32;
}

/// `GdiplusStartupInput`.
#[repr(C)]
struct Start {
    version: u32,
    debug: Ptr,
    no_thread: i32,
    no_codecs: i32,
}

/// `DYNAMIC_TIME_ZONE_INFORMATION`.
#[repr(C)]
struct Zone {
    bias: i32,
    standard: [u16; 32],
    standard_at: [u16; 8],
    standard_bias: i32,
    daylight: [u16; 32],
    daylight_at: [u16; 8],
    daylight_bias: i32,
    key: [u16; 128],
    fixed: u8,
}

/// This PC.
pub struct ThisPc;

/// A COM object's function `i`.
///
/// # Safety
/// `o` is a live COM object whose function `i` is an `F`.
unsafe fn method<F: Copy>(o: Ptr, i: usize) -> F {
    // SAFETY: an object starts with its table's address, as the caller says.
    unsafe { *(*o.cast::<*const Ptr>()).add(i).cast::<F>() }
}

type Unknown = unsafe extern "system" fn(Ptr) -> u32;

/// A COM object let go when dropped.
struct Com(Ptr);
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: a live object of ours; `Release` is every table's third.
        unsafe { method::<Unknown>(self.0, 2)(self.0) };
    }
}

struct Image(Ptr);
impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: a GDI+ image of ours, let go once.
        unsafe { GdipDisposeImage(self.0) };
    }
}

fn gdi_plus() -> bool {
    use std::sync::OnceLock;
    static UP: OnceLock<bool> = OnceLock::new();
    *UP.get_or_init(|| {
        let mut token = 0;
        let s = Start {
            version: 1,
            debug: null_mut(),
            no_thread: 0,
            no_codecs: 0,
        };
        // SAFETY: the input is read during the call; up for the program's
        // life.
        unsafe { GdiplusStartup(&raw mut token, &raw const s, null_mut()) == 0 }
    })
}

impl Pc for ThisPc {
    fn clipboard(&self) -> Option<String> {
        const UNICODE: u32 = 13;
        // (another program may hold it a moment)
        for _ in 0..20 {
            // SAFETY: the clipboard is ours between open and close; its
            // text is read within the length Windows gives for it.
            unsafe {
                if OpenClipboard(null_mut()) == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    continue;
                }
                let h = GetClipboardData(UNICODE);
                let mut text = None;
                if !h.is_null() {
                    let p = GlobalLock(h).cast::<u16>();
                    if !p.is_null() {
                        let all = std::slice::from_raw_parts(p, GlobalSize(h) / 2);
                        let n = all.iter().position(|&c| c == 0).unwrap_or(all.len());
                        text = Some(String::from_utf16_lossy(&all[..n]));
                        GlobalUnlock(h);
                    }
                }
                CloseClipboard();
                return text;
            }
        }
        None
    }

    fn place(&self) -> Option<(f64, f64)> {
        // CLSID_Location, IID_ILocation, IID_ILatLongReport
        static LOCATION: Guid = Guid(
            0xe5b8_e079,
            0xee6d,
            0x4e33,
            [0xa4, 0x38, 0xc8, 0x7f, 0x2e, 0x95, 0x92, 0x54],
        );
        static ILOCATION: Guid = Guid(
            0xab2e_ce69,
            0x56d9,
            0x4f28,
            [0xb5, 0x25, 0xde, 0x1b, 0x0e, 0xe4, 0x42, 0x37],
        );
        static LAT_LONG: Guid = Guid(
            0x7fed_806d,
            0x0ef8,
            0x4f07,
            [0x80, 0xac, 0x36, 0xa0, 0xbe, 0xae, 0x31, 0x34],
        );
        type Report = unsafe extern "system" fn(Ptr, *const Guid, *mut Ptr) -> i32;
        type Query = Report;
        type Number = unsafe extern "system" fn(Ptr, *mut f64) -> i32;
        // SAFETY: COM on this thread (one of the dock's own); each object
        // is checked and let go; the places in the tables are
        // LocationApi.h's.
        unsafe {
            CoInitializeEx(null_mut(), 0);
            let mut l: Ptr = null_mut();
            if CoCreateInstance(
                &raw const LOCATION,
                null_mut(),
                1 | 4,
                &raw const ILOCATION,
                &raw mut l,
            ) < 0
                || l.is_null()
            {
                return None;
            }
            let l = Com(l);
            // Windows needs a moment to find itself the first time
            for _ in 0..20 {
                let mut r: Ptr = null_mut();
                if method::<Report>(l.0, 5)(l.0, &raw const LAT_LONG, &raw mut r) >= 0
                    && !r.is_null()
                {
                    let r = Com(r);
                    let mut p: Ptr = null_mut();
                    if method::<Query>(r.0, 0)(r.0, &raw const LAT_LONG, &raw mut p) < 0 {
                        return None;
                    }
                    let p = Com(p);
                    let (mut lat, mut lon) = (0.0, 0.0);
                    let ok = method::<Number>(p.0, 6)(p.0, &raw mut lat) >= 0
                        && method::<Number>(p.0, 7)(p.0, &raw mut lon) >= 0;
                    return ok.then_some((lat, lon));
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
        None
    }

    fn attended(&self) -> bool {
        // the desktop that has the keyboard is the user's own ("Default"),
        // not the lock screen's or an administrator question's
        const READ: u32 = 1;
        const NAME: i32 = 2;
        // SAFETY: the desktop is closed once; the name's buffer is given
        // with its length.
        unsafe {
            let d = OpenInputDesktop(0, 0, READ);
            if d.is_null() {
                return false;
            }
            let mut b = [0u16; 32];
            let ok = GetUserObjectInformationW(
                d,
                NAME,
                b.as_mut_ptr().cast(),
                size_of_val(&b) as u32,
                null_mut(),
            ) != 0;
            CloseDesktop(d);
            ok && String::from_utf16_lossy(&b)
                .trim_end_matches('\0')
                .eq_ignore_ascii_case("default")
        }
    }

    fn square(&self, picture: &[u8], side: usize) -> Option<(usize, Vec<u32>)> {
        const ARGB: i32 = 0x26_200A;
        const ORIENTATION: u32 = 0x112;
        if !gdi_plus() || side == 0 {
            return None;
        }
        // SAFETY: GDI+ is up; every object is checked and let go once, the
        // stream after the image read from it; the pixels outlive the
        // image drawn into them.
        unsafe {
            let s = SHCreateMemStream(picture.as_ptr(), u32::try_from(picture.len()).ok()?);
            if s.is_null() {
                return None;
            }
            let _s = Com(s);
            let mut i: Ptr = null_mut();
            if GdipCreateBitmapFromStream(s, &raw mut i) != 0 || i.is_null() {
                return None;
            }
            let i = Image(i);
            // as the camera held it: PropertyItem {id, length, type, value}
            let mut n = 0u32;
            if GdipGetPropertyItemSize(i.0, ORIENTATION, &raw mut n) == 0 && (24..256).contains(&n)
            {
                let mut b = [0u64; 32];
                if GdipGetPropertyItem(i.0, ORIENTATION, n, b.as_mut_ptr().cast()) == 0 {
                    let v = b[2] as *const u16;
                    let how = if v.is_null() { 1 } else { v.read_unaligned() };
                    let turn = match how {
                        3 => 2,
                        6 => 1,
                        8 => 3,
                        _ => 0,
                    };
                    if turn > 0 {
                        GdipImageRotateFlip(i.0, turn);
                    }
                }
            }
            let (mut w, mut h) = (0u32, 0u32);
            GdipGetImageWidth(i.0, &raw mut w);
            GdipGetImageHeight(i.0, &raw mut h);
            let from = w.min(h) as i32;
            let to = side.min(from as usize);
            if to == 0 {
                return None;
            }
            let mut px = vec![0u32; to * to];
            {
                let mut o: Ptr = null_mut();
                let made = GdipCreateBitmapFromScan0(
                    to as i32,
                    to as i32,
                    to as i32 * 4,
                    ARGB,
                    px.as_mut_ptr().cast(),
                    &raw mut o,
                );
                if made != 0 || o.is_null() {
                    return None;
                }
                let o = Image(o);
                let mut g: Ptr = null_mut();
                if GdipGetImageGraphicsContext(o.0, &raw mut g) != 0 {
                    return None;
                }
                // high quality, bicubic
                GdipSetInterpolationMode(g, 7);
                GdipSetPixelOffsetMode(g, 2);
                let drawn = GdipDrawImageRectRectI(
                    g,
                    i.0,
                    0,
                    0,
                    to as i32,
                    to as i32,
                    (w as i32 - from) / 2,
                    (h as i32 - from) / 2,
                    from,
                    from,
                    2,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
                GdipDeleteGraphics(g);
                if drawn != 0 {
                    return None;
                }
            }
            Some((to, px))
        }
    }

    fn folders(&self) -> Folders {
        use crate::window::shell::known;
        let id = |a, b, c, d| known(&Guid(a, b, c, d)).unwrap_or_default();
        Folders {
            pictures: id(
                0x33e2_8130,
                0x4e1e,
                0x4676,
                [0x83, 0x5a, 0x98, 0x39, 0x5c, 0x3b, 0xc3, 0xbb],
            ),
            documents: id(
                0xfdd3_9ad0,
                0x238f,
                0x46af,
                [0xad, 0xb4, 0x6c, 0x85, 0x48, 0x03, 0x69, 0xc7],
            ),
            downloads: id(
                0x374d_e290,
                0x123f,
                0x4565,
                [0x91, 0x64, 0x39, 0xc4, 0x92, 0x5e, 0x46, 0x7b],
            ),
            desktop: id(
                0xb4bf_cc3a,
                0xdb2c,
                0x424c,
                [0xb0, 0x29, 0x7f, 0xe9, 0x9a, 0x87, 0xc6, 0x41],
            ),
        }
    }

    fn time(&self) -> (i64, i32) {
        let utc = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        // SAFETY: a structure of plain numbers, filled by Windows.
        let (state, z) = unsafe {
            let mut z: Zone = std::mem::zeroed();
            (GetDynamicTimeZoneInformation(&raw mut z), z)
        };
        let now = if state == 2 {
            z.daylight_bias
        } else {
            z.standard_bias
        };
        (utc, -(z.bias + now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An 8 x 4 BMP, its left half red and its right half blue: the middle
    /// square is half of each.
    #[test]
    fn a_pictures_middle_square_is_taken() {
        let (w, h) = (8usize, 4usize);
        let mut b = vec![b'B', b'M'];
        let size = 54 + w * h * 3;
        for v in [size as u32, 0, 54, 40, w as u32, h as u32, 1 | 24 << 16] {
            b.extend(v.to_le_bytes());
        }
        b.extend([0u8; 24]);
        for _ in 0..h {
            for x in 0..w {
                b.extend(if x < 4 { [0, 0, 255] } else { [255, 0, 0] });
            }
        }
        let (n, px) = ThisPc.square(&b, 96).expect("a picture");
        assert_eq!((n, px.len()), (4, 16));
        assert_eq!(px[0], 0xFFFF_0000);
        assert_eq!(px[3], 0xFF00_00FF);
        assert!(ThisPc.square(b"not a picture", 96).is_none());
    }

    #[test]
    fn the_time_is_this_pcs() {
        let (utc, east) = ThisPc.time();
        assert!(utc > 1_700_000_000 && (-720..=840).contains(&east));
        assert!(ThisPc.folders().documents.is_dir());
    }
}
