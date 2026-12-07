//! The driver against a model of the chip (the register behaviour
//! acx100.md records, nothing more): the same model the emulator's ACX100
//! follows (R569's next step), so the driver, the model and the X51v's
//! answers are one story.

use super::*;
use std::collections::HashMap;

/// A firmware file as the ROM holds one: checksum, length, image.
fn file(image: &[u8]) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(&[0; 4]);
    f.extend_from_slice(&(image.len() as u32).to_le_bytes());
    f.extend_from_slice(image);
    let sum = f[4..]
        .iter()
        .fold(0u32, |s, &b| s.wrapping_add(u32::from(b)));
    f[..4].copy_from_slice(&sum.to_le_bytes());
    f
}

const MAILBOX: u32 = 0x1_0000;

struct Chip {
    direct_below: u32,
    regs: HashMap<u32, u32>,
    mem: Vec<u32>,
    pair: u32,
    slave: u32,
    irq: u32,
    gone: bool,
    /// Writes to this chip address go wrong this many more times.
    tear: Option<(u32, u32)>,
    /// The slave address reads this many words behind, this many times.
    lag: u32,
    commands: Vec<(u16, Vec<u32>)>,
    fail: Option<u16>,
    went_direct_past: bool,
}

impl Chip {
    fn new(direct_below: u32) -> Self {
        let mut regs = HashMap::new();
        regs.insert(reg::CMD_MAILBOX, MAILBOX);
        Self {
            direct_below,
            regs,
            mem: vec![0; 0x1_0000],
            pair: 0,
            slave: 0,
            irq: 0,
            gone: false,
            tear: None,
            lag: 0,
            commands: Vec::new(),
            fail: None,
            went_direct_past: false,
        }
    }

    fn auto(&self) -> bool {
        self.regs.get(&reg::SLV_MEM_CTL).copied() == Some(AUTO_INCREMENT)
    }

    fn reg_read(&mut self, r: u32) -> u32 {
        match r {
            reg::ID => ACX100_ID,
            reg::IRQ_STATUS => self.irq,
            reg::SLV_MEM_ADDR => {
                if self.lag > 0 {
                    self.lag -= 1;
                    self.slave.wrapping_sub(4)
                } else {
                    self.slave
                }
            }
            reg::SLV_MEM_DATA => {
                let v = self.mem[(self.slave / 4) as usize];
                if self.auto() {
                    self.slave += 4;
                }
                v
            }
            _ => self.regs.get(&r).copied().unwrap_or(0),
        }
    }

    fn reg_write(&mut self, r: u32, v: u32) {
        match r {
            reg::SLV_MEM_ADDR => self.slave = v,
            reg::SLV_MEM_DATA => {
                let mut v = v;
                if let Some((at, n)) = self.tear
                    && at == self.slave
                    && n > 0
                {
                    v ^= 1;
                    self.tear = Some((at, n - 1));
                }
                self.mem[(self.slave / 4) as usize] = v;
                if self.auto() {
                    self.slave += 4;
                }
            }
            reg::IRQ_ACK => self.irq &= !v,
            reg::ECPU_CTL => {
                let was = self.regs.get(&r).copied().unwrap_or(0);
                if was & 1 != 0 && v & 1 == 0 {
                    self.irq |= IRQ_FW_READY;
                }
                self.regs.insert(r, v);
            }
            reg::INT_TRIGGER if v & 1 != 0 => {
                let m = (MAILBOX / 4) as usize;
                let code = (self.mem[m] & 0xFFFF) as u16;
                self.commands.push((code, self.mem[m + 1..m + 3].to_vec()));
                let status = if self.fail == Some(code) { 2 } else { 1 };
                self.mem[m] = u32::from(code) | status << 16;
                self.irq |= IRQ_CMD_DONE;
            }
            _ => {
                self.regs.insert(r, v);
            }
        }
    }
}

