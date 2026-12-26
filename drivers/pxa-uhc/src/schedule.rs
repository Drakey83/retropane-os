//! Which interrupt endpoint is asked in which frame.
//!
//! The controller walks one of 32 lists each millisecond, picked by the
//! frame number's low five bits; an endpoint asked every `2^k` frames is in
//! every `2^k`th list. The textbook's tree (the OHCI specification's figure,
//! Windows CE's driver) keeps 31 to 63 placeholder descriptors in memory,
//! which the controller reads every frame. Here an endpoint's own link is
//! enough: the lists are ordered from the longest interval to the shortest,
//! and every list holding an endpoint agrees on what follows it, because a
//! shorter power of two divides the longer one. No placeholder is ever
//! fetched, and an idle keyboard costs one descriptor read every 8 frames.

/// The controller's lists.
pub const SLOTS: usize = 32;
/// The most bus time (us) given to interrupt endpoints in one frame: USB's
/// own 90% ceiling for periodic transfers at full and low speed.
pub const FRAME_US: u16 = 900;

/// One endpoint's want.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Want {
    /// Asked every `1 << log2` frames (0-5).
    pub log2: u8,
    /// One transaction's bus time, us.
    pub us: u16,
}

/// Where each endpoint goes: the first of each list, and what follows each
/// endpoint (indexes into the wants).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Plan<const N: usize> {
    /// Each list's first endpoint.
    pub heads: [Option<u8>; SLOTS],
    /// Each endpoint's follower.
    pub next: [Option<u8>; N],
}

/// `2^k` frames for a device's asked interval (ms): never slower than it
/// asked, up to 32.
#[must_use]
pub const fn log2_of(interval_ms: u8) -> u8 {
    match interval_ms {
        0 | 1 => 0,
        2..=3 => 1,
        4..=7 => 2,
        8..=15 => 3,
        16..=31 => 4,
        _ => 5,
    }
}

/// One interrupt transaction's worst bus time (us, rounded up; USB 2.0
/// 5.11.3), `bytes` long.
#[must_use]
pub const fn cost_us(bytes: u16, low_speed: bool) -> u16 {
    // bits after worst stuffing (7/6), in ns a bit
    let bits = 32 + (bytes as u32 * 8 * 7).div_ceil(6);
    let ns = if low_speed {
        64_060 + 667 * bits
    } else {
        9_107 + 84 * bits
    };
    ns.div_ceil(1000) as u16
}

/// A plan for `wants`, each in the frames with the least taken; `None` when
/// some frame would pass [`FRAME_US`].
#[must_use]
pub fn plan<const N: usize>(wants: &[Option<Want>; N]) -> Option<Plan<N>> {
    let mut load = [0u16; SLOTS];
    let mut phase = [0u8; N];
    // the shortest intervals first: they have the fewest places to go
    for log2 in 0..=5u8 {
        for (i, w) in wants.iter().enumerate() {
            let Some(w) = w.filter(|w| w.log2 == log2) else {
                continue;
            };
            let step = 1usize << log2;
            let worst =
                |p: usize| -> u16 { (p..SLOTS).step_by(step).map(|s| load[s]).max().unwrap_or(0) };
            let p = (0..step).min_by_key(|&p| worst(p))?;
            if worst(p).saturating_add(w.us) > FRAME_US {
                return None;
            }
            (p..SLOTS).step_by(step).for_each(|s| load[s] += w.us);
            phase[i] = p as u8;
        }
    }
    // the first endpoint at or after (`log2`, index) in list order that is
    // in list `slot`
    let first = |slot: usize, after: Option<(u8, usize)>| -> Option<u8> {
        for log2 in (0..=5u8).rev() {
            for (i, w) in wants.iter().enumerate() {
                let later = after.is_none_or(|(l, j)| log2 < l || (log2 == l && i > j));
                if later
                    && w.is_some_and(|w| w.log2 == log2)
                    && slot % (1 << log2) == usize::from(phase[i])
                {
                    return Some(i as u8);
                }
            }
        }
        None
    };
    let mut out = Plan {
        heads: [None; SLOTS],
        next: [None; N],
    };
    for (s, h) in out.heads.iter_mut().enumerate() {
        *h = first(s, None);
    }
    for (i, n) in out.next.iter_mut().enumerate() {
        if let Some(w) = wants[i] {
            *n = first(usize::from(phase[i]), Some((w.log2, i)));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn w(log2: u8, us: u16) -> Option<Want> {
        Some(Want { log2, us })
    }

    /// The endpoints list `s` reaches, as the controller walks it.
    fn walk<const N: usize>(p: &Plan<N>, s: usize) -> Vec<u8> {
        let mut v = Vec::new();
        let mut at = p.heads[s];
        while let Some(i) = at {
            v.push(i);
            assert!(v.len() <= N, "a list that loops");
            at = p.next[usize::from(i)];
        }
        v
    }

    #[test]
    fn every_endpoint_is_asked_at_its_interval_and_no_other_time() {
        // every mix of intervals for five endpoints
        for mix in 0..6usize.pow(5) {
            let mut wants = [None; 8];
            let mut m = mix;
            for x in wants.iter_mut().take(5) {
                *x = w((m % 6) as u8, 60);
                m /= 6;
            }
            let p = plan(&wants).unwrap();
            for i in 0..5u8 {
                let at: Vec<usize> = (0..SLOTS).filter(|&s| walk(&p, s).contains(&i)).collect();
                let step = 1 << wants[usize::from(i)].unwrap().log2;
                assert_eq!(at.len(), SLOTS / step, "mix {mix} endpoint {i}: {at:?}");
                assert!(at.windows(2).all(|x| x[1] - x[0] == step));
            }
        }
    }

    #[test]
    fn slow_keyboards_are_spread_over_the_frames() {
        // eight low-speed keyboards at 8 ms: one a frame, where all in one
        // frame would be 8 x 136 us, past the ceiling
        let us = cost_us(8, true);
        assert!((130..=140).contains(&us), "{us}");
        let p = plan(&[w(3, us); 8]).unwrap();
        assert!((0..SLOTS).all(|s| walk(&p, s).len() == 1));
    }

    #[test]
    fn a_frame_past_the_ceiling_is_refused() {
        assert!(plan(&[w(0, 450), w(0, 450), None]).is_some());
        assert!(plan(&[w(0, 450), w(0, 451), None]).is_none());
        assert_eq!(plan::<3>(&[None; 3]).unwrap().heads, [None; SLOTS]);
    }

    #[test]
    fn an_interval_is_never_slower_than_asked() {
        for ms in 1..=255u8 {
            let got = 1u32 << log2_of(ms);
            assert!(got <= u32::from(ms) && (got * 2 > u32::from(ms) || got == 32));
        }
        assert_eq!(log2_of(0), 0);
    }
}
