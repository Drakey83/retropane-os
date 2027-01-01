//! CompactFlash storage cards (docs/hw/cf.md), in memory mode: the mode
//! every CF storage card must support, with the ATA task-file registers in
//! the socket's common-memory window and the card's Card Information
//! Structure (CIS) and configuration registers in attribute memory.
//!
//! [`CfCard::init`] first resets the card through the socket's RESET line
//! and waits for its READY line ([`CfLines`]): an earlier owner (Windows
//! Mobile, or a RetroPane run before a loader hand-over) may have left it in
//! any state, so nothing about it is trusted. Then it reads the CIS (only fixed-disk cards are taken: a Wi-Fi
//! or modem card in the slot is left alone), selects memory mode, turns the
//! card's interrupts off (the driver polls), identifies it (ATA IDENTIFY
//! DEVICE: LBA28 capacity, model) and turns its write cache off, so the
//! file systems' crash-safe write order holds on the card itself. Then
//! [`BlockDevice`] reads and writes sectors with READ / WRITE SECTORS.
//!
//! Reads take the fastest path that proves itself on this card at attach
//! ([`ReadPath`]): in memory mode the card answers its data register at
//! every address of 0x400-0x7FF, so 32-bit loads stream across that window
//! (+18% on the card), and a memory-to-memory DMA copy from it (+25%,
//! [`CfCard::with_dma`]) moves a sector with the CPU waiting only for the
//! end (docs/research/storage-speed.md). IDENTIFY is read through the
//! 16-bit port and again through each faster path; a path is used only if
//! its bytes match, so a card or socket that doesn't alias the window
//! keeps the 16-bit port. The socket's timing is the caller's to tune:
//! [`CfCard::tune`] finds the shortest timing the card reads right at and
//! backs off 1.5x from it (the ruling M, reminder R7; [`timing`]).
//!
//! Security (docs/security.md): everything the card says is checked before
//! use (CIS walks are bounded, IDENTIFY fields validated, transfers kept
//! inside the reported capacity), every wait has a limit, and a card that
//! misbehaves gives an error, never a panic or a hang.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::{
    BlockDevice, BlockError, NoDma, RegisterBus, RegisterBus8, RegisterBus16, WindowDma,
};

/// Bytes per sector.
pub const SECTOR: usize = 512;

pub mod kept;
pub mod timing;

/// Task-file registers, memory mode (byte offsets in common memory).
mod reg {
    pub const DATA: usize = 0x0;
    pub const ERROR_FEATURES: usize = 0x1;
    pub const COUNT: usize = 0x2;
    pub const LBA0: usize = 0x3;
    pub const LBA1: usize = 0x4;
    pub const LBA2: usize = 0x5;
    pub const HEAD: usize = 0x6;
    pub const STATUS_COMMAND: usize = 0x7;
    pub const DEVICE_CONTROL: usize = 0xE;
    /// Memory mode: the data register again at every address of
    /// 0x400-0x7FF (CF specification, memory-mapped addressing).
    pub const DATA_WINDOW: usize = 0x400;
}

const ST_BSY: u8 = 0x80;
const ST_DRDY: u8 = 0x40;
const ST_DF: u8 = 0x20;
const ST_DRQ: u8 = 0x08;
const ST_ERR: u8 = 0x01;
/// Device control: interrupts off.
const CTL_NIEN: u8 = 0x02;
/// Head register: LBA addressing, device 0.
const HEAD_LBA: u8 = 0xE0;

/// A build made with `RP_CF_READ_ONLY` set changes nothing on any CF card:
/// every write and erase ends here, whoever asks (a test beside the owner's
/// card, R1438).
pub const READ_ONLY: bool = option_env!("RP_CF_READ_ONLY").is_some();

const CMD_READ_SECTORS: u8 = 0x20;
const CMD_WRITE_SECTORS: u8 = 0x30;
/// CFA ERASE SECTORS (CF specification 6.2.1.4): sectors pre-erased, so a
/// later write needn't erase them first.
const CMD_CFA_ERASE_SECTORS: u8 = 0xC0;
/// CFA WRITE SECTORS WITHOUT ERASE: a write to sectors erased before.
const CMD_CFA_WRITE_WITHOUT_ERASE: u8 = 0x38;
const CMD_IDENTIFY: u8 = 0xEC;
/// R788: a block of sectors a data request (ATA's MULTIPLE commands).
const CMD_READ_MULTIPLE: u8 = 0xC4;
const CMD_WRITE_MULTIPLE: u8 = 0xC5;
const CMD_SET_MULTIPLE_MODE: u8 = 0xC6;
const CMD_CFA_WRITE_MULTIPLE_WITHOUT_ERASE: u8 = 0xCD;
/// The most sectors a block asked for: 128 (64 KiB), ATA's word 47 limit.
const MULTIPLE_MOST: u8 = 128;
const CMD_SET_FEATURES: u8 = 0xEF;
const FEATURE_WRITE_CACHE_OFF: u8 = 0x82;

/// CIS tuple codes (CF specification).
const CISTPL_NULL: u8 = 0x00;
/// The card's speed at 5 V, and under other conditions (3.3 V, the X51v's
/// socket: preferred).
const CISTPL_DEVICE: u8 = 0x01;
const CISTPL_DEVICE_OC: u8 = 0x1C;
const CISTPL_CONFIG: u8 = 0x1A;
const CISTPL_FUNCID: u8 = 0x21;
const CISTPL_END: u8 = 0xFF;
/// `CISTPL_FUNCID` function: fixed disk.
const FUNC_FIXED_DISK: u8 = 0x04;
/// Attribute memory the CIS walk may read (bytes; tuples on even bytes).
const CIS_LIMIT: usize = 0x400;
/// The configuration registers' base must be inside the attribute window.
const CONFIG_LIMIT: u32 = 0x1000;

/// Status polls for a command to start or a sector to be ready.
const SPIN_LIMIT: u32 = 2_000_000;

/// Spins between the DMA wait's polls of the controller (the gate's C11).
/// On SD, polling the DMA back to back slowed the transfer it waited for:
/// a 200-spin pause made SD DMA reads 28% faster (`rp_drv_pxa_mmc`'s
/// `POLL_SPIN`, X51v 2026-10-22). Whether CF's window reads do the same is
/// not measured: 0 (back to back, as before) until `rp-storfast`'s C2 is
/// run with `RP_CF_POLL_SPIN` at build time (0 against 200), then the
/// measured value. The limit counts passes, so a pause stretches the
/// backstop in time only.
const POLL_SPIN: u32 = match option_env!("RP_CF_POLL_SPIN") {
    Some(s) => rp_hal_api::parse_u32(s),
    None => 0,
};
/// Polls after a write, while the card programs its flash.
const WRITE_SPIN_LIMIT: u32 = 20_000_000;
/// Milliseconds a card may take to become ready after reset (the CF
/// specification allows rotating Microdrives far longer than flash).
const READY_MS: u32 = 3000;

/// RESET held for, in µs: ten times the 10 µs minimum pulse (tw(RESET), CF
/// specification; card makers' data sheets agree). Windows Mobile's driver
/// on the X51v held it 100 ms, a thousand times longer, for no reason any
/// source gives, and every attach waited for it.
const RESET_HOLD_US: u32 = 100;
/// After RESET is released, before the card's lines mean anything (PC Card
/// reset set-up time; data sheets give 20 to 100 ms, and the X51v's READY
/// line doesn't fall during reset, so nothing shorter can be observed:
/// left as it is, an open question in docs/hw/cf.md).
const RESET_SETUP_MS: u32 = 20;

