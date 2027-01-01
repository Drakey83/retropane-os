//! Which DMA channel belongs to whom: one table, checked when the code is
//! compiled, like `rp-vram-map` for the 2700G's memory.
//!
//! Why one table: channels were numbers picked in each driver's corner, and
//! two pieces of work took channel 2 at once (the CF card's reads and the
//! USB controller's drive transfers, 2026-10-16). Now a channel has one
//! owner here, `rt::take_dma` hands out only channels listed, and the build
//! fails if a channel is listed twice or the descriptor chains outgrow
//! their budget.
//!
//! Each channel's chain is a ring of descriptor slots ([`CHUNK`] bytes
//! each) that `dmachain` streams a transfer of any length through, topped
//! up as the user polls: its size is how far the controller can run ahead
//! of the polls (a transfer that fits needs no top-up). Every chain lives
//! in zeroed RAM in every image that uses DMA, so a chain bigger than its
//! owner needs is RAM taken from all of them.
//!
//! Pure: no hardware access.

/// Bytes per descriptor (under the 8,191 the length field holds).
pub const CHUNK: usize = 4096;

/// One channel and its chain. (Its owner is named in [`MAP`]'s source alone:
/// the names went into every image and nothing read them.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// The PXA27x DMA channel (0-31).
    pub channel: u32,
    /// Descriptors in its chain: this many [`CHUNK`]s run without a
    /// top-up poll. None for an owner that brings its own chains.
    pub descriptors: usize,
}

const fn a(channel: u32, _owner: &str, descriptors: usize) -> Assignment {
    Assignment {
        channel,
        descriptors,
    }
}

/// The SD card's transfers (`pxa-mmc`; up to 128 KiB). Test images that run
/// alone (the benchmarks, `rp-mbx`'s copies) borrow it.
pub const SD: u32 = 0;
/// The audio ring (`pxa-i2s`, the mixer: 44 KiB in 32 pieces of 1,408
/// bytes, ADR-0032 A6; one piece per slot, `dmaring`).
pub const AUDIO: u32 = 1;
/// The CompactFlash card's reads (the 32-bit data window by DMA).
pub const CF: u32 = 2;
/// The USB controller's drive transfers (`pxa-udc` / `rp-usb-msc`: at most
/// the drive's whole 32 KiB staging buffer, item 74).
pub const UDC: u32 = 3;
/// 2700G uploads staged in the internal SRAM (`rp_vram_map::StagingMem`:
/// one 32 KiB half of the SRAM layout's staging a transfer, backlog CPU
/// T2, R465). Its own channel, not the card's: Today plays sound and
/// reads the card while it uploads pictures.
pub const UPLOAD: u32 = 4;
/// The BTUART's sends (`rp_bt_x51v`, roadmap M7a): a buffer of packets
/// at a time (`rp_drv_pxa_uart::dmatx`, at most 2,112 bytes), so one
/// descriptor; two let the chain stream as the others do. Dell's `BTUartDMA.dll` used channel 6 (docs/hw/bluetooth.md):
/// the number is ours to choose.
pub const BTUART: u32 = 5;
/// The BTUART's receives (`rp_drv_pxa_uart::dmarx`, R748): one buffer of
/// 2 KiB at a time, one descriptor.
pub const BTUART_RX: u32 = 7;

/// A film's pictures into 2700G memory, a chain of the film's own a piece
/// (`Dma::rows_piece`), so it has no slot here.
/// Not the uploads' channel: the film has a thread of its own and draws
/// while Today does.
pub const FILM: u32 = 8;

/// The touch screen's readings (`crate::spirun`, R1355): what its port is
/// sent and what it answers, chains of their own.
pub const TOUCH_OUT: u32 = 9;
/// The answers.
pub const TOUCH_IN: u32 = 10;

/// The table. (The microphone's intake, ADR-0032 S5, takes channel 6 with
/// four descriptors when the shell's recorder is built, R832: its 64 bytes
/// of chain sit in every DMA image's zeroed RAM, so not before.)
pub const MAP: [Assignment; 10] = [
    a(SD, "SD card (pxa-mmc)", 32),
    a(AUDIO, "audio ring (pxa-i2s)", 32),
    a(CF, "CompactFlash reads (pxa-pcmcia window)", 32),
    a(UDC, "USB controller, the drive's transfers (pxa-udc)", 8),
    a(UPLOAD, "2700G uploads staged in SRAM (rp_vram_map)", 8),
    a(BTUART, "Bluetooth's sends (rp_bt_x51v)", 2),
    a(BTUART_RX, "Bluetooth's receives (rp_bt_x51v)", 1),
    a(FILM, "a film's pictures into 2700G memory (rp-today)", 0),
    a(TOUCH_OUT, "the touch screen's port, sent (rp-today)", 0),
    a(TOUCH_IN, "the touch screen's port, answered (rp-today)", 0),
];

/// Bytes all chains may take (zeroed RAM in every image using DMA; the
/// loader's zeroed budget in `xtask/src/size.rs` has room for this much).
pub const CHAIN_BUDGET: usize = 1840;

/// Descriptors in all chains.
pub const TOTAL: usize = total();

const fn total() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < MAP.len() {
        n += MAP[i].descriptors;
        i += 1;
    }
    n
}

/// Whether the table is sound: channels 0-31, none twice, no chain past
/// 32 descriptors, all chains within [`CHAIN_BUDGET`].
const fn sound() -> bool {
    let mut i = 0;
    while i < MAP.len() {
        if MAP[i].channel > 31 || MAP[i].descriptors > 32 {
            return false;
        }
        let mut j = i + 1;
        while j < MAP.len() {
            if MAP[i].channel == MAP[j].channel {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    TOTAL * 16 <= CHAIN_BUDGET
}

const _: () = assert!(
    sound(),
    "DMA channel map: a channel listed twice, out of range, or chains over budget"
);

/// The chain size of channel `ch`, 0 if it isn't listed.
#[must_use]
pub const fn descriptors(ch: u32) -> usize {
    let mut i = 0;
    while i < MAP.len() {
        if MAP[i].channel == ch {
            return MAP[i].descriptors;
        }
        i += 1;
    }
    0
}

/// Whether channel `ch` has an owner here.
#[must_use]
pub const fn listed(ch: u32) -> bool {
    let mut i = 0;
    while i < MAP.len() {
        if MAP[i].channel == ch {
            return true;
        }
        i += 1;
    }
    false
}

/// Where channel `ch`'s chain starts among all descriptors (the listed
/// order).
#[must_use]
pub const fn first(ch: u32) -> usize {
    let mut at = 0;
    let mut i = 0;
    while i < MAP.len() {
        if MAP[i].channel == ch {
            return at;
        }
        at += MAP[i].descriptors;
        i += 1;
    }
    TOTAL
}

/// The largest transfer channel `ch` runs with no top-up poll (one ring).
#[must_use]
pub const fn max_bytes(ch: u32) -> usize {
    descriptors(ch) * CHUNK
}
