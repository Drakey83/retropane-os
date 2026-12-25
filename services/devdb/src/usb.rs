//! The USB side of the device database (ADR-0033 R4): devices that need
//! another way in ([`Usb`]), and what each country's keyboards type
//! ([`Layout`]).
//!
//! Rule 0. Linux's HID driver carries over a thousand device quirks in its
//! code, and nearly all undo something it does to every device: asking for
//! reports nobody needs at the start, reading name strings, sending a second
//! request too soon, pausing polling. `rp-usbhost` does none of those, so
//! this list starts empty and takes a device only with what was seen to go
//! wrong, on the card where a new row needs no new OS. For layouts, every
//! desktop asks its owner which one the keyboard is. A keyboard that names
//! its country in its HID descriptor gets that layout by itself; most say 0,
//! and stay as set.

use rp_hid::keymap::{KeyMap, MAP_KEYS};

use crate::{Error, KIND_KEYS, KIND_USB, Scan, Stream};

/// A record's product that stands for every product of its vendor.
pub const ANY: u16 = 0xFFFF;
/// A USB record: vendor, product, flags, country, a spare byte.
pub const USB_RECORD: usize = 8;

/// What a listed device needs.
pub mod flag {
    /// Its report descriptor is wrong: the boot protocol instead.
    pub const BOOT: u16 = 1 << 0;
    /// Leave it alone: it breaks when set up as what it says it is.
    pub const IGNORE: u16 = 1 << 1;
    /// Give it long pauses while it is set up.
    pub const SLOW: u16 = 1 << 2;
    /// Each bit's name, in the list and in logs.
    pub const NAMES: [&str; 3] = ["boot", "ignore", "slow"];
}

/// One listed USB device.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Usb {
    /// Its vendor ID.
    pub vendor: u16,
    /// Its product ID, or [`ANY`].
    pub product: u16,
    /// What it needs ([`flag`]; bits not known here are left alone).
    pub flags: u16,
    /// The country its keys are for when it doesn't say (0: as it says).
    pub country: u8,
}

impl Usb {
    /// The record's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; USB_RECORD] {
        let (v, p, f) = (
            self.vendor.to_le_bytes(),
            self.product.to_le_bytes(),
            self.flags.to_le_bytes(),
        );
        [v[0], v[1], p[0], p[1], f[0], f[1], self.country, 0]
    }

    /// A record read back.
    #[must_use]
    pub fn from_bytes(b: &[u8; USB_RECORD]) -> Self {
        Self {
            vendor: u16::from_le_bytes([b[0], b[1]]),
            product: u16::from_le_bytes([b[2], b[3]]),
            flags: u16::from_le_bytes([b[4], b[5]]),
            country: b[6],
        }
    }
}

/// The record for a device: its own, else its vendor's, else none.
pub fn find_usb_streamed(
    stream: Stream<'_>,
    vendor: u16,
    product: u16,
) -> Result<Option<Usb>, Error> {
    let mut scan = Scan::<USB_RECORD>::new(KIND_USB);
    let mut found: Option<Usb> = None;
    let ok = stream(&mut |piece| {
        scan.feed(piece, &mut |r| {
            let u = Usb::from_bytes(r);
            if u.vendor == vendor && (u.product == product || (u.product == ANY && found.is_none()))
            {
                found = Some(u);
            }
        });
    });
    if !ok {
        return Err(Error::Read);
    }
    scan.finish()?;
    Ok(found)
}

/// A layout's name's longest (ASCII, zero-padded).
pub const KEYS_NAME: usize = 15;
/// A layout record: country, name, three levels of UTF-16 units.
pub const KEYS_RECORD: usize = 1 + KEYS_NAME + 3 * 2 * MAP_KEYS;

/// One country's keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    /// HID's country code (HID 1.11, 6.2.1).
    pub country: u8,
    name: [u8; KEYS_NAME],
    /// What its keys type.
    pub map: KeyMap,
}

impl Layout {
    /// A layout typing nothing yet (a long name cut, ASCII only).
    #[must_use]
    pub fn new(country: u8, name: &str) -> Self {
        let mut n = [0; KEYS_NAME];
        for (to, b) in n.iter_mut().zip(name.bytes().filter(u8::is_ascii)) {
            *to = b;
        }
        Self {
            country,
            name: n,
            map: KeyMap {
                levels: [[0; MAP_KEYS]; 3],
            },
        }
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        let n = self.name.iter().position(|&b| b == 0);
        core::str::from_utf8(&self.name[..n.unwrap_or(KEYS_NAME)]).unwrap_or("")
    }

