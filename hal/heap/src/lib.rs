//! A small heap over one fixed piece of RAM, for the one part of an image
//! that needs `alloc` (TLS, on its own thread).
//!
//! What others do: dlmalloc, Windows CE's LocalAlloc and the usual
//! embedded linked lists keep free blocks on lists threaded through the
//! memory, so a stray write corrupts the allocator's own pointers, and a
//! program that reads a block just after giving it back reads those. Ours
//! keeps no pointers and writes nothing into a block, free or not: blocks
//! lie end to end, each behind its length and the way back to the one
//! before, so a block given back joins its free neighbors at once. It is
//! safe code, and can't leave its piece whatever is written there.
//!
//! The first block long enough is given, the lowest: what is free stays in
//! one piece above. It isn't walked to: a table in the piece's end says of
//! each 8 KB of it where its first block starts and the most a free block
//! starting there may hold, and of each 32 of those the same, so only one
//! 8 KB is walked. (An old game's load made thousands of gaps a little too
//! short for the next ask: a walk past them all was half of its processor
//! time, X51v run rs9-solt, 2026-12-30.)

#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// A part's words, as a power of two, and the parts of a group.
const PART: u32 = 10;
const GROUP: usize = 32;
/// No block starts in the part.
const NONE: u32 = u32::MAX;
/// A piece shorter than this has no table: it is one part.
const TABLED: usize = 4 << PART;

/// What is known of a part: where its first block's head is, and the most
/// words a free block starting in it may have (never too few).
#[derive(Clone, Copy)]
struct Part {
    first: u32,
    most: u32,
}

impl Part {
    const fn of(w: u64) -> Self {
        Self {
            first: w as u32,
            most: (w >> 32) as u32,
        }
    }

    const fn word(self) -> u64 {
        self.first as u64 | (self.most as u64) << 32
    }
}

/// The heap: `w` is heads (the length in words, doubled, plus 1 if used;
/// above them, how far back the head before it is, 0 for the first) and the
/// blocks behind them.
pub struct Heap<'a> {
    w: &'a mut [u64],
    /// Each part, then each group's most.
    table: &'a mut [u64],
    parts: usize,
    /// The one part of a piece without a table.
    one: Part,
    /// Words held, headers included, and the most ever.
    held: usize,
    most: usize,
}

const fn head_word(n: usize, used: bool, back: usize) -> u64 {
    ((n as u64) << 1 | used as u64) | (back as u64) << 32
}

