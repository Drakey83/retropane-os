//! A UART's receives by DMA (R748, docs/hw/bluetooth.md): the channel
//! fills one buffer from the receive FIFO while the reader is away; a look
//! that finds its own buffer read out stops the channel, takes what it put
//! down and the FIFO's last bytes behind it, and hands it the other buffer.
//!
//! Rule 0. Until 2026-12-25 a look read the FIFO by the CPU: 32 to 64
//! bytes, then the line held by RTS until the next look, so whatever the
//! radio sends was bound to the reader's pace (the X51v's loopback: 258
//! pieces a second read all the time, 23 with a look every 16 ms). Windows
//! Mobile and Linux answer that with an interrupt every 32 bytes; ours has
//! none: the channel empties the FIFO by itself, up to [`TAKE`] bytes (22 ms
//! of the line at 921,600 baud) between two looks, and only then RTS holds
//! the radio, so nothing is ever lost.
//!
//! The channel moves whole bursts (the FIFO's 32-byte trigger); the bytes
//! short of one are read by the CPU with the channel stopped, so the two
//! never take from the FIFO at once and the order holds.

use rp_hal_api::{DmaTake, Port, RegisterBus};

use crate::PxaUart;

/// The most one transfer takes: the radio's six echoes, or 90 KB/s (all
/// Bluetooth 1.2 carries) at a look every 22 ms.
pub const TAKE: usize = 2048;

/// A receive buffer: a transfer and the FIFO's rest behind it, on cache
/// lines.
#[repr(C, align(32))]
pub struct Room(pub [u8; TAKE + 64]);

