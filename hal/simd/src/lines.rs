//! Bytes moved a cache line at a time by the media unit, and lines asked for
//! before they are wanted.
//!
//! `memcpy`'s four words a turn wait for each load; here four eights are
//! under way at once, so a line costs ten clocks where its bytes are in the
//! cache, and goes to memory as one burst.

/// `from` copied to the start of `to`, which is at least as long.
///
/// # Panics
/// If `to` is shorter.
pub fn copy(to: &mut [u8], from: &[u8]) {
    let to = &mut to[..from.len()];
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if whole(from.as_ptr() as usize | to.as_ptr() as usize, from.len()) {
        // SAFETY: both are `from.len()` long and apart (one is borrowed to be
        // written), on multiples of eight, whole lines; the unit is
        // reachable. Only its registers and the caller's own to lose change.
        unsafe { rp_wmmx_lines(to.as_mut_ptr(), from.as_ptr(), from.len() / 32) };
        return;
    }
    to.copy_from_slice(from);
}

/// The bytes `from..end` of `b` moved down to `to`, at or before `from`.
///
/// # Panics
/// If they are not inside `b`.
pub fn down(b: &mut [u8], from: usize, end: usize, to: usize) {
    assert!(to <= from && from <= end && end <= b.len());
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if whole(b.as_ptr() as usize | from | to, end - from) && from - to >= 32 {
        // SAFETY: inside `b` (checked), on multiples of eight, whole lines;
        // a line is read whole before it is written and lies at least a line
        // past where it goes, so none is written before it was read.
        unsafe {
            let at = b.as_mut_ptr();
            rp_wmmx_lines(at.add(to), at.add(from), (end - from) / 32);
        }
        return;
    }
    b.copy_within(from..end, to);
}

/// Whether the unit takes them: where they lie, and how many.
#[cfg(all(target_arch = "arm", target_os = "none"))]
fn whole(at: usize, len: usize) -> bool {
    crate::unit() && at.is_multiple_of(8) && len.is_multiple_of(32) && len != 0
}

/// The line of `b` byte `at` lies in is asked for, and nothing waited for;
/// one past its end isn't.
#[inline(always)]
pub fn soon(b: &[u8], at: usize) {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if let Some(p) = b.get(at) {
        // SAFETY: a hint: no memory or register changes, and it never faults.
        unsafe {
            core::arch::asm!("pld [{p}]", p = in(reg) p, options(nostack, preserves_flags, readonly));
        }
    }
    #[cfg(not(all(target_arch = "arm", target_os = "none")))]
    let _ = (b, at);
}

#[cfg(all(target_arch = "arm", target_os = "none"))]
unsafe extern "C" {
    fn rp_wmmx_lines(to: *mut u8, from: *const u8, lines: usize);
}

#[cfg(all(target_arch = "arm", target_os = "none"))]
core::arch::global_asm!(
    r#"
    .section .text.rp_wmmx_lines, "ax"
    .arm
    @ rp_wmmx_lines(to, from, lines): 32 bytes each, both on eight
    .global rp_wmmx_lines
    .type   rp_wmmx_lines, %function
rp_wmmx_lines:
    pld     [r1, #32]
1:  ldcl    p1, c0, [r1], #8
    ldcl    p1, c1, [r1], #8
    ldcl    p1, c2, [r1], #8
    ldcl    p1, c3, [r1], #8
    pld     [r1, #64]
    subs    r2, r2, #1
    stcl    p1, c0, [r0], #8
    stcl    p1, c1, [r0], #8
    stcl    p1, c2, [r0], #8
    stcl    p1, c3, [r0], #8
    bne     1b
    bx      lr
"#
);

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn what_is_copied_or_moved_is_the_same() {
        let from: std::vec::Vec<u8> = (0..320u32).map(|k| (k * 7) as u8).collect();
        let mut to = std::vec![0; 400];
        copy(&mut to, &from);
        assert_eq!((&to[..320], &to[320..]), (&from[..], &[0; 80][..]));
        down(&mut to, 64, 320, 16);
        assert_eq!(to[..16], from[..16]);
        assert_eq!(to[16..272], from[64..]);
        soon(&to, 399);
        soon(&to, 400);
    }
}
