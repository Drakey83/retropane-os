//! Memory primitives: the `memcpy` family every RetroPane image links.
//!
//! The compiler-builtins versions copy one word per four instructions on
//! ARMv5 (`ldr`/`str`/`cmp`/`b`). Here the aligned bulk case moves 32 bytes per
//! `ldm`/`stm` pair, with a `pld` prefetch for the XScale core; everything else
//! is plain Rust. See docs/perf.md for measurements.
//!
//! `#![no_builtins]` stops LLVM from turning these loops back into calls to
//! `memcpy` (which would recurse). On bare metal the functions are exported
//! under their C and ARM EABI names; on the host they're ordinary functions so
//! they can be tested against the standard library.

#![cfg_attr(not(test), no_std)]
#![no_builtins]

#[cfg(all(target_arch = "arm", target_os = "none"))]
mod div_arm;
pub mod float;
#[cfg(all(target_arch = "arm", target_os = "none"))]
mod float_arm;
pub mod trig;
#[cfg(all(target_arch = "arm", target_os = "none"))]
mod unaligned_arm;

/// The ARM assembly float routines ([`float_arm`]), for the X51v's
/// benchmark against [`float`] and the compiler's (`-rpfloat`).
#[cfg(all(target_arch = "arm", target_os = "none"))]
pub mod asm {
    unsafe extern "C" {
        fn rp_fadd_asm(a: u32, b: u32) -> u32;
        fn rp_fsub_asm(a: u32, b: u32) -> u32;
        fn rp_fmul_asm(a: u32, b: u32) -> u32;
        fn rp_fdiv_asm(a: u32, b: u32) -> u32;
        fn rp_fdot3_asm(a: *const u32, b: *const u32) -> u32;
        fn rp_fcmpeq_asm(a: u32, b: u32) -> i32;
        fn rp_fcmplt_asm(a: u32, b: u32) -> i32;
        fn rp_fcmple_asm(a: u32, b: u32) -> i32;
        fn rp_fcmpgt_asm(a: u32, b: u32) -> i32;
        fn rp_fcmpge_asm(a: u32, b: u32) -> i32;
        fn rp_udiv_asm(n: u32, d: u32) -> u64;
        fn rp_idiv_asm(n: i32, d: i32) -> u64;
    }

    /// `(n / d, n % d)`, unsigned ([`super::div_arm`]); `(0, n)` for a
    /// zero `d`.
    #[must_use]
    pub fn udiv(n: u32, d: u32) -> (u32, u32) {
        // SAFETY: the routine reads r0 and r1 and returns the quotient and
        // remainder in r0 and r1 (a 64-bit result's halves, AAPCS); it
        // touches no memory.
        let v = unsafe { rp_udiv_asm(n, d) };
        (v as u32, (v >> 32) as u32)
    }

    /// `(n / d, n % d)`, signed as C truncates; `(0, n)` for a zero `d`.
    #[must_use]
    pub fn idiv(n: i32, d: i32) -> (i32, i32) {
        // SAFETY: as `udiv`.
        let v = unsafe { rp_idiv_asm(n, d) };
        (v as u32 as i32, (v >> 32) as u32 as i32)
    }

    /// `a + b`, IEEE single bits.
    #[must_use]
    pub fn add(a: u32, b: u32) -> u32 {
        // SAFETY: the routine reads its two registers and writes r0, as
        // the AAPCS says; it touches no memory but its own stack.
        unsafe { rp_fadd_asm(a, b) }
    }

    /// `a - b`.
    #[must_use]
    pub fn sub(a: u32, b: u32) -> u32 {
        // SAFETY: as `add`.
        unsafe { rp_fsub_asm(a, b) }
    }

    /// `a * b`.
    #[must_use]
    pub fn mul(a: u32, b: u32) -> u32 {
        // SAFETY: as `add`.
        unsafe { rp_fmul_asm(a, b) }
    }

    /// `a / b`.
    #[must_use]
    pub fn div(a: u32, b: u32) -> u32 {
        // SAFETY: as `add`; it reads `RP_FLOAT_RECIP`, a static table.
        unsafe { rp_fdiv_asm(a, b) }
    }

    /// C's `(a[0] * b[0] + a[1] * b[1]) + a[2] * b[2]`, bit for bit, in
    /// one call (R316: the game modules' `DotProduct`).
    #[must_use]
    pub fn dot3(a: &[u32; 3], b: &[u32; 3]) -> u32 {
        // SAFETY: the routine reads the three words at r0 and at r1 (both
        // borrowed arrays, aligned) and writes r0, as the AAPCS says; it
        // touches no other memory but its own stack.
        unsafe { rp_fdot3_asm(a.as_ptr(), b.as_ptr()) }
    }

    /// The compares (kit 70): `[a == b, a < b, a <= b, a > b, a >= b]`,
    /// each 1 or 0 as the AEABI's `__aeabi_fcmp*` (a NaN: all 0).
    #[must_use]
    pub fn compares(a: u32, b: u32) -> [i32; 5] {
        // SAFETY: each routine reads r0 and r1 and writes r0; no memory.
        unsafe {
            [
                rp_fcmpeq_asm(a, b),
                rp_fcmplt_asm(a, b),
                rp_fcmple_asm(a, b),
                rp_fcmpgt_asm(a, b),
                rp_fcmpge_asm(a, b),
            ]
        }
    }

    /// The rare cases of `rp_fdiv_asm` (a subnormal, an infinity, a NaN,
    /// a zero divisor), which it hands on here.
    #[unsafe(no_mangle)]
    extern "C" fn rp_fdiv_rs(a: u32, b: u32) -> u32 {
        super::float::div(a, b)
    }

    /// The rare cases of `rp_fmul_asm` (a zero, a subnormal, an infinity
    /// or a NaN), which it hands on here.
    #[unsafe(no_mangle)]
    extern "C" fn rp_fmul_rs(a: u32, b: u32) -> u32 {
        super::float::mul(a, b)
    }
}

