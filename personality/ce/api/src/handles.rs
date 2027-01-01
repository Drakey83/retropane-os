//! The handles a program holds: files, events, threads, windows, pens.
//!
//! Rule 0. A Windows CE 5 handle is reused after three bits' worth of
//! closes, so a program that closes one twice, or keeps one too long, can
//! reach somebody else's object; Microsoft names it as a fault it fixed in
//! CE 6. Programs depend only on a handle being one 32-bit value that is
//! never 0 or -1 and is not one of the two fixed "this thread" and "this
//! process" values. So ours carries nine bits of age and the place that was
//! freed longest ago is taken first: a stale handle is caught 511 uses of
//! the *same* place later, after every other free place has been used too.
//! The process's own number is in it, so a window's handle means one window
//! across every old program running.
//!
//! The places are made sixteen at a time, as they are needed: a game has one
//! window, and room for 128 was 13 KB of every old program's memory.

use alloc::vec::Vec;

/// Bits of a place's age.
const AGE_BITS: u32 = 9;
const AGE_SHIFT: u32 = 21;
const PROCESS_SHIFT: u32 = 16;
/// The most places a table can have.
pub const MAX: usize = (1 << 14) - 1;
/// Old programs that may run at once.
pub const PROCESSES: u8 = 32;

/// A handle as the program holds it: never 0, never -1, a multiple of
/// four, above every fixed value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(u32);

impl Handle {
    /// The value a program passed.
    #[must_use]
    pub const fn from_program(value: u32) -> Self {
        Self(value)
    }

    /// The value to give a program.
    #[must_use]
    pub const fn value(self) -> u32 {
        self.0
    }

    /// Which old program's table it is in.
    #[must_use]
    pub const fn process(self) -> u8 {
        (self.0 >> PROCESS_SHIFT) as u8 & (PROCESSES - 1)
    }
}

#[derive(Debug)]
struct Place<T> {
    /// 1 to 511: the age of the object here, or of the next one.
    age: u16,
    /// When it was freed: the smallest is taken first.
    freed: u32,
    object: Option<T>,
}

/// One program's handles, for up to `N` objects.
#[derive(Debug)]
pub struct Table<T, const N: usize> {
    process: u8,
    closes: u32,
    places: Vec<Place<T>>,
}

impl<T, const N: usize> Table<T, N> {
    const FITS: () = assert!(N <= MAX, "more places than a handle can name");

    /// Program number `process`'s table (below [`PROCESSES`]), empty.
    #[must_use]
    pub const fn new(process: u8) -> Self {
        let () = Self::FITS;
        assert!(process < PROCESSES);
        Self {
            process,
            closes: 0,
            places: Vec::new(),
        }
    }

    /// A handle for `object`; it comes back if the table is full.
    ///
    /// # Errors
    /// `object`: every place is taken.
    pub fn open(&mut self, object: T) -> Result<Handle, T> {
        const EACH: usize = 16;
        if self.places.iter().all(|p| p.object.is_some()) {
            let more = (self.places.len() + EACH).min(N);
            self.places.resize_with(more, || Place {
                age: 1,
                freed: 0,
                object: None,
            });
        }
        let free = self
            .places
            .iter()
            .enumerate()
            .filter(|(_, p)| p.object.is_none())
            .min_by_key(|(_, p)| p.freed);
        let Some((at, _)) = free else {
            return Err(object);
        };
        let place = &mut self.places[at];
        place.object = Some(object);
        Ok(Handle(
            u32::from(place.age) << AGE_SHIFT
                | u32::from(self.process) << PROCESS_SHIFT
                | (at as u32 + 1) << 2,
        ))
    }

    /// The place `h` names, if it is still that object's.
    fn place(&self, h: Handle) -> Option<usize> {
        let at = ((h.0 & 0xFFFF) >> 2).checked_sub(1)? as usize;
        let place = self.places.get(at)?;
        let own = h.0.is_multiple_of(4)
            && h.0 >> AGE_SHIFT == u32::from(place.age)
            && h.process() == self.process
            && place.object.is_some();
        own.then_some(at)
    }

    /// The object of `h`.
    #[must_use]
    pub fn get(&self, h: Handle) -> Option<&T> {
        self.places[self.place(h)?].object.as_ref()
    }

    /// The object of `h`, to change.
    pub fn get_mut(&mut self, h: Handle) -> Option<&mut T> {
        let at = self.place(h)?;
        self.places[at].object.as_mut()
    }

    /// Closes `h`: its object. `None`: closed already, or never ours.
    pub fn close(&mut self, h: Handle) -> Option<T> {
        let at = self.place(h)?;
        self.closes = self.closes.saturating_add(1);
        let place = &mut self.places[at];
        place.freed = self.closes;
        place.age = if u32::from(place.age) == (1 << AGE_BITS) - 1 {
            1
        } else {
            place.age + 1
        };
        place.object.take()
    }

    /// Takes every object left, for the program's end.
    pub fn drain(&mut self) -> impl Iterator<Item = T> + '_ {
        self.places.iter_mut().filter_map(|p| p.object.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_reaches_its_own_object_only() {
        let mut t: Table<u32, 4> = Table::new(3);
        let a = t.open(10).unwrap();
        let b = t.open(20).unwrap();
        assert_ne!(a, b);
        assert_eq!((t.get(a), t.get(b)), (Some(&10), Some(&20)));
        *t.get_mut(b).unwrap() = 21;
        assert_eq!(t.close(a), Some(10));
        assert_eq!(t.close(a), None, "closed twice");
        assert_eq!(t.get(a), None);
        assert_eq!(t.get(b), Some(&21));
        assert_eq!(b.process(), 3);
        let other: Table<u32, 4> = Table::new(4);
        assert_eq!(other.get(b), None, "another program's");
    }

    #[test]
    fn a_value_is_never_one_programs_test_for() {
        for process in 0..PROCESSES {
            let mut t: Table<u8, 1> = Table::new(process);
            for _ in 0..1100 {
                let h = t.open(0).unwrap();
                let v = h.value();
                assert!(v > 0xFFFF && v < 0x8000_0000 && v.is_multiple_of(4));
                assert_eq!(Handle::from_program(v), h);
                t.close(h);
            }
        }
    }

    #[test]
    fn a_stale_handle_is_caught_for_a_long_time() {
        let mut t: Table<u8, 8> = Table::new(0);
        let old = t.open(1).unwrap();
        t.close(old);
        // The other seven places go first each time round.
        for _ in 0..8 * 510 {
            let h = t.open(2).unwrap();
            assert_ne!(h, old);
            assert_eq!(t.get(old), None);
            t.close(h);
        }
    }

    #[test]
    fn full_gives_the_object_back_and_the_end_frees_all() {
        let mut t: Table<u8, 2> = Table::new(0);
        t.open(1).unwrap();
        t.open(2).unwrap();
        assert_eq!(t.open(3), Err(3));
        assert_eq!(t.drain().collect::<Vec<_>>(), [1, 2]);
        assert!(t.open(3).is_ok());
    }

    #[test]
    fn nothing_a_program_passes_panics() {
        let mut t: Table<u8, 3> = Table::new(1);
        let h = t.open(1).unwrap().value();
        let odd = [0, 1, 3, 4, 65, 66, 0xFFFF, u32::MAX, h ^ 1, h ^ 2];
        let flipped = (2..32).map(|b| h ^ (1 << b));
        for v in odd.into_iter().chain(flipped) {
            assert_eq!(t.close(Handle::from_program(v)), None, "{v:#x}");
        }
        assert_eq!(t.close(Handle::from_program(h)), Some(1));
    }
}
