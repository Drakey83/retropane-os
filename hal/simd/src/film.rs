//! A film's blocks by the media unit: moved between pixels, meant, laid
//! where they go (ADR-0042 amendment B6).
//!
//! The textbook way multiplies and clamps a pixel at a time; the plain code
//! of ours two at a time in one register, into a block that is then copied.
//! Here eight pixels go through each step and straight into the picture.
//! Sums that pass 32,767 (the taps both ways) are carried 16,384 lower and
//! put right after the last shift, so nothing needs 32 bits. Each routine
//! also asks for the row after next, read and written, before it is needed.
//!
//! Nothing here is done unless the unit is in use ([`crate::unit`]), the
//! picture starts on a multiple of eight and every byte the unit reads or
//! writes, whole eights of them, is inside the slices: `false` otherwise,
//! with nothing touched, and the caller's plain code does the block.

use crate::{Differences, block::inverse, edge::edge};

/// The picture a block is moved from: its pixels, the block's first and the
/// step between rows.
#[derive(Clone, Copy)]
pub struct From<'a> {
    /// The pixels.
    pub pixels: &'a [u8],
    /// The block's first pixel, whole pixels moved by.
    pub at: usize,
    /// From a row to the next.
    pub step: usize,
}

/// Where a block goes: the first of its pixels and the step between rows.
pub struct To<'a> {
    /// The pixels.
    pub pixels: &'a mut [u8],
    /// The block's first pixel.
    pub at: usize,
    /// From a row to the next.
    pub step: usize,
    /// Meant with what is there, not laid over it.
    pub mean: bool,
}

/// How a block lies between pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Between {
    /// On them.
    On,
    /// Windows Media's four taps, each way in quarters.
    Taps {
        /// Across and down, 0 to 3.
        at: (usize, usize),
        /// The picture rounds its halves down.
        down: bool,
    },
    /// The mean of the four around, by place: 0 to 3 quarters.
    Mean {
        /// Across and down.
        at: (usize, usize),
        /// Added before the last four bits go.
        round: u32,
    },
}

/// Lays the `n` x `n` block (8 or 16) `from` at `how` into `to`; whether it
/// did.
#[must_use]
pub fn lay(from: From<'_>, how: Between, n: usize, to: &mut To<'_>) -> bool {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    {
        crate::unit() && unit::lay(from, how, n, to)
    }
    #[cfg(not(all(target_arch = "arm", target_os = "none")))]
    {
        let _ = (from, how, n, to);
        false
    }
}

/// The sum of a made-up picture's blocks at every place between pixels, laid
/// by the unit with an edge smoothed after each, and of as many transforms ([`RIGHT`] if it does them right); `None` where it can't.
#[must_use]
#[inline(never)]
pub fn sum() -> Option<u32> {
    #[repr(align(8))]
    struct Picture([u8; 24 * 24]);
    let from = Picture(core::array::from_fn(|k| match k * 7 % 11 {
        0..4 => 0,
        4..8 => 255,
        _ => (k * 29) as u8,
    }));
    let mut to = Picture([0; 24 * 24]);
    let mut sum = 0x811C_9DC5u32;
    for k in 0..64 {
        let (at, down) = ((k & 3, k >> 2 & 3), k & 16 != 0);
        let how = match (at, k & 32 != 0) {
            ((0, 0), _) => Between::On,
            (at, false) => Between::Taps { at, down },
            (at, true) => Between::Mean {
                at,
                round: 8 - u32::from(down),
            },
        };
        let block = From {
            pixels: &from.0,
            at: 24 + 1 + k % 5,
            step: 24,
        };
        let to = &mut To {
            pixels: &mut to.0,
            at: 0,
            step: 24,
            mean: k % 3 == 0,
        };
        if !lay(block, how, 8, to) {
            return None;
        }
        // (then an edge of it smoothed, each way in turn)
        if !edge(to.pixels, 24 * 4 + 4, 24, k & 1 == 0, k as u8) {
            return None;
        }
        let mut waves = Differences(core::array::from_fn(|n| match (n + k) % 9 {
            0 => (n as i16 - 20) * 5,
            _ => 0,
        }));
        let (corner, wide, tall) = [(0, 8, 8), (32, 8, 4), (4, 4, 8), (36, 4, 4)][k & 3];
        if !inverse(&mut waves.0, corner, wide, tall) {
            return None;
        }
        let bytes = to.pixels.iter().map(|&p| u32::from(p));
        for p in bytes.chain(waves.0.iter().map(|&v| v as u32)) {
            sum = (sum ^ p).wrapping_mul(0x0100_0193);
        }
    }
    Some(sum)
}

/// [`sum`]'s where every routine was held against the format's own sums, a
/// pixel at a time (2026-12-31).
pub const RIGHT: u32 = 0x2510_5433;

#[cfg(all(target_arch = "arm", target_os = "none"))]
mod unit {
    use core::mem::MaybeUninit;

    use super::{Between, From, To};

