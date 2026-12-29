//! Small things asked of Windows: a drive's room and number, the Documents
//! folder, files picked, a word to the user.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use super::frame::Window;
use crate::capture::mp4::{Guid, wide};

type Ptr = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDiskFreeSpaceExW(p: *const u16, mine: *mut u64, all: *mut u64, free: *mut u64) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        n: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: *mut u16,
        sn: u32,
    ) -> i32;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: Ptr,
        at: *const u16,
        name: *const u16,
        kinds: u32,
        kind: *mut u32,
        out: Ptr,
        n: *mut u32,
    ) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn TzSpecificLocalTimeToSystemTime(
        zone: *const c_void,
        local: *const [u16; 8],
        utc: *mut [u16; 8],
    ) -> i32;
}
#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(o: *mut Open) -> i32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, who: Ptr, out: *mut *mut u16) -> i32;
    fn SHFileOperationW(op: *mut FileOp) -> i32;
}

/// `SHFILEOPSTRUCTW` (64-bit: natural alignment).
#[repr(C)]
struct FileOp {
    owner: Ptr,
    func: u32,
    from: *const u16,
    to: *const u16,
    flags: u16,
    aborted: i32,
    mappings: Ptr,
    title: *const u16,
}

/// `files` moved to the Recycle Bin, quietly (no Windows box: the page
/// asked already).
pub(super) fn recycle(files: &[PathBuf]) -> Result<(), String> {
    // FO_DELETE; FOF_SILENT | FOF_NOCONFIRMATION | FOF_ALLOWUNDO |
    // FOF_NOERRORUI
    const DELETE: u32 = 3;
    const QUIET_UNDO: u16 = 0x0004 | 0x0010 | 0x0040 | 0x0400;
    // each path ended by 0, the list by another
    let mut from: Vec<u16> = Vec::new();
    for f in files {
        from.extend(f.display().to_string().encode_utf16());
        from.push(0);
    }
    from.push(0);
    let mut op = FileOp {
        owner: null_mut(),
        func: DELETE,
        from: from.as_ptr(),
        to: std::ptr::null(),
        flags: QUIET_UNDO,
        aborted: 0,
        mappings: null_mut(),
        title: std::ptr::null(),
    };
    // SAFETY: `op` filled as the call wants it, `from` alive across it.
    let r = unsafe { SHFileOperationW(&raw mut op) };
    if r != 0 || op.aborted != 0 {
        return Err(format!(
            "Some videos couldn't go to the Recycle Bin ({r:#x})"
        ));
    }
    Ok(())
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: Ptr);
}
#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(h: Ptr, text: *const u16, title: *const u16, how: u32) -> i32;
}

/// `OPENFILENAMEW`.
#[repr(C)]
struct Open {
    size: u32,
    owner: Ptr,
    instance: Ptr,
    filter: *const u16,
    custom: *mut u16,
    custom_n: u32,
    index: u32,
    file: *mut u16,
    file_n: u32,
    title_out: *mut u16,
    title_n: u32,
    start: *const u16,
    title: *const u16,
    flags: u32,
    offsets: [u16; 2],
    ext: *const u16,
    data: isize,
    hook: Ptr,
    template: *const u16,
    reserved: Ptr,
    reserved2: u32,
    flags_ex: u32,
}

/// Bytes free on `at`'s drive, and in all.
pub(super) fn room(at: &Path) -> Option<(u64, u64)> {
    let (p, mut free, mut all) = (wide(&at.display().to_string()), 0, 0);
    // SAFETY: `p` ended by 0; two numbers written.
    let ok = unsafe { GetDiskFreeSpaceExW(p.as_ptr(), &raw mut free, &raw mut all, null_mut()) };
    (ok != 0).then_some((free, all))
}

/// The owner's text size in Windows' settings, in percent: the page grows
/// by it, so the window does too.
pub(super) fn text_size() -> i32 {
    let (at, name) = (
        wide(r"Software\Microsoft\Accessibility"),
        wide("TextScaleFactor"),
    );
    let (mut v, mut n) = (0u32, 4u32);
    // HKEY_CURRENT_USER, a number alone
    let user = 0x8000_0001_u32 as i32 as isize as Ptr;
    // SAFETY: two texts ended by 0; four bytes written to `v`.
    let hr = unsafe {
        RegGetValueW(
            user,
            at.as_ptr(),
            name.as_ptr(),
            0x10,
            null_mut(),
            (&raw mut v).cast(),
            &raw mut n,
        )
    };
    if hr == 0 && (100..=225).contains(&v) {
        v as i32
    } else {
        100
    }
}

/// Minutes east of UTC this PC is at the wall time `t` (minutes from 1970).
pub(crate) fn east(t: u32) -> i32 {
    use rp_pim::date;
    let d = date::date_of(date::day_of(t));
    let n = |v: u32| v as u16;
    let (m, h) = (n(t % 60), n(t / 60 % 24));
    // SYSTEMTIME: year, month, weekday, day, hour, minute, second, ms
    let local = [d.year as u16, d.month.into(), 0, d.day.into(), h, m, 0, 0];
    let mut utc = [0u16; 8];
    // SAFETY: two SYSTEMTIMEs (eight 16-bit numbers), this PC's own zone.
    let ok = unsafe {
        TzSpecificLocalTimeToSystemTime(std::ptr::null(), &raw const local, &raw mut utc)
    };
    if ok == 0 {
        return 0;
    }
    // (never a whole day apart: which day follows from the hours)
    let of = |s: &[u16; 8]| i32::from(s[4]) * 60 + i32::from(s[5]);
    let days = match (utc[3], local[3]) {
        (u, l) if u == l => 0,
        (u, l) if u == l + 1 || (u == 1 && l > 27) => 1440,
        _ => -1440,
    };
    of(&local) - of(&utc) - days
}

