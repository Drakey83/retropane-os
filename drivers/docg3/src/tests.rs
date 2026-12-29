use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use super::*;

/// The chip as docs/hw/flash.md has it. It takes no command that isn't a
/// read's: any other write stops the test.
#[derive(Default)]
struct Chip {
    chips: u16,
    asleep: u32,
    chosen: u16,
    read_of: u16,
    place: Option<usize>,
    addresses: Vec<u8>,
    commands: Vec<u16>,
    fetched: Option<[usize; 2]>,
    out: VecDeque<u8>,
    remainder: [u8; 7],
    wrong: Vec<usize>,
    broken: bool,
    /// What the chip holds, by place; without it every page is [`written`].
    pages: Option<HashMap<usize, Vec<u8>>>,
    /// Pages too damaged to put right.
    torn: HashSet<usize>,
    blank: bool,
    reads: u32,
    guard: rp_hal_x51v::flashguard::Guard,
}

/// A page as it was written, with its code.
fn written(at: usize) -> Vec<u8> {
    let mut p: Vec<u8> = (0..520)
        .map(|i| (at.wrapping_mul(31).wrapping_add(i * 7) >> 1) as u8)
        .collect();
    p.extend(bch::tests::code(&p));
    p.push(0xA5);
    p
}

struct Bus(Rc<RefCell<Chip>>);

impl RegisterBus16 for Bus {
    fn read16(&mut self, at: usize) -> u16 {
        let mut c = self.0.borrow_mut();
        assert_eq!(usize::from(c.read_of) & !1, at, "not the register asked");
        let here = c.chosen < c.chips && c.asleep == 0;
        match at {
            reg::ID if here => CHIP,
            reg::ID_CONFIRM if here => !CHIP,
            reg::CONTROL if c.broken => 1 | 4,
            reg::CONTROL => 1,
            reg::DATA => {
                let lo = c.out.pop_front().expect("read past the page");
                u16::from_le_bytes([lo, c.out.pop_front().unwrap()])
            }
            reg::ECC_RESULT if c.blank => 0x80,
            reg::ECC_RESULT => 0x20 | u16::from(c.remainder != [0; 7]) << 7,
            0x1048..=0x104E => {
                let i = at - 0x1048;
                u16::from_le_bytes([c.remainder[i], *c.remainder.get(i + 1).unwrap_or(&0)])
            }
            0x1060 => 3,
            _ => 0,
        }
    }

    fn write16(&mut self, at: usize, v: u16) {
        let mut c = self.0.borrow_mut();
        assert!(c.guard.lets(at, v), "the guard refuses {v:#x} at {at:#x}");
        match at {
            reg::NOP | reg::SEQUENCE | reg::DATA_END => {}
            reg::MODE => assert_eq!(v, 5, "only the normal mode"),
            reg::MODE_CONFIRM => {
                assert_eq!(v, 0xFA);
                c.asleep = c.asleep.saturating_sub(1);
            }
            reg::SELECT => c.chosen = v,
            reg::CONTROL => assert_eq!(v, 0x10),
            reg::READ_OF => c.read_of = v,
            reg::COMMAND => {
                assert!(
                    [0xFF, 0x00, 0xA2, 0x22, 0x60, 0x30, 0x05, 0xE0].contains(&v),
                    "command {v:#x} is no read's"
                );
                c.commands.push(v);
                match v {
                    0xFF => c.addresses.clear(),
                    0x30 => {
                        let a = &c.addresses;
                        assert_eq!(a.len(), 6);
                        let page = |i: usize| {
                            usize::from(a[i])
                                | usize::from(a[i + 1]) << 8
                                | usize::from(a[i + 2]) << 16
                        };
                        c.fetched = Some([page(0), page(3)]);
                        c.addresses.clear();
                    }
                    0x05 => c.place = Some(0),
                    0xE0 => {
                        let at = usize::from(c.addresses[0]) * 4;
                        let [a, b] = c.fetched.unwrap();
                        let chip = usize::from(c.chosen) << 20;
                        let place = chip | if at == 0 { a } else { b };
                        c.reads += 1;
                        let held = c.pages.as_ref().map(|p| p.get(&place).cloned());
                        c.blank = held == Some(None);
                        let right = match held {
                            None => written(place),
                            Some(held) => held.unwrap_or_else(|| vec![0xFF; 528]),
                        };
                        assert!(at == 0 || at == 528);
                        let mut read = right.clone();
                        let damage = (0..7)
                            .map(|i| i * 401)
                            .take(7 * usize::from(c.torn.contains(&place)));
                        for w in c.wrong.iter().copied().chain(damage) {
                            read[w / 8] ^= 1 << (w % 8);
                        }
                        let (x, y) = (
                            bch::tests::code(&right[..520]),
                            bch::tests::code(&read[..520]),
                        );
                        c.remainder =
                            core::array::from_fn(|i| x[i] ^ right[520 + i] ^ y[i] ^ read[520 + i]);
                        c.out = read.into();
                    }
                    _ => {}
                }
            }
            reg::ADDRESS => c.addresses.push(u8::try_from(v).unwrap()),
            reg::ECC => assert_eq!(v, 0x9A0F),
            _ => panic!("a write to {at:#x}"),
        }
    }
}