/// Makes a struct straight into its slot, a field at a time, so no whole
/// struct is made on the stack and copied (the shell, 8.5 KB: made whole in
/// `Slot::put_with` it took a 15.8 KB frame and overflowed the X51v's
/// stack, today-0037). Rust-for-Linux's `init!` is the same idea; this is
/// its smallest form, for crates that forbid `unsafe` (ADR-0004: the
/// `unsafe` lives here, in the HAL).
///
/// `in_place!(slot, Type { field: value, ... })` with `slot` a
/// `&mut MaybeUninit<Type>` gives `&mut Type`; `in_place!(value Type {
/// ... })` is the plain struct literal (for a `new` that returns the
/// value, so one field list serves both). `field: @each value` fills an
/// array field with `value` an element at a time; `field: @with maker` makes
/// a part in place with its own maker. Every field is named, as in a
/// struct literal: a closure that is never called holds the same literal,
/// so leaving a field out fails to compile.
#[macro_export]
macro_rules! in_place {
    (value $ty:ident { $($f:ident : $(@$each:ident)? $v:expr),* $(,)? }) => {
        $ty { $($f: $crate::in_place!(@value $v $(, $each)?)),* }
    };
    ($slot:expr, $ty:ident { $($f:ident : $(@$each:ident)? $v:expr),* $(,)? }) => {{
        let slot: &mut core::mem::MaybeUninit<_> = $slot;
        let p = slot.as_mut_ptr();
        #[allow(unreachable_code, clippy::diverging_sub_expression)]
        $crate::every_field(p, || $ty { $($f: unreachable!()),* });
        $(
            // SAFETY: `p` points at the slot, writable and aligned for
            // `$ty`; the field is reached by a raw pointer (no reference to
            // the uninitialised struct is made) and seen as uninitialised.
            // The value is made outside the `unsafe`, straight into it.
            let field = unsafe { $crate::uninit_field(core::ptr::addr_of_mut!((*p).$f)) };
            $crate::in_place!(@write field, $v $(, $each)?);
        )*
        // SAFETY: every field was written above (the closure's literal
        // names them all, or this fails to compile).
        unsafe { slot.assume_init_mut() }
    }};
    (@value $v:expr) => { $v };
    (@value $v:expr, each) => { [$v; _] };
    (@value $v:expr, with) => {{
        let mut m = core::mem::MaybeUninit::uninit();
        $v(&mut m);
        // SAFETY: `$v` is a maker in place, which writes every field.
        unsafe { m.assume_init() }
    }};
    (@write $field:ident, $v:expr) => {
        $field.write($v);
    };
    // `field: @each value`: an array, an element at a time (a repeat
    // expression is made whole on the stack first: the shell's 3.8 KB
    // alerts list was).
    // `field: @with maker`: a part made in place by its own maker
    // (`fn(&mut MaybeUninit<F>) -> &mut F`, itself an `in_place!`): a big
    // part made whole first would be on the stack (Contacts' import list,
    // R408).
    (@write $field:ident, $v:expr, with) => {
        $v($field);
    };
    (@write $field:ident, $v:expr, each) => {
        for e in $crate::uninit_elems($field) {
            e.write($v);
        }
    };
}

/// [`in_place!`]'s check: `literal` (never called) builds the same type
/// as `p` points at, so it names every field.
#[doc(hidden)]
pub fn every_field<T>(_p: *mut T, _literal: impl FnOnce() -> T) {}

/// A field of a struct being made by [`in_place!`], as uninitialised.
///
/// # Safety
/// `p` points at a field of a live slot, valid and unaliased for `'a`.
#[doc(hidden)]
pub unsafe fn uninit_field<'a, F>(p: *mut F) -> &'a mut core::mem::MaybeUninit<F> {
    // SAFETY: the caller's; `MaybeUninit<F>` has `F`'s layout.
    unsafe { &mut *p.cast::<core::mem::MaybeUninit<F>>() }
}

/// An uninitialised array as its uninitialised elements, for
/// [`in_place!`]'s `@each`.
#[doc(hidden)]
pub fn uninit_elems<T, const N: usize>(
    a: &mut core::mem::MaybeUninit<[T; N]>,
) -> &mut [core::mem::MaybeUninit<T>; N] {
    // SAFETY: `[MaybeUninit<T>; N]` has the layout of `[T; N]`, and every
    // bit pattern is a valid `MaybeUninit`; the borrow is `a`'s.
    unsafe { &mut *a.as_mut_ptr().cast::<[core::mem::MaybeUninit<T>; N]>() }
}

/// Views words as bytes (little-endian order on the X51v). Always sound:
/// `u8` has no alignment requirement and every bit pattern is a valid `u8`,
/// and the borrow keeps the words untouchable while the bytes are in use.
/// Lets the kernel treat a frame of its word-typed RAM pool as a page of
/// bytes without `unsafe` outside the HAL.
pub fn words_as_bytes_mut(words: &mut [u32]) -> &mut [u8] {
    let len = words.len() * 4;
    // SAFETY: the pointer comes from a valid `&mut [u32]` covering exactly
    // `len` bytes; u8 has alignment 1 and no invalid values; the returned
    // slice reborrows `words` mutably for its whole lifetime, so nothing
    // else can observe the words meanwhile.
    unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), len) }
}

/// The cache line DMA moves whole (the PXA27x's 32 bytes).
pub const DMA_LINE: usize = 32;

/// `words` words carved from the front of `rest` on whole DMA lines: the
/// part starts on a line, the words before it are skipped (at most 7),
/// and the rest begins after the part's last whole line (the part is
/// exactly `words` long for its users; a receive of all of it whose
/// length is whole lines goes by DMA).
///
/// For every buffer a DMA channel fills or plays from: the PXA27x's
/// channel refuses a ring that doesn't start on a line and drops a
/// receive that isn't whole lines to programmed I/O (`rp-hal-pxa27x`'s
/// `dma::arm`), so a carve that drifts off a line when an earlier one
/// grows silenced the speaker (os-0032, K2). Carved this way, no earlier
/// carve can move one off.
///
/// `None` when `rest` is too short (the start's memory map is wrong).
#[must_use]
pub fn take_lines(rest: &mut [u32], words: usize) -> Option<(&mut [u32], &mut [u32])> {
    let skip = (rest.as_ptr() as usize).next_multiple_of(DMA_LINE) - rest.as_ptr() as usize;
    let (_, rest) = rest.split_at_mut_checked(skip / 4)?;
    let (lines, rest) = rest.split_at_mut_checked(words.next_multiple_of(DMA_LINE / 4))?;
    Some((lines.split_at_mut_checked(words)?.0, rest))
}

