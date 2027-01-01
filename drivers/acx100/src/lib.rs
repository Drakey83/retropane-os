//! TI ACX100 (TNETW1100B) Wi-Fi: the host window, the firmware's check and
//! download, the chip's start and its command mailbox (Phase 6, R569).
//!
//! Written from `docs/hw/acx100.md` (Windows Mobile's driver read for facts,
//! acx-mac80211's names cross-checked, nothing copied). Every step's
//! confidence is that page's: **Likely** where both sources agree, a
//! **Claim** otherwise, until the X51v answers (R444's probe first).
//!
//! Rule 0, per step (vendor way; ours; why it wins):
//! - **The window.** Windows Mobile reads every offset below `0x400` straight
//!   in the window, acx-mac80211 only below `0x20`; which the X51v needs is
//!   R444's question. Ours takes the bound as a setting ([`Window::new`]),
//!   so the device's answer is one number, never a rewrite.
//! - **The firmware.** Windows Mobile sums the image as it streams it and
//!   fails late, the chip already half-written. Ours checks the whole file
//!   ([`Image::parse`]: the checksum and the length) before a byte reaches
//!   the chip (security first: a damaged or foreign file is refused whole).
//! - **The download.** Windows Mobile writes and never reads back;
//!   acx-mac80211 reads back and rewrites up to five times. Ours reads the
//!   block back once and compares it word for word, rewriting only on a
//!   mismatch and at most [`DOWNLOAD_TRIES`] times: a torn write found at
//!   the download, not as a silent failure at RADIOINIT later.
//! - **The rings** (acx100.md "Receive and transmit"). Windows Mobile reads
//!   a descriptor byte by byte, four register accesses each; ours reads its
//!   52 bytes in one auto-increment block ([`Window::rx_take`]) and writes
//!   the control byte alone, about a ninth of the bus accesses.
//! - **Every wait is bounded and reads for a missing chip** (`0xFFFFFFFF`
//!   from the window: the card's bus with nothing driving it), so a chip
//!   that is off or gone is an error at once, never a hang.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::RegisterBus;

pub mod frame;
pub mod join;
pub mod ratectl;

/// Register offsets in the chip's space (acx100.md "Checked against
/// acx-mac80211": Likely where named there).
pub mod reg {
    /// Soft reset: bit 0 (Windows Mobile's reset pulse).
    pub const SOFT_RESET: u32 = 0x00;
    /// Chip memory: the slave address (Likely).
    pub const SLV_MEM_ADDR: u32 = 0x14;
    /// Chip memory: the slave data word (Windows Mobile's driver; Claim).
    pub const SLV_MEM_DATA: u32 = 0x18;
    /// Chip memory: the slave control (Likely): [`AUTO_INCREMENT`] steps
    /// the address by itself.
    pub const SLV_MEM_CTL: u32 = 0x1C;
    /// Chip memory: the slave end control, cleared before a block (Likely).
    pub const SLV_END_CTL: u32 = 0x20;
    /// FEMR (Likely).
    pub const FEMR: u32 = 0x34;
    /// The interrupt trigger: bit 0 rings the command mailbox (Likely).
    pub const INT_TRIGGER: u32 = 0x7C;
    /// The interrupt mask (Likely).
    pub const IRQ_MASK: u32 = 0x98;
    /// The interrupt status (Likely).
    pub const IRQ_STATUS: u32 = 0xA4;
    /// The interrupt acknowledge (Likely).
    pub const IRQ_ACK: u32 = 0xAC;
    /// GPIO direction, a 1 an output (the firmware's own name for the
    /// block at `0xFFFF0290`: its combo mode writes `0x1E` here; Likely).
    pub const GPIO_OE: u32 = 0x290;
    /// GPIO in (the firmware reads bit 1 here, `FUN_00006aee`; Likely).
    pub const GPIO_IN: u32 = 0x294;
    /// GPIO out: bit 9 set before and after the start (Likely).
    pub const GPIO_OUT: u32 = 0x298;
    /// [`GPIO_OUT`]'s pin the firmware's main loop blinks (`FUN_00006db8`,
    /// the pin its EEPROM names at `0xA9F8`): held high while idle, and
    /// switched every half second there was traffic, unless the option
    /// word's bit 8 stops it. The X51v's green light (Likely: acx100.md).
    pub const LIGHT: u32 = 0x20;
    /// Cleared at bit 9 with [`GPIO_OUT`]'s set (Windows Mobile's; Claim).
    pub const GPIO_2A0: u32 = 0x2A0;
    /// The command mailbox's address in chip memory (Likely).
    pub const CMD_MAILBOX: u32 = 0x2A4;
    /// The info mailbox's address in chip memory (Likely).
    pub const INFO_MAILBOX: u32 = 0x2A8;
    /// EEPROM start: bit 0 (Likely).
    pub const EE_START: u32 = 0x2D0;
    /// The embedded CPU's control: bit 0 holds it (Likely).
    pub const ECPU_CTL: u32 = 0x2D8;
    /// Written `0x10000` at the end of the reset (Windows Mobile's; Claim).
    pub const RESET_808: u32 = 0x808;
    /// The chip's ID (Windows Mobile's driver reads it here).
    pub const ID: u32 = 0x900;
}

/// The ID an ACX100 answers ([`reg::ID`]; TI's vendor ID `0x104C` low).
pub const ACX100_ID: u32 = 0x8400_104C;
/// [`reg::SLV_MEM_CTL`]'s auto-increment.
pub const AUTO_INCREMENT: u32 = 0x10000;
/// IRQ status: the firmware is up after the start.
pub const IRQ_FW_READY: u32 = 0x4000;
/// IRQ status: a command finished.
pub const IRQ_CMD_DONE: u32 = 0x200;
/// The status bits this driver serves by polling the rings (receive
/// `0x0001`, `0x0008`, overflow `0x0800`, FCS threshold `0x8000`;
/// transmit done `0x0002`), acknowledged as served, as Windows Mobile's
/// ISR acknowledges every bit it reads (acx100.md "The interrupt
/// dispatcher"). Left set, the firmware stopped taking commands on the
/// X51v (kit os-0014, 2026-12-09: ENABLE_TX's status still 0 after 11 s,
/// status `0x0003` pending).
pub const IRQ_SERVED: u32 = 0x0001 | 0x0002 | 0x0008 | 0x0800 | 0x8000;
/// What a read of a chip that is off or gone returns.
pub const GONE: u32 = 0xFFFF_FFFF;
/// Waits for the firmware after the start (Windows Mobile's 20,000).
pub const START_WAITS: u32 = 20_000;
/// Waits a block read's address may lag the reads (Windows Mobile's 100).
pub const LAG_WAITS: u32 = 100;
/// Waits per unit of a command's timeout (Windows Mobile's 200).
pub const CMD_WAITS_PER_UNIT: u32 = 200;
/// Times a download is written before it is given up.
pub const DOWNLOAD_TRIES: u32 = 3;

/// The window's address/data pair: the chip's address to `+4`, its value
/// at `+8` (Likely: both sources).
const PAIR_ADDR: usize = 4;
const PAIR_DATA: usize = 8;

/// The commands this driver sends (acx100.md "Every command named": both
/// sources agree, Likely).
pub mod cmd {
    /// Reads a setting back.
    pub const INTERROGATE: u16 = 0x01;
    /// Sets a setting.
    pub const CONFIGURE: u16 = 0x02;
    /// Receive on, on a channel.
    pub const ENABLE_RX: u16 = 0x03;
    /// Transmit on, on a channel.
    pub const ENABLE_TX: u16 = 0x04;
    /// A scan.
    pub const SCAN: u16 = 0x08;
    /// Ends a scan.
    pub const STOP_SCAN: u16 = 0x09;
    /// Joins a network.
    pub const JOIN: u16 = 0x0B;
    /// The radio asleep for its upload.
    pub const SLEEP: u16 = 0x0F;
    /// The radio awake again.
    pub const WAKE: u16 = 0x10;
    /// The firmware's memory set up (ACX100).
    pub const INIT_MEMORY: u16 = 0x12;
    /// The radio's firmware started.
    pub const RADIOINIT: u16 = 0x18;
}

/// Information types read with [`cmd::INTERROGATE`] and set with
/// [`cmd::CONFIGURE`] (acx100.md "The memory map and the queues").
pub mod ie {
    /// The firmware's memory map: 40 bytes (Likely: both sources).
    pub const MEMORY_MAP: u16 = 0x0008;
    /// The memory map's length.
    pub const MEMORY_MAP_LEN: u16 = 0x28;
    /// The queue configuration, written by the host (Likely).
    pub const QUEUE_CONFIG: u16 = 0x0003;
    /// The pool's block size (`FUN_024f1b94`, 2 bytes): the host's to
    /// choose; Windows Mobile sends its setting at the rings' start.
    pub const BLOCK_SIZE: u16 = 0x0004;
    /// The memory pools' split (Windows Mobile's `FUN_024f1a0c`: 20
    /// bytes).
    pub const MEMORY_CONFIG: u16 = 0x0005;
    /// WEP's options (`FUN_024f2624`: 4 bytes).
    pub const WEP_OPTIONS: u16 = 0x0007;
    /// Rate fallback: one byte, sent with a length of 2 as Windows Mobile
    /// sends it (`FUN_024f1e0c`; acx-mac80211's name, Likely).
    pub const RATE_FALLBACK: u16 = 0x0006;
    /// The firmware's option word, 4 bytes (`FUN_024f246c`;
    /// acx-mac80211's FEATURE_CONFIG, Likely).
    pub const FEATURE_CONFIG: u16 = 0x0015;
    /// The receive configuration, two 16-bit words (`FUN_024f1bf8`;
    /// acx-mac80211's RXCONFIG, Likely).
    pub const RX_CONFIG: u16 = 0x0010;
    /// The station's own address, 6 bytes, last byte first
    /// (`FUN_024f1c70`: copied from the address's end; acx-mac80211's
    /// DOT11_STATION_ID, Likely).
    pub const STATION_ID: u16 = 0x1001;
}

