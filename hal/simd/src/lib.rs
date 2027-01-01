//! The XScale's media unit (iWMMXt) for hot loops (the performance gate's
//! C6; the choice, 2026-10-22: a small HAL crate, not a hook).
//!
//! Each routine has one entry the caller uses everywhere: on the X51v it
//! takes the unit's path when the unit is reachable and the data suits it,
//! and the plain loop otherwise; on the host and anywhere else it is the
//! plain loop. Both give the same result (the probe checks the unit's
//! against the plain loop on the device, `rp-probe` `wmmx_dot`).
//!
//! **Never a fault.** A media instruction with the unit's access off is
//! undefined, so the unit's path runs only after whoever guarantees the
//! access says so with [`set_unit`]: the kernel once its lazy context
//! switching is set up (`rp_hal_pxa27x::iwmmxt`), a bare image after
//! `iwmmxt::single_access(true)`. Until then every call is the plain loop:
//! right, just slower.

#![no_std]

pub mod block;
pub mod edge;
pub mod film;
pub mod lines;

/// The unit is reachable from the code calling these routines (the
/// X51v's target has no atomics: a flag written at set-up and tear-down).
#[cfg(all(target_arch = "arm", target_os = "none"))]
static mut UNIT: bool = false;

/// Says whether the unit is reachable (see the module notes); the
/// routines take its path only while it is. Call at set-up or tear-down,
/// not while another context may be in a routine.
pub fn set_unit(on: bool) {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    // SAFETY: a plain write of a flag (single core; written only at set-up
    // and tear-down, read by the routines).
    unsafe {
        core::ptr::addr_of_mut!(UNIT).write_volatile(on);
    }
    #[cfg(not(all(target_arch = "arm", target_os = "none")))]
    let _ = on;
}

/// Whether the routines take the unit's path (never off the X51v).
#[must_use]
pub fn unit() -> bool {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    // SAFETY: a plain read of the flag [`set_unit`] writes.
    return unsafe { core::ptr::addr_of!(UNIT).read_volatile() };
    #[cfg(not(all(target_arch = "arm", target_os = "none")))]
    false
}

/// `sum(win[at + k] * coef[k])` over `coef`, in wrapping 32-bit sums;
/// by the unit when it is reachable and [`wmmx`]'s conditions hold
/// (`win` and `coef` 8-aligned, `coef` a nonzero multiple of 8 long, the
/// words read inside `win`), else [`dot_plain`]. `None` if `coef` reaches
/// past the end of `win`.
#[must_use]
pub fn dot(win: &[i16], at: usize, coef: &[i16]) -> Option<i32> {
    if win.len() < coef.len() || at > win.len() - coef.len() {
        return None;
    }
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if unit()
        && let Some(s) = wmmx(win, at, coef)
    {
        return Some(s);
    }
    Some(dot_plain(&win[at..at + coef.len()], coef))
}

/// `b` as 32-bit words, when it starts on a word and is a whole number of
/// them (`None` otherwise): a hot loop's output written a word at a time
/// (the ARMv5 core has no unaligned stores, so a byte slice it can't prove
/// aligned is written a byte at a time: R360's sound chain). The words'
/// bytes are `b`'s, in the machine's order (write `v.to_le()` for a
/// little-endian layout everywhere).
#[must_use]
pub fn words_mut(b: &mut [u8]) -> Option<&mut [u32]> {
    // SAFETY: every bit pattern is a valid u32 and a valid u8; `align_to_mut`
    // puts in the middle only what is aligned for u32.
    let (head, words, tail) = unsafe { b.align_to_mut::<u32>() };
    (head.is_empty() && tail.is_empty()).then_some(words)
}

/// `b` as 16-bit samples, when it starts on a halfword and is a whole
/// number of them (`None` otherwise): one halfword load a sample where a
/// byte slice is read a byte at a time (R360: the sound mixer's copy of a
/// stream). In the machine's order (read `i16::from_le` for little-endian
/// data everywhere).
#[must_use]
pub fn halves(b: &[u8]) -> Option<&[i16]> {
    // SAFETY: every bit pattern is a valid i16; `align_to` puts in the
    // middle only what is aligned for i16.
    let (head, h, tail) = unsafe { b.align_to::<i16>() };
    (head.is_empty() && tail.is_empty()).then_some(h)
}

/// The plain loop: `sum(x[k] * c[k])`, wrapping 32-bit sums.
#[must_use]
pub fn dot_plain(x: &[i16], c: &[i16]) -> i32 {
    x.iter().zip(c).fold(0i32, |s, (x, c)| {
        s.wrapping_add(i32::from(*x) * i32::from(*c))
    })
}

