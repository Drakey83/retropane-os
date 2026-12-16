//! The image's `alloc`, for an image that has one: [`rp_hal_mem::heap`]
//! over a piece of RAM given once, a call's few dozen steps with interrupts
//! masked. With no piece given every request is refused.

use core::alloc::{GlobalAlloc, Layout};

use rp_hal_mem::heap::Heap;

use crate::global::Global;

/// The image's `#[global_allocator]`.
pub struct Arena(Global<Option<Heap<'static>>>);

impl Arena {
    /// No piece yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(Global::new(None))
    }

    /// `w` is the piece: whether it was the first given.
    pub fn give(&self, w: &'static mut [u64]) -> bool {
        self.0.with(|h| {
            let first = h.is_none();
            if first {
                *h = Some(Heap::new(w));
            }
            first
        })
    }

    /// Bytes held now, and the most ever.
    #[must_use]
    pub fn held(&self) -> (usize, usize) {
        self.0.with(|h| h.as_ref().map_or((0, 0), Heap::held))
    }
}

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: a block is `take`'s: inside the one piece, 8-aligned (the piece
// is of `u64`s; more is refused), at least as long as asked, and no other
// live block's until `give` has it back; the lock keeps callers apart.
unsafe impl GlobalAlloc for Arena {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() > 8 {
            return core::ptr::null_mut();
        }
        self.0.with(|h| {
            h.as_mut()
                .and_then(|h| {
                    let at = h.take(l.size())?;
                    Some(h.words()[at..].as_mut_ptr().cast::<u8>())
                })
                .unwrap_or(core::ptr::null_mut())
        })
    }

    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        self.0.with(|h| {
            if let Some(h) = h.as_mut() {
                let base = h.words().as_ptr() as usize;
                h.give((p as usize).wrapping_sub(base) / 8);
            }
        });
    }
}