/// The serial number of the volume whose root is `at` (0: it has none).
pub(super) fn serial(at: &Path) -> u32 {
    let (p, mut n) = (wide(&at.display().to_string()), 0);
    // SAFETY: as above; what isn't wanted is null, as its page allows.
    unsafe {
        GetVolumeInformationW(
            p.as_ptr(),
            null_mut(),
            0,
            &raw mut n,
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        );
    }
    n
}

/// The owner's Documents, wherever it is kept.
pub(super) fn documents() -> Result<PathBuf, String> {
    // FOLDERID_Documents
    static DOCUMENTS: Guid = Guid(
        0xfdd3_9ad0,
        0x238f,
        0x46af,
        [0xad, 0xb4, 0x6c, 0x85, 0x48, 0x03, 0x69, 0xc7],
    );
    known(&DOCUMENTS).ok_or_else(|| "this PC has no Documents folder".into())
}

/// A folder of the user's Windows knows by `id`, wherever it is kept.
pub(crate) fn known(id: &Guid) -> Option<PathBuf> {
    let mut p: *mut u16 = null_mut();
    // SAFETY: the folder's id read, its path written and freed by us.
    unsafe {
        let hr = SHGetKnownFolderPath(id, 0, null_mut(), &raw mut p);
        if hr < 0 || p.is_null() {
            return None;
        }
        let n = (0..).take_while(|&i| *p.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p.cast());
        Some(s.into())
    }
}

/// Why there is no window, said in a box of Windows' own.
pub fn tell_owner(why: &str) {
    let (t, c) = (wide(why), wide("LegacySync"));
    // SAFETY: two texts ended by 0.
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), 0x30) };
}

/// Files the pick is to copy, in Windows' own window for it.
pub(super) fn pick(over: &Window) -> Vec<PathBuf> {
    let mut names = vec![0u16; 32 << 10];
    let title = wide("Copy to X51v");
    // SAFETY: every field of OPENFILENAMEW said (the rest null or 0, as its
    // page allows); `names` is as long as it is told.
    let picked = unsafe {
        let mut o: Open = std::mem::zeroed();
        o.size = size_of::<Open>() as u32;
        o.owner = over.handle();
        o.file = names.as_mut_ptr();
        o.file_n = names.len() as u32;
        o.title = title.as_ptr();
        // several at once, the new look, files that are there, this
        // program's folder left as it is
        o.flags = 0x200 | 0x8_0000 | 0x1000 | 0x8;
        GetOpenFileNameW(&raw mut o) != 0
    };
    if picked { files(&names) } else { Vec::new() }
}

/// The files in the list Windows gives back: one whole path, or a folder
/// and then each name in it, each ended by 0, the list by another.
fn files(names: &[u16]) -> Vec<PathBuf> {
    let mut all = names
        .split(|&c| c == 0)
        .take_while(|n| !n.is_empty())
        .map(String::from_utf16_lossy);
    let Some(first) = all.next().map(PathBuf::from) else {
        return Vec::new();
    };
    let rest: Vec<PathBuf> = all.map(|n| first.join(n)).collect();
    if rest.is_empty() { vec![first] } else { rest }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_or_several_come_back_whole() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(files(&w("C:\\a.txt\0\0")), [PathBuf::from("C:\\a.txt")]);
        let two = files(&w("C:\\d\0a.txt\0b.txt\0\0junk"));
        assert_eq!(two, ["C:\\d\\a.txt", "C:\\d\\b.txt"].map(PathBuf::from));
        assert!(files(&[0, 0]).is_empty());
    }

    /// Windows' structure at the length its header gives it.
    #[test]
    fn the_structure_is_windows_own_length() {
        assert_eq!(size_of::<Open>(), 152);
    }

    #[test]
    fn this_pcs_places_are_found() {
        assert!(documents().unwrap().is_dir());
        let (free, all) = room(Path::new("C:\\")).unwrap();
        assert!(free < all && all > 1 << 30);
        assert_ne!(serial(Path::new("C:\\")), 0);
        for h in 0..24 * 400 {
            let e = east(20_000 * 1440 + h * 60);
            assert!((-720..=840).contains(&e) && e % 15 == 0, "{h}: {e}");
        }
    }

    /// A file sent to the Recycle Bin leaves its folder (run by hand: it
    /// puts a scratch file in this PC's Recycle Bin).
    #[test]
    #[ignore = "uses this PC's Recycle Bin"]
    fn a_file_goes_to_the_recycle_bin() {
        let f = std::env::temp_dir().join("legacysync-recycle-check.txt");
        std::fs::write(&f, b"x").unwrap();
        let r = recycle(std::slice::from_ref(&f));
        assert_eq!(r, Ok(()));
        assert!(!f.exists());
    }
}