/// The next whole pages of `rest` holding `words`, and what follows them:
/// nothing else shares their pages, so the MMU's rights over them touch
/// nothing beside (O5 P3: memory an app may write). `None` when `rest` is
/// too short.
#[must_use]
pub fn take_pages(rest: &mut [u32], words: usize) -> Option<(&mut [u32], &mut [u32])> {
    let skip = (rest.as_ptr() as usize).next_multiple_of(4096) - rest.as_ptr() as usize;
    let (_, rest) = rest.split_at_mut_checked(skip / 4)?;
    rest.split_at_mut_checked(words.next_multiple_of(1024))
}

/// Views 16-bit pixels as bytes (little-endian on the X51v), for copying a
/// composed RAM surface into the framebuffer with the burst `memcpy`.
/// Always sound, for the same reasons as [`words_as_bytes_mut`].
pub fn pixels_as_bytes(px: &[u16]) -> &[u8] {
    // SAFETY: the pointer comes from a valid `&[u16]` covering exactly
    // `2 * len` bytes; u8 has alignment 1 and no invalid values; the
    // returned slice borrows `px` for its whole lifetime.
    unsafe { core::slice::from_raw_parts(px.as_ptr().cast::<u8>(), px.len() * 2) }
}

/// Views 16-bit pixels as mutable bytes, for filling with [`fill32`]'s burst
/// stores. Always sound, as [`words_as_bytes_mut`].
pub fn pixels_as_bytes_mut(px: &mut [u16]) -> &mut [u8] {
    let len = px.len() * 2;
    // SAFETY: as `words_as_bytes_mut`: a valid `&mut [u16]` covering exactly
    // `len` bytes, reborrowed mutably for the result's whole lifetime.
    unsafe { core::slice::from_raw_parts_mut(px.as_mut_ptr().cast::<u8>(), len) }
}

/// Views bytes as 16-bit pixels, if they start 2-byte aligned (`None`
/// otherwise); an odd last byte is left out. For using a byte region (scratch
/// RAM) as a drawing surface.
pub fn bytes_as_pixels_mut(bytes: &mut [u8]) -> Option<&mut [u16]> {
    if bytes.as_ptr() as usize & 1 != 0 {
        return None;
    }
    let len = bytes.len() / 2;
    // SAFETY: the start is 2-byte aligned (checked), the range covers
    // `2 * len <= bytes.len()` bytes of a valid `&mut [u8]`, every bit
    // pattern is a valid u16, and the result reborrows `bytes` mutably for
    // its whole lifetime.
    Some(unsafe { core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<u16>(), len) })
}

/// Views words as bytes, read-only: copying a composed 32-bit layer into the
/// framebuffer with the burst `memcpy`. Always sound, as
/// [`words_as_bytes_mut`].
pub fn words_as_bytes(words: &[u32]) -> &[u8] {
    // SAFETY: the pointer comes from a valid `&[u32]` covering exactly
    // `4 * len` bytes; u8 has alignment 1 and no invalid values; the
    // returned slice borrows `words` for its whole lifetime.
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4) }
}

/// Views words as signed 16-bit samples (two a word, little-endian), for
/// audio mixing over word-typed RAM. Always sound, as [`words_as_bytes`]:
/// i16's alignment (2) is below u32's and every bit pattern is valid.
pub fn words_as_samples(words: &[u32]) -> &[i16] {
    // SAFETY: a valid `&[u32]` covering exactly `2 * len` i16s, aligned
    // for them; the result borrows `words` for its whole lifetime.
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<i16>(), words.len() * 2) }
}

/// [`words_as_samples`], mutable. Always sound, as [`words_as_bytes_mut`].
pub fn words_as_samples_mut(words: &mut [u32]) -> &mut [i16] {
    let len = words.len() * 2;
    // SAFETY: as `words_as_samples`, reborrowed mutably for the result's
    // whole lifetime.
    unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<i16>(), len) }
}

/// Views words as signed words (a filter's sums over word-typed RAM, the
/// picture store's shrinking). Always sound, as [`words_as_bytes_mut`]:
/// i32 has u32's size and alignment and every bit pattern is valid.
pub fn words_as_i32_mut(words: &mut [u32]) -> &mut [i32] {
    let len = words.len();
    // SAFETY: a valid `&mut [u32]` of `len` words viewed as `len` i32s,
    // borrowed mutably for the result's whole lifetime.
    unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<i32>(), len) }
}

/// Views bytes as words, if they start 4-byte aligned (`None` otherwise);
/// up to 3 trailing bytes are left out. For using a byte region (scratch
/// RAM) as a 32-bit drawing layer.
pub fn bytes_as_words_mut(bytes: &mut [u8]) -> Option<&mut [u32]> {
    if bytes.as_ptr() as usize & 3 != 0 {
        return None;
    }
    let len = bytes.len() / 4;
    // SAFETY: the start is 4-byte aligned (checked), the range covers
    // `4 * len <= bytes.len()` bytes of a valid `&mut [u8]`, every bit
    // pattern is a valid u32, and the result reborrows `bytes` mutably for
    // its whole lifetime.
    Some(unsafe { core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<u32>(), len) })
}

/// [`bytes_as_words_mut`] to read only: a picture's pixels, four at a load.
pub fn bytes_as_words(bytes: &[u8]) -> Option<&[u32]> {
    if bytes.as_ptr() as usize & 3 != 0 {
        return None;
    }
    // SAFETY: as [`bytes_as_words_mut`]'s, shared.
    Some(unsafe { core::slice::from_raw_parts(bytes.as_ptr().cast::<u32>(), bytes.len() / 4) })
}

/// A `T`'s room carved from the start of `bytes` (after the padding its
/// alignment needs), uninitialised, and the bytes after it; `None` when
/// they are too few. For a part made once with [`in_place!`] in a scratch
/// region rather than in a program's zeroed RAM (the shell's file-sharing
/// session, R677: 28 KB in Bluetooth's scratch, a pointer in the budget).
pub fn uninit_in<T>(bytes: &mut [u8]) -> Option<(&mut core::mem::MaybeUninit<T>, &mut [u8])> {
    let pad = bytes.as_ptr().align_offset(core::mem::align_of::<T>());
    let end = pad.checked_add(core::mem::size_of::<T>())?;
    if end > bytes.len() {
        return None;
    }
    let (head, rest) = bytes.split_at_mut(end);
    // SAFETY: `head[pad..]` is `size_of::<T>()` bytes of a valid `&mut
    // [u8]`, aligned for `T` (`align_offset`), and every bit pattern is a
    // valid `MaybeUninit<T>`; the result reborrows `bytes` mutably for its
    // whole lifetime, apart from `rest`.
    let t = unsafe { &mut *head[pad..].as_mut_ptr().cast::<core::mem::MaybeUninit<T>>() };
    Some((t, rest))
}

