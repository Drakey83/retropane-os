//! Windows Mobile's own storage on the flash: which page holds what
//! (docs/hw/flash.md, "The translation layer"), **for reading only**, to get
//! the owner's files off before the flash becomes ours.
//!
//! Dell's driver keeps the whole answer in RAM (5 bytes a unit and a page
//! table for each open one), saves it at a clean stop and trusts the saved
//! copy at the next start. Ours keeps 2 bytes a unit and takes the rest from
//! the flash when asked, so there is no saved table to be wrong. Where Dell
//! hands back an older copy of a sector it couldn't read and says nothing,
//! ours says so ([`Found::Older`]), and every page is asked which sector it
//! holds before its bytes are believed.
//!
//! A unit is a pair of blocks, 64 KiB, its sectors taken from the two in
//! turn. **Not run on the X51v yet**: the rules are from Dell's code.

use rp_hal_api::RegisterBus16;

use crate::{BLOCKS, Docg3, Error, FACTORY_MAP_PAGE, Mode, PAGE, SPARE, factory_good};

/// Units to a chip.
pub const UNITS: u16 = BLOCKS / 2;
/// Sectors to a unit.
pub const SECTORS: usize = 128;
/// No unit.
pub const NONE: u16 = 0xFFFF;
/// Units at each chip's start that no partition uses.
const RESERVED: u16 = 5;
/// Units from a chip's start where the partition table is looked for.
const TABLE_WITHIN: u16 = 16;
/// Units one after the other for the same sectors, at most (Dell: 7, and
/// gives up at twice that).
const CHAIN: usize = 14;
/// Units put together from two bad ones' good halves, at most (5%, as Dell).
const PAIRS: usize = 4 * UNITS as usize / 20;
/// Good halves waiting for the other half, at most (Dell).
const HALVES: usize = 36;
const PARTS: usize = 6;

/// One partition, its numbers added up over the chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// Usable units it was given.
    pub size: u16,
    /// Units' worth of sectors it holds.
    pub holds: u16,
    /// The first unit it may use, and the first and last of its data.
    pub from: u16,
    /// The first of its data.
    pub first: u16,
    /// The last.
    pub last: u16,
    /// Of what it holds, the units kept in the half-filled mode.
    pub half: u16,
    /// A half-filled unit has `128 >> this` sectors.
    pub shift: u8,
    /// Dell's flags.
    pub flags: u32,
}

impl Part {
    const NONE: Self = Self {
        size: 0,
        holds: 0,
        from: 0,
        first: 0,
        last: 0,
        half: 0,
        shift: 0,
        flags: 0,
    };

    /// How its half-filled units are read; none, if it has no such mode.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        match (self.flags & 0x20_0000 != 0, self.flags & 0x40_0000 != 0) {
            (true, true) => Mode::Reliable,
            (true, false) => Mode::Fast,
            _ => Mode::Plain,
        }
    }

    const fn mends(&self) -> bool {
        self.flags & 0x10_0000 != 0
    }

    const fn half_sectors(&self) -> u32 {
        SECTORS as u32 >> self.shift
    }

    /// The disk's size in sectors.
    #[must_use]
    pub const fn sectors(&self) -> u32 {
        (self.holds - self.half) as u32 * SECTORS as u32 + self.half as u32 * self.half_sectors()
    }

    /// The unit's worth of sectors that holds `sector`, and its place there.
    fn split(&self, sector: u32) -> (u16, usize) {
        let halves = u32::from(self.half) * self.half_sectors();
        if let Some(s) = sector.checked_sub(halves) {
            let n = SECTORS as u32;
            (self.half + (s / n) as u16, (s % n) as usize)
        } else {
            let n = self.half_sectors();
            ((sector / n) as u16, (sector % n) as usize)
        }
    }
}

/// Which units can be used, and the partitions over them. 2 KB.
pub struct Layout {
    parts: [Part; PARTS],
    count: u8,
    plain: u8,
    bad: [u8; 4 * UNITS as usize / 8],
    worn: [u8; 4 * UNITS as usize / 8],
    pairs: [(u16, [u16; 2]); PAIRS],
    paired: usize,
}

impl Default for Layout {
    fn default() -> Self {
        Self::new()
    }
}

const fn bit(map: &[u8], n: u16) -> bool {
    map[n as usize / 8] >> (n % 8) & 1 != 0
}