fn flash(chips: u16) -> (Rc<RefCell<Chip>>, Result<Docg3<Bus>, Error>) {
    let c = Rc::new(RefCell::new(Chip {
        chips,
        asleep: 5,
        ..Chip::default()
    }));
    (c.clone(), Docg3::new(Bus(c)))
}

fn page(f: &mut Docg3<Bus>, chip: u8, block: u16, page: u8) -> (Result<u8, Error>, Vec<u8>) {
    let (mut d, mut s) = ([0; PAGE], [0; SPARE]);
    let r = f.read(chip, block, page, Mode::Reliable, &mut d, &mut s);
    (r, [&d[..], &s[..]].concat())
}

#[test]
fn the_chips_are_woken_and_counted() {
    for n in 1..=4 {
        assert_eq!(flash(n).1.unwrap().chips(), n as u8);
    }
    assert_eq!(flash(0).1.err(), Some(Error::NoChip(0, 0)));
}

#[test]
fn each_page_is_the_one_asked_for() {
    let (_, f) = flash(4);
    let mut f = f.unwrap();
    for (chip, block, p) in [(0, 0, 4), (0, 1, 4), (3, 2047, 63), (1, 1000, 0)] {
        let (r, got) = page(&mut f, chip, block, p);
        assert_eq!(r, Ok(0));
        let at = (usize::from(chip) << 20) + usize::from(block) * 64 + usize::from(p);
        assert_eq!(got, written(at), "chip {chip} block {block} page {p}");
    }
    assert_eq!(page(&mut f, 0, 2048, 0).0, Err(Error::Range));
    assert_eq!(page(&mut f, 0, 0, 64).0, Err(Error::Range));
}

#[test]
fn wrong_bits_are_put_right_and_counted() {
    let (c, f) = flash(1);
    let mut f = f.unwrap();
    // in the page, in the spare bytes, in the code itself
    c.borrow_mut().wrong = vec![0, 4095, 512 * 8 + 9, 520 * 8 + 3];
    let (r, got) = page(&mut f, 0, 6, 1);
    assert_eq!(r, Ok(4));
    assert_eq!(got, written(6 * 64 + 1));
    c.borrow_mut().wrong = (0..7).map(|i| i * 401).collect();
    assert_eq!(page(&mut f, 0, 6, 1).0, Err(Error::Unreadable));
}

#[test]
fn the_flash_s_own_error_is_told() {
    let (c, f) = flash(1);
    let mut f = f.unwrap();
    c.borrow_mut().broken = true;
    assert_eq!(page(&mut f, 0, 0, 0).0, Err(Error::Flash(4)));
}

#[test]
fn a_page_never_written_is_blank_not_damaged() {
    let (c, f) = flash(1);
    c.borrow_mut().pages = Some(HashMap::new());
    assert_eq!(page(&mut f.unwrap(), 0, 6, 1).0, Err(Error::Blank));
}

#[test]
fn the_factory_s_list_is_one_bit_a_block_and_1_is_good() {
    let mut map = [0xFF; PAGE];
    map[1] = 0b1111_1011;
    assert!(factory_good(&map, 9) && !factory_good(&map, 10) && factory_good(&map, 2047));
}

mod windows_mobile {
    //! A flash as Dell's driver leaves it, written by the rules in
    //! docs/hw/flash.md, and read back by ours.

    use super::*;
    use crate::disk::{Disk, Found, Layout, NONE, SECTORS, UNITS};

    /// The disk's first and last unit, on the first of two chips.
    const FIRST: u16 = 12;
    const LAST: u16 = 75;
    const HOLDS: u16 = 24;
    const HALF: u16 = 3;
    /// A worn unit, on Dell's list.
    const WORN: u16 = 33;

