//! The X51v's built-in flash, an M-Systems DiskOnChip G3 on chip select 0
//! (docs/hw/flash.md), **for reading only**. Dell's bootloader lives in it,
//! and a device without its bootloader can't be brought back by a card.
//!
//! So reading only is a property of the code, not a rule to remember: every
//! command this file can send is one of [`Command`], none of which writes,
//! erases or sends a protection key, and a test watches every write a whole
//! read makes. Under it, on the device, `rp_hal_x51v::flashguard` lets
//! nothing else through whoever asks.
//!
//! What Dell's `TrueFFS.dll` does over the same registers: a table of the
//! whole chip in RAM, a cache, a background clean-up, and kilobytes of
//! tables for the error correction. Ours reads a page straight to where it
//! is wanted and corrects it there ([`bch`]); the system's image will need no
//! table at all (blocks in order, bad ones skipped).
//!
//! **Not run on the X51v yet.** The registers and their order are from the
//! code of Dell's driver, checked against the names in Linux's.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::RegisterBus16;

pub mod bch;
pub mod disk;

/// The registers used, byte offsets in the chip's window.
pub mod reg {
    /// The page's bytes, 16 bits at a time.
    pub const DATA: usize = 0x0800;
    /// The chip's ID.
    pub const ID: usize = 0x1000;
    /// Which chip answers.
    pub const SELECT: usize = 0x100A;
    /// The chip's mode, taken once [`MODE_CONFIRM`] has its complement.
    pub const MODE: usize = 0x100C;
    /// The bus: bit 7 = 16 bits wide.
    pub const BUS: usize = 0x100E;
    /// The register the next read is for.
    pub const READ_OF: usize = 0x101A;
    /// The end of a page's bytes.
    pub const DATA_END: usize = 0x101E;
    /// The flash's sequence, command and address.
    pub const SEQUENCE: usize = 0x1032;
    /// The command.
    pub const COMMAND: usize = 0x1034;
    /// The address, a byte at a time.
    pub const ADDRESS: usize = 0x1036;
    /// Bit 0 ready, bits 1-2 errors; written `0x10` = enabled.
    pub const CONTROL: usize = 0x1038;
    /// Nothing, for time.
    pub const NOP: usize = 0x103E;
    /// The error correction's set-up.
    pub const ECC: usize = 0x1040;
    /// Its result: bit 7 = an error seen, bit 5 = the page was written.
    pub const ECC_RESULT: usize = 0x1042;
    /// The remainder, 7 bytes.
    pub const REMAINDER: usize = 0x1048;
    /// Protection: the write-once area and the lock pin.
    pub const LOCKS: usize = 0x1056;
    /// The two protected areas' first and last blocks.
    pub const AREAS: [usize; 4] = [0x1060, 0x1062, 0x1064, 0x1066];
    /// Their states.
    pub const AREA_STATES: [usize; 2] = [0x106C, 0x106E];
    /// How the chip's own start went.
    pub const START: usize = 0x1070;
    /// [`MODE`]'s complement.
    pub const MODE_CONFIRM: usize = 0x1072;
    /// [`ID`]'s complement.
    pub const ID_CONFIRM: usize = 0x1074;
    /// The power mode: bit 7 = ready.
    pub const POWER: usize = 0x107C;
}

/// The chip's ID on the X51v.
pub const CHIP: u16 = 0x0200;
/// The bytes of a page, and its spare ones.
pub const PAGE: usize = 512;
/// Spare bytes to a page.
pub const SPARE: usize = 16;
/// Pages to a block.
pub const PAGES: u8 = 64;
/// Blocks to a chip.
pub const BLOCKS: u16 = 2048;
/// The page of block 0 where the factory's list of good blocks begins.
pub const FACTORY_MAP_PAGE: u8 = 4;

/// Every command of the flash's this driver can send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    /// Back to rest, whatever it was doing.
    Rest = 0xFF,
    /// From the page's first byte.
    FromStart = 0x00,
    /// Which reading mode follows.
    Mode = 0xA2,
    /// The fast one.
    Fast = 0x22,
    /// A page's address follows, one for each plane.
    PageAddress = 0x60,
    /// Fetch those pages.
    Fetch = 0x30,
    /// A place in the page follows.
    Place = 0x05,
    /// Give its bytes.
    Give = 0xE0,
}

