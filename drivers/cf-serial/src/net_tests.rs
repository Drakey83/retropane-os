use super::net::{LONGEST, Mac, Nic};
use super::*;
use rp_hal_api::RegisterBus16;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

const OWN: Mac = [0x00, 0x40, 0x95, 0x12, 0x34, 0x56];
const IO: usize = 0x300;

/// A DP8390 and its 16 KB, as its data sheet has it.
#[derive(Default)]
struct Chip {
    page0: [u8; 16],
    page1: [u8; 16],
    command: u8,
    events: u8,
    small: Vec<u8>,
    memory: Vec<u8>,
    at: usize,
    left: usize,
    sent: Vec<Vec<u8>>,
    /// A frame goes out at once, or waits for [`Chip::finish`].
    slow: bool,
    /// Frames that come while the line is open.
    out: bool,
}

impl Chip {
    fn put(&mut self, at: usize, v: u8) {
        match at {
            0 => {
                self.command = v & !4 | self.command & 4;
                if v & 0x38 != 0x20 {
                    let two = |c: &Self, r: usize| {
                        usize::from(c.page0[r]) | usize::from(c.page0[r + 1]) << 8
                    };
                    (self.at, self.left) = (two(self, 8), two(self, 10));
                }
                if v & 4 != 0 {
                    assert_eq!(v & 1, 0, "sent with the chip stopped");
                    self.command |= 4;
                    if !self.slow {
                        self.finish();
                    }
                }
            }
            0x1F => {}
            _ if self.command & 0x40 != 0 => self.page1[at] = v,
            7 => self.events &= !v,
            _ => self.page0[at] = v,
        }
    }

    fn finish(&mut self) {
        if self.command & 4 == 0 {
            return;
        }
        let from = usize::from(self.page0[4]) << 8;
        let n = usize::from(self.page0[5]) | usize::from(self.page0[6]) << 8;
        let frame = self.memory[from - 0x4000..from - 0x4000 + n].to_vec();
        // on the line only with it open
        if self.page0[0xD] == 0 {
            self.sent.push(frame);
        }
        self.command &= !4;
        self.events |= 2;
    }

    fn get(&mut self, at: usize) -> u8 {
        match at {
            0 => self.command,
            0x1F => {
                self.events = 0x80;
                0
            }
            _ if self.command & 0x40 != 0 => self.page1[at],
            7 => self.events,
            _ => 0,
        }
    }

    fn cell(&mut self) -> Option<&mut u8> {
        assert!(self.left > 0, "a move past its count");
        let at = self.at;
        self.at += 1;
        self.left -= 1;
        if self.left == 0 {
            self.events |= 0x40;
        }
        if at < 32 {
            self.small.get_mut(at)
        } else {
            self.memory.get_mut(at.wrapping_sub(0x4000))
        }
    }

    /// A frame off the line, its checksum after it.
    fn hears(&mut self, frame: &[u8]) {
        if self.command & 1 != 0 || self.page0[0xD] != 0 {
            return;
        }
        let (start, end) = (self.page0[1], self.page0[2]);
        let mut page = self.page1[7];
        let long = frame.len() + 4;
        let pages = (long + 4).div_ceil(256);
        let room = (usize::from(self.page0[3]) + usize::from(end - start) - usize::from(page))
            % usize::from(end - start);
        if room <= pages {
            self.events |= 0x10;
            return;
        }
        let from = page;
        for _ in 0..pages {
            page = if page + 1 == end { start } else { page + 1 };
        }
        let head = [1, page, long as u8, (long >> 8) as u8];
        let mut at = (usize::from(from) - 0x40) << 8;
        for b in head.iter().chain(frame).chain(&[0xEE; 4]) {
            self.memory[at] = *b;
            at += 1;
            if at == (usize::from(end) - 0x40) << 8 {
                at = (usize::from(start) - 0x40) << 8;
            }
        }
        self.page1[7] = page;
        self.events |= 1;
    }
}

#[derive(Clone)]
struct Slot(Rc<RefCell<Chip>>);

impl RegisterBus8 for Slot {
    fn read8(&mut self, at: usize) -> u8 {
        let mut c = self.0.borrow_mut();
        match at.wrapping_sub(IO) {
            _ if c.out => 0xFF,
            0x10 => c.cell().map_or(0xFF, |b| *b),
            r @ 0..0x20 => c.get(r),
            _ => 0xFF,
        }
    }
    fn write8(&mut self, at: usize, v: u8) {
        let mut c = self.0.borrow_mut();
        if !c.out {
            c.put(at - IO, v);
        }
    }
}

