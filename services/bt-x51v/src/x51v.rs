//! The device half: the BTUART as the driver's port, the radio reset and
//! found, TI's script from the card (each proven on the X51v by
//! `rp-btstart`, kit os-0014, 2026-12-09).

use core::fmt::Write;

use rp_drv_brf6150::{Error, Framer, Port, Script, Went, h4, hci, script_numbers};
use rp_drv_cpld::Cpld;
use rp_drv_pxa_gpio::Gpio;
use rp_drv_pxa_mmc::PxaMmc;
use rp_drv_pxa_uart::PxaUart;
use rp_drv_sdcard::{SdCard, mbr_partitions};
use rp_fat::AnyVolume;
use rp_hal_api::{BlockDevice, BlockError, Width};
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::{Mmio, rt};
use rp_hal_x51v::devices;

use crate::SCRIPT_DIR;

type Sd = SdCard<PxaMmc<Mmio, Dma>>;

/// The radio's power and reset (bluetooth.md, Dell's `BTuartDMA.dll`):
/// CPLD `0x16` bit 3 and `0x10` bit 2 its two power stages, `0x18` bit 0
/// its reset line (set: running).
pub const POWER_BITS: [(usize, u16); 3] = [(0x16, 0x0008), (0x10, 0x0004), (0x18, 0x0001)];
/// The radio's reset line in the CPLD (bit set: running).
const RESET_REG: usize = 0x18;
const RESET_BIT: u16 = 0x0001;
/// The BTUART's pins and functions (bluetooth.md step 6): RXD, TXD, CTS,
/// RTS.
const PINS: [(u8, u8); 4] = [(42, 1), (43, 2), (44, 1), (45, 2)];
/// HCI's speed before TI's script raises it.
pub const BAUD: u32 = 115_200;
/// The reset's tries: (baud, asleep, flow control), the reset's state
/// first; without flow control last (a radio holding CTS keeps every byte
/// in our FIFO).
const TRIES: [(u32, bool, bool); 6] = [
    (BAUD, false, true),
    (921_600, false, true),
    (921_600, true, true),
    (BAUD, true, true),
    (BAUD, false, false),
    (921_600, false, false),
];
/// How long a plain command's answer is waited for.
pub const ANSWER_MS: u32 = 500;
/// Room for a script (9,177 B in ROMs A08, L11 and L16).
const SCRIPT_ROOM: usize = 32 * 1024;
/// The FAT's working room.
const FAT_ROOM: usize = 64 * 1024;
/// A send by DMA still not done after this (us) is looked at (a packet
/// of the radio's 339 bytes takes ~30 ms at 115,200 baud).
const STUCK_US: u64 = 100_000;

/// How long a wake is waited for before it is sent again (TI's transport
/// answers within a few ms; Dell's `WakeUpTimer`).
const WAKE_MS: u32 = 100;
/// The longest packet framed: an ACL packet of the BRF6150's (its buffer
/// size, read at set-up, is well under this) or any event.
pub const PACKET: usize = 1024;

struct Fed<'a>(&'a mut Sd);

impl BlockDevice for Fed<'_> {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        rt::check_in();
        self.0.read_blocks(lba, buf)
    }
    /// Writes only through [`Card`], whose files are the bond store's in
    /// `RetroPane/bt/` (the shared card: each test writes only in its own
    /// folder).
    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        rt::check_in();
        self.0.write_blocks(lba, buf)
    }
}

/// Microseconds since `t0` (the OS timer's ticks).
#[must_use]
pub fn us_since(t0: u32) -> u64 {
    u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ)
}

use rp_drv_pxa_uart::dmatx::DmaTx;
pub use rp_drv_pxa_uart::dmatx::Room;

/// The two send buffers' place (taken once: the OS's or the test image's
/// one port).
static TX_ROOMS: [rt::Slot<Room>; 2] = [rt::Slot::new(), rt::Slot::new()];

/// The BTUART's FIFO as the DMA controller sees it: transmit request 5
/// (DRCMR5), the THR at the port's physical base, a byte at a time.
pub const BTUART_TX: rp_hal_api::Port = rp_hal_api::Port {
    request: 5,
    addr: 0x4020_0000,
    width: Width::Byte,
};

/// The FIFO's other side: receive request 4 (DRCMR4), the RBR at the
/// same address.
const BTUART_RX: rp_hal_api::Port = rp_hal_api::Port {
    request: 4,
    addr: 0x4020_0000,
    width: Width::Byte,
};

/// The BTUART's receives by DMA (R748): `rp_drv_pxa_uart::dmarx`.
pub type Rx = rp_drv_pxa_uart::dmarx::DmaRx<Dma>;

pub use rp_drv_pxa_uart::dmarx::Room as RxRoom;

static RX: rt::Slot<Rx> = rt::Slot::new();

