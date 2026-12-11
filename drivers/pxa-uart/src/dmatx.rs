//! A UART's sends by DMA (roadmap M7a/M7b, docs/hw/bluetooth.md): a packet
//! copied into one of two cache-line buffers and handed to the channel,
//! the next copied into the other and queued behind it, so a sender waits
//! only with both in flight. One code for the OS's Bluetooth port and
//! Game Mode's game, over any [`DmaEngine`] (the bare channel or the
//! game's, through the kernel).

use rp_hal_api::{DmaEngine, Port};

/// A buffer's bytes: a packet of the BTUART's longest (an HCI command is
/// 260, an ACL piece the radio's 339 plus five). Longer ones go by the CPU.
pub const ROOM: usize = 512;

/// The two send buffers, on cache lines (the DMA controller reads memory).
#[repr(C, align(32))]
pub struct Room(pub [[u8; ROOM]; 2]);

impl Room {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self([[0; ROOM]; 2])
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

/// Microseconds a send or a flush waits on the channel at most (a 512-byte
/// packet takes 5.6 ms at 921,600 baud; the radio holding CTS longer is a
/// fault).
pub const WAIT_US: u64 = 200_000;

/// The send pair over `D`.
pub struct DmaTx<D: DmaEngine> {
    dma: D,
    port: Port,
    room: &'static mut Room,
    /// The buffer the channel sends now.
    busy: Option<u8>,
    /// The buffer waiting behind it, and its length.
    queued: Option<(u8, u16)>,
    /// Packets sent by DMA.
    pub sent: u32,
    /// Channel faults (bus errors, stalls, a send it refused).
    pub faults: u32,
}

impl<D: DmaEngine> DmaTx<D> {
    /// The pair over `dma` into `port` (the UART's transmit FIFO).
    pub const fn new(dma: D, port: Port, room: &'static mut Room) -> Self {
        Self {
            dma,
            port,
            room,
            busy: None,
            queued: None,
            sent: 0,
            faults: 0,
        }
    }

    /// Whether a packet of `len` bytes goes by DMA.
    #[must_use]
    pub const fn fits(len: usize) -> bool {
        len > 0 && len <= ROOM
    }

    /// Nothing in flight or queued.
    #[must_use]
    pub const fn idle(&self) -> bool {
        self.busy.is_none() && self.queued.is_none()
    }

    /// The channel's finished send retired and the queued one started.
    /// False on a bus error (the queued one dropped).
    pub fn poll(&mut self) -> bool {
        if self.busy.is_some() {
            match self.dma.done() {
                None => return true,
                Some(ok) => {
                    self.busy = None;
                    if !ok {
                        self.faults += 1;
                        self.queued = None;
                        return false;
                    }
                }
            }
        }
        if let Some((i, n)) = self.queued.take() {
            self.start(i, usize::from(n));
        }
        true
    }

    fn start(&mut self, i: u8, n: usize) {
        if self
            .dma
            .arm_to_device(self.port, &self.room.0[usize::from(i)][..n])
        {
            self.busy = Some(i);
            self.sent += 1;
        } else {
            self.faults += 1;
        }
    }

    /// Every send finished, waiting at most [`WAIT_US`] by `us` (a clock
    /// in microseconds): before the CPU writes a byte itself, a speed
    /// change, or a reset. False if the channel stalled (stopped, its
    /// bytes counted lost).
    pub fn flush(&mut self, us: &mut dyn FnMut() -> u64) -> bool {
        let t0 = us();
        while !self.idle() {
            if !self.poll() {
                return false;
            }
            if us().wrapping_sub(t0) > WAIT_US {
                self.dma.abort();
                self.busy = None;
                self.queued = None;
                self.faults += 1;
                return false;
            }
        }
        true
    }

    /// `bytes` (at most [`ROOM`]) sent: started at once or queued behind
    /// the one in flight, waiting (at most [`WAIT_US`]) only with both
    /// buffers in use. False if it couldn't be.
    pub fn send(&mut self, bytes: &[u8], us: &mut dyn FnMut() -> u64) -> bool {
        if !Self::fits(bytes.len()) {
            return false;
        }
        let t0 = us();
        loop {
            if !self.poll() {
                return false;
            }
            if self.queued.is_none() {
                break;
            }
            if us().wrapping_sub(t0) > WAIT_US {
                return self.flush(us) && self.send_now(bytes);
            }
        }
        self.send_now(bytes)
    }

