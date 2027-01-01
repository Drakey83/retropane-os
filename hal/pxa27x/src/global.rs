//! [`Global`] and [`Slot`]: an image's `static` state, used safely. Shared by
//! the bare runtime (`rt`, masking the CPU's interrupts) and the user build's
//! (`rt` under the `user` feature, a mask the game's threads share): both
//! give `irq_save` and `irq_restore`.

use crate::rt::{hold_live, hold_mark, irq_mask, irq_restore, irq_save};

/// A hold's mark ([`crate::held`]): 0 free, else the guarded call it was
/// taken in, or outside any.
struct Hold(core::cell::Cell<u32>);

impl Hold {
    const fn new() -> Self {
        Self(core::cell::Cell::new(0))
    }

    /// Takes it, with IRQs masked by the caller; whether it was free. One
    /// whose guarded call a fault ended is free: every frame that could use
    /// the value went with the call (R847).
    #[inline]
    fn take(&self) -> bool {
        let mark = self.0.get();
        if mark != 0 && hold_live(mark) {
            return false;
        }
        self.0.set(hold_mark());
        true
    }

    fn free(&self) {
        self.0.set(0);
    }
}

/// IRQs masked and `hold` taken: whether IRQs were on.
///
/// # Panics
/// It is held already.
#[inline(never)]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn enter(hold: &Hold) -> bool {
    let was = irq_mask();
    assert!(hold.take(), "Global re-entered");
    was
}

/// Given back, IRQs as [`enter`] found them.
#[inline(never)]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn leave(hold: &Hold, was: bool) {
    hold.free();
    irq_restore(was);
}

/// A global value for bare-metal images, used safely: [`with`](Self:with)
/// masks IRQs for the duration (one core, so that's exclusive), and
/// re-entering it (say, from an abort taken while it's held) panics instead
/// of aliasing. Lets images keep kernel state in `static`s without `unsafe`.
pub struct Global<T> {
    value: core::cell::UnsafeCell<T>,
    busy: Hold,
}

// SAFETY: every access goes through `with`, which masks IRQs and refuses
// re-entry, so on this single-core CPU no two contexts ever hold the value.
unsafe impl<T: Send> Sync for Global<T> {}

impl<T> Global<T> {
    /// A global holding `value` (usually zero-initialised, so it's `.bss`).
    pub const fn new(value: T) -> Self {
        Self {
            value: core::cell::UnsafeCell::new(value),
            busy: Hold::new(),
        }
    }

    /// Runs `f` with exclusive access to the value.
    ///
    /// # Panics
    /// If called again while already inside `with` on the same global.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let was = enter(&self.busy);
        // SAFETY: IRQs are masked and `busy` was free, so this is the only
        // live reference (see the Sync impl).
        let r = f(unsafe { &mut *self.value.get() });
        leave(&self.busy, was);
        r
    }

    /// [`with`](Self::with) for a caller that has masked IRQs already (a
    /// thread's switch, eleven times over): the mark alone taken and given
    /// back.
    ///
    /// # Panics
    /// As [`with`](Self:with).
    #[cfg(not(feature = "user"))]
    #[inline(always)]
    pub fn with_masked<R>(&self, _: &crate::rt::Masked, f: impl FnOnce(&mut T) -> R) -> R {
        assert!(self.busy.take(), "Global re-entered");
        // SAFETY: as `with`: IRQs are masked (the caller's word, `Masked`)
        // and `busy` was free.
        let r = f(unsafe { &mut *self.value.get() });
        self.busy.free();
        r
    }

    /// Whether it is held, or was when a fault ended the guarded call that
    /// held it (R847): the value may then be half changed. Asked after such
    /// a fault, of state that must not go on half changed (the scheduler).
    pub fn taken(&self) -> bool {
        self.busy.0.get() != 0
    }
}

/// One long-lived object of an image, kept in `.bss` instead of on the
/// stack: the build's zeroed-RAM budget counts it, where a local of `main`
/// was found only by an overflow at run time (rp-today's `main` held 22 KiB
/// of objects in its frame, 2026-10-17).
///
/// **Filled once per image start, never re-initialised in place.**
/// [`put_with`](Self:put_with) fills the slot and lends the object for the
/// rest of the run; a second fill returns `None` (the caller crashes loudly)
/// and never hands back, or quietly overwrites, the first. The slot is fresh
/// at every start because nothing re-enters a running image: the loader
/// starts an image only after receiving and checking it (`handoff::launch`),
/// `_start` zeroes `.bss` before `rp_main`, and a soft reset or the watchdog
/// restarts the whole device. Anything that one day re-enters an image (or
/// restarts a service in its own process) without that hits the refusal at
/// start-up, not stale state.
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

