//! The OS's random generator (Windows' system-preferred RNG through
//! BCrypt; the kernel's elsewhere), for the hub's keys.
#![allow(unsafe_code)]

/// `b` filled from the OS's generator.
///
/// # Errors
/// The generator failed (or not Windows).
#[cfg(windows)]
pub fn fill(b: &mut [u8]) -> Result<(), String> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(alg: *mut u8, buf: *mut u8, len: u32, flags: u32) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let len = u32::try_from(b.len()).map_err(|e| e.to_string())?;
    // SAFETY: BCryptGenRandom with the system's generator writes `len`
    // bytes into `b`.
    let st = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            b.as_mut_ptr(),
            len,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if st == 0 {
        Ok(())
    } else {
        Err(format!("BCryptGenRandom: {st:#x}"))
    }
}

/// `b` filled from the kernel's generator (`/dev/urandom`), so the hub's
/// code and its tests run on Linux too (GitHub's CI).
///
/// # Errors
/// The generator couldn't be read.
#[cfg(not(windows))]
pub fn fill(b: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(b))
        .map_err(|e| format!("/dev/urandom: {e}"))
}

/// A new key: 16 bytes from the OS's generator as 32 hex digits (the hub's
/// listeners' keys, Spotify's sign-in; outside `stream` so Spotify's code
/// builds on every host, as GitHub's Linux CI builds it).
///
/// # Errors
/// The generator failed.
pub fn new_key() -> Result<String, String> {
    let mut b = [0u8; 16];
    fill(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}
