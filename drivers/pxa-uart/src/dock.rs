//! The FFUART as the serial cradle's port, under `rp_cradle::Link`
//! (docs/hw/serial.md "The serial port").

use crate::{FCR_ON, LSR_TDRQ, LSR_TEMT, PxaUart, reg};
use rp_cradle::Line;
use rp_hal_api::RegisterBus;

/// Bytes that fit once the transmitter asks for more (half its FIFO).
const ROOM: u8 = 32;

/// The port.
#[derive(Debug)]
pub struct DockPort<B> {
    uart: PxaUart<B>,
    room: u8,
}

impl<B: RegisterBus> DockPort<B> {
    /// The port on `bus`: its clock on, its pins its own, joined to the
    /// connector.
    pub fn new(bus: B) -> Self {
        let mut p = Self {
            uart: PxaUart::new(bus),
            room: 0,
        };
        p.speed(rp_cradle::SPEEDS[0]);
        p
    }

    /// The registers given back.
    pub fn off(self) -> B {
        self.uart.into_inner()
    }
}

impl<B: RegisterBus> Line for DockPort<B> {
    fn read(&mut self) -> Option<u8> {
        self.uart.read_byte()
    }

    fn fits(&mut self) -> bool {
        if self.room == 0 && self.uart.bus.read_field(reg::LSR, LSR_TDRQ) != 0 {
            self.room = ROOM;
        }
        self.room > 0
    }

    fn send(&mut self, b: u8) {
        self.room = self.room.saturating_sub(1);
        self.uart.bus.write32(reg::THR, u32::from(b));
    }

    fn drained(&mut self) -> bool {
        self.uart.bus.read_field(reg::LSR, LSR_TEMT) != 0
    }

    fn has(&self, baud: u32) -> bool {
        rp_cradle::SPEEDS.contains(&baud)
    }

    fn speed(&mut self, baud: u32) {
        self.uart.init(baud);
        self.uart.bus.write32(reg::FCR, FCR_ON);
        // the cable's own wires hold either end back
        self.uart.flow(true);
        self.room = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;

    #[test]
    fn it_starts_at_the_speed_every_port_has_and_sends_half_a_fifo_a_look() {
        let mut bus = MockBus::new();
        bus.preset(reg::LSR, LSR_TDRQ.mask());
        let mut p = DockPort::new(bus);
        assert!(rp_cradle::SPEEDS.iter().all(|&b| p.has(b)));
        assert!(!p.has(9_600) && !p.drained());
        assert!(p.fits());
        for k in 0..ROOM {
            assert_eq!(p.room, ROOM - k);
            p.send(k);
        }
        p.uart.bus.preset(reg::LSR, 0);
        assert!(!p.fits(), "no more until it asks");
        let _ = p.off();
    }
}