/// The socket's control lines, as the board wires them.
pub trait CfLines {
    /// Drives the card's RESET line (asserted: the card is held in reset).
    fn set_reset(&mut self, asserted: bool);
    /// The card's READY line (memory mode: RDY/-BSY, high when ready).
    fn ready(&mut self) -> bool;
}

/// A board without the lines (or a test of the soft path): no hardware
/// reset, the card counted ready at once.
pub struct NoLines;

impl CfLines for NoLines {
    fn set_reset(&mut self, _: bool) {}
    fn ready(&mut self) -> bool {
        true
    }
}

/// What the hardware reset saw (diagnostics: proves the board's lines).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResetSeen {
    /// READY read low while RESET was held: the lines are the card's.
    pub busy_in_reset: bool,
    /// Milliseconds after the set-up time until READY went high.
    pub ready_ms: u32,
}

/// Resets the card through its RESET line and waits for READY, touching
/// neither window: a card in reset or busy may hold the bus. Every wait is
/// bounded. `delay_us` waits microseconds.
pub fn hard_reset(
    lines: &mut dyn CfLines,
    delay_us: &mut dyn FnMut(u32),
) -> Result<ResetSeen, CfError> {
    lines.set_reset(true);
    delay_us(RESET_HOLD_US);
    let busy_in_reset = !lines.ready();
    lines.set_reset(false);
    delay_us(RESET_SETUP_MS * 1000);
    for ready_ms in 0..READY_MS {
        if lines.ready() {
            return Ok(ResetSeen {
                busy_in_reset,
                ready_ms,
            });
        }
        delay_us(1000);
    }
    Err(CfError::Timeout)
}

/// How sectors come off the card (slowest first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReadPath {
    /// 16-bit reads of the data register: every card.
    Port16,
    /// 32-bit loads across the data window.
    Window32,
    /// A DMA copy from the data window.
    Dma,
}

impl ReadPath {
    /// A short name for logs.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Port16 => "16-bit port",
            Self::Window32 => "32-bit window",
            Self::Dma => "DMA from the window",
        }
    }
}

/// Why a card couldn't be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CfError {
    /// The CIS doesn't describe a fixed disk (an I/O card, or no CIS).
    NotStorage,
    /// The card never became ready, or a transfer never finished.
    Timeout,
    /// The card refused a command: its error register.
    Device(u8),
    /// IDENTIFY gave no usable LBA capacity.
    BadIdentify,
}

impl CfError {
    /// A short name for logs and replies.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::NotStorage => "not a storage card",
            Self::Timeout => "timeout",
            Self::Device(_) => "card error",
            Self::BadIdentify => "no LBA capacity",
        }
    }
}

/// A CompactFlash storage card in memory mode.
pub struct CfCard<A, C, D = NoDma> {
    attr: A,
    common: C,
    dma: D,
    /// The data window's physical address, for the DMA engine.
    window_phys: u32,
    /// How sectors are read (chosen at attach, see [`ReadPath`]).
    path: ReadPath,
    /// The fastest path the attach check proved on this card.
    proven: ReadPath,
    /// Faster paths that read IDENTIFY differently from the 16-bit port.
    path_mismatches: u8,
    /// Sectors the DMA engine refused (a buffer not in whole cache
    /// lines), read by 32-bit loads instead.
    dma_refused: u32,
    sectors: u32,
    model: [u8; 40],
    /// The write cache was turned off (the card accepted SET FEATURES).
    cache_off: bool,
    /// The last error register the card reported.
    last_error: u8,
    /// The card stopped answering (a wait ran out): every later transfer
    /// fails at once, so a dead card costs one timeout, not one per retry.
    dead: bool,
    /// [`READ_ONLY`]: nothing is written or erased.
    read_only: bool,
    /// The common memory's speed its CIS rates, ns (`None`: no rating).
    rated_ns: Option<u32>,
    /// Writes at another timing than reads ([`CfCard::write_at`]).
    write_timing: Option<WriteTiming>,
    /// [`CfCard::quick_commands`].
    quick: bool,
    /// IDENTIFY words 83 and 86: the command sets supported and enabled
    /// (bit 2: the CFA feature set, [`CfCard::cfa`]).
    command_sets: (u16, u16),
    /// R788: sectors a data request in MULTIPLE mode (0: off, one a
    /// request), and whether transfers use it ([`CfCard::use_multiple`]).
    multiple: u8,
    multiple_on: bool,
    /// A hash of the card's serial number, model and size (IDENTIFY words
    /// 10-19, 27-46, 60-61): [`CfCard::identity`].
    identity: u32,
}

/// The phases of a write, in order, for [`CfCard::write_blocks_marked`]
/// (R28's C10 times each): per command, `Command` once the command and its
/// address are in the task file, `DataTiming` once the socket is at the
/// data timing, then per sector `Drq` (the card asked for the sector) and
/// `Data` (its words written), then `CommandTiming` (the socket back at the
/// command timing) and `Done` (the card finished programming).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritePhase {
    /// The command and its address written.
    Command,
    /// The socket at the data timing (at once when no write timing is set).
    DataTiming,
    /// The card's DRQ for the next sector.
    Drq,
    /// The sector's 256 data words written.
    Data,
    /// The socket back at the command timing.
    CommandTiming,
    /// The card done with the command.
    Done,
}

/// How [`CfCard::write_at`] times writes.
#[derive(Clone, Copy)]
struct WriteTiming {
    /// Programs the socket's register.
    set: fn(u32),
    /// The register for reads (put back after each write).
    read: u32,
    /// The register while the write command and its address go to the
    /// task file (and the card is polled), so an address is always latched
    /// at a proven timing.
    command: u32,
    /// The register while a sector's data words go out: a data word written
    /// too fast spoils only that sector's data, never which sector.
    data: u32,
}

/// What the CIS walk found: the configuration registers' base, and the
/// card's rated speed ([`timing::cis_speed_ns`]: the 3.3 V tuple
/// `CISTPL_DEVICE_OC` first, else `CISTPL_DEVICE`).
struct Cis {
    config: u32,
    rated_ns: Option<u32>,
}

/// The socket's common-memory timing register (`MCMEM` for the CF socket),
/// for [`CfCard::tune`]: the driver reads and writes it.
pub trait SocketTiming {
    /// The register as it is.
    fn read(&mut self) -> u32;
    /// Sets the register.
    fn write(&mut self, value: u32);
}

/// `MCMEM`'s timing fields (SET, ASST, HOLD: bits 19-0); the rest is kept.
const MCMEM_FIELDS: u32 = (1 << 20) - 1;

/// What [`CfCard::tune_writes`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteTuned {
    /// Writes' data phase at the card's write limit with the margin, proven
    /// by two more writes read back right.
    Applied {
        /// The shortest data timing that wrote right.
        limit: u32,
        /// The data timing used: the limit with the margin.
        now: u32,
    },
    /// The margin's timing didn't write right twice: writes stay at the
    /// command timing.
    Refused {
        /// The timing that failed.
        tried: u32,
    },
    /// Nothing changed, and why.
    Kept(&'static str),
}