/// The firmware's own scan, as Windows Mobile runs it (acx100.md "The
/// firmware's scan"; `FUN_024e05e4`, `FUN_024f3610`, `FUN_024f8ef8`).
pub mod scan {
    /// The receive configuration Windows Mobile sets before a scan
    /// (`FUN_024f06d8(.., 0x10, 0xED4)`, then `FUN_024f1bf8`).
    pub const RX_CONFIG: [u16; 2] = [0x0010, 0x0ED4];
    /// The station's filter once associated: the firmware's own words
    /// (read back when the host never sets them, wifistart-111), set by
    /// the host so the word the firmware keeps for it (`0x9F08`) is known.
    /// The first word `0x10` takes only frames to this station's address
    /// (and broadcasts); the second, by acx-mac80211's names (Claim):
    /// association `0x800`, authentication `0x400`, beacons `0x200`,
    /// contention-free `0x100`, data `0x40`, management `0x10`, probe
    /// requests `0x8`. Unfiltered, a busy channel's every frame filled the
    /// 16-descriptor ring in under a second and the firmware stopped
    /// (wifistart-28).
    pub const RX_FILTER: [u16; 2] = [0x2810, 0x0F58];
    /// The second word once joined and quiet (R1151): only what the host
    /// serves then, association `0x800`, authentication `0x400`, data
    /// `0x40` and management `0x10`. Beacons `0x200`, contention-free
    /// `0x100` and probe requests `0x8` are left out: Windows Mobile drops
    /// beacons too once associated (`0xCD0`, `FUN_024f0994`), ours kept
    /// them, every network's on the channel, about 100 a second read
    /// through the card's window by the processor.
    pub const RX_JOINED: u16 = 0x0C50;
    /// The action window (R660, wifistart-122..125): this MAC (2002)
    /// passes no action frame (subtype 13, PMF's SA Query among them)
    /// unless promiscuous (first word `0x0008`, acx-mac80211's name,
    /// Claim): the access point's queries and answers were lost without
    /// it and arrived with it. `0x0020` keeps it to our network (358
    /// frames in 2 s against 521 wide open and 237 shut, wifistart-124).
    /// Opened only for an SA Query exchange, which our own query or
    /// association starts, then [`RX_FILTER`] again: the battery pays for
    /// it seconds at a time, not always.
    pub const ACTION_WINDOW: [u16; 2] = [0x2838, 0x0F58];
    /// The probe request template's command and its fixed parameter
    /// size (`FUN_024f3228`: 0x5E bytes, a 16-bit length then the frame).
    pub const PROBE_TEMPLATE: u16 = 0x16;
    /// Its parameters' size.
    pub const PROBE_TEMPLATE_LEN: usize = 0x5E;
    /// SCAN's flags word (`FUN_024f3610`: always `0x8000`).
    pub const FLAGS: u16 = 0x8000;
    /// The probes' rate, in 100 kbit/s (`FUN_024f074c`: type 2 gives
    /// 0x14, 2 Mbit/s, Windows Mobile's for both its scans).
    pub const RATE: u8 = 0x14;
    /// Active (probe requests from the template) and passive.
    pub const ACTIVE: u8 = 0;
    /// Listening only.
    pub const PASSIVE: u8 = 1;
    /// Each channel's time and the probe's delay (`FUN_024f8ef8`: 30 and
    /// 60, the firmware's units).
    pub const CHANNEL_TIME: u16 = 30;
    /// The probe's delay.
    pub const PROBE_DELAY: u16 = 60;
    /// The status bit a finished scan sets (acx100.md "The interrupt
    /// dispatcher").
    pub const DONE: u32 = 0x2000;
}

/// Sharing the air with Bluetooth (acx100.md "Sharing the air with
/// Bluetooth").
///
/// Rule 0. Windows Mobile turns the firmware's combo mode on, stops rate
/// fallback and fixes both contention windows at 15 whenever Bluetooth's
/// stack is open, though an idle Bluetooth radio only listens: Wi-Fi pays
/// for Bluetooth all the time it is switched on. Ours turns them on only
/// while Bluetooth is on the air (a link up, an inquiry or a page), and
/// the Bluetooth side is told the Wi-Fi channel by Bluetooth 1.2's own
/// channel map (`rp_drv_brf6150::coexist`), which Windows Mobile never
/// sends, so the two collide less while both are busy.
pub mod coexist {
    /// The option word's bit Windows Mobile always sets.
    pub const ALWAYS: u32 = 0x10;
    /// The option word's bits that keep the firmware's own encryption
    /// out of protected frames (the host seals and opens them: the
    /// ACX100's engine knows only WEP). Bit 6 sets `0x9DD9` bit 1, which
    /// the receive path (`FUN_00001744`) and the data send path
    /// (`FUN_00001adc`) test; bit 7 sets `0x9DD9` bit 2, which the send
    /// paths (`FUN_00002fc4`, `FUN_00002758`, `FUN_00003a14`) test (the
    /// handler at `0x65EC`). Clear, a protected frame is looked up for a
    /// chip key, and with none it is dropped on receive and refused on
    /// send with result `08` (wifistart-75: after WPA3's keys, nothing
    /// heard and 3 sends of 4 refused). The firmware's default (`0xD6`)
    /// and Windows Mobile's joined chip (`0x9DD9` = `06`) have both set.
    pub const HOST_CRYPTO: u32 = 0xC0;
    /// The option word's bit for Bluetooth on the air: the firmware's
    /// combo mode.
    pub const COMBO: u32 = 0x400;
    /// Rate fallback while Bluetooth is on the air: frames lost to its
    /// hops are not a weak link.
    pub const NO_FALLBACK: u8 = 0xFF;

    /// The firmware's option word (power save, bits 0-2, is not used by
    /// this driver yet; bit 5 follows a setting whose meaning is not
    /// found, left clear).
    pub const fn options(bt_on_air: bool) -> u32 {
        ALWAYS | HOST_CRYPTO | if bt_on_air { COMBO } else { 0 }
    }
}

/// The packet templates Windows Mobile reserves at bring-up
/// (`FUN_024ef01c`), each a command and its size (acx100.md's command
/// table: the parameters less the 2-byte size): probe request, null data,
/// probe response, beacon.
pub const TEMPLATES: [(u16, u16); 4] = [(0x16, 92), (0x15, 24), (0x14, 108), (0x13, 108)];
/// CONFIG_TIM, sent with its fixed 258 bytes of parameters.
pub const CONFIG_TIM: u16 = 0x0A;
/// The pool's block size this driver sets ([`ie::BLOCK_SIZE`], sent as
/// the rings are laid, where Windows Mobile sends its own): 256 bytes,
/// acx-mac80211's ACX100 value. Each block starts with a link word
/// ([`link`], [`CHAIN_END`]), so a block carries 252 bytes of a frame.
pub const BLOCK: u32 = 0x100;
/// A block's frame bytes, after its link word.
pub const BLOCK_ROOM: usize = (BLOCK - tx::FRAME_AT) as usize;
/// A chain's last block's word (Windows Mobile's `FUN_024f4edc` writes it
/// over the last block it takes; `FUN_024f5030` walks a chain to it).
pub const CHAIN_END: u32 = 0x0200_0000;
/// The most one send carries: 802.11's largest frame (2,346 bytes, ten
/// blocks), as the transmit area's free blocks allow.
pub const MAX_FRAME: usize = 2346;

/// A block's link word to the block at chip address `next` (Windows
/// Mobile's `FUN_024f4edc`, `FUN_024f5030`: the address over 32 in the
/// word's low 19 bits, read back as `(word & 0x7FFFF) << 5`).
#[must_use]
pub const fn link(next: u32) -> u32 {
    (next >> 5) & 0x7FFFF
}

/// The block a link word names (`None`: [`CHAIN_END`]).
#[must_use]
pub const fn linked(word: u32) -> Option<u32> {
    if word & CHAIN_END != 0 {
        None
    } else {
        Some((word & 0x7FFFF) << 5)
    }
}

/// The doorbells in [`reg::INT_TRIGGER`] (acx100.md "The doorbells":
/// Windows Mobile's three writers; Likely).
pub mod bell {
    /// A command is in the mailbox.
    pub const COMMAND: u32 = 0x1;
    /// Frames are ready to send.
    pub const TX: u32 = 0x4;
    /// Receive descriptors are given back.
    pub const RX: u32 = 0x8;
}

/// The receive descriptor in chip memory (acx100.md "The receive
/// descriptor": Windows Mobile's offsets; Claim until the X51v answers).
pub mod rx {
    /// The descriptor's length as the host reads it.
    pub const LEN: usize = 52;
    /// The frame buffer's chip address (32 bits).
    pub const BUF: usize = 0x08;
    /// The frame's length (16 bits).
    pub const FRAME_LEN: usize = 0x10;
    /// The control byte.
    pub const CTL: usize = 0x28;
    /// The rate the frame came at.
    pub const RATE: usize = 0x29;
    /// The frame's status.
    pub const STATUS: usize = 0x2A;
    /// The received level (R648, wifistart-127): the same byte the chip
    /// writes at its buffer header's `+6` (acx-mac80211's "level", Claim;
    /// Windows Mobile copies the header's), 37-94 across nine access
    /// points where `+0x2E`, read before, was 8 on every frame. Its dBm:
    /// [`level_dbm`].
    pub const SIGNAL: usize = 0x2C;
    /// The control's bits that mean a frame for the host.
    pub const READY: u8 = 0xC0;
    /// The reclaim bit: a ready descriptor with it is skipped.
    pub const RECLAIM: u8 = 0x08;
    /// What a used descriptor's control keeps: `(ctl & KEEP) | DONE`.
    pub const KEEP: u8 = 0x57;
    /// Host done and reclaim.
    pub const DONE: u8 = 0x28;
    /// Where the 802.11 frame starts in its buffer: a 4-byte link and a
    /// 12-byte header first (Windows Mobile reads the header at `+4`;
    /// Claim).
    pub const FRAME_AT: u32 = 16;
}

/// The transmit descriptor in chip memory (acx100.md "The transmit
/// descriptor"; Claim until the X51v answers).
pub mod tx {
    /// The frame buffer's chip address (32 bits).
    pub const BUF: usize = 0x08;
    /// The frame's length (16 bits).
    pub const FRAME_LEN: usize = 0x10;
    /// The rate, in 100 kbit/s (also at [`RATE2`]).
    pub const RATE: usize = 0x18;
    /// The control byte.
    pub const CTL: usize = 0x24;
    /// The results: four bytes from here.
    pub const RESULT: usize = 0x26;
    /// The rate again.
    pub const RATE2: usize = 0x2A;
    /// The frame's frame-control field, copied from its first two bytes
    /// (`FUN_024f540c` sets it from the frame, `FUN_024fffe8` writes it):
    /// never written before, every send unheard on the X51v (R652).
    pub const FC: usize = 0x1A;
    /// The host owns the descriptor (cleared hands it to the chip).
    pub const HOST_OWNS: u8 = 0x80;
    /// Sent: both top bits set.
    pub const DONE: u8 = 0xC0;
    /// The control's first-fragment bit.
    pub const FIRST_FRAG: u8 = 0x02;
    /// The control's short-preamble bit.
    pub const SHORT_PREAMBLE: u8 = 0x01;
    /// A free descriptor's control after its reset.
    pub const FREE: u8 = 0x82;
    /// The frame's bytes start here in its buffer (Claim).
    pub const FRAME_AT: u32 = 4;
    /// The descriptor's length as the host reads it.
    pub const LEN: usize = 0x2C;
}

/// The firmware's memory map (acx-mac80211's order for its words; Claim
/// until read from the X51v's chip): each a chip address.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct MemoryMap {
    /// Where the firmware's code ends (the radio's image goes here).
    pub code_end: u32,
    /// The queues' area.
    pub queue_start: u32,
    /// Its end.
    pub queue_end: u32,
    /// The buffer pool.
    pub pool_start: u32,
    /// Its end.
    pub pool_end: u32,
}

/// The rings laid out in the memory map's queue area (Windows Mobile's
/// `FUN_024ef0c4`, acx100.md "The rings' layout"): the transmit ring from
/// the area's start (descriptors [`TX_STRIDE`] apart), the receive ring
/// after it ([`RX_STRIDE`] apart), each closed into a loop by its first
/// word, then the pool's two 8-byte records. Each transmit descriptor owns
/// one [`TX_BLOCK`] buffer from the pool's end (see [`Window::lay_rings`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rings {
    /// The transmit ring's first descriptor.
    pub tx: u32,
    /// Its descriptors.
    pub tx_n: u16,
    /// The receive ring's first descriptor.
    pub rx: u32,
    /// Its descriptors.
    pub rx_n: u16,
    /// The pool's records (the queues' end).
    pub end: u32,
    /// The transmit area's start (`tx_n * TX_BLOCK` bytes to the pool's
    /// end; [`TxArea`]).
    pub tx_buf: u32,
}