fn set(map: &mut [u8], n: u16) {
    map[usize::from(n / 8)] |= 1 << (n % 8);
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn half(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

impl Layout {
    /// Nothing known yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            parts: [Part::NONE; PARTS],
            count: 0,
            plain: 0,
            bad: [0; 4 * UNITS as usize / 8],
            worn: [0; 4 * UNITS as usize / 8],
            pairs: [(0, [0; 2]); PAIRS],
            paired: 0,
        }
    }

    /// Reads the factory's lists, the partition tables and the lists of worn
    /// units off every chip, once, into a new one (in place: it is 2 KB).
    /// False: no partition table.
    pub fn read<B: RegisterBus16>(&mut self, f: &mut Docg3<B>) -> Result<bool, Error> {
        let (mut data, mut spare) = ([0u8; PAGE], [0u8; SPARE]);
        let mut starts = [0u16; 4];
        let mut found = false;
        for chip in 0..f.chips() {
            let base = u16::from(chip) * UNITS;
            f.read(
                chip,
                0,
                FACTORY_MAP_PAGE,
                Mode::Plain,
                &mut data,
                &mut spare,
            )?;
            let map = data;
            for u in 0..UNITS {
                if !(factory_good(&map, u * 2) && factory_good(&map, u * 2 + 1)) {
                    set(&mut self.bad, base + u);
                }
            }
            // the table: the first good unit with one, two copies in each
            let mut table = None;
            'units: for u in (RESERVED..TABLE_WITHIN).filter(|u| !bit(&self.bad, base + u)) {
                for copy in [0, 4] {
                    match self.sector(f, base + u, Mode::Plain, copy, &mut data, &mut spare) {
                        Ok(_) if data.starts_with(b"CNAND\0") => {
                            table = Some(u);
                            break 'units;
                        }
                        Ok(_) | Err(Error::Unreadable | Error::Blank) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            let Some(table) = table else { continue };
            found = true;
            self.add(&data);
            // the units before the partitions: so many good ones
            let mut kept = word(&data, 0x24) as u16;
            let mut start = RESERVED;
            while kept > 0 && start < UNITS {
                kept -= u16::from(!bit(&self.bad, base + start));
                start += 1;
            }
            starts[usize::from(chip)] = base + start;
            // the worn ones, in the same unit as the table
            for s in (8..SECTORS).step_by(4) {
                match self.sector(f, base + table, Mode::Plain, s, &mut data, &mut spare) {
                    Ok(_) if spare.starts_with(b"UMDBBT\0") => {
                        for n in data.as_chunks::<2>().0 {
                            match u16::from_le_bytes(*n) {
                                0 => break,
                                n if n < 4 * UNITS => set(&mut self.worn, n),
                                _ => {}
                            }
                        }
                    }
                    Ok(_) | Err(Error::Blank) => {}
                    Err(Error::Unreadable) => break,
                    Err(e) => return Err(e),
                }
            }
        }
        if !found {
            return Ok(false);
        }
        self.mend(f, &starts)?;
        Ok(true)
    }

    /// One chip's part of the partition table.
    fn add(&mut self, table: &[u8; PAGE]) {
        let (plain, disks) = (word(table, 0x0C), word(table, 0x10));
        self.plain = plain.min(PARTS as u32) as u8;
        self.count = plain.saturating_add(disks).min(PARTS as u32) as u8;
        for (p, e) in self.parts.iter_mut().zip(table[0x3C..].as_chunks::<56>().0) {
            let w = |n: usize| word(e, n * 4);
            p.size = p.size.saturating_add(w(0) as u16);
            p.holds = p.holds.saturating_add(w(1) as u16);
            p.half = p.half.saturating_add(w(10) as u16);
            p.first |= w(5) as u16;
            p.last |= w(6) as u16;
            p.from |= w(7) as u16;
            p.shift |= (w(11) as u8).min(7);
            p.flags |= w(8);
        }
    }

    /// Dell's way with a unit that has one bad block: the good one waits, and
    /// the next unit that adds a good block of the other plane becomes a
    /// whole unit made of the two. The same steps in the same order, or the
    /// numbers after it wouldn't mean the same blocks.
    fn mend<B: RegisterBus16>(&mut self, f: &mut Docg3<B>, starts: &[u16; 4]) -> Result<(), Error> {
        let all = u16::from(f.chips()) * UNITS;
        let mut unit = starts[0];
        let (mut map, mut spare) = ([0u8; PAGE], [0u8; SPARE]);
        for p in 0..usize::from(self.count) {
            let part = self.parts[p];
            let (mut halves, mut waiting) = ([0u16; HALVES], 0);
            let (mut had, mut chip) = (0, NONE);
            while had < part.size && unit < all {
                let u = unit;
                unit += 1;
                if u < starts[usize::from(u / UNITS)] {
                    continue;
                }
                if !bit(&self.bad, u) {
                    had += 1;
                    continue;
                }
                if !part.mends() {
                    continue;
                }
                if chip != u / UNITS {
                    chip = u / UNITS;
                    waiting = 0;
                    f.read(
                        chip as u8,
                        0,
                        FACTORY_MAP_PAGE,
                        Mode::Plain,
                        &mut map,
                        &mut spare,
                    )?;
                }
                for b in [u % UNITS * 2, u % UNITS * 2 + 1] {
                    if factory_good(&map, b) && waiting < HALVES {
                        halves[waiting] = b;
                        waiting += 1;
                    }
                }
                let of = |plane| halves[..waiting].iter().position(|b| b % 2 == plane);
                let (Some(even), Some(odd)) = (of(0), of(1)) else {
                    continue;
                };
                if self.paired == PAIRS {
                    continue;
                }
                let pair = [halves[even], halves[odd]];
                self.pairs[self.paired] = (u, pair);
                self.paired += 1;
                had += 1;
                for b in pair {
                    // the last one moves into the gap, as Dell does it
                    let at = halves[..waiting].iter().position(|h| *h == b).unwrap_or(0);
                    waiting -= 1;
                    halves[at] = halves[waiting];
                }
            }
        }
        Ok(())
    }

    /// The partitions in order: the first [`Layout::plain`] hold their data
    /// block after block, the rest are disks.
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts[..usize::from(self.count)]
    }

    /// How many of [`Layout::parts`] are no disks.
    #[must_use]
    pub const fn plain(&self) -> usize {
        self.plain as usize
    }

    /// Units made of two bad ones' good halves.
    #[must_use]
    pub const fn mended(&self) -> usize {
        self.paired
    }

    /// The two blocks of `unit` in its chip; `None` if it can't be used.
    #[must_use]
    pub fn blocks(&self, unit: u16) -> Option<[u16; 2]> {
        if unit >= 4 * UNITS || bit(&self.worn, unit) {
            return None;
        }
        if bit(&self.bad, unit) {
            let pairs = &self.pairs[..self.paired];
            let at = pairs.binary_search_by_key(&unit, |p| p.0).ok()?;
            return Some(pairs[at].1);
        }
        let b = unit % UNITS * 2;
        Some([b, b + 1])
    }

    /// One sector of a unit, counted as they lie: the two blocks in turn,
    /// and in a half-filled unit every other page.
    #[inline(never)]
    fn sector<B: RegisterBus16>(
        &self,
        f: &mut Docg3<B>,
        unit: u16,
        mode: Mode,
        at: usize,
        data: &mut [u8; PAGE],
        spare: &mut [u8; SPARE],
    ) -> Result<u8, Error> {
        let blocks = self.blocks(unit).ok_or(Error::Range)?;
        let page = (at / 2) << u8::from(mode != Mode::Plain);
        let chip = (unit / UNITS) as u8;
        f.read(chip, blocks[at % 2], page as u8, mode, data, spare)
    }
}

/// What a unit's first page says of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct First {
    /// The unit's worth of sectors it is for.
    holds: u16,
    /// The unit it carries on from, counted from the partition's first.
    older: u16,
    /// Its turn, 0 to 15: one more than the older one's.
    turn: u8,
}