/// What [`CfCard::tune`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tuned {
    /// The card's own timing: its measured limit with the margin, proven by
    /// the read-back check.
    Applied {
        /// The register before.
        was: u32,
        /// The register now.
        now: u32,
        /// The shortest timing the card read right at (the register).
        limit: u32,
        /// The margin reached past the socket's slowest field: clamped there.
        clamped: bool,
    },
    /// The card's timing with the margin read differently at the end: the
    /// old timing is back. `card_ok`: the card reads as before at it (else
    /// it's marked dead, to be taken anew).
    Refused {
        /// The register kept.
        was: u32,
        /// The timing tried.
        tried: u32,
        /// The card reads as it did at the slowest timing.
        card_ok: bool,
    },
    /// Nothing changed, and why.
    Kept(&'static str),
}

/// What the CIS says: the configuration registers' base, if a fixed disk,
/// and the card's rated speed.
fn walk_cis(attr: &mut dyn RegisterBus8) -> Result<Cis, CfError> {
    let mut at = 0usize;
    let mut fixed_disk = false;
    let mut config = None;
    let (mut speed_5v, mut speed_oc) = (None, None);
    // Every tuple takes at least one byte pair: the walk ends by CIS_LIMIT.
    while at < CIS_LIMIT {
        let code = attr.read8(at);
        if code == CISTPL_END {
            break;
        }
        if code == CISTPL_NULL {
            at += 2;
            continue;
        }
        let link = attr.read8(at + 2);
        if link == 0xFF {
            break;
        }
        let data = at + 4;
        // A tuple's first bytes (at most four), for the speed tuples.
        let mut body = [0u8; 4];
        let n = usize::from(link).min(body.len());
        if matches!(code, CISTPL_DEVICE | CISTPL_DEVICE_OC) {
            for (k, b) in body[..n].iter_mut().enumerate() {
                *b = attr.read8(data + 2 * k);
            }
        }
        match code {
            CISTPL_DEVICE => speed_5v = timing::cis_speed_ns(&body[..n]),
            // Its condition bytes first (bit 7: another follows).
            CISTPL_DEVICE_OC => {
                let skip = body[..n]
                    .iter()
                    .position(|b| b & 0x80 == 0)
                    .map_or(n, |k| k + 1);
                speed_oc = timing::cis_speed_ns(&body[skip..n]);
            }
            CISTPL_FUNCID if link >= 1 => {
                fixed_disk = attr.read8(data) == FUNC_FIXED_DISK;
            }
            CISTPL_CONFIG if link >= 3 => {
                let size = attr.read8(data);
                let rasz = usize::from(size & 3) + 1;
                if link as usize >= 2 + rasz {
                    let mut base = 0u32;
                    for k in 0..rasz {
                        base |= u32::from(attr.read8(data + 4 + 2 * k)) << (8 * k);
                    }
                    config = Some(base);
                }
            }
            _ => {}
        }
        at = data + 2 * usize::from(link);
    }
    match config {
        Some(base) if fixed_disk && base < CONFIG_LIMIT && base % 2 == 0 => Ok(Cis {
            config: base,
            rated_ns: speed_oc.or(speed_5v),
        }),
        _ => Err(CfError::NotStorage),
    }
}

impl<A: RegisterBus8, C: RegisterBus8 + RegisterBus16 + RegisterBus> CfCard<A, C> {
    /// Takes over a card someone else attached (the loader, for a
    /// program's card log: `rp_hal_x51v::cardlog`): no reset, no CIS walk,
    /// no IDENTIFY, so the card stays as it was; `sectors` is its capacity
    /// (transfers past it are refused). Sectors move through the 16-bit
    /// data port.
    pub fn adopt(attr: A, common: C, sectors: u32) -> Self {
        Self {
            attr,
            common,
            dma: NoDma,
            window_phys: 0,
            path: ReadPath::Port16,
            proven: ReadPath::Port16,
            path_mismatches: 0,
            dma_refused: 0,
            sectors,
            model: [b' '; 40],
            cache_off: false,
            last_error: 0,
            dead: false,
            read_only: READ_ONLY,
            rated_ns: None,
            write_timing: None,
            quick: false,
            command_sets: (0, 0),
            multiple: 0,
            multiple_on: true,
            identity: 0,
        }
    }

    /// Takes the card in the socket: `attr` and `common` are the socket's
    /// attribute and common memory windows (powered, timings set), `lines`
    /// its RESET and READY lines, `delay_us` waits (microseconds). The card
    /// is reset first ([`hard_reset`]). The windows come back with the
    /// error if it can't be used.
    pub fn init(
        attr: A,
        common: C,
        lines: &mut dyn CfLines,
        delay_us: &mut dyn FnMut(u32),
    ) -> Result<(Self, ResetSeen), (CfError, A, C)> {
        Self::init_with(attr, common, NoDma, None, lines, delay_us)
            .map_err(|(e, a, c, _)| (e, a, c))
    }

    /// Adds a DMA engine for reads, `common_phys` being the physical
    /// address of the socket's common memory (the engine sees physical
    /// addresses). The engine reads IDENTIFY against the 16-bit port
    /// first and is used only if it reads the same; a card that fails the
    /// check keeps the path it has.
    pub fn with_dma<E: WindowDma>(self, dma: E, common_phys: u32) -> CfCard<A, C, E> {
        let mut card = CfCard {
            attr: self.attr,
            common: self.common,
            dma,
            window_phys: common_phys + reg::DATA_WINDOW as u32,
            path: self.path,
            proven: self.proven,
            path_mismatches: self.path_mismatches,
            dma_refused: 0,
            sectors: self.sectors,
            model: self.model,
            cache_off: self.cache_off,
            last_error: self.last_error,
            dead: self.dead,
            read_only: self.read_only,
            rated_ns: self.rated_ns,
            write_timing: self.write_timing,
            quick: self.quick,
            command_sets: self.command_sets,
            multiple: self.multiple,
            multiple_on: self.multiple_on,
            identity: self.identity,
        };
        card.try_dma();
        card
    }
}

impl<A: RegisterBus8, C: RegisterBus8 + RegisterBus16 + RegisterBus, D: WindowDma> CfCard<A, C, D> {
    /// [`CfCard::init`] then [`CfCard::with_dma`] in one, for a caller that
    /// has its engine at hand: the same steps, but the card is built with
    /// its engine's type from the start, so an image carries one copy of
    /// the driver, not one per engine type (the loader carried two,
    /// 2026-10-15). `common_phys` `None`: the engine isn't tried. The
    /// windows and the engine come back with the error.
    pub fn init_with(
        mut attr: A,
        common: C,
        dma: D,
        common_phys: Option<u32>,
        lines: &mut dyn CfLines,
        delay_us: &mut dyn FnMut(u32),
    ) -> Result<(Self, ResetSeen), (CfError, A, C, D)> {
        let seen = match hard_reset(lines, delay_us) {
            Ok(s) => s,
            Err(e) => return Err((e, attr, common, dma)),
        };
        let cis = match walk_cis(&mut attr) {
            Ok(c) => c,
            Err(e) => return Err((e, attr, common, dma)),
        };
        let mut card = Self {
            attr,
            common,
            dma,
            window_phys: 0,
            path: ReadPath::Port16,
            proven: ReadPath::Port16,
            path_mismatches: 0,
            dma_refused: 0,
            sectors: 0,
            model: [b' '; 40],
            cache_off: false,
            last_error: 0,
            dead: false,
            read_only: READ_ONLY,
            rated_ns: cis.rated_ns,
            write_timing: None,
            quick: false,
            command_sets: (0, 0),
            multiple: 0,
            multiple_on: true,
            identity: 0,
        };
        if let Err(e) = card.start(cis.config as usize, delay_us) {
            return Err((e, card.attr, card.common, card.dma));
        }
        if let Some(phys) = common_phys {
            card.window_phys = phys + reg::DATA_WINDOW as u32;
            card.try_dma();
        }
        Ok((card, seen))
    }