/// The receives' channel, filling `rooms`, once a start; for
/// [`Uart::give_rx`]. In its own place: a port is made on the stack.
pub fn rx_by_dma(rooms: [&'static mut RxRoom; 2]) -> Option<&'static mut Rx> {
    let dma = rt::take_dma(rp_hal_pxa27x::dma_map::BTUART_RX)?;
    RX.put_with(|| Rx::new(dma, BTUART_RX, rooms))
}

/// The OS timer in microseconds, for the send pair's waits.
fn now_us() -> u64 {
    us_since(0)
}

/// The BTUART's sends by DMA (roadmap M7a): `rp_drv_pxa_uart::dmatx`.
pub type Tx = DmaTx<Dma>;

/// The BTUART as the driver's [`Port`]: bytes polled, packets framed.
pub struct Uart {
    /// The UART.
    pub uart: PxaUart<Mmio>,
    framer: Framer<PACKET>,
    /// TI's sleep protocol (HCILL, docs/hw/bluetooth.md): the radio's
    /// sleep bytes answered as they come, a send while it sleeps woken
    /// first.
    pub link: rp_drv_brf6150::ll::Link,
    /// Sleep bytes seen.
    pub slept: u32,
    /// R937: wake bytes sent past a CTS held low.
    pub cts_wakes: u32,
    /// Every byte read from the line.
    pub heard: u32,
    /// The last packets handed on (their first 12 bytes and length), for
    /// the diagnostics.
    pub last: [([u8; 12], usize); 4],
    /// A whole packet framed by [`drain`](Self:drain) and still in the
    /// framer, handed on by the next [`framed`](Self:framed).
    ready: Option<usize>,
    /// The SD card, kept after TI's script was read, and FAT's scratch.
    card: Option<(Sd, u32)>,
    fat: &'static mut [u8],
    /// The board's parts, kept when [`bring_up`] powered the radio up
    /// itself, for [`leave_as_found`](Self:leave_as_found).
    board: Option<(Gpio<Mmio>, BoardCpld)>,
    /// The sends by DMA, when the channel and its buffers were free
    /// (else every byte by the CPU).
    pub tx: Option<Tx>,
    /// The receives by DMA (`None`: the CPU reads the FIFO).
    pub rx: Option<&'static mut Rx>,
    /// The send being watched (its count started) and since when (us):
    /// one that never ends (kit os-0022: the test chimes choppy, then
    /// never finished) is given up while the radio says it's ready, and
    /// waited for while it holds the line.
    watch: (u32, u64),
    /// The send queue's looks: the last one (us), and the longest time
    /// between two with a send queued (us): the music's pieces waiting on
    /// the OS's loop, not the radio (kit os-0023).
    looked: u64,
    /// See `looked`.
    pub gap_us: u32,
    /// Sends given up with the radio ready; ms waited on its CTS.
    pub stuck: u32,
    /// See [`Self::stuck`].
    pub held_ms: u32,
    /// The line's speed.
    baud: u32,
    /// R945: HCI's command flow control (Vol 4 Part E 4.4): the commands
    /// the radio takes now (Num_HCI_Command_Packets of its last Command
    /// Complete or Status; the BRF6150 grants one), and the commands held
    /// until it takes them, back to back as sent. Until 2026-12-21 every
    /// part of the OS sent its commands at once: at a new link the
    /// authentication, the link's settings, the signal read and Wi-Fi's
    /// notices met in the radio, which answered none of them (today-0202
    /// to today-0207: no bonded device reconnected).
    pub(crate) credits: u8,
    /// Kept from the radio's start on (`Service::start`): its bring-up
    /// waits for each answer itself, and TI's script has answers that are
    /// no Command Complete.
    pub gated: bool,
    held: [u8; HELD],
    held_len: usize,
    /// When the credit ran out (us): a radio that never answers a command
    /// is given one again after [`CREDIT_WAIT_US`], so nothing waits for
    /// good.
    spent_at: u64,
    /// Commands held for a credit, and credits given back by the wait.
    pub cmd_held: u32,
    /// See [`Self::cmd_held`].
    pub cmd_forced: u32,
}

/// The held commands' room: the link-time ones (QoS Setup the longest,
/// 24 bytes) back to back. A longer command (bring-up's, each of which
/// waits for its own answer) goes straight out. Small: the test images
/// make the port in a frame under 4 KiB.
const HELD: usize = 64;
/// How long a command waits for its answer before the next goes anyway.
const CREDIT_WAIT_US: u64 = 1_500_000;

impl Uart {
    /// The radio powered down again if [`bring_up`] powered it up (a
    /// test image leaves Bluetooth as Windows Mobile had it); nothing if
    /// it was found on. Says which on `out`.
    pub fn leave_as_found(&mut self, out: &mut dyn Write) {
        self.flush_tx();
        if let Some(t) = self.tx.as_ref() {
            let _ = writeln!(
                out,
                "  sends by DMA: {} packets, {} faults",
                t.sent, t.faults
            );
        }
        if let Some((mut gpio, mut cpld)) = self.board.take() {
            power_down(&mut gpio, &mut cpld);
            let _ = writeln!(out, "  the radio powered down again, as found");
        }
    }

    /// The line as a radio fresh from power-up speaks: 115,200 baud with
    /// flow control, awake, nothing half framed.
    pub fn serial_reset(&mut self) {
        self.flush_tx();
        self.baud = BAUD;
        self.uart.init(BAUD);
        self.uart.fifo(true);
        self.uart.flow(true);
        self.uart.dma(self.tx.is_some() || self.rx.is_some());
        self.link = rp_drv_brf6150::ll::Link::new();
        self.framer = Framer::default();
        self.ready = None;
        (self.credits, self.held_len, self.gated) = (1, 0, false);
    }

    /// The SD card's files for the bond store (`None` until TI's script
    /// was read from it).
    pub fn card(&mut self) -> Option<Card<'_>> {
        if self.card.is_none() || self.fat.is_empty() {
            return None;
        }
        Some(Card {
            card: &mut self.card,
            fat: self.fat,
        })
    }

    /// A whole packet framed, sleep bytes answered on the way (never
    /// handed on); `None` when `ms` passed first.
    pub fn framed(&mut self, out: &mut [u8], ms: u32) -> Result<Option<usize>, Error> {
        let t0 = rt::ticks();
        // the queued sends moved on by every read, not only by the next
        // send (kit os-0023: the stream waits for the radio to free
        // buffers, and it frees them only for pieces that reached it)
        self.pump_tx();
        self.release();
        if let Some(n) = self.ready.take() {
            return Ok(Some(self.hand_on(n, out)));
        }
        loop {
            if let Some(n) = self.next()? {
                return Ok(Some(self.hand_on(n, out)));
            }
            if us_since(t0) > u64::from(ms) * 1000 {
                return Ok(None);
            }
            rt::check_in();
            // a wait for the radio's freed buffers moves the sends on too
            self.pump_tx();
        }
    }

    /// The bytes waiting read until a whole packet is framed (its length,
    /// left in the framer) or none are left; sleep bytes answered.
    fn next(&mut self) -> Result<Option<usize>, Error> {
        while let Some(b) = match self.rx.as_mut() {
            Some(r) => r.next(&mut self.uart),
            None => self.uart.read_byte(),
        } {
            self.heard += 1;
            if let Some(n) = self.framer.push(b)? {
                if n == 1 {
                    self.slept += 1;
                    if let Some(a) = self.link.on_byte(self.framer.packet()[0]) {
                        self.flush_tx();
                        self.uart.write_byte(a);
                    }
                    continue;
                }
                self.link.packet_heard();
                return Ok(Some(n));
            }
        }
        Ok(None)
    }

    /// The receives by DMA from here on (R748).
    pub fn give_rx(&mut self, rx: &'static mut Rx) {
        self.rx = Some(rx);
        self.uart.dma(true);
    }

    /// The receives' channel stopped and kept so while a game runs (the
    /// memory it fills is frozen, the line may be the game's), or let go
    /// on after it. What it had taken is still read, in order.
    pub fn hold_rx(&mut self, on: bool) {
        if let Some(r) = self.rx.as_mut() {
            r.hold(on);
        }
    }

    /// The receives by the CPU again, the channel stopped: before the
    /// line is handed on or the radio powered down.
    pub fn take_rx(&mut self) -> Option<&'static mut Rx> {
        let r = self.rx.take()?;
        r.clear();
        self.uart.dma(self.tx.is_some() || self.rx.is_some());
        Some(r)
    }

    /// Every send finished (the line handed to a game, M7b: it sends on
    /// the same FIFO).
    pub fn finish_sends(&mut self) {
        self.flush_tx();
    }

    /// The DMA sender taken out as the radio powers down, its sends
    /// finished, for the next port ([`Self::give_tx`]): the channel and its
    /// buffers are taken once a start, so a port made without it sends
    /// every byte by the CPU (R731: kit os-0020 had DMA only until the
    /// first power-down; five later starts, the chime's and Half-Life's
    /// headset among them, sent by the CPU).
    pub fn take_tx(&mut self) -> Option<Tx> {
        self.flush_tx();
        let t = self.tx.take();
        self.uart.dma(self.rx.is_some());
        t
    }

    /// A sender kept from an earlier port given to this one, if it has
    /// none (true when it sends by DMA now). The UART's DMA requests are
    /// switched to match: a port set up without a sender has them off, and
    /// a DMA send then waits for a request that never comes (kit os-0021,
    /// R739: every Bluetooth start after the first sent nothing past TI's
    /// first script command and failed after 5 s).
    pub fn give_tx(&mut self, kept: &mut Option<Tx>) -> bool {
        if self.tx.is_none() {
            self.tx = kept.take();
        }
        self.uart.dma(self.tx.is_some() || self.rx.is_some());
        self.tx.is_some()
    }

    /// Every DMA send finished before the CPU writes to the FIFO itself
    /// (the two would interleave) or the line changes.
    fn flush_tx(&mut self) {
        if let Some(t) = self.tx.as_mut() {
            t.flush(&mut now_us);
        }
    }

    /// What already waits on the line read before a send, so a sleep
    /// notice the radio sent while nobody listened (a long computation:
    /// the generator's 2 s) is answered before the send wakes it, as HCILL
    /// asks and Linux's TI driver does; a packet found on the way is kept
    /// for the next [`framed`](Self:framed). Without it the send crossed
    /// the radio's sleep (R669's keyboard run: the connection's answer was
    /// lost).
    fn drain(&mut self) -> Result<(), Error> {
        self.pump_tx();
        if self.ready.is_none() {
            self.ready = self.next()?;
        }
        Ok(())
    }

    /// A queued send started as soon as the one before it ends; one that
    /// never ends given up or waited for by the radio's CTS (R743).
    fn pump_tx(&mut self) {
        if let Some(t) = self.tx.as_mut() {
            let now = now_us();
            if t.queued() > 0 {
                let gap = now.wrapping_sub(self.looked);
                self.gap_us = self.gap_us.max(u32::try_from(gap).unwrap_or(u32::MAX));
            }
            self.looked = now;
            t.poll();
            if t.idle() || t.started() != self.watch.0 {
                self.watch = (t.started(), now_us());
            } else if now_us().wrapping_sub(self.watch.1) > STUCK_US {
                // a packet half sent would break the radio's framing: cut
                // only with its CTS on (the stall ours), else waited for
                if self.uart.modem_status() & 0x10 != 0 {
                    self.stuck += 1;
                    t.give_up_busy();
                } else {
                    self.held_ms += (STUCK_US / 1000) as u32;
                }
                self.watch = (t.started(), now_us());
            }
        }
    }

    /// How long the transfer on the wire still takes (us, by the line's
    /// speed: ten bits a byte); 0 with nothing on it. Whatever is queued
    /// behind it starts at the first look after that.
    #[must_use]
    pub fn wire_left_us(&self) -> u32 {
        let bytes = self.tx.as_ref().map_or(0, Tx::on_wire) as u32;
        let gone = now_us().wrapping_sub(self.watch.1);
        (bytes * 10_000 / (self.baud / 1000).max(1))
            .saturating_sub(u32::try_from(gone).unwrap_or(u32::MAX))
    }

    /// The packet in the framer copied out and noted.
    fn hand_on(&mut self, n: usize, out: &mut [u8]) -> usize {
        let p = self.framer.packet();
        // the radio's credit for commands, from its every answer
        match *p {
            [0x04, 0x0E, _, c, ..] | [0x04, 0x0F, _, _, c, ..] => self.credits = c,
            _ => {}
        }
        let n = n.min(out.len()).min(p.len());
        out[..n].copy_from_slice(&p[..n]);
        self.last.rotate_left(1);
        let k = n.min(12);
        self.last[3] = ([0; 12], n);
        self.last[3].0[..k].copy_from_slice(&p[..k]);
        n
    }

    /// The radio awake before a send: what waits read first, then woken
    /// if it sleeps.
    fn awake(&mut self) -> Result<(), Error> {
        self.drain()?;
        for _ in 0..3 {
            match self.link.before_send() {
                Ok(()) => return Ok(()),
                Err(Some(b)) => {
                    self.flush_tx();
                    // R937: a sleeping radio holding CTS low would keep
                    // its own wake byte behind flow control for good
                    if self.uart.modem_status() & (1 << 4) == 0 {
                        self.cts_wakes += 1;
                        self.uart.write_past_cts(b);
                    } else {
                        self.uart.write_byte(b);
                    }
                }
                Err(None) => {}
            }
            // the wake's answer read; a packet framed meanwhile is kept
            // (a held one stops the reading: the framer holds one)
            let t0 = rt::ticks();
            while self.link.state() != rp_drv_brf6150::ll::State::Awake
                && self.ready.is_none()
                && us_since(t0) < u64::from(WAKE_MS) * 1000
            {
                self.ready = self.next()?;
                rt::check_in();
            }
            if self.link.state() == rp_drv_brf6150::ll::State::Awake {
                return Ok(());
            }
            self.link.wake_lost();
        }
        Err(Error::Port)
    }
}