impl RegisterBus16 for Slot {
    fn read16(&mut self, at: usize) -> u16 {
        assert_eq!(at, IO + 0x10);
        let mut c = self.0.borrow_mut();
        if c.out {
            return 0xFFFF;
        }
        let mut one = || c.cell().map_or(0xFF, |b| *b);
        u16::from_le_bytes([one(), one()])
    }
    fn write16(&mut self, at: usize, v: u16) {
        assert_eq!(at, IO + 0x10);
        let mut c = self.0.borrow_mut();
        for b in v.to_le_bytes() {
            if !c.out
                && let Some(x) = c.cell()
            {
                *x = b;
            }
        }
    }
}

fn slot() -> Slot {
    let mut small: Vec<u8> = OWN.iter().flat_map(|&b| [b, b]).collect();
    small.resize(28, 0);
    small.extend([0x57; 4]);
    Slot(Rc::new(RefCell::new(Chip {
        small,
        memory: vec![0; 0x4000],
        ..Chip::default()
    })))
}

fn card(address: Option<Mac>) -> Card {
    Card {
        index: 1,
        choose_at: 0,
        io: IO,
        maker: None,
        address,
    }
}

fn up() -> (Slot, Nic<Slot>) {
    let s = slot();
    let n = Nic::new(s.clone(), &card(None)).expect("the card");
    (s, n)
}

fn frame(n: usize, seed: usize) -> Vec<u8> {
    (0..n).map(|k| (k * 7 + seed * 31) as u8).collect()
}

#[test]
fn a_network_card_is_known_by_its_words_with_its_address() {
    struct Words(Vec<u8>);
    impl RegisterBus8 for Words {
        fn read8(&mut self, at: usize) -> u8 {
            self.0.get(at / 2).copied().unwrap_or(0xFF)
        }
        fn write8(&mut self, _: usize, _: u8) {}
    }
    let mut says = vec![0x21, 2, 6, 0, 0x22, 8, 4, 6];
    says.extend(OWN);
    says.extend([0x1A, 5, 1, 0x20, 0xF8, 3, 1]);
    // way 0x20 with I/O at 0x0300, 32 registers
    says.extend([0x1B, 7, 0x20, 0x08, 0xEA, 0x60, 0x00, 0x03, 0x1F, 0xFF]);
    let k = look_net(&mut Words(says.clone())).expect("a network card");
    assert_eq!((k.io, k.address, k.choose_at), (IO, Some(OWN), 0x3F8));
    assert_eq!(look(&mut Words(says.clone())), None, "not a serial one");
    for n in 0..says.len() {
        for v in 0..=255 {
            let mut s = says.clone();
            s[n] = v;
            if let Some(k) = look_net(&mut Words(s)) {
                assert!(k.io <= 0xFFE0 && k.choose_at < 2048);
            }
        }
    }
}

#[test]
fn only_such_a_card_is_taken_and_its_description_comes_first() {
    assert_eq!(up().1.mac(), OWN);
    let told = [2, 1, 2, 3, 4, 5];
    let n = Nic::new(slot(), &card(Some(told))).unwrap();
    assert_eq!(n.mac(), told);
    // no mark, and no address told: whose would it be?
    let s = slot();
    s.0.borrow_mut().small[28] = 0;
    assert!(Nic::new(s, &card(None)).is_none());
    // a group's address is nobody's
    let s = slot();
    s.0.borrow_mut().small[..2].fill(1);
    assert!(Nic::new(s, &card(None)).is_none());
    // less memory than the kind has; an empty slot
    let s = slot();
    s.0.borrow_mut().memory.truncate(0x2000);
    assert!(Nic::new(s, &card(None)).is_none());
    let s = slot();
    s.0.borrow_mut().out = true;
    assert!(Nic::new(s, &card(None)).is_none());
}

#[test]
fn frames_go_out_whole_in_order_two_at_a_time() {
    let (s, mut n) = up();
    s.0.borrow_mut().slow = true;
    let (a, b, c) = (frame(61, 1), frame(LONGEST, 2), frame(20, 3));
    assert!(!n.send(&a[..13], 0) && !n.send(&frame(LONGEST + 1, 0), 0));
    assert!(n.send(&a, 0) && n.send(&b, 0));
    assert!(!n.send(&c, 0), "both places taken");
    s.0.borrow_mut().finish();
    assert!(n.send(&c, 1), "one is free, and the second is on its way");
    s.0.borrow_mut().finish();
    assert_eq!(n.receive(&mut [0; LONGEST], 2), None);
    s.0.borrow_mut().finish();
    let mut short = c.clone();
    short.resize(60, 0);
    assert_eq!(s.0.borrow().sent, [a, b, short]);
}