/// Each transmit descriptor's share of the transmit area (two
/// [`BLOCK`]s), as far as [`TX_MOST`]: the area lies at the pool's end
/// ([`tx_blocks`]), shared by every send through a [`TxArea`].
pub const TX_BLOCK: u32 = 0x200;
/// The most blocks the transmit area takes: two full frames, six blocks
/// each, one on the air and one behind it.
///
/// Rule 0. The chip's 63 blocks are shared by both ways, and a frame that
/// finds none free on its way in is lost. Two blocks a descriptor made the
/// area 16, which holds the same two full frames as 12; the four over are a
/// twelfth more room for what comes in (docs/hw/acx100.md "What the chip
/// can hold of a download").
pub const TX_MOST: u32 = 12;

/// The transmit area of `tx_n` sends, in [`BLOCK`]s.
#[must_use]
pub const fn tx_blocks(tx_n: u16) -> u32 {
    let n = tx_n as u32 * TX_BLOCK / BLOCK;
    if n > TX_MOST { TX_MOST } else { n }
}

/// The chip addresses blocks in 32-byte units: a link word holds
/// `address >> 5` ([`link`]), and the firmware's send path gives the radio's
/// DMA engine `(buffer + 4) >> 5` (`FUN_00002fc4`), its block walker
/// `(word & 0x7FFFF) * 0x20` (`FUN_00001adc`). A block off that grid is
/// sent from the grid line below it.
pub const BLOCK_ALIGN: u32 = 0x20;

/// Where `tx_n` sends' blocks start, taken from the pool's end and put on
/// the chip's 32-byte grid ([`BLOCK_ALIGN`]). Windows Mobile takes its
/// blocks from the firmware's free list, always on the grid; ours are
/// carved from the pool's end (no chip read per block), and the X51v's
/// map ends the pool at `0xFB44`: unaligned, the area started at
/// `0xEB44`, every frame went to the radio from 4 bytes before its block
/// (its link word and the frame's first bytes shifted) and every chain
/// link named the wrong block, so every send "finished" and none was
/// understood (R652, wifistart-36..66).
#[must_use]
pub const fn tx_area_start(pool_end: u32, tx_n: u16) -> u32 {
    (pool_end - tx_blocks(tx_n) * BLOCK) & !(BLOCK_ALIGN - 1)
}

/// The transmit side as the host keeps it (R627; acx100.md "Sending"):
/// which descriptor sends next, which finishes next, and the transmit
/// area's blocks as a ring.
///
/// Windows Mobile keeps the area as a free list in chip memory (the
/// firmware links it at INIT_MEMORY; `FUN_024f51d0` keeps its head, tail
/// and count): a send walks the list a chip read per block
/// (`FUN_024f4edc`) and a finished send walks its chain to append it
/// (`FUN_024f5030`). Sends leave and finish in descriptor order, so the
/// blocks come back in the order they went: ours takes them from a ring
/// and gives them back by a count, with no chip reads at all, each
/// block's link written in the same burst as its bytes.
#[derive(Clone, Debug)]
pub struct TxArea {
    tx: u32,
    tx_n: u16,
    start: u32,
    blocks: u16,
    /// The next free block.
    head: u16,
    free: u16,
    /// The next descriptor to send through, and the oldest in flight.
    send_at: u16,
    done_at: u16,
    in_flight: u16,
    /// Blocks each descriptor's send took.
    held: [u8; TX_WANT as usize],
    /// Each send's asked rate, for its [`TxDone`] (rate control).
    asked: [u8; TX_WANT as usize],
}

impl TxArea {
    /// The area `rings` plans: every block free, descriptor 0 next.
    #[must_use]
    pub fn new(rings: &Rings) -> Self {
        let tx_n = rings.tx_n.min(TX_WANT);
        let blocks = tx_blocks(tx_n) as u16;
        Self {
            tx: rings.tx,
            tx_n,
            start: rings.tx_buf,
            blocks,
            head: 0,
            free: blocks,
            send_at: 0,
            done_at: 0,
            in_flight: 0,
            held: [0; TX_WANT as usize],
            asked: [0; TX_WANT as usize],
        }
    }

    /// Blocks free now.
    #[must_use]
    pub fn free_blocks(&self) -> u16 {
        self.free
    }

    /// Sends the chip has not finished.
    #[must_use]
    pub fn in_flight(&self) -> u16 {
        self.in_flight
    }

    /// The descriptor the next send goes through.
    #[must_use]
    pub fn next_desc(&self) -> u32 {
        self.tx + u32::from(self.send_at) * TX_STRIDE
    }

    /// Block `i` of the ring (wrapping).
    #[must_use]
    pub fn block(&self, i: u16) -> u32 {
        self.start + u32::from(i % self.blocks) * BLOCK
    }

    /// The area's chip addresses, start and end.
    #[must_use]
    pub fn span(&self) -> (u32, u32) {
        (self.start, self.start + u32::from(self.blocks) * BLOCK)
    }
}

/// Transmit descriptors' spacing (`FUN_024f2b44`: 0x30 each).
pub const TX_STRIDE: u32 = 0x30;
/// Receive descriptors' spacing (`FUN_024f4ccc`: 0x34 each).
pub const RX_STRIDE: u32 = 0x34;
/// The pool's records after the rings (`FUN_024feeb0`: two of 8 bytes).
pub const POOL_RECORDS: u32 = 0x10;
/// Receive descriptors wanted: 16, 832 bytes of the memory the frames
/// themselves lie in. A full frame takes six blocks of the pool, so it holds
/// eight of them and 16 slots are never what runs out; 32, wanted until
/// 2026-12-31, never fitted the X51v's chip (it was laid out with 16, the
/// wish halved) and would cost a whole frame's room. Windows Mobile reads
/// its count from the registry (`NumACXRxDescriptors`).
pub const RX_WANT: u16 = 16;
/// Transmit descriptors wanted: 8, as the X51v's chip was always laid out
/// ([`TX_MOST`] blocks are what bounds a send; `NumACXTxDescriptors` in
/// Windows Mobile).
pub const TX_WANT: u16 = 8;

impl Rings {
    /// The rings from `queue_start` with the pool after them to
    /// `pool_end` (the bring-up's order: the host chooses where the queues
    /// start, the pool begins at the next 256 bytes past them): [`TX_WANT`]
    /// and [`RX_WANT`], halved together until the transmit blocks take at
    /// most half the pool; `None` if not even two each fit.
    #[must_use]
    pub fn plan_at(queue_start: u32, pool_end: u32) -> Option<Self> {
        let (mut tx_n, mut rx_n) = (TX_WANT, RX_WANT);
        loop {
            let size = u32::from(tx_n) * TX_STRIDE + u32::from(rx_n) * RX_STRIDE + POOL_RECORDS;
            let pool = (queue_start.checked_add(size)? + 0xFF) & !0xFF;
            if pool < pool_end && tx_blocks(tx_n) * BLOCK * 2 <= pool_end - pool {
                let tx = queue_start;
                let rx = tx + u32::from(tx_n) * TX_STRIDE;
                return Some(Self {
                    tx,
                    tx_n,
                    rx,
                    rx_n,
                    end: rx + u32::from(rx_n) * RX_STRIDE,
                    tx_buf: tx_area_start(pool_end, tx_n),
                });
            }
            if tx_n <= 2 || rx_n <= 2 {
                return None;
            }
            (tx_n, rx_n) = (tx_n / 2, rx_n / 2);
        }
    }

    /// The rings for `map`'s queue area: [`TX_WANT`] and [`RX_WANT`],
    /// halved together until they fit; `None` if not even two each fit.
    #[must_use]
    pub fn plan(map: &MemoryMap) -> Option<Self> {
        let room = map.queue_end.checked_sub(map.queue_start)?;
        let pool = map.pool_end.checked_sub(map.pool_start)?;
        let (mut tx_n, mut rx_n) = (TX_WANT, RX_WANT);
        loop {
            let need = u32::from(tx_n) * TX_STRIDE + u32::from(rx_n) * RX_STRIDE + POOL_RECORDS;
            // the transmit blocks take at most half the pool, from its end
            if need <= room && tx_blocks(tx_n) * BLOCK * 2 <= pool {
                let tx = map.queue_start;
                let rx = tx + u32::from(tx_n) * TX_STRIDE;
                return Some(Self {
                    tx,
                    tx_n,
                    rx,
                    rx_n,
                    end: rx + u32::from(rx_n) * RX_STRIDE,
                    tx_buf: tx_area_start(map.pool_end, tx_n),
                });
            }
            if tx_n <= 2 || rx_n <= 2 {
                return None;
            }
            (tx_n, rx_n) = (tx_n / 2, rx_n / 2);
        }
    }

    /// Transmit descriptor `i` (wrapping).
    #[must_use]
    pub fn tx_desc(&self, i: u16) -> u32 {
        self.tx + u32::from(i % self.tx_n) * TX_STRIDE
    }

    /// Receive descriptor `i` (wrapping).
    #[must_use]
    pub fn rx_desc(&self, i: u16) -> u32 {
        self.rx + u32::from(i % self.rx_n) * RX_STRIDE
    }

    /// The queue configuration's bytes ([`ie::QUEUE_CONFIG`], Windows
    /// Mobile's `FUN_024f1a84`): type and length, the area's size (rings
    /// and pool), the receive queue's start, options 1, one transmit
    /// queue, the queues' end, the host's end (8 past it), then the
    /// transmit queue's start and priority 0 (Claim: Windows Mobile's
    /// priority comes from a table not yet read).
    #[must_use]
    pub fn queue_config(&self) -> [u8; 0x20] {
        let mut b = [0u8; 0x20];
        b[0..2].copy_from_slice(&ie::QUEUE_CONFIG.to_le_bytes());
        b[2..4].copy_from_slice(&(8u16 + 0x14).to_le_bytes());
        let size =
            u32::from(self.tx_n) * TX_STRIDE + u32::from(self.rx_n) * RX_STRIDE + POOL_RECORDS;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        b[8..12].copy_from_slice(&self.rx.to_le_bytes());
        b[12] = 1;
        b[13] = 1;
        b[16..20].copy_from_slice(&self.end.to_le_bytes());
        b[20..24].copy_from_slice(&(self.end + 8).to_le_bytes());
        b[24..28].copy_from_slice(&self.tx.to_le_bytes());
        b
    }
}

/// A received frame's descriptor, read in one block ([`Window::rx_take`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RxFrame {
    /// The descriptor's chip address.
    pub desc: u32,
    /// Its control byte as read.
    pub ctl: u8,
    /// The frame buffer's chip address.
    pub buf: u32,
    /// The frame's length.
    pub len: u16,
    /// Its rate.
    pub rate: u8,
    /// Its status.
    pub status: u8,
    /// Its received level ([`rx::SIGNAL`]; in dBm, [`level_dbm`]).
    pub signal: u8,
    /// The descriptor's bytes from its control on (`+0x28` to `+0x33`),
    /// as read: the received signal's field is still being found (R648).
    pub tail: [u8; 12],
}

/// A received level ([`RxFrame::signal`]) in dBm: `level / 2 - 100`
/// (Claude's call, provisional: on the channel the access point reads
/// 78-83 (-61 to -59), the nearest neighbor's 84-94 and the farthest 37-41
/// (-82 to -80), a plausible spread for a 0.5 dB step; calibrated against
/// Windows Mobile's own per-network dBm on the same chip, R648).
#[must_use]
pub const fn level_dbm(level: u8) -> i16 {
    level as i16 / 2 - 100
}