impl Uart {
    /// Held commands sent while the radio has credit for them (or the
    /// wait for its answer ran out).
    fn release(&mut self) {
        if self.held_len == 0 {
            return;
        }
        if self.credits == 0 && now_us().wrapping_sub(self.spent_at) > CREDIT_WAIT_US {
            self.credits = 1;
            self.cmd_forced += 1;
        }
        while self.credits > 0 && self.held_len >= 4 {
            let n = (4 + usize::from(self.held[3])).min(self.held_len);
            let mut c = [0u8; HELD];
            c[..n].copy_from_slice(&self.held[..n]);
            self.held.copy_within(n..self.held_len, 0);
            self.held_len -= n;
            let _ = self.send_now(&c[..n]);
        }
    }

    /// One packet on the line now (a command spends the credit).
    fn send_now(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.first() == Some(&h4::COMMAND) {
            self.credits = self.credits.saturating_sub(1);
            self.spent_at = now_us();
        }
        self.awake()?;
        if Tx::fits(bytes.len())
            && let Some(t) = self.tx.as_mut()
        {
            return if t.send(bytes, &mut now_us) && self.uart.is_alive() {
                Ok(())
            } else {
                Err(Error::Port)
            };
        }
        self.flush_tx();
        for &b in bytes {
            self.uart.write_byte(b);
        }
        if self.uart.is_alive() {
            Ok(())
        } else {
            Err(Error::Port)
        }
    }
}