impl Room {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self([0; TAKE + 64])
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

/// The receives of one UART.
pub struct DmaRx<D: DmaTake> {
    dma: D,
    port: Port,
    room: [&'static mut Room; 2],
    /// The channel fills `room[at]`; the other is being read.
    at: u8,
    flying: bool,
    /// The bytes of the other room read, and there.
    pos: u16,
    len: u16,
    /// Bytes a stopped channel left in `room[at]`.
    behind: u16,
    held: bool,
    /// The most one take found (a full [`TAKE`]: the line was held).
    pub most: u16,
    /// Transfers the channel refused.
    pub faults: u32,
    /// Looks that came before the channel had loaded its transfer.
    pub early: u32,
}

impl<D: DmaTake> DmaRx<D> {
    /// The receives over `dma` from `port` (the UART's receive FIFO); the
    /// channel starts at the first look.
    pub const fn new(dma: D, port: Port, room: [&'static mut Room; 2]) -> Self {
        Self {
            dma,
            port,
            room,
            at: 0,
            flying: false,
            pos: 0,
            len: 0,
            behind: 0,
            held: false,
            most: 0,
            faults: 0,
            early: 0,
        }
    }

    /// The next byte, if one is here. A channel that refuses to start
    /// leaves the reading to the CPU, byte by byte.
    pub fn next<B: RegisterBus>(&mut self, uart: &mut PxaUart<B>) -> Option<u8> {
        if self.pos == self.len {
            // nothing moved and nothing short of a burst: left running
            if self.flying {
                let moved = self.dma.moved();
                self.early += u32::from(moved.is_none());
                if moved.unwrap_or(0) == 0 && !uart.waiting() {
                    return None;
                }
            }
            self.turn(uart);
            if !self.held {
                self.start();
            }
        }
        let b = (self.pos < self.len)
            .then(|| self.room[usize::from(self.at ^ 1)].0[usize::from(self.pos)])?;
        self.pos += 1;
        Some(b)
    }

    /// The channel stopped where it is; what it took is still read, in
    /// order, by [`Self::next`], which starts it again unless
    /// [`Self::hold`] says not to.
    pub fn stop(&mut self) {
        if self.flying {
            let room = &mut self.room[usize::from(self.at)].0[..TAKE];
            self.behind = self.dma.take(room).min(TAKE) as u16;
            self.flying = false;
        }
    }

    /// The channel stopped and kept so (`on`), the reading left to the CPU:
    /// before the memory it fills is frozen or the line lent; or let go on.
    pub fn hold(&mut self, on: bool) {
        self.held = on;
        if on {
            self.stop();
        }
    }

    /// Stopped, and whatever was taken forgotten: the line starts anew.
    pub fn clear(&mut self) {
        self.stop();
        (self.pos, self.len, self.behind) = (0, 0, 0);
    }

    /// What came since the last turn made the room to read.
    fn turn<B: RegisterBus>(&mut self, uart: &mut PxaUart<B>) {
        let room = &mut self.room[usize::from(self.at)].0;
        let mut n = if self.flying {
            self.dma.take(&mut room[..TAKE]).min(TAKE)
        } else {
            usize::from(core::mem::take(&mut self.behind))
        };
        self.flying = false;
        while n < room.len()
            && let Some(b) = uart.read_byte()
        {
            room[n] = b;
            n += 1;
        }
        if n > 0 {
            self.most = self.most.max(n as u16);
            (self.pos, self.len) = (0, n as u16);
            self.at ^= 1;
        }
    }

    fn start(&mut self) {
        let room = &mut self.room[usize::from(self.at)].0[..TAKE];
        self.flying = self.dma.arm_from_device(self.port, room);
        self.faults += u32::from(!self.flying);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use rp_hal_api::{DmaEngine, Width};
    use std::{boxed::Box, cell::RefCell, collections::VecDeque, rc::Rc, vec::Vec};

    const PORT: Port = Port {
        request: 4,
        addr: 0x4020_0000,
        width: Width::Byte,
    };

    /// The line, the FIFO and the channel: bytes cross to the FIFO while it
    /// holds fewer than 64, and a running channel moves whole bursts of 32.
    #[derive(Default)]
    struct Line {
        coming: VecDeque<u8>,
        fifo: VecDeque<u8>,
        /// The buffer (where, how long) and what the channel moved.
        armed: Option<(usize, usize, Vec<u8>)>,
        refuse: bool,
        /// Armed and not loaded yet: the position is the last transfer's.
        fresh: bool,
    }

    impl Line {
        fn pass(&mut self, mut bytes: usize) {
            self.fresh = false;
            loop {
                while bytes > 0 && self.fifo.len() < 64 && !self.coming.is_empty() {
                    let b = self.coming.pop_front().unwrap();
                    self.fifo.push_back(b);
                    bytes -= 1;
                    if self.fifo.len() == 32 && self.armed.is_some() {
                        break;
                    }
                }
                let Some((_, len, moved)) = self.armed.as_mut() else {
                    return;
                };
                if self.fifo.len() < 32 || moved.len() == *len {
                    return;
                }
                moved.extend(self.fifo.drain(..32));
            }
        }
    }

    #[derive(Clone, Default)]
    struct Chip(Rc<RefCell<Line>>);

    impl DmaEngine for Chip {
        fn arm_from_device(&mut self, port: Port, buf: &mut [u8]) -> bool {
            assert_eq!(port, PORT);
            assert_eq!((buf.as_ptr() as usize | buf.len()) & 31, 0, "whole lines");
            let mut l = self.0.borrow_mut();
            assert!(l.armed.is_none());
            if !l.refuse {
                l.fresh = true;
                l.armed = Some((buf.as_ptr() as usize, buf.len(), Vec::new()));
            }
            !l.refuse
        }
        fn arm_to_device(&mut self, _: Port, _: &[u8]) -> bool {
            false
        }
        fn ready_to_device(&mut self, _: Port, _: &[u8]) -> bool {
            false
        }
        fn go(&mut self) {}
        fn done(&mut self) -> Option<bool> {
            None
        }
        fn abort(&mut self) {
            self.0.borrow_mut().armed = None;
        }
    }

    impl DmaTake for Chip {
        fn moved(&mut self) -> Option<usize> {
            let l = self.0.borrow();
            (!l.fresh).then(|| l.armed.as_ref().map_or(0, |a| a.2.len()))
        }
        fn take(&mut self, buf: &mut [u8]) -> usize {
            let Some((at, len, moved)) = self.0.borrow_mut().armed.take() else {
                return 0;
            };
            assert_eq!(
                (at, len),
                (buf.as_ptr() as usize, buf.len()),
                "its own buffer"
            );
            buf[..moved.len()].copy_from_slice(&moved);
            moved.len()
        }
    }

    impl RegisterBus for Chip {
        fn read32(&mut self, at: usize) -> u32 {
            let mut l = self.0.borrow_mut();
            match at {
                0x14 => u32::from(!l.fifo.is_empty()),
                0x00 => u32::from(l.fifo.pop_front().expect("read with nothing there")),
                _ => 0,
            }
        }
        fn write32(&mut self, _: usize, _: u32) {}
    }

    fn rx(c: &Chip) -> DmaRx<Chip> {
        let room = [(); 2].map(|()| Box::leak(Box::new(Room::new())));
        DmaRx::new(c.clone(), PORT, room)
    }

    /// Whatever comes between two looks is read in order, none lost or
    /// twice, for any pace.
    #[test]
    fn every_byte_in_order_at_any_pace() {
        for pace in [1usize, 7, 31, 32, 33, 100, 344, 1000, 2048, 2100, 3000] {
            let c = Chip::default();
            let sent: Vec<u8> = (0..9000u32).map(|i| (i * 7 + i / 251) as u8).collect();
            c.0.borrow_mut().coming.extend(&sent);
            let (mut r, mut u) = (rx(&c), PxaUart::new(c.clone()));
            let mut got = Vec::new();
            for _ in 0..20_000 {
                // some looks stop part way, as the framer's do at a packet's end
                for _ in 0..500 {
                    match r.next(&mut u) {
                        Some(b) => got.push(b),
                        None => break,
                    }
                }
                c.0.borrow_mut().pass(pace);
                if got.len() == sent.len() {
                    break;
                }
            }
            assert!(got == sent, "pace {pace}: {} bytes", got.len());
        }
    }

    /// The point of it: a look every 16 ms finds a buffer's worth, where
    /// the CPU's found the FIFO's.
    #[test]
    fn a_late_look_finds_what_came_not_a_fifo() {
        let c = Chip::default();
        c.0.borrow_mut().coming.extend([5u8; 4000]);
        let (mut r, mut u) = (rx(&c), PxaUart::new(c.clone()));
        assert_eq!(r.next(&mut u), None);
        c.0.borrow_mut().pass(1475);
        let mut n = 0;
        while r.next(&mut u).is_some() {
            n += 1;
        }
        assert_eq!(n, 1475);
    }

    /// night-radios-rp-radios-4: looks right behind the start, before the
    /// channel has loaded its transfer, find nothing (they found 2,048
    /// bytes of the last one's).
    #[test]
    fn a_look_before_the_channel_has_started_finds_nothing() {
        let c = Chip::default();
        let (mut r, mut u) = (rx(&c), PxaUart::new(c.clone()));
        for _ in 0..3 {
            assert_eq!(r.next(&mut u), None);
        }
        assert_eq!((r.early, r.most), (2, 0));
        c.0.borrow_mut().coming.extend([1, 2, 3]);
        c.0.borrow_mut().pass(3);
        assert_eq!(
            [(); 4].map(|()| r.next(&mut u)),
            [Some(1), Some(2), Some(3), None]
        );
    }

    #[test]
    fn a_channel_that_refuses_leaves_the_cpu_reading() {
        let c = Chip::default();
        c.0.borrow_mut().refuse = true;
        c.0.borrow_mut().coming.extend(0..200u8);
        let (mut r, mut u) = (rx(&c), PxaUart::new(c.clone()));
        let mut got = Vec::new();
        for _ in 0..20 {
            c.0.borrow_mut().pass(64);
            while let Some(b) = r.next(&mut u) {
                got.push(b);
            }
        }
        assert_eq!(got, (0..200u8).collect::<Vec<_>>());
        assert!(r.faults > 0);
    }

    /// Stopped with one room half read and more in the other: every byte
    /// still comes, in order; held, the channel stays off and the CPU reads
    /// on (the OS's memory frozen under a game); let go, it takes over.
    #[test]
    fn a_hold_keeps_every_byte_in_order_and_the_channel_off() {
        let c = Chip::default();
        let sent: Vec<u8> = (0..700u32).map(|i| (i * 3) as u8).collect();
        c.0.borrow_mut().coming.extend(&sent);
        let (mut r, mut u) = (rx(&c), PxaUart::new(c.clone()));
        assert_eq!(r.next(&mut u), None);
        c.0.borrow_mut().pass(200);
        let mut got: Vec<u8> = (0..50).filter_map(|_| r.next(&mut u)).collect();
        c.0.borrow_mut().pass(150);
        r.hold(true);
        assert!(c.0.borrow().armed.is_none());
        for _ in 0..4 {
            got.extend(core::iter::from_fn(|| r.next(&mut u)));
            assert!(c.0.borrow().armed.is_none(), "off while held");
            c.0.borrow_mut().pass(40);
        }
        r.hold(false);
        for _ in 0..20 {
            got.extend(core::iter::from_fn(|| r.next(&mut u)));
            c.0.borrow_mut().pass(100);
        }
        assert!(got == sent, "{} of {}", got.len(), sent.len());
        assert!(c.0.borrow().armed.is_some());
    }

    #[test]
    fn a_line_started_anew_forgets_the_old_bytes() {
        let c = Chip::default();
        c.0.borrow_mut().coming.extend([9u8; 100]);
        let (mut r, mut u) = (rx(&c), PxaUart::new(c.clone()));
        assert_eq!(r.next(&mut u), None);
        c.0.borrow_mut().pass(96);
        r.clear();
        c.0.borrow_mut().fifo.clear();
        assert_eq!(r.next(&mut u), None);
    }
}
