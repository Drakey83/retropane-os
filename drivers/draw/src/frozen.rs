//! Frozen pictures (R779 M5c, docs/design/multitasking.md "Apps: warm,
//! frozen, saved"): a warm program's picture that another program needs
//! the slot of is compressed here first, and put back in the same slot,
//! under the same handle, when the program opens again.
//!
//! Rule 0: Windows Mobile's apps redrew everything they lost; Android and
//! iOS drop a cached app's bitmaps under pressure and the app decodes them
//! again; zRAM and iOS's compressor keep whole pages compressed in RAM.
//! Ours keeps the *pictures* compressed (the only thing a warm program
//! loses: its memory has a slot of its own), whole and exact, with LZ4
//! (`lib/lz4`), so a program reopened comes back warm instead of reading
//! its covers from the card and decoding them again: a picture restores
//! in about a millisecond against a card read and a JPEG decode.
//!
//! **Handles stay true.** A picture comes back into its own slot under its
//! own generation, so the program's handles draw it again and a renderer's
//! copy kept by [`Pic::key`](crate:pics:Pic:key) shows the same pixels it
//! was made from. The store never issues that generation to anything else
//! (a slot's generations only count up: see `Pics::alloc_in`), so no key
//! ever names two pictures.
//!
//! Layout: one arena of bytes, blobs laid end to end and compacted when
//! the end is reached; each picture's pixels compressed in [`BLOCK`]-byte
//! pieces (LZ4's blocks are at most 64 KiB), each a 2-byte length then
//! its bytes (a length of 0 marks a piece stored raw: it didn't shrink).
//! No allocator, no `unsafe`.
//!
//! **The card tier (R788, docs/design/multitasking.md "Paging to a
//! card").** Linux swaps a page out at the moment memory runs short, 4 KB
//! where it falls, the slowest and most wearing pattern on an SD card;
//! Windows Mobile never paged data at all. Ours writes *behind*: while the
//! shell is idle, [`Frozen::copy_step`] copies the oldest frozen blobs
//! (already compressed) to a swap file on the card, a few blocks a step,
//! end to end as a log (the card's fast, least-wearing pattern). When the
//! store then needs room, a blob already on the card gives up its RAM at
//! once ([`Frozen::release_one`]): making room never waits on a card
//! write. A program opening again has its blobs read back first
//! ([`Frozen::bring_back`]), so the thaw itself stays in RAM. A blob whose
//! log space is written over, or a card taken out, marks its owner gone
//! ([`Frozen::take_gone`]): it opens fresh, never with a picture missing.
//! A boost, never a need: with no card nothing changes.

use core::cell::{Cell, RefCell};

/// Bytes of pixels compressed as one LZ4 block (16 KiB: the compressor's
/// table and both sides stay in the X51v's 32 KiB D-cache).
pub const BLOCK: usize = 16 * 1024;
/// Pictures held frozen at most: the image's worst case, every other
/// program's pictures frozen at once (its programs' picture slots times
/// the programs but one, held to it by a build check in the image), and
/// sixteen programs' own memory (R1023: Music's radio dial's three
/// layers, 24 more for the eight programs; R1060: Radio's tuned card's
/// cover, 8 more; R1068: the dial's ten ticks, 8 more; R1103: Songs'
/// stars and letters, 72 more, while its smaller covers make the store
/// 70 KB less; R1111: Videos the tenth program and its seven pictures;
/// R682: the Games card's 26 sides, 260 more, 8 KB; R940: LegacySync the
/// eleventh, with no slot of its own; the volume slider of Videos, 10;
/// R1352: File Explorer the twelfth, with no slot of its own, 272 more,
/// 8 KB; R1452: the Installer the thirteenth, likewise).
pub const ENTRIES: usize = 3280;

/// The slot number of a program's own memory ([`Frozen::put_memory`]): no
/// picture's (the store has fewer).
const MEMORY: u16 = u16::MAX;