    type Shared = Rc<RefCell<Chip>>;

    /// Blocks bad from the factory.
    const BAD: [u16; 9] = [40, 50, 51, 61, 80, 82, 101, 103, 2047];

    /// The units with a bad block, worked out by hand: 20 leaves block 41
    /// over, 30 leaves 60, so 30 is the two of them; 40 and 41 leave 81 and
    /// 83, which 50's 100 and 51's 102 take in turn.
    fn blocks(unit: u16) -> Option<[u16; 2]> {
        match unit {
            20 | 25 | 40 | 41 | WORN => None,
            30 => Some([60, 41]),
            50 => Some([100, 81]),
            51 => Some([102, 83]),
            u => Some([u * 2, u * 2 + 1]),
        }
    }

    fn page_of(data: [u8; 512], words: [u16; 3], turn: u8, last: u8) -> Vec<u8> {
        let mut p = data.to_vec();
        for w in words {
            p.extend(w.to_le_bytes());
        }
        p.extend([turn, 0xFF]);
        p.extend(bch::tests::code(&p));
        p.push(last);
        p
    }

    fn place(unit: u16, sector: usize, half: bool) -> usize {
        let b = blocks(unit).unwrap()[sector % 2];
        usize::from(b) * 64 + ((sector / 2) << u8::from(half))
    }

    fn put(c: &Shared, unit: u16, sector: usize, half: bool, page: Vec<u8>) {
        let mut c = c.borrow_mut();
        let old = c
            .pages
            .as_mut()
            .unwrap()
            .insert(place(unit, sector, half), page);
        assert!(old.is_none(), "a page is written once between erases");
    }

    /// Two chips with the factory's lists, a partition table and a worn list.
    fn formatted() -> (Shared, Docg3<Bus>) {
        let (c, f) = flash(2);
        let mut pages = HashMap::new();
        for chip in 0..2usize {
            let mut map = [0xFF; 512];
            for b in BAD.iter().filter(|_| chip == 0) {
                map[usize::from(b / 8)] &= !(1 << (b % 8));
            }
            pages.insert(chip << 20 | 4, page_of(map, [NONE; 3], 0xFF, 0));
        }
        c.borrow_mut().pages = Some(pages);
        let mut table = [0u8; 512];
        table[..6].copy_from_slice(b"CNAND\0");
        let mut word = |at: usize, v: u32| table[at..at + 4].copy_from_slice(&v.to_le_bytes());
        word(0x0C, 1);
        word(0x10, 1);
        word(0x24, 2); // the table's unit and one more
        for (i, v) in [3, 3, 0, 0, 0, 7, 9, 7, 0x200_0000, 0, 0, 0]
            .into_iter()
            .enumerate()
        {
            word(0x3C + i * 4, v);
        }
        let (h, half) = (HOLDS.into(), HALF.into());
        let disk = [
            60,
            h,
            4,
            0,
            0,
            FIRST.into(),
            LAST.into(),
            10,
            0x70_0000,
            0,
            half,
            1,
        ];
        for (i, v) in disk.into_iter().enumerate() {
            word(0x3C + 56 + i * 4, v);
        }
        for s in [0, 4] {
            put(&c, 5, s, false, page_of(table, [NONE; 3], 0xFF, 0));
        }
        let mut worn = [0u8; 512];
        worn[..2].copy_from_slice(&WORN.to_le_bytes());
        let mut page = page_of(worn, [0; 3], 0, 0);
        page[512..519].copy_from_slice(b"UMDBBT\0");
        let code = bch::tests::code(&page[..520]);
        page[520..527].copy_from_slice(&code);
        put(&c, 5, 8, false, page);
        // a worn unit still says it holds something: 33 as its blocks lie
        let stale = page_of([0xEE; 512], [0x8000, 9, NONE], 3, 0);
        c.borrow_mut()
            .pages
            .as_mut()
            .unwrap()
            .insert(66 * 64, stale);
        (c, f.unwrap())
    }

    /// Writes as Dell's driver does: runs of sectors on the next free pages,
    /// then on a new unit that carries on from the full one, then all copied
    /// to a new unit once four are in use.
    struct Dell {
        c: Shared,
        free: Vec<u16>,
        units: HashMap<u16, Vec<(u16, usize)>>,
        turn: HashMap<u16, u8>,
        wrote: HashMap<u32, u8>,
    }