impl First {
    fn follows(&self, older: &Self) -> bool {
        self.holds == older.holds && self.turn == (older.turn + 1) & 15
    }
}

/// How sure a sector's bytes are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The newest copy.
    Newest,
    /// A page after it couldn't be read: that one may have been a newer copy
    /// (or the write the battery ran out on).
    Older,
    /// Never written: zeros.
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    unit: u16,
    page: u8,
    sure: bool,
}

const NOWHERE: Place = Place {
    unit: NONE,
    page: 0,
    sure: true,
};

/// One disk partition, found by its units' own words.
pub struct Disk<'a> {
    part: Part,
    heads: &'a mut [u16],
    /// The unit's worth of sectors that `places` is of.
    of: u16,
    places: [Place; SECTORS],
    never: Found,
    twice: u16,
}

impl<'a> Disk<'a> {
    /// Reads the first page of each unit of `part`. `heads` needs
    /// `part.holds` places: the newest unit for each unit's worth of sectors.
    pub fn open<B: RegisterBus16>(
        f: &mut Docg3<B>,
        layout: &Layout,
        part: Part,
        heads: &'a mut [u16],
    ) -> Result<Self, Error> {
        let heads = heads
            .get_mut(..usize::from(part.holds))
            .ok_or(Error::Range)?;
        if part.half > part.holds || part.first > part.last {
            return Err(Error::Range);
        }
        heads.fill(NONE);
        let mut d = Self {
            part,
            heads,
            of: NONE,
            places: [NOWHERE; SECTORS],
            never: Found::Never,
            twice: 0,
        };
        for u in 0..=part.last - part.first {
            let Some(new) = d.first(f, layout, u)? else {
                continue;
            };
            let at = usize::from(new.holds);
            let had = d.heads[at];
            if had == NONE || d.leads(f, layout, u, had)? {
                d.heads[at] = u;
            } else if !d.leads(f, layout, had, u)? {
                d.heads[at] = d.rivals(f, layout, had, u)?;
            }
        }
        Ok(d)
    }