    /// Moves reads to the engine if it reads IDENTIFY as the 16-bit port
    /// does; a card that fails the check keeps the path it has.
    pub fn try_dma(&mut self) {
        if !self.dead && self.path == ReadPath::Window32 {
            match self.identify_matches(ReadPath::Dma) {
                Ok(true) => {
                    self.path = ReadPath::Dma;
                    self.proven = ReadPath::Dma;
                }
                Ok(false) | Err(CfError::Device(_)) => self.path_mismatches += 1,
                Err(e) => {
                    let _ = self.failed(e);
                }
            }
        }
    }
    fn start(&mut self, config: usize, delay_us: &mut dyn FnMut(u32)) -> Result<(), CfError> {
        // Configuration Option Register: soft reset, then index 0 (memory
        // mode).
        self.attr.write8(config, 0x80);
        delay_us(1000);
        self.attr.write8(config, 0x00);
        self.common.write8(reg::DEVICE_CONTROL, CTL_NIEN);
        let mut ready = false;
        for _ in 0..READY_MS {
            let s = self.status();
            if s & ST_BSY == 0 && s & ST_DRDY != 0 {
                ready = true;
                break;
            }
            delay_us(1000);
        }
        if !ready {
            return Err(CfError::Timeout);
        }
        self.command(CMD_IDENTIFY, 0, 0)?;
        self.wait_drq()?;
        let mut id = [0u16; 256];
        for w in &mut id {
            *w = self.common.read16(reg::DATA);
        }
        self.finish(SPIN_LIMIT)?;
        // The faster path, if it reads IDENTIFY as the port did.
        // A card that refuses the second IDENTIFY keeps the port; one that
        // stops answering is no use either way.
        match self.identify_matches(ReadPath::Window32) {
            Ok(true) => {
                self.path = ReadPath::Window32;
                self.proven = ReadPath::Window32;
            }
            Ok(false) | Err(CfError::Device(_)) => self.path_mismatches += 1,
            Err(e) => return Err(e),
        }
        // Word 49 bit 9: LBA supported; words 60-61: LBA28 sectors.
        let sectors = u32::from(id[60]) | u32::from(id[61]) << 16;
        if id[49] & (1 << 9) == 0 || sectors == 0 || sectors > 0x0FFF_FFFF {
            return Err(CfError::BadIdentify);
        }
        self.sectors = sectors;
        self.command_sets = (id[83], id[86]);
        let mut bytes = [0u8; SECTOR];
        for (b, w) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(id) {
            *b = w.to_le_bytes();
        }
        self.identity = identity_of(&bytes);
        // Words 27-46: the model, two characters per word, first in the high byte.
        for (i, w) in id[27..47].iter().enumerate() {
            for (k, b) in w.to_be_bytes().into_iter().enumerate() {
                self.model[2 * i + k] = if b.is_ascii_graphic() || b == b' ' {
                    b
                } else {
                    b'?'
                };
            }
        }
        // Write cache off, so a write is on the card when it completes (the
        // file systems' crash-safe order depends on it). Cards without a
        // cache refuse the command; that's fine.
        self.common
            .write8(reg::ERROR_FEATURES, FEATURE_WRITE_CACHE_OFF);
        self.cache_off = self
            .command(CMD_SET_FEATURES, 0, 0)
            .and_then(|()| self.finish(SPIN_LIMIT))
            .is_ok();
        // (MULTIPLE mode is the caller's: [`CfCard::take_multiple`]; the
        // loader, at its size budget, reads too little from CF to want it)
        Ok(())
    }

    /// R788: MULTIPLE mode at the largest block the card offers (IDENTIFY
    /// word 47's low byte, a power of two up to 128), if any; a card that
    /// refuses keeps one sector a request.
    fn set_multiple(&mut self, word47: u16) {
        let most = (word47 & 0xFF) as u8;
        if most < 2 {
            return;
        }
        // the largest power of two the card takes, at most MULTIPLE_MOST
        let n = 1u8 << (7 - most.min(MULTIPLE_MOST).leading_zeros().min(7));
        let ok = self
            .command(CMD_SET_MULTIPLE_MODE, 0, n)
            .and_then(|()| self.finish(SPIN_LIMIT))
            .is_ok();
        self.multiple = if ok { n } else { 0 };
    }

    /// R788: the card put in MULTIPLE mode at the largest block it offers
    /// (its IDENTIFY asked again: an adopted card's was never read): its
    /// sectors a data request from now on (0: one, it offers none or
    /// refused). Plain commands stay valid (another driver of the card,
    /// the loader's card log, needs nothing changed). The same IDENTIFY
    /// gives the card's identity.
    pub fn take_multiple(&mut self) -> u8 {
        if self.dead || self.multiple > 0 {
            return self.multiple;
        }
        let mut id = Sector([0; SECTOR]);
        let read = (|| -> Result<(), CfError> {
            self.command(CMD_IDENTIFY, 0, 0)?;
            self.wait_drq()?;
            self.read_sector(&mut id.0, ReadPath::Port16)?;
            self.finish(SPIN_LIMIT)
        })();
        if read.is_err() {
            return self.multiple;
        }
        self.identity = identity_of(&id.0);
        self.set_multiple(u16::from_le_bytes([id.0[94], id.0[95]]));
        self.multiple
    }

    /// An adopted card's 32-bit window proven against the port, as an attach
    /// does, so [`CfCard::with_dma`] can prove the engine too (R1151: it was
    /// read by 16-bit loads for good, 2.2 MB/s on the X51v where the loader
    /// read 11.9). Left alone, the card is read by 16-bit loads.
    pub fn prove_window(&mut self) {
        if !self.dead && self.path == ReadPath::Port16 {
            match self.identify_matches(ReadPath::Window32) {
                Ok(true) => {
                    self.path = ReadPath::Window32;
                    self.proven = ReadPath::Window32;
                }
                Ok(false) | Err(CfError::Device(_)) => self.path_mismatches += 1,
                Err(e) => {
                    let _ = self.failed(e);
                }
            }
        }
    }

    /// R788: the sectors a data request transfers move by (1: MULTIPLE
    /// mode off or not taken).
    #[must_use]
    pub fn block_sectors(&self) -> u8 {
        if self.multiple_on && self.multiple > 1 {
            self.multiple
        } else {
            1
        }
    }

    /// R788: transfers by MULTIPLE commands (`true`, the default when the
    /// card took the mode) or one sector a request (to measure the two).
    pub fn use_multiple(&mut self, on: bool) {
        self.multiple_on = on;
    }