    /// The taps, in quarters of a pixel: they add up to 64, a half's to 16.
    const TAPS: [[i32; 4]; 4] = [
        [0, 64, 0, 0],
        [-4, 53, 18, -3],
        [-1, 9, 9, -1],
        [-3, 18, 53, -4],
    ];

    /// What the assembly is told, in its order.
    #[repr(C)]
    struct Job {
        from: *const u8,
        from_step: usize,
        to: *mut u8,
        to_step: usize,
        rows: usize,
        /// Bits dropped at the end of the step.
        by: u32,
        /// The four weights, and what is added before `by`; what after.
        w: [u32; 6],
    }

    /// The same in both halves of a word.
    const fn both(v: i32) -> u32 {
        (v as u32 & 0xFFFF) * 0x1_0001
    }

    /// Room on the stack, on a multiple of eight. (Never cleared: 256 bytes a
    /// block cost more memory writes than the picture itself.)
    #[repr(C, align(8))]
    struct Block<const N: usize>([u8; N]);

    /// Bytes a row of half words: three eights of pixels.
    const HALVES: usize = 48;

    pub fn lay(from: From<'_>, how: Between, n: usize, to: &mut To<'_>) -> bool {
        let (base, out) = (from.pixels.as_ptr(), to.pixels.as_mut_ptr());
        if !matches!(n, 8 | 16)
            || base as usize % 8 != 0
            || (out as usize + to.at) % 8 != 0
            || to.step % 8 != 0
            || from.step % 8 != 0
            || !fits(to.at, to.step, n, n, to.pixels.len())
        {
            return false;
        }
        // The first pixel read, the rows, and the bytes of each that the
        // unit reads from the multiple of eight before it.
        let (fx, fy) = match how {
            Between::On => (0, 0),
            Between::Taps { at, .. } | Between::Mean { at, .. } => at,
        };
        if fx > 3 || fy > 3 {
            return false;
        }
        let taps = matches!(how, Between::Taps { .. });
        let (left, above) = (usize::from(taps && fx != 0), usize::from(taps && fy != 0));
        let Some(first) = from.at.checked_sub(left + above * from.step) else {
            return false;
        };
        let more = match how {
            Between::On => 0,
            Between::Taps { .. } => 3 * above,
            Between::Mean { .. } => 1,
        };
        // (the widest: the last eight's 24 bytes, 16 past their first)
        if !fits(first & !7, from.step, n + more, n + 16, from.pixels.len()) {
            return false;
        }
        let mut block = MaybeUninit::<Block<256>>::uninit();
        let (lay_at, lay_step) = if to.mean {
            (block.as_mut_ptr().cast::<u8>(), n)
        } else {
            // SAFETY: inside `to.pixels` (checked).
            (unsafe { out.add(to.at) }, to.step)
        };
        // SAFETY: inside `from.pixels` (checked).
        let src = unsafe { base.add(first) };
        let job = |x: usize, by: u32, w: [u32; 6]| Job {
            from: src.wrapping_add(x),
            from_step: from.step,
            to: lay_at.wrapping_add(x),
            to_step: lay_step,
            rows: n,
            by,
            w,
        };
        let weights = |f: usize, round: i32, after: i32| {
            let [a, b, c, d] = TAPS[f].map(both);
            [a, b, c, d, both(round), both(after)]
        };
        let bits = |f: usize| if f == 2 { 4 } else { 6 };
        // SAFETY: each routine reads `rows` rows (3 or 1 more for those that
        // go down) of 16 or 24 bytes from the multiple of eight at or before
        // its first pixel, all inside `from.pixels` ([`fits`]: the last
        // column's 24 are the widest), or of `half`, whose rows hold 48;
        // writes `rows` rows of eight, on multiples of eight, in the block's
        // place or in `block`; and uses only the unit's registers and the
        // stack.
        unsafe {
            match how {
                Between::On => {
                    for x in (0..n).step_by(8) {
                        rp_wmmx_move(&job(x, 0, [0; 6]));
                    }
                }
                Between::Mean {
                    at: (fx, fy),
                    round,
                } => {
                    let w = [4 - fx, fx, 4 - fy, fy, round as usize, 0].map(|v| both(v as i32));
                    for x in (0..n).step_by(8) {
                        rp_wmmx_between(&job(x, 4, w));
                    }
                }
                Between::Taps { at: (0, 0), .. } => return false,
                Between::Taps { at: (fx, 0), down } => {
                    let by = bits(fx);
                    let w = weights(fx, (1 << (by - 1)) - i32::from(down), 0);
                    for x in (0..n).step_by(8) {
                        rp_wmmx_across(&job(x, by, w));
                    }
                }
                Between::Taps { at: (0, fy), down } => {
                    let by = bits(fy);
                    let w = weights(fy, (1 << (by - 1)) - 1 + i32::from(down), 0);
                    for x in (0..n).step_by(8) {
                        rp_wmmx_down(&job(x, by, w));
                    }
                }
                Between::Taps { at: (fx, fy), down } => {
                    let some = |f: usize| if f == 2 { 1 } else { 5 };
                    let by = (some(fx) + some(fy)) >> 1;
                    // 16,384 less in the second step's sum: its taps add up
                    // to 16 or 64.
                    let less = if fx == 2 { 1024 } else { 256 };
                    let round = (1 << (by - 1)) - 1 + i32::from(down) - (less << by);
                    let mut half = MaybeUninit::<Block<{ 16 * HALVES }>>::uninit();
                    let half = half.as_mut_ptr().cast::<u8>();
                    let w = weights(fy, round, 0);
                    for x in (0..n + 3).step_by(8) {
                        rp_wmmx_down_half(&Job {
                            to: half.add(2 * x),
                            to_step: HALVES,
                            ..job(x, by, w)
                        });
                    }
                    let w = weights(fx, 64 - i32::from(down), 128);
                    for x in (0..n).step_by(8) {
                        rp_wmmx_across_half(&Job {
                            from: half.add(2 * x),
                            from_step: HALVES,
                            ..job(x, 7, w)
                        });
                    }
                }
            }
            if to.mean {
                for x in (0..n).step_by(8) {
                    rp_wmmx_mean(&Job {
                        from: lay_at.add(x),
                        from_step: n,
                        to: out.add(to.at + x),
                        to_step: to.step,
                        rows: n,
                        by: 0,
                        w: [0; 6],
                    });
                }
            }
        }
        true
    }

