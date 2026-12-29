//! The STUART as an infrared port (docs/hw/serial.md "Infrared"): the slow
//! standard, light one way at a time.
//!
//! Rule 0. Dell's driver raises the CPU's speed for five seconds at every
//! transfer and takes an interrupt for the port's bytes. Here the two
//! 64-byte FIFOs are filled and emptied by whoever looks, which has to be
//! every 2.7 ms at 115,200 baud; the CPU sleeps between, at any clock.

use crate::{FCR_ON, IER_UUE, LCR_DLAB, LCR_WLS, LSR_DR, LSR_TDRQ, LSR_TEMT, divisor, reg};
use rp_hal_api::RegisterBus;

/// The infrared select register: which way, and the pulses' shape.
pub const ISR: usize = 0x20;
/// Pulses of 1.6 us (not 3/16 of a bit), and the light received as low: as
/// Dell sets it for this board's part.
const SHAPE: u32 = 0x14;
/// Light out; light in. Never both: the port would hear itself.
const OUT: u32 = 1;
const IN: u32 = 2;
/// Bytes that fit once the transmitter asks for more (half its FIFO).
const ROOM: u8 = 32;

/// The port.
#[derive(Debug)]
pub struct Sir<B> {
    bus: B,
    baud: u32,
    out: bool,
    /// Bytes that surely fit now.
    room: u8,
}

impl<B: RegisterBus> Sir<B> {
    /// The port listening at `baud`. Its clock is on, its pins are its own
    /// and the infrared part has power.
    pub fn new(bus: B, baud: u32) -> Self {
        let mut s = Self {
            bus,
            baud,
            out: false,
            room: 0,
        };
        s.start();
        s
    }

    fn start(&mut self) {
        let div = divisor(self.baud);
        self.bus.write32(reg::IER, 0);
        self.bus.write32(ISR, 0);
        self.bus.write32(reg::LCR, LCR_DLAB.mask());
        self.bus.write32(reg::THR, u32::from(div & 0xFF));
        self.bus.write32(reg::IER, u32::from(div >> 8));
        self.bus.write32(reg::LCR, LCR_WLS.insert(0, 0b11));
        self.listen();
    }

    /// Hears from now on; what came in while it sent is thrown away.
    pub fn listen(&mut self) {
        self.way(IN);
        self.out = false;
    }

    /// The way set with the unit off, its FIFOs emptied.
    fn way(&mut self, way: u32) {
        self.bus.write32(reg::IER, 0);
        self.bus.write32(ISR, SHAPE | way);
        self.bus.write32(reg::FCR, FCR_ON);
        self.bus.write32(reg::IER, IER_UUE.mask());
    }

    /// The speed as it is.
    #[must_use]
    pub const fn baud(&self) -> u32 {
        self.baud
    }

    /// Listens at another speed.
    pub fn set_baud(&mut self, baud: u32) {
        self.baud = baud;
        self.start();
    }

    /// Whether it is sending (from the first [`send`](Self:send) until
    /// [`listen`](Self:listen)).
    #[must_use]
    pub const fn sending(&self) -> bool {
        self.out
    }

    /// Whether a byte fits now.
    pub fn fits(&mut self) -> bool {
        if self.room == 0 && self.bus.read_field(reg::LSR, LSR_TDRQ) != 0 {
            self.room = ROOM;
        }
        self.room > 0
    }

    /// Sends a byte, [`fits`](Self:fits) having said yes.
    pub fn send(&mut self, b: u8) {
        if !self.out {
            self.way(OUT);
            self.out = true;
        }
        self.room = self.room.saturating_sub(1);
        self.bus.write32(reg::THR, u32::from(b));
    }

    /// Whether the last bit has left.
    pub fn drained(&mut self) -> bool {
        self.bus.read_field(reg::LSR, LSR_TEMT) != 0
    }

    /// A byte that came, if there is one.
    pub fn read(&mut self) -> Option<u8> {
        (self.bus.read_field(reg::LSR, LSR_DR) != 0)
            .then(|| (self.bus.read32(reg::THR) & 0xFF) as u8)
    }

    /// The port off: no light, its registers given back.
    pub fn off(mut self) -> B {
        self.bus.write32(reg::IER, 0);
        self.bus.write32(ISR, 0);
        self.bus
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;

    #[test]
    fn it_listens_first_and_turns_round_with_the_unit_off() {
        let mut bus = MockBus::new();
        bus.preset(reg::LSR, LSR_TDRQ.mask() | LSR_TEMT.mask());
        let mut s = Sir::new(bus, 9_600);
        assert!(!s.sending());
        assert!(s.fits());
        s.send(0xC0);
        s.send(0xC1);
        assert!(s.sending() && s.drained());
        s.listen();
        let on = |way: u32| {
            [
                (reg::IER, 0),
                (ISR, 0x14 | way),
                (reg::FCR, 0xC7),
                (reg::IER, 0x40),
            ]
        };
        let mut want = vec![
            (reg::IER, 0),
            (ISR, 0),
            (reg::LCR, 0x80),
            (reg::THR, 96),
            (reg::IER, 0),
            (reg::LCR, 0x03),
        ];
        want.extend(on(2));
        want.extend(on(1));
        want.extend([(reg::THR, 0xC0), (reg::THR, 0xC1)]);
        want.extend(on(2));
        want.extend([(reg::IER, 0), (ISR, 0)]);
        assert_eq!(s.off().writes(), want);
    }

    #[test]
    fn no_more_than_half_the_fifo_at_a_time() {
        let mut bus = MockBus::new();
        bus.script_reads(reg::LSR, &[LSR_TDRQ.mask(), 0]);
        let mut s = Sir::new(bus, 115_200);
        for _ in 0..32 {
            assert!(s.fits());
            s.send(0);
        }
        assert!(!s.fits());
    }
}
