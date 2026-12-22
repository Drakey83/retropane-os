//! Cache maintenance in the HAL's `user` build (`cpu` there; os-build.md
//! O4c): CP15 is privileged, so each operation is the kernel's
//! (`SYS_CACHE`, `SYS_ICACHE`), checked against the game's own memory,
//! the PSP's and ARM Linux's form. Ranges past one call's most go in
//! pieces.

use rp_hal_user as sys;

/// D-cache line size.
pub const LINE: u32 = 32;
/// D-cache size.
pub const DCACHE_SIZE: u32 = 32 * 1024;
/// The most one `SYS_CACHE` call covers (`rp_kernel_gamemode::dma::CACHE_MOST`).
const CALL_MOST: u32 = 64 * 1024;

const CLEAN: u32 = 0;
const DISCARD: u32 = 1;
const CLEAN_DISCARD: u32 = 2;
const DRAIN: u32 = 3;

fn cache(op: u32, va: u32, len: u32) {
    let mut at = va;
    let end = va.saturating_add(len);
    while at < end {
        let n = (end - at).min(CALL_MOST);
        let t0 = crate::rt::ticks();
        let _ = sys::cache(op, at, n);
        crate::rt::note_call(false, crate::rt::ticks().wrapping_sub(t0));
        at += n;
    }
}

/// Writes back and discards the D-cache lines of `mva..mva + len`.
pub fn clean_invalidate_range(mva: u32, len: u32) {
    cache(CLEAN_DISCARD, mva, len);
}

/// Discards the D-cache lines of `mva..mva + len` (edges written back
/// first, by the kernel).
pub fn invalidate_range(mva: u32, len: u32) {
    cache(DISCARD, mva, len);
}

/// Writes back the D-cache lines of `va..va + len`.
pub fn clean_range(va: u32, len: u32) {
    cache(CLEAN, va, len);
}

/// Waits for buffered writes to reach memory.
pub fn drain_write_buffer() {
    let _ = sys::cache(DRAIN, 0, 0);
}

/// Locks the I-cache line holding `mva` (the kernel unlocks everything on
/// the game's way out, so a crashed game can't leave it locked).
pub fn lock_icache_line(mva: u32) {
    let _ = sys::icache(0, mva & !(LINE - 1), LINE);
}

/// Unlocks every line the game locked.
pub fn unlock_icache() {
    let _ = sys::icache(1, 0, 0);
}
