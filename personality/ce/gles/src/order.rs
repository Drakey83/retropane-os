//! The triangles of a list in the order that joins the most of them.
//!
//! Iterate, don't imitate. Windows Mobile's GLES driver sends a list's
//! triangles as the program has them, and so did ours, joining only those
//! that happened to come one after another: 1.2 triangles a shape in
//! Heretic's busy frames, where 2.4 were to be had for 31% fewer words
//! (2026-12-29, its recorded frames). A model's list is the same every
//! frame, so the order is worked out once, when the same list comes a second
//! time, and is then a look and a compare.

use alloc::vec::Vec;

/// Lists kept at a time (a power of two), and the most corners in one.
const LISTS: usize = 256;
const MOST: usize = 6_144;
/// All that is kept, in bytes: past it, all of it goes.
const ROOM: usize = 192 * 1024;

/// One list, as the program has it, and its triangles' order (none yet: it
/// was seen once).
#[derive(Default)]
struct List {
    raw: Vec<u8>,
    order: Vec<u16>,
    /// Its corners from the least up, each once.
    once: Vec<u16>,
}

impl List {
    const fn bytes(&self) -> usize {
        self.raw.len() + 2 * (self.order.len() + self.once.len())
    }
}

/// The lists seen.
#[derive(Default)]
pub struct Orders {
    lists: Vec<List>,
    held: usize,
}

impl Orders {
    /// Where the order of the list `raw` (names of `each` bytes, lying at
    /// `at`) is, for [`Self::at`]; none where it is new or too long.
    pub fn of(&mut self, at: u32, raw: &[u8], each: usize) -> Option<usize> {
        let corners = raw.len() / each;
        if !(6..=MOST).contains(&corners) {
            return None;
        }
        if self.lists.is_empty() || self.held > ROOM {
            self.lists.clear();
            self.lists.resize_with(LISTS, List::default);
            self.held = 0;
        }
        let mixed = (at >> 1 ^ corners as u32).wrapping_mul(0x9E37_79B1);
        let slot = (mixed >> 24) as usize % LISTS;
        let l = &mut self.lists[slot];
        if l.raw != raw {
            self.held -= l.bytes();
            l.order.clear();
            l.once.clear();
            l.raw.clear();
            l.raw.extend_from_slice(raw);
            self.held += raw.len();
            return None;
        }
        if l.order.is_empty() {
            l.order = joined(raw, each);
            l.once = once(raw, each);
            self.held += 2 * (l.order.len() + l.once.len());
        }
        Some(slot)
    }

    /// The order [`Self::of`] found: which triangle comes at each place.
    pub fn at(&self, slot: usize) -> &[u16] {
        self.lists.get(slot).map_or(&[], |l| &l.order)
    }

    /// The corners of the list [`Self::of`] found, from the least up, each
    /// once.
    ///
    /// Iterate: a list names a model's corner five or six times, and every
    /// draw went through it whole for the least and the most and again to
    /// place each corner the first time it came. Kept with the order, it is
    /// gone through once, and the corners in the order they lie in memory.
    pub fn once(&self, slot: usize) -> &[u16] {
        self.lists.get(slot).map_or(&[], |l| &l.once)
    }
}

/// Name `k` of the list `raw`, `each` bytes a name.
fn name(raw: &[u8], each: usize, k: usize) -> u32 {
    let b = &raw[k * each..][..each];
    b.iter().rev().fold(0, |v, &b| v << 8 | u32::from(b))
}

/// The names of a list from the least up, each once: a mark for each, read
/// in order. (Sorting them took 3 KB of code and looked at each a dozen
/// times.)
fn once(raw: &[u8], each: usize) -> Vec<u16> {
    let mut marks = alloc::vec![0u32; 2048];
    for k in 0..raw.len() / each {
        let n = usize::from(name(raw, each, k) as u16);
        marks[n / 32] |= 1 << (n % 32);
    }
    let mut all = Vec::new();
    for (k, mut m) in (0u32..).zip(marks) {
        while m != 0 {
            all.push((32 * k + m.trailing_zeros()) as u16);
            m &= m - 1;
        }
    }
    all
}

/// `v` from the least up, by its low 48 bits: by each byte in turn, the
/// lowest first.
///
/// Iterate: the library's own sort is made for any order of anything and is
/// 9.5 KB here; six bytes counted are six walks whatever the list, in a
/// twentieth of the code.
pub fn sort(v: &mut Vec<u64>) {
    let mut other = alloc::vec![0; v.len()];
    for shift in (0..48).step_by(8) {
        let digit = |x: u64| (x >> shift) as usize & 255;
        let mut starts = [0u32; 256];
        for &x in &*v {
            starts[digit(x)] += 1;
        }
        let mut sum = 0;
        for s in &mut starts {
            sum += core::mem::replace(s, sum);
        }
        for &x in &*v {
            let to = &mut starts[digit(x)];
            other[*to as usize] = x;
            *to += 1;
        }
        core::mem::swap(v, &mut other);
    }
}

