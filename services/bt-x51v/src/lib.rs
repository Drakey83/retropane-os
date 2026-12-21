//! The X51v's Bluetooth wiring, as the Bluetooth images see it (ADR-0033
//! P-S2, P-S3): the BRF6150's three power bits and its reset line in the
//! CPLD, the BTUART's pins, the radio reset and found at whatever speed
//! and sleep state Windows Mobile left it in, and TI's script from the
//! card checked whole and run. Moved out of `rp-btstart` (where each was
//! proven on the X51v, 2026-12-09) so every Bluetooth image and, later,
//! the shell use the one copy, as `rp-wifi-x51v` is Wi-Fi's.
//!
//! The choices are pure and host-tested ([`keyboard_pin`], [`Shown`]); the
//! port and the card are the device's.

#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

use core::fmt;

use rp_bt::Addr;

/// Where the user's own copies of TI's scripts are on the card (`tools/
/// romdump extract` takes them from their ROM).
pub const SCRIPT_DIR: &str = "RetroPane/bt/";

/// The longest PIN (Bluetooth 1.2: 16 bytes), a keyboard's.
pub const PIN_LEN: usize = 16;

/// A keyboard's PIN from 32 fresh random bytes (ADR-0033 P3: Bluetooth
/// 1.2's full 16 digits, about 53 bits, a new one every try): each digit
/// from a byte under 250 (so every digit is equally likely), the raw
/// bytes only if fewer than 16 such came (a chance under 10^-20). The
/// same draw as the Wireless app's pairing flow.
#[must_use]
pub fn keyboard_pin(random: &[u8; 32]) -> [u8; PIN_LEN] {
    let mut pin = [b'0'; PIN_LEN];
    let fair = random.iter().filter(|&&b| b < 250);
    for (d, b) in pin.iter_mut().zip(fair.chain(random.iter())) {
        *d = b'0' + b % 10;
    }
    pin
}

/// An address shown as people read it (`00:12:D2:...`, most significant
/// byte first; HCI carries it the other way round).
pub struct Shown<'a>(pub &'a Addr);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let a = self.0;
        write!(
            f,
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            a[5], a[4], a[3], a[2], a[1], a[0]
        )
    }
}

#[cfg(target_os = "none")]
mod x51v;
/// The device database's quirk bits (Android's interop list), as [`host::quirks`] returns them.
pub use rp_devdb::quirk;
#[cfg(target_os = "none")]
pub use x51v::*;
#[cfg(target_os = "none")]
pub mod host;
#[cfg(target_os = "none")]
pub mod service;
#[cfg(target_os = "none")]
pub mod sink;

/// A device's address as the log writes it, `AA:BB:CC:DD:EE:FF` (the
/// derived form wrote six numbers in brackets, and its printer and its
/// borrowed twin took 2.4 KB of the shell: R690).
pub struct Hex(pub [u8; 6]);

impl core::fmt::Display for Hex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        const D: &[u8; 16] = b"0123456789ABCDEF";
        let mut t = [b':'; 17];
        for (i, b) in self.0.iter().enumerate() {
            t[3 * i] = D[usize::from(b >> 4)];
            t[3 * i + 1] = D[usize::from(b & 15)];
        }
        f.write_str(core::str::from_utf8(&t).unwrap_or("?"))
    }
}

/// Pages tried before pairing gives up on a device that doesn't answer:
/// 10 of 5.12 s each, about the minute pairing waits.
pub const PAGES: u32 = 10;

/// Whether a failed connection is worth paging again: no answer (page
/// timeout 0x04, connection timeout 0x08, LMP response timeout 0x22, not
/// established 0x3E), no room for now (limited resources 0x0D), the radio
/// not free for it yet (command disallowed 0x0C: R930, today-0188, the
/// controller's and the A50's first pairings each refused in the same
/// millisecond, the search they were picked from still stopping, both
/// paired at the owner's second tap) or a
/// device's wait between pairings (repeated attempts 0x17), never a
/// refusal (authentication failed 0x05, PIN missing 0x06, rejected
/// 0x0D-0x0F's security and address refusals, the user's own "no" 0x13).
#[must_use]
pub const fn retry_page(why: u8) -> bool {
    matches!(
        why,
        0x04 | 0x08 | 0x0C | 0x0D | REPEATED_ATTEMPTS | 0x22 | 0x3E
    )
}

/// HCI's "repeated attempts" (0x17): a device's wait between pairings,
/// doubled at each failed one (the core spec's guard against PIN
/// guessing): paged again after a longer wait.
pub const REPEATED_ATTEMPTS: u8 = 0x17;

/// Whether `why` (an HCI status or reason) says the PIN was wrong:
/// authentication failure (0x05) or PIN or key missing (0x06).
#[must_use]
pub const fn wrong_pin(why: u8) -> bool {
    matches!(why, 0x05 | 0x06)
}

/// The fixed PINs headsets, speakers and controllers ship with, most
/// common first (Claude's call, the owner's delegation 2026-11-30: 0000
/// is the Bluetooth SIG's suggested default and nearly every headset's;
/// 1234, 1111 and 8888 are the others printed in manuals). Tried in turn
/// on a refusal, so none has to be typed: Windows Mobile asks the user,
/// BlueZ and Android guess one PIN from a list by name.
pub const FIXED_PINS: [&[u8]; 4] = [b"0000", b"1234", b"1111", b"8888"];

