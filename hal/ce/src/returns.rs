//! How assembly from the 26-bit ARMs returns off the stack, read from its code.

/// Of `ldm rn{!}, {.., pc}^`: `rn`, how far from it the first word lies, and
/// what is added to it after.
pub const fn pops(code: u32) -> Option<(u32, u32, u32)> {
    let rn = code >> 16 & 15;
    if code & 0x0E50_8000 != 0x0850_8000 || code >> 28 == 15 || rn == 15 {
        return None;
    }
    let (before, up, back) = (code >> 24 & 1, code >> 23 & 1 != 0, code >> 21 & 1);
    let long = 4 * (code & 0xFFFF).count_ones();
    let first = if up {
        4 * before
    } else {
        (4 * (1 - before)).wrapping_sub(long)
    };
    let by = if up { long } else { long.wrapping_neg() };
    Some((rn, first, by * back))
}

#[cfg(test)]
mod tests {
    use super::pops;

    #[test]
    fn the_old_return_off_the_stack_is_read_right() {
        // ldm sp!, {r4, r5, r6, pc}^
        assert_eq!(pops(0xE8FD_8070), Some((13, 0, 16)));
        // ldmdb r11, {r4, r11, sp, pc}^
        assert_eq!(pops(0xE95B_A810), Some((11, 16u32.wrapping_neg(), 0)));
        // the same without ^, one without pc, a store
        for plain in [0xE8BD_8070, 0xE8FD_0070, 0xE8ED_8070] {
            assert_eq!(pops(plain), None);
        }
    }
}