impl Port for Uart {
    /// A command waits its turn (the radio's credit, behind those held
    /// already); anything else goes now.
    fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.gated
            && bytes.first() == Some(&h4::COMMAND)
            && (self.credits == 0 || self.held_len > 0)
        {
            self.cmd_held += 1;
            if let Some(to) = self
                .held
                .get_mut(self.held_len..self.held_len + bytes.len())
            {
                to.copy_from_slice(bytes);
                self.held_len += bytes.len();
                self.release();
                return Ok(());
            }
        }
        self.send_now(bytes)
    }

    fn packet(&mut self, out: &mut [u8], ms: u32) -> Result<usize, Error> {
        self.framed(out, ms)?.ok_or(Error::Port)
    }

    fn serial(&mut self, baud: u32, flow: bool) -> Result<(), Error> {
        // the bytes sent at the old speed first
        self.flush_tx();
        if let Some(r) = self.rx.as_mut() {
            r.clear();
        }
        self.baud = baud;
        self.uart.init(baud);
        self.uart.fifo(true);
        self.uart.flow(flow);
        self.uart.dma(self.tx.is_some() || self.rx.is_some());
        Ok(())
    }

    fn delay(&mut self, ms: u32) {
        rt::delay_us(ms * 1000);
    }
}

/// Sends `opcode` with `params` and waits for its Command Complete: the
/// answer's return parameters after the status (other packets on the way
/// are dropped: call it only while nothing else is owed).
#[inline(never)]
pub fn ask_with<'b>(
    port: &mut Uart,
    opcode: u16,
    params: &[u8],
    buf: &'b mut [u8],
) -> Result<&'b [u8], Error> {
    send_command(port, opcode, params)?;
    for _ in 0..8 {
        let n = port.packet(buf, ANSWER_MS)?;
        if answer_to(&buf[..n], opcode).is_some() {
            return answer_to(&buf[..n], opcode).unwrap_or(Err(Error::Port));
        }
    }
    Err(Error::Port)
}

/// The command `opcode` sent.
fn send_command(port: &mut Uart, opcode: u16, params: &[u8]) -> Result<(), Error> {
    let mut c = [0u8; 260];
    let n = rp_drv_brf6150::command(opcode, params, &mut c).ok_or(Error::Port)?;
    port.send(&c[..n])
}

/// What packet `p` says to the command `opcode`: its Command Complete's
/// parameters after the status, or the status refusing it; `None` when it
/// is something else.
fn answer_to(p: &[u8], opcode: u16) -> Option<Result<&[u8], Error>> {
    // 04 0E len credit opcode(2) status ...
    if p.len() < 7
        || p[0] != rp_drv_brf6150::h4::EVENT
        || p[1] != hci::EV_COMMAND_COMPLETE
        || u16::from_le_bytes([p[4], p[5]]) != opcode
    {
        return None;
    }
    Some(if p[6] == 0 {
        Ok(&p[7..])
    } else {
        Err(Error::Answer {
            opcode,
            event: p[1],
            status: p[6],
        })
    })
}

/// [`ask_with`] with no parameters.
pub fn ask<'b>(port: &mut Uart, opcode: u16, buf: &'b mut [u8]) -> Result<&'b [u8], Error> {
    ask_with(port, opcode, &[], buf)
}

/// Steps 1 to 5 of every Bluetooth image, each labelled `step k of
/// {steps}` on `out`: the power (a radio found off powered up by Dell's
/// sequence, proven on the X51v 2026-12-10, btpower-0001, and powered down
/// again by [`Uart::leave_as_found`]), the BTUART, the radio reset by its own line and
/// found at any speed, TI's script from the card checked whole, and the
/// script run. The port at 921,600 baud, set up; `None` once the reason
/// is on `out`.
#[inline(never)]
pub fn bring_up(out: &mut dyn Write, steps: u32) -> Option<Uart> {
    let (Some(gpio_bus), Some((bus, table)), Some(scratch)) = (
        rt::take_gpio(),
        devices::take_cpld(),
        devices::take_scratch(),
    ) else {
        let _ = writeln!(out, "GPIO, CPLD or scratch memory unavailable");
        return None;
    };
    let mut gpio = Gpio::new(gpio_bus);
    let (mut cpld, _) = Cpld::adopt(bus, table);
    let (work, keep) = scratch.split_at_mut(SCRIPT_ROOM + FAT_ROOM);
    let was_on = powered(&cpld);
    let Some(mut port) = bring_up_on(out, steps, &mut gpio, &mut cpld, work, Power::Up, None)
    else {
        if !was_on && powered(&cpld) {
            power_down(&mut gpio, &mut cpld);
            let _ = writeln!(out, "  the radio powered down again, as found");
        }
        return None;
    };
    if !was_on {
        port.board = Some((gpio, cpld));
    }
    // FAT's scratch kept for the bond store's files (the test images
    // reach the card through the port)
    port.fat = keep.get_mut(..FAT_ROOM).unwrap_or_default();
    Some(port)
}

/// The board's CPLD as every program takes it.
pub type BoardCpld = Cpld<Mmio, rp_drv_cpld::handover::Table<'static>>;

/// What step 1 does with the radio's power.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Power {
    /// Nothing switched: a radio found off is left alone (a caller that
    /// must not power the radio).
    AsFound,
    /// Powered up by Dell's sequence if found off (the OS, and the
    /// watched power-up test): [`power_up`].
    Up,
    /// Raised already by [`power_up_start`], its [`RESET_MS`] gone by.
    Raised,
    /// Found on and reset already by [`reset_hold`] and [`reset_release`],
    /// its [`RESET_MS`] gone by.
    Reset,
}

/// Dell's power-up (`BTuartDMA.dll`, bluetooth.md "The radio's power-up
/// and power-down", static): the BTUART's clock, the two power stages, the
/// 32 kHz slow clock out on GPIO10, the UART's pins, the reset released,
/// each with Dell's wait.
#[inline(never)]
///
/// All but the last wait: the reset just released, the radio starting. The
/// caller gives it [`RESET_MS`] its own way (the OS goes on drawing: the
/// wait held its whole loop, 300 ms of each switch-on's 0.67 s, kit
/// os-0038), then brings it up with [`Power::Raised`].
#[optimize(size)]
pub fn power_up_start(gpio: &mut Gpio<Mmio>, cpld: &mut BoardCpld) {
    // (at the start, the ticks since it began: past the settle long since)
    let off = OFF_AT.load(core::sync::atomic::Ordering::Relaxed);
    rt::delay_us(crate::settle_left(rt::ticks().wrapping_sub(off), rt::TICK_HZ) / 13 * 4);
    rt::enable_clock(rt::CKEN_BTUART);
    gpio.make_input(42);
    gpio.make_input(44);
    rt::delay_us(300);
    cpld.set(0x16, 0x0008);
    rt::delay_us(5_000);
    rt::oscc_set(0b110);
    gpio.make_output(10, false);
    gpio.set_function(10, 1);
    cpld.set(0x10, 0x0004);
    rt::delay_us(300);
    for (pin, f) in PINS {
        gpio.set_function(pin, f);
    }
    rt::delay_us(300);
    cpld.set(RESET_REG, RESET_BIT);
}

/// The power-up's line in the log, whoever waited out its reset.
fn say_powered(out: &mut dyn Write) {
    let _ = writeln!(
        out,
        "  powered up by Dell's sequence: CPLD 0x16 bit 3, 0x10 bit 2, the 32 kHz clock out (OSCC 0x{:08X}), 0x18 bit 0",
        rt::oscc()
    );
}