    /// Whether `rows` rows of `wide` bytes from `at`, `step` apart, end
    /// inside `len`.
    fn fits(at: usize, step: usize, rows: usize, wide: usize, len: usize) -> bool {
        step.checked_mul(rows - 1)
            .and_then(|n| n.checked_add(at)?.checked_add(wide))
            .is_some_and(|end| end <= len)
    }

    unsafe extern "C" {
        fn rp_wmmx_down(job: *const Job);
        fn rp_wmmx_down_half(job: *const Job);
        fn rp_wmmx_across(job: *const Job);
        fn rp_wmmx_across_half(job: *const Job);
        fn rp_wmmx_between(job: *const Job);
        fn rp_wmmx_mean(job: *const Job);
        fn rp_wmmx_move(job: *const Job);
    }

    core::arch::global_asm!(
        r#"
    .section .text.rp_wmmx_film, "ax"
    .arm
    @ rp_wmmx_down(job): eight pixels a row of the taps down
    .global rp_wmmx_down
    .type   rp_wmmx_down, %function
rp_wmmx_down:
    stmfd   sp!, {{r4-r8, lr}}
    ldmia   r0!, {{r4-r8}}               @ from, its step, to, its step, rows
    and     r3, r4, #7
    bic     r4, r4, #7
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0 = where in its eight bytes
    ldr     r3, [r0], #4
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1 = bits dropped
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c8
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c9
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c10
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c11
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c12
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE800021                  @ WALIGNR0 wR0, wR0, wR1
    .inst   0xEE0010C0                  @ WUNPCKEHUB wR1, wR0
    .inst   0xEE0000E0                  @ WUNPCKELUB wR0, wR0
    ldcl    p1, c2, [r4]
    ldcl    p1, c3, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE822023                  @ WALIGNR0 wR2, wR2, wR3
    .inst   0xEE0230C0                  @ WUNPCKEHUB wR3, wR2
    .inst   0xEE0220E0                  @ WUNPCKELUB wR2, wR2
    ldcl    p1, c4, [r4]
    ldcl    p1, c5, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE844025                  @ WALIGNR0 wR4, wR4, wR5
    .inst   0xEE0450C0                  @ WUNPCKEHUB wR5, wR4
    .inst   0xEE0440E0                  @ WUNPCKELUB wR4, wR4
1:
    ldcl    p1, c6, [r4]
    ldcl    p1, c7, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE866027                  @ WALIGNR0 wR6, wR6, wR7
    .inst   0xEE0670C0                  @ WUNPCKEHUB wR7, wR6
    .inst   0xEE0660E0                  @ WUNPCKELUB wR6, wR6
    .inst   0xEE200108                  @ WMULSL wR0, wR0, wR8
    .inst   0xEE211108                  @ WMULSL wR1, wR1, wR8
    .inst   0xEE22E109                  @ WMULSL wR14, wR2, wR9
    .inst   0xEE23F109                  @ WMULSL wR15, wR3, wR9
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE24E10A                  @ WMULSL wR14, wR4, wR10
    .inst   0xEE25F10A                  @ WMULSL wR15, wR5, wR10
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE26E10B                  @ WMULSL wR14, wR6, wR11
    .inst   0xEE27F10B                  @ WMULSL wR15, wR7, wR11
    .inst   0xEE40018C                  @ WADDH wR0, wR0, wR12
    .inst   0xEE41118C                  @ WADDH wR1, wR1, wR12
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    .inst   0xEE411149                  @ WSRAHG wR1, wR1, wCGR1
    .inst   0xEE500081                  @ WPACKHUS wR0, wR0, wR1
    stcl    p1, c0, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE800021                  @ WALIGNR0 wR0, wR0, wR1
    .inst   0xEE0010C0                  @ WUNPCKEHUB wR1, wR0
    .inst   0xEE0000E0                  @ WUNPCKELUB wR0, wR0
    .inst   0xEE222108                  @ WMULSL wR2, wR2, wR8
    .inst   0xEE233108                  @ WMULSL wR3, wR3, wR8
    .inst   0xEE24E109                  @ WMULSL wR14, wR4, wR9
    .inst   0xEE25F109                  @ WMULSL wR15, wR5, wR9
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE26E10A                  @ WMULSL wR14, wR6, wR10
    .inst   0xEE27F10A                  @ WMULSL wR15, wR7, wR10
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE20E10B                  @ WMULSL wR14, wR0, wR11
    .inst   0xEE21F10B                  @ WMULSL wR15, wR1, wR11
    .inst   0xEE42218C                  @ WADDH wR2, wR2, wR12
    .inst   0xEE43318C                  @ WADDH wR3, wR3, wR12
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    .inst   0xEE433149                  @ WSRAHG wR3, wR3, wCGR1
    .inst   0xEE522083                  @ WPACKHUS wR2, wR2, wR3
    stcl    p1, c2, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    ldcl    p1, c2, [r4]
    ldcl    p1, c3, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE822023                  @ WALIGNR0 wR2, wR2, wR3
    .inst   0xEE0230C0                  @ WUNPCKEHUB wR3, wR2
    .inst   0xEE0220E0                  @ WUNPCKELUB wR2, wR2
    .inst   0xEE244108                  @ WMULSL wR4, wR4, wR8
    .inst   0xEE255108                  @ WMULSL wR5, wR5, wR8
    .inst   0xEE26E109                  @ WMULSL wR14, wR6, wR9
    .inst   0xEE27F109                  @ WMULSL wR15, wR7, wR9
    .inst   0xEE44418E                  @ WADDH wR4, wR4, wR14
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE20E10A                  @ WMULSL wR14, wR0, wR10
    .inst   0xEE21F10A                  @ WMULSL wR15, wR1, wR10
    .inst   0xEE44418E                  @ WADDH wR4, wR4, wR14
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE22E10B                  @ WMULSL wR14, wR2, wR11
    .inst   0xEE23F10B                  @ WMULSL wR15, wR3, wR11
    .inst   0xEE44418C                  @ WADDH wR4, wR4, wR12
    .inst   0xEE45518C                  @ WADDH wR5, wR5, wR12
    .inst   0xEE44418E                  @ WADDH wR4, wR4, wR14
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE444149                  @ WSRAHG wR4, wR4, wCGR1
    .inst   0xEE455149                  @ WSRAHG wR5, wR5, wCGR1
    .inst   0xEE544085                  @ WPACKHUS wR4, wR4, wR5
    stcl    p1, c4, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    ldcl    p1, c4, [r4]
    ldcl    p1, c5, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE844025                  @ WALIGNR0 wR4, wR4, wR5
    .inst   0xEE0450C0                  @ WUNPCKEHUB wR5, wR4
    .inst   0xEE0440E0                  @ WUNPCKELUB wR4, wR4
    .inst   0xEE266108                  @ WMULSL wR6, wR6, wR8
    .inst   0xEE277108                  @ WMULSL wR7, wR7, wR8
    .inst   0xEE20E109                  @ WMULSL wR14, wR0, wR9
    .inst   0xEE21F109                  @ WMULSL wR15, wR1, wR9
    .inst   0xEE46618E                  @ WADDH wR6, wR6, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE22E10A                  @ WMULSL wR14, wR2, wR10
    .inst   0xEE23F10A                  @ WMULSL wR15, wR3, wR10
    .inst   0xEE46618E                  @ WADDH wR6, wR6, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE24E10B                  @ WMULSL wR14, wR4, wR11
    .inst   0xEE25F10B                  @ WMULSL wR15, wR5, wR11
    .inst   0xEE46618C                  @ WADDH wR6, wR6, wR12
    .inst   0xEE47718C                  @ WADDH wR7, wR7, wR12
    .inst   0xEE46618E                  @ WADDH wR6, wR6, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE466149                  @ WSRAHG wR6, wR6, wCGR1
    .inst   0xEE477149                  @ WSRAHG wR7, wR7, wCGR1
    .inst   0xEE566087                  @ WPACKHUS wR6, wR6, wR7
    stcl    p1, c6, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    subs    r8, r8, #4
    bne     1b
    ldmfd   sp!, {{r4-r8, pc}}
    @ rp_wmmx_down_half(job): the same, left as half words
    .global rp_wmmx_down_half
    .type   rp_wmmx_down_half, %function
rp_wmmx_down_half:
    stmfd   sp!, {{r4-r8, lr}}
    ldmia   r0!, {{r4-r8}}               @ from, its step, to, its step, rows
    and     r3, r4, #7
    bic     r4, r4, #7
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0 = where in its eight bytes
    ldr     r3, [r0], #4
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1 = bits dropped
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c8
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c9
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c10
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c11
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c12
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE800021                  @ WALIGNR0 wR0, wR0, wR1
    .inst   0xEE0010C0                  @ WUNPCKEHUB wR1, wR0
    .inst   0xEE0000E0                  @ WUNPCKELUB wR0, wR0
    ldcl    p1, c2, [r4]
    ldcl    p1, c3, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE822023                  @ WALIGNR0 wR2, wR2, wR3
    .inst   0xEE0230C0                  @ WUNPCKEHUB wR3, wR2
    .inst   0xEE0220E0                  @ WUNPCKELUB wR2, wR2
    ldcl    p1, c4, [r4]
    ldcl    p1, c5, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE844025                  @ WALIGNR0 wR4, wR4, wR5
    .inst   0xEE0450C0                  @ WUNPCKEHUB wR5, wR4
    .inst   0xEE0440E0                  @ WUNPCKELUB wR4, wR4
1:
    ldcl    p1, c6, [r4]
    ldcl    p1, c7, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE866027                  @ WALIGNR0 wR6, wR6, wR7
    .inst   0xEE0670C0                  @ WUNPCKEHUB wR7, wR6
    .inst   0xEE0660E0                  @ WUNPCKELUB wR6, wR6
    .inst   0xEE200108                  @ WMULSL wR0, wR0, wR8
    .inst   0xEE211108                  @ WMULSL wR1, wR1, wR8
    .inst   0xEE22E109                  @ WMULSL wR14, wR2, wR9
    .inst   0xEE23F109                  @ WMULSL wR15, wR3, wR9
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE24E10A                  @ WMULSL wR14, wR4, wR10
    .inst   0xEE25F10A                  @ WMULSL wR15, wR5, wR10
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE26E10B                  @ WMULSL wR14, wR6, wR11
    .inst   0xEE27F10B                  @ WMULSL wR15, wR7, wR11
    .inst   0xEE40018C                  @ WADDH wR0, wR0, wR12
    .inst   0xEE41118C                  @ WADDH wR1, wR1, wR12
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    .inst   0xEE411149                  @ WSRAHG wR1, wR1, wCGR1
    stcl    p1, c0, [r6]
    stcl    p1, c1, [r6, #8]
    add     r6, r6, r7
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE800021                  @ WALIGNR0 wR0, wR0, wR1
    .inst   0xEE0010C0                  @ WUNPCKEHUB wR1, wR0
    .inst   0xEE0000E0                  @ WUNPCKELUB wR0, wR0
    .inst   0xEE222108                  @ WMULSL wR2, wR2, wR8
    .inst   0xEE233108                  @ WMULSL wR3, wR3, wR8
    .inst   0xEE24E109                  @ WMULSL wR14, wR4, wR9
    .inst   0xEE25F109                  @ WMULSL wR15, wR5, wR9
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE26E10A                  @ WMULSL wR14, wR6, wR10
    .inst   0xEE27F10A                  @ WMULSL wR15, wR7, wR10
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE20E10B                  @ WMULSL wR14, wR0, wR11
    .inst   0xEE21F10B                  @ WMULSL wR15, wR1, wR11
    .inst   0xEE42218C                  @ WADDH wR2, wR2, wR12
    .inst   0xEE43318C                  @ WADDH wR3, wR3, wR12
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    .inst   0xEE433149                  @ WSRAHG wR3, wR3, wCGR1
    stcl    p1, c2, [r6]
    stcl    p1, c3, [r6, #8]
    add     r6, r6, r7
    ldcl    p1, c2, [r4]
    ldcl    p1, c3, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE822023                  @ WALIGNR0 wR2, wR2, wR3
    .inst   0xEE0230C0                  @ WUNPCKEHUB wR3, wR2
    .inst   0xEE0220E0                  @ WUNPCKELUB wR2, wR2
    .inst   0xEE244108                  @ WMULSL wR4, wR4, wR8
    .inst   0xEE255108                  @ WMULSL wR5, wR5, wR8
    .inst   0xEE26E109                  @ WMULSL wR14, wR6, wR9
    .inst   0xEE27F109                  @ WMULSL wR15, wR7, wR9
    .inst   0xEE44418E                  @ WADDH wR4, wR4, wR14
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE20E10A                  @ WMULSL wR14, wR0, wR10
    .inst   0xEE21F10A                  @ WMULSL wR15, wR1, wR10
    .inst   0xEE44418E                  @ WADDH wR4, wR4, wR14
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE22E10B                  @ WMULSL wR14, wR2, wR11
    .inst   0xEE23F10B                  @ WMULSL wR15, wR3, wR11
    .inst   0xEE44418C                  @ WADDH wR4, wR4, wR12
    .inst   0xEE45518C                  @ WADDH wR5, wR5, wR12
    .inst   0xEE44418E                  @ WADDH wR4, wR4, wR14
    .inst   0xEE45518F                  @ WADDH wR5, wR5, wR15
    .inst   0xEE444149                  @ WSRAHG wR4, wR4, wCGR1
    .inst   0xEE455149                  @ WSRAHG wR5, wR5, wCGR1
    stcl    p1, c4, [r6]
    stcl    p1, c5, [r6, #8]
    add     r6, r6, r7
    ldcl    p1, c4, [r4]
    ldcl    p1, c5, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE844025                  @ WALIGNR0 wR4, wR4, wR5
    .inst   0xEE0450C0                  @ WUNPCKEHUB wR5, wR4
    .inst   0xEE0440E0                  @ WUNPCKELUB wR4, wR4
    .inst   0xEE266108                  @ WMULSL wR6, wR6, wR8
    .inst   0xEE277108                  @ WMULSL wR7, wR7, wR8
    .inst   0xEE20E109                  @ WMULSL wR14, wR0, wR9
    .inst   0xEE21F109                  @ WMULSL wR15, wR1, wR9
    .inst   0xEE46618E                  @ WADDH wR6, wR6, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE22E10A                  @ WMULSL wR14, wR2, wR10
    .inst   0xEE23F10A                  @ WMULSL wR15, wR3, wR10
    .inst   0xEE46618E                  @ WADDH wR6, wR6, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE24E10B                  @ WMULSL wR14, wR4, wR11
    .inst   0xEE25F10B                  @ WMULSL wR15, wR5, wR11
    .inst   0xEE46618C                  @ WADDH wR6, wR6, wR12
    .inst   0xEE47718C                  @ WADDH wR7, wR7, wR12
    .inst   0xEE46618E                  @ WADDH wR6, wR6, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE466149                  @ WSRAHG wR6, wR6, wCGR1
    .inst   0xEE477149                  @ WSRAHG wR7, wR7, wCGR1
    stcl    p1, c6, [r6]
    stcl    p1, c7, [r6, #8]
    add     r6, r6, r7
    subs    r8, r8, #4
    bne     1b
    ldmfd   sp!, {{r4-r8, pc}}
    @ rp_wmmx_across(job): eight pixels a row of the taps across
    .global rp_wmmx_across
    .type   rp_wmmx_across, %function
rp_wmmx_across:
    stmfd   sp!, {{r4-r8, lr}}
    ldmia   r0!, {{r4-r8}}               @ from, its step, to, its step, rows
    and     r3, r4, #7
    bic     r4, r4, #7
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0 = where in its eight bytes
    ldr     r3, [r0], #4
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1 = bits dropped
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c8
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c9
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c10
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c11
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c12
1:
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    ldcl    p1, c2, [r4, #16]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE800021                  @ WALIGNR0 wR0, wR0, wR1
    .inst   0xEE811022                  @ WALIGNR0 wR1, wR1, wR2
    .inst   0xEE102021                  @ WALIGNI wR2, wR0, wR1, #1
    .inst   0xEE203021                  @ WALIGNI wR3, wR0, wR1, #2
    .inst   0xEE304021                  @ WALIGNI wR4, wR0, wR1, #3
    .inst   0xEE0070C0                  @ WUNPCKEHUB wR7, wR0
    .inst   0xEE0050E0                  @ WUNPCKELUB wR5, wR0
    .inst   0xEE277108                  @ WMULSL wR7, wR7, wR8
    .inst   0xEE255108                  @ WMULSL wR5, wR5, wR8
    .inst   0xEE02E0E0                  @ WUNPCKELUB wR14, wR2
    .inst   0xEE02F0C0                  @ WUNPCKEHUB wR15, wR2
    .inst   0xEE2EE109                  @ WMULSL wR14, wR14, wR9
    .inst   0xEE2FF109                  @ WMULSL wR15, wR15, wR9
    .inst   0xEE45518E                  @ WADDH wR5, wR5, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE03E0E0                  @ WUNPCKELUB wR14, wR3
    .inst   0xEE03F0C0                  @ WUNPCKEHUB wR15, wR3
    .inst   0xEE2EE10A                  @ WMULSL wR14, wR14, wR10
    .inst   0xEE2FF10A                  @ WMULSL wR15, wR15, wR10
    .inst   0xEE45518E                  @ WADDH wR5, wR5, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE04E0E0                  @ WUNPCKELUB wR14, wR4
    .inst   0xEE04F0C0                  @ WUNPCKEHUB wR15, wR4
    .inst   0xEE2EE10B                  @ WMULSL wR14, wR14, wR11
    .inst   0xEE2FF10B                  @ WMULSL wR15, wR15, wR11
    .inst   0xEE45518E                  @ WADDH wR5, wR5, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE45518C                  @ WADDH wR5, wR5, wR12
    .inst   0xEE47718C                  @ WADDH wR7, wR7, wR12
    .inst   0xEE455149                  @ WSRAHG wR5, wR5, wCGR1
    .inst   0xEE477149                  @ WSRAHG wR7, wR7, wCGR1
    .inst   0xEE555087                  @ WPACKHUS wR5, wR5, wR7
    stcl    p1, c5, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    subs    r8, r8, #1
    bne     1b
    ldmfd   sp!, {{r4-r8, pc}}
    @ rp_wmmx_across_half(job): the same of half words, 128 below what they are
    .global rp_wmmx_across_half
    .type   rp_wmmx_across_half, %function
rp_wmmx_across_half:
    stmfd   sp!, {{r4-r8, lr}}
    ldmia   r0!, {{r4-r8}}               @ from, its step, to, its step, rows
    and     r3, r4, #7
    bic     r4, r4, #7
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0 = where in its eight bytes
    ldr     r3, [r0], #4
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1 = bits dropped
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c8
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c9
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c10
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c11
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c12
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c13
    mov     r3, #4
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0 = 4, wCGR2 = 6: two and three half words
    mov     r3, #6
    mcr     p1, #0, r3, c10, c0, #0
1:
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    ldcl    p1, c2, [r4, #16]
    add     r4, r4, r5
    .inst   0xEE205108                  @ WMULSL wR5, wR0, wR8
    .inst   0xEE217108                  @ WMULSL wR7, wR1, wR8
    .inst   0xEE20E021                  @ WALIGNI wR14, wR0, wR1, #2
    .inst   0xEE21F022                  @ WALIGNI wR15, wR1, wR2, #2
    .inst   0xEE2EE109                  @ WMULSL wR14, wR14, wR9
    .inst   0xEE2FF109                  @ WMULSL wR15, wR15, wR9
    .inst   0xEE45518E                  @ WADDH wR5, wR5, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE80E021                  @ WALIGNR0 wR14, wR0, wR1
    .inst   0xEE81F022                  @ WALIGNR0 wR15, wR1, wR2
    .inst   0xEE2EE10A                  @ WMULSL wR14, wR14, wR10
    .inst   0xEE2FF10A                  @ WMULSL wR15, wR15, wR10
    .inst   0xEE45518E                  @ WADDH wR5, wR5, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEEA0E021                  @ WALIGNR2 wR14, wR0, wR1
    .inst   0xEEA1F022                  @ WALIGNR2 wR15, wR1, wR2
    .inst   0xEE2EE10B                  @ WMULSL wR14, wR14, wR11
    .inst   0xEE2FF10B                  @ WMULSL wR15, wR15, wR11
    .inst   0xEE45518E                  @ WADDH wR5, wR5, wR14
    .inst   0xEE47718F                  @ WADDH wR7, wR7, wR15
    .inst   0xEE45518C                  @ WADDH wR5, wR5, wR12
    .inst   0xEE47718C                  @ WADDH wR7, wR7, wR12
    .inst   0xEE455149                  @ WSRAHG wR5, wR5, wCGR1
    .inst   0xEE477149                  @ WSRAHG wR7, wR7, wCGR1
    .inst   0xEE45518D                  @ WADDH wR5, wR5, wR13
    .inst   0xEE47718D                  @ WADDH wR7, wR7, wR13
    .inst   0xEE555087                  @ WPACKHUS wR5, wR5, wR7
    stcl    p1, c5, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    subs    r8, r8, #1
    bne     1b
    ldmfd   sp!, {{r4-r8, pc}}
    @ rp_wmmx_between(job): eight pixels a row, each the mean by place of its four
    .global rp_wmmx_between
    .type   rp_wmmx_between, %function
rp_wmmx_between:
    stmfd   sp!, {{r4-r8, lr}}
    ldmia   r0!, {{r4-r8}}               @ from, its step, to, its step, rows
    and     r3, r4, #7
    bic     r4, r4, #7
    mcr     p1, #0, r3, c8, c0, #0      @ wCGR0 = where in its eight bytes
    ldr     r3, [r0], #4
    mcr     p1, #0, r3, c9, c0, #0      @ wCGR1 = bits dropped
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c8
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c9
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c10
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c11
    ldr     r3, [r0], #4
    mcrr    p0, #0, r3, r3, c12
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE80E021                  @ WALIGNR0 wR14, wR0, wR1
    .inst   0xEE81F021                  @ WALIGNR0 wR15, wR1, wR1
    .inst   0xEE1EF02F                  @ WALIGNI wR15, wR14, wR15, #1
    .inst   0xEE0E00E0                  @ WUNPCKELUB wR0, wR14
    .inst   0xEE0E10C0                  @ WUNPCKEHUB wR1, wR14
    .inst   0xEE0FE0E0                  @ WUNPCKELUB wR14, wR15
    .inst   0xEE0FF0C0                  @ WUNPCKEHUB wR15, wR15
    .inst   0xEE200108                  @ WMULSL wR0, wR0, wR8
    .inst   0xEE211108                  @ WMULSL wR1, wR1, wR8
    .inst   0xEE2EE109                  @ WMULSL wR14, wR14, wR9
    .inst   0xEE2FF109                  @ WMULSL wR15, wR15, wR9
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
1:
    ldcl    p1, c2, [r4]
    ldcl    p1, c3, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE82E023                  @ WALIGNR0 wR14, wR2, wR3
    .inst   0xEE83F023                  @ WALIGNR0 wR15, wR3, wR3
    .inst   0xEE1EF02F                  @ WALIGNI wR15, wR14, wR15, #1
    .inst   0xEE0E20E0                  @ WUNPCKELUB wR2, wR14
    .inst   0xEE0E30C0                  @ WUNPCKEHUB wR3, wR14
    .inst   0xEE0FE0E0                  @ WUNPCKELUB wR14, wR15
    .inst   0xEE0FF0C0                  @ WUNPCKEHUB wR15, wR15
    .inst   0xEE222108                  @ WMULSL wR2, wR2, wR8
    .inst   0xEE233108                  @ WMULSL wR3, wR3, wR8
    .inst   0xEE2EE109                  @ WMULSL wR14, wR14, wR9
    .inst   0xEE2FF109                  @ WMULSL wR15, wR15, wR9
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE20010A                  @ WMULSL wR0, wR0, wR10
    .inst   0xEE21110A                  @ WMULSL wR1, wR1, wR10
    .inst   0xEE22E10B                  @ WMULSL wR14, wR2, wR11
    .inst   0xEE23F10B                  @ WMULSL wR15, wR3, wR11
    .inst   0xEE40018C                  @ WADDH wR0, wR0, wR12
    .inst   0xEE41118C                  @ WADDH wR1, wR1, wR12
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE400149                  @ WSRAHG wR0, wR0, wCGR1
    .inst   0xEE411149                  @ WSRAHG wR1, wR1, wCGR1
    .inst   0xEE500081                  @ WPACKHUS wR0, wR0, wR1
    stcl    p1, c0, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE80E021                  @ WALIGNR0 wR14, wR0, wR1
    .inst   0xEE81F021                  @ WALIGNR0 wR15, wR1, wR1
    .inst   0xEE1EF02F                  @ WALIGNI wR15, wR14, wR15, #1
    .inst   0xEE0E00E0                  @ WUNPCKELUB wR0, wR14
    .inst   0xEE0E10C0                  @ WUNPCKEHUB wR1, wR14
    .inst   0xEE0FE0E0                  @ WUNPCKELUB wR14, wR15
    .inst   0xEE0FF0C0                  @ WUNPCKEHUB wR15, wR15
    .inst   0xEE200108                  @ WMULSL wR0, wR0, wR8
    .inst   0xEE211108                  @ WMULSL wR1, wR1, wR8
    .inst   0xEE2EE109                  @ WMULSL wR14, wR14, wR9
    .inst   0xEE2FF109                  @ WMULSL wR15, wR15, wR9
    .inst   0xEE40018E                  @ WADDH wR0, wR0, wR14
    .inst   0xEE41118F                  @ WADDH wR1, wR1, wR15
    .inst   0xEE22210A                  @ WMULSL wR2, wR2, wR10
    .inst   0xEE23310A                  @ WMULSL wR3, wR3, wR10
    .inst   0xEE20E10B                  @ WMULSL wR14, wR0, wR11
    .inst   0xEE21F10B                  @ WMULSL wR15, wR1, wR11
    .inst   0xEE42218C                  @ WADDH wR2, wR2, wR12
    .inst   0xEE43318C                  @ WADDH wR3, wR3, wR12
    .inst   0xEE42218E                  @ WADDH wR2, wR2, wR14
    .inst   0xEE43318F                  @ WADDH wR3, wR3, wR15
    .inst   0xEE422149                  @ WSRAHG wR2, wR2, wCGR1
    .inst   0xEE433149                  @ WSRAHG wR3, wR3, wCGR1
    .inst   0xEE522083                  @ WPACKHUS wR2, wR2, wR3
    stcl    p1, c2, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    subs    r8, r8, #2
    bne     1b
    ldmfd   sp!, {{r4-r8, pc}}
    @ rp_wmmx_mean(job): eight pixels a row, meant with what is there
    .global rp_wmmx_mean
    .type   rp_wmmx_mean, %function
rp_wmmx_mean:
    stmfd   sp!, {{r4-r8, lr}}
    ldmia   r0!, {{r4-r8}}
1:
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r6]
    add     r4, r4, r5
    subs    r8, r8, #1
    .inst   0xEE900001                  @ WAVG2BR wR0, wR0, wR1
    stcl    p1, c0, [r6]
    add     r6, r6, r7
    bne     1b
    ldmfd   sp!, {{r4-r8, pc}}
    @ rp_wmmx_move(job): eight pixels a row, as they are
    .global rp_wmmx_move
    .type   rp_wmmx_move, %function
rp_wmmx_move:
    stmfd   sp!, {{r4-r8, lr}}
    ldmia   r0!, {{r4-r8}}
    and     r3, r4, #7
    bic     r4, r4, #7
    mcr     p1, #0, r3, c8, c0, #0
1:
    ldcl    p1, c0, [r4]
    ldcl    p1, c1, [r4, #8]
    add     r4, r4, r5
    pld     [r4, r5]
    .inst   0xEE800021                  @ WALIGNR0 wR0, wR0, wR1
    subs    r8, r8, #1
    stcl    p1, c0, [r6]
    add     r6, r6, r7
    pld     [r6, r7]
    bne     1b
    ldmfd   sp!, {{r4-r8, pc}}
        "#
    );
}