impl RegisterBus for Chip {
    fn read32(&mut self, offset: usize) -> u32 {
        if self.gone {
            return GONE;
        }
        match offset {
            8 => self.reg_read(self.pair),
            o => {
                self.went_direct_past |= o as u32 >= self.direct_below;
                self.reg_read(o as u32)
            }
        }
    }

    fn write32(&mut self, offset: usize, value: u32) {
        if self.gone {
            return;
        }
        match offset {
            4 => self.pair = value,
            8 => self.reg_write(self.pair, value),
            o => {
                self.went_direct_past |= o as u32 >= self.direct_below;
                self.reg_write(o as u32, value);
            }
        }
    }
}

fn mac() -> Vec<u8> {
    (0..1001u32).map(|i| (i * 7 + 3) as u8).collect()
}

#[test]
fn a_firmware_file_is_taken_only_whole_and_true() {
    let f = file(&mac());
    let img = Image::parse(&f).expect("a true file");
    assert_eq!(img.len(), 1001);
    // A flipped byte, a short file, a length that isn't the file's.
    let mut bad = f.clone();
    bad[100] ^= 0x10;
    assert_eq!(Image::parse(&bad).err(), Some(Error::BadImage));
    assert_eq!(Image::parse(&f[..f.len() - 1]).err(), Some(Error::BadImage));
    assert_eq!(Image::parse(&f[..7]).err(), Some(Error::BadImage));
    let mut long = f.clone();
    long[4] = long[4].wrapping_add(1);
    assert_eq!(Image::parse(&long).err(), Some(Error::BadImage));
}

#[test]
fn the_image_goes_to_the_chip_first_byte_high_and_padded() {
    let f = file(&[1, 2, 3, 4, 5, 6]);
    let img = Image::parse(&f).unwrap();
    assert_eq!(img.words().collect::<Vec<_>>(), [0x0102_0304, 0x0506_0000]);
}

#[test]
fn the_window_goes_direct_only_under_its_bound() {
    for bound in [0x400, 0x20] {
        let mut w = Window::new(Chip::new(bound), bound);
        w.write(reg::SLV_MEM_CTL, 7);
        w.write(reg::IRQ_MASK, 9);
        w.write(reg::RESET_808, 5);
        assert_eq!(
            (
                w.read(reg::SLV_MEM_CTL),
                w.read(reg::IRQ_MASK),
                w.read(reg::RESET_808)
            ),
            (7, 9, 5)
        );
        assert_eq!(w.read(reg::ID), ACX100_ID);
        assert!(!w.into_inner().went_direct_past, "bound {bound:#x}");
    }
}

#[test]
fn the_start_downloads_the_mac_checks_it_and_waits_for_the_firmware() {
    let image = mac();
    let f = file(&image);
    let img = Image::parse(&f).unwrap();
    let mut w = Window::new(Chip::new(0x400), 0x400);
    let mut pauses = 0;
    w.start(&img, &mut [0; 64], &mut || pauses += 1)
        .expect("started");
    let chip = w.into_inner();
    let words: Vec<u32> = img.words().collect();
    assert_eq!(&chip.mem[..words.len()], &words[..]);
    // The CPU let go, the "up" acknowledged, the slave registers as found.
    assert_eq!(chip.regs[&reg::ECPU_CTL] & 1, 0);
    assert_eq!(chip.irq, 0);
    assert_eq!(chip.regs[&reg::SLV_MEM_CTL], 0);
    assert_eq!(chip.regs[&reg::GPIO_OUT] & (1 << 9), 1 << 9);
}

