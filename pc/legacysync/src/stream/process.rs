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
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(p: *mut c_void, flags: u32, name: *mut u16, len: *mut u32)
    -> i32;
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

/// Process `pid`'s program file, if it may be asked (the least right that
/// reads it).
#[must_use]
pub fn path_of(pid: u32) -> Option<std::path::PathBuf> {
    const QUERY_LIMITED: u32 = 0x1000;
    // SAFETY: a handle opened for the name alone, read into a buffer whose
    // length is passed, and closed once.
    unsafe {
        let p = OpenProcess(QUERY_LIMITED, 0, pid);
        if p.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(p);
        ok.then(|| String::from_utf16_lossy(&buf[..n as usize]).into())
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

    /// R836: where a running Soloist lives is read from its process, so
    /// LegacySync can start it again without the PATH.
    #[test]
    fn a_process_s_program_file_is_read_from_it() {
        let me = std::env::current_exe().unwrap();
        let got = super::path_of(std::process::id()).unwrap();
        assert_eq!(got.canonicalize().unwrap(), me.canonicalize().unwrap());
        assert_eq!(super::path_of(u32::MAX - 3), None);
    }
}
