//! The Bluetooth radio's line as Game Mode's game drives it (roadmap M7b):
//! the BTUART the OS left set up (speed, FIFOs, flow control, DMA
//! requests), its sends by DMA on the BTUART's channel through the
//! kernel, the radio's packets framed and TI's sleep bytes answered as
//! the OS's port does (`rp_bt_x51v::x51v::Uart`, the same driver parts).
//! Nothing is set up again: the OS handed over a running stream.

use rp_drv_brf6150::Framer;
use rp_drv_brf6150::ll::{Link, State};
use rp_drv_pxa_uart::PxaUart;
use rp_drv_pxa_uart::dmatx::{DmaTx, Room};
use rp_hal_api::{Port, Width};
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::{Mmio, dma_map, rt};
use rp_port::headset::Line;

/// The BTUART's transmit FIFO as the DMA controller sees it (DRCMR5).
const BTUART_TX: Port = Port {
    request: 5,
    addr: 0x4020_0000,
    width: Width::Byte,
};

/// The longest packet framed (an ACL piece of the radio's 339 bytes and
/// its header, an event's 255).
const PACKET: usize = 520;

/// How long a wake of the sleeping radio waits for its answer (ms).
const WAKE_MS: u32 = 100;

/// The send buffers.
static ROOM: rt::Slot<Room> = rt::Slot::new();

/// Microseconds on the OS timer (3.25 MHz).
fn now_us() -> u64 {
    u64::from(rt::ticks()) * 4 / 13
}

/// The line.
pub struct BtLine {
    uart: PxaUart<Mmio>,
    framer: Framer<PACKET>,
    link: Link,
    tx: Option<DmaTx<Dma>>,
    /// Bytes read, sleep bytes seen, wakes that went unanswered.
    pub heard: u32,
    /// Sleep bytes seen.
    pub slept: u32,
    /// Wakes the radio didn't answer.
    pub lost_wakes: u32,
}

impl BtLine {
    /// The BTUART as the OS left it, its sends by DMA if the channel was
    /// granted. `None` if the port isn't granted.
    pub fn adopt() -> Option<Self> {
        let uart = PxaUart::new(rt::take_btuart()?);
        let tx = match (rt::take_dma(dma_map::BTUART), ROOM.put_with(Room::new)) {
            (Some(dma), Some(room)) => Some(DmaTx::new(dma, BTUART_TX, room)),
            _ => None,
        };
        let mut l = Self {
            uart,
            framer: Framer::default(),
            link: Link::new(),
            tx,
            heard: 0,
            slept: 0,
            lost_wakes: 0,
        };
        let dma = l.tx.is_some();
        l.uart.dma(dma);
        Some(l)
    }

    /// Whether the sends go by DMA.
    #[must_use]
    pub const fn by_dma(&self) -> bool {
        self.tx.is_some()
    }

    fn flush(&mut self) {
        if let Some(t) = self.tx.as_mut() {
            t.flush(&mut now_us);
        }
    }

    /// Bytes read until a whole packet is framed (its length) or none are
    /// left; sleep bytes answered on the way.
    fn next(&mut self) -> Option<usize> {
        while let Some(b) = self.uart.read_byte() {
            self.heard += 1;
            match self.framer.push(b) {
                Ok(Some(1)) => {
                    self.slept += 1;
                    if let Some(a) = self.link.on_byte(self.framer.packet()[0]) {
                        self.flush();
                        self.uart.write_byte(a);
                    }
                }
                Ok(Some(n)) => return Some(n),
                // a broken packet: the framer starts again by itself
                Ok(None) | Err(_) => {}
            }
        }
        None
    }

    /// The radio awake for a send: woken (and its answer read, packets on
    /// the way dropped: the game reads only freed buffers) if it sleeps.
    fn awake(&mut self) -> bool {
        if let Some(t) = self.tx.as_mut() {
            t.poll();
        }
        for _ in 0..3 {
            match self.link.before_send() {
                Ok(()) => return true,
                Err(Some(b)) => {
                    self.flush();
                    self.uart.write_byte(b);
                }
                Err(None) => {}
            }
            let t0 = rt::ticks();
            while self.link.state() != State::Awake && rt::ticks().wrapping_sub(t0) < WAKE_MS * 3250
            {
                let _ = self.next();
            }
            if self.link.state() == State::Awake {
                return true;
            }
            self.lost_wakes += 1;
            self.link.wake_lost();
        }
        false
    }

    /// The line left for the OS: every send finished, the radio awake (the
    /// OS's port takes it as it handed it over), a packet half read
    /// finished (up to 20 ms).
    fn leave_line(&mut self) {
        self.flush();
        if self.link.state() != State::Awake {
            let _ = self.awake();
        }
        let t0 = rt::ticks();
        while self.framer.partial() && rt::ticks().wrapping_sub(t0) < 20 * 3250 {
            let _ = self.next();
        }
        self.flush();
    }
}

impl Line for BtLine {
    fn send(&mut self, packet: &[u8]) -> bool {
        if !self.awake() {
            return false;
        }
        if let Some(t) = self.tx.as_mut()
            && DmaTx::<Dma>::fits(packet.len())
        {
            return t.send(packet, &mut now_us) && self.uart.is_alive();
        }
        self.flush();
        for &b in packet {
            self.uart.write_byte(b);
        }
        self.uart.is_alive()
    }

    fn free(&mut self) -> usize {
        // the DMA's buffers free now; the CPU's own byte sends never wait
        // on a queue (and a line without DMA takes any)
        match self.tx.as_mut() {
            Some(t) => {
                t.poll();
                t.free()
            }
            None => usize::MAX,
        }
    }

    fn leave(&mut self) {
        self.leave_line();
    }

    fn note(&self, out: &mut dyn core::fmt::Write) {
        let (sent, faults) = self.tx.as_ref().map_or((0, 0), |t| (t.sent, t.faults));
        let _ = writeln!(
            out,
            "sound: the headset's line: {sent} packets by DMA, {faults} faults; {} bytes heard, {} sleep bytes, {} wakes lost",
            self.heard, self.slept, self.lost_wakes
        );
    }

    fn packet(&mut self, out: &mut [u8]) -> Option<usize> {
        let n = self.next()?;
        let p = self.framer.packet();
        let n = n.min(out.len()).min(p.len());
        out[..n].copy_from_slice(&p[..n]);
        Some(n)
    }
}