/// The wait after the radio's reset is released: Dell's was 300. The radio
/// shows ready (its CTS) at 89 ms in every start logged, and came up whole
/// eight times of eight at 90 to 150 (night-radios-rp-radios-4, C113,
/// R670); flow control holds the first command for one slower still.
pub const RESET_MS: u32 = 150;

/// How long a radio found on is held in reset.
pub const RESET_HOLD_MS: u32 = 10;

/// A radio found on put into reset by its own line, its power left on:
/// held [`RESET_HOLD_MS`], then [`reset_release`] and [`RESET_MS`], the
/// caller waiting its own way (R805: 310 ms of the OS's loop at each start
/// from Windows Mobile).
pub fn reset_hold(cpld: &mut BoardCpld) {
    cpld.clear(RESET_REG, RESET_BIT);
}

/// [`reset_hold`]'s end: the radio starting.
pub fn reset_release(cpld: &mut BoardCpld) {
    cpld.set(RESET_REG, RESET_BIT);
}

/// [`power_up_start`] with the wait after it.
pub fn power_up(out: &mut dyn Write, gpio: &mut Gpio<Mmio>, cpld: &mut BoardCpld) {
    power_up_start(gpio, cpld);
    // the wait kept whole, the radio's CTS (GPIO 44, low = ready to
    // take bytes) read each millisecond meanwhile: when it first shows
    // ready is what a shorter wait would be measured against (quality
    // audit C113), without changing the wait itself
    let mut ready = None;
    for ms in 0..RESET_MS {
        if ready.is_none() && gpio.levels()[1] & 1 << (44 - 32) == 0 {
            ready = Some(ms);
        }
        rt::delay_us(1_000);
    }
    say_powered(out);
    match ready {
        Some(ms) => {
            let _ = writeln!(
                out,
                "  its CTS showed ready {ms} ms after the reset's release (Dell waits 300)"
            );
        }
        None => {
            let _ = writeln!(out, "  its CTS never showed ready in {RESET_MS} ms");
        }
    }
    light(gpio, true);
}

/// The blue Bluetooth light (R738, read from Dell's machine code: the last step of `BTuartDMA.dll`'s power routine,
/// `0x023C56B4`): GPIO22, an output, enables the light's driver. On, as Dell writes it: high, 1 ms, low, 550 us, high
/// (the driver's enable pulse); off: low. Windows Mobile hands over with it high, and nothing of ours drove it: the
/// light blinked on with both radios off (kits os-0024 and os-0025).
pub fn light(gpio: &mut Gpio<Mmio>, on: bool) {
    if on {
        gpio.make_output(LIGHT, true);
        rt::delay_us(1_000);
        gpio.write(LIGHT, false);
        rt::delay_us(550);
        gpio.write(LIGHT, true);
    } else {
        gpio.make_output(LIGHT, false);
    }
}

/// [`light`]'s pin.
const LIGHT: u8 = 22;

/// Dell's power-down (bluetooth.md): the reset held, the second stage off,
/// the UART's pins plain outputs low, the first stage off.
#[inline(never)]
pub fn power_down(gpio: &mut Gpio<Mmio>, cpld: &mut BoardCpld) {
    cpld.clear(RESET_REG, RESET_BIT);
    rt::delay_us(300);
    cpld.clear(0x10, 0x0004);
    rt::delay_us(300);
    for (pin, _) in PINS {
        gpio.set_function(pin, 0);
        gpio.make_output(pin, false);
    }
    rt::delay_us(300);
    cpld.clear(0x16, 0x0008);
    // R884: Dell's 50 ms settle waited by the next power-up, if it comes
    // that soon ([`crate::settle_left`]), not here
    OFF_AT.store(rt::ticks(), core::sync::atomic::Ordering::Relaxed);
    light(gpio, false);
}

/// When the radio's power last went off (ticks; 0, the start, before).
static OFF_AT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Whether the radio's power bits and reset are all set.
#[must_use]
pub fn powered(cpld: &BoardCpld) -> bool {
    POWER_BITS
        .iter()
        .all(|&(reg, bit)| cpld.shadow(reg) & bit != 0)
}

/// The bring-up up to the radio's first command: the power (`power`), the
/// BTUART into `slot`, the radio reset unless it just was; `None` once the
/// reason is on `out` (`slot` may hold the port even then: drop it).
#[inline(never)]
pub fn open_port(
    out: &mut dyn Write,
    steps: u32,
    gpio: &mut Gpio<Mmio>,
    cpld: &mut BoardCpld,
    power: Power,
    slot: &mut Option<Uart>,
) -> Option<()> {
    let rooms = match (
        TX_ROOMS[0].put_with(Room::new),
        TX_ROOMS[1].put_with(Room::new),
    ) {
        (Some(a), Some(b)) => Some([a, b]),
        _ => None,
    };
    open_port_with(out, steps, gpio, cpld, power, slot, rooms)
}