    /// Sectors on the card.
    #[must_use]
    pub fn sectors(&self) -> u32 {
        self.sectors
    }

    /// The common memory's speed the card's CIS rates, ns (`None`: no
    /// rating, or a card taken by [`CfCard::adopt`]).
    #[must_use]
    pub fn rated_ns(&self) -> Option<u32> {
        self.rated_ns
    }

    /// Sets the socket's common-memory timing for this card (the ruling M):
    /// IDENTIFY and the first, middle and last sectors are read at the
    /// socket's slowest timing (the truth), then at ever shorter timings
    /// ([`timing::shorter`]: the strobe, the hold, the set-up, from the
    /// timing the socket had, or from the slowest if the card misreads
    /// there), each field until the first read that differs or fails; the
    /// card is read again at the last right step before the next field (a
    /// card that hung recovers there, or the search stops). The timing used
    /// is that limit with the margin ([`timing::with_margin`]), kept only
    /// if two more reads at it match; otherwise the old timing goes back.
    /// Reads only, a few dozen 2 KiB reads at attach. The attribute
    /// memory's timing is left alone.
    pub fn tune(&mut self, socket: &mut dyn SocketTiming) -> Tuned {
        if self.dead {
            return Tuned::Kept("the card isn't answering");
        }
        let was = socket.read();
        let high = was & !MCMEM_FIELDS;
        socket.write(high | timing::Timing::SLOWEST.mcmem());
        let Ok(reference) = self.fingerprint() else {
            self.put_back(socket, was, None);
            return Tuned::Kept("the card couldn't be read at the socket's slowest timing");
        };
        socket.write(was);
        let mut limit = timing::Timing::from_mcmem(was);
        if self.fingerprint() != Ok(reference) {
            self.dead = false;
            limit = timing::Timing::SLOWEST;
        }
        for field in timing::FIELDS {
            while let Some(next) = timing::shorter(limit, field) {
                socket.write(high | next.mcmem());
                if self.fingerprint() == Ok(reference) {
                    limit = next;
                    continue;
                }
                // Back to the last right step: the card must read right
                // there again before the search goes on.
                socket.write(high | limit.mcmem());
                self.dead = false;
                if self.fingerprint() != Ok(reference) {
                    let card_ok = self.put_back(socket, was, Some(reference));
                    return Tuned::Refused {
                        was,
                        tried: high | next.mcmem(),
                        card_ok,
                    };
                }
                break;
            }
        }
        let (t, clamped) = timing::with_margin(limit);
        let now = high | t.mcmem();
        socket.write(now);
        let first = self.fingerprint();
        let second = self.fingerprint();
        if first == Ok(reference) && second == Ok(reference) {
            return Tuned::Applied {
                was,
                now,
                limit: high | limit.mcmem(),
                clamped,
            };
        }
        let card_ok = self.put_back(socket, was, Some(reference));
        Tuned::Refused {
            was,
            tried: now,
            card_ok,
        }
    }

    /// The old timing back, and whether the card reads as `reference` there
    /// (a card that doesn't is marked dead; with no reference, it only has
    /// to read). A wait that ran out at a shorter timing marked the card
    /// dead; at the old one it gets its chance again.
    fn put_back(
        &mut self,
        socket: &mut dyn SocketTiming,
        was: u32,
        reference: Option<u64>,
    ) -> bool {
        socket.write(was);
        self.dead = false;
        let read = self.fingerprint();
        let ok = match reference {
            Some(r) => read == Ok(r),
            None => read.is_ok(),
        };
        self.dead = !ok;
        ok
    }

