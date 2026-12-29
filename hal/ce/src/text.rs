//! The parts of the C library that need no machine: checked on the PC.

/// The next of `rand`'s numbers, 0 to 32,767 (`RAND_MAX` as Windows
/// documents it). The sequence is the linear congruential one of ISO C's
/// own example, by its published constants; Microsoft documents the range,
/// not the sequence, so a program can't rely on theirs.
#[must_use]
pub const fn rand(state: u32) -> (u32, i32) {
    let next = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
    (next, ((next >> 16) & 0x7FFF) as i32)
}

/// Windows' `SYSTEMTIME` of the `s`th second after 1970-01-01 00:00: year,
/// month, day of the week (0 a Sunday), day, hour, minute, second and the
/// `ms` given. (The years start in March: then a leap day ends one, and a
/// day's month is one division.)
#[must_use]
pub const fn system_time(s: u32, ms: u16) -> [u16; 8] {
    let day = s / 86_400;
    let z = day + 719_468;
    let of_era = z % 146_097;
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    [
        (year + z / 146_097 * 400 + (month <= 2) as u32) as u16,
        month as u16,
        ((day + 4) % 7) as u16,
        (of_year - (153 * m + 2) / 5 + 1) as u16,
        (s / 3_600 % 24) as u16,
        (s / 60 % 60) as u16,
        (s % 60) as u16,
        ms,
    ]
}

/// Sorts `n` things by `less` (whether the first comes before the second)
/// and `swap`: a heap sort. The C library's quicksort takes a stack and,
/// on bad input, n squared steps; this takes neither, on any input.
pub fn sort(
    n: usize,
    less: &mut dyn FnMut(usize, usize) -> bool,
    swap: &mut dyn FnMut(usize, usize),
) {
    let mut sink = |mut at: usize, end: usize, swap: &mut dyn FnMut(usize, usize)| {
        loop {
            let mut child = 2 * at + 1;
            if child >= end {
                return;
            }
            if child + 1 < end && less(child, child + 1) {
                child += 1;
            }
            if !less(at, child) {
                return;
            }
            swap(at, child);
            at = child;
        }
    };
    for at in (0..n / 2).rev() {
        sink(at, n, swap);
    }
    for end in (1..n).rev() {
        swap(0, end);
        sink(0, end, swap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_has_its_date() {
        assert_eq!(system_time(0, 5), [1970, 1, 4, 1, 0, 0, 0, 5]);
        assert_eq!(system_time(951_827_696, 0), [2000, 2, 2, 29, 12, 34, 56, 0]);
        assert_eq!(
            system_time(1_798_243_199, 999),
            [2026, 12, 5, 25, 23, 59, 59, 999]
        );
        assert_eq!(system_time(1_798_243_200, 0), [2026, 12, 6, 26, 0, 0, 0, 0]);
        // each day follows the one before
        let mut last = system_time(0, 0);
        for day in 1..49_000 {
            let t = system_time(day * 86_400, 0);
            let next = t[3] == last[3] + 1 && t[..2] == last[..2];
            let month = t[3] == 1 && last[3] >= 28 && (t[1] == last[1] + 1 || t[1] == 1);
            assert!((next || month) && t[2] == (last[2] + 1) % 7, "{t:?}");
            last = t;
        }
    }

    #[test]
    fn sorts_anything_and_stays_inside() {
        let mut s = 7u32;
        for n in 0..200usize {
            let v: Vec<i32> = (0..n)
                .map(|_| {
                    let (next, r) = rand(s);
                    s = next;
                    r % 50
                })
                .collect();
            let mut want = v.clone();
            want.sort_unstable();
            let got = std::cell::RefCell::new(v);
            sort(
                n,
                &mut |a, b| got.borrow()[a] < got.borrow()[b],
                &mut |a, b| got.borrow_mut().swap(a, b),
            );
            assert_eq!(got.into_inner(), want);
        }
    }

    #[test]
    fn a_guard_reads_its_own_two_words() {
        // Each instruction reads [its own address + 8 + 0].
        let g = crate::guard(5, 0x7800_1234);
        assert_eq!((g[2], g[3]), (5, 0x7800_1234));
        assert_eq!(g.len() * 4, crate::GUARD as usize);
        assert!(g[..2].iter().all(|i| i & 0xFFF == 0));
    }
}
