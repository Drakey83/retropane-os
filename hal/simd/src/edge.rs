//! The edges between a film's blocks smoothed by the media unit, four pixels
//! at a time (Windows Media 9's filter; ADR-0042 amendment B6).
//!
//! In the format the third line of each four says whether the four are
//! smoothed. The textbook does that line, then the other three, each with its
//! own tests. Here all four are worked at once, and only where two pixels of
//! the third line are apart at all: that sends one edge in five away unread.

/// Smooths four pixels of an edge: `at` the first past it, `step` a row.
/// `rows`: between rows, else between columns. `false`, with nothing done,
/// where the unit isn't in use or can't.
#[must_use]
pub fn edge(pixels: &mut [u8], at: usize, step: usize, rows: bool, quant: u8) -> bool {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    {
        let (above, below, right) = if rows {
            (4 * step, 3 * step, 3)
        } else {
            (4, 3 * step, 3)
        };
        let inside = at >= above
            && below
                .checked_add(at)
                .and_then(|n| n.checked_add(right))
                .is_some_and(|last| last < pixels.len());
        let first = pixels.as_mut_ptr().wrapping_add(at);
        if crate::unit() && inside && step % 4 == 0 && first as usize % 4 == 0 {
            // SAFETY: the four pixels each side of the edge, for four lines,
            // are inside `pixels` (`inside`), whole words of them; only the
            // unit's registers and r2, r3 and ip are used.
            unsafe {
                if rows {
                    rp_wmmx_edge_rows(first, step, quant.into());
                } else {
                    rp_wmmx_edge_columns(first, step, quant.into());
                }
            }
            return true;
        }
    }
    let _ = (pixels, at, step, rows, quant);
    false
}

#[cfg(all(target_arch = "arm", target_os = "none"))]
unsafe extern "C" {
    fn rp_wmmx_edge_rows(first: *mut u8, step: usize, quant: u32);
    fn rp_wmmx_edge_columns(first: *mut u8, step: usize, quant: u32);
}