    /// Sets the data phase of writes for this card (the ruling A,
    /// 2026-10-25: rule M for writes, R28): from `command` (the timing
    /// writes are proven at, which the command and address keep), one field
    /// at a time shorter ([`timing::shorter`]: the strobe, the hold, the
    /// set-up), none below `floor` (the card's proven read timing: the DRQ
    /// polls of the data phase are reads at it), each step a pattern written
    /// to the next `buf`-sized piece of the `area` sectors from `lba` (the
    /// caller's: they're overwritten; fresh sectors each step, so no step
    /// pays the card's rewrite cost, ~135 ms, R28's C11, until the area
    /// wraps) and read back at the socket's slowest into `back`; a field
    /// stops at its first wrong write, and the card must write right again
    /// at the last right step. The limit with the margin
    /// ([`timing::with_margin`]) is used if it's shorter than `command` and
    /// two more writes at it read back right; otherwise writes stay at
    /// `command`. Reads go back to `read` after each write.
    #[allow(clippy::too_many_arguments)]
    pub fn tune_writes(
        &mut self,
        set: fn(u32),
        read: u32,
        command: u32,
        floor: u32,
        lba: u32,
        area: u32,
        buf: &mut [u8],
        back: &mut [u8],
    ) -> WriteTuned {
        if self.dead {
            return WriteTuned::Kept("the card isn't answering");
        }
        let n = (buf.len() / SECTOR) as u32;
        if n == 0 || !buf.len().is_multiple_of(SECTOR) || back.len() < buf.len() || area < n {
            return WriteTuned::Kept("no test sectors");
        }
        let pieces = area / n;
        let mut piece = 0u32;
        let high = command & !MCMEM_FIELDS;
        let slowest = high | timing::Timing::SLOWEST.mcmem();
        let back = &mut back[..buf.len()];
        let mut seed = 0x9E37_79B9u32;
        // One write at `t`, read back at the slowest: right?
        let mut right = |cf: &mut Self, t: timing::Timing| -> bool {
            seed = seed.wrapping_mul(0x0101_0101).wrapping_add(0x3C6E_F372);
            let mut x = seed | 1;
            for b in buf.iter_mut() {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *b = x as u8;
            }
            let at = lba + piece % pieces * n;
            piece += 1;
            cf.write_data_at(set, read, command, high | t.mcmem());
            let wrote = cf.write_blocks(at, buf).is_ok();
            set(slowest);
            back.fill(!buf[0]);
            let ok = wrote && cf.read_blocks(at, back).is_ok() && back == buf;
            set(read);
            ok
        };
        let start = timing::Timing::from_mcmem(command);
        let floor = timing::Timing::from_mcmem(floor);
        let field_of = |t: timing::Timing, f: timing::Field| match f {
            timing::Field::Strobe => t.asst,
            timing::Field::Hold => t.hold,
            timing::Field::SetUp => t.set,
        };
        let outcome = 'search: {
            if !right(self, start) {
                break 'search WriteTuned::Kept("writes wrong at the command timing");
            }
            let mut limit = start;
            for field in timing::FIELDS {
                while let Some(next) = timing::shorter(limit, field)
                    .filter(|n| field_of(*n, field) >= field_of(floor, field))
                {
                    if right(self, next) {
                        limit = next;
                        continue;
                    }
                    self.dead = false;
                    if !right(self, limit) {
                        break 'search WriteTuned::Refused {
                            tried: high | next.mcmem(),
                        };
                    }
                    break;
                }
            }
            let (t, _) = timing::with_margin(limit);
            if t.cycle_cycles() >= start.cycle_cycles() {
                break 'search WriteTuned::Kept(
                    "no write timing with the margin shorter than the command's",
                );
            }
            if right(self, t) && right(self, t) {
                WriteTuned::Applied {
                    limit: high | limit.mcmem(),
                    now: high | t.mcmem(),
                }
            } else {
                WriteTuned::Refused {
                    tried: high | t.mcmem(),
                }
            }
        };
        let data = match outcome {
            WriteTuned::Applied { now, .. } => now,
            _ => command,
        };
        self.dead = false;
        self.write_data_at(set, read, command, data);
        outcome
    }

    /// Writes from now on at another socket timing than reads: `set`
    /// programs the register (`MCMEM` for the CF socket), `write` before
    /// each write and `read` after it. [`CfCard::tune`] measures reads only,
    /// so a tuned card writes at the timing it was proven to write at
    /// (Windows Mobile's) until a write test proves more.
    pub fn write_at(&mut self, set: fn(u32), read: u32, write: u32) {
        self.write_data_at(set, read, write, write);
    }

    /// As [`CfCard::write_at`], with the data phase at its own timing:
    /// `command` while the command and the address go to the card and while
    /// it programs, `data` from the command's first DRQ to its last data
    /// word (its DRQ polls included: a `data` timing must be no shorter than
    /// the card's proven read timing). R28's write test: a data timing too
    /// fast for the card can spoil the data of the sectors addressed, never
    /// another sector.
    pub fn write_data_at(&mut self, set: fn(u32), read: u32, command: u32, data: u32) {
        self.write_timing = Some(WriteTiming {
            set,
            read,
            command,
            data,
        });
    }

    /// Sends a write's command at the read timing too, once the write
    /// timing is set: the address is read back before the command byte
    /// goes, and if one bit of it differs, that command and every one
    /// after it goes at the slower command timing. So a card or a socket
    /// that takes a register wrong at this timing never writes to another
    /// sector. (Reads have sent theirs at it since they were tuned.)
    pub fn quick_commands(&mut self) {
        self.quick = self.write_timing.is_some();
    }

    /// Whether they still go at it (`false`: never asked, or a register
    /// came back wrong).
    #[must_use]
    pub fn commands_are_quick(&self) -> bool {
        self.quick
    }

    /// The timings in use ([`CfCard::write_data_at`]): reads', and the data
    /// phase of writes. `None`: the socket's one timing for both.
    #[must_use]
    pub fn timings(&self) -> Option<(u32, u32)> {
        self.write_timing.map(|t| (t.read, t.data))
    }

    /// A 64-bit FNV-1a hash of IDENTIFY (through the 16-bit port) and the
    /// first, middle and last sectors (through the read path), for
    /// [`CfCard::tune`]'s comparisons without holding the sectors.
    fn fingerprint(&mut self) -> Result<u64, BlockError> {
        let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
            }
        };
        let mut sector = Sector([0; SECTOR]);
        self.command(CMD_IDENTIFY, 0, 0)
            .map_err(|e| self.failed(e))?;
        self.wait_drq().map_err(|e| self.failed(e))?;
        self.read_sector(&mut sector.0, ReadPath::Port16)
            .map_err(|e| self.failed(e))?;
        if !self.finish_read().map_err(|e| self.failed(e))? {
            return Err(BlockError::Device);
        }
        mix(&sector.0);
        let last = self.sectors.saturating_sub(1);
        for lba in [0, self.sectors / 2, last] {
            self.read_blocks(lba, &mut sector.0)?;
            mix(&sector.0);
        }
        Ok(hash)
    }

    /// This card's identity: a hash of its serial number, model and size
    /// from IDENTIFY, the same each time it's attached (a write timing
    /// measured once is kept under it).
    #[must_use]
    pub fn identity(&self) -> u32 {
        self.identity
    }

    /// The card's model string (trailing spaces trimmed).
    #[must_use]
    pub fn model(&self) -> &[u8] {
        let end = self
            .model
            .iter()
            .rposition(|&b| b != b' ')
            .map_or(0, |i| i + 1);
        &self.model[..end]
    }

    /// The CFA feature set (pre-erase, write without erase), from IDENTIFY:
    /// (supported, enabled). A card's word is its claim: the commands are
    /// tried, and a card that refuses one reports an error (R28's C12).
    #[must_use]
    pub fn cfa(&self) -> (bool, bool) {
        // Word 83's bits 15-14 (01b) say words 82-87 are valid.
        let (supported, enabled) = self.command_sets;
        let valid = supported & 0xC000 == 0x4000;
        (
            valid && supported & (1 << 2) != 0,
            valid && enabled & (1 << 2) != 0,
        )
    }

    /// CFA ERASE SECTORS: `count` sectors from `lba` (1-256) erased ahead of
    /// a write without erase. The card's error register on a refusal (a
    /// card without the CFA feature set aborts it).
    pub fn erase_sectors(&mut self, lba: u32, count: u32) -> Result<(), BlockError> {
        if !(1..=256).contains(&count) {
            return Err(BlockError::OutOfRange);
        }
        self.range(lba, count as usize * SECTOR)?;
        if self.read_only {
            return Err(BlockError::ReadOnly);
        }
        if self.dead {
            return Err(BlockError::Device);
        }
        let set = self.write_timing.map(|t| (t.set)(t.command));
        let done = self
            .command(CMD_CFA_ERASE_SECTORS, lba, count as u8)
            .and_then(|()| self.finish(WRITE_SPIN_LIMIT).map(|_| ()));
        if let (Some(()), Some(t)) = (set, self.write_timing) {
            (t.set)(t.read);
        }
        done.map_err(|e| self.failed(e))
    }

    /// [`CfCard::write_blocks_marked`] with CFA WRITE SECTORS WITHOUT ERASE:
    /// for sectors [`CfCard::erase_sectors`] erased (written otherwise,
    /// their data is undefined: the caller reads them back).
    pub fn write_without_erase_marked(
        &mut self,
        lba: u32,
        buf: &[u8],
        mark: &mut dyn FnMut(WritePhase),
    ) -> Result<(), BlockError> {
        self.write_with(CMD_CFA_WRITE_WITHOUT_ERASE, lba, buf, mark)
    }

    /// Whether the card accepted turning its write cache off.
    #[must_use]
    pub fn write_cache_off(&self) -> bool {
        self.cache_off
    }

    /// The last error register the card reported (0: none).
    #[must_use]
    pub fn last_error(&self) -> u8 {
        self.last_error
    }

    /// The card stopped answering: it is not used again until it is taken
    /// anew ([`CfCard::into_inner`], then [`CfCard::init`], which resets it).
    #[must_use]
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// The status and error registers as they are now (diagnostics: what
    /// a card that stopped answering says about itself).
    pub fn registers(&mut self) -> (u8, u8) {
        (self.status(), self.common.read8(reg::ERROR_FEATURES))
    }

    /// A command's own registers (the count and the address) written and read
    /// back `rounds` times with no command given: how many bytes came back
    /// wrong at the socket's timing now. A test's (`rp-storfast`,
    /// `cf.mcmem1`); no byte used is a command's code, should one land in the
    /// command register.
    pub fn register_errors(&mut self, rounds: u32) -> Result<u32, CfError> {
        const REGS: [usize; 4] = [reg::COUNT, reg::LBA0, reg::LBA1, reg::LBA2];
        self.wait_idle(SPIN_LIMIT)?;
        let mut wrong = 0;
        for round in 0..rounds {
            // Neighbours differ in every bit, and each differs a round later.
            let byte = |k: usize| {
                if (k as u32 + round) & 1 == 0 {
                    0x55
                } else {
                    0xAA
                }
            };
            for (k, r) in REGS.into_iter().enumerate() {
                self.common.write8(r, byte(k));
            }
            for (k, r) in REGS.into_iter().enumerate() {
                wrong += u32::from(self.common.read8(r) != byte(k));
            }
        }
        Ok(wrong)
    }

    /// Gives the windows back.
    pub fn into_inner(self) -> (A, C) {
        (self.attr, self.common)
    }

    /// Gives the windows and the DMA engine back.
    pub fn into_parts(self) -> (A, C, D) {
        (self.attr, self.common, self.dma)
    }

    /// How sectors are read.
    #[must_use]
    pub fn read_path(&self) -> ReadPath {
        self.path
    }

    /// Reads by `path` from now on, if the attach check proved it or a
    /// faster one (diagnostics: a device test compares the paths). `false`,
    /// and nothing changed, for an unproven path.
    pub fn set_read_path(&mut self, path: ReadPath) -> bool {
        let ok = path <= self.proven;
        if ok {
            self.path = path;
        }
        ok
    }

    /// Faster paths that read IDENTIFY differently from the 16-bit port
    /// (so aren't used on this card).
    #[must_use]
    pub fn path_mismatches(&self) -> u8 {
        self.path_mismatches
    }

    /// Sectors the DMA engine refused (buffers not in whole cache lines),
    /// read by 32-bit loads instead.
    #[must_use]
    pub fn dma_refused(&self) -> u32 {
        self.dma_refused
    }

    /// Reads IDENTIFY through the 16-bit port and through `path`, and says
    /// whether they agree byte for byte.
    fn identify_matches(&mut self, path: ReadPath) -> Result<bool, CfError> {
        let mut port = Sector([0; SECTOR]);
        self.command(CMD_IDENTIFY, 0, 0)?;
        self.wait_drq()?;
        self.read_sector(&mut port.0, ReadPath::Port16)?;
        self.finish(SPIN_LIMIT)?;
        let mut other = Sector([0x5A; SECTOR]);
        self.command(CMD_IDENTIFY, 0, 0)?;
        self.wait_drq()?;
        let used = self.read_sector(&mut other.0, path)?;
        let whole = self.finish_read()?;
        Ok(used == path && whole && port.0 == other.0)
    }

    /// Ends a data-in command: the card must have no data left (DRQ clear).
    /// A path that moved too little (a window that takes one card cycle
    /// per 32-bit load, as the emulator once did) leaves the card mid-
    /// transfer, and the next command would read the leftovers: what's
    /// left is drained through the port and reported as `false`.
    fn finish_read(&mut self) -> Result<bool, CfError> {
        let s = self.wait_idle(SPIN_LIMIT)?;
        if s & (ST_ERR | ST_DF) != 0 {
            return Err(self.error());
        }
        if s & ST_DRQ == 0 {
            return Ok(true);
        }
        // At most a sector's words: a card that keeps asking is broken.
        for _ in 0..SECTOR / 2 {
            let _ = self.common.read16(reg::DATA);
            if self.status() & ST_DRQ == 0 {
                return Ok(false);
            }
        }
        Err(CfError::Timeout)
    }

    /// Moves one sector whose data the card has ready (DRQ) by `path`;
    /// returns the path used (a DMA refusal falls back to the window).
    fn read_sector(&mut self, out: &mut [u8; SECTOR], path: ReadPath) -> Result<ReadPath, CfError> {
        if path == ReadPath::Dma {
            if self.dma.arm_from_window(self.window_phys, SECTOR, out) {
                for _ in 0..SPIN_LIMIT {
                    // Empty at the default (0: back to back, unmeasured).
                    #[allow(clippy::reversed_empty_ranges)]
                    for k in 0..POLL_SPIN {
                        core::hint::black_box(k);
                    }
                    match self.dma.done() {
                        Some(true) => return Ok(ReadPath::Dma),
                        // A bus error mid-sector leaves the card's data
                        // phase unknown: it is taken anew (a reset).
                        Some(false) => return Err(CfError::Timeout),
                        None => {}
                    }
                }
                self.dma.abort();
                return Err(CfError::Timeout);
            }
            self.dma_refused = self.dma_refused.wrapping_add(1);
        }
        if path >= ReadPath::Window32 {
            for (k, w) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *w = self.common.read32(reg::DATA_WINDOW + 4 * k).to_le_bytes();
            }
            return Ok(ReadPath::Window32);
        }
        for pair in out.as_chunks_mut::<2>().0 {
            *pair = self.common.read16(reg::DATA).to_le_bytes();
        }
        Ok(ReadPath::Port16)
    }

    fn status(&mut self) -> u8 {
        self.common.read8(reg::STATUS_COMMAND)
    }

    /// Waits for the card to take a command, then issues it.
    fn command(&mut self, cmd: u8, lba: u32, count: u8) -> Result<(), CfError> {
        self.wait_idle(SPIN_LIMIT)?;
        self.address(lba, count);
        self.common.write8(reg::STATUS_COMMAND, cmd);
        Ok(())
    }

    /// The registers a command names its sectors by.
    const ADDRESS: [usize; 5] = [reg::COUNT, reg::LBA0, reg::LBA1, reg::LBA2, reg::HEAD];

    fn address_bytes(lba: u32, count: u8) -> [u8; 5] {
        let [b0, b1, b2, b3] = lba.to_le_bytes();
        [count, b0, b1, b2, HEAD_LBA | (b3 & 0x0F)]
    }

    fn address(&mut self, lba: u32, count: u8) {
        for (r, b) in Self::ADDRESS
            .into_iter()
            .zip(Self::address_bytes(lba, count))
        {
            self.common.write8(r, b);
        }
    }

    /// A write's command, by [`CfCard::quick_commands`]' rule. The socket is
    /// left at the timing the command went at.
    fn write_command(&mut self, cmd: u8, lba: u32, count: u8) -> Result<(), CfError> {
        if let (true, Some(t)) = (self.quick, self.write_timing) {
            (t.set)(t.read);
            self.wait_idle(SPIN_LIMIT)?;
            self.address(lba, count);
            let want = Self::address_bytes(lba, count);
            let right = Self::ADDRESS
                .into_iter()
                .zip(want)
                .all(|(r, b)| self.common.read8(r) == b);
            if right {
                self.common.write8(reg::STATUS_COMMAND, cmd);
                return Ok(());
            }
            self.quick = false;
            (t.set)(t.command);
        }
        self.command(cmd, lba, count)
    }

    fn wait_idle(&mut self, limit: u32) -> Result<u8, CfError> {
        for _ in 0..limit {
            let s = self.status();
            if s & ST_BSY == 0 {
                return Ok(s);
            }
        }
        Err(CfError::Timeout)
    }

    /// Waits for a sector's data to be ready (or the card to give up).
    fn wait_drq(&mut self) -> Result<(), CfError> {
        for _ in 0..SPIN_LIMIT {
            let s = self.status();
            if s & ST_BSY != 0 {
                continue;
            }
            if s & (ST_ERR | ST_DF) != 0 {
                return Err(self.error());
            }
            if s & ST_DRQ != 0 {
                return Ok(());
            }
        }
        Err(CfError::Timeout)
    }

    /// Waits for the command to end and checks it succeeded.
    fn finish(&mut self, limit: u32) -> Result<(), CfError> {
        let s = self.wait_idle(limit)?;
        if s & (ST_ERR | ST_DF) != 0 {
            return Err(self.error());
        }
        Ok(())
    }

    fn error(&mut self) -> CfError {
        self.last_error = self.common.read8(reg::ERROR_FEATURES);
        CfError::Device(self.last_error)
    }

    /// A transfer failed: a card that ran out a wait is dead from now on (a
    /// refused sector is the card answering, so it stays in use).
    fn failed(&mut self, e: CfError) -> BlockError {
        if e == CfError::Timeout {
            self.dead = true;
        }
        BlockError::Device
    }

    /// Checks a transfer stays on the card.
    fn range(&self, lba: u32, len: usize) -> Result<u32, BlockError> {
        if !len.is_multiple_of(SECTOR) {
            return Err(BlockError::OutOfRange);
        }
        let n = u32::try_from(len / SECTOR).map_err(|_| BlockError::OutOfRange)?;
        match lba.checked_add(n) {
            Some(end) if end <= self.sectors => Ok(n),
            _ => Err(BlockError::OutOfRange),
        }
    }
}