/// A sent frame's results ([`Window::tx_done`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TxDone {
    /// The four result bytes, as the chip reports them.
    pub result: [u8; 4],
    /// The rate it went at.
    pub rate: u8,
    /// The rate it was given ([`Window::tx_send`]'s).
    pub asked: u8,
}

/// What went wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The window read `0xFFFFFFFF`: the chip is off or gone.
    Gone,
    /// The ID register answered something else.
    NotAcx100(u32),
    /// A firmware file too short, its length field not the file's, or its
    /// checksum not its bytes' (nothing was written to the chip).
    BadImage,
    /// A download read back different after every try (the first wrong
    /// word's chip address).
    Torn(u32),
    /// A block read's address never caught up.
    Lagged,
    /// The firmware never said it was up after the start.
    NoFirmware,
    /// A command's mailbox never finished, or its status wasn't 1.
    Command {
        /// The command's code.
        code: u16,
        /// The status it read (0: it never finished).
        status: u16,
    },
}

/// A firmware file checked whole ([`Image::parse`]).
#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    payload: &'a [u8],
}

impl<'a> Image<'a> {
    /// A firmware file (`acx100_dl.bin`, `maxim_radio_dl.bin`): a
    /// little-endian checksum, a little-endian length of what follows it,
    /// then the image. The checksum is the 32-bit sum of every byte after
    /// it, the length's four included (verified on both files of ROMs A08
    /// and L11, acx100.md "Firmware"). Refused whole if either disagrees.
    pub fn parse(file: &'a [u8]) -> Result<Self, Error> {
        let (Some(sum), Some(len)) = (file.get(..4), file.get(4..8)) else {
            return Err(Error::BadImage);
        };
        let sum = u32::from_le_bytes([sum[0], sum[1], sum[2], sum[3]]);
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]);
        let payload = &file[8..];
        if usize::try_from(len).ok() != Some(payload.len()) {
            return Err(Error::BadImage);
        }
        let got = file[4..]
            .iter()
            .fold(0u32, |s, &b| s.wrapping_add(u32::from(b)));
        if got != sum {
            return Err(Error::BadImage);
        }
        Ok(Self { payload })
    }

    /// The image's length in bytes.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.payload.len() as u32
    }

    /// Whether the image is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.payload.is_empty()
    }

    /// The image as the chip takes it: four bytes a word, **the first byte
    /// in the word's top bits** (Windows Mobile's download, acx100.md), the
    /// last word padded with zeros.
    pub fn words(&self) -> impl Iterator<Item = u32> + '_ {
        self.payload.chunks(4).map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_be_bytes(w)
        })
    }
}

/// The chip through the PC Card socket's window.
pub struct Window<B> {
    bus: B,
    /// Offsets under this are read and written straight in the window;
    /// the rest through the pair (`0x400` Windows Mobile, `0x20`
    /// acx-mac80211: R444 on the X51v decides).
    direct_below: u32,
    /// A command timed out and may still be running: the next one waits
    /// for its "done" before writing the mailbox (Windows Mobile's
    /// `FUN_024f5ba4`: "if a command is still out, wait for 0x200").
    pending: bool,
    /// The receive ring ([`Self::lay_rings`]) for the reclaim walk: its
    /// first descriptor and count.
    rx_ring: (u32, u16),
    /// The descriptor the reclaim walk is at, and how many given back it
    /// hasn't passed yet (Windows Mobile's `FUN_024f4a44`: `+0xD4`, `+8`).
    rx_reclaim: (u16, u16),
    /// Frames given back unread because the ring was full when a command
    /// was sent ([`Self::rx_dropped`]).
    dropped: u32,
    /// The firmware's messages taken from the info mailbox
    /// ([`Self::info_take`]): how many, and the last [`INFO_KEPT`].
    infos: (u32, [Info; INFO_KEPT]),
    /// Descriptor memory read only when the interrupt status says there is
    /// work ([`Self::wait_for_interrupts`]), and the gates' state: frames
    /// may wait in the ring, a send may have finished.
    gated: bool,
    rx_work: bool,
    tx_work: bool,
    /// How many times each gate opened on its interrupt bit and on the
    /// periodic look that keeps a missed bit from stalling the ring.
    gate_opens: [u32; 2],
    gate_misses: u32,
    /// The ring's unread stretches ([`Self::watch_reads`]): the clock,
    /// the last read's tick, and the longest stretch since asked.
    clock: Option<fn() -> u32>,
    last_read: u32,
    unread_max: u32,
}

/// Interrupt bits that say a frame landed (Windows Mobile's service
/// `FUN_024f1488` hands both to its receive path).
pub const IRQ_RX: u32 = 0x0001 | 0x0008;
/// The interrupt bit that says a send finished (`FUN_024f1488`'s `0x2`).
pub const IRQ_TX_DONE: u32 = 0x0002;
/// The interrupts the host sleeps on (R657): a frame in, a send done, a
/// firmware message, the firmware restarted. Windows Mobile wakes on
/// `0xA803` (bits it serves elsewhere too); ours only on these, so the
/// processor sleeps through the rest.
pub const IRQ_WAKE: u32 = IRQ_RX | IRQ_TX_DONE | IRQ_INFO | 0x4000;

/// A gated look reads descriptor memory anyway once in this many closed
/// looks, so a bit the chip never raised can't stall the ring.
pub const GATE_FALLBACK: u32 = 256;

/// How many of the firmware's last messages a [`Window`] keeps.
pub const INFO_KEPT: usize = 8;

/// The firmware has a message in the info mailbox (Windows Mobile's
/// interrupt service `FUN_024f1488`, bit 0x400: its handler
/// `FUN_024f0b5c`).
pub const IRQ_INFO: u32 = 0x400;

/// One of the firmware's messages (the info mailbox: a 16-bit type, a
/// 16-bit status the host clears to take it, two bytes of detail), with
/// the interrupt status it came with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    /// The message's type.
    pub kind: u16,
    /// Its status word as found (the host writes 0 to take it).
    pub status: u16,
    /// Its detail (the mailbox's `+4`).
    pub detail: u16,
    /// The interrupt status read with it.
    pub irq: u32,
}

impl<B: RegisterBus> Window<B> {
    /// The window over `bus` (the socket's common memory), offsets under
    /// `direct_below` reached directly.
    pub fn new(bus: B, direct_below: u32) -> Self {
        Self {
            bus,
            direct_below,
            pending: false,
            rx_ring: (0, 0),
            rx_reclaim: (0, 0),
            dropped: 0,
            infos: (0, [Info::default(); INFO_KEPT]),
            gated: false,
            rx_work: true,
            tx_work: true,
            gate_opens: [0; 2],
            gate_misses: 0,
            clock: None,
            last_read: 0,
            unread_max: 0,
        }
    }

    /// The ring's reads timed by `clock` (ticks): the firmware restarts
    /// itself when the receive ring goes unread ~150 ms with frames
    /// arriving (R652), so every [`Self::rx_take`] notes the ticks since
    /// the one before, and [`Self::unread_max`] gives the longest.
    pub fn watch_reads(&mut self, clock: fn() -> u32) {
        self.clock = Some(clock);
        self.last_read = clock();
        self.unread_max = 0;
    }

    /// The longest stretch (ticks) the receive ring went unread since the
    /// last call, then started again.
    pub fn unread_max(&mut self) -> u32 {
        core::mem::take(&mut self.unread_max)
    }

    /// The chip's interrupt output on for `wanted` (its IRQ mask, `0x98`,
    /// the complement; FEMR, `0x34`, `0x8000` so the card raises its line,
    /// GPIO107 on the X51v), or off with `0`. As Windows Mobile's
    /// `FUN_024ddb8c` (`FUN_024f1834`, `FUN_024e0984`): its wanted set is
    /// `0xA803`, ours [`IRQ_WAKE`] (only what the host serves).
    pub fn interrupts_out(&mut self, wanted: u32) {
        self.write(reg::IRQ_MASK, !wanted & 0xFFFF);
        self.write(reg::FEMR, if wanted == 0 { 0 } else { 0x8000 });
    }

    /// Descriptor memory read only when the chip says there is work, as
    /// Windows Mobile's driver reads it only from its interrupt service
    /// (`FUN_024f1488`): [`Self::rx_take`] and [`Self::tx_done`] read the
    /// interrupt status (a register, not chip memory) and touch the ring
    /// only on [`IRQ_RX`] or [`IRQ_TX_DONE`] (and once in
    /// [`GATE_FALLBACK`] closed looks). Polled ungated, every look read
    /// descriptor memory through the slave port, a send's whole descriptor
    /// every 20 us while the chip's own engine worked on it, and the
    /// firmware restarted itself in about half the runs after a send
    /// (R652).
    pub fn wait_for_interrupts(&mut self, on: bool) {
        self.gated = on;
        self.rx_work = true;
        self.tx_work = true;
    }

    /// The interrupt line's reasons looked at by a thread woken for it: a
    /// finished send's bit taken for [`Self::tx_done`]'s next look, the
    /// firmware's message taken, and whether the receive ring has more to
    /// give now.
    ///
    /// The line falls once and stays low while any wanted bit is set, so
    /// one left standing (a send's, which another thread serves) would be
    /// the last fall ever seen: every bit is taken here or by the look this
    /// asks for. A firmware that restarted itself keeps its bit for
    /// [`Self::restarted`]; its rings are gone, so nothing is read.
    pub fn line_more(&mut self, pause: &mut dyn FnMut()) -> bool {
        let s = self.read(reg::IRQ_STATUS);
        if s == GONE || s & IRQ_FW_READY != 0 {
            return false;
        }
        if s & IRQ_TX_DONE != 0 {
            self.write(reg::IRQ_ACK, IRQ_TX_DONE);
            self.tx_work = true;
        }
        if s & IRQ_INFO != 0 {
            let _ = self.info_take(pause);
        }
        self.rx_work || s & IRQ_RX != 0
    }

    /// How often the gates opened on their bits (receive, send) and on
    /// the periodic look.
    pub fn gate_counts(&self) -> ([u32; 2], u32) {
        (self.gate_opens, self.gate_misses)
    }

    /// One gate's look: open on `bits` (acknowledged as taken), or on the
    /// periodic look; closed otherwise.
    fn gate(&mut self, bits: u32, slot: usize) -> Result<bool, Error> {
        let s = self.read(reg::IRQ_STATUS);
        if s == GONE {
            return Err(Error::Gone);
        }
        if s & bits != 0 {
            self.write(reg::IRQ_ACK, s & bits);
            self.gate_opens[slot] += 1;
            return Ok(true);
        }
        self.gate_misses += 1;
        Ok(self.gate_misses.is_multiple_of(GATE_FALLBACK))
    }