// The resampler's filter as one dot product (gate C6): 16-bit samples
// against 16-bit coefficients, four at a time. WMADDS wRd, wRn, wRm
// (`0xEEAn_d10m`) multiplies four pairs and adds them two by two into two
// 32-bit lanes; WADDW (`0xEE8n_d18m`) accumulates them; WALIGNR0
// (`0xEE8n_d02m`) takes 8 bytes from offset `wCGR0` of wRn:wRm for a window
// that isn't 8-aligned. An aligned window takes its own loop: QEMU's
// WALIGNR at offset 0 shifts by 64 (undefined in C; on x86 it ORs the two
// registers), where the device gives wRn.
#[cfg(all(target_arch = "arm", target_os = "none"))]
core::arch::global_asm!(
    r#"
    .section .text.rp_wmmx_dot, "ax"
    .arm
    @ rp_wmmx_dot(win, coef, pairs) -> i32: sum of win[k] * coef[k] for
    @ k < 8 * pairs; coef 8-aligned, pairs > 0. Two chains interleaved
    @ (wR3/wR4/wR15 and wR7/wR8/wR14) to hide the load-to-multiply-to-add
    @ latencies.
    .global rp_wmmx_dot
rp_wmmx_dot:
    mov     r12, #0
    mcrr    p0, #0, r12, r12, c15       @ wR15 = 0
    mcrr    p0, #0, r12, r12, c14       @ wR14 = 0
    ands    r3, r0, #7
    bic     r0, r0, #7
    beq     2f
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0 = the window's offset
    ldcl    p1, c0, [r0], #8
1:  ldcl    p1, c1, [r0], #8
    ldcl    p1, c5, [r0], #8
    ldcl    p1, c2, [r1], #8
    ldcl    p1, c6, [r1], #8
    .inst   0xEE803021                  @ WALIGNR0 wR3, wR0, wR1
    .inst   0xEE817025                  @ WALIGNR0 wR7, wR1, wR5
    .inst   0xEEA34102                  @ WMADDS wR4, wR3, wR2
    .inst   0xEEA78106                  @ WMADDS wR8, wR7, wR6
    .inst   0xEE050005                  @ WOR wR0, wR5, wR5
    .inst   0xEE8FF184                  @ WADDW wR15, wR15, wR4
    .inst   0xEE8EE188                  @ WADDW wR14, wR14, wR8
    subs    r2, r2, #1
    bne     1b
    b       3f
2:  ldcl    p1, c3, [r0], #8
    ldcl    p1, c7, [r0], #8
    ldcl    p1, c2, [r1], #8
    ldcl    p1, c6, [r1], #8
    .inst   0xEEA34102                  @ WMADDS wR4, wR3, wR2
    .inst   0xEEA78106                  @ WMADDS wR8, wR7, wR6
    .inst   0xEE8FF184                  @ WADDW wR15, wR15, wR4
    .inst   0xEE8EE188                  @ WADDW wR14, wR14, wR8
    subs    r2, r2, #1
    bne     2b
3:  .inst   0xEE8FF18E                  @ WADDW wR15, wR15, wR14
    mrrc    p0, #0, r0, r1, c15
    add     r0, r0, r1
    bx      lr
    "#
);

#[cfg(all(target_arch = "arm", target_os = "none"))]
unsafe extern "C" {
    fn rp_wmmx_dot(win: *const i16, coef: *const i16, pairs: usize) -> i32;
}

/// The unit's dot product: `sum(win[at + k] * coef[k])` over `coef`
/// (wrapping 32-bit sums); `None` (nothing read) unless `win` and `coef`
/// start 8-aligned, `coef` is a nonzero multiple of 8 long, and the whole
/// 8-byte words the routine reads lie inside `win`. The unit must be on
/// (the probe's direct use; everyone else calls [`dot`]).
#[cfg(all(target_arch = "arm", target_os = "none"))]
#[must_use]
pub fn wmmx(win: &[i16], at: usize, coef: &[i16]) -> Option<i32> {
    let (wb, cb) = (win.as_ptr() as usize, coef.as_ptr() as usize);
    if wb % 8 != 0 || cb % 8 != 0 || coef.is_empty() || coef.len() % 8 != 0 {
        return None;
    }
    // Bytes read: from `at`'s 8-byte word to the end of the word after the
    // last (one more word when `at` isn't aligned).
    let first = (2 * at) & !7;
    let words = coef.len() / 4 + usize::from((2 * at) % 8 != 0);
    if first + 8 * words > 2 * win.len() {
        return None;
    }
    // SAFETY: both start 8-aligned (checked); the routine reads `words`
    // 8-byte words of `win` from byte `first` (inside it, checked) and
    // `coef.len()` samples of `coef`.
    Some(unsafe { rp_wmmx_dot(win.as_ptr().add(at), coef.as_ptr(), coef.len() / 8) })
}