/// [`open_port`] sending by DMA from `rooms`, the caller's (the OS's are
/// in its RAM pool, R866: in the image's zeroed RAM their 4.3 KB took
/// rp-today past Game Mode's line); `None` sends by the CPU until a kept
/// sender is given back.
#[inline(never)]
pub fn open_port_with(
    out: &mut dyn Write,
    steps: u32,
    gpio: &mut Gpio<Mmio>,
    cpld: &mut BoardCpld,
    power: Power,
    slot: &mut Option<Uart>,
    rooms: Option<[&'static mut Room; 2]>,
) -> Option<()> {
    // 1. Power.
    let _ = writeln!(out, "step 1 of {steps}: power");
    let on = powered(cpld);
    let _ = writeln!(
        out,
        "  power bits and reset {}",
        if on { "all set" } else { "not all set" }
    );
    if !on {
        if power == Power::AsFound {
            let _ = writeln!(
                out,
                "  Bluetooth is off: the radio is not touched. Switch Bluetooth on in Windows Mobile before starting the run."
            );
            return None;
        }
        power_up(out, gpio, cpld);
    }
    // powered up just now: the power-up's own reset release and its 300 ms
    // are the radio's fresh start, so step 3 doesn't reset it again
    let fresh = !on || matches!(power, Power::Raised | Power::Reset);
    if on && power == Power::Raised {
        say_powered(out);
        light(gpio, true);
    }

    // 2. The port.
    let _ = writeln!(out, "step 2 of {steps}: the BTUART");
    let Some(bt) = rt::take_btuart() else {
        let _ = writeln!(out, "  the BTUART is taken");
        return None;
    };
    // as found (the X51v, 2026-12-09: no answer at any speed): the pins'
    // functions and directions, the 32 kHz clock's pin, OSCC
    {
        let _ = write!(out, "  as found:");
        for pin in [10u8, 42, 43, 44, 45] {
            let _ = write!(
                out,
                " GPIO{pin} fn {} {} {}",
                gpio.function(pin),
                if gpio.is_output(pin) { "out" } else { "in" },
                u8::from(gpio.read(pin))
            );
        }
        let _ = writeln!(out, ", OSCC 0x{:08X}", rt::oscc());
    }
    for (pin, f) in PINS {
        gpio.set_function(pin, f);
    }
    // made straight into the caller's place (the OS's slot: its framer is
    // 1 KB, never on the stack twice)
    *slot = Some(Uart {
        uart: PxaUart::new(bt),
        framer: Framer::default(),
        link: rp_drv_brf6150::ll::Link::new(),
        slept: 0,
        cts_wakes: 0,
        heard: 0,
        last: [([0; 12], 0); 4],
        ready: None,
        card: None,
        fat: &mut [],
        board: None,
        rx: None,
        // sends by DMA when the channel and its buffers are free
        tx: match rooms {
            Some(r) => rt::take_dma(rp_hal_pxa27x::dma_map::BTUART)
                .map(|dma| DmaTx::new(dma, BTUART_TX, r)),
            None => None,
        },
        watch: (0, 0),
        looked: 0,
        gap_us: 0,
        stuck: 0,
        held_ms: 0,
        baud: BAUD,
        credits: 1,
        gated: false,
        held: [0; HELD],
        held_len: 0,
        spent_at: 0,
        cmd_held: 0,
        cmd_forced: 0,
    });
    let port = slot.as_mut()?;
    let _ = port.serial(BAUD, true);
    let _ = writeln!(
        out,
        "  {BAUD} baud, 8N1, flow control, FIFO on, sends by {}",
        if port.tx.is_some() {
            "DMA (channel 5)"
        } else {
            "the CPU"
        }
    );

    // 3. The radio's version.
    let _ = writeln!(out, "step 3 of {steps}: the radio's version");
    // The radio reset by its own line (CPLD 0x18 bit 0, active low,
    // bluetooth.md: Dell's power-down holds it, its power-up releases it
    // and waits 300 ms), its power left as found: Windows Mobile's radio
    // answered nothing at any speed (the X51v, 2026-12-09), and after a
    // reset a BRF6150 speaks at 115,200, awake.
    //
    // Iterate (quality audit C113): this reset is for a radio found on (the
    // one Windows Mobile left mute); the OS's first build ran it after
    // Dell's power-up too, which had just released the reset, so a switch
    // on waited 610 ms of its 0.7 s twice over. A radio powered up this run
    // starts fresh already: one reset, not two, the same state.
    if fresh {
        let _ = writeln!(
            out,
            "  the radio just reset ({}): not reset again",
            if power == Power::Reset {
                "found on, the loop going on meanwhile"
            } else {
                "by the power-up"
            }
        );
    } else {
        reset_hold(cpld);
        rt::delay_us(RESET_HOLD_MS * 1000);
        reset_release(cpld);
        rt::delay_us(RESET_MS * 1000);
        let _ = writeln!(
            out,
            "  the radio reset (CPLD 0x18 bit 0 held 10 ms), {RESET_MS} ms"
        );
    }
    Some(())
}

/// Steps 1 to 3 of the bring-up into `slot`: the power (`power`), the
/// BTUART, the radio reset and its version read; the path of TI's script
/// for that version, or `None` once the reason is on `out` (`slot` may
/// hold the port even then: drop it). [`open_port`] and [`Find`] with
/// their waits sat out.
#[inline(never)]
pub fn bring_up_port(
    out: &mut dyn Write,
    steps: u32,
    gpio: &mut Gpio<Mmio>,
    cpld: &mut BoardCpld,
    power: Power,
    slot: &mut Option<Uart>,
) -> Option<Path> {
    open_port(out, steps, gpio, cpld, power, slot)?;
    let port = slot.as_mut()?;
    let mut find = Find::new();
    loop {
        match find.step(out, port) {
            Found::Waiting => rt::check_in(),
            Found::Script(path) => return Some(path),
            Found::Nothing => return None,
        }
    }
}

/// What a [`Find`]'s step came to.
pub enum Found {
    /// The radio's answer is waited for: call again.
    Waiting,
    /// Its version is known: the path of TI's script for it.
    Script(Path),
    /// No answer, or no version; the reason is on `out`.
    Nothing,
}

/// The radio's version being found, a step at a time (R805): HCI Reset at
/// the reset's 115,200 baud, or as Windows Mobile left it (921,600, awake
/// or in HCILL's sleep; harmless at each), the first answer wins, each try
/// logged; then the version asked. The caller waits its own way: the OS
/// goes on drawing (97 ms of its loop on the X51v, 2026-12-16).
pub struct Find {
    /// The try under way ([`TRIES`]); past the last: the version.
    at: usize,
    /// When its command went out; `None`: not yet.
    asked: Option<u32>,
    t0: u32,
}

impl Default for Find {
    fn default() -> Self {
        Self::new()
    }
}

impl Find {
    /// Not started.
    #[must_use]
    pub fn new() -> Self {
        Self {
            at: 0,
            asked: None,
            t0: rt::ticks(),
        }
    }

    /// The next command sent, or its answer looked for; never waits.
    #[inline(never)]
    pub fn step(&mut self, out: &mut dyn Write, port: &mut Uart) -> Found {
        let mut buf = [0u8; 260];
        let Some(asked) = self.asked else {
            if let Some(&(baud, asleep, flow)) = TRIES.get(self.at) {
                let _ = port.serial(baud, true);
                port.link = if asleep {
                    rp_drv_brf6150::ll::Link::asleep()
                } else {
                    rp_drv_brf6150::ll::Link::new()
                };
                port.uart.flow(flow);
                port.framer = Framer::default();
                while port.uart.read_byte().is_some() {}
            }
            // (a send refused is an answer that never comes)
            let _ = send_command(port, self.opcode(), &[]);
            self.asked = Some(rt::ticks());
            return Found::Waiting;
        };
        let r = match port.framed(&mut buf, 0) {
            Ok(Some(n)) => answer_to(&buf[..n], self.opcode()),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        };
        let r = match r {
            Some(r) => r,
            None if us_since(asked) < u64::from(ANSWER_MS) * 1000 => return Found::Waiting,
            None => Err(Error::Port),
        };
        self.asked = None;
        let Some(&(baud, asleep, flow)) = TRIES.get(self.at) else {
            return self.version(out, r);
        };
        let how = if asleep { "woken first" } else { "as found" };
        let fl = if flow { "flow" } else { "no flow" };
        let msr = port.uart.modem_status();
        let lsr = port.uart.line_status();
        let _ = writeln!(
            out,
            "  HCI Reset at {baud} baud, {fl}, {how}: {}; CTS {}, sent {}, sleep bytes {}",
            match r {
                Ok(_) => "answered",
                Err(Error::Port) => "no answer",
                Err(_) => "a wrong answer",
            },
            u8::from(msr & (1 << 4) != 0),
            if lsr & (1 << 6) != 0 {
                "all"
            } else {
                "not all (held)"
            },
            port.slept,
        );
        if r.is_ok() {
            self.at = TRIES.len();
        } else {
            self.at += 1;
            if self.at == TRIES.len() {
                let _ = writeln!(out, "  no answer to HCI Reset at any speed");
                return Found::Nothing;
            }
        }
        Found::Waiting
    }

    fn opcode(&self) -> u16 {
        if self.at < TRIES.len() {
            hci::RESET
        } else {
            hci::READ_LOCAL_VERSION
        }
    }

    /// The version's answer: which script is TI's for it.
    fn version(&self, out: &mut dyn Write, r: Result<&[u8], Error>) -> Found {
        let v = match r {
            Ok(v) if v.len() >= 8 => [v[0], v[3], v[4], v[5], v[6], v[7]],
            other => {
                let _ = writeln!(out, "  no version: {other:?}");
                return Found::Nothing;
            }
        };
        let maker = u16::from_le_bytes([v[2], v[3]]);
        let sub = u16::from_le_bytes([v[4], v[5]]);
        let (chip, major, minor) = script_numbers(sub);
        let _ = writeln!(
            out,
            "  HCI {}, LMP {}, maker {maker}, subversion 0x{sub:04X}: TIInit_{chip}_{major}_{minor}.bts, in {} us",
            v[0],
            v[1],
            us_since(self.t0)
        );
        let mut path = Path::new();
        let _ = write!(path, "{SCRIPT_DIR}TIInit_{chip}_{major}_{minor}.bts");
        Found::Script(path)
    }
}

/// Steps 4 and 5 of the bring-up: TI's script `file` (read from `path`)
/// checked whole, then run on `port`. `false` once the reason is on `out`.
/// [`SetUp`] with its waits sat out.
#[inline(never)]
pub fn bring_up_script(
    out: &mut dyn Write,
    port: &mut Uart,
    path: &str,
    file: &[u8],
    steps: u32,
) -> bool {
    let Some(mut s) = SetUp::new(out, path, file, steps) else {
        return false;
    };
    loop {
        if let Some(up) = s.step(out, port, file) {
            return up;
        }
        rt::check_in();
    }
}

/// The radio told it may sleep (R740), in builds with `RP_BT_SLEEP` until a
/// run on the X51v shows its links steady with it and the battery better:
/// no log of ours has ever counted one of its sleep bytes.
const SLEEP: Option<u16> = rp_drv_brf6150::sleep::timer(option_env!("RP_BT_SLEEP"));

/// Whether the next bring-up sends the sleep words, and whether the last one
/// had them all taken.
static MAY_SLEEP: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(SLEEP.is_some());
static SLEPT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The battery's run alone: from the next bring-up on the radio is told it may
/// sleep, or not (one build measures both, R679).
pub fn may_sleep(may: bool) {
    MAY_SLEEP.store(may, core::sync::atomic::Ordering::Relaxed);
}

/// Whether the radio took every sleep word at its last bring-up.
#[must_use]
pub fn slept_last() -> bool {
    SLEPT.load(core::sync::atomic::Ordering::Relaxed)
}

/// [`rp_drv_brf6150::sleep`]'s commands sent. A radio that refuses one
/// works on, awake, as before.
#[inline(never)]
fn let_it_sleep(out: &mut dyn Write, port: &mut Uart, timer: u16) {
    use rp_drv_brf6150::sleep;
    let mut buf = [0u8; 260];
    for (opcode, params) in sleep::commands(timer) {
        match ask_with(port, opcode, &params, &mut buf) {
            Ok(_) => {
                let _ = writeln!(out, "  sleep: {opcode:04X} taken");
            }
            Err(e) => {
                let _ = writeln!(out, "  sleep: {opcode:04X} refused ({e:?}): it stays awake");
                return;
            }
        }
    }
    SLEPT.store(true, core::sync::atomic::Ordering::Relaxed);
}

/// TI's script being run, a step at a time (R805).
pub struct SetUp {
    run: rp_drv_brf6150::Run,
    t0: u32,
}

impl SetUp {
    /// The script `file` (read from `path`) checked whole: nothing sent
    /// yet. `None` once the reason is on `out`.
    #[inline(never)]
    pub fn new(out: &mut dyn Write, path: &str, file: &[u8], steps: u32) -> Option<Self> {
        let script = match Script::parse(file) {
            Ok(s) => s,
            Err(e) => {
                let _ = writeln!(out, "  {path}: refused whole ({e:?}), nothing sent");
                return None;
            }
        };
        let _ = writeln!(
            out,
            "  {path}: {} bytes, {} actions, checked whole",
            file.len(),
            script.actions().count()
        );
        let _ = writeln!(out, "step 5 of {steps}: the script run");
        Some(Self {
            run: rp_drv_brf6150::Run::default(),
            t0: rt::ticks(),
        })
    }

    /// What can be done of the script `file` (the one [`Self::new`]
    /// checked) without waiting; `Some`: it ended, whether the radio is set
    /// up (the reason on `out` when not).
    #[inline(never)]
    pub fn step(&mut self, out: &mut dyn Write, port: &mut Uart, file: &[u8]) -> Option<bool> {
        let r = Script::parse(file).and_then(|script| {
            let now = (us_since(self.t0) / 1000) as u32;
            loop {
                match self.run.step(&script, port, Some(now))? {
                    Went::On => {}
                    w => return Ok(w),
                }
            }
        });
        match r {
            Ok(Went::Done(n)) => {
                let _ = writeln!(
                    out,
                    "  set up: {n} commands answered as the script waits, in {} us",
                    us_since(self.t0)
                );
                SLEPT.store(false, core::sync::atomic::Ordering::Relaxed);
                if let Some(timer) = SLEEP
                    && MAY_SLEEP.load(core::sync::atomic::Ordering::Relaxed)
                {
                    let_it_sleep(out, port, timer);
                }
                Some(true)
            }
            Ok(_) => None,
            Err(e) => {
                stopped(out, port, e, self.t0);
                Some(false)
            }
        }
    }
}

/// [`bring_up`] with the board's parts lent by the caller (the OS owns
/// them) and `scratch` for TI's script and FAT (at least 96 KiB, lent:
/// the OS powers the radio up again with the same). With `files`, TI's
/// script is read through them; else the card is taken here. The OS
/// calls the two halves itself ([`bring_up_port`], [`bring_up_script`]),
/// reading the script from its own shallower frame.
#[inline(never)]
pub fn bring_up_on(
    out: &mut dyn Write,
    steps: u32,
    gpio: &mut Gpio<Mmio>,
    cpld: &mut BoardCpld,
    scratch: &mut [u8],
    power: Power,
    files: Option<&mut dyn rp_bt::bonds::Keep>,
) -> Option<Uart> {
    let mut slot = None;
    let path = bring_up_port(out, steps, gpio, cpld, power, &mut slot)?;
    let port = slot.as_mut()?;
    // 4. TI's script from the card, checked whole.
    let _ = writeln!(out, "step 4 of {steps}: TI's script from the card");
    if scratch.len() < SCRIPT_ROOM + FAT_ROOM {
        let _ = writeln!(out, "  too little scratch memory");
        return None;
    }
    let (file, rest) = scratch.split_at_mut(SCRIPT_ROOM);
    let (fat, _) = rest.split_at_mut(FAT_ROOM);
    let got = match files {
        Some(f) => f.read(path.as_str(), file).ok_or("not on the card"),
        None => read_file(&mut port.card, path.as_str(), file, fat),
    };
    let len = match got {
        Ok(n) => n,
        Err(why) => {
            let _ = writeln!(out, "  {}: {why}", path.as_str());
            return None;
        }
    };
    if bring_up_script(out, port, path.as_str(), &file[..len], steps) {
        slot
    } else {
        None
    }
}

/// The script stopped: what the line did, and where the radio is now
/// (the X51v 2026-12-09: no answer to the first command after the
/// script's 921,600): its version asked at the new speed at once, after a
/// pause, then at the old one; harmless at each.
#[inline(never)]
fn stopped(out: &mut dyn Write, port: &mut Uart, e: Error, t0: u32) {
    let _ = writeln!(
        out,
        "  stopped: {e:?}, after {} us; CTS {}, {} bytes heard in all",
        us_since(t0),
        u8::from(port.uart.modem_status() & (1 << 4) != 0),
        port.heard
    );
    for (p, n) in port.last {
        if n != 0 {
            let _ = write!(out, "  heard {n} bytes:");
            for b in &p[..n.min(12)] {
                let _ = write!(out, " {b:02X}");
            }
            let _ = writeln!(out);
        }
    }
    let mut buf = [0u8; 260];
    for (baud, pause) in [(921_600u32, 0u32), (921_600, 50), (BAUD, 0)] {
        let _ = port.serial(baud, true);
        port.framer = Framer::default();
        port.delay(pause);
        while port.uart.read_byte().is_some() {
            port.heard += 1;
        }
        let before = port.heard;
        let r = ask(port, hci::READ_LOCAL_VERSION, &mut buf);
        let _ = writeln!(
            out,
            "  version at {baud} baud after {pause} ms: {}; CTS {}, {} bytes heard",
            match r {
                Ok(_) => "answered",
                Err(Error::Port) => "no answer",
                Err(_) => "a wrong answer",
            },
            u8::from(port.uart.modem_status() & (1 << 4) != 0),
            port.heard - before
        );
    }
}

/// A path built on the stack (TI's script's, named by the radio's
/// version).
pub struct Path {
    b: [u8; 64],
    n: usize,
}

impl Path {
    const fn new() -> Self {
        Self { b: [0; 64], n: 0 }
    }
    /// The path.
    #[must_use]
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

impl Write for Path {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let to = self
            .b
            .get_mut(self.n..self.n + s.len())
            .ok_or(core::fmt::Error)?;
        to.copy_from_slice(s.as_bytes());
        self.n += s.len();
        Ok(())
    }
}

/// The card taken and started, and where its first partition begins. Apart
/// from [`with_card`]: the frame it is made in, a kilobyte and more, is gone
/// again before the volume is mounted and read on top.
#[inline(never)]
fn start_card(card: &mut Option<(Sd, u32)>, fat: &mut [u8]) -> Result<(), &'static str> {
    let (mmc, dma) = (
        rt::take_mmc().ok_or("no SD controller")?,
        rt::take_dma(rp_hal_pxa27x::dma_map::SD).ok_or("no DMA channel")?,
    );
    let mut sd = SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ))
        .map_err(|_| "no SD card")?;
    let block = fat
        .first_chunk_mut::<{ rp_drv_sdcard::BLOCK }>()
        .ok_or("no room for a sector")?;
    sd.read(0, block).map_err(|_| "card read")?;
    let start = mbr_partitions(block)
        .and_then(|p| p[0])
        .map_or(0, |p| p.start);
    *card = Some((sd, start));
    Ok(())
}

