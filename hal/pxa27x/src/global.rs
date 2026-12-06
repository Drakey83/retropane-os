//! [`Global`] and [`Slot`]: an image's `static` state, used safely. Shared by
//! the bare runtime (`rt`, masking the CPU's interrupts) and the user build's
//! (`rt` under the `user` feature, a mask the game's threads share): both
//! give `irq_save` and `irq_restore`.

use crate::rt::{irq_restore, irq_save};

/// A global value for bare-metal images, used safely: [`with`](Self::with)
/// masks IRQs for the duration (one core, so that's exclusive), and
/// re-entering it (say, from an abort taken while it's held) panics instead
/// of aliasing. Lets images keep kernel state in `static`s without `unsafe`.
pub struct Global<T> {
    value: core::cell::UnsafeCell<T>,
    busy: core::cell::Cell<bool>,
}

// SAFETY: every access goes through `with`, which masks IRQs and refuses
// re-entry, so on this single-core CPU no two contexts ever hold the value.
unsafe impl<T: Send> Sync for Global<T> {}

impl<T> Global<T> {
    /// A global holding `value` (usually zero-initialised, so it's `.bss`).
    pub const fn new(value: T) -> Self {
        Self {
            value: core::cell::UnsafeCell::new(value),
            busy: core::cell::Cell::new(false),
        }
    }

    /// Runs `f` with exclusive access to the value.
    ///
    /// # Panics
    /// If called again while already inside `with` on the same global.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let was = irq_save();
        assert!(!self.busy.replace(true), "Global re-entered");
        // SAFETY: IRQs are masked and `busy` was false, so this is the only
        // live reference (see the Sync impl).
        let r = f(unsafe { &mut *self.value.get() });
        self.busy.set(false);
        irq_restore(was);
        r
    }
}

/// One long-lived object of an image, kept in `.bss` instead of on the
/// stack: the build's zeroed-RAM budget counts it, where a local of `main`
/// was found only by an overflow at run time (rp-today's `main` held 22 KiB
/// of objects in its frame, 2026-10-17).
///
/// **Filled once per image start, never re-initialised in place.**
/// [`put_with`](Self::put_with) fills the slot and lends the object for the
/// rest of the run; a second fill returns `None` (the caller crashes loudly)
/// and never hands back, or quietly overwrites, the first. The slot is fresh
/// at every start because nothing re-enters a running image: the loader
/// starts an image only after receiving and checking it
/// (`handoff::launch`), `_start` zeroes `.bss` before `rp_main`, and a soft
/// reset or the watchdog restarts the whole device. Anything that one day
/// re-enters an image (or restarts a service in its own process) without
/// that hits the refusal at start-up, not stale state.
///
/// In-flight state: the object is never dropped (nor were the locals of a
/// `main` that never returns), so hardware it drives must be stopped by the
/// image before it returns to the loader. Hardware the next image inherits
/// is that image's to check: the 2700G isn't reset between images
/// (docs/hw/2700g.md).
pub struct Slot<T> {
    filled: core::cell::Cell<bool>,
    value: core::cell::UnsafeCell<core::mem::MaybeUninit<T>>,
}

// SAFETY: the claim (`filled`) is taken with IRQs masked on this
// single-core CPU, so exactly one context ever gets the reference; the
// object is made in that context and stays there (`&'static mut T` is only
// `Send` when `T` is), so `T` itself needn't be `Send`.
unsafe impl<T> Sync for Slot<T> {}

impl<T> Slot<T> {
    /// An empty slot (all zero: it lives in `.bss`).
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self {
            filled: core::cell::Cell::new(false),
            value: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
        }
    }

    /// Makes the object with `make` straight into the slot and lends it for
    /// the rest of the run; `None` if the slot was filled already this
    /// start. Not inlined, so any temporary `make` needs is in this call's
    /// frame, gone once it returns, not in the caller's for the whole run.
    /// (Not built for size: at size `make`'s value went through a 5 KB
    /// stack temporary, past the stack rule.)
    #[inline(never)]
    pub fn put_with(&'static self, make: impl FnOnce() -> T) -> Option<&'static mut T> {
        let was = irq_save();
        let filled = self.filled.replace(true);
        irq_restore(was);
        if filled {
            return None;
        }
        // SAFETY: `filled` went false -> true under masked IRQs just now, and
        // nothing ever sets it back, so this is the only reference made.
        let value = unsafe { &mut *self.value.get() };
        Some(value.write(make()))
    }
}

impl<T> Slot<T> {
    /// Makes the object with `init` in the slot itself (`init` writes it
    /// through the `MaybeUninit` and returns it), for objects too big to
    /// be made on the stack and moved (the shell, 7.6 KB: `put_with` took
    /// a 15.8 KB frame for it); `None` if the slot was filled already.
    /// Built for size (ADR-0005 rule 8): it runs once a start (the shell's
    /// was 6.4 KB at opt-level 3, R420's room).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn put_in(
        &'static self,
        init: impl FnOnce(&'static mut core::mem::MaybeUninit<T>) -> &'static mut T,
    ) -> Option<&'static mut T> {
        let was = irq_save();
        let filled = self.filled.replace(true);
        irq_restore(was);
        if filled {
            return None;
        }
        // SAFETY: as `put_with`: the only reference ever made.
        Some(init(unsafe { &mut *self.value.get() }))
    }
}