/// Copies `n` bytes forward. Regions may overlap only if `dst <= src`.
///
/// # Safety
/// `src` must be valid for `n` reads and `dst` for `n` writes.
pub unsafe fn copy_forward(mut dst: *mut u8, mut src: *const u8, mut n: usize) {
    // SAFETY: the caller guarantees both ranges are valid; every access below
    // stays within `dst..dst+n` / `src..src+n`.
    unsafe {
        if n >= 16 {
            // Align the destination.
            while (dst as usize) & 3 != 0 {
                *dst = *src;
                dst = dst.add(1);
                src = src.add(1);
                n -= 1;
            }
            if (src as usize) & 3 == 0 {
                let bulk = n & !31;
                copy_aligned_32(dst.cast(), src.cast(), bulk);
                dst = dst.add(bulk);
                src = src.add(bulk);
                n -= bulk;
                while n >= 4 {
                    *dst.cast::<u32>() = *src.cast::<u32>();
                    dst = dst.add(4);
                    src = src.add(4);
                    n -= 4;
                }
            } else {
                // Source misaligned: read aligned words and merge.
                let shift = ((src as usize) & 3) * 8;
                let mut s = src.sub((src as usize) & 3).cast::<u32>();
                let mut prev = *s;
                while n >= 4 {
                    s = s.add(1);
                    let next = *s;
                    *dst.cast::<u32>() = (prev >> shift) | (next << (32 - shift));
                    prev = next;
                    dst = dst.add(4);
                    src = src.add(4);
                    n -= 4;
                }
            }
        } else if (dst as usize | src as usize) & 3 == 0 {
            // A word or a few: a program's arguments, a corner. A byte at a
            // time they were a tenth of Heretic's busy frames (2026-12-29).
            while n >= 4 {
                *dst.cast::<u32>() = *src.cast::<u32>();
                dst = dst.add(4);
                src = src.add(4);
                n -= 4;
            }
        }
        while n > 0 {
            *dst = *src;
            dst = dst.add(1);
            src = src.add(1);
            n -= 1;
        }
    }
}

/// Copies `n` bytes backward (for overlapping moves with `dst > src`).
///
/// # Safety
/// As [`copy_forward`].
pub unsafe fn copy_backward(dst: *mut u8, src: *const u8, mut n: usize) {
    // SAFETY: the caller guarantees both ranges are valid; accesses stay inside.
    unsafe {
        let (mut d, mut s) = (dst.add(n), src.add(n));
        if n >= 16 && (d as usize) & 3 == (s as usize) & 3 {
            while (d as usize) & 3 != 0 {
                d = d.sub(1);
                s = s.sub(1);
                *d = *s;
                n -= 1;
            }
            while n >= 4 {
                d = d.sub(4);
                s = s.sub(4);
                *d.cast::<u32>() = *s.cast::<u32>();
                n -= 4;
            }
        }
        while n > 0 {
            d = d.sub(1);
            s = s.sub(1);
            *d = *s;
            n -= 1;
        }
    }
}

/// Fills `n` bytes with `c`.
///
/// # Safety
/// `dst` must be valid for `n` writes.
pub unsafe fn set(mut dst: *mut u8, c: u8, mut n: usize) {
    // SAFETY: the caller guarantees the range is valid; writes stay inside.
    unsafe {
        if n >= 16 {
            while (dst as usize) & 3 != 0 {
                *dst = c;
                dst = dst.add(1);
                n -= 1;
            }
            let words = n & !3;
            set_words(dst.cast(), u32::from(c) * 0x0101_0101, words);
            dst = dst.add(words);
            n -= words;
        }
        while n > 0 {
            *dst = c;
            dst = dst.add(1);
            n -= 1;
        }
    }
}

/// Fills `buf` with the little-endian bytes of `word` repeating from `buf[0]`
/// (so a 16-bit pixel `c` is filled with `word = c | c << 16`). Any alignment;
/// the aligned middle uses 32-byte burst stores.
pub fn fill32(buf: &mut [u8], word: u32) {
    let bytes = word.to_le_bytes();
    let head = ((4 - (buf.as_ptr() as usize & 3)) & 3).min(buf.len());
    for (i, b) in buf[..head].iter_mut().enumerate() {
        *b = bytes[i % 4];
    }
    // At the first aligned address the pattern is rotated by `head` bytes.
    let rotated = word.rotate_right(8 * head as u32);
    let body = &mut buf[head..];
    let words = body.len() & !3;
    // SAFETY: `body[..words]` is in bounds and starts word-aligned.
    unsafe { set_words(body.as_mut_ptr().cast(), rotated, words) };
    for (i, b) in body[words..].iter_mut().enumerate() {
        *b = bytes[(head + words + i) % 4];
    }
}

/// Reads the little-endian word at `buf[offset..offset + 4]` with one
/// volatile load, so polling memory another bus master writes (a GPU fence)
/// re-reads it every time. `None` if out of bounds or not word-aligned.
#[must_use]
pub fn load32_volatile(buf: &[u8], offset: usize) -> Option<u32> {
    let word = buf.get(offset..offset.checked_add(4)?)?;
    if !(word.as_ptr() as usize).is_multiple_of(4) {
        return None;
    }
    // SAFETY: four in-bounds bytes at a word-aligned address, borrowed.
    Some(unsafe { word.as_ptr().cast::<u32>().read_volatile() })
}

/// Reads `out.len()` little-endian words from `buf` at `offset` into `out`,
/// one volatile load each, and counts the words that differ from `want`'s:
/// a picture read back from device memory and checked in one pass, one
/// bounds check for the whole run (`rp-gpubench`'s checks: the CPU's reads
/// of the 2700G's memory are bus-bound, the per-word checks are not).
/// `None` (nothing read) if the run is out of bounds or not word-aligned,
/// or `want` is shorter than `out`.
pub fn read_compare_volatile(
    buf: &[u8],
    offset: usize,
    want: &[u32],
    out: &mut [u32],
) -> Option<u32> {
    let bytes = out.len().checked_mul(4)?;
    let src = buf.get(offset..offset.checked_add(bytes)?)?;
    if !(src.as_ptr() as usize).is_multiple_of(4) || want.len() < out.len() {
        return None;
    }
    let p = src.as_ptr().cast::<u32>();
    let mut differ = 0;
    for (i, (o, &w)) in out.iter_mut().zip(want).enumerate() {
        // SAFETY: word `i` of the in-bounds, word-aligned run checked above.
        let v = unsafe { p.add(i).read_volatile() };
        *o = v;
        differ += u32::from(v != w);
    }
    Some(differ)
}

