//! A serial card in the CompactFlash slot (a network card: [`net`]): a
//! modem, a GPS, a Bluetooth radio, all of them the PC's common serial part (16550) behind a card's
//! description of itself (docs/hw/cf.md, docs/hw/other-attachments.md).
//!
//! Rule 0. Windows Mobile finds a serial card by loading its drivers one
//! after another and asking each, over 26 calls into its card manager. Ours
//! reads the description once, in place, and decides from it alone; every
//! length in it is checked, for a card is anyone's.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_hal_api::RegisterBus8;

pub mod net;
pub mod radio;

/// The part of the description read (its even bytes), as the storage
/// driver's.
const DESCRIPTION: usize = 512;

/// A serial card, as it describes itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    /// The way of working to choose.
    index: u8,
    /// Where it is chosen, in attribute memory.
    choose_at: usize,
    /// Where its eight registers are in I/O space.
    pub io: usize,
    /// The maker's and the card's numbers.
    pub maker: Option<(u16, u16)>,
    /// A network card's own address, when its description gives it.
    pub address: Option<[u8; 6]>,
}

/// What a card says it does, as the card standard numbers it.
const SERIAL: u8 = 2;
const NETWORK: u8 = 6;

/// The bytes of one entry, or of the whole description: read in order,
/// `None` past the end.
struct Bytes<'a, A> {
    attr: &'a mut A,
    at: usize,
    end: usize,
}

impl<A: RegisterBus8> Bytes<'_, A> {
    fn byte(&mut self) -> Option<u8> {
        if self.at >= self.end {
            return None;
        }
        self.at += 1;
        Some(self.attr.read8((self.at - 1) * 2))
    }

    /// A number of `n` bytes (at most four), least first.
    fn number(&mut self, n: u8) -> Option<u32> {
        let mut v = 0;
        for k in 0..n {
            v |= u32::from(self.byte()?) << (8 * u32::from(k));
        }
        Some(v)
    }

    /// Past a value that goes on while its top bit is set.
    fn skip_value(&mut self) -> Option<()> {
        while self.byte()? & 0x80 != 0 {}
        Some(())
    }

    /// One way of working: its number, and where its I/O is if it has any.
    fn way(&mut self) -> Option<(u8, Option<usize>)> {
        let first = self.byte()?;
        let index = first & 0x3F;
        if first & 0x80 != 0 {
            let _interface = self.byte()?;
        }
        let has = self.byte()?;
        // up to three supplies, each a set of values
        for _ in 0..has & 3 {
            let values = self.byte()?;
            for _ in 0..values.count_ones() {
                self.skip_value()?;
            }
        }
        if has & 1 << 2 != 0 {
            let t = self.byte()?;
            for (shift, none) in [(0, 3), (2, 7), (5, 7)] {
                if t >> shift & none != none {
                    self.skip_value()?;
                }
            }
        }
        if has & 1 << 3 == 0 {
            return Some((index, None));
        }
        let io = self.byte()?;
        if io & 0x80 == 0 {
            // it looks at its low lines only: any place will do, the first
            return Some((index, Some(0)));
        }
        let ranges = self.byte()?;
        let place = self.number(match ranges >> 4 & 3 {
            3 => 4,
            n => n,
        })?;
        Some((index, Some(place as usize)))
    }
}

/// Reads what the card in the slot says it is: a serial card, or `None`
/// for any other, and for a description that makes no sense.
pub fn look(attr: &mut impl RegisterBus8) -> Option<Card> {
    read(attr, SERIAL, 8)
}

/// The same for a network card.
pub fn look_net(attr: &mut impl RegisterBus8) -> Option<Card> {
    read(attr, NETWORK, 32)
}

/// A card that does `what`, with `lines` registers.
fn read(attr: &mut impl RegisterBus8, what: u8, lines: usize) -> Option<Card> {
    let mut all = Bytes {
        attr,
        at: 0,
        end: DESCRIPTION,
    };
    let (mut does, mut choose_at, mut way, mut maker) = (false, None, None, None);
    let mut address = None;
    loop {
        let kind = all.byte()?;
        match kind {
            // the end; a filler
            0xFF => break,
            0x00 => continue,
            _ => {}
        }
        let long = all.byte()?;
        if long == 0xFF {
            break;
        }
        let (from, next) = (all.at, all.at + usize::from(long));
        let mut b = Bytes {
            attr: &mut *all.attr,
            at: from,
            end: next.min(DESCRIPTION),
        };
        match kind {
            0x21 => does = b.byte() == Some(what),
            // more on what it does; a network card's kind 4 is its address
            0x22 if what == NETWORK => {
                if (b.byte(), b.byte()) == (Some(4), Some(6)) {
                    let mut a = [0; 6];
                    if a.iter_mut().all(|x| b.byte().map(|v| *x = v).is_some()) {
                        address = Some(a);
                    }
                }
            }
            0x20 => {
                if let (Some(a), Some(c)) = (b.number(2), b.number(2)) {
                    maker = Some((a as u16, c as u16));
                }
            }
            0x1A => {
                if let Some(sizes) = b.byte()
                    && b.byte().is_some()
                {
                    choose_at = b.number((sizes & 3) + 1).map(|a| a as usize);
                }
            }
            // the first way with registers in I/O space
            0x1B if way.is_none() => {
                if let Some((index, Some(io))) = b.way() {
                    way = Some((index, io));
                }
            }
            _ => {}
        }
        all.at = next;
    }
    let (index, io) = way?;
    // attribute memory is 2 KiB, its registers on even bytes; I/O 64 KiB
    let choose_at = choose_at.filter(|a| *a < 2048 && a % 2 == 0)?;
    (does && io + lines <= 0x1_0000).then_some(Card {
        index,
        choose_at,
        io,
        maker,
        address,
    })
}

