//! The Bluetooth switch as it was left, kept on the card (R1284).
//!
//! Windows Mobile keeps its radios' state in the registry. Ours raised
//! Bluetooth at every start once a device was paired, switched off or not.
//! Only what the person asks for is kept: never the OS's own way down, nor
//! the headset it calls again by itself.

use rp_app::radio::Ask;

/// Where it is kept, beside the pairings: one byte, 1 on, 0 off.
pub const PATH: &str = "RetroPane/bt/on.bin";

/// What `a`, asked on the screen, leaves the switch at; `None`: as it was.
/// A search or a connection needs the radio, so either switches it on.
#[must_use]
pub const fn left_at(a: Ask) -> Option<bool> {
    match a {
        Ask::Power(on) => Some(on),
        Ask::Search | Ask::Connect(_) => Some(true),
        _ => None,
    }
}

/// Whether the radio may come up by itself at start: `read` bytes of `kept`
/// were there. No file (never switched), or one that says nothing known, is
/// on, as every kit before this did.
#[must_use]
pub fn on_at_start(read: Option<usize>, kept: &[u8]) -> bool {
    !(read == Some(1) && kept.first() == Some(&0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switched_off_stays_off_and_all_else_starts() {
        assert!(!on_at_start(Some(1), &[0, 0]));
        assert!(on_at_start(Some(1), &[1, 0]));
        assert!(on_at_start(None, &[0, 0]), "never switched");
        assert!(on_at_start(Some(0), &[0, 0]), "an empty file");
        assert!(on_at_start(Some(1), &[7, 0]), "not ours");
    }

    #[test]
    fn a_search_or_a_connection_is_a_switch_on() {
        assert_eq!(left_at(Ask::Power(false)), Some(false));
        assert_eq!(left_at(Ask::Power(true)), Some(true));
        assert_eq!(left_at(Ask::Search), Some(true));
        assert_eq!(left_at(Ask::Connect(0x80)), Some(true));
        assert_eq!(left_at(Ask::WifiPower(false)), None);
    }
}
