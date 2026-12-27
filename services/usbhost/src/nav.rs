//! A controller moving through the shell: its D-pad or left stick as the
//! D-pad (once, then repeating while held), A as Enter, B as Back, Start,
//! and its home button for the program switcher; as a Bluetooth controller
//! does (`rp-bt-x51v`), from the standard controls the database gives.

use rp_devdb::{Gamepad, Target};
use rp_hid::keymap::Action;

/// A held direction's first repeat, then the time between, ms.
const FIRST: u32 = 400;
const EVERY: u32 = 150;
/// The stick's travel that counts: half its range.
const FAR: i32 = 16_384;

const PRESSES: [(Target, Action); 4] = [
    (Target::A, Action::Enter),
    (Target::B, Action::Back),
    (Target::Start, Action::Start),
    (Target::Guide, Action::SwitchApps),
];

/// One controller's buttons and direction held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Nav {
    held: u32,
    dir: Option<(Action, u32)>,
}

impl Nav {
    /// A report, as the standard controls.
    pub fn report(&mut self, g: &Gamepad, ms: u32, out: &mut dyn FnMut(Action)) {
        let (x, y) = (i32::from(g.axes[0]), i32::from(g.axes[1]));
        let pad = [
            (Target::DpUp, Action::Up),
            (Target::DpDown, Action::Down),
            (Target::DpLeft, Action::Left),
            (Target::DpRight, Action::Right),
        ];
        let stick = || {
            if x.abs().max(y.abs()) < FAR {
                None
            } else if x.abs() > y.abs() {
                Some(if x < 0 { Action::Left } else { Action::Right })
            } else {
                Some(if y < 0 { Action::Up } else { Action::Down })
            }
        };
        let dir = pad
            .iter()
            .find(|(t, _)| g.held(*t))
            .map(|p| p.1)
            .or_else(stick);
        if dir != self.dir.map(|d| d.0) {
            self.dir = dir.map(|a| (a, ms.wrapping_add(FIRST)));
            if let Some(a) = dir {
                out(a);
            }
        }
        let pressed = g.buttons & !self.held;
        for (t, a) in PRESSES {
            if pressed & 1 << t as u32 != 0 {
                out(a);
            }
        }
        self.held = g.buttons;
    }

    /// Time passing: a held direction again.
    pub fn tick(&mut self, ms: u32, out: &mut dyn FnMut(Action)) {
        if let Some((a, at)) = self.dir
            && ms.wrapping_sub(at) as i32 >= 0
        {
            out(a);
            self.dir = Some((a, ms.wrapping_add(EVERY)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn a_direction_repeats_while_held_and_a_button_is_said_once() {
        let mut n = Nav::default();
        let mut got = Vec::new();
        let mut g = Gamepad {
            buttons: 1 << Target::DpDown as u32 | 1 << Target::A as u32,
            ..Gamepad::default()
        };
        n.report(&g, 0, &mut |a| got.push(a));
        n.report(&g, 10, &mut |a| got.push(a));
        for ms in 11..710 {
            n.tick(ms, &mut |a| got.push(a));
        }
        let down = Action::Down;
        assert_eq!(got, [down, Action::Enter, down, down, down]);
        got.clear();
        g.buttons = 0;
        g.axes[0] = -20_000;
        n.report(&g, 710, &mut |a| got.push(a));
        g.axes[0] = 9_000;
        n.report(&g, 720, &mut |a| got.push(a));
        n.tick(5_000, &mut |a| got.push(a));
        assert_eq!(got, [Action::Left]);
    }
}