/// `f` with the card's volume mounted (the card taken on first use: the
/// controller can be taken only once a run, so [`Uart`] keeps it).
fn with_card<R>(
    card: &mut Option<(Sd, u32)>,
    fat: &mut [u8],
    f: impl FnOnce(&mut AnyVolume<Fed<'_>>, &mut [u8]) -> Result<R, &'static str>,
) -> Result<R, &'static str> {
    if card.is_none() {
        start_card(card, fat)?;
    }
    let Some((sd, start)) = card.as_mut() else {
        return Err("no SD card");
    };
    let mut vol = AnyVolume::mount(Fed(sd), *start).map_err(|_| "not FAT or exFAT")?;
    f(&mut vol, fat)
}

/// The SD card as the bond store's files (ADR-0033 R6): [`Uart::card`].
pub struct Card<'a> {
    card: &'a mut Option<(Sd, u32)>,
    fat: &'a mut [u8],
}

impl Card<'_> {
    /// The file at `path` handed to `each` piece by piece as the card
    /// reads it (a table too big to hold whole: the controller list);
    /// false if it isn't there or the card can't be read.
    pub fn stream(&mut self, path: &str, each: &mut dyn FnMut(&[u8])) -> bool {
        with_card(self.card, self.fat, |vol, fat| {
            vol.read_back(path, fat, &mut |piece| each(piece))
                .map_err(|_| "not on the card")
        })
        .is_ok()
    }
}

