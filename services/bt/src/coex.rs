//! Wi-Fi and Bluetooth on one band (R673): what the Bluetooth radio is
//! told while the ACX100 is on the air.
//!
//! Dell's driver (`BTHCI.dll`, finding only, docs/hw/bluetooth.md) sends
//! TI's "Soft Gemini" command `0xFE15` with Wi-Fi's power: the BRF6150 and
//! the ACX100 then share the air over their coexistence lines (the Wi-Fi
//! side's combo bit, docs/hw/acx100.md). It leaves the hops to the radio's
//! own channel assessment, which takes seconds of lost packets to learn
//! where Wi-Fi is. Linux's TI drivers do the same handshake on the Wi-Fi
//! side only. Ours adds what the OS already knows: the channel Wi-Fi
//! joined, given to the radio as the host's channel map (HCI 1.2's Set AFH
//! Host Channel Classification), so the hops leave that band from the
//! first packet. The two commands go one at a time, the next on the
//! first's Command Complete (or after [`WAIT_MS`] with none: a radio that
//! doesn't answer a vendor command never stops the rest).

use crate::command;

/// TI's Soft Gemini command (vendor).
pub const SOFT_GEMINI: u16 = 0xFE15;
/// HCI_Set_AFH_Host_Channel_Classification.
pub const SET_AFH_HOST_CLASS: u16 = 0x0C3F;
/// A command unanswered this long: the next one goes anyway.
pub const WAIT_MS: u32 = 1000;
/// Bluetooth's channels left out on each side of a Wi-Fi channel's
/// centre: 802.11b's spectrum is 22 MHz wide (+-11 MHz).
pub const HALF_WIDTH_MHZ: u32 = 11;

/// Dell's Soft Gemini parameters (`TICoexEnable.bts` / `TICoexDisable.bts`,
/// TI's of 2004-06-13): Wi-Fi on, or off.
#[must_use]
pub const fn soft_gemini(wifi_on: bool) -> [u8; 18] {
    let m = if wifi_on { 0x00 } else { 0xFF };
    let mut p = [0xFF; 18];
    p[0] = wifi_on as u8;
    p[1] = 0xE9;
    p[2] = 0x01;
    p[14] = m;
    p[15] = m;
    p[17] = m;
    p
}

/// The host's channel map with Wi-Fi on `channel` (1-14; `None` or 0:
/// Wi-Fi not on one channel, every channel left to the radio): bit `n`
/// is Bluetooth's channel at 2402 + n MHz, set where it may hop, bit 79
/// clear as the specification requires.
#[must_use]
pub fn host_map(channel: Option<u8>) -> [u8; 10] {
    let centre = match channel {
        Some(c @ 1..=13) => Some(2407 + 5 * u32::from(c)),
        Some(14) => Some(2484),
        _ => None,
    };
    let mut map = [0u8; 10];
    for n in 0..79u32 {
        let f = 2402 + n;
        let near = centre.is_some_and(|c| f.abs_diff(c) <= HALF_WIDTH_MHZ);
        if !near {
            map[(n / 8) as usize] |= 1 << (n % 8);
        }
    }
    map
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Idle,
    /// Soft Gemini sent at `at`, for this Wi-Fi state.
    Gemini {
        at: u32,
        air: Option<u8>,
    },
    /// The map sent at `at`.
    Map {
        at: u32,
        air: Option<u8>,
    },
}

/// What the radio has been told of Wi-Fi, and what it is told next.
#[derive(Clone, Copy, Debug)]
pub struct Coex {
    /// Wi-Fi now: `None` off, `Some(0)` on but on no one channel (looking),
    /// `Some(c)` joined on channel `c`.
    want: Option<u8>,
    /// What the radio last took in full (`None`: nothing since power-up).
    told: Option<Option<u8>>,
    step: Step,
}

impl Default for Coex {
    fn default() -> Self {
        Self::new()
    }
}