impl Card {
    /// Puts the card to work the way chosen. Its registers answer once it has
    /// settled: Dell gives a serial card 300 ms.
    pub fn choose(&self, attr: &mut impl RegisterBus8) {
        // the interrupt a level, not a pulse
        attr.write8(self.choose_at, self.index | 0x40);
    }
}

/// The part's registers, a byte apart.
mod reg {
    /// The byte in or out; the divider's low half.
    pub const DATA: usize = 0;
    /// Interrupts; the divider's high half.
    pub const IRQ: usize = 1;
    /// The FIFOs (written); what interrupts and whether there are FIFOs.
    pub const FIFO: usize = 2;
    pub const LINE: usize = 3;
    pub const MODEM: usize = 4;
    pub const STATUS: usize = 5;
    pub const PEER: usize = 6;
}

/// The part's clock over 16: a divider of 1 is 115,200 baud. (A radio's
/// card may run a faster crystal: its own notes say.)
const FASTEST: u32 = 115_200;

/// The serial part on the card, eight bits, no parity, one stop.
#[derive(Debug)]
pub struct Port<B> {
    bus: B,
    io: usize,
    /// Bytes that surely fit now; how many do once it is empty.
    room: u8,
    fifo: u8,
}

impl<B: RegisterBus8> Port<B> {
    /// The part at `card`'s place in I/O space `bus`, at `baud`: `None`
    /// when nothing answers there, or it can't make that speed.
    pub fn new(mut bus: B, card: &Card, baud: u32) -> Option<Self> {
        let io = card.io;
        // the divider reads back on every such part; the spare byte Dell's
        // driver asks isn't on all of them (it has a setting for those)
        bus.write8(io + reg::LINE, 0x83);
        for v in [0x5A, 0xA5] {
            bus.write8(io + reg::DATA, v);
            if bus.read8(io + reg::DATA) != v {
                return None;
            }
        }
        bus.write8(io + reg::LINE, 0x03);
        let mut p = Self {
            bus,
            io,
            room: 0,
            fifo: 1,
        };
        p.put(reg::IRQ, 0);
        // the FIFOs on and emptied; both top bits back mean they work
        p.put(reg::FIFO, 0x07);
        if p.get(reg::FIFO) & 0xC0 == 0xC0 {
            p.fifo = 16;
        }
        p.set_baud(baud)?;
        // ready, and hearing (the PC's part gates its interrupt by bit 3)
        p.put(reg::MODEM, 0x0B);
        Some(p)
    }

    fn put(&mut self, at: usize, v: u8) {
        self.bus.write8(self.io + at, v);
    }

    fn get(&mut self, at: usize) -> u8 {
        self.bus.read8(self.io + at)
    }

    /// Another speed: `None`, and none changed, when the part can't make it
    /// within 2%.
    pub fn set_baud(&mut self, baud: u32) -> Option<()> {
        self.set_line(baud, false)
    }

    /// [`set_baud`](Self::set_baud), with an even parity bit or none.
    pub fn set_line(&mut self, baud: u32, even: bool) -> Option<()> {
        let div = FASTEST.checked_add(baud / 2)?.checked_div(baud)?;
        let makes = FASTEST.checked_div(div)?;
        if div > 0xFFFF || makes.abs_diff(baud) * 50 > baud {
            return None;
        }
        let shape = if even { 0x1B } else { 0x03 };
        self.put(reg::LINE, shape | 0x80);
        self.put(reg::DATA, div as u8);
        self.put(reg::IRQ, (div >> 8) as u8);
        self.put(reg::LINE, shape);
        Some(())
    }

    /// A byte that came, if there is one.
    pub fn read(&mut self) -> Option<u8> {
        let s = self.get(reg::STATUS);
        // all ones: the card has left the slot
        (s != 0xFF && s & 1 != 0).then(|| self.get(reg::DATA))
    }

    /// Whether the card still answers.
    pub fn there(&mut self) -> bool {
        self.get(reg::STATUS) != 0xFF
    }

    /// Whether a byte may be sent now: there is room, and the other end is
    /// ready for it.
    pub fn fits(&mut self) -> bool {
        if self.room == 0 {
            let s = self.get(reg::STATUS);
            if s != 0xFF && s & 0x20 != 0 {
                self.room = self.fifo;
            }
        }
        self.room > 0 && self.get(reg::PEER) & 0x10 != 0
    }

    /// Sends a byte, [`fits`](Self::fits) having said yes.
    pub fn send(&mut self, b: u8) {
        self.room = self.room.saturating_sub(1);
        self.put(reg::DATA, b);
    }

    /// Tells the other end to send, or to hold.
    pub fn hears(&mut self, on: bool) {
        self.put(reg::MODEM, if on { 0x0B } else { 0x09 });
    }
}

#[cfg(test)]
mod net_tests;
#[cfg(test)]
mod radio_tests;
#[cfg(test)]
mod tests;