/// A value lent to one context at a time, any thread (R779 M1b-2: the
/// shell's loop and its sound thread share the music player's parts):
/// put in once, reached only through [`with`](Self:with). Taking it is a
/// flag swapped with IRQs masked, so a second taker, on this thread (a
/// nested `with`) or another that cut in, is a panic, never a second
/// `&mut`: the scheduler's mutex around it (`rp_kernel_os::ShellShared`)
/// is what makes the other wait instead.
pub struct Lend<T> {
    held: Hold,
    value: core::cell::UnsafeCell<Option<T>>,
}

// SAFETY: one core; the reference is made only by the context that swapped
// `held` false -> true with IRQs masked, and `held` goes back only when it
// is dropped (end of `with`), so exactly one context ever has it. As
// `Slot`, `T` needn't be `Send`: the value never leaves this one core.
unsafe impl<T> Sync for Lend<T> {}

impl<T> Lend<T> {
    /// Empty.
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self {
            held: Hold::new(),
            value: core::cell::UnsafeCell::new(None),
        }
    }

    /// Takes the flag for `with` (one out-of-line path for every caller).
    #[inline(never)]
    fn enter(&self) {
        assert!(self.take(), "a lent value asked for while lent");
    }

    // (kernel-side only: a user-mode build's `rt` is `urt.rs`, which has
    // no `guarded`: the port runner, R964's emu-happy)
    #[cfg(not(feature = "user"))]
    /// `f` with the value as a guarded unit of work (R847, O5 P6b: a
    /// helper's piece): `None`, nothing put in; `Some(None)`, a fault ended
    /// `f` ([`crate::rt::guarded`]); either way the value is given back, as
    /// the frames that held it are gone once the guarded call returns.
    ///
    /// # Panics
    /// As [`with`](Self:with).
    pub fn with_guarded<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<Option<R>> {
        self.enter();
        // SAFETY: `held` taken just now: the only reference, until it is
        // given back below, after the guarded call (and every frame that
        // could hold the reference) has ended.
        let r = unsafe { (*self.value.get()).as_mut() }.map(|v| {
            let mut f = Some(f);
            let mut out = None;
            let ran = crate::rt::guarded(&mut || {
                if let Some(f) = f.take() {
                    out = Some(f(&mut *v));
                }
            });
            out.filter(|_| ran)
        });
        self.held.free();
        r
    }

    // (kernel-side only: a user-mode build's `rt` is `urt.rs`, which has
    // no `guarded`: the port runner, R964's emu-happy)
    #[cfg(not(feature = "user"))]
    /// [`with_guarded`](Self:with_guarded) with a second value lent too
    /// when `other` is free (`None` to `f` when it isn't, or holds
    /// nothing): one guarded unit over both (R847: the sound thread's
    /// wake, the player's and the headset's parts), both given back
    /// whatever ends it.
    pub fn with_guarded_and<U, R>(
        &self,
        other: &Lend<U>,
        f: impl FnOnce(&mut T, Option<&mut U>) -> R,
    ) -> Option<Option<R>> {
        self.enter();
        let second = other.take();
        // SAFETY: `held` taken on both (the second only if `second`):
        // the only references, until each is given back below, after the
        // guarded call (and every frame that could hold one) has ended.
        let r = unsafe { (*self.value.get()).as_mut() }.map(|v| {
            let u = if second {
                unsafe { (*other.value.get()).as_mut() }
            } else {
                None
            };
            let mut f = Some(f);
            let mut out = None;
            let mut u = u;
            let ran = crate::rt::guarded(&mut || {
                if let Some(f) = f.take() {
                    out = Some(f(&mut *v, u.take()));
                }
            });
            out.filter(|_| ran)
        });
        if second {
            other.held.free();
        }
        self.held.free();
        r
    }

    /// Takes the flag; whether it was free.
    fn take(&self) -> bool {
        let was = irq_save();
        let free = self.held.take();
        irq_restore(was);
        free
    }

    /// `v` put in (replacing what was); given back while it is lent.
    ///
    /// # Errors
    /// The value, when another context holds the old one.
    pub fn put(&self, v: T) -> Result<(), T> {
        if !self.take() {
            return Err(v);
        }
        // SAFETY: `held` taken just now: the only reference.
        unsafe { *self.value.get() = Some(v) };
        self.held.free();
        Ok(())
    }

    /// `f` with the value (`None`: nothing put in).
    ///
    /// # Panics
    /// When another context holds it (a nested call, or a thread that
    /// cut in without the lock that should keep it out).
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.enter();
        // SAFETY: `held` taken just now: the only reference, until it is
        // given back below.
        let r = unsafe { (*self.value.get()).as_mut() }.map(f);
        self.held.free();
        r
    }
}