#[cfg(all(target_arch = "arm", target_os = "none"))]
core::arch::global_asm!(
    r#"
    .section .text.rp_wmmx_edge, "ax"
    .arm
    @ rp_wmmx_edge_rows: an edge between rows, four pixels: r0 the first past it, r1 the step, r2 the most
    .global rp_wmmx_edge_rows
    .type   rp_wmmx_edge_rows, %function
rp_wmmx_edge_rows:
    add     r3, r0, #2
    ldrb    ip, [r3, -r1]
    ldrb    r3, [r3]
    sub     r3, r3, ip
    add     r3, r3, #1
    cmp     r3, #2                      @ most edges are none: two pixels say so
    bxls    lr
    sub     r3, r0, r1, lsl #2
    ldc     p1, c0, [r3]
    add     r3, r3, r1
    ldc     p1, c1, [r3]
    add     r3, r3, r1
    ldc     p1, c2, [r3]
    add     r3, r3, r1
    ldc     p1, c3, [r3]
    add     r3, r3, r1
    ldc     p1, c4, [r3]
    add     r3, r3, r1
    ldc     p1, c5, [r3]
    add     r3, r3, r1
    ldc     p1, c6, [r3]
    add     r3, r3, r1
    ldc     p1, c7, [r3]
    .inst   0xEE0000E0                  @ WUNPCKELUB wR0, wR0
    .inst   0xEE0110E0                  @ WUNPCKELUB wR1, wR1
    .inst   0xEE0220E0                  @ WUNPCKELUB wR2, wR2
    .inst   0xEE0330E0                  @ WUNPCKELUB wR3, wR3
    .inst   0xEE0440E0                  @ WUNPCKELUB wR4, wR4
    .inst   0xEE0550E0                  @ WUNPCKELUB wR5, wR5
    .inst   0xEE0660E0                  @ WUNPCKELUB wR6, wR6
    .inst   0xEE0770E0                  @ WUNPCKELUB wR7, wR7
    .inst   0xEE4D2050                  @ TBCSTH wR13, r2
    mov     r3, #4
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #5
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #1
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #15
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    .inst   0xEE1CC00C                  @ WXOR wR12, wR12, wR12
    .inst   0xEE4381A4                  @ WSUBH wR8, wR3, wR4
    .inst   0xEE4291A5                  @ WSUBH wR9, wR2, wR5
    .inst   0xEE499189                  @ WADDH wR9, wR9, wR9
    .inst   0xEE28A10F                  @ WMULSL wR10, wR8, wR15
    .inst   0xEE4991AA                  @ WSUBH wR9, wR9, wR10
    .inst   0xEE49918E                  @ WADDH wR9, wR9, wR14
    .inst   0xEE499148                  @ WSRAHG wR9, wR9, wCGR0
    .inst   0xEE40A1A3                  @ WSUBH wR10, wR0, wR3
    .inst   0xEE4AA18A                  @ WADDH wR10, wR10, wR10
    .inst   0xEE41B1A2                  @ WSUBH wR11, wR1, wR2
    .inst   0xEE2BB10F                  @ WMULSL wR11, wR11, wR15
    .inst   0xEE4AA1AB                  @ WSUBH wR10, wR10, wR11
    .inst   0xEE4AA18E                  @ WADDH wR10, wR10, wR14
    .inst   0xEE4AA148                  @ WSRAHG wR10, wR10, wCGR0
    .inst   0xEE44B1A7                  @ WSUBH wR11, wR4, wR7
    .inst   0xEE4BB18B                  @ WADDH wR11, wR11, wR11
    .inst   0xEE4501A6                  @ WSUBH wR0, wR5, wR6
    .inst   0xEE20010F                  @ WMULSL wR0, wR0, wR15
    .inst   0xEE4BB1A0                  @ WSUBH wR11, wR11, wR0
    .inst   0xEE4BB18E                  @ WADDH wR11, wR11, wR14
    .inst   0xEE4BB148                  @ WSRAHG wR11, wR11, wCGR0
    .inst   0xEE4C01A9                  @ WSUBH wR0, wR12, wR9
    .inst   0xEE600169                  @ WMAXSH wR0, wR0, wR9
    .inst   0xEE4C11AA                  @ WSUBH wR1, wR12, wR10
    .inst   0xEE61116A                  @ WMAXSH wR1, wR1, wR10
    .inst   0xEE4C21AB                  @ WSUBH wR2, wR12, wR11
    .inst   0xEE62216B                  @ WMAXSH wR2, wR2, wR11
    .inst   0xEE711162                  @ WMINSH wR1, wR1, wR2
    .inst   0xEE4C21A8                  @ WSUBH wR2, wR12, wR8
    .inst   0xEE622168                  @ WMAXSH wR2, wR2, wR8
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    .inst   0xEE7D5060                  @ WCMPGTSH wR5, wR13, wR0
    .inst   0xEE706061                  @ WCMPGTSH wR6, wR0, wR1
    .inst   0xEE72706C                  @ WCMPGTSH wR7, wR2, wR12
    .inst   0xEE255006                  @ WAND wR5, wR5, wR6
    .inst   0xEE255007                  @ WAND wR5, wR5, wR7
    .inst   0xEE55307A                  @ TEXTRMSH r3, wR5, #2       @ the third line speaks for its four
    cmp     r3, #0
    bxeq    lr
    .inst   0xEE4001A1                  @ WSUBH wR0, wR0, wR1
    .inst   0xEE20010F                  @ WMULSL wR0, wR0, wR15
    .inst   0xEE400148                  @ WSRAHG wR0, wR0, wCGR0
    .inst   0xEE700162                  @ WMINSH wR0, wR0, wR2
    .inst   0xEE199008                  @ WXOR wR9, wR9, wR8
    .inst   0xEE49914A                  @ WSRAHG wR9, wR9, wCGR2
    .inst   0xEE200009                  @ WAND wR0, wR0, wR9
    .inst   0xEE200005                  @ WAND wR0, wR0, wR5
    .inst   0xEE48814A                  @ WSRAHG wR8, wR8, wCGR2
    .inst   0xEE100008                  @ WXOR wR0, wR0, wR8
    .inst   0xEE4001A8                  @ WSUBH wR0, wR0, wR8
    .inst   0xEE4331A0                  @ WSUBH wR3, wR3, wR0
    .inst   0xEE444180                  @ WADDH wR4, wR4, wR0
    .inst   0xEE533083                  @ WPACKHUS wR3, wR3, wR3
    .inst   0xEE544084                  @ WPACKHUS wR4, wR4, wR4
    sub     r3, r0, r1
    stc     p1, c3, [r3]
    stc     p1, c4, [r0]
    bx      lr
    @ rp_wmmx_edge_columns: the same between columns, four rows
    .global rp_wmmx_edge_columns
    .type   rp_wmmx_edge_columns, %function
rp_wmmx_edge_columns:
    add     r3, r0, r1, lsl #1
    ldrb    ip, [r3, #-1]
    ldrb    r3, [r3]
    sub     r3, r3, ip
    add     r3, r3, #1
    cmp     r3, #2                      @ most edges are none: two pixels say so
    bxls    lr
    mov     r3, r0
    ldc     p1, c0, [r3, #-4]
    ldc     p1, c4, [r3]
    add     r3, r3, r1
    ldc     p1, c1, [r3, #-4]
    ldc     p1, c5, [r3]
    add     r3, r3, r1
    ldc     p1, c2, [r3, #-4]
    ldc     p1, c6, [r3]
    add     r3, r3, r1
    ldc     p1, c3, [r3, #-4]
    ldc     p1, c7, [r3]
    .inst   0xEE1080E1                  @ WUNPCKILB wR8, wR0, wR1
    .inst   0xEE1290E3                  @ WUNPCKILB wR9, wR2, wR3
    .inst   0xEE58A0E9                  @ WUNPCKILH wR10, wR8, wR9
    .inst   0xEE58B0C9                  @ WUNPCKIHH wR11, wR8, wR9
    .inst   0xEE0A00E0                  @ WUNPCKELUB wR0, wR10
    .inst   0xEE0A10C0                  @ WUNPCKEHUB wR1, wR10
    .inst   0xEE0B20E0                  @ WUNPCKELUB wR2, wR11
    .inst   0xEE0B30C0                  @ WUNPCKEHUB wR3, wR11
    .inst   0xEE1480E5                  @ WUNPCKILB wR8, wR4, wR5
    .inst   0xEE1690E7                  @ WUNPCKILB wR9, wR6, wR7
    .inst   0xEE58A0E9                  @ WUNPCKILH wR10, wR8, wR9
    .inst   0xEE58B0C9                  @ WUNPCKIHH wR11, wR8, wR9
    .inst   0xEE0A40E0                  @ WUNPCKELUB wR4, wR10
    .inst   0xEE0A50C0                  @ WUNPCKEHUB wR5, wR10
    .inst   0xEE0B60E0                  @ WUNPCKELUB wR6, wR11
    .inst   0xEE0B70C0                  @ WUNPCKEHUB wR7, wR11
    .inst   0xEE4D2050                  @ TBCSTH wR13, r2
    mov     r3, #4
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #5
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #1
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #15
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    .inst   0xEE1CC00C                  @ WXOR wR12, wR12, wR12
    .inst   0xEE4381A4                  @ WSUBH wR8, wR3, wR4
    .inst   0xEE4291A5                  @ WSUBH wR9, wR2, wR5
    .inst   0xEE499189                  @ WADDH wR9, wR9, wR9
    .inst   0xEE28A10F                  @ WMULSL wR10, wR8, wR15
    .inst   0xEE4991AA                  @ WSUBH wR9, wR9, wR10
    .inst   0xEE49918E                  @ WADDH wR9, wR9, wR14
    .inst   0xEE499148                  @ WSRAHG wR9, wR9, wCGR0
    .inst   0xEE40A1A3                  @ WSUBH wR10, wR0, wR3
    .inst   0xEE4AA18A                  @ WADDH wR10, wR10, wR10
    .inst   0xEE41B1A2                  @ WSUBH wR11, wR1, wR2
    .inst   0xEE2BB10F                  @ WMULSL wR11, wR11, wR15
    .inst   0xEE4AA1AB                  @ WSUBH wR10, wR10, wR11
    .inst   0xEE4AA18E                  @ WADDH wR10, wR10, wR14
    .inst   0xEE4AA148                  @ WSRAHG wR10, wR10, wCGR0
    .inst   0xEE44B1A7                  @ WSUBH wR11, wR4, wR7
    .inst   0xEE4BB18B                  @ WADDH wR11, wR11, wR11
    .inst   0xEE4501A6                  @ WSUBH wR0, wR5, wR6
    .inst   0xEE20010F                  @ WMULSL wR0, wR0, wR15
    .inst   0xEE4BB1A0                  @ WSUBH wR11, wR11, wR0
    .inst   0xEE4BB18E                  @ WADDH wR11, wR11, wR14
    .inst   0xEE4BB148                  @ WSRAHG wR11, wR11, wCGR0
    .inst   0xEE4C01A9                  @ WSUBH wR0, wR12, wR9
    .inst   0xEE600169                  @ WMAXSH wR0, wR0, wR9
    .inst   0xEE4C11AA                  @ WSUBH wR1, wR12, wR10
    .inst   0xEE61116A                  @ WMAXSH wR1, wR1, wR10
    .inst   0xEE4C21AB                  @ WSUBH wR2, wR12, wR11
    .inst   0xEE62216B                  @ WMAXSH wR2, wR2, wR11
    .inst   0xEE711162                  @ WMINSH wR1, wR1, wR2
    .inst   0xEE4C21A8                  @ WSUBH wR2, wR12, wR8
    .inst   0xEE622168                  @ WMAXSH wR2, wR2, wR8
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    .inst   0xEE7D5060                  @ WCMPGTSH wR5, wR13, wR0
    .inst   0xEE706061                  @ WCMPGTSH wR6, wR0, wR1
    .inst   0xEE72706C                  @ WCMPGTSH wR7, wR2, wR12
    .inst   0xEE255006                  @ WAND wR5, wR5, wR6
    .inst   0xEE255007                  @ WAND wR5, wR5, wR7
    .inst   0xEE55307A                  @ TEXTRMSH r3, wR5, #2       @ the third line speaks for its four
    cmp     r3, #0
    bxeq    lr
    .inst   0xEE4001A1                  @ WSUBH wR0, wR0, wR1
    .inst   0xEE20010F                  @ WMULSL wR0, wR0, wR15
    .inst   0xEE400148                  @ WSRAHG wR0, wR0, wCGR0
    .inst   0xEE700162                  @ WMINSH wR0, wR0, wR2
    .inst   0xEE199008                  @ WXOR wR9, wR9, wR8
    .inst   0xEE49914A                  @ WSRAHG wR9, wR9, wCGR2
    .inst   0xEE200009                  @ WAND wR0, wR0, wR9
    .inst   0xEE200005                  @ WAND wR0, wR0, wR5
    .inst   0xEE48814A                  @ WSRAHG wR8, wR8, wCGR2
    .inst   0xEE100008                  @ WXOR wR0, wR0, wR8
    .inst   0xEE4001A8                  @ WSUBH wR0, wR0, wR8
    .inst   0xEE4331A0                  @ WSUBH wR3, wR3, wR0
    .inst   0xEE444180                  @ WADDH wR4, wR4, wR0
    .inst   0xEE533083                  @ WPACKHUS wR3, wR3, wR3
    .inst   0xEE544084                  @ WPACKHUS wR4, wR4, wR4
    .inst   0xEE1330E4                  @ WUNPCKILB wR3, wR3, wR4
    .inst   0xEC532003                  @ TMRRC r2, r3, wR3
    strb    r2, [r0, #-1]
    mov     r2, r2, lsr #8
    strb    r2, [r0], r1
    mov     r2, r2, lsr #8
    strb    r2, [r0, #-1]
    mov     r2, r2, lsr #8
    strb    r2, [r0], r1
    strb    r3, [r0, #-1]
    mov     r3, r3, lsr #8
    strb    r3, [r0], r1
    mov     r3, r3, lsr #8
    strb    r3, [r0, #-1]
    mov     r3, r3, lsr #8
    strb    r3, [r0]
    bx      lr
    "#
);