    /// The firmware's message, taken (Windows Mobile's `FUN_024f0b5c`, on
    /// interrupt bit 0x400 in `FUN_024f1488`): its type and status from
    /// the mailbox [`reg::INFO_MAILBOX`] names, the status cleared to hand
    /// the mailbox back, the detail read, the bit acknowledged. Left
    /// untaken, the firmware has nowhere to post its next message: ours
    /// never took one, and the firmware stopped and restarted itself within
    /// seconds of the first sends (wifistart-41..49, R652). `None` when the
    /// firmware has nothing waiting.
    pub fn info_take(&mut self, pause: &mut dyn FnMut()) -> Result<Option<Info>, Error> {
        let irq = self.read(reg::IRQ_STATUS);
        if irq == GONE {
            return Err(Error::Gone);
        }
        if irq & IRQ_INFO == 0 {
            return Ok(None);
        }
        let at = self.read(reg::INFO_MAILBOX);
        let mut m = [0u8; 6];
        self.read_bytes(at, &mut m, pause)?;
        self.write_bytes(at + 2, &[0, 0], pause)?;
        self.write(reg::IRQ_ACK, IRQ_INFO);
        let info = Info {
            kind: u16::from_le_bytes([m[0], m[1]]),
            status: u16::from_le_bytes([m[2], m[3]]),
            detail: u16::from_le_bytes([m[4], m[5]]),
            irq,
        };
        let (n, kept) = &mut self.infos;
        kept[*n as usize % INFO_KEPT] = info;
        *n += 1;
        Ok(Some(info))
    }

    /// How many of the firmware's messages were taken, and the last ones
    /// (oldest first).
    pub fn infos(&self) -> (u32, impl Iterator<Item = Info> + '_) {
        let (n, kept) = &self.infos;
        let shown = (*n as usize).min(INFO_KEPT);
        let start = *n as usize - shown;
        (*n, (start..*n as usize).map(move |i| kept[i % INFO_KEPT]))
    }

    /// The bus back.
    pub fn into_inner(self) -> B {
        self.bus
    }

    /// The chip's register `off`.
    pub fn read(&mut self, off: u32) -> u32 {
        if off < self.direct_below {
            self.bus.read32(off as usize)
        } else {
            self.bus.write32(PAIR_ADDR, off);
            self.bus.read32(PAIR_DATA)
        }
    }

    /// Writes the chip's register `off`.
    pub fn write(&mut self, off: u32, v: u32) {
        if off < self.direct_below {
            self.bus.write32(off as usize, v);
        } else {
            self.bus.write32(PAIR_ADDR, off);
            self.bus.write32(PAIR_DATA, v);
        }
    }

    fn set(&mut self, off: u32, bits: u32) {
        let v = self.read(off);
        self.write(off, v | bits);
    }

    fn clear(&mut self, off: u32, bits: u32) {
        let v = self.read(off);
        self.write(off, v & !bits);
    }

    /// Writes `words` into chip memory from `addr`, the slave registers
    /// stepping the address, put back as found after.
    pub fn write_mem(&mut self, addr: u32, words: impl Iterator<Item = u32>) {
        let (ctl, end) = self.slave_open();
        self.write(reg::SLV_MEM_ADDR, addr);
        for w in words {
            self.write(reg::SLV_MEM_DATA, w);
        }
        self.slave_close(ctl, end);
    }

    /// Reads `out.len()` words of chip memory from `addr`. The chip's
    /// address step can lag the host's reads (Windows Mobile counts it):
    /// waited for after, up to [`LAG_WAITS`] polls with `pause` between.
    pub fn read_mem(
        &mut self,
        addr: u32,
        out: &mut [u32],
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        let (ctl, end) = self.slave_open();
        self.write(reg::SLV_MEM_ADDR, addr);
        for w in out.iter_mut() {
            *w = self.read(reg::SLV_MEM_DATA);
        }
        let want = addr.wrapping_add(4 * out.len() as u32);
        let mut caught = false;
        for _ in 0..LAG_WAITS {
            let at = self.read(reg::SLV_MEM_ADDR);
            if at == GONE {
                self.slave_close(ctl, end);
                return Err(Error::Gone);
            }
            if at == want {
                caught = true;
                break;
            }
            pause();
        }
        self.slave_close(ctl, end);
        if caught { Ok(()) } else { Err(Error::Lagged) }
    }

    fn slave_open(&mut self) -> (u32, u32) {
        let ctl = self.read(reg::SLV_MEM_CTL);
        let end = self.read(reg::SLV_END_CTL);
        self.write(reg::SLV_END_CTL, 0);
        self.write(reg::SLV_MEM_CTL, AUTO_INCREMENT);
        (ctl, end)
    }

    fn slave_close(&mut self, ctl: u32, end: u32) {
        self.write(reg::SLV_MEM_CTL, ctl);
        self.write(reg::SLV_END_CTL, end);
    }

    /// The chip's ID, checked: an ACX100's, or why not.
    pub fn check_id(&mut self) -> Result<(), Error> {
        match self.read(reg::ID) {
            ACX100_ID => Ok(()),
            GONE => Err(Error::Gone),
            other => Err(Error::NotAcx100(other)),
        }
    }

    /// `image` downloaded to chip memory at `addr`, read back and compared
    /// (rewritten on a mismatch, [`DOWNLOAD_TRIES`] times at most). The
    /// read-back goes in `scratch`'s pieces (any length; 64 words is
    /// plenty).
    pub fn download(
        &mut self,
        addr: u32,
        image: &Image<'_>,
        scratch: &mut [u32],
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        let n = image.words().count();
        let piece = scratch.len().max(1);
        let mut bad = addr;
        for _ in 0..DOWNLOAD_TRIES {
            self.write_mem(addr, image.words());
            let mut same = true;
            let mut words = image.words();
            let mut done = 0;
            while done < n {
                let k = piece.min(n - done);
                let at = addr + 4 * done as u32;
                self.read_mem(at, &mut scratch[..k], pause)?;
                for (i, got) in scratch[..k].iter().enumerate() {
                    if words.next() != Some(*got) {
                        same = false;
                        bad = at + 4 * i as u32;
                        break;
                    }
                }
                if !same {
                    break;
                }
                done += k;
            }
            if same {
                return Ok(());
            }
        }
        Err(Error::Torn(bad))
    }

    /// The reset pulse (Windows Mobile's `FUN_024ef54c`): the embedded CPU
    /// held, the soft reset set and cleared, the EEPROM started, `0x808`
    /// written.
    pub fn reset(&mut self, pause: &mut dyn FnMut()) {
        self.set(reg::ECPU_CTL, 1);
        self.set(reg::SOFT_RESET, 1);
        pause();
        self.clear(reg::SOFT_RESET, 1);
        self.set(reg::EE_START, 1);
        pause();
        self.write(reg::RESET_808, 0x10000);
    }

    /// The green light's pin ([`reg::LIGHT`]) made an output if the chip
    /// left it an input, that pin alone; gives the direction word as it
    /// was. The firmware blinks the pin by itself (`FUN_00006db8`), and
    /// Windows Mobile's driver never writes the direction (R738).
    pub fn light_out(&mut self) -> u32 {
        let oe = self.read(reg::GPIO_OE);
        if oe & reg::LIGHT == 0 {
            self.write(reg::GPIO_OE, oe | reg::LIGHT);
        }
        oe
    }

    /// The chip started with the MAC's firmware (Windows Mobile's
    /// `FUN_024efeb8`): the ID checked, the reset, the image downloaded to
    /// address 0 while the CPU is held, the CPU let go, and the firmware's
    /// "up" waited for and acknowledged.
    pub fn start(
        &mut self,
        mac: &Image<'_>,
        scratch: &mut [u32],
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        // a chip started again knows nothing of the last one's command
        // or rings: neither waited for nor looked at while it comes up
        self.pending = false;
        self.rx_ring = (0, 0);
        self.rx_reclaim = (0, 0);
        self.clear(reg::GPIO_2A0, 1 << 9);
        self.set(reg::GPIO_OUT, 1 << 9);
        self.check_id()?;
        self.reset(pause);
        if self.read(reg::ECPU_CTL) & 1 != 0 {
            self.download(0, mac, scratch, pause)?;
        }
        self.clear(reg::ECPU_CTL, 1);
        self.clear(reg::GPIO_2A0, 1 << 9);
        self.set(reg::GPIO_OUT, 1 << 9);
        self.wait_irq(IRQ_FW_READY, START_WAITS, pause)
            .map_err(|e| {
                if e == Error::Gone {
                    e
                } else {
                    Error::NoFirmware
                }
            })
    }

    /// Whether the chip must be started again: its firmware restarted
    /// itself since [`Self::start`] (the "up" bit set once more, the rings,
    /// the network and our address forgotten: R652, wifistart-85), or the
    /// chip has gone from the bus. One register read; the bit is left for
    /// [`Self::start`] to take.
    pub fn restarted(&mut self) -> bool {
        let s = self.read(reg::IRQ_STATUS);
        s == GONE || s & IRQ_FW_READY != 0
    }

    /// The served bits ([`IRQ_SERVED`]) acknowledged if set.
    fn ack_served(&mut self) {
        // gated, the receive and send bits are the gates' to take
        let served = if self.gated {
            IRQ_SERVED & !(IRQ_RX | IRQ_TX_DONE)
        } else {
            IRQ_SERVED
        };
        let s = self.read(reg::IRQ_STATUS);
        if s != GONE && s & served != 0 {
            self.write(reg::IRQ_ACK, s & served);
        }
    }

    /// Waits for `bit` in the IRQ status, acknowledging it.
    fn wait_irq(&mut self, bit: u32, waits: u32, pause: &mut dyn FnMut()) -> Result<(), Error> {
        for _ in 0..waits {
            let s = self.read(reg::IRQ_STATUS);
            if s == GONE {
                return Err(Error::Gone);
            }
            if s & bit != 0 {
                self.write(reg::IRQ_ACK, bit);
                return Ok(());
            }
            pause();
        }
        Err(Error::NoFirmware)
    }

    /// The station's address the chip answers to ([`ie::STATION_ID`]):
    /// the address an access point's ACKs and answers are sent to, which
    /// the MAC takes only if it is its own (never set, every join frame
    /// went unacknowledged: wifistart-33, eight tries each).
    pub fn station_id(&mut self, mac: [u8; 6], pause: &mut dyn FnMut()) -> Result<(), Error> {
        let mut p = [0u8; 10];
        p[..2].copy_from_slice(&ie::STATION_ID.to_le_bytes());
        p[2..4].copy_from_slice(&6u16.to_le_bytes());
        for (i, b) in mac.iter().rev().enumerate() {
            p[4 + i] = *b;
        }
        self.command(cmd::CONFIGURE, &p, &mut [], 100, pause)
    }

    /// The receive configuration ([`ie::RX_CONFIG`]).
    pub fn rx_config(&mut self, words: [u16; 2], pause: &mut dyn FnMut()) -> Result<(), Error> {
        let mut p = [0u8; 8];
        p[..2].copy_from_slice(&ie::RX_CONFIG.to_le_bytes());
        p[2..4].copy_from_slice(&4u16.to_le_bytes());
        p[4..6].copy_from_slice(&words[0].to_le_bytes());
        p[6..8].copy_from_slice(&words[1].to_le_bytes());
        self.command(cmd::CONFIGURE, &p, &mut [], 100, pause)
    }

    /// The probe request the firmware's scan sends ([`scan::PROBE_TEMPLATE`]:
    /// its length, then the frame, in the command's fixed size); `Err` if
    /// the frame doesn't fit.
    pub fn probe_template(&mut self, frame: &[u8], pause: &mut dyn FnMut()) -> Result<(), Error> {
        let mut p = [0u8; scan::PROBE_TEMPLATE_LEN];
        let room = scan::PROBE_TEMPLATE_LEN - 2;
        if frame.len() > room {
            return Err(Error::Command {
                code: scan::PROBE_TEMPLATE,
                status: 0,
            });
        }
        p[..2].copy_from_slice(&(frame.len() as u16).to_le_bytes());
        p[2..2 + frame.len()].copy_from_slice(frame);
        self.command(scan::PROBE_TEMPLATE, &p, &mut [], 100, pause)
    }

