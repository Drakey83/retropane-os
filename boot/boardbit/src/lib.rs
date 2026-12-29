//! What `rp-boardbit` may change, and how it is put back.
//!
//! The CPLD's registers don't read back what was written (docs/hw/cpld.md),
//! so what is in them is the shared table's word alone. A wrong table would
//! clear a neighbour's bit with the first write: on 2026-10-16 clearing
//! `0x14` bit 3 and `0x1A` bit 1 hung the bus and ended at Dell's restore
//! screen. So nothing is written unless the table came from a program or
//! Windows Mobile and says both of those are on.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_drv_cpld::{Cpld, Shadow};
use rp_hal_api::RegisterBus16;

/// One change of a CPLD register: offset, the bits, what they become.
pub type Change = (usize, u16, u16);

/// The one thing a build does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing changed: the registers told.
    Look,
    /// The notification light's power.
    LightPower,
    /// The light's low-battery pattern (after [`Step::LightPower`] passed).
    LightLow,
    /// The light's alarm pattern (after [`Step::LightPower`] passed).
    LightNotice,
    /// The serial port joined to the dock connector.
    DockPort,
    /// The SD slot's power off.
    SdPower,
    /// The infrared part off (GPIO81, not the CPLD).
    Infrared,
}

const LIGHT_POWER: Change = (0x1A, 0x0008, 0x0008);
const UNLATCH: Change = (0x10, 0x8000, 0);
const LATCH: Change = (0x10, 0x8000, 0x8000);

impl Step {
    /// Every step, by the name a build gives (`RP_BOARDBIT`).
    pub const ALL: [(&'static str, Self); 7] = [
        ("look", Self::Look),
        ("light-power", Self::LightPower),
        ("light-low", Self::LightLow),
        ("light-notice", Self::LightNotice),
        ("dock-port", Self::DockPort),
        ("sd-power", Self::SdPower),
        ("infrared", Self::Infrared),
    ];

    /// The step called `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
    }

    /// Its changes to the CPLD, in Dell's order.
    #[must_use]
    pub const fn changes(self) -> &'static [Change] {
        match self {
            Self::Look | Self::Infrared => &[],
            Self::LightPower => &[LIGHT_POWER],
            Self::LightLow => &[LIGHT_POWER, UNLATCH, (0x10, 0x0F00, 0x0500), LATCH],
            Self::LightNotice => &[LIGHT_POWER, UNLATCH, (0x10, 0x0F00, 0x0400), LATCH],
            Self::DockPort => &[(0x14, 0x0004, 0x0004)],
            Self::SdPower => &[(0x16, 0x0001, 0)],
        }
    }

    /// What is about to happen and what to look at, in the words.
    #[must_use]
    pub const fn watch(self) -> &'static str {
        match self {
            Self::Look => "Nothing is changed. Nothing to watch.",
            Self::LightPower => {
                "The small notification light gets its\npower for 2 seconds.\nWATCH: the small lights"
            }
            Self::LightLow => {
                "The small notification light shows\n\"battery low\" for 2 seconds.\nWATCH: the small lights"
            }
            Self::LightNotice => {
                "The small notification light shows\n\"alarm\" for 2 seconds.\nWATCH: the small lights"
            }
            Self::DockPort => {
                "The dock connector's serial port goes on\nfor 2 seconds.\nWATCH: this screen"
            }
            Self::SdPower => {
                "A SPARE SD card only, left in: its\npower goes off for 2 seconds.\nWATCH: this screen"
            }
            Self::Infrared => "The infrared part goes off for 2\nseconds.\nWATCH: this screen",
        }
    }

    /// What to answer, one of these.
    #[must_use]
    pub const fn answers(self) -> &'static str {
        match self {
            Self::Look => "",
            Self::LightPower | Self::LightLow | Self::LightNotice => {
                "SAY ONE:\n 1 a light came on, steady\n 2 a light blinked (which color?)\n 3 no light changed"
            }
            _ => "SAY ONE:\n 1 the screen stayed the same\n 2 it went dark or changed",
        }
    }
}

