//! `VirtualAlloc`'s regions: which there are, and which of their pages the
//! program was given. Checked on the PC.
//!
//! Rule 0. Windows CE keeps page tables for this and faults on what is only
//! reserved. A region here is a block of the process's heap, whose pages take
//! memory only once touched, so reserving costs nothing and giving a page is
//! a bit set. A page is made zeros when given, not when reserved. (What isn't
//! given doesn't fault: only a program with a bug could tell.)
//!
//! A region may lie right behind another, as Windows CE's do: the memory
//! manager many ported games carry (dlmalloc's `sbrk`) gives a piece of
//! memory that runs on from the last region into the new one. With a gap
//! between, Wolfenstein 3D and Spear of Destiny wrote into it, over what
//! wasn't theirs, and ended as they started (the X51v, 2026-12-30). So the
//! regions behind each other share one block, which grows, and the bits lie
//! apart from it.

use alloc::vec::Vec;

/// A page.
pub const PAGE: usize = 4096;
/// Regions begin at a multiple of this where the program picks the place.
pub const STEP: usize = 0x1_0000;

/// What a page is, and for how many bytes from it on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// In use, in the region that begins there.
    Given(usize, usize),
    /// Reserved, in the region that begins there.
    Kept(usize, usize),
    /// A region can be had here.
    Free(usize),
    /// In use, and nothing free behind it.
    End,
}

struct Region {
    /// The heap's block, others' too that lie behind each other.
    block: usize,
    base: usize,
    pages: usize,
    /// A bit a page: given.
    bits: Vec<u8>,
}

impl Region {
    const fn end(&self) -> usize {
        self.base + self.pages * PAGE
    }

    fn given(&self, k: usize) -> bool {
        self.bits[k / 8] >> (k % 8) & 1 != 0
    }
}

/// All of them.
///
/// The list takes room only as a program asks for regions: a game with a
/// memory manager of its own has hundreds, most programs none.
pub struct Regions(Vec<Region>);

/// The pages of a region of `len` bytes; `None`: none, or too many.
fn pages_of(len: usize) -> Option<usize> {
    let pages = len.div_ceil(PAGE);
    (pages > 0 && pages < usize::MAX / PAGE / 2).then_some(pages)
}

impl Default for Regions {
    fn default() -> Self {
        Self::new()
    }
}

impl Regions {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// The bytes a block needs for a region of `len`, wherever it lies.
    #[must_use]
    pub fn need(len: usize) -> Option<usize> {
        pages_of(len).map(|p| (p + 1) * PAGE)
    }

    /// A region of `len` bytes in the block at `block`, at `base` or the
    /// first page's start, none of it given yet: where it is. `None`: no
    /// room to list it.
    ///
    /// # Safety
    /// `block` is [`Self::need`] bytes, or holds `base` and as many whole
    /// pages from there; those are no one else's until [`Self::free`].
    pub unsafe fn add(&mut self, block: *mut u8, base: Option<usize>, len: usize) -> Option<usize> {
        self.0.try_reserve(1).ok()?;
        let pages = pages_of(len)?;
        let mut bits = Vec::new();
        bits.try_reserve_exact(pages.div_ceil(8)).ok()?;
        bits.resize(pages.div_ceil(8), 0);
        let block = block as usize;
        let base = base.unwrap_or(block.next_multiple_of(PAGE));
        self.0.push(Region {
            block,
            base,
            pages,
            bits,
        });
        Some(base)
    }

    /// The pages `at..at + len` touches: given, zeros if they weren't, or
    /// taken back. Where the first starts; `None`: they aren't in a region.
    pub fn give(&mut self, at: usize, len: usize, give: bool) -> Option<usize> {
        let end = at.checked_add(len.max(1))?;
        let inside = |r: &&mut Region| at >= r.base && end <= r.end();
        let r = self.0.iter_mut().find(inside)?;
        let first = (at - r.base) / PAGE;
        for k in first..(end - r.base).div_ceil(PAGE) {
            if give && !r.given(k) {
                // SAFETY: a page of the block, no one else's but the
                // program's (`add`).
                unsafe { ((r.base + k * PAGE) as *mut u8).write_bytes(0, PAGE) };
            }
            let bit = 1 << (k % 8);
            if give {
                r.bits[k / 8] |= bit;
            } else {
                r.bits[k / 8] &= !bit;
            }
        }
        Some(r.base + first * PAGE)
    }