    fn send_now(&mut self, bytes: &[u8]) -> bool {
        let i = match self.busy {
            Some(b) => 1 - b,
            None => 0,
        };
        self.room.0[usize::from(i)][..bytes.len()].copy_from_slice(bytes);
        if self.busy.is_some() {
            self.queued = Some((i, bytes.len() as u16));
        } else {
            self.start(i, bytes.len());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use rp_hal_api::Width;
    use std::vec::Vec;

    const PORT: Port = Port {
        request: 5,
        addr: 0x4020_0000,
        width: Width::Byte,
    };

    /// An engine that finishes a transfer after `polls` polls (or fails).
    #[derive(Default)]
    struct Engine {
        armed: Option<(Vec<u8>, u32)>,
        polls: u32,
        fail: bool,
        refuse: bool,
        out: Vec<Vec<u8>>,
        aborted: u32,
    }

    impl DmaEngine for &mut Engine {
        fn arm_from_device(&mut self, _: Port, _: &mut [u8]) -> bool {
            false
        }
        fn arm_to_device(&mut self, port: Port, buf: &[u8]) -> bool {
            assert_eq!(port, PORT);
            if self.refuse || self.armed.is_some() {
                return false;
            }
            self.armed = Some((buf.to_vec(), self.polls));
            true
        }
        fn done(&mut self) -> Option<bool> {
            let (b, left) = self.armed.as_mut()?;
            if *left > 0 {
                *left -= 1;
                return None;
            }
            let b = core::mem::take(b);
            self.armed = None;
            if self.fail {
                return Some(false);
            }
            self.out.push(b);
            Some(true)
        }
        fn abort(&mut self) {
            self.armed = None;
            self.aborted += 1;
        }
    }

    fn room() -> &'static mut Room {
        std::boxed::Box::leak(std::boxed::Box::new(Room::new()))
    }

    #[test]
    fn packets_leave_in_order_the_second_queued_behind_the_first() {
        let mut e = Engine {
            polls: 3,
            ..Engine::default()
        };
        let mut t = DmaTx::new(&mut e, PORT, room());
        let mut clock = 0u64;
        let mut us = || {
            clock += 1;
            clock
        };
        assert!(t.send(b"one", &mut us));
        assert!(t.send(b"two!", &mut us));
        // both in flight: the third waits for the first to finish
        assert!(t.send(b"three", &mut us));
        assert!(t.flush(&mut us));
        assert!(t.idle());
        assert_eq!((t.sent, t.faults), (3, 0));
        let out: Vec<Vec<u8>> = core::mem::take(&mut e.out);
        assert_eq!(out, [b"one".to_vec(), b"two!".to_vec(), b"three".to_vec()]);
        // the buffers sit on cache lines
        let r = room();
        assert_eq!(r.0.as_ptr() as usize % 32, 0);
        assert_eq!(r.0[1].as_ptr() as usize % 32, 0);
    }

    #[test]
    fn a_fault_or_a_stall_is_counted_and_never_hangs() {
        // a bus error: the queued packet is dropped, the next starts afresh
        let mut e = Engine {
            polls: 1,
            fail: true,
            ..Engine::default()
        };
        let mut t = DmaTx::new(&mut e, PORT, room());
        let mut clock = 0u64;
        let mut us = || {
            clock += 1;
            clock
        };
        assert!(t.send(b"a", &mut us));
        assert!(t.send(b"b", &mut us));
        assert!(!t.flush(&mut us));
        assert!(t.idle());
        assert!(t.faults >= 1);
        // a stall: the flush gives up after its time and aborts
        let mut e = Engine {
            polls: u32::MAX,
            ..Engine::default()
        };
        let mut t = DmaTx::new(&mut e, PORT, room());
        let mut clock = 0u64;
        let mut us = || {
            clock += 1000;
            clock
        };
        assert!(t.send(b"a", &mut us));
        assert!(!t.flush(&mut us));
        assert!(t.idle());
        assert_eq!((t.faults, e.aborted), (1, 1));
        // a channel that refuses, sizes past the room or none
        let mut e = Engine {
            refuse: true,
            ..Engine::default()
        };
        let mut t = DmaTx::new(&mut e, PORT, room());
        let mut us = || 0;
        assert!(t.send(b"a", &mut us));
        assert_eq!(t.faults, 1);
        assert!(!t.send(&[0; ROOM + 1], &mut us));
        assert!(!t.send(&[], &mut us));
        assert!(t.send(&[0; ROOM], &mut us));
    }
}