impl<'a> Heap<'a> {
    /// All of `w` free, but for the table's part of it.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new(w: &'a mut [u64]) -> Self {
        let (parts, table) = if w.len() < TABLED {
            (1, 0)
        } else {
            let p = w.len().div_ceil(1 << PART);
            (p, p + p.div_ceil(GROUP))
        };
        let (w, table) = w.split_at_mut(w.len() - table);
        let none = Part {
            first: NONE,
            most: 0,
        };
        table.fill(none.word());
        let mut h = Self {
            w,
            table,
            parts,
            one: none,
            held: 0,
            most: 0,
        };
        if let Some(n) = h.w.len().checked_sub(1) {
            h.w[0] = head_word(n, false, 0);
            h.starts(0, n);
        }
        h
    }

    /// Bytes held now, and the most ever (headers included).
    #[must_use]
    pub const fn held(&self) -> (usize, usize) {
        (self.held * 8, self.most * 8)
    }

    fn head(&self, i: usize) -> Option<(usize, bool)> {
        let h = *self.w.get(i)?;
        let n = (h as u32 >> 1) as usize;
        // a header written over ends the walk, never leaves the piece
        (n < self.w.len() - i && (h >> 32) as usize <= i).then_some((n, h & 1 != 0))
    }

    /// How far back the head before the one at `i` is.
    fn back(&self, i: usize) -> usize {
        (self.w[i] >> 32) as usize
    }

    /// The head at `i` written, its way back kept.
    fn set(&mut self, i: usize, n: usize, used: bool) {
        self.w[i] = head_word(n, used, self.back(i));
    }

    /// The head behind the block at `i` told how far back that is.
    fn behind(&mut self, i: usize, n: usize) {
        if let Some(w) = self.w.get_mut(i + 1 + n) {
            *w = *w & 0xFFFF_FFFF | ((n + 1) as u64) << 32;
        }
    }

    // ---- the table ----

    fn part_of(&self, i: usize) -> usize {
        if self.table.is_empty() { 0 } else { i >> PART }
    }

    fn part(&self, c: usize) -> Part {
        self.table.get(c).map_or(self.one, |&w| Part::of(w))
    }

    fn put(&mut self, c: usize, p: Part) {
        match self.table.get_mut(c) {
            Some(w) => *w = p.word(),
            None => self.one = p,
        }
    }

    /// A free block of `n` words starts at `i`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn starts(&mut self, i: usize, n: usize) {
        let c = self.part_of(i);
        let p = self.part(c);
        self.put(
            c,
            Part {
                first: p.first.min(i as u32),
                most: p.most.max(n as u32),
            },
        );
        if let Some(g) = self.table.get_mut(self.parts + c / GROUP) {
            *g = (*g).max(n as u64);
        }
    }

    /// No block starts at `i` any more: it is in the one that ends at `end`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn gone(&mut self, i: usize, end: usize) {
        self.w[i] &= !1;
        let c = self.part_of(i);
        let mut p = self.part(c);
        if p.first as usize == i {
            let next = end < self.w.len() && self.part_of(end) == c;
            p.first = if next { end as u32 } else { NONE };
            self.put(c, p);
        }
    }

    /// A block of `bytes`, 8-aligned: its first word's index.
    #[cfg_attr(target_os = "none", optimize(size))]
    // (one copy: a program asks from hundreds of places)
    #[inline(never)]
    pub fn take(&mut self, bytes: usize) -> Option<usize> {
        let want = bytes.div_ceil(8).max(1);
        let mut c = 0;
        while c < self.parts {
            let group = self.table.get(self.parts + c / GROUP);
            if group.is_some_and(|&m| m < want as u64) {
                c = (c / GROUP + 1) * GROUP;
                continue;
            }
            let end = ((c / GROUP + 1) * GROUP).min(self.parts);
            while c < end {
                if self.part(c).most as usize >= want
                    && let Some(at) = self.walk(c, want)
                {
                    return Some(at);
                }
                c += 1;
            }
            // (every part of it looked at: what it said was too much)
            let from = c - 1 - (c - 1) % GROUP;
            let most = (from..end).map(|c| self.part(c).most).max().unwrap_or(0);
            if let Some(g) = self.table.get_mut(self.parts + from / GROUP) {
                *g = u64::from(most);
            }
        }
        None
    }

    /// The first free block of `want` words that starts in part `c`; with
    /// none there, what the part has at most is known again.
    fn walk(&mut self, c: usize, want: usize) -> Option<usize> {
        let p = self.part(c);
        let (mut i, mut most) = (p.first as usize, 0);
        while self.part_of(i) == c
            && let Some((n, used)) = self.head(i)
        {
            if !used {
                if n >= want {
                    self.cut(i, n, want);
                    self.held += want + 1;
                    self.most = self.most.max(self.held);
                    return Some(i + 1);
                }
                most = most.max(n);
            }
            i += 1 + n;
        }
        self.put(
            c,
            Part {
                most: most as u32,
                ..p
            },
        );
        None
    }

    /// The block at `i`, `all` words long, made one of `words` in use, and
    /// what is left of it a free one.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn cut(&mut self, i: usize, all: usize, words: usize) {
        self.set(i, words, true);
        if words < all {
            let (rest, n) = (i + 1 + words, all - words - 1);
            self.w[rest] = head_word(n, false, words + 1);
            self.starts(rest, n);
            self.behind(rest, n);
        } else {
            self.behind(i, words);
        }
    }

    /// The block at `at` ([`Self::take`]'s) given back: whether it was one.
    #[cfg_attr(target_os = "none", optimize(size))]
    // (one copy: a program asks from hundreds of places)
    #[inline(never)]
    pub fn give(&mut self, at: usize) -> bool {
        let Some(mut i) = at.checked_sub(1) else {
            return false;
        };
        let Some((mut n, true)) = self.head(i) else {
            return false;
        };
        self.held = self.held.saturating_sub(n + 1);
        let next = i + 1 + n;
        if let Some((m, false)) = self.head(next) {
            n += 1 + m;
            self.gone(next, i + 1 + n);
        }
        let back = self.back(i);
        if back > 0 && self.head(i - back) == Some((back - 1, false)) {
            self.gone(i, i + 1 + n);
            i -= back;
            n += back;
        }
        self.set(i, n, false);
        self.starts(i, n);
        self.behind(i, n);
        true
    }

    /// The words of the block in use at `at`, if one is there.
    #[must_use]
    pub fn length(&self, at: usize) -> Option<usize> {
        match self.head(at.checked_sub(1)?)? {
            (n, true) => Some(n),
            _ => None,
        }
    }

    /// The block that reaches past word `at`, from its head on: where the head
    /// is, how many words lie behind it, whether it is used.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn block_at(&self, at: usize) -> Option<(usize, usize, bool)> {
        let last = self.part_of(at).min(self.parts - 1);
        let from = (0..=last)
            .rev()
            .map(|c| self.part(c).first as usize)
            .find(|&i| i <= at)?;
        self.block_from(from, at)
    }

    /// The same, looked for from the head at `i` on, for one after another.
    #[must_use]
    pub fn block_from(&self, mut i: usize, at: usize) -> Option<(usize, usize, bool)> {
        while let Some((n, used)) = self.head(i) {
            if i + 1 + n > at {
                return Some((i, n, used));
            }
            i += 1 + n;
        }
        None
    }

    /// The block of `words` whose first word is `at`, and no other: whether
    /// it was free.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn take_at(&mut self, at: usize, words: usize) -> bool {
        let Some(head) = at.checked_sub(1) else {
            return false;
        };
        let Some((i, n, false)) = self.block_at(head) else {
            return false;
        };
        let end = i + 1 + n;
        // (nothing between two heads is a block of none, which is allowed)
        if words == 0 || at.checked_add(words).is_none_or(|e| e > end) {
            return false;
        }
        if head > i {
            self.set(i, head - i - 1, false);
            self.w[head] = head_word(0, true, head - i);
            // (a block starts there: what is free in it is nothing)
            self.starts(head, 0);
        }
        self.cut(head, end - at, words);
        self.held += words + 1;
        self.most = self.most.max(self.held);
        true
    }

    /// The block at `at` ([`Self::take`]'s) made `words` long where it lies:
    /// cut short, or on into what is free behind it. False: not a block, or
    /// no room there; nothing changed.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn resize(&mut self, at: usize, words: usize) -> bool {
        let Some((n, true)) = at.checked_sub(1).and_then(|i| self.head(i)) else {
            return false;
        };
        let end = at + n;
        let free = match self.head(end) {
            Some((m, false)) => Some(m),
            _ => None,
        };
        let all = free.map_or(n, |m| n + 1 + m);
        if words == 0 || words > all {
            return false;
        }
        if free.is_some() {
            self.gone(end, at + all);
        }
        self.cut(at - 1, all, words);
        self.held = self.held + words - n;
        self.most = self.most.max(self.held);
        true
    }

    /// The first block whose head was written over, by what lies before it:
    /// that one's first word and its length in words. For a log: it walks
    /// them all.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn spoiled(&self) -> Option<(usize, usize)> {
        let (mut i, mut last) = (0, (0, 0));
        while i + 1 < self.w.len() {
            let Some((n, _)) = self.head(i) else {
                return Some(last);
            };
            last = (i + 1, n);
            i += 1 + n;
        }
        None
    }

    /// The piece itself.
    pub fn words(&mut self) -> &mut [u64] {
        self.w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The heads lie end to end, each knows the one before, no two free ones
    /// are neighbors, and the table says no less than there is.
    fn sound(h: &Heap<'_>) {
        let (mut i, mut back, mut was) = (0, 0, true);
        let mut firsts = vec![NONE; h.parts];
        while i < h.w.len() {
            let (n, used) = h.head(i).unwrap();
            assert_eq!(h.back(i), back);
            assert!(used || was, "two free ones side by side at {i}");
            let c = h.part_of(i);
            firsts[c] = firsts[c].min(i as u32);
            if !used {
                assert!(h.part(c).most as usize >= n, "a gap hidden at {i}");
                if let Some(&g) = h.table.get(h.parts + c / GROUP) {
                    assert!(g >= n as u64, "a gap hidden from its group");
                }
            }
            (i, back, was) = (i + 1 + n, n + 1, used);
        }
        assert_eq!(i, h.w.len());
        for (c, &f) in firsts.iter().enumerate() {
            assert_eq!(h.part(c).first, f, "part {c}");
        }
    }

    /// A piece with a table: the lowest gap long enough is always the one
    /// given, as a walk over all of them would.
    #[test]
    fn the_table_finds_what_a_walk_over_all_would() {
        let mut ram = vec![0u64; 90_000];
        let mut h = Heap::new(&mut ram);
        assert!(h.parts > 2 * GROUP);
        let mut live: Vec<(usize, usize, u64)> = Vec::new();
        let mut s = 0x7654_3211u32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as usize
        };
        let mut full = 0;
        for k in 0..12_000u64 {
            match rnd() % 9 {
                0..=4 => {
                    let n = 1 + rnd() % (4 << (rnd() % 12));
                    let (mut i, mut want) = (0, None);
                    while let Some((m, used)) = h.head(i) {
                        if !used && m >= n {
                            want = Some(i + 1);
                            break;
                        }
                        i += 1 + m;
                    }
                    let got = h.take(8 * n);
                    assert_eq!(got, want, "{n} words");
                    match got {
                        Some(at) => {
                            h.words()[at..at + n].fill(k);
                            live.push((at, n, k));
                        }
                        None => full += 1,
                    }
                }
                5 if !live.is_empty() => {
                    let j = rnd() % live.len();
                    let (at, n, v) = live[j];
                    let to = 1 + rnd() % (2 * n);
                    if h.resize(at, to) {
                        h.words()[at..at + to].fill(v);
                        live[j].1 = to;
                    }
                }
                6 => {
                    let (at, n) = (1 + rnd() % 85_000, 1 + rnd() % 300);
                    if h.take_at(at, n) {
                        h.words()[at..at + n].fill(k);
                        live.push((at, n, k));
                    }
                    let (i, m, _) = h.block_at(at).unwrap();
                    assert!(i <= at && at < i + 1 + m);
                    assert_eq!(h.block_at(at), h.block_from(0, at));
                }
                _ if !live.is_empty() => {
                    let (at, n, v) = live.swap_remove(rnd() % live.len());
                    assert_eq!(h.length(at), Some(n));
                    assert!(h.words()[at..at + n].iter().all(|&w| w == v));
                    assert!(h.give(at));
                    assert!(!h.give(at), "not twice");
                    assert!(h.words()[at..at + n].iter().all(|&w| w == v), "kept");
                }
                _ => {}
            }
            if k % 8 == 0 {
                sound(&h);
            }
        }
        assert!(full > 20, "{full}");
        for (at, ..) in live {
            assert!(h.give(at));
        }
        sound(&h);
        assert_eq!(h.held().0, 0);
        let all = h.w.len() - 1;
        assert_eq!(h.take(8 * all), Some(1), "whole again");
    }

    /// Whatever a program writes over the heads, and over the table: no
    /// panic, and nothing outside the piece.
    #[test]
    fn heads_and_a_table_written_over_do_no_harm() {
        let mut s = 0x2468_ACE1u32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as usize
        };
        for _ in 0..300 {
            let mut ram = vec![0u64; 6_000];
            let mut h = Heap::new(&mut ram);
            let mut live = Vec::new();
            for _ in 0..400 {
                match rnd() % 6 {
                    0 | 1 => live.extend(h.take(rnd() % 900)),
                    2 if !live.is_empty() => {
                        h.give(live.swap_remove(rnd() % live.len()));
                    }
                    3 if !live.is_empty() => {
                        h.resize(live[rnd() % live.len()], rnd() % 200);
                    }
                    4 => {
                        let at = rnd() % h.w.len();
                        h.w[at] = (rnd() as u64) << (rnd() % 40);
                    }
                    _ => {
                        let at = rnd() % h.table.len();
                        h.table[at] = (rnd() as u64) << (rnd() % 40);
                        let _ = h.block_at(rnd() % 7_000);
                        h.take_at(rnd() % 7_000, rnd() % 50);
                    }
                }
            }
        }
    }

    #[test]
    fn blocks_never_overlap_keep_their_bytes_and_all_come_back() {
        let mut ram = vec![0u64; 1_024];
        let mut h = Heap::new(&mut ram);
        let mut live: Vec<(usize, usize, u64)> = Vec::new();
        let mut s = 0x9E37_79B9u32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as usize
        };
        let (mut made, mut full) = (0, 0);
        for k in 0..20_000u64 {
            if rnd() % 5 < 3 {
                let bytes = rnd() % 900;
                if let Some(at) = h.take(bytes) {
                    let n = bytes.div_ceil(8);
                    h.words()[at..at + n].fill(k);
                    live.push((at, n, k));
                    made += 1;
                } else {
                    full += 1;
                }
            } else if !live.is_empty() {
                let (at, n, v) = live.swap_remove(rnd() % live.len());
                assert!(h.words()[at..at + n].iter().all(|&w| w == v));
                assert!(h.give(at));
                assert!(!h.give(at), "not twice");
            }
        }
        assert!(made > 5_000 && full > 100, "{made} {full}");
        for (at, n, v) in live {
            assert!(h.words()[at..at + n].iter().all(|&w| w == v));
            assert!(h.give(at));
        }
        assert_eq!(h.held().0, 0);
        assert!(h.take(1_023 * 8).is_some(), "whole again");
        assert!(h.take(0).is_none());
    }

    /// Every length of the walk's: none is refused while a gap would hold
    /// it, and each hint is a block's start.
    #[test]
    fn a_hint_never_hides_a_gap_nor_points_inside_a_block() {
        let mut ram = vec![0u64; 2_048];
        let mut h = Heap::new(&mut ram);
        let mut live: Vec<usize> = Vec::new();
        let mut s = 0x1234_5679u32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as usize
        };
        let mut full = 0;
        for _ in 0..30_000 {
            if rnd() % 9 < 5 {
                let bytes = 1 + rnd() % (8 << (rnd() % 9));
                match h.take(bytes) {
                    Some(at) => live.push(at),
                    None => {
                        full += 1;
                        let (mut i, mut run) = (0, 0);
                        while let Some((n, used)) = h.head(i) {
                            run = if used { 0 } else { run + n + 1 };
                            assert!(run <= bytes.div_ceil(8), "{run} free, {bytes} refused");
                            i += 1 + n;
                        }
                    }
                }
            } else if !live.is_empty() {
                let at = live.swap_remove(rnd() % live.len());
                assert!(h.give(at));
            }
            sound(&h);
        }
        assert!(full > 100, "{full}");
    }

    /// Among blocks that come and go: as long as asked, its bytes kept, the
    /// others' untouched, no gap hidden, all whole again at the end.
    #[test]
    fn a_block_grows_and_shrinks_where_it_lies() {
        let mut ram = vec![0u64; 2_048];
        let mut h = Heap::new(&mut ram);
        let mut live: Vec<(usize, usize, u64)> = Vec::new();
        let mut s = 0x0BAD_CAFEu32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as usize
        };
        let (mut grown, mut cut, mut not) = (0, 0, 0);
        for k in 0..30_000u64 {
            match rnd() % 7 {
                0..=2 => {
                    let n = 1 + rnd() % 60;
                    if let Some(at) = h.take(8 * n) {
                        h.words()[at..at + n].fill(k);
                        live.push((at, n, k));
                    }
                }
                3 | 4 if !live.is_empty() => {
                    let j = rnd() % live.len();
                    let (at, n, v) = live[j];
                    let to = 1 + rnd() % 90;
                    let next = live.iter().map(|l| l.0 - 1).filter(|&b| b >= at + n);
                    let room = next.min().unwrap_or(2_048) - at;
                    assert_eq!(h.resize(at, to), to <= room, "{to} in {room}");
                    if to <= room {
                        assert!(h.words()[at..at + n.min(to)].iter().all(|&w| w == v));
                        h.words()[at..at + to].fill(v);
                        live[j].1 = to;
                        *(if to > n { &mut grown } else { &mut cut }) += 1;
                    } else {
                        not += 1;
                    }
                }
                _ if !live.is_empty() => {
                    let (at, n, v) = live.swap_remove(rnd() % live.len());
                    assert!(h.words()[at..at + n].iter().all(|&w| w == v));
                    assert!(h.give(at));
                }
                _ => {}
            }
            assert_eq!(h.spoiled(), None);
            let sum: usize = live.iter().map(|l| l.1 + 1).sum();
            assert_eq!(h.held().0, sum * 8);
            sound(&h);
        }
        assert!(grown > 400 && cut > 400 && not > 100, "{grown} {cut} {not}");
        assert!(!h.resize(0, 1) && !h.resize(1, 0));
        for (at, ..) in live {
            assert!(h.give(at));
        }
        assert!(h.take(2_047 * 8).is_some(), "whole again");
    }

    #[test]
    fn a_block_is_had_at_the_very_place_asked_for() {
        let mut ram = [0u64; 64];
        let mut h = Heap::new(&mut ram);
        let a = h.take(8 * 4).unwrap();
        assert_eq!((a, h.block_at(2)), (1, Some((0, 4, true))));
        assert_eq!(h.block_at(20), Some((5, 58, false)));
        assert!(!h.take_at(3, 2) && !h.take_at(5, 2), "used");
        assert!(!h.take_at(60, 5) && !h.take_at(0, 1) && !h.take_at(20, 0));
        assert!(h.take_at(20, 10) && !h.take_at(20, 10));
        assert_eq!(h.block_at(20), Some((19, 10, true)));
        assert_eq!(h.block_at(10), Some((5, 13, false)));
        assert_eq!(h.block_at(40), Some((30, 33, false)));
        // from the first free word, and to the last
        assert!(h.take_at(6, 13) && h.take_at(31, 33));
        assert!(h.take(1).is_none());
        assert!(h.give(20) && h.give(6) && h.give(31) && h.give(a));
        assert_eq!((h.held().0, h.take(8 * 63)), (0, Some(1)), "whole again");
    }

    #[test]
    fn a_block_given_back_before_the_others_is_found_again() {
        let mut ram = [0u64; 64];
        let mut h = Heap::new(&mut ram);
        let all: Vec<usize> = (0..8).map(|_| h.take(32).unwrap()).collect();
        sound(&h);
        assert!(h.give(all[5]) && h.give(all[2]));
        assert_eq!(h.take(40).unwrap(), 41, "too long for either");
        assert_eq!(h.take(32), Some(all[2]));
        assert_eq!(h.take(32), Some(all[5]));
    }

    #[test]
    fn no_room_odd_places_and_a_spoiled_header_are_refused() {
        assert!(Heap::new(&mut []).take(1).is_none());
        assert!(Heap::new(&mut [0]).take(1).is_none());
        let mut ram = [0u64; 64];
        let mut h = Heap::new(&mut ram);
        assert!(!h.give(0) && !h.give(1) && !h.give(1_000));
        let a = h.take(8).unwrap();
        h.words()[a + 1] = u64::MAX;
        assert!(h.take(8).is_none(), "the walk ends there");
        assert!(h.give(a));
    }
}