/// How a page was written, so how it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// As the chip is after a rest.
    Plain,
    /// Dell's fast partitions.
    Fast,
    /// Dell's reliable partitions.
    Reliable,
}

/// Why a read gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No chip of this kind answers: what the ID and its complement read.
    NoChip(u16, u16),
    /// Not ready in time.
    Slow,
    /// The flash said so ([`reg::CONTROL`]).
    Flash(u8),
    /// More wrong bits than can be put right.
    Unreadable,
    /// Never written since it was erased.
    Blank,
    /// No such page.
    Range,
}

/// What the chip says of itself, all of it read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    /// [`reg::BUS`], [`reg::START`], [`reg::POWER`], [`reg::CONTROL`].
    pub state: [u8; 4],
    /// [`reg::LOCKS`].
    pub locks: u8,
    /// [`reg::AREAS`].
    pub areas: [u16; 4],
    /// [`reg::AREA_STATES`].
    pub area_states: [u8; 2],
}

/// Looks at the ready bit before giving up. (Dell: 400,000; a fetch takes
/// some 100 us, a look some 100 ns.)
const LOOKS: u32 = 100_000;
const NORMAL: u16 = 5;
const ERRORS: u8 = 6;

/// The flash.
pub struct Docg3<B> {
    bus: B,
    chips: u8,
}

impl<B: RegisterBus16> Docg3<B> {
    /// The chip woken and known, and how many answer (up to four).
    pub fn new(bus: B) -> Result<Self, Error> {
        let mut f = Self { bus, chips: 0 };
        f.rest(4);
        let first = f.answers(0);
        if first != (CHIP, !CHIP) {
            return Err(Error::NoChip(first.0, first.1));
        }
        f.chips = 1;
        while f.chips < 4 && f.answers(f.chips) == (CHIP, !CHIP) {
            f.chips += 1;
        }
        Ok(f)
    }

    /// The bus, for what it can say of itself.
    #[must_use]
    pub const fn bus(&self) -> &B {
        &self.bus
    }

    /// Chips that answered.
    #[must_use]
    pub const fn chips(&self) -> u8 {
        self.chips
    }

    /// The ID and its complement as `chip` gives them, the chip in its
    /// normal mode: asked until two in a row are right (waking takes it a
    /// moment), or a while.
    fn answers(&mut self, chip: u8) -> (u16, u16) {
        let mut right = 0;
        let mut got = (0, 0);
        for _ in 0..1_000 {
            self.bus.write16(reg::MODE, NORMAL);
            self.bus.write16(reg::MODE_CONFIRM, !NORMAL & 0xFF);
            self.choose(chip);
            got = (self.word(reg::ID), self.word(reg::ID_CONFIRM));
            right = if got == (CHIP, !CHIP) { right + 1 } else { 0 };
            if right == 2 {
                break;
            }
        }
        got
    }

    fn choose(&mut self, chip: u8) {
        self.bus.write16(reg::SELECT, u16::from(chip));
        self.bus.write16(reg::CONTROL, 0x10);
    }

    fn word(&mut self, at: usize) -> u16 {
        self.bus.write16(reg::READ_OF, at as u16);
        self.bus.read16(at)
    }

    /// The byte register at `at`: an odd one is the high half of its word.
    fn byte(&mut self, at: usize) -> u8 {
        let w = {
            self.bus.write16(reg::READ_OF, at as u16);
            self.bus.read16(at & !1)
        };
        (if at & 1 == 0 { w } else { w >> 8 }) as u8
    }

    fn rest(&mut self, n: u32) {
        for _ in 0..n {
            self.bus.write16(reg::NOP, 0);
        }
    }

    fn sequence(&mut self, s: u8) {
        self.bus.write16(reg::SEQUENCE, u16::from(s));
    }

    fn command(&mut self, c: Command) {
        self.bus.write16(reg::COMMAND, c as u16);
    }

    fn ready(&mut self) -> Result<(), Error> {
        self.bus.write16(reg::READ_OF, reg::CONTROL as u16);
        for _ in 0..LOOKS {
            if self.bus.read16(reg::CONTROL) & 1 != 0 {
                return self.fine();
            }
        }
        Err(Error::Slow)
    }