/// A block of 8 x 8 differences, where the unit can read it (eight bytes a
/// load, from a multiple of eight).
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Differences(pub [i16; 64]);

/// `d` added to the 8 x 8 pixels at `at` of `px`, rows `step` apart, or
/// (`fresh`) to middle grey, 128; within 0 and 255. Nothing is done where
/// they would lie past `px`'s end.
///
/// The textbook way reads, adds, clamps twice and writes one pixel at a
/// time, some 600 instructions a block; the unit does a row in nine, its
/// saturating add and its packing being the clamps.
pub fn add_block(px: &mut [u8], at: usize, step: usize, d: &Differences, fresh: bool) {
    let end = step
        .checked_mul(7)
        .and_then(|n| n.checked_add(at)?.checked_add(8));
    if end.is_none_or(|end| end > px.len()) {
        return;
    }
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if unit() && (px.as_ptr() as usize + at) % 8 == 0 && step % 8 == 0 {
        // SAFETY: eight rows of eight bytes from `at`, `step` apart, lie in
        // `px` (checked), each 8-aligned (checked); `d` is by its type.
        unsafe {
            rp_wmmx_add(
                px.as_mut_ptr().add(at),
                d.0.as_ptr(),
                step,
                u32::from(fresh),
            );
        }
        return;
    }
    add_plain(px, at, step, d, fresh);
}

/// Takes the unit into use if `lent` (whoever calls has access to it) and
/// it does what [`add_block`] needs of it: the worst block there is, both
/// ways, held against the plain loop's. Whether it is in use.
///
/// A processor's name is what others go by. A model of one can have its name
/// and not its sums: the emulator's packing of half words cut them off where
/// Intel's keeps them within 0 and 255 (found 2026-12-31, QEMU 9.1's
/// `iwmmxt_packuw`), and a film drawn by it was wrong.
#[inline(never)]
pub fn prove(lent: bool) -> bool {
    #[repr(align(8))]
    struct Pixels([u8; 64]);
    let d = Differences(core::array::from_fn(|k| match k % 5 {
        0 => i16::MIN,
        1 => i16::MAX,
        _ => (k as i16 - 32) * 13,
    }));
    let was: [u8; 64] = core::array::from_fn(|k| (k * 85) as u8);
    let right =
        lent && [false, true].iter().all(|&fresh| {
            let (mut a, mut b) = (Pixels(was), Pixels(was));
            set_unit(true);
            add_block(&mut a.0, 0, 8, &d, fresh);
            add_plain(&mut b.0, 0, 8, &d, fresh);
            a.0 == b.0
        }) && film::sum() == Some(film::RIGHT);
    set_unit(right);
    unit()
}

/// [`add_block`]'s plain loop.
fn add_plain(px: &mut [u8], at: usize, step: usize, d: &Differences, fresh: bool) {
    for (row, d) in d.0.as_chunks::<8>().0.iter().enumerate() {
        let Some(to) = px
            .get_mut(at + row * step..)
            .and_then(|p| p.first_chunk_mut::<8>())
        else {
            return;
        };
        for (to, &d) in to.iter_mut().zip(d) {
            let was = if fresh { 128 } else { i32::from(*to) };
            *to = (was + i32::from(d)).clamp(0, 255) as u8;
        }
    }
}

// Pixels made half words (WUNPCKELUB, WUNPCKEHUB), the differences added
// with saturation (WADDHSS), packed back within 0 and 255 (WPACKHUS). The
// next row's pixels are asked for (PLD) while this one's are worked on.
#[cfg(all(target_arch = "arm", target_os = "none"))]
core::arch::global_asm!(
    r#"
    .section .text.rp_wmmx_add, "ax"
    .arm
    @ rp_wmmx_add(px, d, step, fresh)
    .global rp_wmmx_add
    .type   rp_wmmx_add, %function
rp_wmmx_add:
    mov     r12, #8
    cmp     r3, #0
    bne     2f
1:  ldcl    p1, c0, [r0]
    pld     [r0, r2]
    ldcl    p1, c4, [r1], #8
    .inst   0xEE0020E0                  @ WUNPCKELUB wR2, wR0
    ldcl    p1, c5, [r1], #8
    .inst   0xEE0030C0                  @ WUNPCKEHUB wR3, wR0
    .inst   0xEE722184                  @ WADDHSS wR2, wR2, wR4
    .inst   0xEE733185                  @ WADDHSS wR3, wR3, wR5
    subs    r12, r12, #1
    .inst   0xEE520083                  @ WPACKHUS wR0, wR2, wR3
    stcl    p1, c0, [r0]
    add     r0, r0, r2
    bne     1b
    bx      lr
2:  mov     r3, #128
    orr     r3, r3, r3, lsl #16
    mcrr    p0, #0, r3, r3, c1          @ wR1 = 128 in every half word
3:  ldcl    p1, c4, [r1], #8
    ldcl    p1, c5, [r1], #8
    subs    r12, r12, #1
    .inst   0xEE712184                  @ WADDHSS wR2, wR1, wR4
    .inst   0xEE713185                  @ WADDHSS wR3, wR1, wR5
    .inst   0xEE520083                  @ WPACKHUS wR0, wR2, wR3
    stcl    p1, c0, [r0]
    add     r0, r0, r2
    bne     3b
    bx      lr
    "#
);