    /// The firmware's scan of every channel once from channel 1
    /// ([`cmd::SCAN`], Windows Mobile's 12 bytes): what it hears arrives
    /// in the receive ring as any frame does; [`Self::scan_done`] says
    /// when it has finished.
    pub fn scan(&mut self, options: u8, pause: &mut dyn FnMut()) -> Result<(), Error> {
        let _ = self.take_irq_bit(scan::DONE);
        let mut p = [0u8; 12];
        p[0..2].copy_from_slice(&1u16.to_le_bytes());
        p[2..4].copy_from_slice(&1u16.to_le_bytes());
        p[4..6].copy_from_slice(&scan::FLAGS.to_le_bytes());
        p[6] = scan::RATE;
        p[7] = options;
        p[8..10].copy_from_slice(&scan::CHANNEL_TIME.to_le_bytes());
        p[10..12].copy_from_slice(&scan::PROBE_DELAY.to_le_bytes());
        self.command(cmd::SCAN, &p, &mut [], 100, pause)
    }

    /// Whether the scan has finished (its status bit, acknowledged).
    pub fn scan_done(&mut self) -> bool {
        self.take_irq_bit(scan::DONE)
    }

    fn take_irq_bit(&mut self, bit: u32) -> bool {
        let s = self.read(reg::IRQ_STATUS);
        if s != GONE && s & bit != 0 {
            self.write(reg::IRQ_ACK, bit);
            return true;
        }
        false
    }

    /// Frames given back unread because a command found the receive ring
    /// full.
    #[must_use]
    pub fn rx_dropped(&self) -> u32 {
        self.dropped
    }

    /// The receive descriptors holding a frame, and those given back that
    /// the chip has not made its own again.
    ///
    /// # Errors
    ///
    /// The chip gone from the bus.
    pub fn rx_state(&mut self, pause: &mut dyn FnMut()) -> Result<(u16, u16), Error> {
        let (base, n) = self.rx_ring;
        let (mut held, mut back) = (0, 0);
        for i in 0..n {
            let mut c = [0u8; 1];
            self.read_bytes(
                base + u32::from(i) * RX_STRIDE + rx::CTL as u32,
                &mut c,
                pause,
            )?;
            if c[0] & rx::READY == rx::READY {
                held += 1;
            } else if c[0] != 0 {
                back += 1;
            }
        }
        Ok((held, back))
    }

    /// A full receive ring emptied before a command: a command sent while
    /// every descriptor held a frame stopped the firmware for good (the
    /// X51v 2026-12-09, wifistart-31: 8 s at ~100 frames a second with no
    /// command and no fault; the next command with the ring full, then 32
    /// frames and nothing, commands unanswered). Windows Mobile's interrupt
    /// handler never lets it fill; a polled ring can, so its frames are
    /// given back (counted) rather than the firmware lost.
    fn rx_unfill(&mut self, pause: &mut dyn FnMut()) -> Result<(), Error> {
        let (base, n) = self.rx_ring;
        if n == 0 {
            return Ok(());
        }
        let ready = |c: u8| c & rx::READY == rx::READY;
        for i in 0..n {
            let mut c = [0u8; 1];
            self.read_bytes(
                base + u32::from(i) * RX_STRIDE + rx::CTL as u32,
                &mut c,
                pause,
            )?;
            if !ready(c[0]) || c[0] == 0xFF {
                return Ok(());
            }
        }
        for i in 0..n {
            let at = base + u32::from(i) * RX_STRIDE + rx::CTL as u32;
            let mut c = [0u8; 1];
            self.read_bytes(at, &mut c, pause)?;
            self.write_bytes(at, &[(c[0] & rx::KEEP) | rx::DONE], pause)?;
            self.rx_reclaim.1 = self.rx_reclaim.1.saturating_add(1);
            self.dropped += 1;
        }
        self.set(reg::INT_TRIGGER, bell::RX);
        Ok(())
    }

    /// Windows Mobile's reclaim walk (`FUN_024f4a44`, `FUN_02500384`): a
    /// descriptor given back that the chip has marked reclaimed (0xC8) is
    /// cleared (`+0x04` to `+0x33`, its control 0: empty, the chip's to
    /// fill), in ring order, as many as were given back.
    fn rx_reclaim_walk(&mut self, pause: &mut dyn FnMut()) -> Result<(), Error> {
        let (base, n) = self.rx_ring;
        while n > 0 && self.rx_reclaim.1 > 0 {
            let at = base + u32::from(self.rx_reclaim.0 % n) * RX_STRIDE;
            let mut c = [0u8; 1];
            self.read_bytes(at + rx::CTL as u32, &mut c, pause)?;
            if c[0] != rx::READY | rx::RECLAIM {
                break;
            }
            self.write_bytes(at + 4, &[0u8; 0x30], pause)?;
            self.rx_reclaim = ((self.rx_reclaim.0 + 1) % n, self.rx_reclaim.1 - 1);
        }
        Ok(())
    }

    /// The command mailbox as it stands: the interrupt status, the
    /// mailbox's first word (code low, status high) and how many of
    /// `waits` passed before "done" came, if it came (a command that
    /// timed out, looked at again: still running, or finished late).
    pub fn mailbox_state(
        &mut self,
        waits: u32,
        pause: &mut dyn FnMut(),
    ) -> (u32, u32, Option<u32>) {
        let status = self.read(reg::IRQ_STATUS);
        let mbox = self.read(reg::CMD_MAILBOX);
        let mut head = [0u32; 1];
        let _ = self.read_mem(mbox, &mut head, pause);
        let mut came = None;
        for i in 0..waits {
            let s = self.read(reg::IRQ_STATUS);
            if s != GONE && s & IRQ_CMD_DONE != 0 {
                self.write(reg::IRQ_ACK, IRQ_CMD_DONE);
                came = Some(i);
                break;
            }
            pause();
        }
        (status, head[0], came)
    }

    /// A command through the mailbox (Windows Mobile's `FUN_024f5ba4`):
    /// the parameters from the mailbox's `+4` (little-endian; Claim), the
    /// code and a zero status in its first word (code low; Claim), the
    /// doorbell, the "done" waited for (`timeout` units), the status read:
    /// 1 is success. An answer, if `answer` holds room, is read back from
    /// `+4`.
    pub fn command(
        &mut self,
        code: u16,
        params: &[u8],
        answer: &mut [u32],
        timeout: u32,
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        let mbox = self.read(reg::CMD_MAILBOX);
        if mbox == GONE {
            return Err(Error::Gone);
        }
        self.ack_served();
        self.info_take(pause)?;
        self.rx_unfill(pause)?;
        // the last command still out: its end waited for first, never
        // written over (a channel change sent over a timed-out one left
        // the firmware taking nothing, the X51v 2026-12-09, R652)
        if self.pending {
            let waits = CMD_WAITS_PER_UNIT * timeout.max(1);
            if self.wait_irq(IRQ_CMD_DONE, waits, pause) == Err(Error::Gone) {
                return Err(Error::Gone);
            }
            self.pending = false;
        }
        let words = params.chunks(4).map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        });
        self.write_mem(mbox + 4, words);
        self.write_mem(mbox, core::iter::once(u32::from(code)));
        self.set(reg::INT_TRIGGER, 1);
        let failed = Error::Command { code, status: 0 };
        if let Err(e) = self.wait_irq(IRQ_CMD_DONE, CMD_WAITS_PER_UNIT * timeout.max(1), pause) {
            self.pending = e != Error::Gone;
            return Err(if e == Error::Gone { e } else { failed });
        }
        let mut head = [0u32; 1];
        self.read_mem(mbox, &mut head, pause)?;
        let status = (head[0] >> 16) as u16;
        if status != 1 {
            return Err(Error::Command { code, status });
        }
        if !answer.is_empty() {
            self.read_mem(mbox + 4, answer, pause)?;
        }
        Ok(())
    }

    /// The radio's firmware uploaded and started (Windows Mobile's
    /// `FUN_024efe24`, acx-mac80211's the same order): SLEEP, the image to
    /// `at` (the address the MAC firmware names), WAKE, then RADIOINIT
    /// with `at` and the image's length less 4.
    pub fn upload_radio(
        &mut self,
        at: u32,
        radio: &Image<'_>,
        scratch: &mut [u32],
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        self.command(cmd::SLEEP, &[], &mut [], 1, pause)?;
        pause();
        self.download(at, radio, scratch, pause)?;
        self.command(cmd::WAKE, &[], &mut [], 1, pause)?;
        pause();
        let mut p = [0u8; 8];
        p[..4].copy_from_slice(&at.to_le_bytes());
        p[4..].copy_from_slice(&radio.len().saturating_sub(4).to_le_bytes());
        self.command(cmd::RADIOINIT, &p, &mut [], 100, pause)
    }
}

impl<B: RegisterBus> Window<B> {
    /// `out.len()` bytes of chip memory from `addr` (any alignment), in
    /// block reads of the words that hold them: a byte at `a` is byte
    /// `a & 3` of its word, low first (Windows Mobile's `FUN_024f38a0`).
    pub fn read_bytes(
        &mut self,
        addr: u32,
        out: &mut [u8],
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        let lead = (addr & 3) as usize;
        let first = addr & !3;
        let total = (lead + out.len()).div_ceil(4);
        let mut words = [0u32; 16];
        let mut w0 = 0;
        while w0 < total {
            let n = (total - w0).min(words.len());
            self.read_mem(first + 4 * w0 as u32, &mut words[..n], pause)?;
            for (i, w) in words[..n].iter().enumerate() {
                for (j, b) in w.to_le_bytes().into_iter().enumerate() {
                    let k = (w0 + i) * 4 + j;
                    if k >= lead && k - lead < out.len() {
                        out[k - lead] = b;
                    }
                }
            }
            w0 += n;
        }
        Ok(())
    }

    /// `bytes` written into chip memory at `addr` (any alignment): the
    /// whole words in one block, the partial words at its ends read first
    /// and merged.
    pub fn write_bytes(
        &mut self,
        addr: u32,
        bytes: &[u8],
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        if bytes.is_empty() {
            return Ok(());
        }
        let lead = (addr & 3) as usize;
        let first = addr & !3;
        let total = (lead + bytes.len()).div_ceil(4);
        let mut head = [0u32; 1];
        let mut tail = [0u32; 1];
        if lead != 0 {
            self.read_mem(first, &mut head, pause)?;
        }
        if !(lead + bytes.len()).is_multiple_of(4) {
            self.read_mem(first + 4 * (total as u32 - 1), &mut tail, pause)?;
        }
        let word = |i: usize| {
            let old = if i == 0 && lead != 0 {
                head[0]
            } else if i == total - 1 {
                tail[0]
            } else {
                0
            };
            let mut w = old.to_le_bytes();
            for (j, b) in w.iter_mut().enumerate() {
                let k = i * 4 + j;
                if k >= lead && k - lead < bytes.len() {
                    *b = bytes[k - lead];
                }
            }
            u32::from_le_bytes(w)
        };
        self.write_mem(first, (0..total).map(word));
        Ok(())
    }

