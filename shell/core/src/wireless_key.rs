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
//! Ours keeps the key's job and its two presses (the owner's rule: keys
//! behave as in Windows Mobile), from any screen, and shows them on a glass
//! card over whatever is up (R724, the owner, kit os-0021: "there is still
//! no pop menu that tells you what pressing the bt/wifi button does while
//! you are pressing this"): what a second press would do, each radio's state
//! as it changes, and the 5 seconds running out as a bar. Dell's was a
//! plain dialog of words; ours also takes a tap or the D-pad on either
//! radio to switch that one alone (Windows Mobile's Wireless Manager's
//! job, there two screens away). Iterate: Dell's "on"
//! turned on every radio, whatever was on before; ours turns back on the
//! radios that were on when the button turned them off (both, when it
//! never did), so a Bluetooth-only user doesn't find Wi-Fi powered (and
//! its battery cost) after an off and on.

use rp_app::radio::{Ask, BtNow, WifiNow};
use rp_draw::{Cmd, Frame, Rect};

use super::{Action, DIM, FOCUS, Input, Key, ON_TEXT, Shell, TEXT, W};

/// The card: where the recorder's and the reminders' banners show, under
/// the title bar, over any screen.
pub const CARD: Rect = Rect::new(8, 40, W - 16, 124);

/// How long the card stays after its last change (a switch, a radio's new
/// state).
pub(crate) const SHOWN_MS: u32 = 3_000;

/// The card's radio key `i` (0 Wi-Fi, 1 Bluetooth).
#[must_use]
pub const fn radio_key(i: u8) -> Rect {
    let kw = (W - 48) / 2;
    Rect::new(16 + i as u16 * (kw + 16), CARD.y + CARD.h - 8 - 40, kw, 40)
}

/// The 5 seconds' bar along the card's top edge.
pub const BAR: Rect = Rect::new(CARD.x + 12, CARD.y + 6, CARD.w - 24, 3);

/// The card's state: up until `until`; the D-pad's radio, once the D-pad
/// has moved on it; the radio key under the pen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Card {
    pub until: Option<u32>,
    pub focus: Option<u8>,
    pub press: Option<Option<u8>>,
    /// The radio service has said something since the card came up (shown
    /// on it in place of the notice under the soft keys).
    pub said: bool,
}