    /// The region page `at` is in: where it begins, how many bytes from `at`
    /// on are like it, and whether they are given.
    #[must_use]
    pub fn about(&self, at: usize) -> Option<(usize, usize, bool)> {
        let r = self.0.iter().find(|r| at >= r.base && at < r.end())?;
        let first = (at - r.base) / PAGE;
        let end = (first..r.pages).find(|&k| r.given(k) != r.given(first));
        let run = (end.unwrap_or(r.pages) - first) * PAGE;
        Some((r.base, run, r.given(first)))
    }

    /// Where the first region may begin in a free block whose head is at
    /// `head`: right there, if one ends there (its block grows).
    fn first_in(&self, head: usize) -> usize {
        let behind = self.0.iter().any(|r| r.end() == head);
        (if behind { head } else { head + 8 }).next_multiple_of(STEP)
    }

    /// What `VirtualQuery` says of the page at `at` in the heap `h`, which
    /// lies at `base`: a program's own memory manager walks from answer to
    /// answer until it finds a free place long enough, and asks for just that
    /// one ([`Self::at`]). So what is called free can be had, and each
    /// answer is as long as it is true.
    #[must_use]
    pub fn page(&self, h: &rp_heap::Heap<'_>, base: usize, at: usize) -> Page {
        if let Some((own, len, given)) = self.about(at) {
            return if given {
                Page::Given(own, len)
            } else {
                Page::Kept(own, len)
            };
        }
        // (no gap is told of past the next region)
        let next = self.0.iter().map(|r| r.base).filter(|&b| b > at).min();
        let mut word = (at - base) / 8;
        let mut from = 0;
        while let Some((i, n, used)) = h.block_from(from, word) {
            let head = base + 8 * i;
            if let Some(b) = next.filter(|&b| b <= head) {
                return Page::Given(at, b - at);
            }
            if !used {
                let first = self.first_in(head);
                let last = (head + 8 * (n + 1)) / PAGE * PAGE;
                if first < last {
                    if at < first {
                        return Page::Given(at, first - at);
                    }
                    if at < last {
                        return Page::Free(last - at);
                    }
                }
            }
            from = i + 1 + n;
            word = from;
        }
        next.map_or(Page::End, |b| Page::Given(at, b - at))
    }

    /// Where Windows would put a region of `len` bytes nobody named a place
    /// for: the first multiple of [`STEP`] with room. The first region that
    /// is only `kept` begins a program's own memory manager, which goes on
    /// right behind it: it lies in the longest free block, some way in, so
    /// what else is asked for goes before it and not in its way.
    #[must_use]
    pub fn place(
        &self,
        h: &rp_heap::Heap<'_>,
        base: usize,
        len: usize,
        kept: bool,
    ) -> Option<usize> {
        /// Left before it at most.
        const BEFORE: usize = 4 << 20;
        let long = pages_of(len)? * PAGE;
        let apart = kept && self.0.is_empty();
        let (mut i, mut best) = (0, None);
        while let Some((at, n, used)) = h.block_from(i, i) {
            i = at + 1 + n;
            if used || 8 * n < long {
                continue;
            }
            let first = self.first_in(base + 8 * at);
            let over = (base + 8 * i).checked_sub(first + long);
            let Some(over) = over else { continue };
            if !apart {
                return Some(first);
            }
            if best.is_none_or(|(_, o)| over > o) {
                best = Some((first, over));
            }
        }
        best.map(|(first, over)| first + (over / 4).min(BEFORE) / STEP * STEP)
    }

