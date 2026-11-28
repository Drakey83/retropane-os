//! The card's writes put off: a sector the file system writes while the
//! game plays is kept in RAM, in order, and goes onto the card a little
//! at a time between frames.
//!
//! Why (R431, runs 431a and 431b on the X51v, 2026-11-27/28): Half-Life's
//! autosave froze one frame for 1.15 s. Its four files cost 237, 127, 137
//! and 255 ms at their closes: about 125 ms a file whatever its size (a
//! 4-byte file took 127 ms) plus 0.6 ms a KiB. A file's close is about a
//! dozen single-sector writes of the file system's own (the FAT's two
//! copies, its free count, the entry that reserves the file, the old
//! file's entry and clusters, the new entry) and the card takes about
//! 10 ms to store each: the processor waits, the game stands still.
//!
//! Iterate, don't imitate (rule 0). The engine as it comes writes a save
//! through the C library and waits for every byte, which a 1998 PC's disk
//! cache hid. An operating system hides it with a buffer cache of
//! megabytes and a thread that writes it out; a small port either waits
//! (ours did) or copies that. Ours sits under the file system as a block
//! device and keeps only the *order*: every sector written goes into a
//! ring in the order the file system wrote it, and a pump called once a
//! frame sends the next piece when the card is free. The card therefore
//! sees exactly the writes it would have seen, in the same order, only
//! later; so at any moment it holds a state the node layer's own
//! power-cut rules already cover (a save half way to the card is the old
//! save, whole). A read finds the newest copy of a queued sector in the
//! ring first, so the file system never reads what the card does not
//! hold yet; Half-Life reads its three state files back to pack them, and
//! those reads no longer touch the card at all.
//!
//! The pump never waits for the card. A single sector is sent and its
//! storing left to the card ([`Paced`]: the card log's proven way, quality
//! audit C59, measured on the X51v 2026-10-22); the next pump looks
//! whether it is done and only then drops the sector from the ring, so a
//! failed store is sent again. A run of sectors (a file's bytes) goes as
//! one write of a length fitted to the time a frame can spare ([`fit`]).
//!
//! What it cannot make worse: a full ring writes its oldest sectors at
//! once (the old wait, for what did not fit); a stretch of card reads
//! with no frame between them (a level loading) empties the ring first;
//! [`Behind::flush`] at the program's end empties it. A card that refuses
//! a sector eight times is given up: the ring is dropped and every later
//! write is refused, so the game hears of it.

use rp_hal_api::{BlockDevice, BlockError};

const SECTOR: usize = 512;

/// The longest run a pump sends in one write (32 KiB).
pub const MOST: usize = 64;
/// The run a pump starts with (4 KiB), before [`fit`] has a time.
pub const FIRST: usize = 8;
/// Times a sector is sent again before the card is given up.
const TRIES: u8 = 8;
/// Card reads between two pumps before the ring is emptied first: a frame
/// in play reads the card a few times (a save's own frame about fifty), a
/// level's load thousands.
const LOAD_READS: u32 = 96;
/// The most sectors of one read whose queued ones are counted, to answer
/// it from the ring alone (1 MiB; a longer read goes to the card too).
const SPAN: usize = 2048;

/// A device that may still be storing its last single-sector write when
/// the write returns. A command given to it meanwhile waits by itself;
/// these let a caller who must not wait look first.
pub trait Paced: BlockDevice {
    /// Whether the last write is still being stored (`Ok(false)`: stored,
    /// the device free).
    ///
    /// # Errors
    /// The last write was not stored.
    fn busy(&mut self) -> Result<bool, BlockError> {
        Ok(false)
    }

    /// Waits until the last write is stored.
    ///
    /// # Errors
    /// The last write was not stored.
    fn settle(&mut self) -> Result<(), BlockError> {
        Ok(())
    }
}

/// The run that fits `target` given that a run of `chunk` sectors took
/// `took` (the same unit): halved when it took longer, doubled when it
/// took under half, within 1..=[`MOST`]. Fitted to the card in the slot,
/// not to one card measured once.
#[must_use]
pub fn fit(chunk: usize, took: u32, target: u32) -> usize {
    if took > target {
        (chunk / 2).max(1)
    } else if took.saturating_mul(2) < target {
        (chunk * 2).min(MOST)
    } else {
        chunk.clamp(1, MOST)
    }
}