#[test]
fn frames_of_every_length_come_in_whole_round_the_ring() {
    let (s, mut n) = up();
    let mut buf = [0; LONGEST];
    for k in 60..=LONGEST {
        let f = frame(k, k);
        s.0.borrow_mut().hears(&f);
        assert_eq!(n.receive(&mut buf, 0), Some(k));
        assert_eq!(buf[..k], f[..], "{k} bytes");
    }
    assert_eq!((n.receive(&mut buf, 0), n.lost()), (None, 0));
    // too long for the reader's place: passed over, the next one whole
    s.0.borrow_mut().hears(&frame(1000, 1));
    s.0.borrow_mut().hears(&frame(100, 2));
    assert_eq!(n.receive(&mut buf[..500], 0), Some(100));
    assert_eq!(n.lost(), 1);
}

#[test]
fn a_ring_run_over_gives_what_it_held_and_goes_on() {
    let (s, mut n) = up();
    s.0.borrow_mut().slow = true;
    let going = frame(200, 99);
    assert!(n.send(&going, 0));
    let all: VecDeque<_> = (0..12).map(|k| frame(1500, k)).collect();
    for f in &all {
        s.0.borrow_mut().hears(f);
    }
    let mut buf = [0; LONGEST];
    // it settles first, and nobody waits for it
    assert_eq!(n.receive(&mut buf, 10), None);
    assert!(!n.send(&going, 11));
    assert_eq!(n.receive(&mut buf, 11), None);
    // the stop cut the frame going out
    s.0.borrow_mut().command &= !4;
    let mut got = 0;
    for now in 13..60 {
        while let Some(k) = n.receive(&mut buf, now) {
            assert_eq!(buf[..k], all[got][..]);
            got += 1;
        }
    }
    assert_eq!((got, n.lost()), (8, 0));
    s.0.borrow_mut().finish();
    assert_eq!(s.0.borrow().sent, [going], "sent again, once, whole");
    s.0.borrow_mut().hears(&all[0]);
    assert_eq!(n.receive(&mut buf, 70), Some(1500));
}

#[test]
fn damage_and_a_pulled_card_neither_hold_nor_mislead() {
    let mut buf = [0; LONGEST];
    // a head of any nonsense: never a frame longer than its place, and the
    // next good one arrives
    for byte in 1..4 {
        for v in 0..=255 {
            let (s, mut n) = up();
            s.0.borrow_mut().hears(&frame(300, 5));
            s.0.borrow_mut().memory[0xD00 + byte] = v;
            let _ = n.receive(&mut buf, 0);
            while n.receive(&mut buf, 0).is_some() {}
            s.0.borrow_mut().hears(&frame(80, 6));
            assert_eq!(n.receive(&mut buf, 0), Some(80));
            assert_eq!(buf[..80], frame(80, 6)[..]);
        }
    }
    let (s, mut n) = up();
    s.0.borrow_mut().hears(&frame(300, 5));
    assert!(n.there());
    s.0.borrow_mut().out = true;
    assert!(!n.there() && n.receive(&mut buf, 0).is_none());
    assert!(!n.send(&frame(100, 0), 0));
}

#[test]
fn a_frame_that_never_leaves_starts_the_card_anew() {
    let (s, mut n) = up();
    s.0.borrow_mut().slow = true;
    assert!(n.send(&frame(100, 0), 0));
    s.0.borrow_mut().command &= !4;
    assert_eq!(n.receive(&mut [0; LONGEST], 199), None);
    assert_eq!(n.lost(), 0);
    assert_eq!(n.receive(&mut [0; LONGEST], 200), None);
    assert_eq!(n.lost(), 1);
    s.0.borrow_mut().slow = false;
    assert!(n.send(&frame(100, 1), 201));
    assert_eq!(s.0.borrow().sent, [frame(100, 1)]);
}

#[test]
fn groups_fall_on_the_bits_the_chip_looks_at() {
    let (s, mut n) = up();
    // 31, 15 and 62 by Python's zlib, its checksum turned round
    n.hear(&[
        [1, 0, 0x5E, 0, 0, 1],
        [1, 0, 0x5E, 0, 0, 0xFB],
        [0x33, 0x33, 0, 0, 0, 1],
    ]);
    assert_eq!(s.0.borrow().page1[8..], [0, 0x80, 0, 0x80, 0, 0, 0, 0x40]);
    assert_eq!(s.0.borrow().page1[1..7], OWN);
}