    /// The record's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; KEYS_RECORD] {
        let mut b = [0; KEYS_RECORD];
        b[0] = self.country;
        b[1..=KEYS_NAME].copy_from_slice(&self.name);
        let units = self.map.levels.iter().flatten();
        for (to, u) in b[1 + KEYS_NAME..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(units)
        {
            to.copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    /// A record read back.
    #[must_use]
    pub fn from_bytes(b: &[u8; KEYS_RECORD]) -> Self {
        let mut l = Self::new(b[0], "");
        l.name.copy_from_slice(&b[1..=KEYS_NAME]);
        let units = l.map.levels.iter_mut().flatten();
        for (from, u) in b[1 + KEYS_NAME..].as_chunks::<2>().0.iter().zip(units) {
            *u = u16::from_le_bytes([from[0], from[1]]);
        }
        l
    }
}

/// The layout for HID country code `country`; none for 0 ("not said") or
/// one not listed.
pub fn find_keys_streamed(stream: Stream<'_>, country: u8) -> Result<Option<Layout>, Error> {
    if country == 0 {
        return Ok(None);
    }
    let mut scan = Scan::<KEYS_RECORD>::new(KIND_KEYS);
    let mut found = None;
    let ok = stream(&mut |piece| {
        scan.feed(piece, &mut |r| {
            if found.is_none() && r[0] == country {
                found = Some(Layout::from_bytes(r));
            }
        });
    });
    if !ok {
        return Err(Error::Read);
    }
    scan.finish()?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack;
    use rp_hid::State;
    use rp_hid::keymap::{Action, Keys};

    const LAYOUTS: &str = include_str!("../lists/keys.txt");

    #[allow(clippy::type_complexity)] // the finders' own stream, spelled out
    fn feed<'a>(t: &'a [u8], step: usize) -> impl FnMut(&mut dyn FnMut(&[u8])) -> bool + 'a {
        move |to| {
            t.chunks(step).for_each(&mut *to);
            true
        }
    }

    fn layout(t: &[u8], country: u8) -> Option<Layout> {
        find_keys_streamed(&mut feed(t, 100), country).unwrap()
    }

    /// What pressing `usages` together types in `country`'s layout.
    fn typed(country: u8, usages: &[u8]) -> Option<Action> {
        let l = layout(&pack::keys(LAYOUTS).unwrap(), country).unwrap();
        let mut s = State::default();
        for u in usages {
            s.keys[usize::from(u / 32)] |= 1 << (u % 32);
        }
        let mut a = None;
        Keys::new().report_in(Some(&l.map), &s, 0, &mut |x| a = Some(x));
        a
    }

    #[test]
    fn the_repos_own_lists_pack_and_read_back() {
        let t = pack::usb(include_str!("../lists/usb.txt")).unwrap();
        assert_eq!(find_usb_streamed(&mut feed(&t, 3), 1, 2), Ok(None));
        let t = pack::keys(LAYOUTS).unwrap();
        for (code, name) in [(8, "French"), (9, "German"), (32, "UK")] {
            assert_eq!(layout(&t, code).unwrap().name(), name);
        }
        assert_eq!(layout(&t, 0), None);
        assert_eq!(layout(&t, 200), None);
    }

    #[test]
    fn a_devices_own_row_wins_over_its_vendors() {
        let t = pack::usb("1234:* slow # late\n1234:0002 boot ignore country=9 # both\n").unwrap();
        let get = |v, p| find_usb_streamed(&mut feed(&t, 5), v, p).unwrap();
        assert_eq!(get(0x1234, 7).unwrap().flags, flag::SLOW);
        let own = get(0x1234, 2).unwrap();
        assert_eq!((own.flags, own.country), (flag::BOOT | flag::IGNORE, 9));
        assert_eq!(get(0x1235, 2), None);
    }

