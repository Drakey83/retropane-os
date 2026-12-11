//! The ARM run-time ABI's unaligned load and store helpers
//! (`__aeabi_uread4`, `__aeabi_uread8`, `__aeabi_uwrite4`,
//! `__aeabi_uwrite8`), which LLVM calls at opt-level "z" on ARMv5 for a
//! word it can't prove aligned, and which Rust's `compiler_builtins` doesn't
//! give this target: so "z" didn't link (R685, 2026-12-11), and every
//! size-built crate stayed at "s". Rule 0: the C library's are a loop or a
//! call through memcpy; ours are straight-line byte loads and stores (the
//! XScale has no unaligned word access), four instructions a word each way,
//! no branch, only the scratch registers the ABI lets a helper use (r0-r3,
//! r12). Byte for byte what `read_unaligned` and `write_unaligned` do
//! (little-endian, the lowest address the lowest byte); checked by the
//! emulator walks of the images built at "z", whose parsers read through
//! them.

core::arch::global_asm!(
    r#"
    .arm
    .section .text.rp_unaligned,"ax",%progbits

    .global __aeabi_uread4
    .type __aeabi_uread4, %function
    .p2align 2
__aeabi_uread4:
    ldrb    r1, [r0]
    ldrb    r2, [r0, #1]
    ldrb    r3, [r0, #2]
    ldrb    r12, [r0, #3]
    orr     r0, r1, r2, lsl #8
    orr     r0, r0, r3, lsl #16
    orr     r0, r0, r12, lsl #24
    bx      lr
    .size __aeabi_uread4, . - __aeabi_uread4

    .global __aeabi_uwrite4
    .type __aeabi_uwrite4, %function
    .p2align 2
__aeabi_uwrite4:
    strb    r0, [r1]
    mov     r2, r0, lsr #8
    strb    r2, [r1, #1]
    mov     r2, r0, lsr #16
    strb    r2, [r1, #2]
    mov     r2, r0, lsr #24
    strb    r2, [r1, #3]
    bx      lr
    .size __aeabi_uwrite4, . - __aeabi_uwrite4

    .global __aeabi_uread8
    .type __aeabi_uread8, %function
    .p2align 2
__aeabi_uread8:
    mov     r12, r0
    ldrb    r0, [r12]
    ldrb    r2, [r12, #1]
    orr     r0, r0, r2, lsl #8
    ldrb    r2, [r12, #2]
    orr     r0, r0, r2, lsl #16
    ldrb    r2, [r12, #3]
    orr     r0, r0, r2, lsl #24
    ldrb    r1, [r12, #4]
    ldrb    r2, [r12, #5]
    orr     r1, r1, r2, lsl #8
    ldrb    r2, [r12, #6]
    orr     r1, r1, r2, lsl #16
    ldrb    r2, [r12, #7]
    orr     r1, r1, r2, lsl #24
    bx      lr
    .size __aeabi_uread8, . - __aeabi_uread8

    .global __aeabi_uwrite8
    .type __aeabi_uwrite8, %function
    .p2align 2
__aeabi_uwrite8:
    strb    r0, [r2]
    mov     r3, r0, lsr #8
    strb    r3, [r2, #1]
    mov     r3, r0, lsr #16
    strb    r3, [r2, #2]
    mov     r3, r0, lsr #24
    strb    r3, [r2, #3]
    strb    r1, [r2, #4]
    mov     r3, r1, lsr #8
    strb    r3, [r2, #5]
    mov     r3, r1, lsr #16
    strb    r3, [r2, #6]
    mov     r3, r1, lsr #24
    strb    r3, [r2, #7]
    bx      lr
    .size __aeabi_uwrite8, . - __aeabi_uwrite8
"#
);