impl Coex {
    /// Nothing told yet, Wi-Fi off.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            want: None,
            told: None,
            step: Step::Idle,
        }
    }

    /// The radio powered up (again): it knows nothing; told afresh.
    pub fn reset(&mut self) {
        self.told = None;
        self.step = Step::Idle;
    }

    /// Wi-Fi's state now (see [`Coex`]'s `want`).
    pub fn set(&mut self, air: Option<u8>) {
        self.want = air;
    }

    /// Whether the radio knows Wi-Fi's state now.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.step == Step::Idle && self.told == Some(self.want)
    }

    /// The next command to send, given the opcode a Command Complete just
    /// answered (if any): its length in `out`.
    pub fn next(&mut self, now: u32, completed: Option<u16>, out: &mut [u8]) -> Option<usize> {
        match self.step {
            Step::Gemini { at, air }
                if completed == Some(SOFT_GEMINI) || now.wrapping_sub(at) > WAIT_MS =>
            {
                self.step = Step::Map { at: now, air };
                return command(SET_AFH_HOST_CLASS, &host_map(air), out);
            }
            Step::Map { at, air }
                if completed == Some(SET_AFH_HOST_CLASS) || now.wrapping_sub(at) > WAIT_MS =>
            {
                self.step = Step::Idle;
                self.told = Some(air);
            }
            Step::Gemini { .. } | Step::Map { .. } => return None,
            Step::Idle => {}
        }
        if self.told == Some(self.want) {
            return None;
        }
        let air = self.want;
        self.step = Step::Gemini { at: now, air };
        command(SOFT_GEMINI, &soft_gemini(air.is_some()), out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(b: &[u8]) -> u16 {
        u16::from_le_bytes([b[1], b[2]])
    }

    #[test]
    fn soft_gemini_is_dells_bytes() {
        let on = [
            0x01, 0xE9, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
            0x00, 0x00, 0xFF, 0x00,
        ];
        assert_eq!(soft_gemini(true), on);
        let mut off = [0xFF; 18];
        off[..3].copy_from_slice(&[0x00, 0xE9, 0x01]);
        assert_eq!(soft_gemini(false), off);
    }

    fn set(map: &[u8; 10], n: u32) -> bool {
        map[(n / 8) as usize] >> (n % 8) & 1 == 1
    }

    #[test]
    fn the_map_leaves_out_the_joined_channels_22_mhz_and_keeps_20_or_more() {
        // no Wi-Fi channel: all 79, bit 79 clear
        let all = host_map(None);
        assert_eq!(all, host_map(Some(0)));
        assert!((0..79).all(|n| set(&all, n)));
        assert!(!set(&all, 79));
        for c in 1..=14u8 {
            let m = host_map(Some(c));
            let centre = if c == 14 {
                2484
            } else {
                2407 + 5 * u32::from(c)
            };
            let mut good = 0;
            for n in 0..79 {
                let f = 2402 + n;
                assert_eq!(set(&m, n), f.abs_diff(centre) > 11, "channel {c}, {f} MHz");
                good += u32::from(set(&m, n));
            }
            assert!(good >= 20, "channel {c}: {good}");
            assert!(!set(&m, 79));
        }
        // channel 6 (2437 MHz): 2426-2448 out, 23 channels
        let six = host_map(Some(6));
        assert!(set(&six, 23) && !set(&six, 24) && !set(&six, 46) && set(&six, 47));
    }

    #[test]
    fn one_command_at_a_time_and_the_next_on_its_answer() {
        let mut c = Coex::new();
        let mut out = [0u8; 32];
        // Wi-Fi off and nothing told since power-up: told off
        let n = c.next(0, None, &mut out).unwrap();
        assert_eq!(op(&out[..n]), SOFT_GEMINI);
        assert_eq!(out[4], 0);
        // nothing more until the answer
        assert!(c.next(10, None, &mut out).is_none());
        let n = c.next(20, Some(SOFT_GEMINI), &mut out).unwrap();
        assert_eq!(op(&out[..n]), SET_AFH_HOST_CLASS);
        assert_eq!(&out[4..14], &host_map(None));
        assert!(c.next(30, Some(SET_AFH_HOST_CLASS), &mut out).is_none());
        assert!(c.settled());
        // Wi-Fi joins channel 11: told on, then its map
        c.set(Some(11));
        assert!(!c.settled());
        let n = c.next(40, None, &mut out).unwrap();
        assert_eq!((op(&out[..n]), out[4]), (SOFT_GEMINI, 1));
        let n = c.next(50, Some(SOFT_GEMINI), &mut out).unwrap();
        assert_eq!(&out[4..n], &host_map(Some(11)));
        assert!(c.next(60, Some(SET_AFH_HOST_CLASS), &mut out).is_none());
        assert!(c.settled());
        // nothing again while it holds
        assert!(c.next(70, None, &mut out).is_none());
    }

    #[test]
    fn a_change_mid_way_is_told_after_and_a_silent_radio_never_stops_it() {
        let mut c = Coex::new();
        let mut out = [0u8; 32];
        c.set(Some(0));
        c.next(0, None, &mut out).unwrap();
        // Wi-Fi joins channel 1 while Soft Gemini is unanswered
        c.set(Some(1));
        // no answer: the map goes after the wait (for the state sent)
        assert!(c.next(WAIT_MS, None, &mut out).is_none());
        let n = c.next(WAIT_MS + 1, None, &mut out).unwrap();
        assert_eq!(&out[4..n], &host_map(Some(0)));
        // no answer again: then the new state from the start
        let n = c.next(2 * WAIT_MS + 2, None, &mut out).unwrap();
        assert_eq!((op(&out[..n]), out[4]), (SOFT_GEMINI, 1));
        c.next(2 * WAIT_MS + 3, Some(SOFT_GEMINI), &mut out)
            .unwrap();
        assert_eq!(&out[4..14], &host_map(Some(1)));
        c.next(2 * WAIT_MS + 4, Some(SET_AFH_HOST_CLASS), &mut out);
        assert!(c.settled());
        // a power-up tells it all again
        c.reset();
        assert!(!c.settled());
        assert!(c.next(0, None, &mut out).is_some());
    }
}