    /// The disk's size in sectors.
    #[must_use]
    pub const fn sectors(&self) -> u32 {
        self.part.sectors()
    }

    /// Units' worth of sectors with anything written.
    #[must_use]
    pub fn used(&self) -> usize {
        self.heads.iter().filter(|h| **h != NONE).count()
    }

    /// Units' worth of sectors that two units both claimed, neither carrying
    /// on from the other: a tidying-up that was cut short.
    #[must_use]
    pub const fn twice(&self) -> u16 {
        self.twice
    }

    #[inline(never)]
    fn first<B: RegisterBus16>(
        &self,
        f: &mut Docg3<B>,
        layout: &Layout,
        unit: u16,
    ) -> Result<Option<First>, Error> {
        let (mut data, mut spare) = ([0u8; PAGE], [0u8; SPARE]);
        let at = self.part.first + unit;
        if layout.blocks(at).is_none() {
            return Ok(None);
        }
        // the page's last spare byte tells how it was written: filled in
        // half, it is still (nearly) all ones
        let half = self.part.mode();
        let mut r = layout.sector(f, at, half, 0, &mut data, &mut spare);
        if half != Mode::Plain
            && (r == Err(Error::Unreadable) || r.is_ok() && spare[15].count_zeros() > 3)
        {
            r = layout.sector(f, at, Mode::Plain, 0, &mut data, &mut spare);
        }
        match r {
            Ok(_) => {}
            Err(Error::Blank | Error::Unreadable) => return Ok(None),
            Err(e) => return Err(e),
        }
        let first = First {
            holds: half_at(&spare, 1),
            older: half_at(&spare, 2),
            turn: spare[6] & 15,
        };
        let units = self.part.last - self.part.first + 1;
        Ok((half_at(&spare, 0) & 0x8000 != 0
            && first.holds < self.part.holds
            && (first.older == NONE || first.older < units))
            .then_some(first))
    }

    /// The unit that `unit` carries on from, if it says the same.
    #[inline(never)]
    fn older<B: RegisterBus16>(
        &self,
        f: &mut Docg3<B>,
        layout: &Layout,
        unit: u16,
    ) -> Result<Option<u16>, Error> {
        let Some(first) = self.first(f, layout, unit)? else {
            return Ok(None);
        };
        if first.older == NONE || first.older == unit {
            return Ok(None);
        }
        Ok(self
            .first(f, layout, first.older)?
            .filter(|o| first.follows(o))
            .map(|_| first.older))
    }

    /// Whether `unit` carries on from `other`, by however many steps.
    fn leads<B: RegisterBus16>(
        &self,
        f: &mut Docg3<B>,
        layout: &Layout,
        unit: u16,
        other: u16,
    ) -> Result<bool, Error> {
        let mut at = unit;
        for _ in 0..CHAIN {
            match self.older(f, layout, at)? {
                Some(o) if o == other => return Ok(true),
                Some(o) => at = o,
                None => break,
            }
        }
        Ok(false)
    }