/// Writes `value` to the word at `buf[offset..offset + 4]` with one volatile
/// store. `None` if out of bounds or not word-aligned.
pub fn store32_volatile(buf: &mut [u8], offset: usize, value: u32) -> Option<()> {
    let word = buf.get_mut(offset..offset.checked_add(4)?)?;
    if !(word.as_ptr() as usize).is_multiple_of(4) {
        return None;
    }
    // SAFETY: four in-bounds bytes at a word-aligned address, borrowed mutably.
    unsafe { word.as_mut_ptr().cast::<u32>().write_volatile(value) };
    Some(())
}

/// Stores `word` over `bytes` (a multiple of 4) at word-aligned `dst`.
#[inline(always)]
unsafe fn set_words(dst: *mut u32, word: u32, bytes: usize) {
    let bulk = bytes & !31;
    // SAFETY: the caller guarantees `dst` is aligned and valid for `bytes`.
    unsafe {
        set_aligned_32(dst, word, bulk);
        for i in bulk / 4..bytes / 4 {
            *dst.add(i) = word;
        }
    }
}

/// Compares `n` bytes; returns <0, 0 or >0 like C `memcmp`.
///
/// # Safety
/// Both pointers must be valid for `n` reads.
pub unsafe fn compare(a: *const u8, b: *const u8, n: usize) -> i32 {
    // SAFETY: the caller guarantees both ranges are valid.
    unsafe {
        let mut i = 0;
        if (a as usize) & 3 == 0 && (b as usize) & 3 == 0 {
            while i + 4 <= n && *a.add(i).cast::<u32>() == *b.add(i).cast::<u32>() {
                i += 4;
            }
        }
        while i < n {
            let (x, y) = (*a.add(i), *b.add(i));
            if x != y {
                return i32::from(x) - i32::from(y);
            }
            i += 1;
        }
        0
    }
}

/// Copies `bytes` (a multiple of 32) between word-aligned buffers.
#[inline(always)]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
unsafe fn copy_aligned_32(dst: *mut u32, src: *const u32, bytes: usize) {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if bytes > 0 {
        // SAFETY: both buffers are word-aligned and valid for `bytes`, a
        // non-zero multiple of 32; `pld` is a hint and never faults.
        unsafe {
            // Kit 71 (Half-Life run 68: `__aeabi_memcpy4`'s copy loop 551
            // samples on one instruction, mostly copies of 340 to 2,352
            // bytes): the first four lines asked for at once, so their fills
            // overlap instead of each waiting on the one before (the loop's
            // own hint reaches only the fifth on). The game modules' build
            // only (the `float` feature, ADR-0039 rule 6): the OS images keep
            // the copy their size budgets were set with.
            #[cfg(feature = "float")]
            core::arch::asm!(
                "pld [{s}, #32]",
                "pld [{s}, #64]",
                "pld [{s}, #96]",
                s = in(reg) src,
                options(nostack, readonly, preserves_flags),
            );
            core::arch::asm!(
                "2:",
                // 128 bytes ahead: the C7 sweep on the X51v (2026-10-22,
                // 256 KiB from memory) copied at 47 MB/s with no prefetch,
                // 96 at 64 bytes ahead, 109 from 96 bytes on (flat to 256).
                "pld [r1, #128]",
                "ldmia r1!, {{r3, r4, r5, r8, r9, r10, r12, lr}}",
                "subs r2, r2, #32",
                "stmia r0!, {{r3, r4, r5, r8, r9, r10, r12, lr}}",
                "bne 2b",
                // r6 and the frame pointer (r11 in ARM code, r7 in Thumb)
                // are reserved by LLVM; lr is free to clobber in both.
                inout("r0") dst => _,
                inout("r1") src => _,
                inout("r2") bytes => _,
                out("r3") _, out("r4") _, out("r5") _, out("r8") _,
                out("r9") _, out("r10") _, out("r12") _, out("lr") _,
                options(nostack),
            );
        }
    }
    #[cfg(not(all(target_arch = "arm", target_os = "none")))]
    // SAFETY: as above; the host version copies word by word.
    unsafe {
        for i in 0..bytes / 4 {
            *dst.add(i) = *src.add(i);
        }
    }
}

/// Asks for the cache line item `at` of `s` is in, so it comes from memory
/// while the code before its use still runs. A hint: nothing is read or
/// changed, `at` may lie past the end, and code built for Thumb (which has no
/// such instruction) goes without.
///
/// For a line about to be written too: the X51v's cache keeps a store only
/// where it holds the line, and sends any other to memory by itself, a
/// half-word as a whole trip.
#[inline(always)]
pub fn soon<T>(s: &[T], at: usize) {
    #[cfg(all(
        target_arch = "arm",
        target_os = "none",
        not(target_feature = "thumb-mode")
    ))]
    // SAFETY: `pld` is a hint and never faults, whatever the address.
    unsafe {
        core::arch::asm!(
            "pld [{p}]",
            p = in(reg) s.as_ptr().wrapping_add(at),
            options(nostack, readonly, preserves_flags),
        );
    }
    #[cfg(not(all(
        target_arch = "arm",
        target_os = "none",
        not(target_feature = "thumb-mode")
    )))]
    let _ = (s, at);
}

