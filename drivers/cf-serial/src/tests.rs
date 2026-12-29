use super::*;
use std::collections::VecDeque;

/// A card: its description on the even bytes, the way chosen, and a part
/// that hears itself.
struct Fake {
    says: Vec<u8>,
    chosen: Vec<(usize, u8)>,
}

impl RegisterBus8 for Fake {
    fn read8(&mut self, at: usize) -> u8 {
        assert!(at.is_multiple_of(2), "the description is on even bytes");
        self.says.get(at / 2).copied().unwrap_or(0xFF)
    }
    fn write8(&mut self, at: usize, v: u8) {
        self.chosen.push((at, v));
    }
}

fn card(says: &[u8]) -> Fake {
    Fake {
        says: says.to_vec(),
        chosen: Vec::new(),
    }
}

/// A serial card's description, written from the card standard: memory, its
/// maker, a serial function, registers chosen at 0x0400, two ways.
const SERIAL: &[u8] = &[
    0x01, 3, 0x00, 0x00, 0xFF, // no memory of its own
    0x20, 4, 0x34, 0x12, 0x78, 0x56, // maker 0x1234, card 0x5678
    0x00, // a filler
    0x21, 2, 0x02, 0x01, // serial
    0x1A, 5, 0x01, 0x23, 0x00, 0x04, 0x67, // chosen at 0x0400
    // way 0x20, memory only: 3.3 V (one value of two bytes)
    0x1B, 4, 0x20, 0x01, 0x01, 0x35, // (cut short on purpose)
    // way 0x23: interface; a supply of two values, one of them long; a
    // timing with a ready time; I/O at 0x02F8, eight registers; interrupt
    0x1B, 15, 0xE3, 0x41, 0x9D, 0x03, 0xB5, 0x1E, 0x55, 0xE3, 0x55, 0xAA, 0x60, 0xF8, 0x02, 0x07,
    0x30, //
    0xFF,
];

#[test]
fn a_serial_card_is_known_by_its_own_words() {
    let mut c = card(SERIAL);
    let k = look(&mut c).expect("a serial card");
    assert_eq!((k.io, k.maker), (0x02F8, Some((0x1234, 0x5678))));
    k.choose(&mut c);
    assert_eq!(c.chosen, [(0x0400, 0x63)]);
}

#[test]
fn one_that_looks_at_its_low_lines_only_is_put_at_the_start() {
    let says = [
        0x21, 1, 2, 0x1A, 4, 0x01, 0x01, 0x00, 0x01, 0x1B, 3, 0x05, 0x08, 0x23, 0xFF,
    ];
    let k = look(&mut card(&says)).unwrap();
    assert_eq!((k.io, k.index, k.choose_at), (0, 5, 0x100));
}

#[test]
fn storage_nonsense_and_an_empty_slot_are_none() {
    let disk = SERIAL.to_vec();
    let at = disk.windows(3).position(|w| w == [0x21, 2, 2]).unwrap();
    let mut disk = disk;
    disk[at + 2] = 4;
    assert_eq!(look(&mut card(&disk)), None);
    assert_eq!(look(&mut card(&[])), None);
    assert_eq!(look(&mut card(&[0; 600])), None);
    // cut anywhere, or any byte anything: never a wild place, never stuck
    for n in 0..SERIAL.len() {
        let _ = look(&mut card(&SERIAL[..n]));
        for v in 0..=255 {
            let mut s = SERIAL.to_vec();
            s[n] = v;
            if let Some(k) = look(&mut card(&s)) {
                assert!(k.io <= 0xFFF8 && k.choose_at < 2048);
            }
        }
    }
}

/// The 16550, its two ends joined.
struct Part {
    line: u8,
    div: [u8; 2],
    fifo: bool,
    bytes: VecDeque<u8>,
    ready: bool,
    gone: bool,
}

impl RegisterBus8 for &mut Part {
    fn read8(&mut self, at: usize) -> u8 {
        if self.gone {
            return 0xFF;
        }
        match at - 0x2F8 {
            k @ (0 | 1) if self.line & 0x80 != 0 => self.div[k],
            0 => self.bytes.pop_front().unwrap_or(0),
            2 => {
                if self.fifo {
                    0xC1
                } else {
                    0x01
                }
            }
            5 => u8::from(!self.bytes.is_empty()) | u8::from(self.bytes.is_empty()) << 5,
            6 => u8::from(self.ready) << 4,
            _ => 0,
        }
    }
    fn write8(&mut self, at: usize, v: u8) {
        match (at - 0x2F8, self.line & 0x80 != 0) {
            (k @ (0 | 1), true) => self.div[k] = v,
            (0, false) => {
                assert!(self.bytes.len() < if self.fifo { 16 } else { 1 });
                self.bytes.push_back(v);
            }
            (3, _) => self.line = v,
            _ => {}
        }
    }
}

fn part(fifo: bool) -> Part {
    Part {
        line: 0,
        div: [0; 2],
        fifo,
        bytes: VecDeque::new(),
        ready: true,
        gone: false,
    }
}

const AT: Card = Card {
    index: 3,
    choose_at: 0x400,
    io: 0x2F8,
    maker: None,
    address: None,
};

#[test]
fn bytes_go_out_as_many_as_fit_and_come_back() {
    for fifo in [true, false] {
        let mut hw = part(fifo);
        let mut p = Port::new(&mut hw, &AT, 9_600).unwrap();
        let mut n = 0;
        while p.fits() {
            p.send(n);
            n += 1;
        }
        assert_eq!(n, if fifo { 16 } else { 1 });
        assert_eq!(
            (0..).map_while(|_| p.read()).collect::<Vec<_>>().len(),
            usize::from(n)
        );
        assert_eq!((hw.div, hw.line), ([12, 0], 3));
    }
}

#[test]
fn a_peer_that_holds_and_a_card_that_left_are_heeded() {
    let mut hw = part(true);
    hw.ready = false;
    let mut p = Port::new(&mut hw, &AT, 115_200).unwrap();
    assert!(!p.fits());
    assert!(p.there());
    // speeds it can't make are refused, not rounded to
    assert_eq!(p.set_baud(0), None);
    assert_eq!(p.set_baud(921_600), None);
    assert_eq!(p.set_baud(100_000), None);
    assert_eq!(p.set_baud(57_600), Some(()));
    hw.gone = true;
    let mut p = Port {
        bus: &mut hw,
        io: 0x2F8,
        room: 0,
        fifo: 16,
    };
    assert!(!p.there() && !p.fits() && p.read().is_none());
    assert!(Port::new(&mut hw, &AT, 9_600).is_none(), "nothing answers");
}