/// What the ring did, for a run's log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Sectors put into the ring.
    pub queued: u32,
    /// Sectors that replaced the one queued just before (the same sector
    /// written twice running).
    pub merged: u32,
    /// Sectors a pump sent.
    pub sent: u32,
    /// Write commands given to the card from the ring.
    pub commands: u32,
    /// Sectors written at once because the ring was full.
    pub full: u32,
    /// Sectors written at once by an emptying (a load's reads, the end).
    pub emptied: u32,
    /// Sectors of reads answered from the ring alone.
    pub from_ram: u32,
    /// Pumps that found the card still storing and sent nothing.
    pub waits: u32,
    /// Writes the card refused.
    pub failed: u32,
    /// The most sectors in the ring at once.
    pub most: u32,
}

/// `dev` with its writes put off while [`Behind::hold`] is on.
pub struct Behind<'a, D> {
    dev: D,
    /// The ring: each place's sector number and its 512 bytes.
    lba: &'a mut [u32],
    data: &'a mut [u8],
    head: usize,
    len: usize,
    /// Sectors at the head sent and not yet known stored.
    flying: usize,
    on: bool,
    broken: bool,
    tries: u8,
    chunk: usize,
    /// Card reads since the last pump.
    reads: u32,
    counts: Counts,
}

impl<'a, D: Paced> Behind<'a, D> {
    /// No ring yet: every write goes straight to the device.
    pub fn new(dev: D) -> Self {
        Self {
            dev,
            lba: &mut [],
            data: &mut [],
            head: 0,
            len: 0,
            flying: 0,
            on: false,
            broken: false,
            tries: 0,
            chunk: FIRST,
            reads: 0,
            counts: Counts::default(),
        }
    }

    /// The ring's memory: a sector number and 512 bytes a place (the
    /// shorter of the two decides how many).
    ///
    /// # Errors
    /// Sectors still queued could not be written first.
    pub fn give(&mut self, lba: &'a mut [u32], data: &'a mut [u8]) -> Result<(), BlockError> {
        self.flush()?;
        self.lba = lba;
        self.data = data;
        self.head = 0;
        Ok(())
    }

    fn cap(&self) -> usize {
        self.lba.len().min(self.data.len() / SECTOR)
    }

    /// Puts writes off from here on (`true`: the game plays, a pump comes
    /// every frame) or writes them at once again (`false`, the ring
    /// emptied first).
    ///
    /// # Errors
    /// Turning it off, a queued sector could not be written.
    pub fn hold(&mut self, on: bool) -> Result<(), BlockError> {
        if !on {
            self.flush()?;
        }
        self.on = on;
        Ok(())
    }

