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
//! own generation, so the program's handles draw it again and a
//! renderer's copy kept by [`Pic::key`](crate::pics::Pic::key) shows the
//! same pixels it was made from. The store never issues that generation
//! to anything else (a slot's generations only count up: see
//! `Pics::alloc_in`), so no key ever names two pictures.
//!
//! Layout: one arena of bytes, blobs laid end to end and compacted when
//! the end is reached; each picture's pixels compressed in [`BLOCK`]-byte
//! pieces (LZ4's blocks are at most 64 KiB), each a 2-byte length then
//! its bytes (a length of 0 marks a piece stored raw: it didn't shrink).
//! No allocator, no `unsafe`.

use core::cell::{Cell, RefCell};

/// Bytes of pixels compressed as one LZ4 block (16 KiB: the compressor's
/// table and both sides stay in the X51v's 32 KiB D-cache).
pub const BLOCK: usize = 16 * 1024;
/// Pictures held frozen at most: the image's worst case, every other
/// program's pictures frozen at once (its programs' picture slots times
/// the programs but one, held to it by a build check in the image).
pub const ENTRIES: usize = 1472;

/// One frozen picture.
#[derive(Clone, Copy, Default)]
pub struct Entry {
    /// Its owner (0: an empty entry; the shell never freezes).
    owner: u8,
    slot: u8,
    era: u16,
    sealed: bool,
    /// Where its blob starts in the arena, and its bytes.
    at: u32,
    len: u32,
    /// The picture's pixels (words).
    words: u32,
    /// Freeze order (the oldest goes first when room runs out).
    age: u32,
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
    };
}

/// The frozen store: an arena, its entries and the compressor's table.
pub struct Frozen<'a> {
    arena: RefCell<&'a mut [u8]>,
    /// LZ4's hash table ([`rp_lz4::TABLE_LEN`] entries; anything in it).
    table: RefCell<&'a mut [u16]>,
    /// Room for one compressed piece before it is copied in.
    piece: RefCell<&'a mut [u8]>,
    entries: [Cell<Entry>; ENTRIES],
    /// The arena's end in use.
    top: Cell<usize>,
    clock: Cell<u32>,
    /// Counts for the run log: frozen, thawed, refused (no room).
    pub counts: Cell<(u32, u32, u32)>,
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
            top: Cell::new(0),
            clock: Cell::new(0),
            counts: Cell::new((0, 0, 0)),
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
            top: Cell::new(0),
            clock: Cell::new(0),
            counts: Cell::new((0, 0, 0)),
        })
    }

    /// Bytes the frozen pictures hold now.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.live().map(|e| e.len as usize).sum()
    }

    /// Pictures held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.live().count()
    }

    /// Whether none are held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn live(&self) -> impl Iterator<Item = Entry> + '_ {
        self.entries.iter().map(Cell::get).filter(|e| e.owner != 0)
    }

    /// Freezes `px` (a picture of `owner`'s in `slot` at generation `era`):
    /// false when it can't be held (no entry, no room even after the
    /// arena is compacted), and then nothing is kept.
    pub fn put(&self, owner: u8, slot: u8, era: u16, sealed: bool, px: &[u32]) -> bool {
        if owner == 0 {
            return false;
        }
        // (a slot may hold two frozen pictures, two owners' at different
        // generations: the one that gave it up and the one that took it)
        let Some(free) = self.entries.iter().position(|c| c.get().owner == 0) else {
            self.refused();
            return false;
        };
        let bytes = rp_hal_mem::words_as_bytes(px);
        // the worst case first: compact once if it might not fit
        let worst = bytes.len().div_ceil(BLOCK) * (2 + PIECE.max(BLOCK));
        if self.top.get() + worst > self.arena.borrow().len() {
            self.compact();
        }
        let start = self.top.get();
        let Some(len) = self.pack(bytes, start) else {
            self.refused();
            return false;
        };
        let age = self.clock.get().wrapping_add(1);
        self.clock.set(age);
        self.entries[free].set(Entry {
            owner,
            slot,
            era,
            sealed,
            at: start as u32,
            len: len as u32,
            words: px.len() as u32,
            age,
        });
        self.top.set(start + len);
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
        let mut arena = self.arena.borrow_mut();
        let mut table = self.table.borrow_mut();
        let table: &mut [u16; rp_lz4::TABLE_LEN] =
            table.get_mut(..rp_lz4::TABLE_LEN)?.try_into().ok()?;
        let mut piece = self.piece.borrow_mut();
        let mut w = at;
        for chunk in bytes.chunks(BLOCK) {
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
            w = end;
        }
        Some(w - at)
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
            .filter(|(_, e)| e.owner != 0 && e.at >= floor)
            .min_by_key(|(_, e)| e.at)
        {
            let (at, len) = (e.at as usize, e.len as usize);
            arena.copy_within(at..at + len, w);
            floor = e.at + 1;
            e.at = w as u32;
            self.entries[i].set(e);
            w += len;
        }
        self.top.set(w);
    }

    /// `owner`'s frozen pictures: (entry, slot, generation, sealed, words).
    pub fn of(&self, owner: u8) -> impl Iterator<Item = (usize, u8, u16, bool, usize)> + '_ {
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
        if e.owner == 0 || dst.len() != e.words as usize {
            return false;
        }
        let arena = self.arena.borrow();
        let mut r = e.at as usize;
        let end = r + e.len as usize;
        let out = rp_hal_mem::words_as_bytes_mut(dst);
        for chunk in out.chunks_mut(BLOCK) {
            if r + 2 > end {
                return false;
            }
            let len = usize::from(u16::from_le_bytes([arena[r], arena[r + 1]]));
            r += 2;
            if len == 0 {
                if r + chunk.len() > end {
                    return false;
                }
                chunk.copy_from_slice(&arena[r..r + chunk.len()]);
                r += chunk.len();
            } else {
                if r + len > end || rp_lz4::decompress(&arena[r..r + len], chunk) != Ok(chunk.len())
                {
                    return false;
                }
                r += len;
            }
        }
        drop(arena);
        c.set(Entry::EMPTY);
        self.shrink_top();
        let (f, t, rr) = self.counts.get();
        self.counts.set((f, t + 1, rr));
        true
    }

    /// Every frozen picture of `owner` let go (it opens fresh, or is gone).
    pub fn drop_owner(&self, owner: u8) {
        if owner != 0 {
            self.drop_where(|e| e.owner == owner);
        }
    }

    fn drop_where(&self, f: impl Fn(&Entry) -> bool) {
        for c in &self.entries {
            let e = c.get();
            if e.owner != 0 && f(&e) {
                c.set(Entry::EMPTY);
            }
        }
        self.shrink_top();
    }

    /// The arena's end pulled back over freed blobs at its top (the
    /// common case: the last frozen is the first thawed).
    fn shrink_top(&self) {
        let top = self
            .live()
            .map(|e| (e.at + e.len) as usize)
            .max()
            .unwrap_or(0);
        self.top.set(top);
    }

    /// The oldest frozen picture's owner (what goes first when the store
    /// must give room: to the card, R788, or let go).
    #[must_use]
    pub fn oldest(&self) -> Option<u8> {
        self.live().min_by_key(|e| e.age).map(|e| e.owner)
    }
}
