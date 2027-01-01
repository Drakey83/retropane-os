//! A film's 8 x 8 blocks turned from waves back to pixels by the media unit
//! (Windows Media 9's transform; ADR-0042 amendment B6).
//!
//! The textbook goes a row, then a column at a time in 32 bits. Here four go
//! through each step in 16. The second step's sums need 17: they are halved,
//! and the half lost with an odd one is just what the format's own rounding
//! of the lower four rows gives back, so the answer is the same to the bit.
//! (The four-point one has 17 where the other has 12: half of 17 a is
//! `8 a + (a >> 1)`, its odd part is always even.) (With `e` the even part, `o` the odd one, `q` its half rounded down:
//! `(e + o) >> 7` is `(e / 2 + q) >> 6`, `(e - o + 1) >> 7` is
//! `(e / 2 - q) >> 6`, as `e` is always even.)

/// Transforms the part of `block` (rows of 8) whose first place is `corner`,
/// `wide` by `tall` (4 or 8 each), where it lies; `false`, with nothing done,
/// where the unit isn't in use or the block isn't on a multiple of eight.
#[must_use]
pub fn inverse(block: &mut [i16; 64], corner: usize, wide: usize, tall: usize) -> bool {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if crate::unit()
        && block.as_ptr() as usize % 8 == 0
        && corner % 4 == 0
        && corner % 8 + wide <= 8
        && corner / 8 + tall <= 8
    {
        let part = match (wide, tall) {
            (8, 8) => rp_wmmx_inverse,
            (8, 4) => rp_wmmx_inverse_wide,
            (4, 8) => rp_wmmx_inverse_tall,
            (4, 4) => rp_wmmx_inverse_small,
            _ => return false,
        };
        // SAFETY: `tall` rows of `wide` places from `corner` on are inside
        // `block` (checked), on multiples of eight bytes; only the unit's
        // registers and r3 are used.
        unsafe { part(block.as_mut_ptr().add(corner)) };
        return true;
    }
    let _ = (block, corner, wide, tall);
    false
}

#[cfg(all(target_arch = "arm", target_os = "none"))]
unsafe extern "C" {
    fn rp_wmmx_inverse(corner: *mut i16);
    fn rp_wmmx_inverse_wide(corner: *mut i16);
    fn rp_wmmx_inverse_tall(corner: *mut i16);
    fn rp_wmmx_inverse_small(corner: *mut i16);
}

