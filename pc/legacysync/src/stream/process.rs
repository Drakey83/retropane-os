//! A running program found by its file name (Soloist's, for the stream's
//! capture): Windows' process snapshot (Toolhelp32).
#![allow(unsafe_code)]

use std::ffi::c_void;

#[repr(C)]
struct Entry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Process32FirstW(snap: *mut c_void, e: *mut Entry) -> i32;
    fn Process32NextW(snap: *mut c_void, e: *mut Entry) -> i32;
    fn CloseHandle(h: *mut c_void) -> i32;
}

const TH32CS_SNAPPROCESS: u32 = 2;

/// The first running process whose file name is `exe` (case ignored,
/// e.g. `Soloist.exe`), if any.
#[must_use]
pub fn find(exe: &str) -> Option<u32> {
    // SAFETY: a process snapshot, walked with an entry whose size field
    // is set as the API asks, and closed once.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return None;
        }
        let mut e: Entry = std::mem::zeroed();
        e.size = std::mem::size_of::<Entry>() as u32;
        let mut found = None;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let n = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
            if String::from_utf16_lossy(&e.exe[..n]).eq_ignore_ascii_case(exe) {
                found = Some(e.pid);
                break;
            }
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_test_finds_itself_and_not_a_made_up_name() {
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_string_lossy().into_owned();
        assert!(super::find(&name).is_some(), "{name} not found");
        assert_eq!(super::find("no-such-program-rp.exe"), None);
    }
}