/// Which triangles of the list come after which: from each one left, the
/// way of its three sides that goes on the longest.
fn joined(raw: &[u8], each: usize) -> Vec<u16> {
    let name = |k: usize| name(raw, each, k);
    let count = raw.len() / each / 3;
    let corners = |t: usize| [name(3 * t), name(3 * t + 1), name(3 * t + 2)];
    let side = |a: u32, b: u32| a.min(b) << 16 | a.max(b);
    // every side, and in the low half the triangle it is of
    let mut sides: Vec<u64> = Vec::with_capacity(3 * count);
    for t in 0..count {
        let [a, b, c] = corners(t);
        sides.extend([(a, b), (b, c), (c, a)].map(|(a, b)| u64::from(side(a, b)) << 16 | t as u64));
    }
    sort(&mut sides);
    let mut left = alloc::vec![true; count];
    let mut order = Vec::with_capacity(count);
    // the triangles on from `t` over the side `a`, `b`, each taken
    let on = |t: usize, (mut a, mut b): (u32, u32), left: &mut [bool], to: &mut Vec<u16>| {
        left[t] = false;
        to.push(t as u16);
        loop {
            let s = u64::from(side(a, b));
            let from = sides.partition_point(|x| x >> 16 < s);
            let next = sides[from..]
                .iter()
                .take_while(|&x| x >> 16 == s)
                .map(|&x| x as u16)
                .find(|&t| left[usize::from(t)]);
            let Some(t) = next else { break };
            left[usize::from(t)] = false;
            to.push(t);
            let new = corners(t.into()).into_iter().find(|&c| c != a && c != b);
            (a, b) = (b, new.unwrap_or(a));
        }
    };
    let mut run = Vec::new();
    let mut best = Vec::new();
    for t in 0..count {
        if !left[t] {
            continue;
        }
        best.clear();
        let [a, b, c] = corners(t);
        for way in [(b, c), (c, a), (a, b), (c, b), (a, c), (b, a)] {
            run.clear();
            on(t, way, &mut left, &mut run);
            for &k in &run {
                left[usize::from(k)] = true;
            }
            if run.len() > best.len() {
                core::mem::swap(&mut run, &mut best);
            }
        }
        for &k in &best {
            left[usize::from(k)] = false;
        }
        order.extend_from_slice(&best);
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(names: &[u16]) -> Vec<u8> {
        names.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// A band of `n` triangles, given every other one first.
    fn band(n: u16) -> Vec<u16> {
        let every = (0..n).step_by(2).chain((1..n).step_by(2));
        every.flat_map(|k| [k, k + 1, k + 2]).collect()
    }

    #[test]
    fn a_shuffled_band_is_one_run_again() {
        let raw = bytes(&band(40));
        let order = joined(&raw, 2);
        let first: Vec<u16> = order
            .iter()
            .map(|&t| band(40)[3 * usize::from(t)])
            .collect();
        assert_eq!(first, (0..40).collect::<Vec<_>>());
    }

    #[test]
    fn a_sort_by_bytes_is_the_librarys() {
        let mut x = 7u64;
        for n in [0, 1, 2, 300, 5000] {
            let mut v: Vec<u64> = (0..n)
                .map(|_| {
                    x = x.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
                    x >> 16
                })
                .collect();
            let mut want = v.clone();
            want.sort_unstable();
            sort(&mut v);
            assert_eq!(v, want);
        }
    }

    #[test]
    fn every_triangle_comes_once() {
        // any names at all, doubled and broken triangles among them
        let mut x = 1u32;
        let names: Vec<u16> = (0..900)
            .map(|_| {
                x = x.wrapping_mul(69_069).wrapping_add(1);
                (x >> 16) as u16 % 40
            })
            .collect();
        let mut order = joined(&bytes(&names), 2);
        order.sort_unstable();
        assert_eq!(order, (0..300).collect::<Vec<_>>());
    }

    #[test]
    fn a_list_is_ordered_when_it_comes_again_and_not_once_it_changed() {
        let mut o = Orders::default();
        let (a, b) = (bytes(&band(40)), bytes(&band(38)));
        assert_eq!(o.of(0x1000, &a, 2), None);
        let slot = o.of(0x1000, &a, 2).unwrap();
        assert_eq!(o.at(slot).len(), 40);
        assert_eq!(o.once(slot), (0..42).collect::<Vec<_>>());
        let mut other = a.clone();
        other[0] = 9;
        assert_eq!(o.of(0x1000, &other, 2), None, "the same place, new names");
        assert!(o.of(0x1000, &other, 2).is_some());
        // too short to gain, and too long to keep
        assert_eq!(o.of(0x1000, &b[..6], 2), None);
        assert_eq!(o.of(0x1000, &alloc::vec![0; 2 * MOST + 6], 2), None);
        // never more than its room, whatever comes
        for k in 0..400 {
            for _ in 0..2 {
                let _ = o.of(k * 4096, &alloc::vec![k as u8; 6000], 2);
            }
            assert!(o.held <= ROOM + 3 * 6000);
            assert_eq!(o.held, o.lists.iter().map(List::bytes).sum());
        }
    }
}
