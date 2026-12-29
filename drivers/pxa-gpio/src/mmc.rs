//! The SD slot's six lines, for whoever switches the slot's power (R1188).
//!
//! A card without power is still fed through any line the processor holds
//! high (its input protection), so before the slot's power goes off every
//! line is a plain output driven low, as Dell's `pxa27x_sdhc.dll` does
//! (docs/hw/sd.md "The slot's power and its lines"). Dell hands the lines
//! back to the controller before the power is on again; here they come
//! after it, so nothing drives a card that has no power, either way.

use rp_hal_api::RegisterBus;

use crate::Gpio;

/// Each line and its function while the controller has it: the clock, data
/// 0 to 3 and the command (Dell's code, and as Windows Mobile left them:
/// docs/hw/probe-2026-10-11.md).
pub const LINES: [(u8, u8); 6] = [(32, 2), (92, 1), (109, 1), (110, 1), (111, 1), (112, 1)];

/// Every line low, for the slot's power to go off next. Call with the
/// controller idle: no card answers from here on.
pub fn quiet<B: RegisterBus>(g: &mut Gpio<B>) {
    for (pin, _) in LINES {
        g.make_output(pin, false);
    }
    for (pin, _) in LINES {
        g.set_function(pin, 0);
    }
}

/// The lines the controller's again, once the slot's power is on and steady.
pub fn live<B: RegisterBus>(g: &mut Gpio<B>) {
    for (pin, function) in LINES {
        g.set_function(pin, function);
    }
}

/// Whether every line is the controller's, as [`live`] leaves it.
pub fn is_live<B: RegisterBus>(g: &mut Gpio<B>) -> bool {
    LINES
        .iter()
        .all(|&(pin, function)| g.is_output(pin) && g.function(pin) == function)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;

    /// The pins as Windows Mobile left them (probe 2026-10-11).
    const LEFT: [(usize, u32); 7] = [
        (0x10, 0xFCEF_ABFF),
        (0x14, 0x1207_FFFF),
        (0x10C, 0x007F_E7C0),
        (0x5C, 0x6990_000A),
        (0x68, 0x0150_0002),
        (0x6C, 0x5409_953C),
        (0x70, 0x0000_1401),
    ];

    #[test]
    fn low_first_then_plain_and_back_as_windows_mobile_left_them() {
        let mut bus = MockBus::new();
        for (at, v) in LEFT {
            bus.preset(at, v);
        }
        let mut g = Gpio::new(bus);
        assert!(is_live(&mut g));
        quiet(&mut g);
        assert!(!is_live(&mut g));
        for (pin, _) in LINES {
            assert_eq!((g.is_output(pin), g.function(pin)), (true, 0), "{pin}");
        }
        live(&mut g);
        assert!(is_live(&mut g));
        let bus = g.into_inner();
        for (at, v) in LEFT {
            assert_eq!(bus.value(at), v, "{at:#x}: no neighbour touched");
        }
        // every line's level is low (GPCR) before any function changes
        let w = bus.writes();
        let clears: Vec<_> = w
            .iter()
            .filter(|(at, _)| matches!(at, 0x28 | 0x2C | 0x124))
            .collect();
        let low = |at| clears.iter().filter(|w| w.0 == at).fold(0, |m, w| m | w.1);
        assert_eq!((low(0x28), low(0x2C), low(0x124)), (1, 1 << 28, 0x1_E000));
        let last_clear = w.iter().rposition(|w| w.0 == 0x124);
        let first_function = w.iter().position(|w| (0x54..=0x70).contains(&w.0));
        assert!(last_clear < first_function);
        assert!(!w.iter().any(|w| matches!(w.0, 0x18 | 0x1C | 0x20 | 0x118)));
    }
}
