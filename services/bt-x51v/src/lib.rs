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
#[cfg(target_os = "none")]
pub use x51v::*;
#[cfg(target_os = "none")]
pub mod host;
#[cfg(target_os = "none")]
pub mod service;

#[cfg(test)]
mod tests {
    use super::*;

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