impl rp_bt::bonds::Keep for Card<'_> {
    fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize> {
        read_file(self.card, path, buf, self.fat).ok()
    }

    fn write(&mut self, path: &str, data: &[u8]) -> bool {
        with_card(self.card, self.fat, |vol, fat| {
            vol.put(path, data, fat).map_err(|_| "card write")?;
            Ok(())
        })
        .is_ok()
    }
}

/// The file at `path` on the SD card into `buf`: its length, or why not.
#[inline(never)]
fn read_file(
    card: &mut Option<(Sd, u32)>,
    path: &str,
    buf: &mut [u8],
    fat: &mut [u8],
) -> Result<usize, &'static str> {
    with_card(card, fat, |vol, fat| read_into(vol, path, buf, fat))
}

/// The file at `path` on a mounted volume into `buf`.
fn read_into(
    vol: &mut AnyVolume<Fed<'_>>,
    path: &str,
    buf: &mut [u8],
    fat: &mut [u8],
) -> Result<usize, &'static str> {
    let mut have = 0usize;
    let mut fits = true;
    vol.read_back(path, fat, &mut |piece| {
        let end = have + piece.len();
        match buf.get_mut(have..end) {
            Some(to) => {
                to.copy_from_slice(piece);
                have = end;
            }
            None => fits = false,
        }
    })
    .map_err(|_| "not on the card (tools/romdump extract takes it from your ROM)")?;
    if fits {
        Ok(have)
    } else {
        Err("larger than any TI script: refused")
    }
}
