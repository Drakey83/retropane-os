//! A UART's sends by DMA (roadmap M7a/M7b, docs/hw/bluetooth.md): a packet
//! copied into one of [`SLOTS`] cache-line buffers and handed to the
//! channel, the next ones queued behind it in order, so a sender waits only
//! with every buffer in flight (and one that must never wait asks
//! [`DmaTx::free`] first). One code for the OS's Bluetooth port and
//! Game Mode's game, over any [`DmaEngine`] (the bare channel or the
//! game's, through the kernel).

use rp_hal_api::{DmaEngine, Port};

/// A buffer's bytes: a packet of the BTUART's longest (an HCI command is
/// 260, an ACL piece the radio's 339 plus five: 344), rounded up to whole
/// cache lines (11). Longer ones go by the CPU. (512 until R731: six of
/// those were 1 KB more of the OS's zeroed RAM for bytes never sent.)
pub const ROOM: usize = 352;

/// The send buffers, on cache lines (the DMA controller reads memory).
///
/// Six (R731): the radio holds six ACL pieces, so a burst of them (a sound
/// packet is two; a game's slow frame brings several) all leave by DMA
/// without the CPU waiting. With two, the third piece of a burst spun the
/// CPU until the first had left (5.6 ms a piece at 921,600 baud): kit
/// os-0020's Half-Life spent 40% of its time in the headset's pump, 15.4
/// fps against 24.0 on the speaker.
#[repr(C, align(32))]
pub struct Room(pub [[u8; ROOM]; SLOTS]);

/// The buffers: the radio's six ACL pieces.
pub const SLOTS: usize = 6;

impl Room {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self([[0; ROOM]; SLOTS])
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

/// The sends over `D`: one buffer in flight, the rest queued behind it in
/// order.
pub struct DmaTx<D: DmaEngine> {
    dma: D,
    port: Port,
    room: &'static mut Room,
    /// The buffer the channel sends now.
    busy: Option<u8>,
    /// The buffers waiting behind it, oldest first: where the first is and
    /// how many, each one's length.
    first: u8,
    waiting: u8,
    len: [u16; SLOTS],
    /// Packets sent by DMA.
    pub sent: u32,
    /// Channel faults (bus errors, stalls, a send it refused).
    pub faults: u32,
}

impl<D: DmaEngine> DmaTx<D> {
    /// The sends over `dma` into `port` (the UART's transmit FIFO).
    pub const fn new(dma: D, port: Port, room: &'static mut Room) -> Self {
        Self {
            dma,
            port,
            room,
            busy: None,
            first: 0,
            waiting: 0,
            len: [0; SLOTS],
            sent: 0,
            faults: 0,
        }
    }

    /// Whether a packet of `len` bytes goes by DMA.
    #[must_use]
    pub const fn fits(len: usize) -> bool {
        len > 0 && len <= ROOM
    }

    /// Sends queued behind the one on the wire: each starts only when
    /// [`Self::poll`] finds the one before it ended.
    #[must_use]
    pub const fn queued(&self) -> u8 {
        self.waiting
    }

    /// Nothing in flight or queued.
    #[must_use]
    pub const fn idle(&self) -> bool {
        self.busy.is_none() && self.waiting == 0
    }

    /// Buffers free now (after [`Self::poll`]): sends that won't wait.
    #[must_use]
    pub const fn free(&self) -> usize {
        SLOTS - self.waiting as usize - if self.busy.is_some() { 1 } else { 0 }
    }

    /// The channel's finished send retired and the next queued started.
    /// False on a bus error (the queued ones dropped).
    pub fn poll(&mut self) -> bool {
        if self.busy.is_some() {
            match self.dma.done() {
                None => return true,
                Some(ok) => {
                    self.busy = None;
                    if !ok {
                        self.faults += 1;
                        self.waiting = 0;
                        return false;
                    }
                }
            }
        }
        if self.waiting > 0 {
            let i = self.first;
            self.first = (self.first + 1) % SLOTS as u8;
            self.waiting -= 1;
            self.start(i, usize::from(self.len[usize::from(i)]));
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

    /// The send in flight given up (its channel stopped, counted a fault)
    /// and the next queued started: for a caller that never waits and
    /// finds a send that never ends (Game Mode's headset, kit os-0022: a
    /// send the radio had acknowledged never reported done, and every
    /// packet after it waited behind it).
    pub fn give_up_busy(&mut self) {
        if self.busy.is_some() {
            self.dma.abort();
            self.busy = None;
            self.faults += 1;
        }
        let _ = self.poll();
    }

    /// Packets started so far (a send's progress, for a caller watching
    /// for one that never ends).
    #[must_use]
    pub const fn started(&self) -> u32 {
        self.sent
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
                self.waiting = 0;
                self.faults += 1;
                return false;
            }
        }
        true
    }