#[cfg(all(target_arch = "arm", target_os = "none"))]
core::arch::global_asm!(
    r#"
    .section .text.rp_wmmx_block, "ax"
    .arm
    @ rp_wmmx_inverse: eight by eight, where it lies
    .global rp_wmmx_inverse
    .type   rp_wmmx_inverse, %function
rp_wmmx_inverse:
    mov     r3, #15
    .inst   0xEE4C3050                  @ TBCSTH wR12, r3
    mov     r3, #9
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #6
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #4
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #4
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #2
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #3
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    ldcl    p1, c4, [r0, #8]
    ldcl    p1, c5, [r0, #24]
    ldcl    p1, c6, [r0, #40]
    ldcl    p1, c7, [r0, #56]
    .inst   0xEE5480E5                  @ WUNPCKILH wR8, wR4, wR5
    .inst   0xEE5490C5                  @ WUNPCKIHH wR9, wR4, wR5
    .inst   0xEE56A0E7                  @ WUNPCKILH wR10, wR6, wR7
    .inst   0xEE56B0C7                  @ WUNPCKIHH wR11, wR6, wR7
    .inst   0xEE9840EA                  @ WUNPCKILW wR4, wR8, wR10
    .inst   0xEE9850CA                  @ WUNPCKIHW wR5, wR8, wR10
    .inst   0xEE9960EB                  @ WUNPCKILW wR6, wR9, wR11
    .inst   0xEE9970CB                  @ WUNPCKIHW wR7, wR9, wR11
    .inst   0xEE408184                  @ WADDH wR8, wR0, wR4
    .inst   0xEE4041A4                  @ WSUBH wR4, wR0, wR4
    .inst   0xEE28810E                  @ WMULSL wR8, wR8, wR14
    .inst   0xEE24410E                  @ WMULSL wR4, wR4, wR14
    .inst   0xEE488188                  @ WADDH wR8, wR8, wR8
    .inst   0xEE444184                  @ WADDH wR4, wR4, wR4
    .inst   0xEE48818F                  @ WADDH wR8, wR8, wR15
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE26A10E                  @ WMULSL wR10, wR6, wR14
    .inst   0xEE52B148                  @ WSLLHG wR11, wR2, wCGR0
    .inst   0xEE22910E                  @ WMULSL wR9, wR2, wR14
    .inst   0xEE566148                  @ WSLLHG wR6, wR6, wCGR0
    .inst   0xEE4AA18B                  @ WADDH wR10, wR10, wR11
    .inst   0xEE4991A6                  @ WSUBH wR9, wR9, wR6
    .inst   0xEE48018A                  @ WADDH wR0, wR8, wR10
    .inst   0xEE4821AA                  @ WSUBH wR2, wR8, wR10
    .inst   0xEE446189                  @ WADDH wR6, wR4, wR9
    .inst   0xEE4441A9                  @ WSUBH wR4, wR4, wR9
    .inst   0xEE518148                  @ WSLLHG wR8, wR1, wCGR0
    .inst   0xEE23910C                  @ WMULSL wR9, wR3, wR12
    .inst   0xEE25A10D                  @ WMULSL wR10, wR5, wR13
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE579149                  @ WSLLHG wR9, wR7, wCGR1
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE40B1A8                  @ WSUBH wR11, wR0, wR8
    .inst   0xEE400188                  @ WADDH wR0, wR0, wR8
    .inst   0xEE4BB14A                  @ WSRAHG wR11, wR11, wCGR2
    .inst   0xEE40014A                  @ WSRAHG wR0, wR0, wCGR2
    .inst   0xEE21810C                  @ WMULSL wR8, wR1, wR12
    .inst   0xEE539149                  @ WSLLHG wR9, wR3, wCGR1
    .inst   0xEE55A148                  @ WSLLHG wR10, wR5, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE27910D                  @ WMULSL wR9, wR7, wR13
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE46A1A8                  @ WSUBH wR10, wR6, wR8
    .inst   0xEE466188                  @ WADDH wR6, wR6, wR8
    .inst   0xEE4AA14A                  @ WSRAHG wR10, wR10, wCGR2
    .inst   0xEE46614A                  @ WSRAHG wR6, wR6, wCGR2
    .inst   0xEE21810D                  @ WMULSL wR8, wR1, wR13
    .inst   0xEE539148                  @ WSLLHG wR9, wR3, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE559149                  @ WSLLHG wR9, wR5, wCGR1
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE27910C                  @ WMULSL wR9, wR7, wR12
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE4491A8                  @ WSUBH wR9, wR4, wR8
    .inst   0xEE444188                  @ WADDH wR4, wR4, wR8
    .inst   0xEE49914A                  @ WSRAHG wR9, wR9, wCGR2
    .inst   0xEE44414A                  @ WSRAHG wR4, wR4, wCGR2
    .inst   0xEE511149                  @ WSLLHG wR1, wR1, wCGR1
    .inst   0xEE23310D                  @ WMULSL wR3, wR3, wR13
    .inst   0xEE25510C                  @ WMULSL wR5, wR5, wR12
    .inst   0xEE577148                  @ WSLLHG wR7, wR7, wCGR0
    .inst   0xEE4111A3                  @ WSUBH wR1, wR1, wR3
    .inst   0xEE411185                  @ WADDH wR1, wR1, wR5
    .inst   0xEE4111A7                  @ WSUBH wR1, wR1, wR7
    .inst   0xEE4281A1                  @ WSUBH wR8, wR2, wR1
    .inst   0xEE422181                  @ WADDH wR2, wR2, wR1
    .inst   0xEE48814A                  @ WSRAHG wR8, wR8, wCGR2
    .inst   0xEE42214A                  @ WSRAHG wR2, wR2, wCGR2
    .inst   0xEE5010E6                  @ WUNPCKILH wR1, wR0, wR6
    .inst   0xEE5030C6                  @ WUNPCKIHH wR3, wR0, wR6
    .inst   0xEE5450E2                  @ WUNPCKILH wR5, wR4, wR2
    .inst   0xEE5470C2                  @ WUNPCKIHH wR7, wR4, wR2
    .inst   0xEE9100E5                  @ WUNPCKILW wR0, wR1, wR5
    .inst   0xEE9160C5                  @ WUNPCKIHW wR6, wR1, wR5
    .inst   0xEE9340E7                  @ WUNPCKILW wR4, wR3, wR7
    .inst   0xEE9320C7                  @ WUNPCKIHW wR2, wR3, wR7
    stcl    p1, c0, [r0, #0]
    stcl    p1, c6, [r0, #16]
    stcl    p1, c4, [r0, #32]
    stcl    p1, c2, [r0, #48]
    .inst   0xEE5810E9                  @ WUNPCKILH wR1, wR8, wR9
    .inst   0xEE5830C9                  @ WUNPCKIHH wR3, wR8, wR9
    .inst   0xEE5A50EB                  @ WUNPCKILH wR5, wR10, wR11
    .inst   0xEE5A70CB                  @ WUNPCKIHH wR7, wR10, wR11
    .inst   0xEE9180E5                  @ WUNPCKILW wR8, wR1, wR5
    .inst   0xEE9190C5                  @ WUNPCKIHW wR9, wR1, wR5
    .inst   0xEE93A0E7                  @ WUNPCKILW wR10, wR3, wR7
    .inst   0xEE93B0C7                  @ WUNPCKIHW wR11, wR3, wR7
    stcl    p1, c8, [r0, #8]
    stcl    p1, c9, [r0, #24]
    stcl    p1, c10, [r0, #40]
    stcl    p1, c11, [r0, #56]
    ldcl    p1, c0, [r0, #64]
    ldcl    p1, c1, [r0, #80]
    ldcl    p1, c2, [r0, #96]
    ldcl    p1, c3, [r0, #112]
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    ldcl    p1, c4, [r0, #72]
    ldcl    p1, c5, [r0, #88]
    ldcl    p1, c6, [r0, #104]
    ldcl    p1, c7, [r0, #120]
    .inst   0xEE5480E5                  @ WUNPCKILH wR8, wR4, wR5
    .inst   0xEE5490C5                  @ WUNPCKIHH wR9, wR4, wR5
    .inst   0xEE56A0E7                  @ WUNPCKILH wR10, wR6, wR7
    .inst   0xEE56B0C7                  @ WUNPCKIHH wR11, wR6, wR7
    .inst   0xEE9840EA                  @ WUNPCKILW wR4, wR8, wR10
    .inst   0xEE9850CA                  @ WUNPCKIHW wR5, wR8, wR10
    .inst   0xEE9960EB                  @ WUNPCKILW wR6, wR9, wR11
    .inst   0xEE9970CB                  @ WUNPCKIHW wR7, wR9, wR11
    .inst   0xEE408184                  @ WADDH wR8, wR0, wR4
    .inst   0xEE4041A4                  @ WSUBH wR4, wR0, wR4
    .inst   0xEE28810E                  @ WMULSL wR8, wR8, wR14
    .inst   0xEE24410E                  @ WMULSL wR4, wR4, wR14
    .inst   0xEE488188                  @ WADDH wR8, wR8, wR8
    .inst   0xEE444184                  @ WADDH wR4, wR4, wR4
    .inst   0xEE48818F                  @ WADDH wR8, wR8, wR15
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE26A10E                  @ WMULSL wR10, wR6, wR14
    .inst   0xEE52B148                  @ WSLLHG wR11, wR2, wCGR0
    .inst   0xEE22910E                  @ WMULSL wR9, wR2, wR14
    .inst   0xEE566148                  @ WSLLHG wR6, wR6, wCGR0
    .inst   0xEE4AA18B                  @ WADDH wR10, wR10, wR11
    .inst   0xEE4991A6                  @ WSUBH wR9, wR9, wR6
    .inst   0xEE48018A                  @ WADDH wR0, wR8, wR10
    .inst   0xEE4821AA                  @ WSUBH wR2, wR8, wR10
    .inst   0xEE446189                  @ WADDH wR6, wR4, wR9
    .inst   0xEE4441A9                  @ WSUBH wR4, wR4, wR9
    .inst   0xEE518148                  @ WSLLHG wR8, wR1, wCGR0
    .inst   0xEE23910C                  @ WMULSL wR9, wR3, wR12
    .inst   0xEE25A10D                  @ WMULSL wR10, wR5, wR13
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE579149                  @ WSLLHG wR9, wR7, wCGR1
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE40B1A8                  @ WSUBH wR11, wR0, wR8
    .inst   0xEE400188                  @ WADDH wR0, wR0, wR8
    .inst   0xEE4BB14A                  @ WSRAHG wR11, wR11, wCGR2
    .inst   0xEE40014A                  @ WSRAHG wR0, wR0, wCGR2
    .inst   0xEE21810C                  @ WMULSL wR8, wR1, wR12
    .inst   0xEE539149                  @ WSLLHG wR9, wR3, wCGR1
    .inst   0xEE55A148                  @ WSLLHG wR10, wR5, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE27910D                  @ WMULSL wR9, wR7, wR13
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE46A1A8                  @ WSUBH wR10, wR6, wR8
    .inst   0xEE466188                  @ WADDH wR6, wR6, wR8
    .inst   0xEE4AA14A                  @ WSRAHG wR10, wR10, wCGR2
    .inst   0xEE46614A                  @ WSRAHG wR6, wR6, wCGR2
    .inst   0xEE21810D                  @ WMULSL wR8, wR1, wR13
    .inst   0xEE539148                  @ WSLLHG wR9, wR3, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE559149                  @ WSLLHG wR9, wR5, wCGR1
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE27910C                  @ WMULSL wR9, wR7, wR12
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE4491A8                  @ WSUBH wR9, wR4, wR8
    .inst   0xEE444188                  @ WADDH wR4, wR4, wR8
    .inst   0xEE49914A                  @ WSRAHG wR9, wR9, wCGR2
    .inst   0xEE44414A                  @ WSRAHG wR4, wR4, wCGR2
    .inst   0xEE511149                  @ WSLLHG wR1, wR1, wCGR1
    .inst   0xEE23310D                  @ WMULSL wR3, wR3, wR13
    .inst   0xEE25510C                  @ WMULSL wR5, wR5, wR12
    .inst   0xEE577148                  @ WSLLHG wR7, wR7, wCGR0
    .inst   0xEE4111A3                  @ WSUBH wR1, wR1, wR3
    .inst   0xEE411185                  @ WADDH wR1, wR1, wR5
    .inst   0xEE4111A7                  @ WSUBH wR1, wR1, wR7
    .inst   0xEE4281A1                  @ WSUBH wR8, wR2, wR1
    .inst   0xEE422181                  @ WADDH wR2, wR2, wR1
    .inst   0xEE48814A                  @ WSRAHG wR8, wR8, wCGR2
    .inst   0xEE42214A                  @ WSRAHG wR2, wR2, wCGR2
    .inst   0xEE5010E6                  @ WUNPCKILH wR1, wR0, wR6
    .inst   0xEE5030C6                  @ WUNPCKIHH wR3, wR0, wR6
    .inst   0xEE5450E2                  @ WUNPCKILH wR5, wR4, wR2
    .inst   0xEE5470C2                  @ WUNPCKIHH wR7, wR4, wR2
    .inst   0xEE9100E5                  @ WUNPCKILW wR0, wR1, wR5
    .inst   0xEE9160C5                  @ WUNPCKIHW wR6, wR1, wR5
    .inst   0xEE9340E7                  @ WUNPCKILW wR4, wR3, wR7
    .inst   0xEE9320C7                  @ WUNPCKIHW wR2, wR3, wR7
    stcl    p1, c0, [r0, #64]
    stcl    p1, c6, [r0, #80]
    stcl    p1, c4, [r0, #96]
    stcl    p1, c2, [r0, #112]
    .inst   0xEE5810E9                  @ WUNPCKILH wR1, wR8, wR9
    .inst   0xEE5830C9                  @ WUNPCKIHH wR3, wR8, wR9
    .inst   0xEE5A50EB                  @ WUNPCKILH wR5, wR10, wR11
    .inst   0xEE5A70CB                  @ WUNPCKIHH wR7, wR10, wR11
    .inst   0xEE9180E5                  @ WUNPCKILW wR8, wR1, wR5
    .inst   0xEE9190C5                  @ WUNPCKIHW wR9, wR1, wR5
    .inst   0xEE93A0E7                  @ WUNPCKILW wR10, wR3, wR7
    .inst   0xEE93B0C7                  @ WUNPCKIHW wR11, wR3, wR7
    stcl    p1, c8, [r0, #72]
    stcl    p1, c9, [r0, #88]
    stcl    p1, c10, [r0, #104]
    stcl    p1, c11, [r0, #120]
    mov     r3, #7
    .inst   0xEE4C3050                  @ TBCSTH wR12, r3
    mov     r3, #3
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #6
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #32
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #6
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #2
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    mov     r3, #1
    mcr     p1, #0, r3, c11, c0, #0      @ wCGR3
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c4, [r0, #64]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c6, [r0, #96]
    .inst   0xEE408184                  @ WADDH wR8, wR0, wR4
    .inst   0xEE4041A4                  @ WSUBH wR4, wR0, wR4
    .inst   0xEE28810E                  @ WMULSL wR8, wR8, wR14
    .inst   0xEE24410E                  @ WMULSL wR4, wR4, wR14
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE48818F                  @ WADDH wR8, wR8, wR15
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE52A148                  @ WSLLHG wR10, wR2, wCGR0
    .inst   0xEE26B10D                  @ WMULSL wR11, wR6, wR13
    .inst   0xEE22910D                  @ WMULSL wR9, wR2, wR13
    .inst   0xEE566148                  @ WSLLHG wR6, wR6, wCGR0
    .inst   0xEE4AA18B                  @ WADDH wR10, wR10, wR11
    .inst   0xEE4991A6                  @ WSUBH wR9, wR9, wR6
    .inst   0xEE48018A                  @ WADDH wR0, wR8, wR10
    .inst   0xEE4821AA                  @ WSUBH wR2, wR8, wR10
    .inst   0xEE446189                  @ WADDH wR6, wR4, wR9
    .inst   0xEE4441A9                  @ WSUBH wR4, wR4, wR9
    ldcl    p1, c5, [r0, #80]
    ldcl    p1, c7, [r0, #112]
    .inst   0xEE438185                  @ WADDH wR8, wR3, wR5
    .inst   0xEE23910C                  @ WMULSL wR9, wR3, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE51A148                  @ WSLLHG wR10, wR1, wCGR0
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE55914A                  @ WSLLHG wR9, wR5, wCGR2
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE47A187                  @ WADDH wR10, wR7, wR7
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE4091A8                  @ WSUBH wR9, wR0, wR8
    .inst   0xEE400188                  @ WADDH wR0, wR0, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    stcl    p1, c0, [r0, #0]
    stcl    p1, c9, [r0, #112]
    .inst   0xEE4181A7                  @ WSUBH wR8, wR1, wR7
    .inst   0xEE21910C                  @ WMULSL wR9, wR1, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE43A183                  @ WADDH wR10, wR3, wR3
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE559148                  @ WSLLHG wR9, wR5, wCGR0
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE57A14A                  @ WSLLHG wR10, wR7, wCGR2
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4691A8                  @ WSUBH wR9, wR6, wR8
    .inst   0xEE466188                  @ WADDH wR6, wR6, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE466149                  @ WSRAHG wR6, wR6, wCGR1
    stcl    p1, c6, [r0, #16]
    stcl    p1, c9, [r0, #96]
    .inst   0xEE418187                  @ WADDH wR8, wR1, wR7
    .inst   0xEE27910C                  @ WMULSL wR9, wR7, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE51A14A                  @ WSLLHG wR10, wR1, wCGR2
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE539148                  @ WSLLHG wR9, wR3, wCGR0
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE45A185                  @ WADDH wR10, wR5, wR5
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE4491A8                  @ WSUBH wR9, wR4, wR8
    .inst   0xEE444188                  @ WADDH wR4, wR4, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE444149                  @ WSRAHG wR4, wR4, wCGR1
    stcl    p1, c4, [r0, #32]
    stcl    p1, c9, [r0, #80]
    .inst   0xEE4581A3                  @ WSUBH wR8, wR5, wR3
    .inst   0xEE25910C                  @ WMULSL wR9, wR5, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE41A181                  @ WADDH wR10, wR1, wR1
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE53914A                  @ WSLLHG wR9, wR3, wCGR2
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE57A148                  @ WSLLHG wR10, wR7, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4291A8                  @ WSUBH wR9, wR2, wR8
    .inst   0xEE422188                  @ WADDH wR2, wR2, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    stcl    p1, c2, [r0, #48]
    stcl    p1, c9, [r0, #64]
    ldcl    p1, c0, [r0, #8]
    ldcl    p1, c4, [r0, #72]
    ldcl    p1, c2, [r0, #40]
    ldcl    p1, c6, [r0, #104]
    .inst   0xEE408184                  @ WADDH wR8, wR0, wR4
    .inst   0xEE4041A4                  @ WSUBH wR4, wR0, wR4
    .inst   0xEE28810E                  @ WMULSL wR8, wR8, wR14
    .inst   0xEE24410E                  @ WMULSL wR4, wR4, wR14
    ldcl    p1, c1, [r0, #24]
    ldcl    p1, c3, [r0, #56]
    .inst   0xEE48818F                  @ WADDH wR8, wR8, wR15
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE52A148                  @ WSLLHG wR10, wR2, wCGR0
    .inst   0xEE26B10D                  @ WMULSL wR11, wR6, wR13
    .inst   0xEE22910D                  @ WMULSL wR9, wR2, wR13
    .inst   0xEE566148                  @ WSLLHG wR6, wR6, wCGR0
    .inst   0xEE4AA18B                  @ WADDH wR10, wR10, wR11
    .inst   0xEE4991A6                  @ WSUBH wR9, wR9, wR6
    .inst   0xEE48018A                  @ WADDH wR0, wR8, wR10
    .inst   0xEE4821AA                  @ WSUBH wR2, wR8, wR10
    .inst   0xEE446189                  @ WADDH wR6, wR4, wR9
    .inst   0xEE4441A9                  @ WSUBH wR4, wR4, wR9
    ldcl    p1, c5, [r0, #88]
    ldcl    p1, c7, [r0, #120]
    .inst   0xEE438185                  @ WADDH wR8, wR3, wR5
    .inst   0xEE23910C                  @ WMULSL wR9, wR3, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE51A148                  @ WSLLHG wR10, wR1, wCGR0
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE55914A                  @ WSLLHG wR9, wR5, wCGR2
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE47A187                  @ WADDH wR10, wR7, wR7
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE4091A8                  @ WSUBH wR9, wR0, wR8
    .inst   0xEE400188                  @ WADDH wR0, wR0, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    stcl    p1, c0, [r0, #8]
    stcl    p1, c9, [r0, #120]
    .inst   0xEE4181A7                  @ WSUBH wR8, wR1, wR7
    .inst   0xEE21910C                  @ WMULSL wR9, wR1, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE43A183                  @ WADDH wR10, wR3, wR3
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE559148                  @ WSLLHG wR9, wR5, wCGR0
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE57A14A                  @ WSLLHG wR10, wR7, wCGR2
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4691A8                  @ WSUBH wR9, wR6, wR8
    .inst   0xEE466188                  @ WADDH wR6, wR6, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE466149                  @ WSRAHG wR6, wR6, wCGR1
    stcl    p1, c6, [r0, #24]
    stcl    p1, c9, [r0, #104]
    .inst   0xEE418187                  @ WADDH wR8, wR1, wR7
    .inst   0xEE27910C                  @ WMULSL wR9, wR7, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE51A14A                  @ WSLLHG wR10, wR1, wCGR2
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE539148                  @ WSLLHG wR9, wR3, wCGR0
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE45A185                  @ WADDH wR10, wR5, wR5
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE4491A8                  @ WSUBH wR9, wR4, wR8
    .inst   0xEE444188                  @ WADDH wR4, wR4, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE444149                  @ WSRAHG wR4, wR4, wCGR1
    stcl    p1, c4, [r0, #40]
    stcl    p1, c9, [r0, #88]
    .inst   0xEE4581A3                  @ WSUBH wR8, wR5, wR3
    .inst   0xEE25910C                  @ WMULSL wR9, wR5, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE41A181                  @ WADDH wR10, wR1, wR1
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE53914A                  @ WSLLHG wR9, wR3, wCGR2
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE57A148                  @ WSLLHG wR10, wR7, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4291A8                  @ WSUBH wR9, wR2, wR8
    .inst   0xEE422188                  @ WADDH wR2, wR2, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    stcl    p1, c2, [r0, #56]
    stcl    p1, c9, [r0, #72]
    bx      lr
    @ rp_wmmx_inverse_wide: eight wide, four tall
    .global rp_wmmx_inverse_wide
    .type   rp_wmmx_inverse_wide, %function
rp_wmmx_inverse_wide:
    mov     r3, #15
    .inst   0xEE4C3050                  @ TBCSTH wR12, r3
    mov     r3, #9
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #6
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #4
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #4
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #2
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #3
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    ldcl    p1, c4, [r0, #8]
    ldcl    p1, c5, [r0, #24]
    ldcl    p1, c6, [r0, #40]
    ldcl    p1, c7, [r0, #56]
    .inst   0xEE5480E5                  @ WUNPCKILH wR8, wR4, wR5
    .inst   0xEE5490C5                  @ WUNPCKIHH wR9, wR4, wR5
    .inst   0xEE56A0E7                  @ WUNPCKILH wR10, wR6, wR7
    .inst   0xEE56B0C7                  @ WUNPCKIHH wR11, wR6, wR7
    .inst   0xEE9840EA                  @ WUNPCKILW wR4, wR8, wR10
    .inst   0xEE9850CA                  @ WUNPCKIHW wR5, wR8, wR10
    .inst   0xEE9960EB                  @ WUNPCKILW wR6, wR9, wR11
    .inst   0xEE9970CB                  @ WUNPCKIHW wR7, wR9, wR11
    .inst   0xEE408184                  @ WADDH wR8, wR0, wR4
    .inst   0xEE4041A4                  @ WSUBH wR4, wR0, wR4
    .inst   0xEE28810E                  @ WMULSL wR8, wR8, wR14
    .inst   0xEE24410E                  @ WMULSL wR4, wR4, wR14
    .inst   0xEE488188                  @ WADDH wR8, wR8, wR8
    .inst   0xEE444184                  @ WADDH wR4, wR4, wR4
    .inst   0xEE48818F                  @ WADDH wR8, wR8, wR15
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE26A10E                  @ WMULSL wR10, wR6, wR14
    .inst   0xEE52B148                  @ WSLLHG wR11, wR2, wCGR0
    .inst   0xEE22910E                  @ WMULSL wR9, wR2, wR14
    .inst   0xEE566148                  @ WSLLHG wR6, wR6, wCGR0
    .inst   0xEE4AA18B                  @ WADDH wR10, wR10, wR11
    .inst   0xEE4991A6                  @ WSUBH wR9, wR9, wR6
    .inst   0xEE48018A                  @ WADDH wR0, wR8, wR10
    .inst   0xEE4821AA                  @ WSUBH wR2, wR8, wR10
    .inst   0xEE446189                  @ WADDH wR6, wR4, wR9
    .inst   0xEE4441A9                  @ WSUBH wR4, wR4, wR9
    .inst   0xEE518148                  @ WSLLHG wR8, wR1, wCGR0
    .inst   0xEE23910C                  @ WMULSL wR9, wR3, wR12
    .inst   0xEE25A10D                  @ WMULSL wR10, wR5, wR13
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE579149                  @ WSLLHG wR9, wR7, wCGR1
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE40B1A8                  @ WSUBH wR11, wR0, wR8
    .inst   0xEE400188                  @ WADDH wR0, wR0, wR8
    .inst   0xEE4BB14A                  @ WSRAHG wR11, wR11, wCGR2
    .inst   0xEE40014A                  @ WSRAHG wR0, wR0, wCGR2
    .inst   0xEE21810C                  @ WMULSL wR8, wR1, wR12
    .inst   0xEE539149                  @ WSLLHG wR9, wR3, wCGR1
    .inst   0xEE55A148                  @ WSLLHG wR10, wR5, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE27910D                  @ WMULSL wR9, wR7, wR13
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE46A1A8                  @ WSUBH wR10, wR6, wR8
    .inst   0xEE466188                  @ WADDH wR6, wR6, wR8
    .inst   0xEE4AA14A                  @ WSRAHG wR10, wR10, wCGR2
    .inst   0xEE46614A                  @ WSRAHG wR6, wR6, wCGR2
    .inst   0xEE21810D                  @ WMULSL wR8, wR1, wR13
    .inst   0xEE539148                  @ WSLLHG wR9, wR3, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE559149                  @ WSLLHG wR9, wR5, wCGR1
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE27910C                  @ WMULSL wR9, wR7, wR12
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE4491A8                  @ WSUBH wR9, wR4, wR8
    .inst   0xEE444188                  @ WADDH wR4, wR4, wR8
    .inst   0xEE49914A                  @ WSRAHG wR9, wR9, wCGR2
    .inst   0xEE44414A                  @ WSRAHG wR4, wR4, wCGR2
    .inst   0xEE511149                  @ WSLLHG wR1, wR1, wCGR1
    .inst   0xEE23310D                  @ WMULSL wR3, wR3, wR13
    .inst   0xEE25510C                  @ WMULSL wR5, wR5, wR12
    .inst   0xEE577148                  @ WSLLHG wR7, wR7, wCGR0
    .inst   0xEE4111A3                  @ WSUBH wR1, wR1, wR3
    .inst   0xEE411185                  @ WADDH wR1, wR1, wR5
    .inst   0xEE4111A7                  @ WSUBH wR1, wR1, wR7
    .inst   0xEE4281A1                  @ WSUBH wR8, wR2, wR1
    .inst   0xEE422181                  @ WADDH wR2, wR2, wR1
    .inst   0xEE48814A                  @ WSRAHG wR8, wR8, wCGR2
    .inst   0xEE42214A                  @ WSRAHG wR2, wR2, wCGR2
    .inst   0xEE5010E6                  @ WUNPCKILH wR1, wR0, wR6
    .inst   0xEE5030C6                  @ WUNPCKIHH wR3, wR0, wR6
    .inst   0xEE5450E2                  @ WUNPCKILH wR5, wR4, wR2
    .inst   0xEE5470C2                  @ WUNPCKIHH wR7, wR4, wR2
    .inst   0xEE9100E5                  @ WUNPCKILW wR0, wR1, wR5
    .inst   0xEE9160C5                  @ WUNPCKIHW wR6, wR1, wR5
    .inst   0xEE9340E7                  @ WUNPCKILW wR4, wR3, wR7
    .inst   0xEE9320C7                  @ WUNPCKIHW wR2, wR3, wR7
    stcl    p1, c0, [r0, #0]
    stcl    p1, c6, [r0, #16]
    stcl    p1, c4, [r0, #32]
    stcl    p1, c2, [r0, #48]
    .inst   0xEE5810E9                  @ WUNPCKILH wR1, wR8, wR9
    .inst   0xEE5830C9                  @ WUNPCKIHH wR3, wR8, wR9
    .inst   0xEE5A50EB                  @ WUNPCKILH wR5, wR10, wR11
    .inst   0xEE5A70CB                  @ WUNPCKIHH wR7, wR10, wR11
    .inst   0xEE9180E5                  @ WUNPCKILW wR8, wR1, wR5
    .inst   0xEE9190C5                  @ WUNPCKIHW wR9, wR1, wR5
    .inst   0xEE93A0E7                  @ WUNPCKILW wR10, wR3, wR7
    .inst   0xEE93B0C7                  @ WUNPCKIHW wR11, wR3, wR7
    stcl    p1, c8, [r0, #8]
    stcl    p1, c9, [r0, #24]
    stcl    p1, c10, [r0, #40]
    stcl    p1, c11, [r0, #56]
    mov     r3, #11
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #5
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #32
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #6
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #1
    mcr     p1, #0, r3, c11, c0, #0      @ wCGR3
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE404182                  @ WADDH wR4, wR0, wR2
    .inst   0xEE4051A2                  @ WSUBH wR5, wR0, wR2
    .inst   0xEE44A14B                  @ WSRAHG wR10, wR4, wCGR3
    .inst   0xEE544148                  @ WSLLHG wR4, wR4, wCGR0
    .inst   0xEE44418A                  @ WADDH wR4, wR4, wR10
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE45A14B                  @ WSRAHG wR10, wR5, wCGR3
    .inst   0xEE555148                  @ WSLLHG wR5, wR5, wCGR0
    .inst   0xEE45518A                  @ WADDH wR5, wR5, wR10
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE21610D                  @ WMULSL wR6, wR1, wR13
    .inst   0xEE23710E                  @ WMULSL wR7, wR3, wR14
    .inst   0xEE23810D                  @ WMULSL wR8, wR3, wR13
    .inst   0xEE21910E                  @ WMULSL wR9, wR1, wR14
    .inst   0xEE466187                  @ WADDH wR6, wR6, wR7
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE440186                  @ WADDH wR0, wR4, wR6
    .inst   0xEE4511A8                  @ WSUBH wR1, wR5, wR8
    .inst   0xEE452188                  @ WADDH wR2, wR5, wR8
    .inst   0xEE4431A6                  @ WSUBH wR3, wR4, wR6
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    stcl    p1, c0, [r0, #0]
    .inst   0xEE411149                  @ WSRAHG wR1, wR1, wCGR1
    stcl    p1, c1, [r0, #16]
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    stcl    p1, c2, [r0, #32]
    .inst   0xEE433149                  @ WSRAHG wR3, wR3, wCGR1
    stcl    p1, c3, [r0, #48]
    ldcl    p1, c0, [r0, #8]
    ldcl    p1, c1, [r0, #24]
    ldcl    p1, c2, [r0, #40]
    ldcl    p1, c3, [r0, #56]
    .inst   0xEE404182                  @ WADDH wR4, wR0, wR2
    .inst   0xEE4051A2                  @ WSUBH wR5, wR0, wR2
    .inst   0xEE44A14B                  @ WSRAHG wR10, wR4, wCGR3
    .inst   0xEE544148                  @ WSLLHG wR4, wR4, wCGR0
    .inst   0xEE44418A                  @ WADDH wR4, wR4, wR10
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE45A14B                  @ WSRAHG wR10, wR5, wCGR3
    .inst   0xEE555148                  @ WSLLHG wR5, wR5, wCGR0
    .inst   0xEE45518A                  @ WADDH wR5, wR5, wR10
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE21610D                  @ WMULSL wR6, wR1, wR13
    .inst   0xEE23710E                  @ WMULSL wR7, wR3, wR14
    .inst   0xEE23810D                  @ WMULSL wR8, wR3, wR13
    .inst   0xEE21910E                  @ WMULSL wR9, wR1, wR14
    .inst   0xEE466187                  @ WADDH wR6, wR6, wR7
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE440186                  @ WADDH wR0, wR4, wR6
    .inst   0xEE4511A8                  @ WSUBH wR1, wR5, wR8
    .inst   0xEE452188                  @ WADDH wR2, wR5, wR8
    .inst   0xEE4431A6                  @ WSUBH wR3, wR4, wR6
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    stcl    p1, c0, [r0, #8]
    .inst   0xEE411149                  @ WSRAHG wR1, wR1, wCGR1
    stcl    p1, c1, [r0, #24]
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    stcl    p1, c2, [r0, #40]
    .inst   0xEE433149                  @ WSRAHG wR3, wR3, wCGR1
    stcl    p1, c3, [r0, #56]
    bx      lr
    @ rp_wmmx_inverse_tall: four wide, eight tall
    .global rp_wmmx_inverse_tall
    .type   rp_wmmx_inverse_tall, %function
rp_wmmx_inverse_tall:
    mov     r3, #17
    .inst   0xEE4C3050                  @ TBCSTH wR12, r3
    mov     r3, #22
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #10
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #4
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    .inst   0xEE404182                  @ WADDH wR4, wR0, wR2
    .inst   0xEE4051A2                  @ WSUBH wR5, wR0, wR2
    .inst   0xEE24410C                  @ WMULSL wR4, wR4, wR12
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE25510C                  @ WMULSL wR5, wR5, wR12
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE21610D                  @ WMULSL wR6, wR1, wR13
    .inst   0xEE23710E                  @ WMULSL wR7, wR3, wR14
    .inst   0xEE23810D                  @ WMULSL wR8, wR3, wR13
    .inst   0xEE21910E                  @ WMULSL wR9, wR1, wR14
    .inst   0xEE466187                  @ WADDH wR6, wR6, wR7
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE440186                  @ WADDH wR0, wR4, wR6
    .inst   0xEE4511A8                  @ WSUBH wR1, wR5, wR8
    .inst   0xEE452188                  @ WADDH wR2, wR5, wR8
    .inst   0xEE4431A6                  @ WSUBH wR3, wR4, wR6
    .inst   0xEE40014A                  @ WSRAHG wR0, wR0, wCGR2
    .inst   0xEE41114A                  @ WSRAHG wR1, wR1, wCGR2
    .inst   0xEE42214A                  @ WSRAHG wR2, wR2, wCGR2
    .inst   0xEE43314A                  @ WSRAHG wR3, wR3, wCGR2
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    stcl    p1, c0, [r0, #0]
    stcl    p1, c1, [r0, #16]
    stcl    p1, c2, [r0, #32]
    stcl    p1, c3, [r0, #48]
    ldcl    p1, c0, [r0, #64]
    ldcl    p1, c1, [r0, #80]
    ldcl    p1, c2, [r0, #96]
    ldcl    p1, c3, [r0, #112]
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    .inst   0xEE404182                  @ WADDH wR4, wR0, wR2
    .inst   0xEE4051A2                  @ WSUBH wR5, wR0, wR2
    .inst   0xEE24410C                  @ WMULSL wR4, wR4, wR12
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE25510C                  @ WMULSL wR5, wR5, wR12
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE21610D                  @ WMULSL wR6, wR1, wR13
    .inst   0xEE23710E                  @ WMULSL wR7, wR3, wR14
    .inst   0xEE23810D                  @ WMULSL wR8, wR3, wR13
    .inst   0xEE21910E                  @ WMULSL wR9, wR1, wR14
    .inst   0xEE466187                  @ WADDH wR6, wR6, wR7
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE440186                  @ WADDH wR0, wR4, wR6
    .inst   0xEE4511A8                  @ WSUBH wR1, wR5, wR8
    .inst   0xEE452188                  @ WADDH wR2, wR5, wR8
    .inst   0xEE4431A6                  @ WSUBH wR3, wR4, wR6
    .inst   0xEE40014A                  @ WSRAHG wR0, wR0, wCGR2
    .inst   0xEE41114A                  @ WSRAHG wR1, wR1, wCGR2
    .inst   0xEE42214A                  @ WSRAHG wR2, wR2, wCGR2
    .inst   0xEE43314A                  @ WSRAHG wR3, wR3, wCGR2
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    stcl    p1, c0, [r0, #64]
    stcl    p1, c1, [r0, #80]
    stcl    p1, c2, [r0, #96]
    stcl    p1, c3, [r0, #112]
    mov     r3, #7
    .inst   0xEE4C3050                  @ TBCSTH wR12, r3
    mov     r3, #3
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #6
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #32
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #6
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #2
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    mov     r3, #1
    mcr     p1, #0, r3, c11, c0, #0      @ wCGR3
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c4, [r0, #64]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c6, [r0, #96]
    .inst   0xEE408184                  @ WADDH wR8, wR0, wR4
    .inst   0xEE4041A4                  @ WSUBH wR4, wR0, wR4
    .inst   0xEE28810E                  @ WMULSL wR8, wR8, wR14
    .inst   0xEE24410E                  @ WMULSL wR4, wR4, wR14
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE48818F                  @ WADDH wR8, wR8, wR15
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE52A148                  @ WSLLHG wR10, wR2, wCGR0
    .inst   0xEE26B10D                  @ WMULSL wR11, wR6, wR13
    .inst   0xEE22910D                  @ WMULSL wR9, wR2, wR13
    .inst   0xEE566148                  @ WSLLHG wR6, wR6, wCGR0
    .inst   0xEE4AA18B                  @ WADDH wR10, wR10, wR11
    .inst   0xEE4991A6                  @ WSUBH wR9, wR9, wR6
    .inst   0xEE48018A                  @ WADDH wR0, wR8, wR10
    .inst   0xEE4821AA                  @ WSUBH wR2, wR8, wR10
    .inst   0xEE446189                  @ WADDH wR6, wR4, wR9
    .inst   0xEE4441A9                  @ WSUBH wR4, wR4, wR9
    ldcl    p1, c5, [r0, #80]
    ldcl    p1, c7, [r0, #112]
    .inst   0xEE438185                  @ WADDH wR8, wR3, wR5
    .inst   0xEE23910C                  @ WMULSL wR9, wR3, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE51A148                  @ WSLLHG wR10, wR1, wCGR0
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE55914A                  @ WSLLHG wR9, wR5, wCGR2
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE47A187                  @ WADDH wR10, wR7, wR7
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE4091A8                  @ WSUBH wR9, wR0, wR8
    .inst   0xEE400188                  @ WADDH wR0, wR0, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    stcl    p1, c0, [r0, #0]
    stcl    p1, c9, [r0, #112]
    .inst   0xEE4181A7                  @ WSUBH wR8, wR1, wR7
    .inst   0xEE21910C                  @ WMULSL wR9, wR1, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE43A183                  @ WADDH wR10, wR3, wR3
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE559148                  @ WSLLHG wR9, wR5, wCGR0
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE57A14A                  @ WSLLHG wR10, wR7, wCGR2
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4691A8                  @ WSUBH wR9, wR6, wR8
    .inst   0xEE466188                  @ WADDH wR6, wR6, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE466149                  @ WSRAHG wR6, wR6, wCGR1
    stcl    p1, c6, [r0, #16]
    stcl    p1, c9, [r0, #96]
    .inst   0xEE418187                  @ WADDH wR8, wR1, wR7
    .inst   0xEE27910C                  @ WMULSL wR9, wR7, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE51A14A                  @ WSLLHG wR10, wR1, wCGR2
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE539148                  @ WSLLHG wR9, wR3, wCGR0
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE45A185                  @ WADDH wR10, wR5, wR5
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE4491A8                  @ WSUBH wR9, wR4, wR8
    .inst   0xEE444188                  @ WADDH wR4, wR4, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE444149                  @ WSRAHG wR4, wR4, wCGR1
    stcl    p1, c4, [r0, #32]
    stcl    p1, c9, [r0, #80]
    .inst   0xEE4581A3                  @ WSUBH wR8, wR5, wR3
    .inst   0xEE25910C                  @ WMULSL wR9, wR5, wR12
    .inst   0xEE48814B                  @ WSRAHG wR8, wR8, wCGR3
    .inst   0xEE41A181                  @ WADDH wR10, wR1, wR1
    .inst   0xEE488189                  @ WADDH wR8, wR8, wR9
    .inst   0xEE53914A                  @ WSLLHG wR9, wR3, wCGR2
    .inst   0xEE48818A                  @ WADDH wR8, wR8, wR10
    .inst   0xEE57A148                  @ WSLLHG wR10, wR7, wCGR0
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE4881AA                  @ WSUBH wR8, wR8, wR10
    .inst   0xEE4291A8                  @ WSUBH wR9, wR2, wR8
    .inst   0xEE422188                  @ WADDH wR2, wR2, wR8
    .inst   0xEE499149                  @ WSRAHG wR9, wR9, wCGR1
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    stcl    p1, c2, [r0, #48]
    stcl    p1, c9, [r0, #64]
    bx      lr
    @ rp_wmmx_inverse_small: four by four
    .global rp_wmmx_inverse_small
    .type   rp_wmmx_inverse_small, %function
rp_wmmx_inverse_small:
    mov     r3, #17
    .inst   0xEE4C3050                  @ TBCSTH wR12, r3
    mov     r3, #22
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #10
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #4
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c10, c0, #0      @ wCGR2
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    .inst   0xEE404182                  @ WADDH wR4, wR0, wR2
    .inst   0xEE4051A2                  @ WSUBH wR5, wR0, wR2
    .inst   0xEE24410C                  @ WMULSL wR4, wR4, wR12
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE25510C                  @ WMULSL wR5, wR5, wR12
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE21610D                  @ WMULSL wR6, wR1, wR13
    .inst   0xEE23710E                  @ WMULSL wR7, wR3, wR14
    .inst   0xEE23810D                  @ WMULSL wR8, wR3, wR13
    .inst   0xEE21910E                  @ WMULSL wR9, wR1, wR14
    .inst   0xEE466187                  @ WADDH wR6, wR6, wR7
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE440186                  @ WADDH wR0, wR4, wR6
    .inst   0xEE4511A8                  @ WSUBH wR1, wR5, wR8
    .inst   0xEE452188                  @ WADDH wR2, wR5, wR8
    .inst   0xEE4431A6                  @ WSUBH wR3, wR4, wR6
    .inst   0xEE40014A                  @ WSRAHG wR0, wR0, wCGR2
    .inst   0xEE41114A                  @ WSRAHG wR1, wR1, wCGR2
    .inst   0xEE42214A                  @ WSRAHG wR2, wR2, wCGR2
    .inst   0xEE43314A                  @ WSRAHG wR3, wR3, wCGR2
    .inst   0xEE5080E1                  @ WUNPCKILH wR8, wR0, wR1
    .inst   0xEE5090C1                  @ WUNPCKIHH wR9, wR0, wR1
    .inst   0xEE52A0E3                  @ WUNPCKILH wR10, wR2, wR3
    .inst   0xEE52B0C3                  @ WUNPCKIHH wR11, wR2, wR3
    .inst   0xEE9800EA                  @ WUNPCKILW wR0, wR8, wR10
    .inst   0xEE9810CA                  @ WUNPCKIHW wR1, wR8, wR10
    .inst   0xEE9920EB                  @ WUNPCKILW wR2, wR9, wR11
    .inst   0xEE9930CB                  @ WUNPCKIHW wR3, wR9, wR11
    stcl    p1, c0, [r0, #0]
    stcl    p1, c1, [r0, #16]
    stcl    p1, c2, [r0, #32]
    stcl    p1, c3, [r0, #48]
    mov     r3, #11
    .inst   0xEE4D3050                  @ TBCSTH wR13, r3
    mov     r3, #5
    .inst   0xEE4E3050                  @ TBCSTH wR14, r3
    mov     r3, #32
    .inst   0xEE4F3050                  @ TBCSTH wR15, r3
    mov     r3, #3
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0
    mov     r3, #6
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1
    mov     r3, #1
    mcr     p1, #0, r3, c11, c0, #0      @ wCGR3
    ldcl    p1, c0, [r0, #0]
    ldcl    p1, c1, [r0, #16]
    ldcl    p1, c2, [r0, #32]
    ldcl    p1, c3, [r0, #48]
    .inst   0xEE404182                  @ WADDH wR4, wR0, wR2
    .inst   0xEE4051A2                  @ WSUBH wR5, wR0, wR2
    .inst   0xEE44A14B                  @ WSRAHG wR10, wR4, wCGR3
    .inst   0xEE544148                  @ WSLLHG wR4, wR4, wCGR0
    .inst   0xEE44418A                  @ WADDH wR4, wR4, wR10
    .inst   0xEE44418F                  @ WADDH wR4, wR4, wR15
    .inst   0xEE45A14B                  @ WSRAHG wR10, wR5, wCGR3
    .inst   0xEE555148                  @ WSLLHG wR5, wR5, wCGR0
    .inst   0xEE45518A                  @ WADDH wR5, wR5, wR10
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE21610D                  @ WMULSL wR6, wR1, wR13
    .inst   0xEE23710E                  @ WMULSL wR7, wR3, wR14
    .inst   0xEE23810D                  @ WMULSL wR8, wR3, wR13
    .inst   0xEE21910E                  @ WMULSL wR9, wR1, wR14
    .inst   0xEE466187                  @ WADDH wR6, wR6, wR7
    .inst   0xEE4881A9                  @ WSUBH wR8, wR8, wR9
    .inst   0xEE440186                  @ WADDH wR0, wR4, wR6
    .inst   0xEE4511A8                  @ WSUBH wR1, wR5, wR8
    .inst   0xEE452188                  @ WADDH wR2, wR5, wR8
    .inst   0xEE4431A6                  @ WSUBH wR3, wR4, wR6
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    stcl    p1, c0, [r0, #0]
    .inst   0xEE411149                  @ WSRAHG wR1, wR1, wCGR1
    stcl    p1, c1, [r0, #16]
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    stcl    p1, c2, [r0, #32]
    .inst   0xEE433149                  @ WSRAHG wR3, wR3, wCGR1
    stcl    p1, c3, [r0, #48]
    bx      lr
    "#
);