    /// Two units for the same sectors, neither carrying on from the other.
    /// The newer is taken if it has older ones behind it; one that stands
    /// alone may be a copy that was never finished, so the older is (Dell).
    fn rivals<B: RegisterBus16>(
        &mut self,
        f: &mut Docg3<B>,
        layout: &Layout,
        a: u16,
        b: u16,
    ) -> Result<u16, Error> {
        self.twice += 1;
        let (Some(x), Some(y)) = (self.first(f, layout, a)?, self.first(f, layout, b)?) else {
            return Ok(a);
        };
        let (old, new) = if x.follows(&y) { (b, a) } else { (a, b) };
        Ok(if self.older(f, layout, new)?.is_some() {
            new
        } else {
            old
        })
    }

    /// Where each sector of `holds` lies: its units from the newest, each
    /// from its last page back, the first copy met being the newest.
    fn map<B: RegisterBus16>(
        &mut self,
        f: &mut Docg3<B>,
        layout: &Layout,
        holds: u16,
    ) -> Result<(), Error> {
        self.of = NONE;
        self.places = [NOWHERE; SECTORS];
        self.never = Found::Never;
        let (mode, sectors, pages) = self.shape(holds);
        let (mut data, mut spare) = ([0u8; PAGE], [0u8; SPARE]);
        let mut sure = true;
        let mut at = Some(self.heads[usize::from(holds)]).filter(|u| *u != NONE);
        for _ in 0..CHAIN {
            let Some(unit) = at else { break };
            let abs = self.part.first + unit;
            // pages are written in order, so the blank ones are at the end
            let (mut from, mut to) = (0, pages);
            while from < to {
                let mid = (from + to) / 2;
                match layout.sector(f, abs, mode, mid, &mut data, &mut spare) {
                    Err(Error::Blank) => to = mid,
                    Ok(_) | Err(Error::Unreadable) => from = mid + 1,
                    Err(e) => return Err(e),
                }
            }
            let mut end = to;
            while let Some(page) = end.checked_sub(1) {
                end = page;
                match layout.sector(f, abs, mode, page, &mut data, &mut spare) {
                    Ok(_) => {}
                    Err(Error::Unreadable) => {
                        sure = false;
                        continue;
                    }
                    Err(Error::Blank) => continue,
                    Err(e) => return Err(e),
                }
                // the sector it holds, and how many before it were written
                // with it, on the pages before
                let s = usize::from(half_at(&spare, 0) & 0x7FF);
                let with = match page {
                    0 => 0,
                    _ => usize::from(half_at(&spare, 1) & 0x7FF),
                };
                if s >= sectors || with > page || with > s {
                    sure = false;
                    continue;
                }
                for n in 0..=with {
                    let place = &mut self.places[s - n];
                    if place.unit == NONE {
                        *place = Place {
                            unit,
                            page: (page - n) as u8,
                            sure,
                        };
                    }
                }
                end = page - with;
            }
            at = self.older(f, layout, unit)?;
        }
        if !sure {
            self.never = Found::Older;
        }
        self.of = holds;
        Ok(())
    }

    const fn shape(&self, holds: u16) -> (Mode, usize, usize) {
        if holds < self.part.half {
            let pages = match self.part.mode() {
                Mode::Plain => SECTORS,
                _ => SECTORS / 2,
            };
            (self.part.mode(), self.part.half_sectors() as usize, pages)
        } else {
            (Mode::Plain, SECTORS, SECTORS)
        }
    }

    /// One sector of the disk, and how sure it is.
    ///
    /// `Unreadable`: the newest copy is there and can't be read. Dell's
    /// driver gives an older one then, without a word.
    pub fn read<B: RegisterBus16>(
        &mut self,
        f: &mut Docg3<B>,
        layout: &Layout,
        sector: u32,
        data: &mut [u8; PAGE],
    ) -> Result<Found, Error> {
        if sector >= self.sectors() {
            return Err(Error::Range);
        }
        let (holds, s) = self.part.split(sector);
        if self.of != holds {
            self.map(f, layout, holds)?;
        }
        let place = self.places[s];
        if place.unit == NONE {
            data.fill(0);
            return Ok(self.never);
        }
        let mut spare = [0u8; SPARE];
        let abs = self.part.first + place.unit;
        let mode = self.shape(holds).0;
        layout.sector(f, abs, mode, place.page.into(), data, &mut spare)?;
        if usize::from(half_at(&spare, 0) & 0x7FF) != s {
            return Err(Error::Unreadable);
        }
        Ok(if place.sure {
            Found::Newest
        } else {
            Found::Older
        })
    }
}

/// The `n`th 16-bit number of a page's spare bytes.
fn half_at(spare: &[u8; SPARE], n: usize) -> u16 {
    half(spare, n * 2)
}