    /// The firmware's memory map ([`ie::MEMORY_MAP`] through
    /// INTERROGATE): its type and length first, then its words (Claim:
    /// acx-mac80211's order: code start and end, WEP cache start and end,
    /// templates' start and end, queues' start and end, pool start and
    /// end).
    pub fn memory_map(&mut self, pause: &mut dyn FnMut()) -> Result<MemoryMap, Error> {
        let mut p = [0u8; 4 + ie::MEMORY_MAP_LEN as usize];
        p[..2].copy_from_slice(&ie::MEMORY_MAP.to_le_bytes());
        p[2..4].copy_from_slice(&ie::MEMORY_MAP_LEN.to_le_bytes());
        let mut a = [0u32; 1 + ie::MEMORY_MAP_LEN as usize / 4];
        self.command(cmd::INTERROGATE, &p, &mut a, 100, pause)?;
        Ok(MemoryMap {
            code_end: a[2],
            queue_start: a[7],
            queue_end: a[8],
            pool_start: a[9],
            pool_end: a[10],
        })
    }

    /// `rings` written into chip memory and given to the firmware
    /// (Windows Mobile's `FUN_024ef0c4` order): each transmit descriptor
    /// free (control [`tx::FREE`], rate 10 at `+0x2A`, its buffer 0 until
    /// a send chains blocks to it, as Windows Mobile's `FUN_024fff80`),
    /// each receive
    /// descriptor zero, every one linked to the next by its first word, the
    /// last to the first; the pool's records zero; then CONFIGURE of the
    /// queue configuration. Ours writes each ring as one block (Windows
    /// Mobile writes descriptor by descriptor, a link at a time).
    pub fn lay_rings(&mut self, rings: &Rings, pause: &mut dyn FnMut()) -> Result<(), Error> {
        self.rx_ring = (rings.rx, rings.rx_n);
        self.rx_reclaim = (0, 0);
        let mut bs = [0u8; 6];
        bs[..2].copy_from_slice(&ie::BLOCK_SIZE.to_le_bytes());
        bs[2..4].copy_from_slice(&2u16.to_le_bytes());
        bs[4..6].copy_from_slice(&(BLOCK as u16).to_le_bytes());
        self.command(cmd::CONFIGURE, &bs, &mut [], 100, pause)?;
        let tx_words = TX_STRIDE as usize / 4;
        let rx_words = RX_STRIDE as usize / 4;
        let tx_n = usize::from(rings.tx_n);
        let rx_n = usize::from(rings.rx_n);
        self.write_mem(
            rings.tx,
            (0..tx_n * tx_words).map(|k| {
                let (i, w) = (k / tx_words, k % tx_words);
                match w {
                    0 => rings.tx_desc(i as u16 + 1),
                    // control (+0x24) in its low byte
                    9 => u32::from(tx::FREE),
                    // rate (+0x2A) in the high half
                    10 => 10 << 16,
                    _ => 0,
                }
            }),
        );
        self.write_mem(
            rings.rx,
            (0..rx_n * rx_words).map(|k| {
                let (i, w) = (k / rx_words, k % rx_words);
                if w == 0 {
                    rings.rx_desc(i as u16 + 1)
                } else {
                    0
                }
            }),
        );
        self.write_mem(rings.end, (0..POOL_RECORDS / 4).map(|_| 0));
        self.command(cmd::CONFIGURE, &rings.queue_config(), &mut [], 100, pause)
    }

    /// The firmware's memory map's ten words (INTERROGATE of
    /// [`ie::MEMORY_MAP`]): code, WEP cache, templates, queues and pool,
    /// each start and end.
    pub fn map_words(&mut self, pause: &mut dyn FnMut()) -> Result<[u32; 10], Error> {
        let mut p = [0u8; 4 + ie::MEMORY_MAP_LEN as usize];
        p[..2].copy_from_slice(&ie::MEMORY_MAP.to_le_bytes());
        p[2..4].copy_from_slice(&ie::MEMORY_MAP_LEN.to_le_bytes());
        let mut a = [0u32; 1 + ie::MEMORY_MAP_LEN as usize / 4];
        self.command(cmd::INTERROGATE, &p, &mut a, 100, pause)?;
        let mut w = [0u32; 10];
        w.copy_from_slice(&a[1..]);
        Ok(w)
    }

