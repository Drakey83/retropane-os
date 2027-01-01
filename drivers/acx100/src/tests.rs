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
    /// A frame arriving as the chip's DMA would, at any moment: after this
    /// many more reads of chip memory, these words are written from this
    /// address (the descriptor's new fields, R633).
    arrive: Option<(u32, u32, Vec<u32>)>,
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
            arrive: None,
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
                if let Some((n, at, words)) = &mut self.arrive {
                    if *n == 0 {
                        for (i, w) in words.iter().enumerate() {
                            self.mem[(*at / 4) as usize + i] = *w;
                        }
                        self.arrive = None;
                    } else {
                        *n -= 1;
                    }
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
fn the_interrupt_output_unmasks_only_what_the_host_wakes_on() {
    let mut w = Window::new(Chip::new(0x400), 0x400);
    w.interrupts_out(IRQ_WAKE);
    // the mask is the complement: receive, send done, info, restart open
    let mask = w.read(reg::IRQ_MASK);
    assert_eq!(mask & IRQ_WAKE, 0);
    assert_eq!(mask | IRQ_WAKE, 0xFFFF);
    assert_eq!(IRQ_WAKE, 0x440B);
    assert_eq!(w.read(reg::FEMR), 0x8000);
    // off: every source masked, the card's line quiet
    w.interrupts_out(0);
    assert_eq!((w.read(reg::IRQ_MASK), w.read(reg::FEMR)), (0xFFFF, 0));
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

/// The firmware restarting itself (R652) shows in one read, without the
/// bit being taken from the start that follows; that start waits for no
/// command of the chip's last life and looks at none of its rings.
#[test]
fn a_restarted_firmware_is_seen_and_the_chip_starts_afresh() {
    let image = mac();
    let f = file(&image);
    let img = Image::parse(&f).unwrap();
    let mut w = Window::new(Chip::new(0x400), 0x400);
    w.start(&img, &mut [0; 64], &mut || ()).unwrap();
    assert!(!w.restarted());
    w.pending = true;
    w.rx_ring = (0x100, 4);
    w.rx_reclaim = (2, 1);
    w.bus.irq |= IRQ_FW_READY;
    assert!(w.restarted());
    assert!(w.restarted(), "left for the start to take");
    w.start(&img, &mut [0; 64], &mut || ()).unwrap();
    assert!(!w.restarted());
    assert!(!w.pending);
    assert_eq!((w.rx_ring, w.rx_reclaim), ((0, 0), (0, 0)));
    w.bus.gone = true;
    assert!(w.restarted(), "a chip gone from the bus too");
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
fn a_received_level_reads_as_dbm_on_a_half_db_step() {
    // R648's provisional scale: the access point's 80 is -60 dBm
    assert_eq!(crate::level_dbm(80), -60);
    assert_eq!(crate::level_dbm(0), -100);
    assert_eq!(crate::level_dbm(255), 27);
    assert!(crate::level_dbm(94) > crate::level_dbm(37));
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
fn a_descriptor_the_chip_owns_is_left_and_a_gone_chip_said() {
    for ctl in [0x00u8, 0x40, 0x80] {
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

/// Rings of `tx_n` transmit descriptors from 0xB400, the area from 0xD000.
fn small_rings(tx_n: u16) -> Rings {
    Rings {
        tx: 0xB400,
        tx_n,
        rx: 0xB400 + u32::from(tx_n) * TX_STRIDE,
        rx_n: 2,
        end: 0xB400 + u32::from(tx_n) * TX_STRIDE + 2 * RX_STRIDE,
        tx_buf: 0xD000,
    }
}

/// Every transmit descriptor of `r` free, as `lay_rings` leaves them.
fn free_descs(chip: &mut Chip, r: &Rings) {
    for i in 0..r.tx_n {
        let mut d = [0u8; tx::LEN];
        d[tx::CTL] = tx::FREE;
        put_bytes(chip, r.tx_desc(i), &d);
    }
}

fn word(chip: &Chip, a: u32) -> u32 {
    u32::from_le_bytes(mem_bytes(chip, a, 4).try_into().unwrap())
}

/// The frame a descriptor's chain carries, read the way the chip reads it
/// (`len` bytes along the links, each block after its link word), and the
/// blocks it used; panics on a chain that ends early, runs on past the
/// frame, or leaves `span`.
fn gather(chip: &Chip, desc: u32, span: (u32, u32)) -> (Vec<u8>, Vec<u32>) {
    let len = usize::from(u16::from_le_bytes(
        mem_bytes(chip, desc + tx::FRAME_LEN as u32, 2)
            .try_into()
            .unwrap(),
    ));
    let mut at = word(chip, desc + tx::BUF as u32);
    let (mut out, mut used) = (Vec::new(), Vec::new());
    loop {
        assert!(
            at >= span.0 && at + BLOCK <= span.1 && at.is_multiple_of(BLOCK),
            "block 0x{at:X} outside the transmit area {span:X?}"
        );
        used.push(at);
        let take = (len - out.len()).min(BLOCK_ROOM);
        out.extend(mem_bytes(chip, at + tx::FRAME_AT, take));
        let w = word(chip, at);
        if out.len() == len {
            assert_eq!(w, CHAIN_END, "the chain ends at the frame's end");
            return (out, used);
        }
        at = linked(w).expect("the chain ended before the frame");
    }
}

#[test]
fn a_link_word_is_the_address_over_32_and_the_end_its_own_bit() {
    assert_eq!(link(0xD100), 0xD100 >> 5);
    assert_eq!(linked(link(0xD100)), Some(0xD100));
    assert_eq!(linked(link(0x13F00)), Some(0x13F00));
    assert_eq!(linked(CHAIN_END), None);
    // the end bit wins over any address left in the word
    assert_eq!(linked(CHAIN_END | link(0xD100)), None);
}

#[test]
fn a_frame_is_sent_along_a_chain_and_its_result_read() {
    let r = small_rings(4);
    let mut chip = Chip::new(0x20);
    free_descs(&mut chip, &r);
    let mut area = TxArea::new(&r);
    assert_eq!(area.free_blocks(), 8);
    let mut w = Window::new(chip, 0x20);
    assert_eq!(w.tx_done(&mut area, &mut || {}), Ok(None), "nothing sent");
    let probe: Vec<u8> = (0..50u32).map(|i| (i ^ 0x33) as u8).collect();
    assert_eq!(
        w.tx_send(&mut area, &probe, 10, false, &mut || {}),
        Ok(true)
    );
    assert_eq!((area.free_blocks(), area.in_flight()), (7, 1));
    let mut chip = w.into_inner();
    let d0 = r.tx_desc(0);
    assert_eq!(gather(&chip, d0, area.span()).0, probe);
    assert_eq!(word(&chip, d0 + tx::BUF as u32), 0xD000);
    assert_eq!(mem_bytes(&chip, d0 + tx::RATE as u32, 1), [10]);
    assert_eq!(mem_bytes(&chip, d0 + tx::CTL as u32, 1), [tx::FIRST_FRAG]);
    assert!(chip.bells.iter().any(|b| b & bell::TX != 0));
    // not done yet: nothing comes back
    let mut w = Window::new(chip, 0x20);
    assert_eq!(w.tx_done(&mut area, &mut || {}), Ok(None));
    chip = w.into_inner();
    put_bytes(&mut chip, d0 + tx::CTL as u32, &[tx::DONE | tx::FIRST_FRAG]);
    put_bytes(&mut chip, d0 + tx::RESULT as u32, &[0, 2, 0, 1]);
    let mut w = Window::new(chip, 0x20);
    let done = w.tx_done(&mut area, &mut || {}).unwrap().expect("done");
    assert_eq!(
        done,
        TxDone {
            result: [0, 2, 0, 1],
            rate: 10,
            asked: 10
        }
    );
    assert_eq!(
        (area.free_blocks(), area.in_flight()),
        (8, 0),
        "its block back"
    );
    let chip = w.into_inner();
    assert_eq!(mem_bytes(&chip, d0 + tx::CTL as u32, 1), [tx::FREE]);
    // the results zeroed: the firmware adds to them, never clears them
    assert_eq!(mem_bytes(&chip, d0 + tx::RESULT as u32, 4), [0; 4]);
}

#[test]
fn a_full_size_frame_chains_ten_blocks_in_windows_mobiles_format() {
    let r = small_rings(8);
    let mut chip = Chip::new(0x400);
    free_descs(&mut chip, &r);
    let mut area = TxArea::new(&r);
    let mut w = Window::new(chip, 0x400);
    let big: Vec<u8> = (0..MAX_FRAME).map(|i| (i * 7 + 1) as u8).collect();
    assert_eq!(w.tx_send(&mut area, &big, 10, false, &mut || {}), Ok(true));
    let chip = w.into_inner();
    let (got, used) = gather(&chip, r.tx_desc(0), area.span());
    assert_eq!(got, big);
    assert_eq!(used.len(), 10, "2,346 bytes in ten 252-byte blocks");
    for pair in used.windows(2) {
        assert_eq!(word(&chip, pair[0]), pair[1] >> 5, "the next block over 32");
    }
    let mut w = Window::new(chip, 0x400);
    let over: Vec<u8> = vec![0x55; MAX_FRAME + 1];
    assert_eq!(
        w.tx_send(&mut area, &over, 10, false, &mut || {}),
        Ok(false),
        "past 802.11's largest frame"
    );
    assert_eq!(
        w.tx_send(&mut area, &[], 10, false, &mut || {}),
        Ok(false),
        "empty"
    );
}

#[test]
fn sends_wrap_the_area_and_never_leave_it_or_overrun_a_send_in_flight() {
    // The guard R627 asked for: whatever the sizes, every block a chain
    // uses is inside the transmit area (never the receive blocks below it
    // or past the pool's end), and no two sends in flight share a block.
    let r = small_rings(4);
    let mut chip = Chip::new(0x400);
    free_descs(&mut chip, &r);
    let mut area = TxArea::new(&r);
    let span = area.span();
    assert_eq!(span, (0xD000, 0xD000 + 8 * BLOCK));
    // the receive side and the pool past the area hold a pattern a stray
    // write would break
    put_bytes(&mut chip, 0xC000, &[0xA5; 0x1000]);
    put_bytes(&mut chip, span.1, &[0x5A; 0x400]);
    let sizes = [
        600usize, 30, 1500, 253, 252, 2000, 1, 900, 760, 504, 505, 77,
    ];
    let mut flying: Vec<(u32, Vec<u8>)> = Vec::new();
    for (k, &n) in sizes.iter().cycle().take(60).enumerate() {
        let frame: Vec<u8> = (0..n).map(|i| (i + k * 13) as u8).collect();
        loop {
            let desc = area.next_desc();
            let mut w = Window::new(chip, 0x400);
            let sent = w.tx_send(&mut area, &frame, 10, false, &mut || {}).unwrap();
            chip = w.into_inner();
            if sent {
                flying.push((desc, frame.clone()));
                break;
            }
            // full: the chip finishes the oldest, which must be intact
            assert!(
                !flying.is_empty(),
                "a {n}-byte frame refused with nothing in flight"
            );
            let (old, want) = flying.remove(0);
            assert_eq!(
                gather(&chip, old, span).0,
                want,
                "an earlier send overwritten"
            );
            put_bytes(&mut chip, old + tx::CTL as u32, &[tx::DONE]);
            let mut w = Window::new(chip, 0x400);
            assert!(w.tx_done(&mut area, &mut || {}).unwrap().is_some());
            chip = w.into_inner();
        }
        // every send in flight still reads whole, its blocks its own
        let mut all: Vec<u32> = Vec::new();
        for (d, want) in &flying {
            let (got, used) = gather(&chip, *d, span);
            assert_eq!(&got, want);
            all.extend(used);
        }
        let n_all = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n_all, "two sends in flight share a block");
    }
    assert!(mem_bytes(&chip, 0xC000, 0x1000).iter().all(|b| *b == 0xA5));
    assert!(mem_bytes(&chip, span.1, 0x400).iter().all(|b| *b == 0x5A));
}

#[test]
fn a_send_waits_for_a_free_descriptor_even_with_blocks_free() {
    let r = small_rings(2);
    let mut chip = Chip::new(0x400);
    free_descs(&mut chip, &r);
    let mut area = TxArea::new(&r);
    let mut w = Window::new(chip, 0x400);
    assert_eq!(
        w.tx_send(&mut area, &[1; 10], 10, false, &mut || {}),
        Ok(true)
    );
    assert_eq!(
        w.tx_send(&mut area, &[2; 10], 10, false, &mut || {}),
        Ok(true)
    );
    assert_eq!(area.free_blocks(), 2);
    assert_eq!(
        w.tx_send(&mut area, &[3; 10], 10, false, &mut || {}),
        Ok(false),
        "both descriptors the chip's"
    );
    // a descriptor the chip still owns is never sent through
    let mut chip = w.into_inner();
    let mut area2 = TxArea::new(&r);
    put_bytes(&mut chip, r.tx_desc(0) + tx::CTL as u32, &[0x00]);
    let mut w = Window::new(chip, 0x400);
    assert_eq!(
        w.tx_send(&mut area2, &[4; 10], 10, false, &mut || {}),
        Ok(false)
    );
    assert_eq!(area2.free_blocks(), 4, "nothing taken");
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
    assert_eq!(r.rx, 0xB000 + 8 * TX_STRIDE);
    assert_eq!(r.end, r.rx + 16 * RX_STRIDE);
    assert!(r.end + POOL_RECORDS <= map.queue_end);
    assert_eq!(r.tx_desc(8), r.tx, "wraps");
    assert_eq!(r.rx_desc(17), r.rx + RX_STRIDE);
    // a small area: both halved until they fit
    let small = MemoryMap {
        queue_end: 0xB000 + 4 * TX_STRIDE + 8 * RX_STRIDE + POOL_RECORDS,
        ..map
    };
    let s = Rings::plan(&small).expect("fits halved");
    assert_eq!((s.tx_n, s.rx_n), (4, 8));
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
    assert_eq!(r.tx_buf, 0x14000 - TX_MOST * BLOCK, "the pool's end");
    // a small pool: fewer transmit blocks
    let tight = Rings::plan(&MemoryMap {
        pool_end: 0xC000 + 2 * TX_MOST * BLOCK - BLOCK,
        ..map
    })
    .unwrap();
    assert_eq!(tight.tx_n, 4);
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
            0,
            "tx {i}'s buffer 0 until a send (FUN_024fff80)"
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
        8 * TX_STRIDE + 16 * RX_STRIDE + POOL_RECORDS,
        "area size"
    );
    assert_eq!(p[2], r.rx);
    assert_eq!(p[3] & 0xFFFF, 0x0101, "options 1, one transmit queue");
    assert_eq!((p[4], p[5], p[6]), (r.end, r.end + 8, r.tx));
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

/// R633 (emu-wifistart 2026-12-09: an answer landing while the station
/// polled was lost): a frame may land between any two of the host's reads
/// of its descriptor. Whenever it lands, the frame taken is the new one
/// (its buffer and length), never the last lap's buffer under the new
/// "ready".
#[test]
fn a_frame_landing_mid_read_is_never_paired_with_the_last_laps_buffer() {
    const OLD: u32 = 0xC800;
    let new: Vec<u8> = (0..77u32).map(|i| (i * 5) as u8).collect();
    // the descriptor as the chip leaves it: the new buffer, length, ready
    let mut ready = Chip::new(0x20);
    rx_desc(&mut ready, 0xC1, &new);
    let words: Vec<u32> = (0..rx::LEN / 4)
        .map(|i| ready.mem[(RXD / 4) as usize + i])
        .collect();
    for after in 0..(rx::LEN / 4 + 2) as u32 {
        let mut chip = Chip::new(0x20);
        put_bytes(&mut chip, RXBUF + rx::FRAME_AT, &new);
        // the last lap's: given back by the host, its old buffer
        let mut d = [0u8; rx::LEN];
        d[rx::BUF..rx::BUF + 4].copy_from_slice(&OLD.to_le_bytes());
        d[rx::FRAME_LEN] = 5;
        d[rx::CTL] = rx::DONE;
        put_bytes(&mut chip, RXD, &d);
        chip.arrive = Some((after, RXD, words.clone()));
        let mut w = Window::new(chip, 0x20);
        let f = (0..32)
            .find_map(|_| w.rx_take(RXD, &mut || {}).unwrap())
            .unwrap_or_else(|| panic!("landing after {after} reads: never taken"));
        assert_eq!((f.buf, f.len), (RXBUF, 77), "landing after {after} reads");
    }
}

#[test]
fn bluetooth_on_the_air_stops_fallback_and_turns_combo_on_and_off_gives_both_back() {
    let mut w = Window::new(Chip::new(0x400), 0x400);
    w.share_air(true, 3, &mut || {}).unwrap();
    w.share_air(false, 3, &mut || {}).unwrap();
    let chip = w.into_inner();
    let c: Vec<(u16, u32, u32)> = chip
        .commands
        .iter()
        .map(|(code, p)| (*code, p[0], p[1]))
        .collect();
    assert_eq!(
        c,
        [
            (cmd::CONFIGURE, 0x0002_0006, 0xFF),
            (cmd::CONFIGURE, 0x0004_0015, 0x4D0),
            (cmd::CONFIGURE, 0x0002_0006, 3),
            (cmd::CONFIGURE, 0x0004_0015, 0xD0),
        ]
    );
}

#[test]
fn the_firmwares_own_fallback_is_asked_for() {
    let mut w = Window::new(Chip::new(0x400), 0x400);
    let _ = w.rate_fallback(&mut || {}).unwrap();
    let chip = w.into_inner();
    assert_eq!(chip.commands[0].0, cmd::INTERROGATE);
    assert_eq!(chip.commands[0].1[0], 0x0002_0006, "type 6, 2 bytes");
}

#[test]
fn a_frame_past_its_first_block_is_read_along_the_chain() {
    // a 600-byte beacon in three blocks: 240 bytes after the first
    // block's link word and header, then 252 and 108 after the link words
    let beacon: Vec<u8> = (0..600u32).map(|i| (i * 7 + 1) as u8).collect();
    let (b2, b3) = (RXBUF + 0x300, RXBUF + 0x100);
    let mut chip = Chip::new(0x20);
    rx_desc(&mut chip, 0xC1, &beacon[..240]);
    let mut d = [0u8; rx::LEN];
    d[rx::BUF..rx::BUF + 4].copy_from_slice(&RXBUF.to_le_bytes());
    d[rx::FRAME_LEN..rx::FRAME_LEN + 2].copy_from_slice(&600u16.to_le_bytes());
    d[rx::CTL] = 0xC1;
    put_bytes(&mut chip, RXD, &d);
    put_bytes(&mut chip, RXBUF, &link(b2).to_le_bytes());
    put_bytes(&mut chip, b2, &link(b3).to_le_bytes());
    put_bytes(&mut chip, b2 + 4, &beacon[240..492]);
    put_bytes(&mut chip, b3, &CHAIN_END.to_le_bytes());
    put_bytes(&mut chip, b3 + 4, &beacon[492..]);
    let mut w = Window::new(chip, 0x20);
    let f = w.rx_take(RXD, &mut || {}).unwrap().expect("a frame");
    let mut out = [0u8; 2400];
    let n = w.rx_frame(&f, &mut out, &mut || {}).unwrap();
    assert_eq!(&out[..n], &beacon[..]);
    // a chain that ends early gives what it holds, never another block
    let mut chip = w.into_inner();
    put_bytes(&mut chip, b2, &CHAIN_END.to_le_bytes());
    let mut w = Window::new(chip, 0x20);
    let n = w.rx_frame(&f, &mut out, &mut || {}).unwrap();
    assert_eq!(&out[..n], &beacon[..492]);
}

#[test]
fn the_bits_served_by_polling_are_acknowledged_as_frames_are_taken() {
    // receive and transmit done pending, as the X51v showed them when the
    // firmware stopped taking commands (0x0003): giving a frame back
    // acknowledges them, and never the command's own bit
    let beacon: Vec<u8> = (0..40u32).map(|i| i as u8).collect();
    let mut chip = Chip::new(0x20);
    rx_desc(&mut chip, 0xC1, &beacon);
    chip.irq = 0x0001 | 0x0002 | 0x0008 | IRQ_CMD_DONE;
    let mut w = Window::new(chip, 0x20);
    let f = w.rx_take(RXD, &mut || {}).unwrap().expect("a frame");
    w.rx_give_back(&f, &mut || {}).unwrap();
    assert_eq!(w.into_inner().irq, IRQ_CMD_DONE);
}

/// Windows Mobile's walker: a reclaimed descriptor (0xC8) holds no frame
/// but is taken as an empty one, so the ring moves past it (waiting at one
/// jammed the X51v's ring, wifistart-25..29), and given back it is 0x68.
#[test]
fn a_reclaimed_descriptor_is_passed_as_an_empty_frame_and_given_back() {
    let mut chip = Chip::new(0x20);
    rx_desc(&mut chip, 0xC8, &[1, 2, 3]);
    let mut w = Window::new(chip, 0x20);
    let f = w.rx_take(RXD, &mut || {}).unwrap().expect("taken");
    assert_eq!((f.len, f.ctl), (0, 0xC8));
    let mut out = [0u8; 8];
    assert_eq!(w.rx_frame(&f, &mut out, &mut || {}), Ok(0));
    w.rx_give_back(&f, &mut || {}).unwrap();
    let mut c = [0u8; 1];
    w.read_bytes(RXD + rx::CTL as u32, &mut c, &mut || {})
        .unwrap();
    assert_eq!(c[0], 0x68);
}

/// A command never goes to a firmware whose receive ring is full: every
/// waiting frame is given back first and counted (a command with the ring
/// full stopped the X51v's firmware, wifistart-31).
#[test]
fn a_full_receive_ring_is_emptied_before_a_command() {
    let r = small_rings(2);
    let mut w = Window::new(Chip::new(0x20), 0x20);
    w.lay_rings(&r, &mut || {}).unwrap();
    let before = w.rx_dropped();
    for i in 0..r.rx_n {
        let mut c = [0xC0u8];
        w.write_bytes(r.rx_desc(i) + rx::CTL as u32, &c, &mut || {})
            .unwrap();
        w.read_bytes(r.rx_desc(i) + rx::CTL as u32, &mut c, &mut || {})
            .unwrap();
        assert_eq!(c[0], 0xC0);
    }
    w.command(cmd::ENABLE_RX, &[11], &mut [], 10, &mut || {})
        .unwrap();
    assert_eq!(w.rx_dropped() - before, u32::from(r.rx_n));
    for i in 0..r.rx_n {
        let mut c = [0u8];
        w.read_bytes(r.rx_desc(i) + rx::CTL as u32, &mut c, &mut || {})
            .unwrap();
        assert_eq!(c[0], 0x68, "descriptor {i}");
    }
}

/// The station's address goes to the chip last byte first, as Windows
/// Mobile's `FUN_024f1c70` copies it.
#[test]
fn the_station_address_is_configured_last_byte_first() {
    let mut w = Window::new(Chip::new(0x20), 0x20);
    w.station_id([0x02, 0x52, 0xBF, 0x94, 0x65, 0x78], &mut || {})
        .unwrap();
    let chip = w.into_inner();
    let (code, p) = chip.commands.last().unwrap();
    assert_eq!(*code, cmd::CONFIGURE);
    assert_eq!(p[0], 0x0006_1001);
    assert_eq!(p[1].to_le_bytes(), [0x78, 0x65, 0x94, 0xBF]);
    assert_eq!((p[2] & 0xFFFF).to_le_bytes()[..2], [0x52, 0x02]);
}

/// The firmware's message is taken as Windows Mobile's `FUN_024f0b5c`
/// takes it: type, status and detail read from the mailbox the register
/// names, the status cleared, the bit acknowledged; nothing when the bit is
/// clear.
#[test]
fn the_firmware_s_message_is_taken_and_its_mailbox_handed_back() {
    let mut chip = Chip::new(0x20);
    chip.regs.insert(reg::INFO_MAILBOX, 0x2000);
    chip.mem[0x2000 / 4] = 0x0001_0006;
    chip.mem[0x2004 / 4] = 0x0000_1234;
    let mut w = Window::new(chip, 0x20);
    assert_eq!(w.info_take(&mut || {}), Ok(None));
    let mut chip = w.into_inner();
    chip.irq = IRQ_INFO | 0x80;
    let mut w = Window::new(chip, 0x20);
    let got = w.info_take(&mut || {}).unwrap().unwrap();
    assert_eq!(
        (got.kind, got.status, got.detail, got.irq),
        (6, 1, 0x1234, IRQ_INFO | 0x80)
    );
    {
        let (n, mut kept) = w.infos();
        assert_eq!(n, 1);
        assert_eq!(kept.next(), Some(got));
    }
    let chip = w.into_inner();
    assert_eq!(chip.mem[0x2000 / 4], 0x0000_0006, "status cleared");
    assert_eq!(chip.irq, 0x80, "only the info bit acknowledged");
}

/// Gated, a waiting frame is left in chip memory until the receive bit
/// rises (only the status register is read), then taken and the bit
/// acknowledged; the drained ring closes the gate again, and the periodic
/// look opens it without the bit.
#[test]
fn gated_the_ring_is_read_only_on_the_receive_bit() {
    let beacon: Vec<u8> = (0..40u32).map(|i| i as u8).collect();
    let mut chip = Chip::new(0x20);
    rx_desc(&mut chip, 0xC1, &beacon);
    let mut w = Window::new(chip, 0x20);
    w.wait_for_interrupts(true);
    // the first look reads the ring (the gate starts open), drains it
    assert!(w.rx_take(RXD, &mut || {}).unwrap().is_some());
    let mut chip = w.into_inner();
    rx_desc(&mut chip, 0x00, &beacon);
    let mut w = Window::new(chip, 0x20);
    w.wait_for_interrupts(true);
    assert_eq!(
        w.rx_take(RXD, &mut || {}),
        Ok(None),
        "drained: the gate closes"
    );
    let mut chip = w.into_inner();
    rx_desc(&mut chip, 0xC1, &beacon);
    let mut w = Window::new(chip, 0x20);
    w.wait_for_interrupts(true);
    w.rx_work = false;
    assert_eq!(
        w.rx_take(RXD, &mut || {}),
        Ok(None),
        "no bit: the frame waits"
    );
    let mut chip = w.into_inner();
    chip.irq = 0x0008;
    let mut w = Window::new(chip, 0x20);
    w.wait_for_interrupts(true);
    w.rx_work = false;
    assert!(
        w.rx_take(RXD, &mut || {}).unwrap().is_some(),
        "the bit opens it"
    );
    assert_eq!(w.gate_counts().0, [1, 0]);
    let chip = w.into_inner();
    assert_eq!(chip.irq & IRQ_RX, 0, "the bit acknowledged");
    // the periodic look: GATE_FALLBACK closed looks open it once
    let mut w = Window::new(chip, 0x20);
    w.wait_for_interrupts(true);
    w.rx_work = false;
    let opened = (0..GATE_FALLBACK)
        .filter(|_| {
            let got = w.rx_take(RXD, &mut || {}).unwrap().is_some();
            if !got {
                w.rx_work = false;
            }
            got
        })
        .count();
    assert_eq!(opened, 1);
}

/// The send area sits on the chip's 32-byte grid whatever the pool's end
/// (the X51v's is 0xFB44): every block's address survives its link word,
/// and the radio's DMA address `(block + 4) >> 5` names the block itself.
#[test]
fn the_send_area_is_on_the_chip_s_32_byte_grid() {
    for end in [0xFB44u32, 0xFB40, 0xFB5F, 0x1_0000, 0xFB41] {
        for tx_n in [2u16, 4, 8] {
            let start = tx_area_start(end, tx_n);
            assert_eq!(start % BLOCK_ALIGN, 0, "end {end:#X} tx_n {tx_n}");
            let area = tx_blocks(tx_n) * BLOCK;
            assert!(start + area <= end, "inside the pool");
            assert!(end - (start + area) < BLOCK_ALIGN, "loses under 32 bytes");
            for b in (start..start + area).step_by(BLOCK as usize) {
                assert_eq!(linked(link(b)), Some(b));
                assert_eq!(((b + tx::FRAME_AT) >> 5) << 5, b);
            }
        }
    }
    let map = MemoryMap {
        code_end: 0xAA04,
        queue_start: 0xB720,
        queue_end: 0xBBF0,
        pool_start: 0xBC00,
        pool_end: 0xFB44,
    };
    let rings = Rings::plan(&map).expect("the X51v's map fits");
    assert_eq!(rings.tx_buf % BLOCK_ALIGN, 0);
    // its queue area is these slots to the byte, and the pool's rest is
    // eight full frames coming in and two going out
    assert_eq!((rings.tx_n, rings.rx_n), (TX_WANT, RX_WANT));
    assert_eq!((rings.tx_buf - map.pool_start) / BLOCK, 51);
    let area = TxArea::new(&rings);
    assert_eq!(area.free_blocks(), 12);
    for i in 0..area.free_blocks() {
        assert_eq!(area.block(i) % BLOCK_ALIGN, 0);
    }
}

/// The option word keeps the firmware's own encryption out of protected
/// frames, Bluetooth or not (wifistart-75: cleared, every sealed frame was
/// dropped or refused with result 08).
#[test]
fn the_option_word_leaves_sealing_to_the_host() {
    for bt in [false, true] {
        let o = coexist::options(bt);
        assert_eq!(o & coexist::HOST_CRYPTO, 0xC0);
        assert_eq!(o & coexist::ALWAYS, 0x10);
        assert_eq!(o & 0x7, 0, "power save stays off");
    }
}

#[test]
fn action_frames_pass_only_in_the_action_window_and_it_stays_on_our_network() {
    // R660 (wifistart-122..125): this MAC passes action frames only when
    // promiscuous (0x0008); the window keeps the BSSID filter (0x0020) and
    // the station's own address filter (0x0010); the everyday filter is
    // never promiscuous (the battery pays for every frame taken)
    let [w1, w2] = crate::scan::ACTION_WINDOW;
    assert_eq!(w1 & 0x0038, 0x0038);
    let [f1, f2] = crate::scan::RX_FILTER;
    assert_eq!(f1 & 0x0008, 0);
    assert_eq!(f1 & 0x0010, 0x0010);
    // the frame kinds are the same in both: only the address match opens
    assert_eq!(w2, f2);
}

/// R738: the green light's pin is made an output, that pin alone, and a
/// word that has it already is not written again.
#[test]
fn the_lights_pin_alone_is_made_an_output() {
    let mut w = Window::new(Chip::new(0x400), 0x400);
    w.write(reg::GPIO_OE, 0x001E);
    assert_eq!(w.light_out(), 0x001E);
    assert_eq!(w.read(reg::GPIO_OE), 0x001E | reg::LIGHT);
    assert_eq!(w.light_out(), 0x003E, "the word as it was");
    assert_eq!(w.read(reg::GPIO_OE), 0x003E);
    let mut w = Window::new(Chip::new(0x400), 0x400);
    assert_eq!(w.light_out(), 0);
    assert_eq!(w.read(reg::GPIO_OE), reg::LIGHT, "no other pin is touched");
}

/// The interrupt line falls once and stays low while a wanted bit is set:
/// a look for it takes a send's bit for the thread that serves sends, says
/// when the ring has more, and leaves a restarted chip alone.
#[test]
fn the_line_s_look_takes_every_bit_it_would_stay_low_for() {
    let r = small_rings(4);
    let mut chip = Chip::new(0x20);
    free_descs(&mut chip, &r);
    let mut w = Window::new(chip, 0x20);
    w.wait_for_interrupts(true);
    assert_eq!(w.rx_take(r.rx_desc(0), &mut || {}), Ok(None), "drained");
    assert!(!w.line_more(&mut || {}), "nothing waits");
    let mut chip = w.into_inner();
    chip.irq = IRQ_TX_DONE;
    let mut w = Window::new(chip, 0x20);
    w.wait_for_interrupts(true);
    (w.rx_work, w.tx_work) = (false, false);
    assert!(!w.line_more(&mut || {}), "a send's end is no frame in");
    assert!(w.tx_work, "kept for the sends' own look");
    let mut chip = w.into_inner();
    assert_eq!(chip.irq & IRQ_WAKE, 0, "the line is let up");
    chip.irq = IRQ_RX | IRQ_FW_READY;
    let mut w = Window::new(chip, 0x20);
    assert!(!w.line_more(&mut || {}), "restarted: its ring isn't read");
    let mut chip = w.into_inner();
    chip.irq = 0x0008;
    let mut w = Window::new(chip, 0x20);
    w.rx_work = false;
    assert!(w.line_more(&mut || {}), "a frame came");
}
