//! A UART's sends by DMA (roadmap M7a/M7b, docs/hw/bluetooth.md): packets
//! copied back to back into one of two cache-line buffers; the channel
//! sends one buffer whole while the other fills, and each look
//! ([`DmaTx::poll`]) hands the channel everything queued since as one
//! transfer. A sender waits only with the filling buffer full (and one
//! that must never wait asks [`DmaTx::free`] first). One code for the OS's
//! Bluetooth port and Game Mode's game, over any [`DmaEngine`] (the bare
//! channel or the game's, through the kernel).
//!
//! Rule 0. Windows Mobile and Linux refill the UART's FIFO from its
//! interrupt: a wake every 32 bytes, about 2,700 a second under music.
//! Until 2026-12-12 ours queued each packet in its own buffer and started
//! the next when it was looked at: one packet a look, so a loop busy with
//! a frame (30 to 60 looks a second) carried fewer than the 77 pieces a
//! second music needs, and a queue nobody looked at stopped the music for
//! good (R743, kits os-0022 and os-0023). A UART is a stream of bytes, so
//! packets queued together are one run of bytes and one transfer: a look
//! now starts up to six pieces (22 ms of wire at 921,600 baud), no
//! interrupt and no CPU between them.

use rp_hal_api::{DmaEngine, Port};

/// A packet's bytes at most: the BTUART's longest (an HCI command is 260,
/// an ACL piece the radio's 339 plus five: 344), rounded up to whole cache
/// lines (11). Longer ones go by the CPU.
pub const ROOM: usize = 352;

/// Packets of the longest size one buffer holds: the radio's six ACL
/// pieces (R731: a burst of them, a game's slow frame's, all leave by DMA
/// without the CPU waiting; with room for two, kit os-0020's Half-Life
/// spent 40% of its time in the headset's pump).
pub const SLOTS: usize = 6;

/// One buffer's bytes.
pub const HALF: usize = SLOTS * ROOM;

/// One of the two send buffers, on cache lines (the DMA controller reads
/// memory): the radio never holds more than its six pieces, so whichever
/// fills always has room for all it can be sent. Two objects, not one of
/// both: each is made in its own place within the stack rule's 4 KiB.
#[repr(C, align(32))]
pub struct Room(pub [u8; HALF]);