    impl Dell {
        fn new(c: &Shared) -> Self {
            Self {
                c: c.clone(),
                free: (FIRST..=LAST).filter(|u| blocks(*u).is_some()).collect(),
                units: HashMap::new(),
                turn: HashMap::new(),
                wrote: HashMap::new(),
            }
        }

        fn shape(holds: u16) -> (bool, usize) {
            (holds < HALF, if holds < HALF { 64 } else { SECTORS })
        }

        fn sector(holds: u16, s: usize) -> u32 {
            let halves = u32::from(HALF) * 64;
            s as u32
                + match holds.checked_sub(HALF) {
                    None => u32::from(holds) * 64,
                    Some(h) => halves + u32::from(h) * SECTORS as u32,
                }
        }

        fn new_unit(&mut self, holds: u16, older: u16) -> u16 {
            let unit = self.free.remove(0);
            let turn = self.turn.entry(holds).or_insert(14);
            *turn = (*turn + 1) % 16;
            let of = self.units.entry(holds).or_default();
            if older == NONE {
                of.clear();
            }
            of.push((unit, 0));
            unit
        }

        fn write(&mut self, holds: u16, from: usize, bytes: &[u8]) {
            let (_, n) = Self::shape(holds);
            let used = self.units.get(&holds).cloned().unwrap_or_default();
            match used.last() {
                Some((_, at)) if at + bytes.len() <= n => {}
                Some(_) if used.len() == 4 => {
                    self.tidy(holds);
                    return self.write(holds, from, bytes);
                }
                last => {
                    let older = last.map_or(NONE, |l| l.0);
                    self.new_unit(holds, older);
                }
            }
            self.append(holds, from, bytes);
        }

        fn append(&mut self, holds: u16, from: usize, bytes: &[u8]) {
            let (half, _) = Self::shape(holds);
            let of = self.units.get_mut(&holds).unwrap();
            let older = of.iter().rev().nth(1).map_or(NONE, |o| o.0 - FIRST);
            let (unit, at) = of.last_mut().unwrap();
            for (i, b) in bytes.iter().enumerate() {
                let s = (from + i) as u16;
                let words = match *at {
                    0 => [0x8000 | s, holds, older],
                    _ => [s, i as u16, NONE],
                };
                let p = page_of(
                    [*b; 512],
                    words,
                    self.turn[&holds],
                    if half { 0xFF } else { 0 },
                );
                put(&self.c, *unit, *at, half, p);
                *at += 1;
                self.wrote.insert(Self::sector(holds, usize::from(s)), *b);
            }
        }

        /// The copy into one new unit; the old ones are erased after it.
        fn tidy(&mut self, holds: u16) {
            let old = self.units[&holds].clone();
            let n = Self::shape(holds).1;
            let all: Vec<u8> = (0..n)
                .map(|s| {
                    self.wrote
                        .get(&Self::sector(holds, s))
                        .copied()
                        .unwrap_or(0)
                })
                .collect();
            self.new_unit(holds, NONE);
            self.append(holds, 0, &all);
            for (u, _) in old {
                self.erase(u);
            }
        }

        fn erase(&mut self, unit: u16) {
            let mut c = self.c.borrow_mut();
            for b in blocks(unit).unwrap().map(usize::from) {
                c.pages.as_mut().unwrap().retain(|p, _| p / 64 != b);
            }
            self.free.push(unit);
        }
    }

    fn layout(f: &mut Docg3<Bus>) -> Option<Layout> {
        let mut l = Layout::new();
        l.read(f).unwrap().then_some(l)
    }

    fn everything(f: &mut Docg3<Bus>, dell: &Dell) -> Layout {
        let l = layout(f).unwrap();
        let mut heads = [0; HOLDS as usize];
        let mut d = Disk::open(f, &l, l.parts()[l.plain()], &mut heads).unwrap();
        let mut page = [0; PAGE];
        for s in 0..d.sectors() {
            let found = d.read(f, &l, s, &mut page).unwrap();
            let right = dell.wrote.get(&s).copied();
            assert_eq!(page, [right.unwrap_or(0); PAGE], "sector {s}");
            if right.is_none() {
                assert_eq!(found, Found::Never, "sector {s}");
            } else {
                assert_eq!(found, Found::Newest, "sector {s}");
            }
        }
        l
    }