/// Dell's settle after the radio's power is off (bluetooth.md): 50 ms
/// before it may be powered again.
pub const OFF_SETTLE_US: u32 = 50_000;

/// R884: the ticks a power-up still waits, `ticks_since_off` after the
/// power-down (`hz` ticks a second): the rest of [`OFF_SETTLE_US`], else
/// none. The power-down no longer waits it out itself (it held the
/// screen 51 ms each time Bluetooth went off, today-0179): only a
/// power-up that comes sooner does.
#[must_use]
pub const fn settle_left(ticks_since_off: u32, hz: u32) -> u32 {
    (hz / 1000 * (OFF_SETTLE_US / 1000)).saturating_sub(ticks_since_off)
}

/// R945: a pad that sends without stopping, quiet past 300 ms (twenty of
/// its reports missed): nothing is held any more.
pub const fn gone_quiet(streams: bool, last: u32, now: u32) -> bool {
    streams && now.wrapping_sub(last) > 300
}

/// R945: four stick bytes all 0, a report not yet set (the PS4
/// controller's first), never a push up-left.
pub fn unset_sticks(axes: &[u8]) -> bool {
    axes.iter().all(|&b| b == 0)
}

#[cfg(test)]
mod quiet_tests {
    /// R945 (kit c8a72c78: an Up repeated a minute after the controller's
    /// reports stopped being read, and the X51v seemed frozen).
    #[test]
    fn a_streaming_pads_held_direction_ends_when_it_goes_quiet() {
        assert!(!super::gone_quiet(true, 1_000, 1_300), "300 ms: still held");
        assert!(super::gone_quiet(true, 1_000, 1_301), "past it: let go");
        assert!(
            !super::gone_quiet(false, 1_000, 60_000),
            "a pad that reports only on change keeps its repeat"
        );
        assert!(
            super::gone_quiet(true, u32::MAX - 100, 250),
            "across the clock's wrap"
        );
        assert!(super::unset_sticks(&[0, 0, 0, 0]));
        assert!(!super::unset_sticks(&[128, 0, 128, 128]), "a real push up");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R884: a power-up straight after a power-down waits Dell's 50 ms
    /// out; one after it, nothing.
    #[test]
    fn a_power_up_waits_only_what_is_left_of_the_settle() {
        let hz = 3_250_000;
        assert_eq!(super::settle_left(0, hz), 162_500);
        assert_eq!(super::settle_left(162_500 - 3250, hz), 3250, "1 ms left");
        assert_eq!(super::settle_left(162_500, hz), 0);
        assert_eq!(super::settle_left(u32::MAX, hz), 0);
    }

    #[test]
    fn an_address_is_logged_in_hex() {
        extern crate std;
        use std::format;
        assert_eq!(
            format!("{}", Hex([0x00, 0x1B, 0xDC, 0x0F, 0xA2, 0x7E])),
            "00:1B:DC:0F:A2:7E"
        );
        assert_eq!(format!("{}", Hex([0xFF; 6])), "FF:FF:FF:FF:FF:FF");
    }

    #[test]
    fn only_silence_is_paged_again_never_a_refusal() {
        for why in [0x04, 0x08, 0x0C, 0x0D, 0x17, 0x22, 0x3E] {
            assert!(retry_page(why), "{why:#04x}");
            assert!(!wrong_pin(why), "{why:#04x}");
        }
        // a wrong PIN is never paged again with the same PIN: the next
        // fixed one is tried instead
        for why in [0x05, 0x06] {
            assert!(wrong_pin(why) && !retry_page(why), "{why:#04x}");
        }
        assert_eq!(FIXED_PINS[0], b"0000");
        assert!(
            FIXED_PINS
                .iter()
                .all(|p| p.len() == 4 && p.iter().all(u8::is_ascii_digit))
        );
        for why in [0x00, 0x05, 0x06, 0x0E, 0x0F, 0x13, 0x16, 0x1F] {
            assert!(!retry_page(why), "{why:#04x}");
        }
    }

    #[test]
    fn a_pin_is_sixteen_digits_from_the_fair_bytes() {
        let mut r = [0u8; 32];
        for (i, b) in r.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(9);
        }
        r[1] = 250; // unfair: skipped
        r[2] = 255; // unfair: skipped
        let pin = keyboard_pin(&r);
        assert!(pin.iter().all(u8::is_ascii_digit));
        // 0, then 27 (i = 3), 36, 45
        assert_eq!(&pin[..4], b"0765");
    }

    #[test]
    fn too_few_fair_bytes_still_give_sixteen_digits() {
        let pin = keyboard_pin(&[251; 32]);
        assert_eq!(pin, [b'1'; PIN_LEN]);
    }

    #[test]
    fn addresses_read_most_significant_first() {
        let a = [0x56, 0x34, 0x12, 0xD2, 0x12, 0x00];
        assert_eq!(Shown(&a).to_string(), "00:12:D2:12:34:56");
    }
}
