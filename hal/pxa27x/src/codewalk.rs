//! What a line of code costs that isn't in the instruction cache: a path of
//! jumps, one a cache line, laid in whatever memory is asked about and
//! walked against the clock.
//!
//! Rule 0: the textbook times a memory with data and takes its code to cost
//! the same; the instruction cache fills by itself and nothing here says it
//! does. This one runs code, in an order no fetch ahead can guess.

/// Words in a cache line.
pub const LINE: usize = 8;
/// Lines of a path the cache (1,024) can't hold: each is a miss.
pub const LINES: usize = 1536;
/// (no factor in common with [`LINES`] or a power of two: every line once)
#[cfg(any(test, target_os = "none"))]
const STEP: usize = 607;

/// Lays a path over the first `lines` of `to`: a jump in each line's first
/// word, the last goes back to who called.
#[cfg(any(test, target_os = "none"))]
fn lay(to: &mut [u32], lines: usize) {
    let mut at = 0;
    for k in 0..lines {
        let next = (at + STEP) % lines;
        to[at * LINE] = if k + 1 == lines {
            0xE12F_FF1E // bx lr
        } else {
            let words = (next * LINE) as i32 - (at * LINE) as i32 - 2;
            0xEA00_0000 | words as u32 & 0x00FF_FFFF // b next
        };
        at = next;
    }
}

/// Nanoseconds a line of a path of `lines` laid in `at`, over `rounds`.
/// `at` starts on a cache line and has [`LINE`] words for each.
///
/// # Panics
/// `at` too short or off its line.
#[cfg(target_os = "none")]
pub fn time(at: &mut [u32], lines: usize, rounds: u32) -> u32 {
    use crate::{cpu, rt};
    assert!(at.len() >= lines * LINE && at.as_ptr().addr().is_multiple_of(LINE * 4));
    lay(at, lines);
    cpu::clean_invalidate_range(at.as_ptr().addr() as u32, (lines * LINE * 4) as u32);
    // SAFETY: `at` holds, written out and with no older line of it in the
    // instruction cache, `lines` ARM words that jump among themselves and
    // return by the link register (the test below walks them); they touch no
    // other register and no memory. What the kernel may read it may run
    // (ARMv5 has no bar against it).
    let path: extern "C" fn() = unsafe { core::mem::transmute(at.as_ptr()) };
    path();
    let t = rt::ticks();
    for _ in 0..rounds {
        path();
    }
    let t = rt::ticks().wrapping_sub(t);
    let all = u64::from(rounds.max(1)) * lines.max(1) as u64;
    (u64::from(t) * 1_000_000_000 / u64::from(rt::TICK_HZ) / all) as u32
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    #[test]
    fn a_path_meets_every_line_once_and_goes_back() {
        for lines in [512, LINES] {
            let mut words = vec![0u32; lines * LINE];
            lay(&mut words, lines);
            let (mut at, mut seen) = (0usize, vec![false; lines]);
            loop {
                assert!(at.is_multiple_of(LINE) && !seen[at / LINE]);
                seen[at / LINE] = true;
                let w = words[at];
                if w == 0xE12F_FF1E {
                    break;
                }
                assert_eq!(w >> 24, 0xEA);
                let off = ((w << 8) as i32) >> 8;
                at = (at as i32 + 2 + off) as usize;
            }
            assert!(seen.iter().all(|&s| s));
        }
    }
}