/// One frozen picture.
#[derive(Clone, Copy, Default)]
pub struct Entry {
    /// Its owner (0: an empty entry; the shell never freezes).
    owner: u8,
    slot: u16,
    era: u16,
    sealed: bool,
    /// Where its blob starts in the arena, and its bytes.
    at: u32,
    len: u32,
    /// The picture's pixels (words).
    words: u32,
    /// Freeze order (the oldest goes first when room runs out).
    age: u32,
    /// Its blob is in the arena (else on the card alone).
    ram: bool,
    /// A whole copy of its blob is on the card, from log block `card`.
    on_card: bool,
    card: u32,
}

impl Entry {
    /// No picture.
    pub const EMPTY: Self = Self {
        owner: 0,
        slot: 0,
        era: 0,
        sealed: false,
        at: 0,
        len: 0,
        words: 0,
        age: 0,
        ram: false,
        on_card: false,
        card: 0,
    };
}

/// The swap file's blocks (bytes each).
pub const CARD_BLOCK: usize = 512;
/// Bytes a [`Frozen::copy_step`] writes at most (whole blocks: 16 KiB, a
/// few milliseconds on the X51v's SD card, 5.0 MB/s into a kept file).
pub const STEP: usize = 16 * 1024;

/// The swap file, in [`CARD_BLOCK`]s counted from its start.
pub trait CardIo {
    /// `data` (whole blocks) written from block `at`.
    fn write_blocks(&mut self, at: u32, data: &[u8]) -> bool;
    /// `buf` (whole blocks) read from block `at`.
    fn read_blocks(&mut self, at: u32, buf: &mut [u8]) -> bool;
}

/// The card tier's log: the file's blocks (0: no card), the next block
/// written (counting up; the file holds it at `head % blocks`), and a copy
/// under way (its entry, freeze age, first block and bytes done).
#[derive(Clone, Copy, Default)]
struct Log {
    blocks: u32,
    head: u32,
    copy: Option<(usize, u32, u32, u32)>,
}

/// The frozen store: an arena, its entries and the compressor's table.
pub struct Frozen<'a> {
    arena: RefCell<&'a mut [u8]>,
    /// LZ4's hash table ([`rp_lz4::TABLE_LEN`] entries; anything in it).
    table: RefCell<&'a mut [u16]>,
    /// Room for one compressed piece before it is copied in.
    piece: RefCell<&'a mut [u8]>,
    entries: [Cell<Entry>; ENTRIES],
    /// How many of them are held, kept by [`Self::set`]: the shell asks
    /// before every rest, and a walk of the entries reads 105 KB, three
    /// times the X51v's data cache.
    held: Cell<usize>,
    /// Nothing to copy to the card, as [`Self::copy_step`] last found, until
    /// an entry changes or a card comes.
    copied: Cell<bool>,
    /// The arena's end in use.
    top: Cell<usize>,
    /// The highest [`Self::top`] reached this run: what the arena had to
    /// hold, for sizing it by use (docs/research/os-slim-2026-12-21.md R1,
    /// R953).
    peak: Cell<usize>,
    clock: Cell<u32>,
    /// Counts for the run log: frozen, thawed, refused (no room).
    pub counts: Cell<(u32, u32, u32)>,
    log: Cell<Log>,
    /// Owners (bit each) who lost a blob kept only on the card.
    gone: Cell<u32>,
    /// Counts for the run log: blobs copied to the card, RAM released,
    /// blobs read back, bytes written.
    pub card_counts: Cell<(u32, u32, u32, u32)>,
}

/// Entries [`Frozen::new`]'s `table` needs (LZ4's hash table).
pub const TABLE: usize = rp_lz4::TABLE_LEN;

/// Bytes [`Frozen::new`]'s `piece` needs.
pub const PIECE: usize = rp_lz4::max_compressed(BLOCK);