/// Whether the two bits that must never be cleared are on in `c`'s table.
pub fn table_right<B: RegisterBus16, S: Shadow>(c: &Cpld<B, S>) -> bool {
    c.shadow(0x14) & 0x0008 != 0 && c.shadow(0x1A) & 0x0002 != 0
}

/// `(offset, bits, to)` written, no other bit touched; nothing where it is
/// so already.
pub fn put<B: RegisterBus16, S: Shadow>(c: &mut Cpld<B, S>, (at, bits, to): Change) {
    let now = c.shadow(at);
    if now & bits & !to != 0 {
        c.clear(at, bits & !to);
    }
    if !now & bits & to != 0 {
        c.set(at, bits & to);
    }
}

/// `step`'s changes undone in the other order, to what `found` had.
pub fn undo<B: RegisterBus16, S: Shadow>(
    c: &mut Cpld<B, S>,
    step: Step,
    found: impl Fn(usize) -> u16,
) {
    for &(at, bits, _) in step.changes().iter().rev() {
        put(c, (at, bits, found(at) & bits));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_drv_cpld::{Own, REGS};
    use rp_hal_mock::MockBus;

    /// The X51v's table at the hand-over (`rp-handover`, 2026-10-16).
    fn x51v() -> Own {
        let mut o = Own([0; REGS]);
        for (at, v) in [
            (0x02, 0x00FD),
            (0x10, 0x1000),
            (0x12, 0x000F),
            (0x14, 0x0008),
            (0x16, 0x0003),
            (0x18, 0x0004),
            (0x1A, 0x0006),
            (0x1C, 0x000C),
        ] {
            o.put(at, v);
        }
        o
    }

    /// Every write of every step, out and back: only its own bits differ
    /// from what was found, and the last leaves the register as found.
    #[test]
    fn no_step_touches_a_neighbour_and_each_is_put_back() {
        for (name, step) in Step::ALL {
            let mut c = Cpld::new(MockBus::new(), x51v());
            assert!(table_right(&c));
            for &ch in step.changes() {
                put(&mut c, ch);
            }
            undo(&mut c, step, |at| x51v().get(at));
            let bus = c.into_inner();
            for (at, v) in bus.writes() {
                let v = v as u16;
                let own = step
                    .changes()
                    .iter()
                    .filter(|(a, ..)| *a == at)
                    .fold(0, |m, (_, bits, _)| m | bits);
                let was = x51v().get(at);
                assert_eq!((v ^ was) & !own, 0, "{name}: {at:#x} = {v:#x}");
            }
            for &(at, ..) in step.changes() {
                let last = bus.writes().into_iter().rfind(|(a, _)| *a == at);
                assert_eq!(last.map(|w| w.1), Some(x51v().get(at).into()), "{name}");
            }
            assert_eq!(bus.writes().is_empty(), step.changes().is_empty());
        }
    }

    #[test]
    fn the_writes_are_dells() {
        let writes = |step: Step| {
            let mut c = Cpld::new(MockBus::new(), x51v());
            step.changes().iter().for_each(|&ch| put(&mut c, ch));
            undo(&mut c, step, |at| x51v().get(at));
            c.into_inner().writes().to_vec()
        };
        assert_eq!(writes(Step::LightPower), [(0x1A, 0x000E), (0x1A, 0x0006)]);
        assert_eq!(writes(Step::DockPort), [(0x14, 0x000C), (0x14, 0x0008)]);
        assert_eq!(writes(Step::SdPower), [(0x16, 0x0002), (0x16, 0x0003)]);
        assert_eq!(
            writes(Step::LightLow),
            [
                (0x1A, 0x000E),
                (0x10, 0x1500),
                (0x10, 0x9500),
                (0x10, 0x1500),
                (0x10, 0x1000),
                (0x1A, 0x0006),
            ]
        );
    }

    #[test]
    fn an_empty_table_is_refused() {
        assert!(!table_right(&Cpld::new(MockBus::new(), Own([0; REGS]))));
    }
}