impl Room {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self([0; HALF])
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

/// Microseconds a send or a flush waits on the channel at most (a full
/// buffer takes 23 ms at 921,600 baud; the radio holding CTS longer is a
/// fault).
pub const WAIT_US: u64 = 200_000;

/// The sends over `D`: one buffer on the wire, the other filling.
pub struct DmaTx<D: DmaEngine> {
    dma: D,
    port: Port,
    room: [&'static mut Room; 2],
    /// A buffer is on the wire (the one that isn't `at`).
    flying: bool,
    /// The bytes of the transfer last started.
    wire: u16,
    /// The buffer filling, its bytes and its packets.
    at: u8,
    fill: u16,
    count: u8,
    /// Transfers started.
    starts: u32,
    /// Packets handed to the channel.
    pub sent: u32,
    /// Channel faults (bus errors, stalls, a send it refused).
    pub faults: u32,
}

impl<D: DmaEngine> DmaTx<D> {
    /// The sends over `dma` into `port` (the UART's transmit FIFO).
    pub const fn new(dma: D, port: Port, room: [&'static mut Room; 2]) -> Self {
        Self {
            dma,
            port,
            room,
            flying: false,
            wire: 0,
            at: 0,
            fill: 0,
            count: 0,
            starts: 0,
            sent: 0,
            faults: 0,
        }
    }

    /// Whether a packet of `len` bytes goes by DMA at all.
    #[must_use]
    pub const fn fits(len: usize) -> bool {
        len > 0 && len <= ROOM
    }

    /// Packets queued behind the transfer on the wire: they start when
    /// [`Self::poll`] finds it ended.
    #[must_use]
    pub const fn queued(&self) -> u8 {
        self.count
    }

    /// Nothing in flight or queued.
    #[must_use]
    pub const fn idle(&self) -> bool {
        !self.flying && self.fill == 0
    }

    /// The bytes of the transfer on the wire, whole (0: none).
    #[must_use]
    pub const fn on_wire(&self) -> usize {
        if self.flying { self.wire as usize } else { 0 }
    }

    /// Packets of the longest size [`Self::send`] takes now without
    /// waiting.
    #[must_use]
    pub const fn free(&self) -> usize {
        (HALF - self.fill as usize) / ROOM
    }

    /// Moves the sends on: the transfer on the wire checked, and once it
    /// has ended everything queued since started as the next. False on a
    /// channel fault (counted; what was queued is dropped).
    pub fn poll(&mut self) -> bool {
        if self.flying {
            match self.dma.done() {
                None => return true,
                Some(ok) => {
                    self.flying = false;
                    if !ok {
                        self.faults += 1;
                        (self.fill, self.count) = (0, 0);
                        return false;
                    }
                }
            }
        }
        if self.fill > 0 {
            let i = usize::from(self.at);
            let n = usize::from(self.fill);
            if self.dma.arm_to_device(self.port, &self.room[i].0[..n]) {
                self.flying = true;
                self.wire = self.fill;
                self.starts += 1;
                self.sent += u32::from(self.count);
            } else {
                self.faults += 1;
            }
            // the other buffer fills from here (free: nothing flies from
            // it while this one does)
            self.at ^= 1;
            (self.fill, self.count) = (0, 0);
        }
        true
    }

    /// The transfer on the wire given up (one that never ends: the
    /// caller's watch, R743), counted as a fault; what is queued behind
    /// it starts. Nothing in flight: nothing changes.
    pub fn give_up_busy(&mut self) {
        if self.flying {
            self.dma.abort();
            self.flying = false;
            self.faults += 1;
        }
        let _ = self.poll();
    }

    /// Transfers started so far (a watch sees the queue moving by it).
    #[must_use]
    pub const fn started(&self) -> u32 {
        self.starts
    }

    /// Every send finished (before the CPU writes the FIFO itself, or the
    /// line changes). False if the channel faulted or stalled past
    /// [`WAIT_US`] (aborted, counted; what was queued is dropped).
    pub fn flush(&mut self, us: &mut dyn FnMut() -> u64) -> bool {
        let t0 = us();
        while !self.idle() {
            if !self.poll() {
                return false;
            }
            if us().wrapping_sub(t0) > WAIT_US {
                self.dma.abort();
                self.flying = false;
                (self.fill, self.count) = (0, 0);
                self.faults += 1;
                return false;
            }
        }
        true
    }

    /// Queues `bytes` (1 to [`ROOM`]) behind what is on the wire, started
    /// at once if nothing is. Waits only with the filling buffer full, up
    /// to [`WAIT_US`]. False if it doesn't fit or the channel failed.
    pub fn send(&mut self, bytes: &[u8], us: &mut dyn FnMut() -> u64) -> bool {
        if !Self::fits(bytes.len()) {
            return false;
        }
        let mut t0 = None;
        loop {
            if !self.poll() {
                return false;
            }
            if usize::from(self.fill) + bytes.len() <= HALF {
                break;
            }
            let now = us();
            if now.wrapping_sub(*t0.get_or_insert(now)) > WAIT_US {
                if !self.flush(us) {
                    return false;
                }
                break;
            }
        }
        let (i, at) = (usize::from(self.at), usize::from(self.fill));
        self.room[i].0[at..at + bytes.len()].copy_from_slice(bytes);
        self.fill += bytes.len() as u16;
        self.count += 1;
        // nothing on the wire: this one starts now
        if !self.flying {
            let _ = self.poll();
        }
        true
    }
}

#[cfg(test)]
// `drop(t)` ends the queue's borrow of the test engine so the test can look
// at the engine again (the queue holds a `&mut`; it has no `Drop` of its own)
#[allow(clippy::drop_non_drop)]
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

    /// A channel that ends each transfer after `polls` looks.
    #[derive(Default)]
    struct Engine {
        armed: Option<(Vec<u8>, u32)>,
        polls: u32,
        fail: bool,
        refuse: bool,
        /// Each transfer's bytes, and where each began in memory.
        out: Vec<Vec<u8>>,
        starts: Vec<usize>,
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
            self.starts.push(buf.as_ptr() as usize);
            self.armed = Some((buf.to_vec(), self.polls));
            true
        }
        fn ready_to_device(&mut self, _: Port, _: &[u8]) -> bool {
            false
        }
        fn go(&mut self) {}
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

    fn room() -> [&'static mut Room; 2] {
        [(); 2].map(|()| std::boxed::Box::leak(std::boxed::Box::new(Room::new())))
    }

