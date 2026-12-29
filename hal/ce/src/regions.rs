//! `VirtualAlloc`'s regions: which there are, and which of their pages the
//! program was given. Checked on the PC.
//!
//! Rule 0. Windows CE keeps page tables for this and faults on what is only
//! reserved. A region here is a block of the process's heap, whose pages take
//! memory only once touched, so reserving costs nothing and giving a page is
//! a bit set. A page is made zeros when given, not when reserved. (What isn't
//! given doesn't fault: only a program with a bug could tell.)

/// Regions at once.
pub const MOST: usize = 32;
/// A page.
pub const PAGE: usize = 4096;

#[derive(Clone, Copy)]
struct Region {
    /// The heap's block; 0: none here. Its first bytes are a bit a page.
    block: usize,
    base: usize,
    pages: usize,
}

/// All of them.
pub struct Regions([Region; MOST]);

/// A region's bits, in bytes.
const fn bits(pages: usize) -> usize {
    pages.div_ceil(8)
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
        Self(
            [Region {
                block: 0,
                base: 0,
                pages: 0,
            }; MOST],
        )
    }

    /// The bytes a block needs for a region of `len`.
    #[must_use]
    pub fn need(len: usize) -> Option<usize> {
        let pages = len.div_ceil(PAGE);
        (pages > 0 && pages < usize::MAX / PAGE / 2).then(|| bits(pages) + (pages + 1) * PAGE)
    }

    /// A region of `len` bytes in the block at `block`, none of it given
    /// yet: where it is. `None`: there are too many.
    ///
    /// # Safety
    /// `block` is [`Self::need`] bytes, no one else's until [`Self::free`].
    pub unsafe fn add(&mut self, block: *mut u8, len: usize) -> Option<usize> {
        let r = self.0.iter_mut().find(|r| r.block == 0)?;
        let pages = len.div_ceil(PAGE);
        // SAFETY: the block's first bytes.
        unsafe { block.write_bytes(0, bits(pages)) };
        *r = Region {
            block: block as usize,
            base: (block as usize + bits(pages)).next_multiple_of(PAGE),
            pages,
        };
        Some(r.base)
    }

    /// The pages `at..at + len` touches: given, zeros if they weren't, or
    /// taken back. Where the first starts; `None`: they aren't in a region.
    pub fn give(&mut self, at: usize, len: usize, give: bool) -> Option<usize> {
        let end = at.checked_add(len.max(1))?;
        let inside = |r: &&Region| r.block != 0 && at >= r.base && end <= r.base + r.pages * PAGE;
        let r = self.0.iter().find(inside)?;
        let first = (at - r.base) / PAGE;
        for k in first..(end - r.base).div_ceil(PAGE) {
            // SAFETY: a bit of the block's, and a page of it, no one else's
            // but the program's (`add`).
            unsafe {
                let b = (r.block as *mut u8).add(k / 8);
                let bit = 1 << (k % 8);
                if give && b.read() & bit == 0 {
                    ((r.base + k * PAGE) as *mut u8).write_bytes(0, PAGE);
                }
                b.write(if give {
                    b.read() | bit
                } else {
                    b.read() & !bit
                });
            }
        }
        Some(r.base + first * PAGE)
    }

    /// The region at `base` is none any more: its block.
    pub fn free(&mut self, base: usize) -> Option<*mut u8> {
        let r = self.0.iter_mut().find(|r| r.block != 0 && r.base == base)?;
        Some(core::mem::take(&mut r.block) as *mut u8)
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
        let base = unsafe { all.add(p, 3 * PAGE - 1) }.unwrap();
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
        assert_eq!(all.free(base), Some(p));
        assert_eq!((all.free(base), all.give(base, 1, true)), (None, None));
    }

    #[test]
    fn there_are_only_so_many() {
        assert_eq!((Regions::need(0), Regions::need(usize::MAX)), (None, None));
        let mut all = Regions::new();
        let mut block = vec![0; Regions::need(1).unwrap()];
        for i in 0..=MOST {
            // SAFETY: never given, so only the block's bits are written.
            let r = unsafe { all.add(block.as_mut_ptr(), 1) };
            assert_eq!(r.is_some(), i < MOST);
        }
    }
}