/// The performance gate's C7 sweep: copies `src` into `dst` as the bulk
/// `memcpy` does (32 bytes per `ldm`/`stm` pair) with the prefetch `D`
/// bytes ahead, or none for `D` = 0. For measuring the best distance only:
/// `memcpy` itself is the one to call. Copies the common length, rounded
/// down to 8 words.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn copy_words_pld<const D: usize>(dst: &mut [u32], src: &[u32]) {
    let words = dst.len().min(src.len()) & !7;
    let (d, s) = (dst.as_mut_ptr(), src.as_ptr());
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if words > 0 {
        // SAFETY: both slices are valid for `words` words (a non-zero
        // multiple of 8, so `bytes` a multiple of 32) and word-aligned;
        // `pld` is a hint and never faults.
        unsafe {
            if D == 0 {
                core::arch::asm!(
                    "2:",
                    "ldmia r1!, {{r3, r4, r5, r8, r9, r10, r12, lr}}",
                    "subs r2, r2, #32",
                    "stmia r0!, {{r3, r4, r5, r8, r9, r10, r12, lr}}",
                    "bne 2b",
                    inout("r0") d => _,
                    inout("r1") s => _,
                    inout("r2") words * 4 => _,
                    out("r3") _, out("r4") _, out("r5") _, out("r8") _,
                    out("r9") _, out("r10") _, out("r12") _, out("lr") _,
                    options(nostack),
                );
            } else {
                core::arch::asm!(
                    "2:",
                    "pld [r1, #{dist}]",
                    "ldmia r1!, {{r3, r4, r5, r8, r9, r10, r12, lr}}",
                    "subs r2, r2, #32",
                    "stmia r0!, {{r3, r4, r5, r8, r9, r10, r12, lr}}",
                    "bne 2b",
                    dist = const D,
                    inout("r0") d => _,
                    inout("r1") s => _,
                    inout("r2") words * 4 => _,
                    out("r3") _, out("r4") _, out("r5") _, out("r8") _,
                    out("r9") _, out("r10") _, out("r12") _, out("lr") _,
                    options(nostack),
                );
            }
        }
    }
    #[cfg(not(all(target_arch = "arm", target_os = "none")))]
    for i in 0..words {
        // SAFETY: `i` < `words`, within both slices.
        unsafe { *d.add(i) = *s.add(i) };
    }
}

/// Fills `bytes` (a multiple of 32) of a word-aligned buffer with `word`.
#[inline(always)]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
unsafe fn set_aligned_32(dst: *mut u32, word: u32, bytes: usize) {
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    if bytes > 0 {
        // SAFETY: the buffer is word-aligned and valid for `bytes`, a non-zero
        // multiple of 32.
        unsafe {
            core::arch::asm!(
                "mov r4, r3", "mov r5, r3", "mov r8, r3", "mov lr, r3",
                "mov r9, r3", "mov r10, r3", "mov r12, r3",
                "2:",
                "subs r2, r2, #32",
                "stmia r0!, {{r3, r4, r5, r8, r9, r10, r12, lr}}",
                "bne 2b",
                // r6 and the frame pointer are reserved; lr is free.
                inout("r0") dst => _,
                inout("r2") bytes => _,
                in("r3") word,
                out("r4") _, out("r5") _, out("r8") _, out("r9") _,
                out("r10") _, out("r12") _, out("lr") _,
                options(nostack),
            );
        }
    }
    #[cfg(not(all(target_arch = "arm", target_os = "none")))]
    // SAFETY: as above; the host version stores word by word.
    unsafe {
        for i in 0..bytes / 4 {
            *dst.add(i) = word;
        }
    }
}

/// The float routines (the ARM assembly ones, [`asm`]) under the C and
/// ARM EABI names the compiler calls, in place of `compiler_builtins`'
/// (R282; apps-and-packs.md's layer 2): exported only with the
/// `float` feature, which the game modules' build turns on (ADR-0039 rule
/// 6: the arithmetic is linked into each module), so every other image
/// keeps the routines it was measured with until the X51v says ours win.
#[cfg(all(target_arch = "arm", target_os = "none", feature = "float"))]
mod float_exports {
    use super::asm;

