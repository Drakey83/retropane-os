//! A keyboard's lights: where its output report wants Num Lock, Caps Lock
//! and Scroll Lock, read from its own descriptor.
//!
//! Rule 0. Drivers that send the boot keyboard's one byte to every keyboard
//! leave the light dark on those with report IDs or the bits elsewhere. This
//! reads the descriptor's output items alone (the input parser skips them,
//! so an image without USB keyboards carries none of this).

/// The usage page of lights.
const PAGE: u32 = 0x08;

/// The output report that sets the lights.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lights {
    /// Its report ID, 0 for none.
    pub id: u8,
    /// Its bytes, the ID apart.
    pub len: u8,
    /// The bit of Num Lock, Caps Lock and Scroll Lock (usages 1-3).
    pub bits: [Option<u8>; 3],
}

/// The longest output report made here, its ID included.
pub const LONGEST: usize = 9;

impl Lights {
    /// The boot keyboard's: one byte, from bit 0.
    pub const BOOT: Self = Self {
        id: 0,
        len: 1,
        bits: [Some(0), Some(1), Some(2)],
    };

    /// The lights a report descriptor names; `None` when it has none, is
    /// damaged, or wants a report longer than [`LONGEST`].
    #[must_use]
    pub fn find(desc: &[u8]) -> Option<Self> {
        let (mut page, mut size, mut count, mut id) = (0u32, 0u32, 0u32, 0u8);
        // the first usage of a run, and the usages named one by one
        let (mut first, mut named, mut n) = (None, [0u32; 8], 0usize);
        let mut found: Option<Self> = None;
        // the bits of the output report under way
        let mut at = 0u32;
        let mut b = desc;
        while let Some((&h, rest)) = b.split_first() {
            let len = [0, 1, 2, 4][usize::from(h & 3)];
            let d = rest.get(..len).filter(|_| h != 0xFE)?;
            b = &rest[len..];
            let v = d.iter().rev().fold(0, |a, &x| a << 8 | u32::from(x));
            match h & 0xFC {
                0x04 => page = v,
                0x74 => size = v,
                0x94 => count = v,
                0x84 => {
                    // a report's output is read in one piece
                    if found.is_some_and(|f| f.id == id) {
                        break;
                    }
                    id = v as u8;
                    at = 0;
                }
                0x08 => {
                    if let Some(s) = named.get_mut(n) {
                        *s = v;
                        n += 1;
                    }
                }
                0x18 => first = Some(v),
                0x90 => {
                    // variables a bit each, not padding
                    if page == PAGE && size == 1 && v & 3 == 2 {
                        let f = found.get_or_insert(Self {
                            id,
                            len: 0,
                            bits: [None; 3],
                        });
                        for i in 0..count.min(64) {
                            let u = first.map_or_else(
                                || named[..n].get(i as usize).copied().unwrap_or(0),
                                |x| x.wrapping_add(i),
                            );
                            if (1..=3).contains(&u) {
                                f.bits[u as usize - 1] = u8::try_from(at + i).ok();
                            }
                        }
                    }
                    at = at.saturating_add(size.saturating_mul(count));
                    if let Some(f) = found.as_mut().filter(|f| f.id == id) {
                        f.len = u8::try_from(at.div_ceil(8)).ok()?;
                    }
                }
                _ => {}
            }
            // a main item uses its local ones up
            if h & 0x0C == 0 {
                (first, n) = (None, 0);
            }
        }
        found.filter(|f| (1..LONGEST as u8).contains(&f.len) && f.bits != [None; 3])
    }

    /// The report for `leds` (bit 0 Num Lock, 1 Caps Lock, 2 Scroll Lock:
    /// [`crate::keymap::Keys::leds`]) and its length.
    #[must_use]
    pub fn report(&self, leds: u8) -> ([u8; LONGEST], usize) {
        let mut b = [0; LONGEST];
        let data = usize::from(self.id != 0);
        b[0] = self.id;
        for (i, bit) in self.bits.iter().enumerate() {
            if let Some(bit) = bit.filter(|_| leds & 1 << i != 0)
                && let Some(x) = b.get_mut(data + usize::from(bit / 8))
            {
                *x |= 1 << (bit % 8);
            }
        }
        (b, data + usize::from(self.len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOT: [u8; 63] = [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25,
        0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x03, 0x95, 0x05,
        0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91,
        0x03, 0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65,
        0x81, 0x00, 0xC0,
    ];

    #[test]
    fn the_boot_keyboards_own_descriptor_gives_the_boot_lights() {
        let l = Lights::find(&BOOT).unwrap();
        assert_eq!(l, Lights::BOOT);
        assert_eq!(l.report(crate::keymap::LED_CAPS).0[0], 2);
        assert_eq!(l.report(7).1, 1);
        // cut anywhere: no panic, and never lights past the report
        for n in 0..BOOT.len() {
            if let Some(l) = Lights::find(&BOOT[..n]) {
                assert_eq!(l.len, 1);
            }
        }
    }

    #[test]
    fn lights_with_an_id_and_odd_places_are_found() {
        // report 3: four bits of padding, then Caps, Num named in turn
        let d = [
            0x85, 0x03, 0x05, 0x08, 0x75, 0x04, 0x95, 0x01, 0x91, 0x03, 0x75, 0x01, 0x95, 0x02,
            0x09, 0x02, 0x09, 0x01, 0x91, 0x02, 0x75, 0x0A, 0x95, 0x01, 0x91, 0x03, 0x85, 0x04,
            0x75, 0x08, 0x91, 0x02,
        ];
        let l = Lights::find(&d).unwrap();
        assert_eq!((l.id, l.len), (3, 2));
        assert_eq!(l.report(2), ([3, 0x10, 0, 0, 0, 0, 0, 0, 0], 3));
        assert_eq!(l.report(1).0[1], 0x20);
        assert_eq!(Lights::find(&[]), None);
        assert_eq!(Lights::find(&[0xFE, 1, 2]), None);
        // a report too long to be a keyboard's lights
        let long = [0x05, 0x08, 0x19, 1, 0x29, 3, 0x75, 1, 0x95, 0xFF, 0x91, 2];
        assert_eq!(Lights::find(&long), None);
    }
}
