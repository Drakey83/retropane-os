//! The notification light (docs/hw/battery.md "The low-battery light"): a
//! small pattern engine in the CPLD, so a blink costs the processor nothing.
//!
//! **Rule 0.** Dell keeps a 28-byte request for each of eight askers and a
//! state machine to pick the winner. Two askers have a pattern on the X51v;
//! ours is the winner itself, written only when it changes and never with a
//! wait, in Dell's order (power, latch open, pattern, latch).

use super::{Cpld, Shadow, reg};
use rp_hal_api::RegisterBus16;

/// The light's power (`0x1A` bit 3).
const POWER: u16 = 0x0008;
/// The pattern's four bits (`0x10` bits 8-11).
const PATTERN: u16 = 0x0F00;
/// The pattern's latch (`0x10` bit 15).
const LATCH: u16 = 0x8000;

/// What the notification light shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Light {
    /// Dark.
    #[default]
    Off,
    /// The battery low.
    BatteryLow,
    /// Something to look at: an alarm.
    Notice,
}

impl Light {
    /// The winner: a notice over a low battery (Dell's code 9).
    #[must_use]
    pub const fn of(notice: bool, battery_low: bool) -> Self {
        match (notice, battery_low) {
            (true, _) => Self::Notice,
            (_, true) => Self::BatteryLow,
            _ => Self::Off,
        }
    }

    const fn pattern(self) -> u16 {
        match self {
            Self::Off => 0,
            Self::BatteryLow => 0x0500,
            Self::Notice => 0x0400,
        }
    }
}

impl<B: RegisterBus16, S: Shadow> Cpld<B, S> {
    /// Shows `light`.
    pub fn set_light(&mut self, light: Light) {
        let p = light.pattern();
        if p != 0 {
            self.set(reg::PWR1A, POWER);
        } else {
            self.clear(reg::PWR1A, POWER);
        }
        self.clear(reg::PWR10, LATCH);
        self.clear(reg::PWR10, PATTERN & !p);
        if p != 0 {
            self.set(reg::PWR10, p);
            self.set(reg::PWR10, LATCH);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Own, REGS};
    use rp_hal_mock::MockBus;

    #[test]
    fn a_notice_wins_over_a_low_battery() {
        assert_eq!(Light::of(true, true), Light::Notice);
        assert_eq!(Light::of(true, false), Light::Notice);
        assert_eq!(Light::of(false, true), Light::BatteryLow);
        assert_eq!(Light::of(false, false), Light::Off);
    }

    /// The other jobs of both registers (the radio light, the CF slot, the
    /// backup cell's charger) are never touched, at any step.
    #[test]
    fn each_pattern_is_latched_in_order_and_leaves_the_neighbours() {
        let mut shadow = Own([0; REGS]);
        shadow.put(reg::PWR10, 0x5050);
        shadow.put(reg::PWR1A, 0x0006);
        let mut c = Cpld::new(MockBus::new(), shadow);
        c.set_light(Light::BatteryLow);
        c.set_light(Light::Notice);
        c.set_light(Light::Off);
        let bus = c.into_inner();
        assert_eq!(
            bus.writes(),
            [
                (reg::PWR1A, 0x000E),
                (reg::PWR10, 0x5050),
                (reg::PWR10, 0x5050),
                (reg::PWR10, 0x5550),
                (reg::PWR10, 0xD550),
                (reg::PWR1A, 0x000E),
                (reg::PWR10, 0x5550),
                (reg::PWR10, 0x5450),
                (reg::PWR10, 0x5450),
                (reg::PWR10, 0xD450),
                (reg::PWR1A, 0x0006),
                (reg::PWR10, 0x5450),
                (reg::PWR10, 0x5050),
            ]
        );
    }
}