    #[unsafe(no_mangle)]
    extern "C" fn __aeabi_fadd(a: u32, b: u32) -> u32 {
        asm::add(a, b)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __addsf3(a: u32, b: u32) -> u32 {
        asm::add(a, b)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __aeabi_fsub(a: u32, b: u32) -> u32 {
        asm::sub(a, b)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __subsf3(a: u32, b: u32) -> u32 {
        asm::sub(a, b)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __aeabi_frsub(a: u32, b: u32) -> u32 {
        asm::sub(b, a)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __aeabi_fmul(a: u32, b: u32) -> u32 {
        asm::mul(a, b)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __mulsf3(a: u32, b: u32) -> u32 {
        asm::mul(a, b)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __aeabi_fdiv(a: u32, b: u32) -> u32 {
        asm::div(a, b)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __divsf3(a: u32, b: u32) -> u32 {
        asm::div(a, b)
    }

    // The compares, under the ARM EABI names (1 if true, 0 if not or
    // unordered) and libgcc's (`float::compare`: a sign; a NaN gives the
    // answer that makes the test false).
    use super::float::compare;

    // Kit 70: the AEABI's ordered compares are the assembly routines
    // themselves (`float_arm`, the same answers as `compare`, checked by
    // `-rpfloat`), under the names the compiler calls, no wrapper's call.
    core::arch::global_asm!(
        ".global __aeabi_fcmpeq",
        ".set __aeabi_fcmpeq, rp_fcmpeq_asm",
        ".global __aeabi_fcmplt",
        ".set __aeabi_fcmplt, rp_fcmplt_asm",
        ".global __aeabi_fcmple",
        ".set __aeabi_fcmple, rp_fcmple_asm",
        ".global __aeabi_fcmpgt",
        ".set __aeabi_fcmpgt, rp_fcmpgt_asm",
        ".global __aeabi_fcmpge",
        ".set __aeabi_fcmpge, rp_fcmpge_asm",
    );

    #[unsafe(no_mangle)]
    extern "C" fn __aeabi_fcmpun(a: u32, b: u32) -> i32 {
        i32::from(compare(a, b).is_none())
    }

    #[unsafe(no_mangle)]
    extern "C" fn __unordsf2(a: u32, b: u32) -> i32 {
        i32::from(compare(a, b).is_none())
    }

    /// libgcc's sign: -1, 0, 1, or `nan` when unordered.
    fn sign(a: u32, b: u32, nan: i32) -> i32 {
        compare(a, b).map_or(nan, |o| o as i32)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __eqsf2(a: u32, b: u32) -> i32 {
        sign(a, b, 1)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __nesf2(a: u32, b: u32) -> i32 {
        sign(a, b, 1)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __ltsf2(a: u32, b: u32) -> i32 {
        sign(a, b, 1)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __lesf2(a: u32, b: u32) -> i32 {
        sign(a, b, 1)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __gtsf2(a: u32, b: u32) -> i32 {
        sign(a, b, -1)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __gesf2(a: u32, b: u32) -> i32 {
        sign(a, b, -1)
    }
}

/// The C / ARM EABI entry points, exported only in bare-metal builds.
#[cfg(all(target_arch = "arm", target_os = "none"))]
mod exports {
    use core::ffi::{c_int, c_void};

    use super::{compare, copy_backward, copy_forward, set};

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
        // SAFETY: C contract: valid, non-overlapping ranges.
        unsafe { copy_forward(dst.cast(), src.cast(), n) };
        dst
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
        // SAFETY: C contract: valid ranges, possibly overlapping; pick the
        // direction that never reads a byte after overwriting it.
        unsafe {
            if (dst as usize).wrapping_sub(src as usize) >= n {
                copy_forward(dst.cast(), src.cast(), n);
            } else {
                copy_backward(dst.cast(), src.cast(), n);
            }
        }
        dst
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memset(dst: *mut c_void, c: c_int, n: usize) -> *mut c_void {
        // SAFETY: C contract: valid range.
        unsafe { set(dst.cast(), c as u8, n) };
        dst
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> c_int {
        // SAFETY: C contract: valid ranges.
        unsafe { compare(a.cast(), b.cast(), n) }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn bcmp(a: *const c_void, b: *const c_void, n: usize) -> c_int {
        // SAFETY: C contract: valid ranges.
        unsafe { compare(a.cast(), b.cast(), n) }
    }

    // ARM EABI helpers (RTABI §4.3.4). Note memset's argument order.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memcpy(dst: *mut u8, src: *const u8, n: usize) {
        // SAFETY: as memcpy.
        unsafe { copy_forward(dst, src, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memcpy4(dst: *mut u8, src: *const u8, n: usize) {
        // SAFETY: as memcpy.
        unsafe { copy_forward(dst, src, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memcpy8(dst: *mut u8, src: *const u8, n: usize) {
        // SAFETY: as memcpy.
        unsafe { copy_forward(dst, src, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memmove(dst: *mut u8, src: *const u8, n: usize) {
        // SAFETY: as memmove.
        unsafe { memmove(dst.cast(), src.cast(), n) };
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memmove4(dst: *mut u8, src: *const u8, n: usize) {
        // SAFETY: as memmove.
        unsafe { memmove(dst.cast(), src.cast(), n) };
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memmove8(dst: *mut u8, src: *const u8, n: usize) {
        // SAFETY: as memmove.
        unsafe { memmove(dst.cast(), src.cast(), n) };
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memset(dst: *mut u8, n: usize, c: i32) {
        // SAFETY: as memset.
        unsafe { set(dst, c as u8, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memset4(dst: *mut u8, n: usize, c: i32) {
        // SAFETY: as memset.
        unsafe { set(dst, c as u8, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memset8(dst: *mut u8, n: usize, c: i32) {
        // SAFETY: as memset.
        unsafe { set(dst, c as u8, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memclr(dst: *mut u8, n: usize) {
        // SAFETY: as memset.
        unsafe { set(dst, 0, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memclr4(dst: *mut u8, n: usize) {
        // SAFETY: as memset.
        unsafe { set(dst, 0, n) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __aeabi_memclr8(dst: *mut u8, n: usize) {
        // SAFETY: as memset.
        unsafe { set(dst, 0, n) }
    }
}

/// The whole 8-byte words within `words` (a word lost at an end not
/// 8-aligned). Always sound, as [`words_as_bytes_mut`].
pub fn words_as_doubles_mut(words: &mut [u32]) -> &mut [u64] {
    // SAFETY: every bit pattern is a `u64`, and `align_to_mut` gives only
    // the aligned part, borrowed from `words`.
    unsafe { words.align_to_mut::<u64>() }.1
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dma_carve_is_on_whole_lines_whatever_came_before_it() {
        let mut pool = [0u32; 256];
        for before in 0..9 {
            let (_, rest) = pool.split_at_mut(before);
            let start = rest.as_ptr() as usize;
            let (part, after) = super::take_lines(rest, 13).expect("room");
            assert_eq!(
                part.as_ptr() as usize % super::DMA_LINE,
                0,
                "{before} words before"
            );
            assert_eq!(part.len(), 13);
            // at most 7 words skipped; the rest after the part's 2 lines
            assert!(part.as_ptr() as usize - start <= 28);
            assert_eq!(
                after.as_ptr() as usize,
                part.as_ptr() as usize + 2 * super::DMA_LINE
            );
        }
        assert!(
            super::take_lines(&mut pool[..10], 13).is_none(),
            "too short"
        );
    }

    #[test]
    fn a_part_is_carved_aligned_from_bytes_or_refused_when_they_are_too_few() {
        #[repr(align(8))]
        struct Eight([u64; 3]);
        let mut words = [0u64; 8];
        let bytes = &mut bytemuck_free(&mut words)[1..];
        let len = bytes.len();
        let (t, rest) = super::uninit_in::<Eight>(bytes).expect("room");
        assert_eq!(t.as_ptr() as usize % 8, 0);
        let t = t.write(Eight([1, 2, 3]));
        assert_eq!(t.0[2], 3);
        // 7 bytes of padding, 24 of the part
        assert_eq!(rest.len(), len - 7 - 24);
        let mut few = [0u64; 3];
        assert!(super::uninit_in::<Eight>(&mut bytemuck_free(&mut few)[1..]).is_none());
    }

    fn bytemuck_free(w: &mut [u64]) -> &mut [u8] {
        let n = w.len() * 8;
        // SAFETY: the words' own bytes, borrowed mutably with them.
        unsafe { core::slice::from_raw_parts_mut(w.as_mut_ptr().cast::<u8>(), n) }
    }

    use super::*;

    #[test]
    fn volatile_word_access_checks_bounds_and_alignment() {
        let mut words = [0u32; 2];
        let buf = words_as_bytes_mut(&mut words);
        assert_eq!(store32_volatile(buf, 4, 0x1234_5678), Some(()));
        assert_eq!(load32_volatile(buf, 4), Some(0x1234_5678));
        assert_eq!(buf[4], 0x78, "little-endian");
        assert_eq!(load32_volatile(buf, 2), None, "unaligned");
        assert_eq!(load32_volatile(buf, 8), None, "past the end");
        assert_eq!(store32_volatile(buf, 6, 0), None);
        assert_eq!(load32_volatile(buf, usize::MAX - 1), None, "overflow");
    }

    #[test]
    fn read_compare_reads_every_word_and_counts_the_differing_ones() {
        let mut words = [1u32, 2, 3, 4, 5];
        let buf = words_as_bytes_mut(&mut words);
        let mut out = [0u32; 3];
        // Words 1-3 against a picture differing in its last word.
        assert_eq!(read_compare_volatile(buf, 4, &[2, 3, 9], &mut out), Some(1));
        assert_eq!(out, [2, 3, 4]);
        assert_eq!(read_compare_volatile(buf, 4, &[2, 3, 4], &mut out), Some(0));
        // Every word compared, the first and the last included.
        assert_eq!(read_compare_volatile(buf, 0, &[0, 2, 0], &mut out), Some(2));
        assert_eq!(read_compare_volatile(buf, 8, &[3, 4, 0], &mut out), Some(1));
        // The run past the end, unaligned, overflowing, or `want` short:
        // nothing read.
        let mut untouched = [7u32; 3];
        assert_eq!(
            read_compare_volatile(buf, 12, &[0; 3], &mut untouched),
            None
        );
        assert_eq!(read_compare_volatile(buf, 2, &[0; 3], &mut untouched), None);
        assert_eq!(
            read_compare_volatile(buf, usize::MAX - 3, &[0; 3], &mut untouched),
            None
        );
        assert_eq!(read_compare_volatile(buf, 0, &[0; 2], &mut untouched), None);
        assert_eq!(untouched, [7; 3]);
        // Nothing to read: nothing differs.
        assert_eq!(read_compare_volatile(buf, 20, &[], &mut []), Some(0));
    }

    #[test]
    fn pixels_view_as_bytes_and_back() {
        let px = [0x0201u16, 0x0403];
        assert_eq!(pixels_as_bytes(&px), &[1, 2, 3, 4]);
        let mut w = [0u32; 2];
        let bytes = words_as_bytes_mut(&mut w);
        let p = bytes_as_pixels_mut(bytes).unwrap();
        assert_eq!(p.len(), 4);
        p[1] = 0xBEEF;
        assert_eq!(w[0], 0xBEEF_0000);
        // Misaligned: refused, not a misaligned reference.
        let mut w = [0u32; 2];
        let bytes = words_as_bytes_mut(&mut w);
        assert!(bytes_as_pixels_mut(&mut bytes[1..]).is_none());
        assert_eq!(bytes_as_pixels_mut(&mut bytes[2..7]).unwrap().len(), 2);
    }

    #[test]
    fn words_view_as_little_endian_bytes() {
        let mut w = [0x0403_0201u32, 0x0807_0605];
        let b = words_as_bytes_mut(&mut w);
        assert_eq!(b, &[1, 2, 3, 4, 5, 6, 7, 8]);
        b[0] = 0xFF;
        assert_eq!(w[0], 0x0403_02FF);
        assert_eq!(words_as_bytes(&w)[..2], [0xFF, 2]);
        // Bytes as words: aligned only, trailing bytes left out.
        let mut w = [0u32; 3];
        let bytes = words_as_bytes_mut(&mut w);
        assert!(bytes_as_words_mut(&mut bytes[2..]).is_none());
        let words = bytes_as_words_mut(&mut bytes[4..11]).unwrap();
        assert_eq!(words.len(), 1);
        words[0] = 0xCAFE_F00D;
        assert_eq!(w[1], 0xCAFE_F00D);
    }

    const MAX: usize = 300;

    fn source() -> Vec<u8> {
        (0..MAX + 8).map(|i| (i * 7 + 3) as u8).collect()
    }

    #[test]
    fn copy_forward_matches_std_for_all_sizes_and_alignments() {
        let src = source();
        for n in 0..=MAX {
            for so in 0..4 {
                for d in 0..4 {
                    let mut dst = vec![0xEEu8; MAX + 8];
                    // SAFETY: both ranges are in bounds and don't overlap.
                    unsafe { copy_forward(dst.as_mut_ptr().add(d), src.as_ptr().add(so), n) };
                    assert_eq!(&dst[d..d + n], &src[so..so + n], "n={n} so={so} d={d}");
                    assert!(dst[..d].iter().all(|&b| b == 0xEE), "wrote before dst");
                    assert!(dst[d + n..].iter().all(|&b| b == 0xEE), "wrote past dst");
                }
            }
        }
    }

    #[test]
    fn overlapping_moves_match_std_copy_within() {
        for n in 0..=96 {
            for from in 0..8 {
                for to in 0..8 {
                    let mut ours = source();
                    let mut want = source();
                    want.copy_within(from..from + n, to);
                    let base = ours.as_mut_ptr();
                    // SAFETY: both ranges are inside the vector.
                    unsafe {
                        let (d, s) = (base.add(to), base.add(from));
                        if (d as usize).wrapping_sub(s as usize) >= n {
                            copy_forward(d, s, n);
                        } else {
                            copy_backward(d, s, n);
                        }
                    }
                    assert_eq!(ours, want, "n={n} from={from} to={to}");
                }
            }
        }
    }

    #[test]
    fn set_matches_std_for_all_sizes_and_alignments() {
        for n in 0..=MAX {
            for d in 0..4 {
                let mut buf = vec![0x11u8; MAX + 8];
                // SAFETY: in bounds.
                unsafe { set(buf.as_mut_ptr().add(d), 0xA5, n) };
                assert!(buf[d..d + n].iter().all(|&b| b == 0xA5), "n={n} d={d}");
                assert!(buf[..d].iter().chain(&buf[d + n..]).all(|&b| b == 0x11));
            }
        }
    }

    #[test]
    fn fill32_repeats_the_pattern_from_the_first_byte() {
        let word = 0x4433_2211u32;
        for n in 0..=100 {
            for d in 0..4 {
                let mut buf = [0u8; 112];
                fill32(&mut buf[d..d + n], word);
                for i in 0..n {
                    assert_eq!(buf[d + i], word.to_le_bytes()[i % 4], "n={n} d={d} i={i}");
                }
                assert!(buf[..d].iter().chain(&buf[d + n..]).all(|&b| b == 0));
            }
        }
    }

    #[test]
    fn compare_matches_std_ordering() {
        let a = source();
        for n in 0..64 {
            for flip in 0..n {
                let mut b = a.clone();
                b[flip] = b[flip].wrapping_add(1);
                // SAFETY: in bounds.
                let r = unsafe { compare(a.as_ptr(), b.as_ptr(), n) };
                assert_eq!(r.signum(), a[..n].cmp(&b[..n]) as i32, "n={n} flip={flip}");
            }
            // SAFETY: in bounds.
            assert_eq!(unsafe { compare(a.as_ptr(), a.as_ptr(), n) }, 0);
        }
    }
}
