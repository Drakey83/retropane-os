//! The USB side of the device database (ADR-0033 R4): devices that need
//! another way in ([`Usb`]), and what each country's keyboards type
//! ([`Layout`]).
//!
//! Rule 0. Linux's HID driver carries over a thousand device quirks in its
//! code, and nearly all undo something it does to every device: asking for
//! reports nobody needs at the start, reading name strings, sending a second
//! request too soon, pausing polling. `rp-usbhost` does none of those, so
//! this list starts empty and takes a device only with what was seen to go
//! wrong. For layouts, every desktop asks its owner which one the keyboard
//! is, from whole tables; ours keeps only the keys that differ from the US
//! layout (German is 44 keys). A keyboard that names its country in its HID
//! descriptor gets that layout by itself; most say 0, and stay as set.

use rp_hid::keymap::{KeyMap, MAP_KEYS};

use crate::Walk;

/// Our USB devices, packed ([`find_usb_in`]'s form).
pub static USB: &[u8] = include_bytes!("../data/usb.bin");
/// Our layouts, packed ([`find_keys_in`]'s form).
pub static KEYS: &[u8] = include_bytes!("../data/keys.bin");

/// A layout's name's longest (bytes).
pub const KEYS_NAME: usize = 15;
/// A record's product that stands for every product of its vendor.
pub const ANY: u16 = 0xFFFF;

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

/// The record for a device: its own, else its vendor's, else none.
#[must_use]
pub fn find_usb(vendor: u16, product: u16) -> Option<Usb> {
    find_usb_in(USB, vendor, product)
}

/// [`find_usb`] in the table `t`: to its end, each record's vendor, product,
/// flags and country.
#[must_use]
pub fn find_usb_in(t: &[u8], vendor: u16, product: u16) -> Option<Usb> {
    let mut w = Walk(t);
    let mut next = || {
        Some(Usb {
            vendor: w.u16()?,
            product: w.u16()?,
            flags: w.u16()?,
            country: w.u8()?,
        })
    };
    let mut found: Option<Usb> = None;
    while let Some(u) = next() {
        if u.vendor == vendor && (u.product == product || (u.product == ANY && found.is_none())) {
            found = Some(u);
        }
    }
    found
}

/// One country's keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout<'a> {
    /// HID's country code (HID 1.11, 6.2.1).
    pub country: u8,
    /// Its name.
    pub name: &'a str,
    /// What its keys type.
    pub map: KeyMap,
}

/// The layout for HID country code `country`; none for 0 ("not said") or
/// one not listed.
#[must_use]
pub fn find_keys(country: u8) -> Option<Layout<'static>> {
    find_keys_in(KEYS, country)
}

