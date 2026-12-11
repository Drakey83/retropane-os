//! The device half: the BTUART as the driver's port, the radio reset and
//! found, TI's script from the card (each proven on the X51v by
//! `rp-btstart`, kit os-0014, 2026-12-09).

use core::fmt::Write;

use rp_drv_brf6150::{Error, Framer, Port, Script, hci, run, script_numbers};
use rp_drv_cpld::Cpld;
use rp_drv_pxa_gpio::Gpio;
use rp_drv_pxa_mmc::PxaMmc;
use rp_drv_pxa_uart::PxaUart;
use rp_drv_sdcard::{SdCard, mbr_partitions};
use rp_fat::AnyVolume;
use rp_hal_api::{BlockDevice, BlockError, DmaEngine, Width};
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

/// A send buffer's bytes: a packet of the BTUART's longest (an HCI command
/// is 260, an ACL piece the radio's 339 plus five; longer ones go by the
/// CPU).
const TX_ROOM: usize = 512;

/// The two send buffers, on cache lines (the DMA controller reads memory).
#[repr(C, align(32))]
pub struct TxRoom([[u8; TX_ROOM]; 2]);

/// The two send buffers' place (taken once: the OS's or the test image's
/// one port).
static TX_ROOMS: rt::Slot<TxRoom> = rt::Slot::new();

/// The two send buffers, once.
fn tx_room() -> Option<&'static mut TxRoom> {
    TX_ROOMS.put_with(|| TxRoom([[0; TX_ROOM]; 2]))
}

/// The BTUART's FIFO as the DMA controller sees it: transmit request 5
/// (DRCMR5), the THR at the port's physical base, a byte at a time.
const BTUART_TX: rp_hal_api::Port = rp_hal_api::Port {
    request: 5,
    addr: 0x4020_0000,
    width: Width::Byte,
};

/// Sends waiting on the DMA, at most this long (a 512-byte packet takes
/// 5.6 ms at 921,600 baud; the radio holding CTS longer is a fault).
const TX_WAIT_US: u64 = 200_000;

/// The BTUART's sends by DMA (roadmap M7a, docs/hw/bluetooth.md): a packet
/// copied into one buffer and handed to the channel, the next copied into
/// the other and queued behind it, so a sender waits only with both in
/// flight. Dell's `BTUartDMA.dll` sends the same way (a finding); its
/// receive side by DMA isn't taken (the polled FIFO keeps up).
pub struct Tx {
    dma: Dma,
    room: &'static mut TxRoom,
    /// The buffer the channel sends now.
    busy: Option<u8>,
    /// The buffer waiting behind it, and its length.
    queued: Option<(u8, u16)>,
    /// Packets sent by DMA.
    pub sent: u32,
    /// Channel faults (bus errors, stalls, a send it refused).
    pub faults: u32,
}

impl Tx {
    /// The channel's finished send retired and the queued one started.
    /// False on a bus error (the queued one dropped).
    fn poll(&mut self) -> bool {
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
        let buf = &self.room.0[usize::from(i)][..n];
        if self.dma.arm_to_device(BTUART_TX, buf) {
            self.busy = Some(i);
            self.sent += 1;
        } else {
            self.faults += 1;
        }
    }

    /// Every send finished (bounded): before the CPU writes a byte
    /// itself, a speed change, or a reset. False if the channel stalled
    /// (stopped, its bytes counted lost).
    fn flush(&mut self) -> bool {
        let t0 = rt::ticks();
        while self.busy.is_some() || self.queued.is_some() {
            if !self.poll() {
                return false;
            }
            if us_since(t0) > TX_WAIT_US {
                self.dma.abort();
                self.busy = None;
                self.queued = None;
                self.faults += 1;
                return false;
            }
        }
        true
    }