impl<'a> Frozen<'a> {
    /// A store in `arena`, with LZ4's `table` (at least
    /// [`rp_lz4::TABLE_LEN`] entries) and `piece` (at least [`PIECE`]
    /// bytes) as its working room.
    #[must_use]
    pub fn new(arena: &'a mut [u8], table: &'a mut [u16], piece: &'a mut [u8]) -> Self {
        Self {
            arena: RefCell::new(arena),
            table: RefCell::new(table),
            piece: RefCell::new(piece),
            entries: [const { Cell::new(Entry::EMPTY) }; ENTRIES],
            held: Cell::new(0),
            copied: Cell::new(false),
            top: Cell::new(0),
            peak: Cell::new(0),
            clock: Cell::new(0),
            counts: Cell::new((0, 0, 0)),
            log: Cell::new(Log {
                blocks: 0,
                head: 0,
                copy: None,
            }),
            gone: Cell::new(0),
            card_counts: Cell::new((0, 0, 0, 0)),
        }
    }

    /// [`Self::new`] made straight into `slot` (the image's: its entries
    /// are 2.3 KB, kept off the start's stack).
    pub fn new_in<'s>(
        slot: &'s mut core::mem::MaybeUninit<Self>,
        arena: &'a mut [u8],
        table: &'a mut [u16],
        piece: &'a mut [u8],
    ) -> &'s mut Self {
        rp_hal_mem::in_place!(slot, Frozen {
            arena: RefCell::new(arena),
            table: RefCell::new(table),
            piece: RefCell::new(piece),
            entries: @each Cell::new(Entry::EMPTY),
            held: Cell::new(0),
            copied: Cell::new(false),
            top: Cell::new(0),
            peak: Cell::new(0),
            clock: Cell::new(0),
            counts: Cell::new((0, 0, 0)),
            log: Cell::new(Log { blocks: 0, head: 0, copy: None }),
            gone: Cell::new(0),
            card_counts: Cell::new((0, 0, 0, 0)),
        })
    }

    /// The arena's end in use at its highest this run, and the arena's
    /// size: what the store needed against what it was given (R953).
    #[must_use]
    pub fn high_water(&self) -> (usize, usize) {
        (self.peak.get(), self.arena.borrow().len())
    }

    /// The arena's end in use moved to `top`.
    fn set_top(&self, top: usize) {
        self.top.set(top);
        self.peak.set(self.peak.get().max(top));
    }

    /// Bytes the frozen pictures hold now.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.in_ram().map(|e| e.len as usize).sum()
    }

    /// Pictures held.
    #[must_use]
    pub fn len(&self) -> usize {
        debug_assert_eq!(self.held.get(), self.live().count());
        self.held.get()
    }

    /// Whether none are held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Entry `c` made `e`: the one way any of them changes.
    fn set(&self, c: &Cell<Entry>, e: Entry) {
        let (was, is) = (c.replace(e).owner != 0, e.owner != 0);
        self.held
            .set(self.held.get() + usize::from(is) - usize::from(was));
        self.copied.set(false);
    }

    fn live(&self) -> impl Iterator<Item = Entry> + '_ {
        self.entries.iter().map(Cell::get).filter(|e| e.owner != 0)
    }

    /// The live entries whose blobs are in the arena.
    fn in_ram(&self) -> impl Iterator<Item = Entry> + '_ {
        self.live().filter(|e| e.ram)
    }

    /// Freezes `px` (a picture of `owner`'s in `slot` at generation `era`):
    /// false when it can't be held (no entry, no room even after the
    /// arena is compacted), and then nothing is kept.
    pub fn put(&self, owner: u8, slot: u16, era: u16, sealed: bool, px: &[u32]) -> bool {
        let bytes = rp_hal_mem::words_as_bytes(px);
        self.put_entry((owner, slot, era, sealed), bytes.len(), &mut |at| {
            self.pack(bytes, at)
        })
    }

    /// `owner`'s own memory kept (O5 P5), `bytes` of it (whole words), asked
    /// for a piece at a time: `get` fills the piece starting at the offset
    /// it is told, `bounce` (at least [`BLOCK`] bytes) holds it. What it had
    /// kept before goes. `false`: no room, and nothing is kept.
    ///
    /// The same store as its pictures, so a program not looked at for a
    /// while goes to the card whole, and comes back whole.
    pub fn put_memory(
        &self,
        owner: u8,
        bytes: usize,
        bounce: &mut [u8],
        get: &mut dyn FnMut(usize, &mut [u8]),
    ) -> bool {
        let Some(bounce) = bounce.get_mut(..BLOCK) else {
            return false;
        };
        if owner == 0 || bytes == 0 || !bytes.is_multiple_of(4) {
            return false;
        }
        self.drop_memory(owner);
        self.put_entry((owner, MEMORY, 0, true), bytes, &mut |start| {
            let mut w = start;
            let mut at = 0;
            while at < bytes {
                let chunk = &mut bounce[..BLOCK.min(bytes - at)];
                get(at, chunk);
                w = self.pack_piece(chunk, w)?;
                at += chunk.len();
            }
            Some(w - start)
        })
    }

    /// `owner`'s kept memory handed back in order, a piece at a time
    /// (`each` gets its offset), and let go: its length, or `None` when it
    /// has none here or a piece didn't come back whole (and then it is let
    /// go too). One kept only on the card is read back first
    /// ([`Self::bring_back`]).
    pub fn take_memory(
        &self,
        owner: u8,
        bounce: &mut [u8],
        each: &mut dyn FnMut(usize, &[u8]),
    ) -> Option<usize> {
        let bounce = bounce.get_mut(..BLOCK)?;
        let c = self.memory_of(owner)?;
        let e = c.get();
        let bytes = e.words as usize * 4;
        let whole = e.ram && {
            let arena = self.arena.borrow();
            let mut r = e.at as usize;
            let end = r + e.len as usize;
            let mut at = 0;
            while at < bytes {
                let chunk = &mut bounce[..BLOCK.min(bytes - at)];
                let Some(next) = piece_out(&arena, r, end, chunk) else {
                    break;
                };
                each(at, chunk);
                r = next;
                at += chunk.len();
            }
            at == bytes
        };
        self.set(c, Entry::EMPTY);
        self.shrink_top();
        whole.then_some(bytes)
    }

    /// The bytes of `owner`'s memory kept here or on the card (0: none).
    #[must_use]
    pub fn memory(&self, owner: u8) -> usize {
        self.memory_of(owner)
            .map_or(0, |c| c.get().words as usize * 4)
    }

    /// `owner`'s kept memory let go.
    pub fn drop_memory(&self, owner: u8) {
        if let Some(c) = self.memory_of(owner) {
            self.set(c, Entry::EMPTY);
            self.shrink_top();
        }
    }

    fn memory_of(&self, owner: u8) -> Option<&Cell<Entry>> {
        self.entries.iter().find(|c| {
            let e = c.get();
            owner != 0 && e.owner == owner && e.slot == MEMORY
        })
    }

    /// An entry made of what `pack` writes from the offset it is given
    /// (`bytes` long before it is compressed).
    fn put_entry(
        &self,
        (owner, slot, era, sealed): (u8, u16, u16, bool),
        bytes: usize,
        pack: &mut dyn FnMut(usize) -> Option<usize>,
    ) -> bool {
        if owner == 0 {
            return false;
        }
        // (a slot may hold two frozen pictures, two owners' at different
        // generations: the one that gave it up and the one that took it)
        let Some(free) = self.entries.iter().position(|c| c.get().owner == 0) else {
            self.refused();
            return false;
        };
        // the worst case first: compact once if it might not fit
        let worst = bytes.div_ceil(BLOCK) * (2 + PIECE.max(BLOCK));
        if self.top.get() + worst > self.arena.borrow().len() {
            self.compact();
        }
        let start = self.top.get();
        let Some(len) = pack(start) else {
            self.refused();
            return false;
        };
        let age = self.clock.get().wrapping_add(1);
        self.clock.set(age);
        self.set(
            &self.entries[free],
            Entry {
                owner,
                slot,
                era,
                sealed,
                at: start as u32,
                len: len as u32,
                words: (bytes / 4) as u32,
                age,
                ram: true,
                on_card: false,
                card: 0,
            },
        );
        self.set_top(start + len);
        let (f, t, r) = self.counts.get();
        self.counts.set((f + 1, t, r));
        true
    }

    fn refused(&self) {
        let (f, t, r) = self.counts.get();
        self.counts.set((f, t, r + 1));
    }

    /// Compresses `bytes` into the arena from `at`, piece by piece; the
    /// bytes written, or `None` when the arena's end is reached.
    fn pack(&self, bytes: &[u8], at: usize) -> Option<usize> {
        let mut w = at;
        for chunk in bytes.chunks(BLOCK) {
            w = self.pack_piece(chunk, w)?;
        }
        Some(w - at)
    }

    /// One piece compressed into the arena at `w`: where the next goes.
    fn pack_piece(&self, chunk: &[u8], w: usize) -> Option<usize> {
        let mut arena = self.arena.borrow_mut();
        let mut table = self.table.borrow_mut();
        let table: &mut [u16; rp_lz4::TABLE_LEN] =
            table.get_mut(..rp_lz4::TABLE_LEN)?.try_into().ok()?;
        let mut piece = self.piece.borrow_mut();
        let n = rp_lz4::compress_with(table, chunk, &mut piece).ok()?;
        // stored raw when it didn't shrink (a photo's noise): length 0
        let (len, body): (u16, &[u8]) = if n < chunk.len() {
            (n as u16, &piece[..n])
        } else {
            (0, chunk)
        };
        let end = w + 2 + body.len();
        if end > arena.len() {
            return None;
        }
        arena[w..w + 2].copy_from_slice(&len.to_le_bytes());
        arena[w + 2..end].copy_from_slice(body);
        Some(end)
    }

    /// The live blobs moved down and everything past them zeroed, with
    /// the compressor's table and piece (rebuilt on each use): Game Mode
    /// frees a zero page ([`crate::pics::Pics::blank_free`]).
    pub fn blank_free(&self) {
        self.compact();
        let top = self.top.get();
        if let Some(rest) = self.arena.borrow_mut().get_mut(top..) {
            rest.fill(0);
        }
        self.table.borrow_mut().fill(0);
        self.piece.borrow_mut().fill(0);
    }

    /// Moves the live blobs down to the arena's start, oldest first, so
    /// the free room is one run at its end.
    fn compact(&self) {
        // in address order without a sorted copy (1,472 entries would be
        // 11.8 KB of the caller's stack, past the stack rule's 4 KB): each
        // step takes the lowest blob at or above the floor and slides it
        // down; blobs never overlap, so nothing above it has moved yet
        let mut arena = self.arena.borrow_mut();
        let mut w = 0;
        let mut floor = 0u32;
        while let Some((i, mut e)) = self
            .entries
            .iter()
            .map(Cell::get)
            .enumerate()
            .filter(|(_, e)| e.owner != 0 && e.ram && e.at >= floor)
            .min_by_key(|(_, e)| e.at)
        {
            let (at, len) = (e.at as usize, e.len as usize);
            arena.copy_within(at..at + len, w);
            floor = e.at + 1;
            e.at = w as u32;
            self.set(&self.entries[i], e);
            w += len;
        }
        self.set_top(w);
    }

    /// `owner`'s frozen pictures: (entry, slot, generation, sealed, words).
    pub fn of(&self, owner: u8) -> impl Iterator<Item = (usize, u16, u16, bool, usize)> + '_ {
        self.entries.iter().enumerate().filter_map(move |(i, c)| {
            let e = c.get();
            (owner != 0 && e.owner == owner).then_some((
                i,
                e.slot,
                e.era,
                e.sealed,
                e.words as usize,
            ))
        })
    }

    /// Entry `i`'s pixels into `dst` (its whole size), the entry let go:
    /// false (and nothing let go) when `dst` isn't its size or a piece
    /// doesn't decompress whole.
    pub fn take(&self, i: usize, dst: &mut [u32]) -> bool {
        let Some(c) = self.entries.get(i) else {
            return false;
        };
        let e = c.get();
        if e.owner == 0 || !e.ram || dst.len() != e.words as usize {
            return false;
        }
        let arena = self.arena.borrow();
        let mut r = e.at as usize;
        let end = r + e.len as usize;
        let out = rp_hal_mem::words_as_bytes_mut(dst);
        for chunk in out.chunks_mut(BLOCK) {
            let Some(next) = piece_out(&arena, r, end, chunk) else {
                return false;
            };
            r = next;
        }
        drop(arena);
        self.set(c, Entry::EMPTY);
        self.shrink_top();
        let (f, t, rr) = self.counts.get();
        self.counts.set((f, t + 1, rr));
        true
    }

    /// Every frozen picture of `owner` let go (it opens fresh, or is gone).
    pub fn drop_owner(&self, owner: u8) {
        if owner != 0 {
            self.drop_where(|e| e.owner == owner);
            self.gone.set(self.gone.get() & !bit(owner));
        }
    }

    fn drop_where(&self, f: impl Fn(&Entry) -> bool) {
        for c in &self.entries {
            let e = c.get();
            if e.owner != 0 && f(&e) {
                self.set(c, Entry::EMPTY);
            }
        }
        self.shrink_top();
    }

    /// The arena's end pulled back over freed blobs at its top (the
    /// common case: the last frozen is the first thawed).
    fn shrink_top(&self) {
        let top = self
            .in_ram()
            .map(|e| (e.at + e.len) as usize)
            .max()
            .unwrap_or(0);
        self.set_top(top);
    }

    /// The oldest frozen picture's owner (what goes first when the store
    /// must give room: to the card, R788, or let go).
    #[must_use]
    pub fn oldest(&self) -> Option<u8> {
        self.live().min_by_key(|e| e.age).map(|e| e.owner)
    }

    /// A swap file of `blocks` [`CARD_BLOCK`]s to copy blobs to (R788),
    /// its log started afresh; 0: no card ([`Self::card_gone`]).
    pub fn set_card(&self, blocks: u32) {
        self.card_gone();
        self.copied.set(false);
        self.log.set(Log {
            blocks,
            head: 0,
            copy: None,
        });
    }

    /// The card taken out (or failing): every blob kept only there is
    /// lost (its owner marked gone), the rest forget their copies.
    pub fn card_gone(&self) {
        for c in &self.entries {
            let mut e = c.get();
            if e.owner == 0 {
                continue;
            }
            if !e.ram {
                self.gone.set(self.gone.get() | bit(e.owner));
                self.set(c, Entry::EMPTY);
            } else {
                e.on_card = false;
                self.set(c, e);
            }
        }
        self.log.set(Log::default());
    }

    /// Whether the card tier has a card.
    #[must_use]
    pub fn has_card(&self) -> bool {
        self.log.get().blocks > 0
    }

    /// Whether `owner` lost a blob kept only on the card, cleared by the
    /// asking (the user is then marked lost: it opens fresh).
    pub fn take_gone(&self, owner: u8) -> bool {
        let b = bit(owner);
        let was = self.gone.get() & b != 0;
        self.gone.set(self.gone.get() & !b);
        was
    }

    /// One step of copying to the card (call it only while idle): up to
    /// `max` bytes (whole blocks, at least one, at most [`STEP`]) of the
    /// oldest blob not yet there written into the log; the bytes written, or `None` with nothing to copy (or no
    /// card). A card write that fails takes the card away
    /// ([`Self::card_gone`]).
    pub fn copy_step(&self, io: &mut dyn CardIo, max: usize) -> Option<usize> {
        let max = (max / CARD_BLOCK * CARD_BLOCK).clamp(CARD_BLOCK, STEP);
        let mut log = self.log.get();
        if log.blocks == 0 || self.copied.get() {
            return None;
        }
        // the copy under way, if its entry is still the same blob
        let current = log.copy.filter(|&(i, age, _, _)| {
            let e = self.entries[i].get();
            e.owner != 0 && e.ram && !e.on_card && e.age == age
        });
        let (i, age, first, done) = match current {
            Some(c) => c,
            None => {
                let oldest = self
                    .entries
                    .iter()
                    .map(Cell::get)
                    .enumerate()
                    .filter(|(_, e)| {
                        e.owner != 0
                            && e.ram
                            && !e.on_card
                            && blocks_of(e.len as usize) <= log.blocks
                    })
                    .min_by_key(|(_, e)| e.age);
                let Some((i, e)) = oldest else {
                    self.copied.set(true);
                    return None;
                };
                let n = blocks_of(e.len as usize);
                // a blob never wraps: past the file's end, the log goes on
                // from its start
                let mut next = log;
                let into = next.head % next.blocks;
                if into + n > next.blocks {
                    next.head = next.head.wrapping_add(next.blocks - into);
                }
                let first = next.head;
                next.head = next.head.wrapping_add(n);
                // never over an older blob's copy: the coldest are the ones
                // worth keeping on the card, and copies writing over each
                // other would never end (a log smaller than the set: the
                // card written for nothing, forever)
                if self.live().any(|x| {
                    x.on_card && x.age < e.age && x.card.wrapping_add(next.blocks) < next.head
                }) {
                    self.copied.set(true);
                    return None;
                }
                log = next;
                self.log.set(log);
                self.overwritten(log);
                (i, e.age, first, 0)
            }
        };
        let e = self.entries[i].get();
        let len = e.len as usize;
        let n = (len - done as usize).min(max);
        let padded = n.div_ceil(CARD_BLOCK) * CARD_BLOCK;
        let ok = {
            let arena = self.arena.borrow();
            let mut piece = self.piece.borrow_mut();
            let from = e.at as usize + done as usize;
            match piece.get_mut(..padded) {
                Some(stage) => {
                    stage[..n].copy_from_slice(&arena[from..from + n]);
                    stage[n..].fill(0);
                    let at = (first % log.blocks) + done / CARD_BLOCK as u32;
                    io.write_blocks(at, stage)
                }
                None => false,
            }
        };
        if !ok {
            self.card_gone();
            return None;
        }
        let done = done + n as u32;
        let (a, r, b, w) = self.card_counts.get();
        if done as usize == len {
            let mut e = e;
            e.on_card = true;
            e.card = first;
            self.set(&self.entries[i], e);
            self.card_counts
                .set((a + 1, r, b, w.wrapping_add(padded as u32)));
            log.copy = None;
        } else {
            self.card_counts
                .set((a, r, b, w.wrapping_add(padded as u32)));
            log.copy = Some((i, age, first, done));
        }
        self.log.set(log);
        Some(n)
    }

    /// Copies the log's head has now written over: forgotten, and a blob
    /// kept only there lost (its owner gone).
    fn overwritten(&self, log: Log) {
        for c in &self.entries {
            let mut e = c.get();
            if e.owner != 0 && e.on_card && e.card.wrapping_add(log.blocks) < log.head {
                if e.ram {
                    e.on_card = false;
                    self.set(c, e);
                } else {
                    self.gone.set(self.gone.get() | bit(e.owner));
                    self.set(c, Entry::EMPTY);
                }
            }
        }
    }

    /// The RAM of the oldest blob already copied to the card given back
    /// (the blob stays on the card), never one of `keep`'s (the user
    /// being thawed; 0: none): false when none is.
    pub fn release_one(&self, keep: u8) -> bool {
        let Some((i, mut e)) = self
            .entries
            .iter()
            .map(Cell::get)
            .enumerate()
            .filter(|(_, e)| e.owner != 0 && e.owner != keep && e.ram && e.on_card)
            .min_by_key(|(_, e)| e.age)
        else {
            return false;
        };
        e.ram = false;
        self.set(&self.entries[i], e);
        self.shrink_top();
        let (a, r, b, w) = self.card_counts.get();
        self.card_counts.set((a, r + 1, b, w));
        true
    }

    /// `owner`'s blobs kept only on the card read back into the arena,
    /// other owners' card copies giving up their RAM for the room: false
    /// when one can't be (no room, a failed read, its copy written over),
    /// and then the user is gone (it opens fresh).
    pub fn bring_back(&self, owner: u8, io: &mut dyn CardIo) -> bool {
        if owner == 0 {
            return true;
        }
        let log = self.log.get();
        while let Some((i, mut e)) = self
            .entries
            .iter()
            .map(Cell::get)
            .enumerate()
            .find(|(_, e)| e.owner == owner && !e.ram)
        {
            let len = e.len as usize;
            let valid = log.blocks > 0 && e.on_card && e.card.wrapping_add(log.blocks) >= log.head;
            let room = valid && self.room_for(len, owner);
            // whole blocks straight into the arena, the last part block
            // through the piece (no padding room needed in the arena)
            let read = room && {
                let top = self.top.get();
                let full = len / CARD_BLOCK * CARD_BLOCK;
                let at = e.card % log.blocks;
                let mut arena = self.arena.borrow_mut();
                let mut piece = self.piece.borrow_mut();
                (full == 0 || io.read_blocks(at, &mut arena[top..top + full]))
                    && (full == len
                        || piece.get_mut(..CARD_BLOCK).is_some_and(|p| {
                            io.read_blocks(at + (full / CARD_BLOCK) as u32, p) && {
                                arena[top + full..top + len].copy_from_slice(&p[..len - full]);
                                true
                            }
                        }))
            };
            if !read {
                self.gone.set(self.gone.get() | bit(owner));
                self.drop_where(|x| x.owner == owner);
                return false;
            }
            e.at = self.top.get() as u32;
            e.ram = true;
            self.set(&self.entries[i], e);
            self.set_top(e.at as usize + e.len as usize);
            let (a, r, b, w) = self.card_counts.get();
            self.card_counts.set((a, r, b + 1, w));
        }
        // a blob lost there before (written over, the card pulled): false
        self.gone.get() & bit(owner) == 0
    }

    /// `need` bytes free at the arena's end: compacted first, then other
    /// owners' card copies give up their RAM, oldest first.
    fn room_for(&self, need: usize, owner: u8) -> bool {
        let len = self.arena.borrow().len();
        if self.top.get() + need <= len {
            return true;
        }
        self.compact();
        while self.top.get() + need > len {
            let Some((i, mut e)) = self
                .entries
                .iter()
                .map(Cell::get)
                .enumerate()
                .filter(|(_, e)| e.owner != 0 && e.owner != owner && e.ram && e.on_card)
                .min_by_key(|(_, e)| e.age)
            else {
                return false;
            };
            e.ram = false;
            self.set(&self.entries[i], e);
            self.compact();
        }
        true
    }
}

/// The piece at `r` of a blob that ends at `end`, decompressed to fill
/// `chunk`: where the next one starts.
fn piece_out(arena: &[u8], r: usize, end: usize, chunk: &mut [u8]) -> Option<usize> {
    let blob = arena.get(r..end)?;
    let (len, rest) = blob.split_first_chunk::<2>()?;
    let len = usize::from(u16::from_le_bytes(*len));
    if len == 0 {
        chunk.copy_from_slice(rest.get(..chunk.len())?);
        Some(r + 2 + chunk.len())
    } else {
        let n = rp_lz4::decompress(rest.get(..len)?, chunk).ok()?;
        (n == chunk.len()).then_some(r + 2 + len)
    }
}

/// `owner`'s bit (owners are under 32).
fn bit(owner: u8) -> u32 {
    1u32.checked_shl(u32::from(owner)).unwrap_or(0)
}

/// Card blocks `bytes` take.
fn blocks_of(bytes: usize) -> u32 {
    bytes.div_ceil(CARD_BLOCK) as u32
}