/// [`find_keys`] in the table `t`: to its end, each layout's country, its
/// name's length and the name, how many keys differ from the US layout, and
/// each such key's place (its level times [`MAP_KEYS`] and its slot) and
/// the character it types, in UTF-8 (0: nothing).
#[must_use]
#[inline(never)]
pub fn find_keys_in(t: &[u8], country: u8) -> Option<Layout<'_>> {
    let mut w = Walk(t);
    loop {
        let code = w.u8()?;
        let n = w.u8()?;
        let name = w.take(usize::from(n))?;
        let mut map = KeyMap::US;
        for _ in 0..w.u8()? {
            let at = usize::from(w.u8()?);
            let first = w.u8()?;
            // two and three byte forms: every UTF-16 unit has one
            let more = match first {
                0..=0x7F => 0,
                0x80..=0xDF => 1,
                _ => 2,
            };
            let mut c = u16::from(first) & (0x7F >> (more + usize::from(more > 0)));
            for &b in w.take(more)? {
                c = c << 6 | u16::from(b & 0x3F);
            }
            *map.levels.get_mut(at / MAP_KEYS)?.get_mut(at % MAP_KEYS)? = c;
        }
        if code == country && code != 0 {
            return Some(Layout {
                country,
                name: core::str::from_utf8(name).ok()?,
                map,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack;
    use rp_hid::State;
    use rp_hid::keymap::{Action, Keys};

    const LAYOUTS: &str = include_str!("../lists/keys.txt");

    /// What pressing `usages` together types in `country`'s layout.
    fn typed(country: u8, usages: &[u8]) -> Option<Action> {
        let l = find_keys(country).unwrap();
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
        // `cargo xtask devdb` after a change to either list
        assert_eq!(pack::usb(include_str!("../lists/usb.txt")).unwrap(), USB);
        assert_eq!(pack::keys(LAYOUTS).unwrap(), KEYS);
        assert_eq!(find_usb(1, 2), None);
        for (code, name) in [(8, "French"), (9, "German"), (32, "UK")] {
            assert_eq!(find_keys(code).unwrap().name, name);
        }
        assert_eq!(find_keys(0), None);
        assert_eq!(find_keys(200), None);
        // past ASCII, in one, two and three bytes
        let de = find_keys(9).unwrap().map.levels;
        let at = |u| KeyMap::slot(u).unwrap();
        assert_eq!(de[0][at(0x2F)], u16::from(b'\xFC'));
        assert_eq!(de[2][at(0x08)], 0x20AC);
        assert_eq!(de[0][at(0x04)], u16::from(b'a'));
    }

    #[test]
    fn a_devices_own_row_wins_over_its_vendors() {
        let t = pack::usb("1234:* slow # late\n1234:0002 boot ignore country=9 # both\n").unwrap();
        let get = |v, p| find_usb_in(&t, v, p);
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
    fn german_french_and_uk_keys_type_what_is_printed_on_them() {
        let c = |x: u8| Some(Action::Char(char::from(x)));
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
        // letters past ASCII (R1128)
        let l = |x| Some(Action::Char(x));
        assert_eq!(typed(9, &[0x33]), l('ö'));
        assert_eq!(typed(9, &[0x33, SHIFT]), l('Ö'));
        assert_eq!(typed(9, &[0x2D]), l('ß'));
        assert_eq!(typed(9, &[0x08, ALTGR]), l('€'));
        assert_eq!(typed(8, &[0x1F]), l('é'));
        assert_eq!(typed(32, &[0x08, ALTGR]), l('é'));
        // the left Alt still switches programs
        assert_eq!(typed(9, &[0x2B, 0xE2]), Some(Action::SwitchApps));
    }

    /// The keys pressed and let go in turn, each with what is held.
    fn keys_typed(country: u8, keys: &[&[u8]]) -> std::string::String {
        let l = find_keys(country).unwrap();
        let mut k = Keys::new();
        let mut got = std::string::String::new();
        for held in keys {
            let mut s = State::default();
            for &u in *held {
                s.keys[usize::from(u / 32)] |= 1 << (u % 32);
            }
            k.report_in(Some(&l.map), &s, 0, &mut |a| match a {
                Action::Char(c) => got.push(c),
                Action::Delete => got.push('<'),
                a => panic!("{a:?}"),
            });
            k.report_in(Some(&l.map), &State::default(), 0, &mut |_| {});
        }
        got
    }

    /// The accent keys wait for their letter (R1128), as printed on them.
    #[test]
    fn an_accent_key_goes_on_the_next_letter() {
        const SHIFT: u8 = 0xE1;
        const ALTGR: u8 = 0xE6;
        let (hat, acute, e, q, space, back) = (
            &[0x35][..],
            &[0x2E][..],
            &[8][..],
            &[0x14][..],
            &[0x2C][..],
            &[0x2A][..],
        );
        assert_eq!(keys_typed(9, &[hat, e, e]), "êe");
        assert_eq!(keys_typed(9, &[acute, &[8, SHIFT]]), "É");
        assert_eq!(keys_typed(9, &[&[0x2E, SHIFT], &[4]]), "à");
        assert_eq!(keys_typed(9, &[hat, space, acute, space]), "^´", "alone");
        assert_eq!(keys_typed(9, &[hat, q]), "^q", "no such letter: both");
        assert_eq!(keys_typed(9, &[hat, hat, e]), "^^e");
        assert_eq!(keys_typed(9, &[acute, back, e, back]), "e<", "taken back");
        // French: ^ and ¨ beside P, ~ and ` on AltGr; AltGr's ^ is itself
        assert_eq!(
            keys_typed(8, &[&[0x2F], e, &[0x2F, SHIFT], &[0x1C, SHIFT]]),
            "êŸ"
        );
        assert_eq!(
            keys_typed(8, &[&[0x1F, ALTGR], &[0x11], &[0x24, ALTGR], e]),
            "ñè"
        );
        assert_eq!(keys_typed(8, &[&[0x26, ALTGR], e]), "^e");
    }

    #[test]
    fn caps_lock_turns_letters_only() {
        let l = find_keys(8).unwrap();
        let mut k = Keys::new();
        let mut got = std::vec::Vec::new();
        for u in [0x39u8, 0x14, 0x1E] {
            let mut s = State::default();
            s.keys[usize::from(u / 32)] |= 1 << (u % 32);
            k.report_in(Some(&l.map), &s, 0, &mut |a| got.push(a));
            k.report_in(Some(&l.map), &State::default(), 0, &mut |_| {});
        }
        assert_eq!(got, [Action::Char('A'), Action::Char('&')]);
    }
}