    /// A region of `len` bytes at `at` itself (a multiple of [`PAGE`]) in the
    /// heap `h` at `base`: its block, one of its own or the one before it
    /// grown. `None`: it isn't free there. For [`Self::add`].
    pub fn at(
        &self,
        h: &mut rp_heap::Heap<'_>,
        base: usize,
        at: usize,
        len: usize,
    ) -> Option<usize> {
        let end = at.checked_add(pages_of(len)? * PAGE)?;
        let word = |a: usize| a.checked_sub(base).map(|b| b / 8);
        let mine = word(at)?;
        // (the head of a block of its own is where another region may end)
        for r in self.0.iter().filter(|r| r.end() == at) {
            let w = word(r.block)?;
            if h.block_at(w).is_some_and(|(i, n, _)| i + 1 + n == mine)
                && h.resize(w, (end - r.block) / 8)
            {
                return Some(r.block);
            }
        }
        h.take_at(mine, (end - at) / 8).then_some(at)
    }

    /// The region at `base` is none any more. Its block, by its place, and
    /// how many of its bytes are still others': 0, it is to be given back;
    /// else it is to be cut to them.
    pub fn free(&mut self, base: usize) -> Option<(*mut u8, usize)> {
        let k = self.0.iter().position(|r| r.base == base)?;
        let gone = self.0.swap_remove(k);
        let others = self.0.iter().filter(|r| r.block == gone.block);
        let left = others.map(|r| r.end() - r.block).max().unwrap_or(0);
        Some((gone.block as *mut u8, left))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_zeros_when_given_and_kept_after() {
        let mut all = Regions::new();
        let mut block = vec![0xEE; Regions::need(3 * PAGE - 1).unwrap()];
        let p = block.as_mut_ptr();
        // SAFETY: a block of that many bytes, only looked at below.
        let base = unsafe { all.add(p, None, 3 * PAGE - 1) }.unwrap();
        assert!(base.is_multiple_of(PAGE));
        assert!(base + 3 * PAGE <= p as usize + block.len());
        // SAFETY: inside the block.
        let at = |off: usize| unsafe { ((base + off) as *mut u8).read() };
        // SAFETY: as above.
        let set = |off: usize| unsafe { ((base + off) as *mut u8).write(7) };
        assert_eq!((at(0), at(PAGE)), (0xEE, 0xEE), "only reserved: untouched");
        assert_eq!(all.give(base + PAGE + 5, 10, true), Some(base + PAGE));
        assert_eq!(
            (at(PAGE - 1), at(PAGE), at(2 * PAGE - 1), at(2 * PAGE)),
            (0xEE, 0, 0, 0xEE)
        );
        set(PAGE);
        all.give(base, 3 * PAGE, true).unwrap();
        assert_eq!(
            (at(0), at(PAGE), at(3 * PAGE - 1)),
            (0, 7, 0),
            "given twice: kept"
        );
        all.give(base + PAGE, PAGE, false).unwrap();
        all.give(base + PAGE, PAGE, true).unwrap();
        assert_eq!(at(PAGE), 0, "taken back, then given: zeros");
        assert_eq!(all.give(base, 3 * PAGE + 1, true), None);
        assert_eq!(all.give(base - 1, 1, true), None);
        assert_eq!(all.give(usize::MAX, 2, true), None);
        assert_eq!(all.free(base + PAGE), None);
        assert_eq!(all.free(base), Some((p, 0)));
        assert_eq!((all.free(base), all.give(base, 1, true)), (None, None));
    }

    /// `sbrk` as dlmalloc has it for Windows: many a ported game's own. The
    /// program's other calls take memory between, and each region still lies
    /// right behind the last, as that memory manager takes for granted.
    #[test]
    fn a_program_s_own_memory_manager_finds_its_places() {
        // (and room for the heap's own table)
        const LONG: usize = (4 << 20) + STEP;
        let mut ram = vec![0u64; (LONG + STEP) / 8];
        let skip = ram.as_ptr().align_offset(STEP);
        let ram = &mut ram[skip..][..LONG / 8];
        let base = ram.as_ptr() as usize;
        let mut h = rp_heap::Heap::new(ram);
        let mut all = Regions::new();
        h.take(5_000).unwrap();
        let first = all.place(&h, base, STEP, true).unwrap();
        assert!(first > base + LONG / 5 && first.is_multiple_of(STEP));
        let mut last = first;
        for round in 0..24 {
            let len = [STEP, 3 * STEP][round % 2];
            // (nothing in its way: the first question's answer is the place)
            match all.page(&h, base, last) {
                Page::Free(n) if n >= len => {}
                p => panic!("round {round}: {p:?}"),
            }
            let block = all.at(&mut h, base, last, len).unwrap();
            assert_eq!(block, first, "one block, grown");
            // SAFETY: that block holds them.
            let made = unsafe { all.add(block as *mut u8, Some(last), len) };
            assert_eq!(made, Some(last));
            assert_eq!(all.page(&h, base, last), Page::Kept(last, len));
            all.give(last, PAGE, true).unwrap();
            assert_eq!(all.page(&h, base, last), Page::Given(last, PAGE));
            assert_eq!(
                all.page(&h, base, last + PAGE),
                Page::Kept(last, len - PAGE)
            );
            assert!(all.at(&mut h, base, last, PAGE).is_none(), "taken");
            h.take(9_000).unwrap();
            last += len;
        }
        // given back from the end: the block is cut to what is left
        let word = (first - base) / 8;
        assert_eq!(
            all.free(last - 3 * STEP).unwrap().1,
            last - 3 * STEP - first
        );
        assert!(h.resize(word, (last - 3 * STEP - first) / 8));
        assert!(matches!(all.page(&h, base, last - 3 * STEP), Page::Free(_)));
        // from the front: the rest stays, its place is told as in use
        assert_eq!(all.free(first).unwrap().1, last - 3 * STEP - first);
        assert_eq!(all.page(&h, base, first), Page::Given(first, STEP));
        while h.take(PAGE).is_some() {}
        while h.take(1).is_some() {}
        assert_eq!(all.page(&h, base, last), Page::End);
        assert_eq!(all.place(&h, base, PAGE, false), None);
    }

    /// With something right behind the last region the walk goes past it.
    #[test]
    fn what_is_called_free_can_be_had() {
        const LONG: usize = 4 << 20;
        let mut ram = vec![0u64; (LONG + STEP) / 8];
        let skip = ram.as_ptr().align_offset(STEP);
        let ram = &mut ram[skip..][..LONG / 8];
        let base = ram.as_ptr() as usize;
        let mut h = rp_heap::Heap::new(ram);
        let mut all = Regions::new();
        let mut last = base;
        for round in 0..20 {
            let (mut at, mut asked) = (last, 0);
            let place = loop {
                asked += 1;
                assert!(asked < 80, "it goes on for ever");
                assert!(at.is_multiple_of(PAGE));
                match all.page(&h, base, at) {
                    Page::Free(n) if at.is_multiple_of(STEP) && n >= 2 * PAGE => break at,
                    Page::Free(n) | Page::Given(_, n) | Page::Kept(_, n) => at += n,
                    Page::End => panic!("round {round}: none"),
                }
            };
            let block = all.at(&mut h, base, place, 2 * PAGE).unwrap();
            // SAFETY: the block just taken holds them.
            unsafe { all.add(block as *mut u8, Some(place), 2 * PAGE) }.unwrap();
            h.take(100 + 40_000 * (round % 3)).unwrap();
            assert_eq!(h.spoiled(), None);
            let next = all.place(&h, base, PAGE, false).unwrap();
            assert!(matches!(all.page(&h, base, next), Page::Free(_)));
            last = place + 2 * PAGE;
        }
    }

    #[test]
    fn there_may_be_as_many_as_it_asks_for() {
        assert_eq!((Regions::need(0), Regions::need(usize::MAX)), (None, None));
        let mut all = Regions::new();
        let mut block = vec![0; Regions::need(1).unwrap()];
        for _ in 0..1_000 {
            // SAFETY: never given, so nothing of the block is.
            assert!(unsafe { all.add(block.as_mut_ptr(), None, 1) }.is_some());
        }
    }
}