    /// Sectors waiting in the ring.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.len
    }

    /// Whether the card was given up (every write is refused).
    #[must_use]
    pub fn broken(&self) -> bool {
        self.broken
    }

    /// What the ring did so far.
    #[must_use]
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// The run a pump sends at most.
    #[must_use]
    pub fn chunk(&self) -> usize {
        self.chunk
    }

    /// Sets the run a pump sends at most (see [`fit`]).
    pub fn set_chunk(&mut self, sectors: usize) {
        self.chunk = sectors.clamp(1, MOST);
    }

    /// The device underneath.
    pub fn device(&mut self) -> &mut D {
        &mut self.dev
    }

    fn slot(&self, i: usize) -> usize {
        (self.head + i) % self.cap()
    }

    fn drop_head(&mut self, n: usize) {
        self.head = self.slot(n);
        self.len -= n;
    }

    /// A refused write: tried again later, until the card is given up.
    fn refused(&mut self) -> Result<(), BlockError> {
        self.counts.failed = self.counts.failed.wrapping_add(1);
        self.tries += 1;
        if self.tries >= TRIES {
            self.broken = true;
            self.len = 0;
            self.flying = 0;
            return Err(BlockError::Device);
        }
        Ok(())
    }

    /// One step of the ring toward the card: what was sent last is looked
    /// at (`wait`: waited for), then the next run of at most `most`
    /// sectors is sent. The sectors sent.
    fn step(&mut self, wait: bool, most: usize) -> Result<usize, BlockError> {
        if self.len == 0 {
            return Ok(0);
        }
        if self.flying > 0 {
            let stored = if wait {
                self.dev.settle().map(|()| false)
            } else {
                self.dev.busy()
            };
            match stored {
                Ok(true) => {
                    self.counts.waits = self.counts.waits.wrapping_add(1);
                    return Ok(0);
                }
                Ok(false) => {
                    let n = self.flying;
                    self.flying = 0;
                    self.tries = 0;
                    self.drop_head(n);
                }
                // Not stored: it is still the ring's head, and goes again.
                Err(_) => {
                    self.flying = 0;
                    self.refused()?;
                }
            }
            if self.len == 0 {
                return Ok(0);
            }
        }
        // The head's run: sectors that follow one another on the card and
        // in the ring's memory.
        let s = self.head;
        let first = self.lba[s];
        let mut n = 1;
        while n < most.min(self.len)
            && s + n < self.cap()
            && self.lba[s + n] == first.wrapping_add(n as u32)
        {
            n += 1;
        }
        match self
            .dev
            .write_blocks(first, &self.data[s * SECTOR..(s + n) * SECTOR])
        {
            Ok(()) => {
                self.counts.commands = self.counts.commands.wrapping_add(1);
                if n == 1 {
                    // One sector: the device may still be storing it.
                    self.flying = 1;
                } else {
                    self.tries = 0;
                    self.drop_head(n);
                }
                Ok(n)
            }
            Err(_) => {
                self.refused()?;
                Ok(0)
            }
        }
    }

    /// A frame's turn: the next piece onto the card if the card is free.
    /// Never waits for the card to store a sector. The sectors sent.
    pub fn pump(&mut self) -> usize {
        self.reads = 0;
        let n = self.step(false, self.chunk).unwrap_or(0);
        self.counts.sent = self.counts.sent.wrapping_add(n as u32);
        n
    }

    /// Everything queued onto the card and stored, waiting as long as
    /// that takes.
    ///
    /// # Errors
    /// The card was given up: what was queued is lost (the file system's
    /// own rules hold for what did reach the card).
    pub fn flush(&mut self) -> Result<(), BlockError> {
        while self.len > 0 {
            let n = self.step(true, MOST)?;
            self.counts.emptied = self.counts.emptied.wrapping_add(n as u32);
        }
        if self.flying > 0 {
            // (Unreachable while the ring is empty; kept for the invariant.)
            self.flying = 0;
        }
        self.dev.settle()
    }

    fn push(&mut self, lba: u32, sector: &[u8]) -> Result<(), BlockError> {
        // The same sector as the one queued just before, not yet sent:
        // only the newer need go (the card would hold it after both).
        if self.len > self.flying {
            let last = self.slot(self.len - 1);
            if self.lba[last] == lba {
                self.data[last * SECTOR..(last + 1) * SECTOR].copy_from_slice(sector);
                self.counts.merged = self.counts.merged.wrapping_add(1);
                return Ok(());
            }
        }
        while self.len == self.cap() {
            let n = self.step(true, MOST)?;
            self.counts.full = self.counts.full.wrapping_add(n as u32);
        }
        let at = self.slot(self.len);
        self.lba[at] = lba;
        self.data[at * SECTOR..(at + 1) * SECTOR].copy_from_slice(sector);
        self.len += 1;
        self.counts.queued = self.counts.queued.wrapping_add(1);
        self.counts.most = self.counts.most.max(self.len as u32);
        Ok(())
    }

    /// The queued sectors inside `lba..lba + buf.len() / 512` copied into
    /// `buf`, oldest first (the newest of a sector stays); how many
    /// different sectors of the read they were, where that was counted.
    fn overlay(&self, lba: u32, buf: &mut [u8], count: bool) -> usize {
        let n = buf.len() / SECTOR;
        let mut seen = [0u32; SPAN / 32];
        let mut found = 0;
        for i in 0..self.len {
            let s = self.slot(i);
            let k = self.lba[s].wrapping_sub(lba) as usize;
            if k < n {
                buf[k * SECTOR..(k + 1) * SECTOR]
                    .copy_from_slice(&self.data[s * SECTOR..(s + 1) * SECTOR]);
                if count && k < SPAN && seen[k / 32] & (1 << (k % 32)) == 0 {
                    seen[k / 32] |= 1 << (k % 32);
                    found += 1;
                }
            }
        }
        found
    }
}