#[test]
fn a_chip_that_isnt_an_acx100_or_isnt_there_is_left_untouched() {
    let f = file(&mac());
    let img = Image::parse(&f).unwrap();
    struct Other(Chip);
    impl RegisterBus for Other {
        fn read32(&mut self, o: usize) -> u32 {
            if o == 8 && self.0.pair == reg::ID {
                0x1234_5678
            } else {
                self.0.read32(o)
            }
        }
        fn write32(&mut self, o: usize, v: u32) {
            self.0.write32(o, v);
        }
    }
    let mut w = Window::new(Other(Chip::new(0x400)), 0x400);
    assert_eq!(
        w.start(&img, &mut [0; 64], &mut || {}),
        Err(Error::NotAcx100(0x1234_5678))
    );
    assert!(w.into_inner().0.mem.iter().all(|&m| m == 0));
    // Off or gone: an error at once, no waits.
    let mut chip = Chip::new(0x400);
    chip.gone = true;
    let mut w = Window::new(chip, 0x400);
    let mut pauses = 0;
    assert_eq!(
        w.start(&img, &mut [0; 64], &mut || pauses += 1),
        Err(Error::Gone)
    );
    assert_eq!(pauses, 0);
}

#[test]
fn a_torn_download_is_found_rewritten_and_given_up_only_when_it_stays_torn() {
    let f = file(&mac());
    let img = Image::parse(&f).unwrap();
    let mut chip = Chip::new(0x400);
    chip.tear = Some((0x80, 1));
    let mut w = Window::new(chip, 0x400);
    w.download(0, &img, &mut [0; 16], &mut || {})
        .expect("rewritten");
    let chip = w.into_inner();
    assert_eq!(chip.mem[0x80 / 4], img.words().nth(0x80 / 4).unwrap());

    let mut chip = Chip::new(0x400);
    chip.tear = Some((0x80, DOWNLOAD_TRIES));
    let mut w = Window::new(chip, 0x400);
    assert_eq!(
        w.download(0, &img, &mut [0; 16], &mut || {}),
        Err(Error::Torn(0x80))
    );
}

#[test]
fn a_lagging_address_is_waited_for_and_a_stuck_one_given_up() {
    let mut chip = Chip::new(0x400);
    chip.mem[4..8].copy_from_slice(&[1, 2, 3, 4]);
    chip.lag = 3;
    let mut w = Window::new(chip, 0x400);
    let mut out = [0; 4];
    let mut pauses = 0;
    w.read_mem(16, &mut out, &mut || pauses += 1)
        .expect("caught up");
    assert_eq!((out, pauses), ([1, 2, 3, 4], 3));
    let mut chip = Chip::new(0x400);
    chip.lag = LAG_WAITS + 1;
    let mut w = Window::new(chip, 0x400);
    assert_eq!(w.read_mem(16, &mut out, &mut || {}), Err(Error::Lagged));
}

#[test]
fn the_radio_goes_up_by_sleep_download_wake_and_radioinit() {
    let radio: Vec<u8> = (0..1968u32).map(|i| (i ^ 0x5A) as u8).collect();
    let f = file(&radio);
    let img = Image::parse(&f).unwrap();
    let mut w = Window::new(Chip::new(0x20), 0x20);
    let at = 0x2_0000;
    w.upload_radio(at, &img, &mut [0; 64], &mut || {})
        .expect("radio up");
    let chip = w.into_inner();
    let codes: Vec<u16> = chip.commands.iter().map(|c| c.0).collect();
    assert_eq!(codes, [cmd::SLEEP, cmd::WAKE, cmd::RADIOINIT]);
    assert_eq!(chip.commands[2].1, [at, 1968 - 4]);
    let words: Vec<u32> = img.words().collect();
    let a = (at / 4) as usize;
    assert_eq!(&chip.mem[a..a + words.len()], &words[..]);
}

#[test]
fn a_command_the_firmware_refuses_says_its_status() {
    let mut chip = Chip::new(0x400);
    chip.fail = Some(cmd::WAKE);
    let mut w = Window::new(chip, 0x400);
    assert_eq!(
        w.command(cmd::WAKE, &[], &mut [], 1, &mut || {}),
        Err(Error::Command {
            code: cmd::WAKE,
            status: 2
        })
    );
}