    /// `w` written back as the memory map (CONFIGURE, Windows Mobile's
    /// `FUN_024f1ffc` with 1).
    pub fn set_map(&mut self, w: &[u32; 10], pause: &mut dyn FnMut()) -> Result<(), Error> {
        let mut p = [0u8; 4 + ie::MEMORY_MAP_LEN as usize];
        p[..2].copy_from_slice(&ie::MEMORY_MAP.to_le_bytes());
        p[2..4].copy_from_slice(&ie::MEMORY_MAP_LEN.to_le_bytes());
        for (k, v) in w.iter().enumerate() {
            p[4 + 4 * k..8 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        self.command(cmd::CONFIGURE, &p, &mut [], 100, pause)
    }

    /// Map word `k` set to `v` (read first, so the firmware's own words
    /// are written back as it gave them), then the map read again.
    fn map_set(&mut self, k: usize, v: u32, pause: &mut dyn FnMut()) -> Result<[u32; 10], Error> {
        let mut w = self.map_words(pause)?;
        w[k] = v;
        self.set_map(&w, pause)?;
        self.map_words(pause)
    }

    /// The firmware's memory laid out, in Windows Mobile's order
    /// (`FUN_024efca4`, acx100.md "The bring-up"), once the MAC and radio
    /// firmware are up: the WEP cache from the code's end and its options;
    /// the templates from the next 16 bytes, each reserved; the rings from
    /// the next 16 bytes and the queue configuration; the pool from the
    /// next 256 bytes, split into receive blocks and this driver's
    /// transmit blocks (at its end, [`Rings::tx_buf`]); INIT_MEMORY.
    ///
    /// Rule 0: Windows Mobile reads the whole map back after every write
    /// and again twice at the end; ours reads it once per area (the area's
    /// end is what the next start needs), and plans the rings and pool in
    /// one step before a byte is written, so a map too small is refused
    /// before the firmware is half set up.
    pub fn bring_up(&mut self, pause: &mut dyn FnMut()) -> Result<Rings, Error> {
        let w = self.map_words(pause)?;
        self.map_set(2, w[1], pause)?;
        let mut wep = [0u8; 8];
        wep[..2].copy_from_slice(&ie::WEP_OPTIONS.to_le_bytes());
        wep[2..4].copy_from_slice(&4u16.to_le_bytes());
        wep[4..6].copy_from_slice(&6u16.to_le_bytes());
        wep[6] = 6;
        self.command(cmd::CONFIGURE, &wep, &mut [], 100, pause)?;
        let w = self.map_words(pause)?;
        self.map_set(4, (w[3] + 0xF) & !0xF, pause)?;
        let mut t = [0u8; 2 + 258];
        for (code, size) in TEMPLATES {
            t[..2].copy_from_slice(&size.to_le_bytes());
            t[2..].fill(0);
            self.command(code, &t[..2 + usize::from(size)], &mut [], 100, pause)?;
        }
        // The TIM's template: its size (0xFB + 5), element 5, its length.
        t.fill(0);
        t[..2].copy_from_slice(&(0xFBu16 + 5).to_le_bytes());
        t[2] = 5;
        t[3] = 0xFB + 3;
        self.command(CONFIG_TIM, &t[..258], &mut [], 100, pause)?;
        let w = self.map_words(pause)?;
        let start = (w[5] + 0xF) & !0xF;
        let rings = Rings::plan_at(start, w[9]).ok_or(Error::Command {
            code: cmd::CONFIGURE,
            status: 0,
        })?;
        self.map_set(6, start, pause)?;
        self.lay_rings(&rings, pause)?;
        let w = self.map_words(pause)?;
        let pool = (w[7] + 0xFF) & !0xFF;
        self.map_set(8, pool, pause)?;
        let mut m = [0u8; 4 + 20];
        m[..2].copy_from_slice(&ie::MEMORY_CONFIG.to_le_bytes());
        m[2..4].copy_from_slice(&20u16.to_le_bytes());
        m[12..16].copy_from_slice(&pool.to_le_bytes());
        m[16..20].copy_from_slice(&rings.tx_buf.to_le_bytes());
        let rx_blocks = rings.tx_buf.saturating_sub(pool) / BLOCK;
        let tx_blocks = (w[9] - rings.tx_buf) / BLOCK;
        m[20..22].copy_from_slice(&(rx_blocks as u16).to_le_bytes());
        m[22..24].copy_from_slice(&(tx_blocks as u16).to_le_bytes());
        self.command(cmd::CONFIGURE, &m, &mut [], 100, pause)?;
        self.command(cmd::INIT_MEMORY, &[], &mut [], 100, pause)?;
        Ok(rings)
    }

    /// The firmware's rate fallback as it stands (INTERROGATE of
    /// [`ie::RATE_FALLBACK`]), read once at bring-up and given back by
    /// [`Self::share_air`] when Bluetooth leaves the air: the firmware's own
    /// value kept, not a guessed one.
    pub fn rate_fallback(&mut self, pause: &mut dyn FnMut()) -> Result<u8, Error> {
        let mut p = [0u8; 6];
        p[..2].copy_from_slice(&ie::RATE_FALLBACK.to_le_bytes());
        p[2..4].copy_from_slice(&2u16.to_le_bytes());
        // The answer from `+4`: the type and length, then the byte.
        let mut a = [0u32; 2];
        self.command(cmd::INTERROGATE, &p, &mut a, 100, pause)?;
        Ok(a[1] as u8)
    }

    /// Tells the firmware whether Bluetooth is on the air ([`coexist`]):
    /// rate fallback off and combo mode on while it is, `fallback` (the
    /// firmware's own, [`Self::rate_fallback`]) and combo mode off when it
    /// isn't. Windows Mobile's two CONFIGUREs, in its order.
    pub fn share_air(
        &mut self,
        bt_on_air: bool,
        fallback: u8,
        pause: &mut dyn FnMut(),
    ) -> Result<(), Error> {
        let mut rf = [0u8; 6];
        rf[..2].copy_from_slice(&ie::RATE_FALLBACK.to_le_bytes());
        rf[2..4].copy_from_slice(&2u16.to_le_bytes());
        rf[4] = if bt_on_air {
            coexist::NO_FALLBACK
        } else {
            fallback
        };
        self.command(cmd::CONFIGURE, &rf, &mut [], 100, pause)?;
        let mut fc = [0u8; 8];
        fc[..2].copy_from_slice(&ie::FEATURE_CONFIG.to_le_bytes());
        fc[2..4].copy_from_slice(&4u16.to_le_bytes());
        fc[4..].copy_from_slice(&coexist::options(bt_on_air).to_le_bytes());
        self.command(cmd::CONFIGURE, &fc, &mut [], 100, pause)
    }

    /// Transmit and receive on `channel` (1-14; Windows Mobile's
    /// `FUN_024eedd0`: ENABLE_TX, then ENABLE_RX, one byte each).
    pub fn enable(&mut self, channel: u8, pause: &mut dyn FnMut()) -> Result<(), Error> {
        self.command(cmd::ENABLE_TX, &[channel], &mut [], 100, pause)?;
        self.command(cmd::ENABLE_RX, &[channel], &mut [], 100, pause)
    }

    /// JOIN `bss` ([`join::join_params`]: Windows Mobile's 48 bytes): the
    /// chip takes the network's address, channel and rates, then the
    /// caller authenticates and associates ([`join::Join`]).
    pub fn join(&mut self, bss: &frame::Bss, pause: &mut dyn FnMut()) -> Result<(), Error> {
        self.command(cmd::JOIN, &join::join_params(bss), &mut [], 100, pause)
    }

    /// The receive descriptor at `desc`, read in one block: `Some` when it
    /// holds a frame for the host ([`rx::READY`] set, [`rx::RECLAIM`] not),
    /// `None` while the chip owns it.
    pub fn rx_take(
        &mut self,
        desc: u32,
        pause: &mut dyn FnMut(),
    ) -> Result<Option<RxFrame>, Error> {
        // The control byte first, the fields only once it gives the
        // descriptor to the host: the chip writes a descriptor whenever a
        // frame lands, and read front to back the buffer and length came
        // before the control, so a frame landing between them was taken
        // as the last lap's buffer and the new one given back unread
        // (R633, the emulator's lost answers). A chip gone reads 0xFF
        // everywhere: the whole read below says so.
        if let Some(clock) = self.clock {
            let now = clock();
            self.unread_max = self.unread_max.max(now.wrapping_sub(self.last_read));
            self.last_read = now;
        }
        if self.gated && !self.rx_work {
            if !self.gate(IRQ_RX, 0)? {
                return Ok(None);
            }
            self.rx_work = true;
        }
        self.rx_reclaim_walk(pause)?;
        self.info_take(pause)?;
        let mut c = [0u8; 1];
        self.read_bytes(desc + rx::CTL as u32, &mut c, pause)?;
        // Windows Mobile's walker (`FUN_024f4d70`): a descriptor reading
        // ready with the reclaim bit (0xC8) holds no frame; it's given back
        // like any other and passed, never waited at (ours waited at one
        // for ever: the ring jammed after an overflow, wifistart-25..29)
        if c[0] == rx::READY | rx::RECLAIM {
            return Ok(Some(RxFrame {
                desc,
                ctl: c[0],
                buf: 0,
                len: 0,
                rate: 0,
                status: 0,
                signal: 0,
                tail: [0; 12],
            }));
        }
        let owned = |ctl: u8| ctl & rx::READY == rx::READY && ctl & rx::RECLAIM == 0;
        if c[0] != 0xFF && !owned(c[0]) {
            // the ring drained: the next look waits for the bit again
            self.rx_work = false;
            return Ok(None);
        }
        let mut d = [0u8; rx::LEN];
        self.read_bytes(desc, &mut d, pause)?;
        if d.iter().all(|&b| b == 0xFF) {
            return Err(Error::Gone);
        }
        let ctl = d[rx::CTL];
        if !owned(ctl) {
            return Ok(None);
        }
        Ok(Some(RxFrame {
            desc,
            ctl,
            buf: u32::from_le_bytes([d[rx::BUF], d[rx::BUF + 1], d[rx::BUF + 2], d[rx::BUF + 3]]),
            len: u16::from_le_bytes([d[rx::FRAME_LEN], d[rx::FRAME_LEN + 1]]),
            rate: d[rx::RATE],
            status: d[rx::STATUS],
            signal: d[rx::SIGNAL],
            tail: {
                let mut t = [0u8; 12];
                t.copy_from_slice(&d[rx::CTL..rx::CTL + 12]);
                t
            },
        }))
    }

    /// The frame `f` names (the 802.11 frame, from [`rx::FRAME_AT`] in its
    /// buffer), at most `out.len()` bytes: how many were read.
    pub fn rx_frame(
        &mut self,
        f: &RxFrame,
        out: &mut [u8],
        pause: &mut dyn FnMut(),
    ) -> Result<usize, Error> {
        // Rule 0 (R650, kit os-0014): the frame lies in the pool's
        // 256-byte blocks, chained by each block's link word as a send's
        // are; read as one run, a frame past its first block came back
        // torn (every long beacon, 300 bytes and more, refused while the
        // short ones parsed). Each block after the first carries
        // BLOCK_ROOM bytes from its +4; a chain that ends early, or a link
        // out of the chip's memory, stops the read where it is.
        let n = usize::from(f.len).min(out.len());
        let first = (BLOCK - rx::FRAME_AT) as usize;
        let mut done = n.min(first);
        self.read_bytes(f.buf + rx::FRAME_AT, &mut out[..done], pause)?;
        let mut block = f.buf;
        while done < n {
            let mut w = [0u8; 4];
            self.read_bytes(block, &mut w, pause)?;
            match linked(u32::from_le_bytes(w)) {
                Some(next) if next != 0 && next != block => block = next,
                _ => return Ok(done),
            }
            let take = (n - done).min(BLOCK_ROOM);
            self.read_bytes(block + tx::FRAME_AT, &mut out[done..done + take], pause)?;
            done += take;
        }
        Ok(n)
    }

    /// The 12-byte header the chip writes before `f`'s frame in its
    /// buffer (from the buffer's `+4`): Windows Mobile copies its `+6` and
    /// `+7` into each frame's receive record beside the descriptor's
    /// `+0x2E` (`FUN_02500518`; acx-mac80211's names, Claim: `+4` the
    /// baseband status, `+5` the PLCP signal, `+6` the level, `+7` the
    /// SNR, `+8` a time). R648: which one is the received signal.
    pub fn rx_head(&mut self, f: &RxFrame, pause: &mut dyn FnMut()) -> Result<[u8; 12], Error> {
        let mut h = [0u8; 12];
        self.read_bytes(f.buf + 4, &mut h, pause)?;
        Ok(h)
    }

    /// `f`'s descriptor given back to the chip: its control
    /// `(ctl & 0x57) | 0x28` written alone, then the doorbell.
    pub fn rx_give_back(&mut self, f: &RxFrame, pause: &mut dyn FnMut()) -> Result<(), Error> {
        let ctl = (f.ctl & rx::KEEP) | rx::DONE;
        self.write_bytes(f.desc + rx::CTL as u32, &[ctl], pause)?;
        self.rx_reclaim.1 = self.rx_reclaim.1.saturating_add(1);
        self.ack_served();
        self.set(reg::INT_TRIGGER, bell::RX);
        Ok(())
    }

    /// `frame` sent through `area`'s next descriptor: blocks taken from
    /// the area's ring, each written with its link word and its part of
    /// the frame in one burst (the last block's word [`CHAIN_END`]), the
    /// chain's first block into the descriptor's buffer (`+0x08`), its
    /// length and rate (in 100 kbit/s), the control's preamble bit, then
    /// the control without [`tx::HOST_OWNS`] (the chip's now) and the
    /// doorbell (Windows Mobile's `FUN_024f540c`, `FUN_024fffe8`).
    /// `Ok(false)`: the descriptor isn't free, the frame is empty or
    /// longer than [`MAX_FRAME`], or the area hasn't the blocks free yet
    /// (finish sends with [`Self::tx_done`]).
    pub fn tx_send(
        &mut self,
        area: &mut TxArea,
        frame: &[u8],
        rate: u8,
        short_preamble: bool,
        pause: &mut dyn FnMut(),
    ) -> Result<bool, Error> {
        if frame.is_empty() || frame.len() > MAX_FRAME {
            return Ok(false);
        }
        let n = frame.len().div_ceil(BLOCK_ROOM) as u16;
        if n > area.free || area.in_flight >= area.tx_n {
            return Ok(false);
        }
        let desc = area.next_desc();
        let mut d = [0u8; tx::LEN];
        self.read_bytes(desc, &mut d, pause)?;
        let ctl = d[tx::CTL];
        if ctl & tx::HOST_OWNS == 0 || ctl & tx::DONE == tx::DONE {
            return Ok(false);
        }
        let mut block = [0u8; BLOCK as usize];
        for (k, part) in frame.chunks(BLOCK_ROOM).enumerate() {
            let k = k as u16;
            let word = if k + 1 < n {
                link(area.block(area.head + k + 1))
            } else {
                CHAIN_END
            };
            block[..4].copy_from_slice(&word.to_le_bytes());
            block[4..4 + part.len()].copy_from_slice(part);
            self.write_bytes(area.block(area.head + k), &block[..4 + part.len()], pause)?;
        }
        let first = area.block(area.head);
        self.write_bytes(desc + tx::BUF as u32, &first.to_le_bytes(), pause)?;
        self.write_bytes(
            desc + tx::FRAME_LEN as u32,
            &(frame.len() as u16).to_le_bytes(),
            pause,
        )?;
        self.write_bytes(desc + tx::RATE as u32, &[rate], pause)?;
        self.write_bytes(desc + tx::RATE2 as u32, &[rate], pause)?;
        self.write_bytes(desc + tx::FC as u32, &frame[..2.min(frame.len())], pause)?;
        let mut c = ctl | tx::FIRST_FRAG;
        if short_preamble {
            c |= tx::SHORT_PREAMBLE;
        } else {
            c &= !tx::SHORT_PREAMBLE;
        }
        area.head = (area.head + n) % area.blocks;
        area.free -= n;
        area.held[usize::from(area.send_at)] = n as u8;
        area.asked[usize::from(area.send_at)] = rate;
        area.send_at = (area.send_at + 1) % area.tx_n;
        area.in_flight += 1;
        self.write_bytes(desc + tx::CTL as u32, &[c & !tx::HOST_OWNS], pause)?;
        self.set(reg::INT_TRIGGER, bell::TX);
        Ok(true)
    }

    /// `area`'s oldest send once the chip is done with it
    /// ([`tx::DONE`]): its results, its blocks back in the area, and its
    /// descriptor free again (control [`tx::FREE`]). `None`: nothing in
    /// flight, or the oldest not done yet.
    pub fn tx_done(
        &mut self,
        area: &mut TxArea,
        pause: &mut dyn FnMut(),
    ) -> Result<Option<TxDone>, Error> {
        if area.in_flight == 0 {
            return Ok(None);
        }
        if self.gated && !self.tx_work {
            if !self.gate(IRQ_TX_DONE, 1)? {
                return Ok(None);
            }
            self.tx_work = true;
        }
        let desc = area.tx + u32::from(area.done_at) * TX_STRIDE;
        let mut d = [0u8; tx::LEN];
        self.read_bytes(desc, &mut d, pause)?;
        if d.iter().all(|&b| b == 0xFF) {
            return Err(Error::Gone);
        }
        if d[tx::CTL] & tx::DONE != tx::DONE {
            self.tx_work = false;
            return Ok(None);
        }
        let mut result = [0u8; 4];
        result.copy_from_slice(&d[tx::RESULT..tx::RESULT + 4]);
        let done = TxDone {
            result,
            rate: d[tx::RATE2],
            asked: area.asked[usize::from(area.done_at)],
        };
        // free again, its results zeroed in the same burst: the firmware
        // adds a send's ACK failures and ORs its error into these bytes
        // and never clears them (`FUN_00002cf4`), so a reused descriptor
        // reported every earlier send's too (wifistart-87: 1.7, 5.8, then
        // 11.3 "failures" a frame at full speed; acx-mac80211 clears them
        // the same way)
        self.write_bytes(
            desc + tx::CTL as u32,
            &[tx::FREE, d[tx::CTL + 1], 0, 0, 0, 0],
            pause,
        )?;
        let i = usize::from(area.done_at);
        area.free += u16::from(area.held[i]);
        area.held[i] = 0;
        area.done_at = (area.done_at + 1) % area.tx_n;
        area.in_flight -= 1;
        self.ack_served();
        Ok(Some(done))
    }
}

#[cfg(test)]
mod tests;