impl<D: Paced> BlockDevice for Behind<'_, D> {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        if self.len == 0 {
            return self.dev.read_blocks(lba, buf);
        }
        let n = buf.len() / SECTOR;
        if n <= SPAN && self.overlay(lba, buf, true) == n {
            self.counts.from_ram = self.counts.from_ram.wrapping_add(n as u32);
            return Ok(());
        }
        // The card is read: with no frame between many reads a level is
        // loading, and the ring goes onto the card first (nobody is
        // watching frames).
        self.reads += 1;
        if self.reads > LOAD_READS {
            self.reads = 0;
            self.flush()?;
            return self.dev.read_blocks(lba, buf);
        }
        self.dev.read_blocks(lba, buf)?;
        self.overlay(lba, buf, false);
        Ok(())
    }

    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        if self.broken {
            return Err(BlockError::Device);
        }
        if !self.on || self.cap() == 0 {
            // (`hold(false)` emptied the ring: nothing queued is older.)
            return self.dev.write_blocks(lba, buf);
        }
        for (k, sector) in buf.as_chunks::<SECTOR>().0.iter().enumerate() {
            self.push(lba.wrapping_add(k as u32), sector)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTORS: usize = 256;

    /// A card that stores a single-sector write only after `slow` looks
    /// (`busy`), and says every command it was given.
    struct Card {
        bytes: Vec<u8>,
        /// The single sector sent and not yet stored: its looks left.
        storing: u32,
        slow: u32,
        /// Every write command: its sector and length in sectors.
        log: Vec<(u32, usize)>,
        reads: u32,
        /// Commands that came while a sector was being stored (the device
        /// waited by itself).
        waited: u32,
        /// Writes to refuse from now.
        refuse: u32,
        /// The stored sector turns out bad at the next look.
        bad_store: bool,
    }

    impl Card {
        fn new(slow: u32) -> Self {
            Self {
                bytes: (0..SECTORS * SECTOR).map(|i| (i % 253) as u8).collect(),
                storing: 0,
                slow,
                log: Vec::new(),
                reads: 0,
                waited: 0,
                refuse: 0,
                bad_store: false,
            }
        }
        fn command(&mut self) {
            if self.storing > 0 {
                self.waited += 1;
                self.storing = 0;
            }
        }
    }

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            self.command();
            self.reads += 1;
            let o = lba as usize * SECTOR;
            buf.copy_from_slice(
                self.bytes
                    .get(o..o + buf.len())
                    .ok_or(BlockError::OutOfRange)?,
            );
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            self.command();
            if self.refuse > 0 {
                self.refuse -= 1;
                return Err(BlockError::Device);
            }
            let o = lba as usize * SECTOR;
            self.bytes[o..o + buf.len()].copy_from_slice(buf);
            self.log.push((lba, buf.len() / SECTOR));
            if buf.len() == SECTOR {
                self.storing = self.slow;
            }
            Ok(())
        }
    }

    impl Paced for Card {
        fn busy(&mut self) -> Result<bool, BlockError> {
            if self.storing > 1 {
                self.storing -= 1;
                return Ok(true);
            }
            self.storing = 0;
            if std::mem::take(&mut self.bad_store) {
                return Err(BlockError::Device);
            }
            Ok(false)
        }
        fn settle(&mut self) -> Result<(), BlockError> {
            self.storing = 0;
            if std::mem::take(&mut self.bad_store) {
                return Err(BlockError::Device);
            }
            Ok(())
        }
    }

    fn ring(places: usize) -> (&'static mut [u32], &'static mut [u8]) {
        (
            Box::leak(vec![0u32; places].into_boxed_slice()),
            Box::leak(vec![0u8; places * SECTOR].into_boxed_slice()),
        )
    }

    fn behind(slow: u32, places: usize) -> Behind<'static, Card> {
        let mut b = Behind::new(Card::new(slow));
        let (l, d) = ring(places);
        b.give(l, d).unwrap();
        b.hold(true).unwrap();
        b
    }

    fn read(b: &mut Behind<'static, Card>, lba: u32, n: usize) -> Vec<u8> {
        let mut v = vec![0u8; n * SECTOR];
        b.read_blocks(lba, &mut v).unwrap();
        v
    }

    #[test]
    fn a_queued_write_reads_back_and_reaches_the_card_only_by_the_pump() {
        let mut b = behind(0, 32);
        b.write_blocks(10, &[0xA1; 3 * SECTOR]).unwrap();
        b.write_blocks(40, &[0xB2; SECTOR]).unwrap();
        assert!(b.device().log.is_empty(), "nothing on the card yet");
        // Read back whole from the ring: no card read.
        assert_eq!(read(&mut b, 10, 3), vec![0xA1; 3 * SECTOR]);
        assert_eq!(b.device().reads, 0);
        // A read half queued: the card's bytes with the queued ones over them.
        let mixed = read(&mut b, 9, 2);
        assert_eq!(mixed[..SECTOR], b.device().bytes[9 * SECTOR..10 * SECTOR]);
        assert_eq!(mixed[SECTOR..], [0xA1; SECTOR]);
        assert_eq!(b.device().reads, 1);
        // The pump: the run as one write, then the single sector.
        assert_eq!(b.pump(), 3);
        assert_eq!(b.pump(), 1);
        assert_eq!(b.queued(), 1, "the single sector stays until known stored");
        assert_eq!(b.pump(), 0);
        assert_eq!(b.queued(), 0);
        assert_eq!(b.device().log, vec![(10, 3), (40, 1)]);
        assert_eq!(b.counts().from_ram, 3);
    }

    #[test]
    fn off_or_with_no_ring_a_write_goes_straight_through() {
        let mut b = Behind::new(Card::new(0));
        b.hold(true).unwrap();
        b.write_blocks(3, &[7; SECTOR]).unwrap();
        assert_eq!(b.device().log, vec![(3, 1)], "no ring: written at once");
        let mut b = behind(0, 8);
        b.write_blocks(4, &[8; SECTOR]).unwrap();
        b.hold(false).unwrap();
        assert_eq!(b.device().log, vec![(4, 1)], "turned off: emptied");
        b.write_blocks(5, &[9; SECTOR]).unwrap();
        assert_eq!(b.device().log, vec![(4, 1), (5, 1)]);
    }

    #[test]
    fn the_card_sees_the_writes_in_the_order_they_were_made() {
        let mut b = behind(0, 64);
        // A file's close as the node layer makes it: tables, the bytes,
        // tables again, the same sectors more than once.
        let order = [100u32, 101, 7, 50, 51, 52, 53, 9, 100, 101, 7, 9];
        for (k, &l) in order.iter().enumerate() {
            b.write_blocks(l, &[k as u8; SECTOR]).unwrap();
        }
        b.set_chunk(2);
        while b.queued() > 0 {
            b.pump();
        }
        let sent: Vec<u32> = b
            .device()
            .log
            .iter()
            .flat_map(|&(l, n)| (0..n as u32).map(move |k| l + k))
            .collect();
        assert_eq!(sent, order);
        // And the card holds the newest of each.
        assert_eq!(b.device().bytes[100 * SECTOR], 8);
        assert_eq!(b.device().bytes[7 * SECTOR], 10);
    }

    #[test]
    fn the_same_sector_twice_running_goes_once_with_the_newer_bytes() {
        let mut b = behind(0, 8);
        b.write_blocks(20, &[1; SECTOR]).unwrap();
        b.write_blocks(20, &[2; SECTOR]).unwrap();
        b.write_blocks(21, &[3; SECTOR]).unwrap();
        b.write_blocks(20, &[4; SECTOR]).unwrap();
        assert_eq!((b.queued(), b.counts().merged), (3, 1));
        assert_eq!(read(&mut b, 20, 1), vec![4; SECTOR], "the newest answers");
        b.flush().unwrap();
        assert_eq!(b.device().log, vec![(20, 2), (20, 1)]);
        assert_eq!(b.device().bytes[20 * SECTOR], 4);
    }

    #[test]
    fn a_pump_never_gives_a_command_to_a_card_still_storing() {
        let mut b = behind(3, 32);
        for l in [5u32, 9, 13, 30, 31] {
            b.write_blocks(l, &[l as u8; SECTOR]).unwrap();
        }
        let mut pumps = 0;
        while b.queued() > 0 {
            b.pump();
            pumps += 1;
            assert!(pumps < 100);
        }
        assert_eq!(b.device().waited, 0, "no command while it stored");
        assert!(b.counts().waits > 0, "pumps that left the card alone");
        assert_eq!(b.device().log, vec![(5, 1), (9, 1), (13, 1), (30, 2)]);
        // A sector sent and not yet stored still answers from the ring.
        b.write_blocks(77, &[0x77; SECTOR]).unwrap();
        b.pump();
        assert_eq!(read(&mut b, 77, 1), vec![0x77; SECTOR]);
        assert_eq!(b.device().reads, 0);
    }

    #[test]
    fn a_sector_not_stored_is_sent_again_and_a_dead_card_is_given_up() {
        let mut b = behind(1, 16);
        b.write_blocks(8, &[0x88; SECTOR]).unwrap();
        b.pump();
        b.device().bad_store = true;
        b.pump(); // hears of the bad store, sends it again
        assert_eq!(b.device().log, vec![(8, 1), (8, 1)]);
        while b.queued() > 0 {
            b.pump();
        }
        assert_eq!((b.counts().failed, b.broken()), (1, false));
        // A card that refuses everything: given up after TRIES, and the
        // game's next write hears of it.
        b.write_blocks(9, &[0x99; 2 * SECTOR]).unwrap();
        b.device().refuse = u32::MAX;
        for _ in 0..TRIES {
            b.pump();
        }
        assert!(b.broken());
        assert_eq!(b.queued(), 0);
        assert_eq!(b.write_blocks(9, &[0; SECTOR]), Err(BlockError::Device));
        assert!(b.flush().is_ok(), "nothing left to write");
    }

    #[test]
    fn a_full_ring_writes_its_oldest_at_once_and_loses_nothing() {
        let mut b = behind(2, 4);
        for l in 0..12u32 {
            b.write_blocks(l * 2, &[l as u8 + 1; SECTOR]).unwrap();
        }
        assert!(b.counts().full >= 8);
        b.flush().unwrap();
        for l in 0..12usize {
            assert_eq!(b.device().bytes[l * 2 * SECTOR], l as u8 + 1);
        }
        assert_eq!(b.device().log.len(), 12);
    }

    #[test]
    fn many_card_reads_with_no_pump_between_empty_the_ring_first() {
        let mut b = behind(0, 16);
        b.write_blocks(200, &[0xEE; SECTOR]).unwrap();
        for _ in 0..LOAD_READS {
            read(&mut b, 3, 1);
        }
        assert_eq!(b.queued(), 1, "a frame's worth of reads leaves it");
        read(&mut b, 3, 1);
        assert_eq!(b.queued(), 0, "a load's reads put it on the card");
        assert_eq!(b.device().bytes[200 * SECTOR], 0xEE);
        // A pump between starts the count again.
        for l in [201u32, 205, 209] {
            b.write_blocks(l, &[0xEF; SECTOR]).unwrap();
        }
        for _ in 0..3 {
            for _ in 0..LOAD_READS {
                read(&mut b, 3, 1);
            }
            assert!(b.queued() > 0, "frames between: the pump's pace");
            b.pump();
        }
    }

    /// The whole thing against a plain card, any mix of writes, reads,
    /// pumps and emptyings: every read gives what a card written at once
    /// would, and at the end the two cards are the same.
    #[test]
    fn any_mix_of_writes_reads_and_pumps_matches_a_card_written_at_once() {
        let mut seed = 0x2545_F491u32;
        let mut next = move |m: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % m
        };
        for places in [1usize, 3, 16, 64] {
            for slow in [0u32, 1, 4] {
                let mut b = behind(slow, places);
                let mut plain = Card::new(0).bytes;
                for step in 0..4000u32 {
                    match next(10) {
                        0..=3 => {
                            let n = 1 + next(6) as usize;
                            let l = next((SECTORS - n) as u32);
                            let v: Vec<u8> = (0..n * SECTOR)
                                .map(|i| (step as usize + i / SECTOR * 31) as u8)
                                .collect();
                            b.write_blocks(l, &v).unwrap();
                            plain[l as usize * SECTOR..][..v.len()].copy_from_slice(&v);
                        }
                        4..=6 => {
                            let n = 1 + next(8) as usize;
                            let l = next((SECTORS - n) as u32);
                            assert_eq!(
                                read(&mut b, l, n),
                                plain[l as usize * SECTOR..][..n * SECTOR],
                                "places {places} slow {slow} step {step}"
                            );
                        }
                        7..=8 => {
                            b.set_chunk(1 + next(8) as usize);
                            b.pump();
                        }
                        _ => {
                            if next(20) == 0 {
                                b.flush().unwrap();
                                assert_eq!(b.device().bytes, plain);
                            }
                        }
                    }
                }
                b.flush().unwrap();
                assert_eq!(b.device().bytes, plain, "places {places} slow {slow}");
                assert_eq!(b.counts().failed, 0);
            }
        }
    }

    #[test]
    fn the_run_is_fitted_to_the_time_a_frame_can_spare() {
        assert_eq!(fit(8, 5000, 4000), 4, "too slow: halved");
        assert_eq!(fit(1, 9000, 4000), 1, "never under one sector");
        assert_eq!(fit(8, 1500, 4000), 16, "under half: doubled");
        assert_eq!(fit(MOST, 10, 4000), MOST, "never over the most");
        assert_eq!(fit(8, 3000, 4000), 8, "in between: kept");
    }
}