/// [`CfCard::identity`] from IDENTIFY's bytes: FNV-1a over the serial,
/// model and size words (10-19, 27-46, 60-61).
fn identity_of(id: &[u8; SECTOR]) -> u32 {
    id[20..40]
        .iter()
        .chain(&id[54..94])
        .chain(&id[120..124])
        .fold(0x811C_9DC5u32, |h, b| {
            (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)
        })
}

/// A sector in whole cache lines (a DMA target).
#[repr(C, align(32))]
struct Sector([u8; SECTOR]);

impl<A: RegisterBus8, C: RegisterBus8 + RegisterBus16 + RegisterBus, D: WindowDma> BlockDevice
    for CfCard<A, C, D>
{
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        self.range(lba, buf.len())?;
        if self.dead {
            return Err(BlockError::Device);
        }
        // At most 256 sectors per command (a count of 0 means 256); in
        // MULTIPLE mode one data request a block of them (R788).
        let block = usize::from(self.block_sectors());
        let cmd = if block > 1 {
            CMD_READ_MULTIPLE
        } else {
            CMD_READ_SECTORS
        };
        for (i, run) in buf.chunks_mut(256 * SECTOR).enumerate() {
            let at = lba + (i * 256) as u32;
            let count = (run.len() / SECTOR) as u8; // 256 wraps to 0
            self.command(cmd, at, count).map_err(|e| self.failed(e))?;
            for (k, sector) in run.as_chunks_mut::<SECTOR>().0.iter_mut().enumerate() {
                if k % block == 0 {
                    self.wait_drq().map_err(|e| self.failed(e))?;
                }
                self.read_sector(sector, self.path)
                    .map_err(|e| self.failed(e))?;
            }
            // Data left over means the bytes read were wrong, too.
            if !self.finish_read().map_err(|e| self.failed(e))? {
                return Err(BlockError::Device);
            }
        }
        Ok(())
    }

    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        self.write_blocks_marked(lba, buf, &mut |_| {})
    }
}

