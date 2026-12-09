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
    /// Every write to the doorbells.
    bells: Vec<u32>,
}

/// The model's memory map: code start and end, WEP cache start and end,
/// templates' start and end, queues' start and end, pool start and end.
const MAP: [u32; 10] = [
    0, 0xA000, 0xA000, 0xA400, 0xA400, 0xB000, 0xB000, 0xC000, 0xC000, 0x14000,
];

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
            bells: Vec::new(),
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
            reg::INT_TRIGGER => {
                self.bells.push(v);
                if v & bell::COMMAND != 0 {
                    let m = (MAILBOX / 4) as usize;
                    let code = (self.mem[m] & 0xFFFF) as u16;
                    self.commands.push((code, self.mem[m + 1..m + 9].to_vec()));
                    let status = if self.fail == Some(code) { 2 } else { 1 };
                    // INTERROGATE of the memory map: its type and length,
                    // then MAP's words
                    if code == cmd::INTERROGATE
                        && self.mem[m + 1] & 0xFFFF == u32::from(ie::MEMORY_MAP)
                    {
                        self.mem[m + 2..m + 2 + MAP.len()].copy_from_slice(&MAP);
                    }
                    self.mem[m] = u32::from(code) | status << 16;
                    self.irq |= IRQ_CMD_DONE;
                }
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
    assert_eq!(chip.commands[2].1[..2], [at, 1968 - 4]);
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

/// The model's memory as bytes, low byte first in each word.
fn mem_bytes(chip: &Chip, addr: u32, n: usize) -> Vec<u8> {
    (0..n)
        .map(|i| {
            let a = addr as usize + i;
            chip.mem[a / 4].to_le_bytes()[a % 4]
        })
        .collect()
}

fn put_bytes(chip: &mut Chip, addr: u32, bytes: &[u8]) {
    for (i, b) in bytes.iter().enumerate() {
        let a = addr as usize + i;
        let mut w = chip.mem[a / 4].to_le_bytes();
        w[a % 4] = *b;
        chip.mem[a / 4] = u32::from_le_bytes(w);
    }
}

#[test]
fn bytes_go_and_come_at_every_alignment_leaving_their_neighbours() {
    for at in 0x4000u32..0x4004 {
        for n in [1usize, 2, 3, 4, 5, 7, 63, 64, 65, 130] {
            let mut chip = Chip::new(0x20);
            let fill: Vec<u8> = (0..200u32).map(|i| (i * 13 + 1) as u8).collect();
            put_bytes(&mut chip, 0x3FF0, &fill);
            let mut w = Window::new(chip, 0x20);
            let data: Vec<u8> = (0..n as u32).map(|i| (i * 31 + 7) as u8).collect();
            w.write_bytes(at, &data, &mut || {}).unwrap();
            let mut back = vec![0u8; n];
            w.read_bytes(at, &mut back, &mut || {}).unwrap();
            assert_eq!(back, data, "at {at:#x} n {n}");
            let chip = w.into_inner();
            let all = mem_bytes(&chip, 0x3FF0, 200);
            for (i, b) in all.iter().enumerate() {
                let a = 0x3FF0 + i as u32;
                if a < at || a >= at + n as u32 {
                    assert_eq!(*b, fill[i], "neighbour {a:#x} at {at:#x} n {n}");
                }
            }
        }
    }
}

#[test]
fn the_memory_map_is_asked_for_and_read() {
    let mut w = Window::new(Chip::new(0x400), 0x400);
    let m = w.memory_map(&mut || {}).unwrap();
    assert_eq!(
        m,
        MemoryMap {
            code_end: 0xA000,
            queue_start: 0xB000,
            queue_end: 0xC000,
            pool_start: 0xC000,
            pool_end: 0x14000,
        }
    );
    let chip = w.into_inner();
    assert_eq!(chip.commands[0].0, cmd::INTERROGATE);
    assert_eq!(chip.commands[0].1[0], 0x0028_0008, "type 8, 40 bytes");
}

const RXD: u32 = 0xB000;
const RXBUF: u32 = 0xC000;

fn rx_desc(chip: &mut Chip, ctl: u8, frame: &[u8]) {
    let mut d = [0u8; rx::LEN];
    d[rx::BUF..rx::BUF + 4].copy_from_slice(&RXBUF.to_le_bytes());
    d[rx::FRAME_LEN..rx::FRAME_LEN + 2].copy_from_slice(&(frame.len() as u16).to_le_bytes());
    d[rx::CTL] = ctl;
    d[rx::RATE] = 110;
    d[rx::STATUS] = 1;
    d[rx::SIGNAL] = 42;
    put_bytes(chip, RXD, &d);
    put_bytes(chip, RXBUF + rx::FRAME_AT, frame);
}

#[test]
fn a_received_frame_is_taken_read_and_given_back_with_its_doorbell() {
    let beacon: Vec<u8> = (0..77u32).map(|i| (i * 3) as u8).collect();
    let mut chip = Chip::new(0x20);
    rx_desc(&mut chip, 0xC1, &beacon);
    let mut w = Window::new(chip, 0x20);
    let f = w.rx_take(RXD, &mut || {}).unwrap().expect("a frame");
    assert_eq!(
        (f.buf, f.len, f.rate, f.status, f.signal),
        (RXBUF, 77, 110, 1, 42)
    );
    let mut out = [0u8; 2400];
    let n = w.rx_frame(&f, &mut out, &mut || {}).unwrap();
    assert_eq!(&out[..n], &beacon[..]);
    w.rx_give_back(&f, &mut || {}).unwrap();
    let chip = w.into_inner();
    assert_eq!(
        mem_bytes(&chip, RXD + rx::CTL as u32, 1),
        [(0xC1 & rx::KEEP) | rx::DONE]
    );
    assert_eq!(
        mem_bytes(&chip, RXD + rx::RATE as u32, 1),
        [110],
        "the control alone written"
    );
    assert!(chip.bells.iter().any(|b| b & bell::RX != 0));
}

#[test]
fn a_descriptor_the_chip_owns_or_reclaims_is_left_and_a_gone_chip_said() {
    for ctl in [0x00u8, 0x40, 0x80, 0xC8] {
        let mut chip = Chip::new(0x20);
        rx_desc(&mut chip, ctl, &[1, 2, 3]);
        let mut w = Window::new(chip, 0x20);
        assert_eq!(w.rx_take(RXD, &mut || {}), Ok(None), "ctl {ctl:#x}");
    }
    let mut chip = Chip::new(0x20);
    chip.gone = true;
    let mut w = Window::new(chip, 0x20);
    assert!(w.rx_take(RXD, &mut || {}).is_err());
}

const TXD: u32 = 0xB400;
const TXBUF: u32 = 0xD000;

fn tx_desc(chip: &mut Chip, ctl: u8) {
    let mut d = [0u8; tx::LEN];
    d[tx::BUF..tx::BUF + 4].copy_from_slice(&TXBUF.to_le_bytes());
    d[tx::CTL] = ctl;
    put_bytes(chip, TXD, &d);
}

#[test]
fn a_frame_is_sent_through_a_free_descriptor_and_its_result_read() {
    let probe: Vec<u8> = (0..50u32).map(|i| (i ^ 0x33) as u8).collect();
    let mut chip = Chip::new(0x20);
    tx_desc(&mut chip, tx::FREE);
    let mut w = Window::new(chip, 0x20);
    assert_eq!(w.tx_done(TXD, &mut || {}), Ok(None));
    assert_eq!(w.tx_send(TXD, &probe, 10, false, &mut || {}), Ok(true));
    // the chip's now: a second send through it is refused
    assert_eq!(w.tx_send(TXD, &probe, 10, false, &mut || {}), Ok(false));
    let mut chip = w.into_inner();
    assert_eq!(mem_bytes(&chip, TXBUF + tx::FRAME_AT, 50), probe);
    assert_eq!(mem_bytes(&chip, TXD + tx::FRAME_LEN as u32, 2), [50, 0]);
    assert_eq!(mem_bytes(&chip, TXD + tx::RATE as u32, 1), [10]);
    assert_eq!(mem_bytes(&chip, TXD + tx::CTL as u32, 1), [tx::FIRST_FRAG]);
    assert!(chip.bells.iter().any(|b| b & bell::TX != 0));
    // the chip sends it and reports
    put_bytes(
        &mut chip,
        TXD + tx::CTL as u32,
        &[tx::DONE | tx::FIRST_FRAG],
    );
    put_bytes(&mut chip, TXD + tx::RESULT as u32, &[0, 2, 0, 1]);
    let mut w = Window::new(chip, 0x20);
    let done = w.tx_done(TXD, &mut || {}).unwrap().expect("done");
    assert_eq!(
        done,
        TxDone {
            result: [0, 2, 0, 1],
            rate: 10
        }
    );
    assert_eq!(w.tx_done(TXD, &mut || {}), Ok(None), "free again");
    assert_eq!(w.tx_send(TXD, &probe, 110, true, &mut || {}), Ok(true));
    let chip = w.into_inner();
    assert_eq!(
        mem_bytes(&chip, TXD + tx::CTL as u32, 1),
        [tx::FIRST_FRAG | tx::SHORT_PREAMBLE]
    );
}

#[test]
fn the_rings_fit_the_queue_area_and_shrink_when_it_is_small() {
    let map = MemoryMap {
        code_end: 0xA000,
        queue_start: 0xB000,
        queue_end: 0xC000,
        pool_start: 0xC000,
        pool_end: 0x14000,
    };
    let r = Rings::plan(&map).expect("fits");
    assert_eq!((r.tx, r.tx_n, r.rx_n), (0xB000, TX_WANT, RX_WANT));
    assert_eq!(r.rx, 0xB000 + 16 * TX_STRIDE);
    assert_eq!(r.end, r.rx + 32 * RX_STRIDE);
    assert!(r.end + POOL_RECORDS <= map.queue_end);
    assert_eq!(r.tx_desc(16), r.tx, "wraps");
    assert_eq!(r.rx_desc(33), r.rx + RX_STRIDE);
    // a small area: both halved until they fit
    let small = MemoryMap {
        queue_end: 0xB000 + 8 * TX_STRIDE + 16 * RX_STRIDE + POOL_RECORDS,
        ..map
    };
    let s = Rings::plan(&small).expect("fits halved");
    assert_eq!((s.tx_n, s.rx_n), (8, 16));
    assert_eq!(
        Rings::plan(&MemoryMap {
            queue_end: 0xB010,
            ..map
        }),
        None
    );
    assert_eq!(
        Rings::plan(&MemoryMap {
            queue_end: 0xA000,
            ..map
        }),
        None,
        "backwards"
    );
    assert_eq!(r.tx_buf, 0x14000 - 16 * TX_BLOCK, "the pool's end");
    // a small pool: fewer transmit blocks
    let tight = Rings::plan(&MemoryMap {
        pool_end: 0xC000 + 16 * TX_BLOCK,
        ..map
    })
    .unwrap();
    assert_eq!(tight.tx_n, 8);
}

#[test]
fn the_rings_are_laid_linked_and_configured_as_windows_mobile_does() {
    let mut w = Window::new(Chip::new(0x400), 0x400);
    let map = w.memory_map(&mut || {}).unwrap();
    let r = Rings::plan(&map).unwrap();
    w.lay_rings(&r, &mut || {}).unwrap();
    let chip = w.into_inner();
    let word = |a: u32| u32::from_le_bytes(mem_bytes(&chip, a, 4).try_into().unwrap());
    for i in 0..r.tx_n {
        let d = r.tx_desc(i);
        assert_eq!(word(d), r.tx_desc(i + 1), "tx {i} linked");
        assert_eq!(mem_bytes(&chip, d + tx::CTL as u32, 1), [tx::FREE]);
        assert_eq!(mem_bytes(&chip, d + tx::RATE2 as u32, 1), [10]);
        assert_eq!(
            word(d + tx::BUF as u32),
            r.tx_block(i),
            "tx {i}'s own block"
        );
        assert_eq!(
            word(r.tx_block(i)),
            r.tx_block(i) + BLOCK,
            "its blocks linked"
        );
        assert_eq!(word(r.tx_block(i) + BLOCK), 0, "its chain ends");
        assert!(
            r.tx_block(i) >= 0xC000 && r.tx_block(i) + TX_BLOCK <= 0x14000,
            "in the pool"
        );
    }
    assert_eq!(word(r.tx_desc(r.tx_n - 1)), r.tx, "the last to the first");
    for i in 0..r.rx_n {
        let d = r.rx_desc(i);
        assert_eq!(word(d), r.rx_desc(i + 1), "rx {i} linked");
        assert!(
            mem_bytes(&chip, d + 4, RX_STRIDE as usize - 4)
                .iter()
                .all(|b| *b == 0)
        );
    }
    let (code, p) = chip.commands.last().unwrap();
    assert_eq!(*code, cmd::CONFIGURE);
    assert_eq!(p[0], 0x001C_0003, "type 3, one queue's 0x1C bytes");
    assert_eq!(
        p[1],
        16 * TX_STRIDE + 32 * RX_STRIDE + POOL_RECORDS,
        "area size"
    );
    assert_eq!(p[2], r.rx);
    assert_eq!(p[3] & 0xFFFF, 0x0101, "options 1, one transmit queue");
    assert_eq!((p[4], p[5], p[6]), (r.end, r.end + 8, r.tx));
}

#[test]
fn a_send_never_writes_through_a_zero_buffer_or_past_its_block() {
    let mut chip = Chip::new(0x400);
    let mut d = [0u8; tx::LEN];
    d[tx::CTL] = tx::FREE;
    put_bytes(&mut chip, TXD, &d);
    let mut w = Window::new(chip, 0x400);
    assert_eq!(
        w.tx_send(TXD, &[0x40; 30], 10, false, &mut || {}),
        Ok(false),
        "buffer 0"
    );
    let mut chip = w.into_inner();
    assert!(
        mem_bytes(&chip, 0, 40).iter().all(|b| *b == 0),
        "address 0 untouched"
    );
    tx_desc(&mut chip, tx::FREE);
    let mut w = Window::new(chip, 0x400);
    let big: Vec<u8> = (0..=TX_ROOM).map(|i| (i * 7 + 1) as u8).collect();
    assert_eq!(
        w.tx_send(TXD, &big, 10, false, &mut || {}),
        Ok(false),
        "past its area"
    );
    assert_eq!(
        w.tx_send(TXD, &big[1..], 10, false, &mut || {}),
        Ok(true),
        "a full area"
    );
    // Split across the linked blocks, each after its link word.
    let chip = w.into_inner();
    let buf = u32::from_le_bytes(
        mem_bytes(&chip, TXD + tx::BUF as u32, 4)
            .try_into()
            .unwrap(),
    );
    let part = (BLOCK - tx::FRAME_AT) as usize;
    assert_eq!(mem_bytes(&chip, buf + tx::FRAME_AT, part), big[1..=part]);
    assert_eq!(
        mem_bytes(&chip, buf + BLOCK + tx::FRAME_AT, part),
        big[1 + part..]
    );
}

#[test]
fn bring_up_follows_windows_mobiles_order_and_ends_with_init_memory() {
    let mut w = Window::new(Chip::new(0x400), 0x400);
    let r = w.bring_up(&mut || {}).unwrap();
    w.enable(6, &mut || {}).unwrap();
    let chip = w.into_inner();
    // The test chip answers MAP as it stands: the queues from 0xB000.
    assert_eq!(r.tx, 0xB000);
    let sent: Vec<(u16, u16)> = chip
        .commands
        .iter()
        .filter(|(c, _)| *c != cmd::INTERROGATE)
        .map(|(c, p)| (*c, p.first().map_or(0, |v| (*v & 0xFFFF) as u16)))
        .collect();
    let c = cmd::CONFIGURE;
    assert_eq!(
        sent.iter().map(|s| s.0).collect::<Vec<_>>(),
        [
            c,
            c,
            c,
            0x16,
            0x15,
            0x14,
            0x13,
            CONFIG_TIM,
            c,
            c,
            c,
            c,
            c,
            cmd::INIT_MEMORY,
            cmd::ENABLE_TX,
            cmd::ENABLE_RX
        ],
        "map, WEP, map, templates, map, block size, rings, map, pools, memory, on"
    );
    let ies: Vec<u16> = sent.iter().filter(|s| s.0 == c).map(|s| s.1).collect();
    assert_eq!(
        ies,
        [
            ie::MEMORY_MAP,
            ie::WEP_OPTIONS,
            ie::MEMORY_MAP,
            ie::MEMORY_MAP,
            ie::BLOCK_SIZE,
            ie::QUEUE_CONFIG,
            ie::MEMORY_MAP,
            ie::MEMORY_CONFIG
        ]
    );
    // The pools: the pool's start after the queues, our transmit blocks
    // at its end, the receive blocks between.
    let (_, m) = chip
        .commands
        .iter()
        .rev()
        .find(|(k, p)| *k == c && p[0] & 0xFFFF == u32::from(ie::MEMORY_CONFIG))
        .unwrap();
    assert_eq!(m[3], 0xC000, "the pool after the queues, on 256 bytes");
    assert_eq!(m[4], r.tx_buf);
    assert_eq!(m[5] & 0xFFFF, (r.tx_buf - 0xC000) / BLOCK);
    assert_eq!(m[5] >> 16, (0x14000 - r.tx_buf) / BLOCK);
    // ENABLE_TX and ENABLE_RX carry the channel.
    let n = chip.commands.len();
    assert_eq!(chip.commands[n - 2].1[0] & 0xFF, 6);
    assert_eq!(chip.commands[n - 1].1[0] & 0xFF, 6);
}