    #[test]
    fn the_units_are_the_blocks_dell_s_driver_takes() {
        let (_, mut f) = formatted();
        let l = layout(&mut f).unwrap();
        for u in 10..=LAST {
            assert_eq!(l.blocks(u), blocks(u), "unit {u}");
        }
        assert_eq!(l.mended(), 3);
        assert_eq!(l.blocks(UNITS + 7), Some([14, 15]), "on the second chip");
        assert_eq!(l.blocks(4 * UNITS), None);
        assert_eq!((l.plain(), l.parts().len()), (1, 2));
        let disk = l.parts()[1];
        assert_eq!(
            (disk.mode(), disk.first, disk.last),
            (Mode::Reliable, FIRST, LAST)
        );
        assert_eq!(disk.sectors(), 3 * 64 + 21 * 128);
    }

    #[test]
    fn a_flash_without_a_partition_table_has_none() {
        let (c, mut f) = formatted();
        c.borrow_mut()
            .pages
            .as_mut()
            .unwrap()
            .retain(|p, _| p % (1 << 20) == 4);
        assert!(layout(&mut f).is_none());
    }

    /// Two thousand runs at random, each unit tidied up again and again.
    #[test]
    fn every_sector_is_the_last_one_written() {
        let (c, mut f) = formatted();
        let mut dell = Dell::new(&c);
        let mut x = 0x1234_5678u32;
        let mut next = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as usize % n
        };
        // one unit's worth is left alone, to be read as never written
        for i in 0..2_000 {
            let holds = next(usize::from(HOLDS) - 13) as u16;
            let n = Dell::shape(holds).1;
            let from = next(n);
            let len = 1 + next((n - from).min(9));
            let bytes: Vec<u8> = (0..len).map(|j| (i + j * 7) as u8 | 1).collect();
            dell.write(holds, from, &bytes);
            if i % 400 == 0 {
                everything(&mut f, &dell);
            }
        }
        everything(&mut f, &dell);
    }

    fn some(c: &Shared) -> Dell {
        let mut dell = Dell::new(c);
        dell.write(9, 0, &[1; 8]);
        dell.write(9, 2, &[2; 3]);
        dell
    }

    fn read(f: &mut Docg3<Bus>, s: usize) -> (Result<Found, Error>, u8, u16) {
        let l = layout(f).unwrap();
        let mut heads = [0; HOLDS as usize];
        let mut d = Disk::open(f, &l, l.parts()[1], &mut heads).unwrap();
        let mut page = [0; PAGE];
        let r = d.read(f, &l, Dell::sector(9, s), &mut page);
        (r, page[0], d.twice())
    }

    /// Dell's driver gives the older copy here and says nothing.
    #[test]
    fn a_torn_last_page_gives_the_copy_before_it_and_says_so() {
        let (c, mut f) = formatted();
        let dell = some(&c);
        let unit = dell.units[&9][0].0;
        c.borrow_mut().torn.insert(place(unit, 10, false));
        assert_eq!(read(&mut f, 4), (Ok(Found::Older), 1, 0));
        // its two neighbors of the same write are still the newest known
        assert_eq!(read(&mut f, 3), (Ok(Found::Older), 2, 0));
    }

    #[test]
    fn a_tidying_up_cut_short_leaves_the_old_units_in_charge() {
        let (c, mut f) = formatted();
        let mut dell = some(&c);
        let old = dell.units[&9].clone();
        dell.new_unit(9, NONE);
        dell.append(9, 0, &[7; 3]);
        assert_ne!(old, dell.units[&9]);
        assert_eq!(read(&mut f, 0), (Ok(Found::Newest), 1, 1));
        assert_eq!(read(&mut f, 3), (Ok(Found::Newest), 2, 1));
    }

    #[test]
    fn the_first_copy_of_the_table_may_be_damaged() {
        let (c, mut f) = formatted();
        c.borrow_mut().torn.insert(place(5, 0, false));
        some(&c);
        assert_eq!(read(&mut f, 2), (Ok(Found::Newest), 2, 0));
    }

    #[test]
    fn too_little_room_or_too_far_is_refused() {
        let (_, mut f) = formatted();
        let l = layout(&mut f).unwrap();
        let part = l.parts()[1];
        assert!(Disk::open(&mut f, &l, part, &mut [0; 3]).is_err());
        let mut heads = [0; HOLDS as usize];
        let mut d = Disk::open(&mut f, &l, part, &mut heads).unwrap();
        let n = d.sectors();
        assert_eq!(d.read(&mut f, &l, n, &mut [0; PAGE]), Err(Error::Range));
        assert_eq!(d.used(), 0);
    }
}