impl<A: RegisterBus8, C: RegisterBus8 + RegisterBus16 + RegisterBus, D: WindowDma> CfCard<A, C, D> {
    /// [`BlockDevice::write_blocks`], calling `mark` as each phase of each
    /// command ends ([`WritePhase`]), for a caller timing them; the same
    /// write `write_blocks` does.
    pub fn write_blocks_marked(
        &mut self,
        lba: u32,
        buf: &[u8],
        mark: &mut dyn FnMut(WritePhase),
    ) -> Result<(), BlockError> {
        self.write_with(CMD_WRITE_SECTORS, lba, buf, mark)
    }

    /// A write with `cmd` (WRITE SECTORS, or the CFA write without erase),
    /// at the write timing.
    fn write_with(
        &mut self,
        cmd: u8,
        lba: u32,
        buf: &[u8],
        mark: &mut dyn FnMut(WritePhase),
    ) -> Result<(), BlockError> {
        let Some(t) = self.write_timing else {
            return self.write_sectors(cmd, lba, buf, mark);
        };
        (t.set)(t.command);
        let done = self.write_sectors(cmd, lba, buf, mark);
        (t.set)(t.read);
        done
    }
}

impl<A: RegisterBus8, C: RegisterBus8 + RegisterBus16 + RegisterBus, D: WindowDma> CfCard<A, C, D> {
    /// [`BlockDevice::write_blocks`] at whatever timing the socket has.
    fn write_sectors(
        &mut self,
        cmd: u8,
        lba: u32,
        buf: &[u8],
        mark: &mut dyn FnMut(WritePhase),
    ) -> Result<(), BlockError> {
        self.range(lba, buf.len())?;
        if self.read_only {
            return Err(BlockError::ReadOnly);
        }
        if self.dead {
            return Err(BlockError::Device);
        }
        // MULTIPLE mode (R788): one data request a block, the card
        // programming a block at a time rather than stopping every sector.
        let block = usize::from(self.block_sectors());
        let cmd = match cmd {
            CMD_WRITE_SECTORS if block > 1 => CMD_WRITE_MULTIPLE,
            CMD_CFA_WRITE_WITHOUT_ERASE if block > 1 => CMD_CFA_WRITE_MULTIPLE_WITHOUT_ERASE,
            c => c,
        };
        for (i, run) in buf.chunks(256 * SECTOR).enumerate() {
            let at = lba + (i * 256) as u32;
            let count = (run.len() / SECTOR) as u8;
            self.write_command(cmd, at, count)
                .map_err(|e| self.failed(e))?;
            mark(WritePhase::Command);
            // The data phase at the data timing, switched once a command
            // (1-2 us a switch on the X51v, C10 2026-10-25). The DRQ polls
            // between sectors are reads at the data timing, so a data timing
            // must be no shorter than the card's proven reads.
            let t = self.write_timing;
            if let Some(t) = t {
                (t.set)(t.data);
            }
            mark(WritePhase::DataTiming);
            for (k, sector) in run.as_chunks::<SECTOR>().0.iter().enumerate() {
                if k % block != 0 {
                    for pair in sector.as_chunks::<2>().0 {
                        self.common.write16(reg::DATA, u16::from_le_bytes(*pair));
                    }
                    mark(WritePhase::Data);
                    continue;
                }
                if let Err(e) = self.wait_drq() {
                    if let Some(t) = t {
                        (t.set)(if self.quick { t.read } else { t.command });
                    }
                    return Err(self.failed(e));
                }
                mark(WritePhase::Drq);
                for pair in sector.as_chunks::<2>().0 {
                    self.common.write16(reg::DATA, u16::from_le_bytes(*pair));
                }
                mark(WritePhase::Data);
            }
            if let Some(t) = t {
                (t.set)(if self.quick { t.read } else { t.command });
            }
            mark(WritePhase::CommandTiming);
            // Done when the card has programmed the last sector.
            self.finish(WRITE_SPIN_LIMIT).map_err(|e| self.failed(e))?;
            mark(WritePhase::Done);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
