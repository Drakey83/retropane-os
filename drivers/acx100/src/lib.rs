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
//! - **Every wait is bounded and reads for a missing chip** (`0xFFFFFFFF`
//!   from the window: the card's bus with nothing driving it), so a chip
//!   that is off or gone is an error at once, never a hang.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::RegisterBus;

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
    /// GPIO out: bit 9 set before and after the start (Likely).
    pub const GPIO_OUT: u32 = 0x298;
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
}

impl<B: RegisterBus> Window<B> {
    /// The window over `bus` (the socket's common memory), offsets under
    /// `direct_below` reached directly.
    pub fn new(bus: B, direct_below: u32) -> Self {
        Self { bus, direct_below }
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
        let words = params.chunks(4).map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        });
        self.write_mem(mbox + 4, words);
        self.write_mem(mbox, core::iter::once(u32::from(code)));
        self.set(reg::INT_TRIGGER, 1);
        let failed = Error::Command { code, status: 0 };
        self.wait_irq(IRQ_CMD_DONE, CMD_WAITS_PER_UNIT * timeout.max(1), pause)
            .map_err(|e| if e == Error::Gone { e } else { failed })?;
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

#[cfg(test)]
mod tests;