    /// `bytes` (at most [`ROOM`]) sent: started at once or queued behind
    /// the ones in flight, waiting (at most [`WAIT_US`]) only with every
    /// buffer in use (a caller that must never wait asks [`Self::free`]
    /// first). False if it couldn't be.
    pub fn send(&mut self, bytes: &[u8], us: &mut dyn FnMut() -> u64) -> bool {
        if !Self::fits(bytes.len()) {
            return false;
        }
        let t0 = us();
        loop {
            if !self.poll() {
                return false;
            }
            if self.free() > 0 {
                break;
            }
            if us().wrapping_sub(t0) > WAIT_US {
                return self.flush(us) && self.send_now(bytes);
            }
        }
        self.send_now(bytes)
    }

    fn send_now(&mut self, bytes: &[u8]) -> bool {
        // the buffer after the queue's last (the one in flight sits just
        // before the queue's first)
        let i = (usize::from(self.first) + usize::from(self.waiting)) % SLOTS;
        let i = if self.busy == Some(i as u8) {
            (i + 1) % SLOTS
        } else {
            i
        };
        self.room.0[i][..bytes.len()].copy_from_slice(bytes);
        self.len[i] = bytes.len() as u16;
        if self.busy.is_none() && self.waiting == 0 {
            self.first = (i as u8 + 1) % SLOTS as u8;
            self.start(i as u8, bytes.len());
        } else {
            if self.waiting == 0 {
                self.first = i as u8;
            }
            self.waiting += 1;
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

    /// Kit os-0022: a send that never ends is given up and the queue
    /// behind it moves on; with nothing in flight it changes nothing.
    #[test]
    fn a_send_given_up_lets_the_queue_go_on() {
        let mut e = Engine {
            polls: u32::MAX,
            ..Engine::default()
        };
        let mut t = DmaTx::new(&mut e, PORT, room());
        let mut us = || 0u64;
        assert!(t.send(b"stuck", &mut us));
        assert!(t.send(b"next", &mut us));
        assert!(t.send(b"last", &mut us));
        assert_eq!(t.free(), SLOTS - 3);
        assert!(t.poll());
        assert_eq!(t.started(), 1, "the first never ends");
        t.give_up_busy();
        assert_eq!((t.started(), t.faults), (2, 1), "the next one started");
        assert_eq!(t.free(), SLOTS - 2);
        t.give_up_busy();
        t.give_up_busy();
        assert!(t.idle());
        assert_eq!((t.started(), t.faults), (3, 3));
        t.give_up_busy();
        assert_eq!(
            (t.started(), t.faults),
            (3, 3),
            "nothing in flight: no change"
        );
        drop(t);
        assert_eq!(e.aborted, 3);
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
        // one in flight, one queued: the third queues too, no wait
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
    fn a_burst_of_the_radios_six_pieces_queues_without_waiting_and_leaves_in_order() {
        // R731: kit os-0020's Half-Life spent 40% of its time with the CPU
        // spinning on the third piece of each burst. A clock that would
        // show any wait: each read is a microsecond.
        let mut e = Engine {
            polls: 1000,
            ..Engine::default()
        };
        let mut t = DmaTx::new(&mut e, PORT, room());
        let mut clock = 0u64;
        let mut reads = 0u32;
        let mut us = || {
            reads += 1;
            clock += 1;
            clock
        };
        assert_eq!(t.free(), SLOTS);
        for k in 0..SLOTS as u8 {
            assert!(t.send(&[k; 300], &mut us));
            assert_eq!(t.free(), SLOTS - 1 - usize::from(k));
        }
        // six sends: no spinning (one clock read each to start the wait
        // that never came)
        assert!(reads <= SLOTS as u32, "{reads} clock reads: a send waited");
        assert_eq!(t.free(), 0);
        // and they leave in order, the queue wrapping past its end as it
        // empties and fills again
        assert!(t.flush(&mut || 0));
        for k in 0..3u8 {
            assert!(t.send(&[10 + k; 7], &mut || 0));
        }
        assert!(t.flush(&mut || 0));
        let out: Vec<Vec<u8>> = core::mem::take(&mut e.out);
        let firsts: Vec<u8> = out.iter().map(|b| b[0]).collect();
        assert_eq!(firsts, [0, 1, 2, 3, 4, 5, 10, 11, 12]);
        assert_eq!(out[0].len(), 300);
        assert_eq!(out[8].len(), 7);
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