    /// `bytes` sent: started at once or queued behind the one in flight,
    /// waiting (bounded) only with both buffers in use.
    fn send(&mut self, bytes: &[u8]) -> bool {
        let t0 = rt::ticks();
        loop {
            if !self.poll() {
                return false;
            }
            if self.queued.is_none() {
                break;
            }
            if us_since(t0) > TX_WAIT_US {
                return self.flush();
            }
        }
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
    /// Every byte read from the line.
    pub heard: u32,
    /// The last packets handed on (their first 12 bytes and length), for
    /// the diagnostics.
    pub last: [([u8; 12], usize); 4],
    /// A whole packet framed by [`drain`](Self::drain) and still in the
    /// framer, handed on by the next [`framed`](Self::framed).
    ready: Option<usize>,
    /// The SD card, kept after TI's script was read, and FAT's scratch.
    card: Option<(Sd, u32)>,
    fat: &'static mut [u8],
    /// The board's parts, kept when [`bring_up`] powered the radio up
    /// itself, for [`leave_as_found`](Self::leave_as_found).
    board: Option<(Gpio<Mmio>, BoardCpld)>,
    /// The sends by DMA, when the channel and its buffers were free
    /// (else every byte by the CPU).
    pub tx: Option<Tx>,
}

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
        self.uart.init(BAUD);
        self.uart.fifo(true);
        self.uart.flow(true);
        self.uart.dma(self.tx.is_some());
        self.link = rp_drv_brf6150::ll::Link::new();
        self.framer = Framer::default();
        self.ready = None;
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
        }
    }

    /// The bytes waiting read until a whole packet is framed (its length,
    /// left in the framer) or none are left; sleep bytes answered.
    fn next(&mut self) -> Result<Option<usize>, Error> {
        while let Some(b) = self.uart.read_byte() {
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
                return Ok(Some(n));
            }
        }
        Ok(None)
    }

    /// Every DMA send finished before the CPU writes to the FIFO itself
    /// (the two would interleave) or the line changes.
    fn flush_tx(&mut self) {
        if let Some(t) = self.tx.as_mut() {
            t.flush();
        }
    }

    /// What already waits on the line read before a send, so a sleep
    /// notice the radio sent while nobody listened (a long computation:
    /// the generator's 2 s) is answered before the send wakes it, as
    /// HCILL asks and Linux's TI driver does; a packet found on the way is
    /// kept for the next [`framed`](Self::framed). Without it the send
    /// crossed the radio's sleep (R669's keyboard run: the connection's
    /// answer was lost).
    fn drain(&mut self) -> Result<(), Error> {
        // a queued send started as soon as the one before it ends
        if let Some(t) = self.tx.as_mut() {
            t.poll();
        }
        if self.ready.is_none() {
            self.ready = self.next()?;
        }
        Ok(())
    }

    /// The packet in the framer copied out and noted.
    fn hand_on(&mut self, n: usize, out: &mut [u8]) -> usize {
        let p = self.framer.packet();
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
                    self.uart.write_byte(b);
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

impl Port for Uart {
    fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.awake()?;
        if bytes.len() <= TX_ROOM
            && let Some(t) = self.tx.as_mut()
        {
            return if t.send(bytes) && self.uart.is_alive() {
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

    fn packet(&mut self, out: &mut [u8], ms: u32) -> Result<usize, Error> {
        self.framed(out, ms)?.ok_or(Error::Port)
    }

    fn serial(&mut self, baud: u32, flow: bool) -> Result<(), Error> {
        // the bytes sent at the old speed first
        self.flush_tx();
        self.uart.init(baud);
        self.uart.fifo(true);
        self.uart.flow(flow);
        self.uart.dma(self.tx.is_some());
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
    let mut c = [0u8; 260];
    let n = rp_drv_brf6150::command(opcode, params, &mut c).ok_or(Error::Port)?;
    port.send(&c[..n])?;
    for _ in 0..8 {
        let n = port.packet(buf, ANSWER_MS)?;
        // 04 0E len credit opcode(2) status ...
        if n >= 7
            && buf[0] == rp_drv_brf6150::h4::EVENT
            && buf[1] == hci::EV_COMMAND_COMPLETE
            && u16::from_le_bytes([buf[4], buf[5]]) == opcode
        {
            if buf[6] != 0 {
                return Err(Error::Answer {
                    opcode,
                    event: buf[1],
                    status: buf[6],
                });
            }
            return Ok(&buf[7..n]);
        }
    }
    Err(Error::Port)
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
}

/// Dell's power-up (`BTuartDMA.dll`, bluetooth.md "The radio's power-up
/// and power-down", static): the BTUART's clock, the two power stages, the
/// 32 kHz slow clock out on GPIO10, the UART's pins, the reset released,
/// each with Dell's wait.
#[inline(never)]
pub fn power_up(out: &mut dyn Write, gpio: &mut Gpio<Mmio>, cpld: &mut BoardCpld) {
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
    // Dell's 300 ms kept whole, the radio's CTS (GPIO 44, low = ready to
    // take bytes) read each millisecond meanwhile: when it first shows
    // ready is what a shorter wait would be measured against (quality
    // audit C113), without changing the wait itself
    let mut ready = None;
    for ms in 0..300u32 {
        if ready.is_none() && gpio.levels()[1] & 1 << (44 - 32) == 0 {
            ready = Some(ms);
        }
        rt::delay_us(1_000);
    }
    let _ = writeln!(
        out,
        "  powered up by Dell's sequence: CPLD 0x16 bit 3, 0x10 bit 2, the 32 kHz clock out (OSCC 0x{:08X}), 0x18 bit 0",
        rt::oscc()
    );
    match ready {
        Some(ms) => {
            let _ = writeln!(
                out,
                "  its CTS showed ready {ms} ms after the reset's release (Dell waits 300)"
            );
        }
        None => {
            let _ = writeln!(out, "  its CTS never showed ready in Dell's 300 ms");
        }
    }
}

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
    rt::delay_us(50_000);
}

/// Whether the radio's power bits and reset are all set.
#[must_use]
pub fn powered(cpld: &BoardCpld) -> bool {
    POWER_BITS
        .iter()
        .all(|&(reg, bit)| cpld.shadow(reg) & bit != 0)
}

/// Steps 1 to 3 of the bring-up into `slot`: the power (`power`), the
/// BTUART, the radio reset and its version read; the path of TI's script
/// for that version, or `None` once the reason is on `out` (`slot` may
/// hold the port even then: drop it).
#[inline(never)]
pub fn bring_up_port(
    out: &mut dyn Write,
    steps: u32,
    gpio: &mut Gpio<Mmio>,
    cpld: &mut BoardCpld,
    power: Power,
    slot: &mut Option<Uart>,
) -> Option<Path> {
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
    let fresh = !on;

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
        heard: 0,
        last: [([0; 12], 0); 4],
        ready: None,
        card: None,
        fat: &mut [],
        board: None,
        // sends by DMA when the channel and its buffers are free
        tx: match (rt::take_dma(rp_hal_pxa27x::dma_map::BTUART), tx_room()) {
            (Some(dma), Some(room)) => Some(Tx {
                dma,
                room,
                busy: None,
                queued: None,
                sent: 0,
                faults: 0,
            }),
            _ => None,
        },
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
            "  the radio just reset by the power-up: not reset again"
        );
    } else {
        cpld.clear(RESET_REG, RESET_BIT);
        rt::delay_us(10_000);
        cpld.set(RESET_REG, RESET_BIT);
        rt::delay_us(300_000);
        let _ = writeln!(
            out,
            "  the radio reset (CPLD 0x18 bit 0 held 10 ms), 300 ms"
        );
    }
    let mut buf = [0u8; 260];
    let t0 = rt::ticks();
    // The radio at the reset's 115,200 baud, or as Windows Mobile left it
    // (921,600, awake or in HCILL's sleep); HCI Reset is harmless at each;
    // the first answer wins, each try logged.
    let mut answered = None;
    for (baud, asleep, flow) in TRIES {
        let _ = port.serial(baud, true);
        port.link = if asleep {
            rp_drv_brf6150::ll::Link::asleep()
        } else {
            rp_drv_brf6150::ll::Link::new()
        };
        port.uart.flow(flow);
        port.framer = Framer::default();
        while port.uart.read_byte().is_some() {}
        let how = if asleep { "woken first" } else { "as found" };
        let fl = if flow { "flow" } else { "no flow" };
        let msr = port.uart.modem_status();
        let r = ask(port, hci::RESET, &mut buf);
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
            answered = Some(baud);
            break;
        }
    }
    if answered.is_none() {
        let _ = writeln!(out, "  no answer to HCI Reset at any speed");
        return None;
    }
    let v = match ask(port, hci::READ_LOCAL_VERSION, &mut buf) {
        Ok(v) if v.len() >= 8 => [v[0], v[3], v[4], v[5], v[6], v[7]],
        other => {
            let _ = writeln!(out, "  no version: {other:?}");
            return None;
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
        us_since(t0)
    );
    let mut path = Path::new();
    let _ = write!(path, "{SCRIPT_DIR}TIInit_{chip}_{major}_{minor}.bts");
    Some(path)
}

/// Steps 4 and 5 of the bring-up: TI's script `file` (read from `path`)
/// checked whole, then run on `port`. `false` once the reason is on `out`.
#[inline(never)]
pub fn bring_up_script(
    out: &mut dyn Write,
    port: &mut Uart,
    path: &str,
    file: &[u8],
    steps: u32,
) -> bool {
    let script = match Script::parse(file) {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(out, "  {}: refused whole ({e:?}), nothing sent", path);
            return false;
        }
    };
    let _ = writeln!(
        out,
        "  {}: {} bytes, {} actions, checked whole",
        path,
        file.len(),
        script.actions().count()
    );

    // 5. The script run.
    let _ = writeln!(out, "step 5 of {steps}: the script run");
    let t0 = rt::ticks();
    match run(&script, port) {
        Ok(n) => {
            let _ = writeln!(
                out,
                "  set up: {n} commands answered as the script waits, in {} us",
                us_since(t0)
            );
            true
        }
        Err(e) => {
            stopped(out, port, e, t0);
            false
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

/// `f` with the card's volume mounted (the card taken on first use: the
/// controller can be taken only once a run, so [`Uart`] keeps it).
fn with_card<R>(
    card: &mut Option<(Sd, u32)>,
    fat: &mut [u8],
    f: impl FnOnce(&mut AnyVolume<Fed<'_>>, &mut [u8]) -> Result<R, &'static str>,
) -> Result<R, &'static str> {
    {
        if card.is_none() {
            let (mmc, dma) = (
                rt::take_mmc().ok_or("no SD controller")?,
                rt::take_dma(rp_hal_pxa27x::dma_map::SD).ok_or("no DMA channel")?,
            );
            let mut sd =
                SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ))
                    .map_err(|_| "no SD card")?;
            let block = fat
                .first_chunk_mut::<{ rp_drv_sdcard::BLOCK }>()
                .ok_or("no room for a sector")?;
            sd.read(0, block).map_err(|_| "card read")?;
            let start = mbr_partitions(block)
                .and_then(|p| p[0])
                .map_or(0, |p| p.start);
            *card = Some((sd, start));
        }
        let Some((sd, start)) = card.as_mut() else {
            return Err("no SD card");
        };
        let mut vol = AnyVolume::mount(Fed(sd), *start).map_err(|_| "not FAT or exFAT")?;
        f(&mut vol, fat)
    }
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