    #[test]
    fn a_row_without_a_reason_or_with_a_slip_is_refused() {
        for bad in [
            "1234:0001 boot",
            "1234:0001 boot #",
            "1234 boot # x",
            "12x4:0001 boot # x",
            "1234:ffff boot # x",
            "1234:0001 bot # x",
            "1234:0001 country=x # x",
            "1234:0001 boot # x\n1234:0001 slow # x",
        ] {
            assert!(pack::usb(bad).is_err(), "{bad}");
        }
        assert!(pack::keys("German\n").is_err());
        assert!(pack::keys("[German] country=0\n").is_err());
        assert!(pack::keys("[German] country=9\nqwertz\n").is_err());
        let twice = format!("{LAYOUTS}\n{LAYOUTS}");
        assert!(pack::keys(&twice).is_err());
    }

    #[test]
    fn a_damaged_table_is_refused_whole() {
        let good = pack::usb("1234:0001 boot # x\n5678:0001 slow # x\n").unwrap();
        let find = |t: &[u8]| find_usb_streamed(&mut feed(t, 4), 0x1234, 1);
        assert!(find(&good).unwrap().is_some());
        for n in 0..good.len() {
            assert_eq!(find(&good[..n]), Err(Error::Malformed), "cut at {n}");
        }
        assert_eq!(find(&[&good[..], &[0]].concat()), Err(Error::Malformed));
        for i in 0..12 {
            let mut t = good.clone();
            t[i] ^= 0x40;
            assert_eq!(find(&t), Err(Error::Malformed), "byte {i}");
        }
        assert_eq!(find_usb_streamed(&mut |_| false, 1, 1), Err(Error::Read));
        // one table is never taken for another
        assert!(find_keys_streamed(&mut feed(&good, 4), 9).is_err());
    }

    #[test]
    fn german_french_and_uk_keys_type_what_is_printed_on_them() {
        let c = |x: u8| Some(Action::Char(x));
        const SHIFT: u8 = 0xE1;
        const CTRL: u8 = 0xE0;
        const ALTGR: u8 = 0xE6;
        assert_eq!(typed(9, &[0x1C]), c(b'z'));
        assert_eq!(typed(9, &[0x1D, SHIFT]), c(b'Y'));
        assert_eq!(typed(9, &[0x24, ALTGR]), c(b'{'));
        assert_eq!(typed(9, &[0x14, ALTGR]), c(b'@'));
        assert_eq!(typed(9, &[0x64]), c(b'<'));
        assert_eq!(typed(8, &[0x14]), c(b'a'));
        assert_eq!(typed(8, &[0x1E]), c(b'&'));
        assert_eq!(typed(8, &[0x1E, SHIFT]), c(b'1'));
        assert_eq!(typed(8, &[0x27, ALTGR]), c(b'@'));
        assert_eq!(typed(32, &[0x1F, SHIFT]), c(b'"'));
        assert_eq!(typed(32, &[0x32]), c(b'#'));
        assert_eq!(typed(32, &[0x31]), c(b'#'));
        // Undo is where Z is printed; Enter and Esc never move
        assert_eq!(typed(9, &[0x1C, CTRL]), Some(Action::Undo));
        assert_eq!(typed(8, &[0x1A, CTRL]), Some(Action::Undo));
        assert_eq!(typed(8, &[0x28]), Some(Action::Enter));
        assert_eq!(typed(8, &[0x29]), Some(Action::Back));
        assert_eq!(typed(8, &[0x2C]), c(b' '));
        // a letter the shell can't hold yet types nothing
        assert_eq!(typed(9, &[0x33]), None);
        // the left Alt still switches programs
        assert_eq!(typed(9, &[0x2B, 0xE2]), Some(Action::SwitchApps));
    }

    #[test]
    fn caps_lock_turns_letters_only() {
        let l = layout(&pack::keys(LAYOUTS).unwrap(), 8).unwrap();
        let mut k = Keys::new();
        let mut got = std::vec::Vec::new();
        for u in [0x39u8, 0x14, 0x1E] {
            let mut s = State::default();
            s.keys[usize::from(u / 32)] |= 1 << (u % 32);
            k.report_in(Some(&l.map), &s, 0, &mut |a| got.push(a));
            k.report_in(Some(&l.map), &State::default(), 0, &mut |_| {});
        }
        assert_eq!(got, [Action::Char(b'A'), Action::Char(b'&')]);
    }
}