    fn fine(&mut self) -> Result<(), Error> {
        match self.byte(reg::CONTROL) & ERRORS {
            0 => Ok(()),
            e => Err(Error::Flash(e)),
        }
    }

    /// What `chip` says of itself.
    pub fn about(&mut self, chip: u8) -> About {
        self.choose(chip);
        About {
            state: [reg::BUS, reg::START, reg::POWER, reg::CONTROL].map(|r| self.byte(r)),
            locks: self.byte(reg::LOCKS),
            areas: reg::AREAS.map(|r| self.word(r)),
            area_states: reg::AREA_STATES.map(|r| self.byte(r)),
        }
    }

    /// One page of `block`: its bytes and its spare ones, wrong bits put
    /// right. How many there were.
    ///
    /// Blocks work in pairs, one in each plane: the flash fetches the same
    /// page of both, and the odd one's bytes lie after the even one's.
    #[inline(never)]
    pub fn read(
        &mut self,
        chip: u8,
        block: u16,
        page: u8,
        mode: Mode,
        data: &mut [u8; PAGE],
        spare: &mut [u8; SPARE],
    ) -> Result<u8, Error> {
        if chip >= self.chips || block >= BLOCKS || page >= PAGES {
            return Err(Error::Range);
        }
        self.choose(chip);
        self.sequence(0);
        self.command(Command::Rest);
        self.rest(1);
        self.ready()?;

        self.sequence(0x0E);
        self.command(Command::FromStart);
        self.rest(1);
        match mode {
            Mode::Plain => {}
            Mode::Fast => {
                self.sequence(9);
                self.command(Command::Mode);
                self.command(Command::Fast);
                self.rest(1);
            }
            Mode::Reliable => {
                self.sequence(5);
                self.command(Command::Mode);
                self.rest(1);
            }
        }
        self.sequence(0x12);
        for plane in 0..2 {
            self.command(Command::PageAddress);
            self.rest(1);
            let at = u32::from(block & !1 | plane) * u32::from(PAGES) + u32::from(page);
            for b in &at.to_le_bytes()[..3] {
                self.bus.write16(reg::ADDRESS, u16::from(*b));
            }
            self.rest(1);
        }
        self.rest(1);
        self.fine()?;
        self.command(Command::Fetch);
        self.rest(2);
        self.ready()?;

        // the odd block's 528 bytes after the even one's, counted in fours
        self.command(Command::Place);
        self.rest(1);
        let place = (block & 1) * ((PAGE + SPARE) / 4) as u16;
        self.bus.write16(reg::ADDRESS, place);
        self.rest(1);
        self.command(Command::Give);

        // over 512 + 8 bytes and the code's 7: bit 15 on, 11 BCH, 12 the
        // spare bytes' own code
        self.bus
            .write16(reg::ECC, 0x8000 | 0x1000 | 0x0800 | 0x020F);
        self.rest(5);
        self.bus.write16(reg::READ_OF, reg::DATA as u16);
        for pair in data
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .chain(spare.as_chunks_mut::<2>().0)
        {
            *pair = self.bus.read16(reg::DATA).to_le_bytes();
        }
        self.rest(2);
        self.fine()?;
        let mut fixed = 0;
        let result = self.byte(reg::ECC_RESULT);
        // a blank page has no code, so it reads as nothing but wrong bits
        if result & 0xA0 == 0x80 {
            return Err(Error::Blank);
        }
        if result & 0x80 != 0 {
            let r = core::array::from_fn(|i| self.byte(reg::REMAINDER + i));
            let (n, bits) = bch::wrong_bits(&r).ok_or(Error::Unreadable)?;
            for b in &bits[..n] {
                let (at, bit) = (usize::from(b / 8), 1 << (b % 8));
                match at.checked_sub(PAGE) {
                    None => data[at] ^= bit,
                    Some(s) => spare[s] ^= bit,
                }
            }
            fixed = n as u8;
        }
        self.bus.write16(reg::DATA_END, 0);
        self.rest(1);
        Ok(fixed)
    }
}

/// Whether the factory found `block` good: `map` is the page of its list
/// that holds it (4,096 blocks a page, 1 = good).
#[must_use]
pub fn factory_good(map: &[u8; PAGE], block: u16) -> bool {
    map[usize::from(block / 8) % PAGE] >> (block % 8) & 1 != 0
}

#[cfg(test)]
mod tests;
