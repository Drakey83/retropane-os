//! The X51v's Wireless button (R696; the owner, kit os-0018, 2026-12-11:
//! "wifi/bluettoth physical button stil doesnt do anything when pressed").
//!
//! Windows Mobile on the X51v (default.hv: Button 6 runs
//! `\Windows\AppButtons\Wireless Power.lnk`, Dell's `WirelessButton.exe`,
//! its text read 2026-12-11): the first press says "Press the Wireless
//! button again within 5 seconds to disable (or enable) wireless", and a
//! second press within the 5 seconds turns all wireless off or on
//! (`WirelessOnOff.exe`). The two presses keep a pocket from switching it.
//!
//! Ours keeps the key's job and its two presses (the notice between the
//! softkeys says "Again: wireless off", up for the 5 seconds; the owner's rule: keys
//! behave as in Windows Mobile), from any screen. Iterate: Dell's "on"
//! turned on every radio, whatever was on before; ours turns back on the
//! radios that were on when the button turned them off (both, when it
//! never did), so a Bluetooth-only user doesn't find Wi-Fi powered (and
//! its battery cost) after an off and on.

use rp_app::radio::{Ask, BtNow, WifiNow};

use super::{Action, Shell};

/// How long the first press waits for the second (Dell's 5 seconds).
pub(crate) const AGAIN_MS: u32 = 5_000;

/// What a press of the Wireless button does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Press {
    /// The first: asks for a second within [`AGAIN_MS`]; `off` says which
    /// way it would switch.
    Asks { off: bool },
    /// The second, in time: these radios (Wi-Fi, Bluetooth) switched to
    /// `on`.
    Switch { on: bool, wifi: bool, bt: bool },
}

/// The press at `now` (ms), the first press's time if one waits, which
/// radios are on, and which were on when the button last turned them off.
pub(crate) const fn press(
    now: u32,
    first: Option<u32>,
    on: (bool, bool),
    back: (bool, bool),
) -> Press {
    let any = on.0 || on.1;
    match first {
        Some(t) if now.wrapping_sub(t) <= AGAIN_MS => {
            if any {
                Press::Switch {
                    on: false,
                    wifi: on.0,
                    bt: on.1,
                }
            } else if back.0 || back.1 {
                Press::Switch {
                    on: true,
                    wifi: back.0,
                    bt: back.1,
                }
            } else {
                Press::Switch {
                    on: true,
                    wifi: true,
                    bt: true,
                }
            }
        }
        _ => Press::Asks { off: any },
    }
}

impl Shell {
    /// The Wireless button pressed.
    pub(crate) fn wireless_button(&mut self) -> Action {
        let on = (
            !matches!(self.radios.wifi, WifiNow::Off),
            !matches!(self.radios.bt, BtNow::Off),
        );
        match press(self.now, self.wl_first.take(), on, self.wl_back) {
            Press::Asks { off } => {
                self.wl_first = Some(self.now);
                self.show_notice(if off {
                    "Again: wireless off"
                } else {
                    "Again: wireless on"
                });
                // up for the whole wait, not a notice's 2 s
                if let Some((what, _)) = self.notice {
                    self.notice = Some((what, self.now.wrapping_add(AGAIN_MS)));
                }
            }
            Press::Switch { on, wifi, bt } => {
                if !on {
                    self.wl_back = (wifi, bt);
                }
                if wifi {
                    self.queue_radio(Ask::WifiPower(on));
                }
                if bt {
                    self.queue_radio(Ask::Power(on));
                }
                self.show_notice(if on { "Wireless on" } else { "Wireless off" });
            }
        }
        Action::Redraw
    }

    /// `a` queued for the radios, as an app's asks are.
    fn queue_radio(&mut self, a: Ask) {
        if let Some(s) = self.apps.radio.iter_mut().find(|s| s.is_none()) {
            *s = Some(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_press_only_asks_and_a_second_in_time_switches() {
        // Wi-Fi on, Bluetooth off: the first press asks to turn it off
        assert_eq!(
            press(1_000, None, (true, false), (false, false)),
            Press::Asks { off: true }
        );
        // the second within 5 s turns off what is on
        assert_eq!(
            press(5_900, Some(1_000), (true, false), (false, false)),
            Press::Switch {
                on: false,
                wifi: true,
                bt: false
            }
        );
        // exactly at the edge still counts; a moment past asks again
        assert!(matches!(
            press(6_000, Some(1_000), (true, true), (false, false)),
            Press::Switch { .. }
        ));
        assert_eq!(
            press(6_001, Some(1_000), (true, true), (false, false)),
            Press::Asks { off: true }
        );
    }

    #[test]
    fn on_again_brings_back_the_radios_that_were_on() {
        // off by the button with Bluetooth alone on: on again is Bluetooth alone
        assert_eq!(
            press(100, Some(0), (false, false), (false, true)),
            Press::Switch {
                on: true,
                wifi: false,
                bt: true
            }
        );
        // never switched off by the button: both
        assert_eq!(
            press(100, Some(0), (false, false), (false, false)),
            Press::Switch {
                on: true,
                wifi: true,
                bt: true
            }
        );
        assert_eq!(
            press(0, None, (false, false), (true, true)),
            Press::Asks { off: false }
        );
    }

    #[test]
    fn the_clock_wrapping_between_the_presses_still_counts() {
        assert!(matches!(
            press(500, Some(u32::MAX - 500), (true, true), (false, false)),
            Press::Switch { on: false, .. }
        ));
    }
}
