//! [`Lent`]: a long-lived object of the image's own, in zeroed RAM, used
//! with interrupts on. `rt::Global::with` masks them for as long as its
//! closure runs, fine for a few loads and stores but not for a pass that
//! reads the card or the Wi-Fi (the radio directory's, R1020; the cover
//! finder's, R1040): Bluetooth's and the sound's interrupts would wait
//! milliseconds. Here only the hand-over of the object is masked: it is
//! taken out, used, and put back.
//!
//! Its room comes from the RAM pool at its first use ([`give`]): in the
//! image's own zeroed RAM the ten of them took the megabyte Game Mode reads a
//! game into (2026-12-31, the film test's build 280 B past it).

use core::mem::MaybeUninit;

use rp_hal_pxa27x::rt;

/// The pool's words for every [`Lent`], what is left of them.
static ROOMS: rt::Global<&'static mut [u8]> = rt::Global::new(&mut []);

/// What one of them takes at most, its own alignment in it.
pub const fn needs<T>() -> usize {
    core::mem::size_of::<T>() + core::mem::align_of::<T>()
}

/// Every one of them.
pub const WORDS: usize = (crate::oscover::LENT
    + crate::osdays::LENT
    + crate::osdir::LENT
    + crate::oslogo::LENT
    + crate::oslyrics::LENT
    + crate::osrom::LENT
    + crate::ossong::LENT
    + crate::osstreets::LENT)
    .div_ceil(4);

/// The rooms' words, before the first [`Lent::with`].
pub fn give(words: &'static mut [u32]) {
    ROOMS.with(|r| *r = rp_hal_mem::words_as_bytes_mut(words));
}

/// Room for a `T`, never given back.
fn room<T>() -> Option<&'static mut MaybeUninit<T>> {
    ROOMS.with(|r| {
        let (at, rest) = rp_hal_mem::uninit_in::<T>(core::mem::take(r))?;
        *r = rest;
        Some(at)
    })
}

pub struct Lent<T: 'static> {
    /// Whether it was made, and it while it isn't out.
    at: rt::Global<(bool, Option<&'static mut T>)>,
}

impl<T: 'static> Lent<T> {
    pub const fn new() -> Self {
        Self {
            at: rt::Global::new((false, None)),
        }
    }

    /// `f` with the object (made `make` the first time); `None` while it is
    /// out already (a pass that, deep inside, asks it again).
    pub fn with<R>(&'static self, make: fn() -> T, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.lend(|room| room.write(make()), f)
    }

    /// [`Self::with`] for an object too big to be made on the stack: `make`
    /// writes it where it stays (`rp_hal_mem::in_place!`).
    pub fn with_in<R>(
        &'static self,
        make: fn(&'static mut MaybeUninit<T>) -> &'static mut T,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        self.lend(make, f)
    }

    fn lend<R>(
        &'static self,
        make: impl FnOnce(&'static mut MaybeUninit<T>) -> &'static mut T,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        let t = match self
            .at
            .with(|(made, t)| (core::mem::replace(made, true), t.take()))
        {
            (_, Some(t)) => t,
            (false, None) => make(room()?),
            (true, None) => return None,
        };
        let r = f(t);
        self.at.with(|a| a.1 = Some(t));
        Some(r)
    }
}