    /// Kit os-0022: a transfer that never ends is given up and what is
    /// queued behind it moves on; with nothing in flight it changes
    /// nothing.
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
        assert_eq!(t.queued(), 2);
        assert!(t.poll());
        assert_eq!(t.started(), 1, "the first never ends");
        t.give_up_busy();
        assert_eq!(
            (t.started(), t.faults, t.queued()),
            (2, 1, 0),
            "the two behind it started together"
        );
        t.give_up_busy();
        assert!(t.idle());
        assert_eq!((t.started(), t.faults, t.sent), (2, 2, 3));
        t.give_up_busy();
        assert_eq!(
            (t.started(), t.faults),
            (2, 2),
            "nothing in flight: no change"
        );
        drop(t);
        assert_eq!(e.aborted, 2);
    }

    #[test]
    fn packets_leave_in_order_the_ones_queued_together_as_one_transfer() {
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
        // one on the wire, one queued: the third queues too, no wait
        assert!(t.send(b"three", &mut us));
        assert!(t.flush(&mut us));
        assert!(t.idle());
        assert_eq!((t.sent, t.started(), t.faults), (3, 2, 0));
        drop(t);
        let out: Vec<Vec<u8>> = core::mem::take(&mut e.out);
        assert_eq!(out, [b"one".to_vec(), b"two!three".to_vec()]);
        // each transfer begins on a cache line, in its own buffer
        assert!(e.starts.iter().all(|a| a % 32 == 0), "{:?}", e.starts);
        assert!(e.starts[0].abs_diff(e.starts[1]) >= HALF);
    }

    /// R743 (kit os-0023): a look moves on everything queued, however
    /// many. A loop that looks once a frame carries the music: six pieces
    /// a look where it was one.
    #[test]
    fn one_look_starts_everything_queued() {
        // the first transfer lasts through the five sends behind it (each
        // send is a look) and one look more
        let mut e = Engine {
            polls: 6,
            ..Engine::default()
        };
        let mut t = DmaTx::new(&mut e, PORT, room());
        let mut us = || 0u64;
        assert!(t.send(&[9; 344], &mut us));
        for k in 0..5u8 {
            assert!(t.send(&[k; 344], &mut us));
        }
        assert_eq!((t.started(), t.queued(), t.on_wire()), (1, 5, 344));
        // the first ends by the second look; that look starts the five
        assert!(t.poll());
        assert!(t.poll());
        assert_eq!((t.started(), t.queued(), t.sent), (2, 0, 6));
        assert_eq!(t.on_wire(), 5 * 344);
        assert!(t.flush(&mut us));
        assert_eq!(t.on_wire(), 0);
        drop(t);
        assert_eq!(e.out.len(), 2);
        assert_eq!(e.out[1].len(), 5 * 344);
        let firsts: Vec<u8> = e.out[1].chunks(344).map(|p| p[0]).collect();
        assert_eq!(firsts, [0, 1, 2, 3, 4]);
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
        // the first flies at once; the radio's six more all queue behind
        // it (it never holds more than six)
        assert!(t.send(&[100; 300], &mut us));
        assert_eq!(t.free(), SLOTS);
        for k in 0..SLOTS as u8 {
            assert!(t.send(&[k; ROOM], &mut us));
            assert_eq!(t.free(), SLOTS - 1 - usize::from(k));
        }
        assert_eq!(reads, 0, "{reads} clock reads: a send waited");
        assert_eq!(t.free(), 0);
        // and they leave in order, the buffers taking turns
        assert!(t.flush(&mut || 0));
        for k in 0..3u8 {
            assert!(t.send(&[10 + k; 7], &mut || 0));
        }
        assert!(t.flush(&mut || 0));
        drop(t);
        let out: Vec<Vec<u8>> = core::mem::take(&mut e.out);
        assert_eq!(out[0], [100; 300]);
        let firsts: Vec<u8> = out[1].chunks(ROOM).map(|p| p[0]).collect();
        assert_eq!(firsts, [0, 1, 2, 3, 4, 5]);
        assert_eq!(out[2], [10; 7]);
        assert_eq!(
            out[3],
            [11, 11, 11, 11, 11, 11, 11, 12, 12, 12, 12, 12, 12, 12]
        );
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
        drop(t);
        assert_eq!(e.aborted, 1);
        // a full buffer behind a stalled transfer: the send waits its
        // time, gives the stall up and fails, never hangs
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
        for _ in 0..=SLOTS {
            assert!(t.send(&[1; ROOM], &mut us));
        }
        assert!(!t.send(&[2; ROOM], &mut us));
        assert!(t.idle());
        assert_eq!(t.faults, 1);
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