#[cfg(all(target_arch = "arm", target_os = "none"))]
unsafe extern "C" {
    fn rp_wmmx_add(px: *mut u8, d: *const i16, step: usize, fresh: u32);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plain path against a naive sum at every start and length,
    /// wrapping as the unit's does; out of range is `None`.
    #[test]
    fn dot_is_the_sum_of_products_everywhere() {
        let win: [i16; 64] = core::array::from_fn(|k| (k as i16).wrapping_mul(2_731) ^ 0x5A5A);
        let coef: [i16; 48] =
            core::array::from_fn(|k| (k as i16).wrapping_mul(1_237).wrapping_sub(20_000));
        for len in 0..=48 {
            for at in 0..=64 - len {
                let want = (0..len).fold(0i32, |s, k| {
                    s.wrapping_add(i32::from(win[at + k]) * i32::from(coef[k]))
                });
                assert_eq!(dot(&win, at, &coef[..len]), Some(want), "at {at} len {len}");
            }
        }
        assert_eq!(dot(&win, 17, &coef), None);
        assert_eq!(dot(&win[..8], 0, &coef[..16]), None);
    }

    /// The plain path against one sum a pixel, at the ends of what a
    /// difference can be; nothing past the pixels is touched.
    #[test]
    fn a_block_s_differences_are_added_within_black_and_white() {
        let d = Differences(core::array::from_fn(|k| match k % 7 {
            0 => i16::MIN,
            1 => i16::MAX,
            2 => 255,
            3 => -255,
            _ => (k as i16 - 32) * 5,
        }));
        let was: [u8; 200] = core::array::from_fn(|k| (k * 37) as u8);
        for fresh in [false, true] {
            let mut px = was;
            add_block(&mut px, 16, 24, &d, fresh);
            for (k, (&now, &old)) in px.iter().zip(&was).enumerate() {
                let (row, x) = (k.wrapping_sub(16) / 24, k.wrapping_sub(16) % 24);
                let want = if k >= 16 && row < 8 && x < 8 {
                    let from = if fresh { 128 } else { i32::from(old) };
                    (from + i32::from(d.0[row * 8 + x])).clamp(0, 255) as u8
                } else {
                    old
                };
                assert_eq!(now, want, "at {k}, fresh {fresh}");
            }
            let mut px = was;
            add_block(&mut px, 25, 24, &d, fresh);
            assert_eq!(px, was, "a row past the end: nothing done");
        }
    }

    /// Words only for a word-aligned whole-word slice; the bytes shared.
    #[test]
    fn words_mut_views_only_whole_aligned_words() {
        let mut buf = [0u32; 4];
        // SAFETY: a test's view of its own u32 buffer as bytes.
        let bytes: &mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), 16) };
        let w = words_mut(&mut bytes[4..12]).unwrap();
        assert_eq!(w.len(), 2);
        w[1] = 0x0403_0201u32.to_le();
        assert_eq!(bytes[8..12], [1, 2, 3, 4]);
        assert!(words_mut(&mut bytes[1..9]).is_none());
        assert!(words_mut(&mut bytes[4..11]).is_none());
        assert_eq!(words_mut(&mut bytes[0..0]).map(|w| w.len()), Some(0));
        let h = halves(&bytes[8..12]).unwrap();
        assert_eq!([i16::from_le(h[0]), i16::from_le(h[1])], [0x0201, 0x0403]);
        assert!(halves(&bytes[1..5]).is_none());
        assert!(halves(&bytes[2..5]).is_none());
    }

    /// Wrapping, not saturating or panicking: the unit's sums wrap.
    #[test]
    fn dot_wraps_as_the_unit_does() {
        let x = [i16::MIN; 8];
        let want = (0..8).fold(0i32, |s, _| {
            s.wrapping_add(i32::from(i16::MIN) * i32::from(i16::MIN))
        });
        assert_eq!(dot(&x, 0, &x), Some(want));
    }
}
