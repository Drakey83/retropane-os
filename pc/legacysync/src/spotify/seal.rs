//! Bytes sealed to the Windows account (DPAPI): the sign-in's file is
//! nothing on another PC or to another user.
#![allow(unsafe_code)]

#[cfg(windows)]
#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}

/// `data` sealed (`seal`), or opened.
///
/// # Errors
/// Windows refused (opening: another account's, or changed).
#[cfg(windows)]
pub fn dpapi(data: &[u8], seal: bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            i: *const Blob,
            name: *const u16,
            entropy: *const Blob,
            reserved: *mut u8,
            prompt: *const u8,
            flags: u32,
            o: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            i: *const Blob,
            name: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut u8,
            prompt: *const u8,
            flags: u32,
            o: *mut Blob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(p: *mut u8) -> *mut u8;
    }
    const NO_PROMPT: u32 = 1;
    let mut copy = data.to_vec();
    let i = Blob {
        len: u32::try_from(copy.len()).map_err(|e| e.to_string())?,
        data: copy.as_mut_ptr(),
    };
    let mut o = Blob {
        len: 0,
        data: null_mut(),
    };
    // SAFETY: `i` describes `copy`, alive through the call; on success `o`
    // is a block of `o.len` bytes from LocalAlloc, copied and then freed.
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &raw const i,
                null(),
                null(),
                null_mut(),
                null(),
                NO_PROMPT,
                &raw mut o,
            )
        } else {
            let no = null_mut();
            CryptUnprotectData(
                &raw const i,
                no,
                null(),
                null_mut(),
                null(),
                NO_PROMPT,
                &raw mut o,
            )
        };
        if ok == 0 || o.data.is_null() {
            return Err(format!(
                "Windows' data protection: {}",
                std::io::Error::last_os_error()
            ));
        }
        let out = std::slice::from_raw_parts(o.data, o.len as usize).to_vec();
        LocalFree(o.data);
        Ok(out)
    }
}

/// See the Windows `dpapi`.
///
/// # Errors
/// Always: the hub runs on Windows.
#[cfg(not(windows))]
pub fn dpapi(_: &[u8], _: bool) -> Result<Vec<u8>, String> {
    Err("the hub runs on Windows".into())
}