/// What a second press would do, in words.
const fn second_press(p: Press) -> &'static [u8] {
    match p {
        Press::Switch {
            on: false,
            wifi: true,
            bt: true,
        } => b"Press again: Wi-Fi and Bluetooth off",
        Press::Switch {
            on: false,
            wifi: true,
            ..
        } => b"Press again: Wi-Fi off",
        Press::Switch { on: false, .. } => b"Press again: Bluetooth off",
        Press::Switch {
            on: true,
            wifi: true,
            bt: true,
        } => b"Press again: Wi-Fi and Bluetooth on",
        Press::Switch {
            on: true,
            wifi: true,
            ..
        } => b"Press again: Wi-Fi on",
        Press::Switch { on: true, .. } => b"Press again: Bluetooth on",
        Press::Asks { .. } => b"",
    }
}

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
    /// The radios on now (Wi-Fi, Bluetooth).
    fn radios_on(&self) -> (bool, bool) {
        (
            !matches!(self.radios.wifi, WifiNow::Off),
            !matches!(self.radios.bt, BtNow::Off),
        )
    }

    /// The Wireless button pressed.
    pub(crate) fn wireless_button(&mut self) -> Action {
        let on = self.radios_on();
        match press(self.now, self.wl_first.take(), on, self.wl_back) {
            Press::Asks { .. } => {
                self.wl_first = Some(self.now);
                self.wl_show(AGAIN_MS);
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
                self.wl_show(SHOWN_MS);
            }
        }
        Action::Redraw
    }

    /// The card up (or kept up) for `ms` more.
    fn wl_show(&mut self, ms: u32) {
        let until = self.now.wrapping_add(ms);
        self.wl_card.until = Some(match self.wl_card.until {
            Some(u) if u.wrapping_sub(until) < 1 << 31 => u,
            _ => until,
        });
        self.dirty(CARD);
    }

    /// Whether the card is up.
    pub(crate) const fn wl_card_up(&self) -> bool {
        self.wl_card.until.is_some()
    }

    /// The card's clock: its bar while a second press is awaited, gone at
    /// its end. Whether a frame is owed.
    pub(crate) fn wl_tick(&mut self, now: u32) -> bool {
        let Some(until) = self.wl_card.until else {
            return false;
        };
        if now.wrapping_sub(until) < 1 << 31 {
            self.wl_card = Card::default();
            self.wl_first = None;
            self.dirty(CARD);
            return true;
        }
        if self.wl_waiting(now) {
            self.dirty(BAR);
            return true;
        }
        false
    }

    /// A second press is awaited at `now`.
    fn wl_waiting(&self, now: u32) -> bool {
        self.wl_first
            .is_some_and(|t| now.wrapping_sub(t) <= AGAIN_MS)
    }

    /// The radio service's words while the card is up: on the card.
    pub(crate) fn wl_said(&mut self) {
        self.wl_card.said = true;
        self.wl_show(SHOWN_MS);
    }

    /// The radios changed while the card is up: drawn again, kept up.
    pub(crate) fn wl_radios_changed(&mut self) {
        if self.wl_card_up() {
            self.wl_show(SHOWN_MS);
        }
    }

    /// One radio switched from the card (its key tapped, or Action on it).
    fn wl_toggle(&mut self, i: u8) -> Action {
        let on = self.radios_on();
        if i == 0 {
            self.queue_radio(Ask::WifiPower(!on.0));
        } else {
            self.queue_radio(Ask::Power(!on.1));
        }
        self.wl_first = None;
        let focus = self.wl_card.focus;
        self.wl_card = Card {
            focus,
            ..Card::default()
        };
        self.wl_show(SHOWN_MS);
        Action::Redraw
    }

    /// The card's touches and keys, before what lies under it. `None`: not
    /// the card's (a touch off it closes it and goes on to what is under).
    pub(crate) fn wl_card_input(&mut self, e: Input) -> Option<Action> {
        self.wl_card.until?;
        let key = |x, y| (0..2).find(|&i| radio_key(i).contains_point(x, y));
        match e {
            Input::PenDown { x, y } if CARD.contains_point(x, y) => {
                self.wl_card.press = Some(key(x, y));
                if key(x, y).is_some() {
                    self.dirty(CARD);
                }
                Some(Action::Redraw)
            }
            Input::PenDown { .. } => {
                self.wl_card = Card::default();
                self.wl_first = None;
                self.dirty(CARD);
                None
            }
            Input::PenMove { .. } if self.wl_card.press.is_some() => Some(Action::Nothing),
            Input::PenUp { x, y } if self.wl_card.press.is_some() => {
                self.dirty(CARD);
                match (self.wl_card.press.take(), key(x, y)) {
                    (Some(Some(a)), Some(b)) if a == b => Some(self.wl_toggle(a)),
                    _ => Some(Action::Redraw),
                }
            }
            Input::Key(Key::Left | Key::Right) => {
                self.wl_card.focus = Some(u8::from(e == Input::Key(Key::Right)));
                self.wl_show(0);
                Some(Action::Redraw)
            }
            Input::Key(Key::Enter) => match self.wl_card.focus {
                Some(i) => Some(self.wl_toggle(i)),
                None => {
                    self.wl_card.focus = Some(0);
                    self.wl_show(0);
                    Some(Action::Redraw)
                }
            },
            _ => None,
        }
    }

    /// The card, over whatever is up.
    pub(crate) fn wl_card_scene(&self, f: &mut Frame) {
        if !self.wl_card_up() {
            return;
        }
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        f.push(Cmd::Fill {
            r: CARD,
            color: super::APP_TITLE_LEFT,
        });
        super::panel::draw(f, CARD, self.glass, self.light());
        let on = self.radios_on();
        let x = CARD.x + 16;
        f.text(x, CARD.y + 30, label, FOCUS, b"WIRELESS BUTTON");
        // What a second press does, while one is awaited, and the time
        // left; else what the radios are doing.
        let waiting = self.wl_waiting(self.now);
        let words: &[u8] = if waiting {
            second_press(press(self.now, Some(self.now), on, self.wl_back))
        } else if self.wl_card.said {
            self.radio_said()
        } else {
            match (&self.radios.wifi, &self.radios.bt) {
                (WifiNow::Joined { name, len, .. }, _) if !on.1 => {
                    &name[..usize::from(*len).min(name.len())]
                }
                (_, BtNow::Connected { name, len }) if !on.0 => {
                    &name[..usize::from(*len).min(name.len())]
                }
                _ => match on {
                    (false, false) => b"Wireless off",
                    (true, true) => b"Wi-Fi and Bluetooth on",
                    (true, false) => b"Wi-Fi on, Bluetooth off",
                    (false, true) => b"Bluetooth on, Wi-Fi off",
                },
            }
        };
        f.text(x, CARD.y + 58, ui, TEXT, words);
        if let Some(t) = self.wl_first.filter(|_| waiting) {
            let left = AGAIN_MS.saturating_sub(self.now.wrapping_sub(t));
            let w = (u32::from(BAR.w) * left / AGAIN_MS) as u16;
            f.push(Cmd::Fill {
                r: Rect::new(BAR.x, BAR.y, w, BAR.h),
                color: FOCUS,
            });
        }
        let look = self.program_look();
        for i in 0..2u8 {
            let r = radio_key(i);
            let lit = if i == 0 { on.0 } else { on.1 };
            let pressed = self.wl_card.press == Some(Some(i));
            f.push(Cmd::Panel {
                r,
                art: if lit != pressed { look.on } else { look.key },
                cut: 0,
            });
            if self.wl_card.focus == Some(i) {
                f.push(Cmd::Outline { r, color: FOCUS });
            }
            let name: &[u8] = if i == 0 { b"WI-FI" } else { b"BLUETOOTH" };
            f.text(r.x + 14, r.y + r.h / 2 + 5, label, TEXT, name);
            // on or off on the key (its name and the state fit its width);
            // what it is joined or connected to is the line above's
            let state: &[u8] = if lit { b"ON" } else { b"OFF" };
            let w = label.width(state);
            f.text(
                r.x + r.w - 14 - w,
                r.y + r.h / 2 + 5,
                label,
                if lit { ON_TEXT } else { DIM },
                state,
            );
        }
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
