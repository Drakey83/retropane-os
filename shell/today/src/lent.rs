//! [`Lent`]: a long-lived object of the image's own, in zeroed RAM, used
//! with interrupts on. `rt::Global::with` masks them for as long as its
//! closure runs, fine for a few loads and stores but not for a pass that
//! reads the card or the Wi-Fi (the radio directory's, R1020; the cover
//! finder's, R1040): Bluetooth's and the sound's interrupts would wait
//! milliseconds. Here only the hand-over of the object is masked: it is
//! taken out, used, and put back.

use core::mem::MaybeUninit;

use rp_hal_pxa27x::rt;

pub struct Lent<T: 'static> {
    room: rt::Slot<T>,
    at: rt::Global<Option<&'static mut T>>,
}

impl<T: 'static> Lent<T> {
    pub const fn new() -> Self {
        Self {
            room: rt::Slot::new(),
            at: rt::Global::new(None),
        }
    }

    /// `f` with the object (made `make` the first time); `None` while it is
    /// out already (a pass that, deep inside, asks it again).
    pub fn with<R>(&'static self, make: fn() -> T, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.lend(|room| room.put_with(make), f)
    }

    /// [`Self::with`] for an object too big to be made on the stack: `make`
    /// writes it where it stays (`rp_hal_mem::in_place!`).
    pub fn with_in<R>(
        &'static self,
        make: fn(&'static mut MaybeUninit<T>) -> &'static mut T,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        self.lend(|room| room.put_in(make), f)
    }

    fn lend<R>(
        &'static self,
        make: impl FnOnce(&'static rt::Slot<T>) -> Option<&'static mut T>,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        let t = self.at.with(Option::take).or_else(|| make(&self.room))?;
        let r = f(t);
        self.at.with(|a| *a = Some(t));
        Some(r)
    }
}
