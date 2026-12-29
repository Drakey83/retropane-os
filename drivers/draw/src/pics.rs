//! A store of pictures made at run time (option C of the Weather rule 0
//! redo, docs/design/weather-rule0.md): fixed slots carved once from one
//! block of RAM, and small handles to them.
//!
//! Borrowed: Windows' handles carry uniqueness bits, so a handle to a
//! freed object is refused rather than reaching the next one; Android's
//! renderer keys its GPU copy of a bitmap by the bitmap's generation, so a
//! changed bitmap is uploaded again. Ours: the slots' sizes are the
//! shell's picture sizes, known at build time, so the store never
//! fragments and needs no allocator; a slot's generation moves on at every
//! reuse, so a stale handle draws nothing (never another picture) and a
//! renderer's copy keyed by [`Pic::key`] is never shown stale; no
//! `unsafe` (the slots are `RefCell`s: the image writes a picture, a
//! renderer reads it, never both at once). The shell holds handles only
//! (ADR-0021 rule 1); the pixels stay in SDRAM, where the CPU composes
//! the pages (ADR-0022 rule 2); a renderer reaches them by handle, never
//! by address (ADR-0030 G3).

use core::cell::{Cell, RefCell};

use crate::Argb;

/// Slots a store holds at most: every condition at every size the shell
/// shows (22 x 4, the previews' whole set) and room over (the device's
/// store has 28; each slot costs 20 bytes here). The image's store asks
/// for 114 (`rp_today::PIC_CLASSES`, held under this by a build check);
/// the PC's previews pack all 88 condition pictures beside the app
/// programs' 80 slots, 170 in all, so they get room of their own: at 160
/// the last classes were left out in silence (Notes' ink layers past the
/// eighth, its miniatures, a program's map: 2026-11-23). The desktop's
/// icons (Classic, O3) brought the image's to 191: 200, 800 bytes more;
/// the ring's Pictures page's sixteen thumbnails (spb-pages.md SPB-7f) to
/// 207: 216, 320 bytes more (the previews' 241 of 248); Settings' ten App
/// background style tiles to 217: 224, 160 bytes more (the previews' 251
/// of 256). 232 on 2026-12-12: the black-glass Music page's record,
/// sleeve and tonearm layers and its 176-pixel cover (seven slots, R708;
/// the previews 264 for their 258). 235 the same day: its glass floor's
/// reflection, the record's two layers and the cover's (three, the
/// previews 267). 246 on 2026-12-13: the transport's pill (R755) and the
/// Music app's ten album covers (R756; the previews 278). 276 on
/// 2026-12-16: Albums' row, the Music card's four and the dock's (R813;
/// the previews 308). 286 the same day: the ten covers on the rows of
/// Spotify's lists (K12; the previews 318). A handle names its slot in 16 bits since: in 8, the
/// slots past 256 gave handles of no picture, in silence (the previews had
/// had them since 258). The previews 319 on 2026-12-24: Radio's tuned
/// card's cover (R1060), the image's count inside its 286; 320 the same
/// day: the dial's ten ticks (R1068). 302 on 2026-12-25: Songs' stars, a
/// picture a rating, the playing screen's two and the letters down its side
/// (R1103, R1104), and Videos' bar and its list's six small pictures
/// (R1111); the previews 336. 328 on 2026-12-26: the sides of the Games
/// card's twelve pictures and of its large one (R682); the previews 362.
/// 335 on 2026-12-28: the clouds' last pixels at the weather card's sides,
/// six (R1274); the previews 368.
pub const SLOTS: usize = if cfg!(target_os = "none") { 335 } else { 369 };

/// The owners of programs kept warm (R779 M5: 16 + the program's number,
/// clear of the shell's 0, a program's default 1 and the desktop's 2):
/// their pictures may be taken by another program when no slot is free.
pub const WARM_OWNERS: core::ops::Range<u8> = 16..32;

/// The desktop program's pictures.
pub const DESKTOP: u8 = 2;

/// The desktop's pictures that are only lent their slots
/// ([`Pics::alloc_lent`]): any program short of a slot takes one of these
/// first, before a program kept warm is asked, and nothing of it is kept.
pub const LENT: u8 = 3;

/// A picture in a [`Pics`] store: its slot, the slot's generation when it
/// was made, and its size. Plain data: copied freely, checked on use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pic {
    slot: u16,
    era: u16,
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
}

impl Pic {
    /// A key unique to this picture while the store lives (slot and
    /// generation): what a renderer's copies are kept by.
    #[must_use]
    pub const fn key(&self) -> u32 {
        (self.slot as u32) << 16 | self.era as u32
    }

    /// It as bytes ([`Self::of_record`] reads them back).
    #[must_use]
    pub const fn record(&self) -> [u8; 8] {
        let ([s, t], [a, b], [c, d], [e, f]) = (
            self.slot.to_le_bytes(),
            self.era.to_le_bytes(),
            self.w.to_le_bytes(),
            self.h.to_le_bytes(),
        );
        [s, t, a, b, c, d, e, f]
    }

    /// The picture [`Self::record`] wrote; any bytes are a handle, at
    /// worst of no picture (checked on use).
    #[must_use]
    pub const fn of_record([s, t, a, b, c, d, e, f]: [u8; 8]) -> Self {
        Self {
            slot: u16::from_le_bytes([s, t]),
            era: u16::from_le_bytes([a, b]),
            w: u16::from_le_bytes([c, d]),
            h: u16::from_le_bytes([e, f]),
        }
    }

    /// The `w` x `h` picture of `key` ([`Self::key`]), as
    /// [`Self::of_record`].
    #[must_use]
    pub const fn of_key(key: u32, w: u16, h: u16) -> Self {
        Self {
            slot: (key >> 16) as u16,
            era: key as u16,
            w,
            h,
        }
    }
}

/// A caller's one use of a picture's pixels, and what it gave.
///
/// Iterate: `&mut dyn FnMut` is the textbook way to build a closure once,
/// but its table holds each closure twice: as itself and as a `FnOnce` that
/// nothing calls and the linker must keep (3,180 bytes in Music, 1,608 in
/// Home). A table of our own has the one.
struct Job<F, R>(Option<F>, Option<R>);

/// [`Pics::write`]'s use, whatever its closure.
trait Fills {
    fn fill(&mut self, px: &mut [Argb]);
}

/// [`Pics::read`]'s.
trait Looks {
    fn look(&mut self, px: &[Argb]);
}

impl<F: FnOnce(&mut [Argb])> Fills for Job<F, ()> {
    fn fill(&mut self, px: &mut [Argb]) {
        if let Some(f) = self.0.take() {
            f(px);
        }
    }
}

impl<R, F: FnOnce(&[Argb]) -> R> Looks for Job<F, R> {
    fn look(&mut self, px: &[Argb]) {
        self.1 = self.0.take().map(|f| f(px));
    }
}

/// The store asked from another side (O5 P3,
/// docs/design/app-processes.md): an app behind its own rights holds a
/// [`Pics`] of no slots whose requests these make, each a system call the
/// shell answers for the app's own pictures alone.
#[derive(Clone, Copy)]
#[allow(clippy::type_complexity)] // each is one call, used here alone
pub struct Afar {
    /// [`Pics::alloc`], or [`Pics::alloc_exact`] (the last word).
    pub alloc: fn(u16, u16, bool) -> Option<Pic>,
    /// [`Pics::free`].
    pub free: fn(Pic),
    /// [`Pics::alloc_lent`].
    pub alloc_lent: fn(u16, u16, bool) -> Option<Pic>,
    /// [`Pics::lent`].
    pub lent: fn(Pic) -> bool,
    /// [`Pics::renew`].
    pub renew: fn(Pic) -> Option<Pic>,
    /// [`Pics::rows`].
    pub rows: fn(Pic, u16, u16),
    /// [`Pics::recipe`].
    pub recipe: fn(Pic, u32, u32),
    /// [`Pics::write`]: the picture's own pixels, for the closure's length.
    pub write: fn(Pic, &mut dyn FnMut(&mut [Argb])) -> bool,
    /// [`Pics::read`].
    pub read: fn(Pic, &mut dyn FnMut(&[Argb])) -> bool,
}

/// One slot: its pixels, the largest picture it takes, its generation and
/// whether a picture is in it.
struct Slot<'a> {
    px: RefCell<&'a mut [Argb]>,
    w: u16,
    h: u16,
    era: Cell<u16>,
    /// The highest generation this slot has issued: every new picture and
    /// every renewal counts up from it, never from `era`, so a frozen
    /// picture put back under its own generation (R779 M5c) shares its
    /// key with no other picture.
    top: Cell<u16>,
    /// Who asked for the picture in it ([`Pics::set_owner`]).
    owner: Cell<u8>,
    used: Cell<bool>,
    /// Read since it was made: its pixels are final (a renderer may hold a
    /// copy keyed by its handle).
    sealed: Cell<bool>,
    /// R898, R899: since which version the picture changed in which rows
    /// alone: (that version, the version it describes, the first and last
    /// row changed, whether the writer said its rows). Started at a
    /// renewal of a picture someone read (that version is what they
    /// hold), widened by each renewal and [`Pics::rows`] after; true only
    /// while the slot still holds the version it describes.
    delta: Cell<(u16, u16, u16, u16, bool)>,
    /// R898: how the picture of this generation was made, when its maker
    /// said ([`Pics::recipe`]): the generation, and the recipe's two words.
    recipe: Cell<(u16, u32, u32, u32)>,
}

/// The store: slots of the sizes asked for, from one block.
pub struct Pics<'a> {
    slots: [Option<Slot<'a>>; SLOTS],
    /// Whose the pictures asked for from now on are ([`Self::set_owner`]).
    owner: Cell<u8>,
    /// The first slot that is the app programs' ([`Self::wall`]);
    /// `u8::MAX`: no wall.
    programs_from: Cell<u8>,
    /// Owners that lost a picture to another's ([`Self::lost`]): bit `n`.
    lost: Cell<u32>,
    /// Where a warm program's picture goes when its slot is taken (R779
    /// M5c): kept compressed and put back by [`Self::thaw`].
    frozen: Cell<Option<&'a crate::frozen::Frozen<'a>>>,
    /// The user being thawed (0: none): its card copies keep their RAM.
    thawing: Cell<u8>,
    /// Where requests go when the store is another side's ([`Afar`]).
    afar: Cell<Option<Afar>>,
    /// Its own slots' allocator, in a store that has any ([`Self::none_in`]
    /// has none).
    ///
    /// Iterate: a build switch is the textbook way to leave code out of a
    /// program; an app's store never has a slot, so the pointer alone tells
    /// the linker, and the allocator, the freezer behind it and its
    /// compressor (6 KB) stay out of every app with one build of this file.
    own: Option<Own<'a>>,
    /// [`Self::spare`].
    spared: Cell<u32>,
    /// Pictures asked for that found no slot ([`Self::refused`]).
    refused: Cell<u16>,
}

/// [`Pics::alloc_in`].
type Own<'a> = fn(&Pics<'a>, u16, u16, bool) -> Option<Pic>;

/// Words in a page of the MMU's.
const PAGE_WORDS: usize = 1024;

impl<'a> Pics<'a> {
    /// Carves `block` into `classes` (the largest picture a slot of the
    /// class takes, width and height, and how many such slots); slots that don't
    /// fit in `block`, or past [`SLOTS`], are left out ([`Self::slots`]
    /// says how many were made).
    #[must_use]
    pub fn new(block: &'a mut [Argb], classes: &[(u16, u16, u8)]) -> Self {
        let mut p = Self {
            slots: [const { None }; SLOTS],
            owner: Cell::new(0),
            programs_from: Cell::new(u8::MAX),
            lost: Cell::new(0),
            frozen: Cell::new(None),
            thawing: Cell::new(0),
            afar: Cell::new(None),
            own: Some(Self::alloc_in),
            spared: Cell::new(0),
            refused: Cell::new(0),
        };
        p.carve(block, classes, usize::MAX);
        p
    }

    /// A store of no slots made in `slot`, for one that asks another side
    /// ([`Self::ask`]).
    pub fn none_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Pics { slots: @each None, owner: Cell::new(0), programs_from: Cell::new(u8::MAX), lost: Cell::new(0), frozen: Cell::new(None), thawing: Cell::new(0), afar: Cell::new(None), own: None, spared: Cell::new(0), refused: Cell::new(0) })
    }

    /// [`Pics::new`] made straight into `slot` (the image's, in `.bss`): at
    /// [`SLOTS`] slots the store is about 3.2 KB (160 since 2026-11-14: the
    /// app programs' avatars and marks), and made on the stack and moved
    /// it took a 4,640-byte frame (`cargo xtask stacks`, P6).
    pub fn new_in<'s>(
        slot: &'s mut core::mem::MaybeUninit<Self>,
        block: &'a mut [Argb],
        classes: &[(u16, u16, u8)],
    ) -> &'s mut Self {
        let p = Self::none_in(slot);
        p.own = Some(Self::alloc_in);
        p.carve(block, classes, usize::MAX);
        p
    }

    /// As [`Self::new_in`], the slots of the classes from the
    /// `paged`th on each on pages of their own (`block` starting on one),
    /// so the MMU can open one picture and nothing beside it; `block` of
    /// [`Self::words_paged`].
    pub fn new_paged_in<'s>(
        slot: &'s mut core::mem::MaybeUninit<Self>,
        block: &'a mut [Argb],
        classes: &[(u16, u16, u8)],
        paged: usize,
    ) -> &'s mut Self {
        let p = Self::new_in(slot, &mut [], &[]);
        p.carve(block, classes, paged);
        p
    }

    fn carve(&mut self, block: &'a mut [Argb], classes: &[(u16, u16, u8)], paged: usize) {
        let mut rest = block;
        let mut n = 0;
        for (k, &(w, h, count)) in classes.iter().enumerate() {
            let words = usize::from(w) * usize::from(h);
            let take = if k < paged {
                words
            } else {
                words.next_multiple_of(PAGE_WORDS)
            };
            if k == paged {
                // (the shell's classes end inside a page)
                let used = Self::words(&classes[..k]);
                let skip = used.next_multiple_of(PAGE_WORDS) - used;
                rest = core::mem::take(&mut rest)
                    .get_mut(skip..)
                    .unwrap_or(&mut []);
            }
            for _ in 0..count {
                if n == SLOTS || rest.len() < take {
                    break;
                }
                let (mine, more) = core::mem::take(&mut rest).split_at_mut(take);
                let mine = &mut mine[..words];
                rest = more;
                self.slots[n] = Some(Slot {
                    px: RefCell::new(mine),
                    w,
                    h,
                    era: Cell::new(0),
                    top: Cell::new(0),
                    owner: Cell::new(0),
                    used: Cell::new(false),
                    sealed: Cell::new(false),
                    delta: Cell::new((0, 0, 0, 0, false)),
                    recipe: Cell::new((0, 0, 0, 0)),
                });
                n += 1;
            }
        }
    }

    /// Words a store of `classes` needs.
    #[must_use]
    pub const fn words(classes: &[(u16, u16, u8)]) -> usize {
        let mut i = 0;
        let mut n = 0;
        while i < classes.len() {
            let (w, h, count) = classes[i];
            n += w as usize * h as usize * count as usize;
            i += 1;
        }
        n
    }

    /// Words a store of `classes` needs, those from the `paged`th on each
    /// picture on its own pages ([`Self::new_paged_in`]).
    #[must_use]
    pub const fn words_paged(classes: &[(u16, u16, u8)], paged: usize) -> usize {
        let mut i = 0;
        let mut n = 0;
        while i < classes.len() {
            let (w, h, count) = classes[i];
            let words = w as usize * h as usize;
            if i == paged {
                n = usize::next_multiple_of(n, PAGE_WORDS);
            }
            n += count as usize
                * if i < paged {
                    words
                } else {
                    words.next_multiple_of(PAGE_WORDS)
                };
            i += 1;
        }
        n
    }

    /// Makes every request `to`'s from now on: this store holds nothing
    /// itself.
    pub fn ask(&self, to: Afar) {
        self.afar.set(Some(to));
    }

    /// Where `pic`'s pixels lie, for the side that asked for it to be opened
    /// to ([`Afar::write`], else [`Afar::read`]): the picture must be the
    /// current the ([`Self::set_owner`]), and, to be written, never yet
    /// read. Reading seals it, as [`Self::read`] does.
    pub fn place(&self, pic: Pic, write: bool) -> Option<core::ops::Range<usize>> {
        let s = self.mine(pic)?;
        let n = usize::from(pic.w) * usize::from(pic.h);
        if write && s.sealed.get() {
            return None;
        }
        let at = {
            let px = s.px.try_borrow().ok()?;
            let r = px.get(..n)?.as_ptr_range();
            r.start.addr()..r.end.addr()
        };
        if !write {
            s.sealed.set(true);
        }
        Some(at)
    }

    /// `pic` is the current owner's own.
    #[must_use]
    pub fn is_mine(&self, pic: Pic) -> bool {
        self.mine(pic).is_some()
    }

    fn mine(&self, pic: Pic) -> Option<&Slot<'a>> {
        let me = self.owner.get();
        self.live(pic).filter(|s| {
            let o = s.owner.get();
            o == me || (me, o) == (DESKTOP, LENT)
        })
    }

    /// Slots made.
    #[must_use]
    pub fn slots(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    /// Slots in use.
    #[must_use]
    pub fn used(&self) -> usize {
        self.slots.iter().flatten().filter(|s| s.used.get()).count()
    }

    /// Every picture in the store (the PC's checks, which draw page after
    /// page from one store and give back what each left).
    #[cfg(not(target_os = "none"))]
    pub fn held(&self) -> impl Iterator<Item = Pic> + '_ {
        let all = self.slots.iter().enumerate();
        all.filter_map(|(k, s)| {
            let s = s.as_ref().filter(|s| s.used.get())?;
            Some(Pic {
                slot: k as u16,
                era: s.era.get(),
                w: s.w,
                h: s.h,
            })
        })
    }

    /// Room for a `w` x `h` picture: the free slot with the least room
    /// that takes it; `None` when every such slot is in use. Its pixels are
    /// cleared (see-through) until written.
    pub fn alloc(&self, w: u16, h: u16) -> Option<Pic> {
        self.counted(self.asked(w, h, false))
    }

    fn counted(&self, p: Option<Pic>) -> Option<Pic> {
        if p.is_none() {
            self.refused.set(self.refused.get().wrapping_add(1));
        }
        p
    }

    /// How many pictures of its own this program was refused, wrapping: one
    /// that keeps pictures no page shows gives them back when it moves.
    #[must_use]
    pub fn refused(&self) -> u16 {
        self.refused.get()
    }

    /// Room for a `w` x `h` picture of the desktop's that is only lent it:
    /// the first any program short of a slot takes, its pixels dropped (a
    /// picture quick to paint again, which so needs no room of its own).
    /// None free: with `warm`, one of a program kept warm, frozen first, but
    /// never one that is spared ([`Self::spare`]). [`Self::lent`] says whether it is
    /// still there. Only the desktop's ([`Self::lends`]): any other program is
    /// refused here as the OS refuses it (the tests' store lent to all, and
    /// System's gauges, refused on the X51v every time, passed them).
    pub fn alloc_lent(&self, w: u16, h: u16, warm: bool) -> Option<Pic> {
        if let Some(a) = self.afar.get() {
            return (a.alloc_lent)(w, h, warm);
        }
        if !self.lends() {
            return None;
        }
        let me = self.owner.replace(LENT);
        let spared = self.spared.get();
        if !warm {
            self.spared.set(u32::MAX);
        }
        // (through the pointer: an app's store never has the allocator)
        let p = self.asked(w, h, false);
        self.spared.set(spared);
        self.owner.set(me);
        p
    }

    /// Whether the current owner may ask for lent pictures: the desktop.
    #[must_use]
    pub fn lends(&self) -> bool {
        self.owner.get() == DESKTOP
    }

    /// Whether the lent `pic` is still there.
    #[must_use]
    pub fn lent(&self, pic: Pic) -> bool {
        if let Some(a) = self.afar.get() {
            return (a.lent)(pic);
        }
        self.live(pic).is_some_and(|s| s.owner.get() == LENT)
    }

    /// How many pictures `owner` has.
    #[must_use]
    pub fn owned(&self, owner: u8) -> usize {
        let its = |s: &&Slot<'_>| s.used.get() && s.owner.get() == owner;
        self.slots.iter().flatten().filter(its).count()
    }

    /// The owners kept warm (a bit each) whose pictures the desktop's lent
    /// ones never take: opening them again must not be slower for a dial.
    pub fn spare(&self, owners: u32) {
        self.spared.set(owners);
    }

    /// Room for a `w` x `h` picture in a slot of exactly that size only
    /// (a picture holding a slot made for it: never one a larger class
    /// keeps for others); `None` without one free.
    pub fn alloc_exact(&self, w: u16, h: u16) -> Option<Pic> {
        self.counted(self.asked(w, h, true))
    }

    fn asked(&self, w: u16, h: u16, exact: bool) -> Option<Pic> {
        match (self.afar.get(), self.own) {
            (Some(a), _) => (a.alloc)(w, h, exact),
            (None, Some(own)) => own(self, w, h, exact),
            (None, None) => None,
        }
    }

    fn alloc_in(&self, w: u16, h: u16, exact: bool) -> Option<Pic> {
        let me = self.owner.get();
        let fits = |k: usize, s: &Slot<'_>| {
            // Each side of the wall takes only its own slots.
            let wall = usize::from(self.programs_from.get());
            (wall == usize::from(u8::MAX) || (me == 0) == (k < wall))
                && s.w >= w
                && s.h >= h
                && (!exact || (s.w, s.h) == (w, h))
        };
        let slots = || {
            self.slots
                .iter()
                .enumerate()
                .filter_map(|(k, s)| Some((k, s.as_ref()?)))
        };
        let free = slots()
            .filter(|&(k, s)| !s.used.get() && fits(k, s))
            .min_by_key(|(_, s)| u32::from(s.w) * u32::from(s.h));
        // None free: a program kept warm gives one up (R779 M5), never the
        // shell's, the open program's or one outside the warm range. Its
        // picture is frozen first (M5c: put back when it opens again);
        // only when that can't be kept is its owner marked as having lost
        // it (it then opens fresh, not warm).
        let (k, s) = match free {
            Some(f) => f,
            None if me != 0 => {
                let held = |take: &dyn Fn(u8) -> bool| {
                    slots()
                        .filter(|&(k, s)| {
                            let o = s.owner.get();
                            s.used.get() && o != me && take(o) && fits(k, s)
                        })
                        .min_by_key(|(_, s)| u32::from(s.w) * u32::from(s.h))
                };
                // (the desktop's own next picture never takes its last)
                let lent = held(&|o| o == LENT && me != DESKTOP);
                if let Some((k, s)) = lent {
                    s.used.set(false);
                    (k, s)
                } else {
                    let spared = if me == LENT { self.spared.get() } else { 0 };
                    let (k, s) = held(&|o| WARM_OWNERS.contains(&o) && spared & 1 << o == 0)?;
                    self.freeze_out(k, s);
                    (k, s)
                }
            }
            None => return None,
        };
        s.used.set(true);
        s.sealed.set(false);
        s.owner.set(self.owner.get());
        let era = s.top.get().wrapping_add(1);
        s.top.set(era);
        s.era.set(era);
        s.px.try_borrow_mut().ok()?.fill(0);
        Some(Pic {
            slot: k as u16,
            era,
            w,
            h,
        })
    }

    /// The slot behind `pic` while `pic` is its current picture. R906
    /// (2026-12-19: Notes' sketching on the X51v): `pic` renewed since
    /// (Notes' ink, written by its own process while the shell's frame
    /// named the version before): the slot's newest version, if that one
    /// was made by [`Self::renew`] from this picture's line (a slot freed
    /// and given to another picture is never this: its version wasn't
    /// renewed). Run today-0181 drew the ink layer as nothing, "Stale",
    /// frame after frame while the pen moved; ink only grows, so the
    /// newest is the one to show.
    #[must_use]
    pub fn newest(&self, pic: Pic) -> Option<Pic> {
        let s = self.slots.get(usize::from(pic.slot))?.as_ref()?;
        let era = s.era.get();
        (s.used.get()
            && era != pic.era
            && s.delta.get().1 == era
            && era.wrapping_sub(pic.era) < 0x8000)
            .then_some(Pic { era, ..pic })
    }

    fn live(&self, pic: Pic) -> Option<&Slot<'a>> {
        let s = self.slots.get(usize::from(pic.slot))?.as_ref()?;
        (s.used.get() && s.era.get() == pic.era).then_some(s)
    }

    /// Writes `pic`'s pixels (`w * h`, rows `w` apart) with `f`; false for
    /// a stale handle, while the pixels are being read, or once they have
    /// been read (a renderer may keep a copy by the handle: a changed
    /// picture is a new one, `free` then `alloc`).
    pub fn write(&self, pic: Pic, f: impl FnOnce(&mut [Argb])) -> bool {
        // (os-slim R1040: the caller's closure behind one `dyn` for both
        // kinds of store, so it is built once, not once for each: every
        // closure was two copies in every program, a few KB in Music)
        self.write_dyn(pic, &mut Job(Some(f), None))
    }

    #[inline(never)]
    fn write_dyn(&self, pic: Pic, f: &mut dyn Fills) -> bool {
        if let Some(a) = self.afar.get() {
            return (a.write)(pic, &mut |px| f.fill(px));
        }
        let Some(s) = self.live(pic) else {
            return false;
        };
        if s.sealed.get() {
            return false;
        }
        let Ok(mut px) = s.px.try_borrow_mut() else {
            return false;
        };
        let n = usize::from(pic.w) * usize::from(pic.h);
        match px.get_mut(..n) {
            Some(p) => {
                f.fill(p);
                true
            }
            None => false,
        }
    }

    /// Reads `pic`'s pixels (`w * h`, rows `w` apart) with `f`; `None` for
    /// a stale handle or while they are being written.
    pub fn read<R>(&self, pic: Pic, f: impl FnOnce(&[Argb]) -> R) -> Option<R> {
        let mut job = Job(Some(f), None);
        let ok = self.read_dyn(pic, &mut job);
        job.1.filter(|_| ok)
    }

    #[inline(never)]
    fn read_dyn(&self, pic: Pic, f: &mut dyn Looks) -> bool {
        if let Some(a) = self.afar.get() {
            return (a.read)(pic, &mut |px| f.look(px));
        }
        let Some(s) = self.live(pic) else {
            return false;
        };
        let Ok(px) = s.px.try_borrow() else {
            return false;
        };
        s.sealed.set(true);
        let n = usize::from(pic.w) * usize::from(pic.h);
        match px.get(..n) {
            Some(p) => {
                f.look(p);
                true
            }
            None => false,
        }
    }

    /// Gives `pic`'s slot back: the handle (and every copy of it) is stale
    /// from now on. A stale handle does nothing.
    pub fn free(&self, pic: Pic) {
        if let Some(a) = self.afar.get() {
            return (a.free)(pic);
        }
        if let Some(s) = self.live(pic) {
            s.used.set(false);
            retire(s);
        }
    }

    /// Walls the store in two: the slots of the first `shell_classes`
    /// classes (as given to [`Self::new`]) are the shell's own, the rest
    /// the app programs' ([`Self::set_owner`]), and neither takes the
    /// other's. Without it a request takes the least free slot that fits
    /// whoever's it is: the shell's icons overflowed into an app's slots
    /// and an app's ring took a weather picture's (2026-11-14), and a
    /// model with more icon slots than the X51v never ran out where it
    /// does.
    pub fn wall(&self, shell_classes: &[(u16, u16, u8)]) {
        let n: usize = shell_classes.iter().map(|c| usize::from(c.2)).sum();
        self.programs_from
            .set(n.min(self.slots()).min(usize::from(u8::MAX) - 1) as u8);
    }

    /// K10's device proof (a test image only): of the programs' slots,
    /// all but one in `keep` held by no program, so a few warm programs
    /// fill the rest, freeze, and the frozen store spills to the card.
    /// How many were held.
    pub fn hold_programs(&self, keep: usize) -> usize {
        let from = usize::from(self.programs_from.get());
        let mut held = 0;
        for (k, s) in self.slots.iter().enumerate().skip(from) {
            if let Some(s) = s
                && !s.used.get()
                && (k - from) % keep.max(1) != 0
            {
                s.used.set(true);
                s.owner.set(u8::MAX);
                held += 1;
            }
        }
        held
    }

    /// Pictures asked for from now on belong to `owner` (0: the shell's
    /// own): the shell names an app program while it is open, so what the
    /// program asked for can be given back when it closes
    /// ([`Self::free_owned`]).
    pub fn set_owner(&self, owner: u8) {
        self.owner.set(owner);
    }

    /// Gives back every picture `owner` asked for (an app program closed:
    /// 2026-11-14, programs kept their pictures' slots after closing, and
    /// the second Calendar found no slot for its ring).
    pub fn free_owned(&self, owner: u8) {
        for s in self.slots.iter().flatten() {
            if s.used.get() && s.owner.get() == owner {
                s.used.set(false);
                retire(s);
            }
        }
        self.lost
            .set(self.lost.get() & !1u32.checked_shl(u32::from(owner)).unwrap_or(0));
        if let Some(z) = self.frozen.get() {
            z.drop_owner(owner);
        }
    }

    /// Whether `owner` (a program kept warm) lost a picture to another
    /// program since its pictures were last given back: it can't carry on
    /// where it was (a handle of its draws nothing now).
    #[must_use]
    pub fn lost(&self, owner: u8) -> bool {
        self.lost.get() & 1u32.checked_shl(u32::from(owner)).unwrap_or(0) != 0
    }

    /// `pic` as a new picture with the same pixels, to be changed again:
    /// a picture once read is final (a renderer may keep a copy by its
    /// handle), so a picture that grows (ink as it is written) is renewed
    /// before each change, in place, nothing copied. The old handle is
    /// stale; `None` for a stale handle.
    pub fn renew(&self, pic: Pic) -> Option<Pic> {
        if let Some(a) = self.afar.get() {
            return (a.renew)(pic);
        }
        let s = self.live(pic)?;
        let now = s.era.get();
        let (b, of, y0, y1, told) = s.delta.get();
        // read since: what the reader holds is the version changes count
        // from; else the last change's rows carry on, if they were said
        let (b, y0, y1) = if s.sealed.get() {
            (now, u16::MAX, 0)
        } else if b != 0 && of == now && told {
            (b, y0, y1)
        } else {
            (0, 0, 0)
        };
        let era = s.top.get().wrapping_add(1);
        s.top.set(era);
        s.era.set(era);
        s.sealed.set(false);
        s.delta.set((b, era, y0, y1, false));
        Some(Pic { era, ..pic })
    }

    /// R898, R899: the writer of `pic`, just renewed, says it changed rows
    /// `y0` to `y1` alone (`y0 > y1`: none); readers holding the version
    /// it was renewed from then copy those rows only ([`Self::delta`]).
    pub fn rows(&self, pic: Pic, y0: u16, y1: u16) {
        if let Some(a) = self.afar.get() {
            return (a.rows)(pic, y0, y1);
        }
        if let Some(s) = self.live(pic) {
            let (b, of, a0, a1, told) = s.delta.get();
            if b != 0 && of == pic.era && !told {
                s.delta.set((b, of, a0.min(y0), a1.max(y1), true));
            }
        }
    }

    /// R898: how `pic` was made, as its maker's own words `a`, `b` and
    /// `c` (`a`'s low bits the kind: a sleeve's [`crate::sleeve::recipe`],
    /// a map's 2), for a recording to send in its place; it holds for
    /// this generation only. An app program's `c` is 0 (its call carries
    /// two words).
    pub fn recipe(&self, pic: Pic, a: u32, b: u32, c: u32) {
        if let Some(f) = self.afar.get() {
            return (f.recipe)(pic, a, b);
        }
        if let Some(s) = self.live(pic) {
            s.recipe.set((pic.era, a, b, c));
        }
    }

    /// [`Self::recipe`] of `pic`, if its maker gave one for it.
    #[must_use]
    pub fn recipe_of(&self, pic: Pic) -> Option<(u32, u32, u32)> {
        let s = self.live(pic)?;
        let (era, a, b, c) = s.recipe.get();
        (era == pic.era && a != 0).then_some((a, b, c))
    }

    /// R898, R899: `pic` against an earlier version of its slot: that
    /// version's generation and the first and last row changed since
    /// (first past last: none); `None` when not known (read it whole).
    #[must_use]
    pub fn delta(&self, pic: Pic) -> Option<(u16, u16, u16)> {
        let s = self.live(pic)?;
        let (b, of, y0, y1, told) = s.delta.get();
        (b != 0 && of == pic.era && told).then_some((b, y0, y1))
    }

    /// Zeroes the pixels of every free slot, and the frozen store's free
    /// room: before a game, so Game Mode, which frees a zero page and
    /// keeps every other, gives that memory to the game (kit os-0031: the
    /// pictures left in free slots were kept whole, and Half-Life ran out
    /// loading a map). A free slot's pixels are never read again before
    /// they are written, so this changes nothing drawn.
    pub fn blank_free(&self) {
        for s in self.slots.iter().flatten() {
            if !s.used.get() {
                s.px.borrow_mut().fill(0);
            }
        }
        if let Some(z) = self.frozen.get() {
            z.blank_free();
        }
    }

    /// Gives every slot back: every handle so far is stale.
    pub fn clear(&self) {
        for s in self.slots.iter().flatten() {
            if s.used.get() {
                s.used.set(false);
                retire(s);
            }
        }
        if let Some(z) = self.frozen.get() {
            for o in WARM_OWNERS {
                z.drop_owner(o);
            }
        }
    }

    /// Where a warm program's pictures are frozen when another program
    /// needs their slots (R779 M5c); without one they are lost, as before.
    pub fn set_frozen(&self, z: &'a crate::frozen::Frozen<'a>) {
        self.frozen.set(Some(z));
    }

    /// The frozen store, if one is set ([`Self::set_frozen`]).
    #[must_use]
    pub fn frozen(&self) -> Option<&'a crate::frozen::Frozen<'a>> {
        self.frozen.get()
    }

    fn mark_lost(&self, owner: u8) {
        self.lost
            .set(self.lost.get() | 1u32.checked_shl(u32::from(owner)).unwrap_or(0));
    }

    /// Slot `k`'s picture, a warm program's, frozen before the slot is
    /// taken (its owner marked lost when it can't be kept).
    fn freeze_out(&self, k: usize, s: &Slot<'a>) {
        let owner = s.owner.get();
        let kept = self.frozen.get().is_some_and(|z| {
            s.px.try_borrow().is_ok_and(|px| {
                // no room: a picture already copied to the card gives up
                // its RAM first (R788: free, nothing lost); then the
                // program frozen longest ago gives way (its pictures
                // dropped, it opens fresh), the most recent kept
                loop {
                    if z.put(owner, k as u16, s.era.get(), s.sealed.get(), &px) {
                        return true;
                    }
                    if z.release_one(self.thawing.get()) {
                        continue;
                    }
                    match z.oldest() {
                        Some(o) if o != owner => {
                            self.give_up(o);
                        }
                        _ => return false,
                    }
                }
            })
        });
        if !kept {
            self.mark_lost(owner);
        }
        s.used.set(false);
    }

    /// `owner`'s frozen pictures put back, each in its own slot under its
    /// own handle (R779 M5c), a warm program holding one of those slots
    /// now having its picture frozen in turn: true when all are back (it
    /// carries on warm), false when it lost one (it opens fresh: its
    /// pictures are then given back by [`Self::free_owned`]).
    pub fn thaw(&self, owner: u8) -> bool {
        let Some(z) = self.frozen.get() else {
            return !self.lost(owner);
        };
        // a picture kept only on the card and lost there (R788): fresh
        if z.take_gone(owner) {
            self.mark_lost(owner);
        }
        if self.lost(owner) {
            return false;
        }
        self.thawing.set(owner);
        let back = self.thaw_in(z, owner);
        self.thawing.set(0);
        back
    }

    fn thaw_in(&self, z: &crate::frozen::Frozen<'a>, owner: u8) -> bool {
        // one at a time, in place (a copy of the list would be 10 KB of
        // the shell's stack): each pass puts one back or gives up
        while let Some((i, k, era, sealed, words)) = z.of(owner).next() {
            let Some(s) = self.slots.get(usize::from(k)).and_then(Option::as_ref) else {
                return self.give_up(owner);
            };
            if s.used.get() {
                let o = s.owner.get();
                if o == LENT {
                    s.used.set(false);
                } else if o == owner || !WARM_OWNERS.contains(&o) || o == self.owner.get() {
                    return self.give_up(owner);
                } else {
                    self.freeze_out(usize::from(k), s);
                }
            }
            let back =
                s.px.try_borrow_mut()
                    .is_ok_and(|mut px| px.len() == words && z.take(i, &mut px));
            if !back {
                return self.give_up(owner);
            }
            s.used.set(true);
            s.owner.set(owner);
            s.era.set(era);
            s.sealed.set(sealed);
        }
        true
    }

    fn give_up(&self, owner: u8) -> bool {
        self.mark_lost(owner);
        if let Some(z) = self.frozen.get() {
            z.drop_owner(owner);
        }
        false
    }

    /// Whether `pic` is still a picture in the store.
    ///
    /// In a program's own process (the store asks the OS, [`Self::ask`]) it
    /// holds no slots to look in: a handle it was given stays its own while
    /// it runs, and a picture the OS takes back reopens the program fresh
    /// (R779 M5c), so it is live. R1038 (2026-12-24; today-0248: Music's
    /// draws 23 ms a frame): read in the empty table it said no every
    /// frame, and Music let go of the dial's three layers and painted them
    /// again each frame.
    #[must_use]
    pub fn is_live(&self, pic: Pic) -> bool {
        self.afar.get().is_some() || self.live(pic).is_some()
    }

    /// Why `pic` can't be read now: its slot freed or reused, or being
    /// written.
    #[must_use]
    pub fn why_not(&self, pic: Pic) -> Miss {
        match self.live(pic) {
            None => Miss::Stale,
            Some(s) if s.px.try_borrow().is_err() => Miss::Busy,
            Some(_) => Miss::Other,
        }
    }
}

/// Why a renderer drew nothing for a `Cmd::Pic` (run of 2026-11-02, R181:
/// a forecast card without its icon, and nothing in the log; no silent
/// errors).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Miss {
    /// The handle's slot was freed or reused (an old handle).
    Stale,
    /// The slot was being written.
    Busy,
    /// No store given to the renderer.
    NoStore,
    /// Larger than the renderer's cache for pictures.
    TooBig,
    /// Read, but not placed (the renderer's own reason).
    Other,
}

/// A renderer's pictures not drawn: how many, and the last (which and
/// why), for the run log.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Misses {
    /// Pictures not drawn.
    pub n: u32,
    /// The last one and why.
    pub last: Option<(Pic, Miss)>,
}

impl Misses {
    /// Counts `pic` not drawn for `why`.
    pub fn note(&mut self, pic: Pic, why: Miss) {
        self.n = self.n.saturating_add(1);
        self.last = Some((pic, why));
    }
}

/// `s`'s handles made stale: its generation moved past every one it has
/// issued (never back to one a frozen picture keeps, R779 M5c).
fn retire(s: &Slot<'_>) {
    let era = s.top.get().wrapping_add(1);
    s.top.set(era);
    s.era.set(era);
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLASSES: [(u16, u16, u8); 2] = [(4, 4, 2), (8, 8, 1)];

    /// R898, R899: a renewal says its changed rows against the version a
    /// reader holds; renewals before the next read add up; one whose rows
    /// were never said ends what is known; a stale handle says nothing.
    #[test]
    fn a_renewal_says_its_changed_rows_against_the_version_read() {
        let pics = store();
        let p = pics.alloc(8, 8).unwrap();
        assert_eq!(pics.delta(p), None, "a new picture: read it whole");
        pics.read(p, |_| ()).unwrap();
        let q = pics.renew(p).unwrap();
        assert_eq!(pics.delta(q), None, "its rows not said yet");
        pics.rows(q, 2, 3);
        assert_eq!(pics.delta(q), Some((p.era, 2, 3)));
        let r = pics.renew(q).unwrap();
        pics.rows(r, 6, 6);
        assert_eq!(pics.delta(r), Some((p.era, 2, 6)), "added up");
        let s = pics.renew(r).unwrap();
        let t = pics.renew(s).unwrap();
        pics.rows(t, 1, 1);
        assert_eq!(pics.delta(t), None, "a change whose rows weren't said");
        pics.read(t, |_| ()).unwrap();
        let u = pics.renew(t).unwrap();
        pics.rows(u, 4, 5);
        assert_eq!(pics.delta(u), Some((t.era, 4, 5)), "from the version read");
        assert_eq!(pics.delta(t), None, "a stale handle");
        // nothing changed: first past last
        let v = {
            pics.read(u, |_| ()).unwrap();
            pics.renew(u).unwrap()
        };
        pics.rows(v, u16::MAX, 0);
        assert_eq!(pics.delta(v), Some((u.era, u16::MAX, 0)));
    }

    fn store() -> Pics<'static> {
        Pics::new(
            Box::leak(vec![0; Pics::words(&CLASSES)].into_boxed_slice()),
            &CLASSES,
        )
    }

    /// O5: each program's picture starts on a page of its own and shares it
    /// with none, the shell's before them packed as ever; a program finds
    /// its own pictures' pixels and no one else's.
    #[test]
    fn a_program_s_pictures_lie_on_their_own_pages() {
        const CLASSES: [(u16, u16, u8); 3] = [(5, 5, 3), (24, 24, 4), (64, 64, 2)];
        let words = Pics::words_paged(&CLASSES, 1);
        assert_eq!(words, 1024 + 4 * 1024 + 2 * 4096);
        // a block on a page
        let block = Box::leak(vec![0u32; words + 1024].into_boxed_slice());
        let skip = block.as_ptr().addr().next_multiple_of(4096) - block.as_ptr().addr();
        let block = &mut block[skip / 4..][..words];
        let end = block.as_ptr_range().end.addr();
        let s = Pics::new_paged_in(Box::leak(Box::new_uninit()), block, &CLASSES, 1);
        assert_eq!(s.slots(), 9);
        s.wall(&CLASSES[..1]);
        let shells = s.alloc(5, 5).expect("the shell's");
        s.set_owner(3);
        let all: Vec<Pic> = (0..6)
            .map(|k| s.alloc(if k < 4 { 24 } else { 64 }, 24).expect("a slot"))
            .collect();
        let mut pages: Vec<usize> = Vec::new();
        for p in &all {
            let r = s.place(*p, true).expect("its own, to write");
            assert_eq!(r.start % 4096, 0);
            assert!(r.end <= end);
            pages.extend((r.start / 4096)..r.end.div_ceil(4096));
        }
        let n = pages.len();
        pages.sort_unstable();
        pages.dedup();
        assert_eq!(pages.len(), n, "no page is two pictures'");
        assert!(s.place(shells, false).is_none(), "the shell's");
        // read once, never written again
        assert!(s.place(all[0], false).is_some());
        assert!(s.place(all[0], true).is_none());
        s.set_owner(4);
        assert!(!s.is_mine(all[1]) && s.place(all[1], false).is_none());
    }

    #[test]
    fn a_handle_s_bytes_read_back() {
        let s = store();
        let p = s.alloc(4, 4).expect("one");
        assert!(Pic::of_record(p.record()) == p);
        assert!(Pic::of_key(p.key(), 4, 4) == p);
        for b in 0..=u8::MAX {
            let _ = s.is_live(Pic::of_record([b; 8]));
        }
    }

    /// R779 M5: a full store takes a warm program's picture for the one
    /// open, never the shell's; the warm one is marked until its pictures
    /// are given back.
    #[test]
    fn a_full_store_takes_a_warm_program_s_picture_and_says_so() {
        let s = store();
        // the shell's 8 px picture, then warm program 3's two 4 px ones
        let shells = s.alloc(8, 8).expect("the shell's");
        s.set_owner(16 + 3);
        let a = s.alloc(4, 4).expect("warm's first");
        let b = s.alloc(4, 4).expect("warm's second");
        assert!(!s.lost(16 + 3));
        // program 5 open: no slot free, one of 3's taken
        s.set_owner(16 + 5);
        let c = s.alloc(4, 4).expect("taken from the warm program");
        assert!(s.lost(16 + 3), "the warm program knows");
        assert!(!s.lost(16 + 5));
        assert!(s.is_live(shells), "never the shell's");
        assert!(
            !s.is_live(a) || !s.is_live(b),
            "one of its handles is stale"
        );
        assert!(s.is_live(c));
        // the open program never takes its own, nor the shell's
        assert!(s.alloc(8, 8).is_none());
        // given back, the mark goes with them
        s.free_owned(16 + 3);
        assert!(!s.lost(16 + 3));
        // the shell's side never takes a program's
        s.set_owner(0);
        assert!(s.alloc(4, 4).is_some(), "a slot the warm one gave back");
    }

    #[test]
    fn a_picture_goes_in_the_smallest_slot_that_takes_it() {
        let s = store();
        assert_eq!(s.slots(), 3);
        let big = s.alloc(6, 8).expect("the 8 px slot");
        assert!(s.alloc(5, 5).is_none(), "the only slot over 4 px is taken");
        let a = s.alloc(4, 3).expect("a 4 px slot");
        let b = s.alloc(2, 2).expect("the other");
        assert!(s.alloc(1, 1).is_none());
        assert_eq!(s.used(), 3);
        assert_ne!(a.key(), b.key());
        assert_ne!(a.key(), big.key());
    }

    #[test]
    fn written_pixels_read_back_and_a_freed_handle_is_dead() {
        let s = store();
        let p = s.alloc(3, 2).unwrap();
        assert!(s.write(p, |px| px.copy_from_slice(&[1, 2, 3, 4, 5, 6])));
        assert_eq!(s.read(p, |px| px[4]), Some(5));
        assert!(
            !s.write(p, |px| px[4] = 9),
            "read once, its pixels are final"
        );
        assert_eq!(s.read(p, |px| px[4]), Some(5));
        s.free(p);
        assert!(!s.is_live(p));
        assert_eq!(s.read(p, |px| px[0]), None, "a stale handle reads nothing");
        assert!(!s.write(p, |px| px[0] = 9), "and writes nothing");
        // The slot again: a new generation, so a new key, and the old
        // handle stays dead though the slot is in use.
        let q = s.alloc(3, 2).unwrap();
        assert_ne!(q.key(), p.key());
        assert_eq!(q.key() >> 16, p.key() >> 16, "the same slot");
        assert!(!s.is_live(p));
        assert_eq!(s.read(q, |px| px[4]), Some(0), "cleared for the new one");
        let r = s.alloc(1, 1).unwrap();
        assert!(s.write(r, |px| px[0] = 3), "a new picture is open again");
        s.free(p);
        assert!(s.is_live(q), "freeing a stale handle leaves the new one");
    }

    /// R1038: a program's store asks the OS and holds no slots: a handle
    /// the OS gave it stays live (today-0248: said dead every frame, Music
    /// painted its dial's layers again each frame).
    #[test]
    fn a_store_that_asks_the_os_keeps_its_handles_live() {
        let s = store();
        let p = s.alloc(3, 2).unwrap();
        s.ask(Afar {
            alloc: |_, _, _| None,
            free: |_| {},
            alloc_lent: |_, _, _| None,
            lent: |_| false,
            renew: |_| None,
            rows: |_, _, _| {},
            recipe: |_, _, _| {},
            write: |_, _| false,
            read: |_, _| false,
        });
        assert!(s.is_live(Pic { slot: 200, ..p }), "a handle the OS holds");
    }

    /// The desktop's lent pictures: the first another program takes, before
    /// a warm one's; never the desktop's own next picture's; from a warm
    /// program only where it isn't spared; written and freed as its own.
    #[test]
    fn a_lent_picture_gives_way_first_and_takes_from_no_spared_program() {
        let s = store();
        s.set_owner(16);
        let warm = s.alloc(8, 8).unwrap();
        s.set_owner(DESKTOP);
        let (a, b) = (
            s.alloc_lent(4, 4, true).unwrap(),
            s.alloc_lent(4, 4, true).unwrap(),
        );
        assert!(s.lent(a) && s.lent(b) && s.is_mine(a) && !s.lent(warm));
        assert!(s.write(a, |px| px[0] = 7));
        // full: none for a page not shown, whoever is warm; and a third is
        // refused the spared program's slot
        assert!(s.alloc_lent(4, 4, false).is_none() && s.is_live(warm));
        s.spare(1 << 16);
        assert!(s.alloc_lent(4, 4, true).is_none() && s.is_live(warm));
        s.spare(0);
        let c = s.alloc_lent(4, 4, true).unwrap();
        assert!(!s.is_live(warm));
        // another program: a lent one goes, nothing else
        s.set_owner(1);
        assert!(!s.is_mine(a));
        let p = s.alloc(4, 4).unwrap();
        assert_eq!([a, b, c].iter().filter(|&&x| s.lent(x)).count(), 2);
        assert!(s.is_live(p));
        // the desktop closed: its lent ones with it
        s.free_owned(LENT);
        assert!(![a, b, c].iter().any(|&x| s.lent(x)) && s.is_live(p));
    }

    /// Kit os-0031: before a game, every free slot's pixels are zero (Game
    /// Mode frees zero pages only); a used slot keeps its picture.
    #[test]
    fn blank_free_zeroes_free_slots_and_keeps_used_ones() {
        let s = store();
        let kept = s.alloc(4, 4).unwrap();
        assert!(s.write(kept, |px| px.fill(7)));
        let gone = s.alloc(8, 8).unwrap();
        assert!(s.write(gone, |px| px.fill(9)));
        s.free(gone);
        let free_dirty = || {
            s.slots
                .iter()
                .flatten()
                .any(|x| !x.used.get() && x.px.borrow().iter().any(|&p| p != 0))
        };
        assert!(
            free_dirty(),
            "a freed slot keeps its old pixels until blanked"
        );
        s.blank_free();
        assert!(!free_dirty());
        assert_eq!(s.read(kept, |px| px[15]), Some(7), "a used one untouched");
    }

    /// Why a picture can't be had is told, never left silent (R181): an
    /// old handle is stale, one being written busy; the tally keeps the
    /// count and the last.
    #[test]
    fn a_picture_not_had_says_why() {
        let s = store();
        let p = s.alloc(2, 2).unwrap();
        assert_eq!(s.why_not(p), Miss::Other, "live and free to read");
        let mut seen = None;
        assert!(s.write(p, |_| seen = Some(s.why_not(p))));
        assert_eq!(seen, Some(Miss::Busy), "while it's written");
        s.free(p);
        assert_eq!(s.why_not(p), Miss::Stale);
        let mut m = Misses::default();
        m.note(p, Miss::Stale);
        m.note(p, Miss::TooBig);
        assert_eq!(m.n, 2);
        assert_eq!(m.last, Some((p, Miss::TooBig)));
    }

    #[test]
    fn a_picture_being_read_is_not_written() {
        let s = store();
        let p = s.alloc(2, 2).unwrap();
        let wrote = s.read(p, |_| s.write(p, |px| px[0] = 7));
        assert_eq!(wrote, Some(false));
        assert_eq!(s.read(p, |px| px[0]), Some(0));
    }

    #[test]
    fn slots_past_the_block_are_left_out() {
        let s = Pics::new(Box::leak(vec![0; 40].into_boxed_slice()), &CLASSES);
        assert_eq!(s.slots(), 2, "two 16-word slots fit in 40, the 64 doesn't");
        assert!(s.alloc(8, 8).is_none());
    }

    fn frozen(bytes: usize) -> &'static crate::frozen::Frozen<'static> {
        Box::leak(Box::new(crate::frozen::Frozen::new(
            Box::leak(vec![0u8; bytes].into_boxed_slice()),
            Box::leak(vec![0u16; rp_lz4::TABLE_LEN].into_boxed_slice()),
            Box::leak(vec![0u8; crate::frozen::PIECE].into_boxed_slice()),
        )))
    }

    /// R779 M5c: a warm program's picture taken for the open one is
    /// frozen, and put back in its own slot under its own handle (the
    /// same pixels, the same key) when it opens again; the program that
    /// took the slot, warm by then, has its picture frozen in turn and
    /// gets it back the same way. Nobody is marked lost.
    #[test]
    fn a_taken_picture_comes_back_under_its_own_handle() {
        let s = store();
        s.set_frozen(frozen(4096));
        let _shells = s.alloc(8, 8).expect("the shell's");
        s.set_owner(16 + 3);
        let a = s.alloc(4, 4).expect("3's first");
        let b = s.alloc(4, 4).expect("3's second");
        assert!(s.write(a, |px| {
            px.iter_mut()
                .enumerate()
                .for_each(|(i, p)| *p = 0xFF00_0000 | i as u32)
        }));
        assert!(s.write(b, |px| px.fill(0xFF12_3456)));
        let a_px = s.read(a, |px| px.to_vec()).unwrap();
        let b_px = s.read(b, |px| px.to_vec()).unwrap();
        // program 5 takes one of 3's slots
        s.set_owner(16 + 5);
        let c = s.alloc(4, 4).expect("taken, 3's frozen");
        assert!(s.write(c, |px| px.fill(0xFF00_FF00)));
        assert!(!s.lost(16 + 3), "frozen, not lost");
        let taken = if s.is_live(a) { b } else { a };
        assert!(!s.is_live(taken), "its handle draws nothing meanwhile");
        // 3 opens again: its picture back, 5's frozen out of that slot
        s.set_owner(16 + 3);
        assert!(s.thaw(16 + 3), "back warm");
        assert!(s.is_live(a) && s.is_live(b), "both handles draw again");
        assert_eq!(s.read(a, |px| px.to_vec()).unwrap(), a_px);
        assert_eq!(s.read(b, |px| px.to_vec()).unwrap(), b_px);
        assert!(!s.is_live(c) && !s.lost(16 + 5));
        // and 5 the same
        s.set_owner(16 + 5);
        assert!(s.thaw(16 + 5));
        assert!(s.is_live(c));
        assert!(
            s.read(c, |px| px.iter().all(|&p| p == 0xFF00_FF00))
                .unwrap()
        );
    }

    /// The generations a slot issues only count up, so a picture put back
    /// under its old key never shares that key with a newer one (a
    /// renderer's copy kept by key is never shown for another picture).
    #[test]
    fn no_key_names_two_pictures() {
        let s = store();
        s.set_frozen(frozen(4096));
        let mut seen = std::collections::HashSet::new();
        s.set_owner(16 + 1);
        let a = s.alloc(4, 4).unwrap();
        let _a2 = s.alloc(4, 4).unwrap();
        let _a3 = s.alloc(8, 8).unwrap();
        seen.insert(a.key());
        for round in 0..20u32 {
            // program 2 takes slots, frees them, takes them again
            s.set_owner(16 + 2);
            let t = s.alloc(4, 4).expect("taken");
            assert!(seen.insert(t.key()), "round {round}: a key issued twice");
            s.free(t);
            let u = s.alloc(4, 4).expect("free again");
            assert!(seen.insert(u.key()), "round {round}: a key issued twice");
            s.set_owner(16 + 1);
            assert!(s.thaw(16 + 1));
            assert!(s.thaw(16 + 2) || s.lost(16 + 2));
            s.free_owned(16 + 2);
        }
    }

    /// No room to freeze: lost, as without a frozen store; and a program
    /// let go takes its frozen pictures with it.
    #[test]
    fn no_room_is_lost_and_a_program_let_go_takes_its_frozen_pictures() {
        let s = store();
        let z = frozen(8);
        s.set_frozen(z);
        let _shells = s.alloc(8, 8).unwrap();
        s.set_owner(16 + 3);
        let a = s.alloc(4, 4).unwrap();
        let _b = s.alloc(4, 4).unwrap();
        assert!(s.write(a, |px| {
            px.iter_mut()
                .enumerate()
                .for_each(|(i, p)| *p = (i as u32).wrapping_mul(0x9E37_79B9))
        }));
        s.set_owner(16 + 5);
        let _ = s.alloc(4, 4).unwrap();
        // whichever was taken: a noisy one doesn't fit in 8 bytes
        assert!(s.lost(16 + 3) || z.len() == 1);
        let s = store();
        let z = frozen(4096);
        s.set_frozen(z);
        let _shells = s.alloc(8, 8).unwrap();
        s.set_owner(16 + 3);
        let _ = (s.alloc(4, 4).unwrap(), s.alloc(4, 4).unwrap());
        s.set_owner(16 + 5);
        let _ = s.alloc(4, 4).unwrap();
        assert_eq!(z.len(), 1);
        s.free_owned(16 + 3);
        assert!(z.is_empty(), "let go with it");
        assert!(!s.thaw(16 + 3) || z.is_empty());
    }

    /// A full frozen store makes room by letting go the program frozen
    /// longest ago (it opens fresh); the most recent is kept.
    #[test]
    fn a_full_frozen_store_lets_the_oldest_go() {
        let s = store();
        // room for one noisy 4 px picture (64 bytes raw, a piece's header)
        let z = frozen(80);
        s.set_frozen(z);
        let _shells = s.alloc(8, 8).unwrap();
        let noisy = |px: &mut [Argb]| {
            px.iter_mut()
                .enumerate()
                .for_each(|(i, p)| *p = (i as u32 + 1).wrapping_mul(0x9E37_79B9));
        };
        s.set_owner(16 + 3);
        let a = s.alloc(4, 4).unwrap();
        assert!(s.write(a, noisy));
        s.set_owner(16 + 4);
        let b = s.alloc(4, 4).unwrap();
        assert!(s.write(b, noisy));
        // 5 takes 3's or 4's slot, then the other's: the second freeze
        // finds no room and the first frozen gives way
        s.set_owner(16 + 5);
        let _ = s.alloc(4, 4).unwrap();
        let first = if s.is_live(a) { 16 + 4 } else { 16 + 3 };
        assert_eq!(z.len(), 1);
        assert!(!s.lost(first));
        let _ = s.alloc(4, 4).unwrap();
        assert!(s.lost(first), "the oldest let go");
        let second = if first == 16 + 3 { 16 + 4 } else { 16 + 3 };
        assert!(!s.lost(second), "the newest kept");
        assert_eq!(z.len(), 1);
    }

    /// A swap file in RAM for the card tier's tests (R788), counting
    /// its writes; `fail` makes every access fail (a card pulled).
    struct Swap {
        b: Vec<u8>,
        writes: usize,
        fail: bool,
    }

    impl Swap {
        fn new(blocks: usize) -> Self {
            Self {
                b: vec![0xA5; blocks * crate::frozen::CARD_BLOCK],
                writes: 0,
                fail: false,
            }
        }
    }

    impl crate::frozen::CardIo for Swap {
        fn write_blocks(&mut self, at: u32, data: &[u8]) -> bool {
            let at = at as usize * crate::frozen::CARD_BLOCK;
            if self.fail
                || !data.len().is_multiple_of(crate::frozen::CARD_BLOCK)
                || at + data.len() > self.b.len()
            {
                return false;
            }
            self.b[at..at + data.len()].copy_from_slice(data);
            self.writes += 1;
            true
        }
        fn read_blocks(&mut self, at: u32, buf: &mut [u8]) -> bool {
            let at = at as usize * crate::frozen::CARD_BLOCK;
            if self.fail
                || !buf.len().is_multiple_of(crate::frozen::CARD_BLOCK)
                || at + buf.len() > self.b.len()
            {
                return false;
            }
            buf.copy_from_slice(&self.b[at..at + buf.len()]);
            true
        }
    }

    fn noisy(seed: u32) -> impl Fn(&mut [Argb]) {
        move |px: &mut [Argb]| {
            px.iter_mut()
                .enumerate()
                .for_each(|(i, p)| *p = (i as u32 + seed).wrapping_mul(0x9E37_79B9));
        }
    }

    /// R788, the card tier: the store that let the oldest program go
    /// (above) keeps both once the first is copied to the card while
    /// idle: its RAM is given up for the second at no card write, and it
    /// comes back from the card exact, under its own handle, when it
    /// opens again; the program whose slot it takes back is frozen in
    /// turn, its copy never the thawing program's room.
    #[test]
    fn a_picture_on_the_card_gives_up_its_ram_and_comes_back_exact() {
        let s = store();
        let z = frozen(80);
        s.set_frozen(z);
        let mut card = Swap::new(64);
        z.set_card(64);
        let _shells = s.alloc(8, 8).unwrap();
        s.set_owner(16 + 3);
        let a = s.alloc(4, 4).unwrap();
        assert!(s.write(a, noisy(1)));
        let a_px = s.read(a, |px| px.to_vec()).unwrap();
        s.set_owner(16 + 4);
        let b = s.alloc(4, 4).unwrap();
        assert!(s.write(b, noisy(7)));
        s.set_owner(16 + 5);
        let _ = s.alloc(4, 4).unwrap();
        let (first, first_pic, first_px) = if s.is_live(a) {
            (16 + 4, b, s.read(b, |px| px.to_vec()))
        } else {
            (16 + 3, a, Some(a_px.clone()))
        };
        let _ = first_px;
        // idle: the first frozen copied to the card
        while z.copy_step(&mut card, crate::frozen::STEP).is_some() {}
        assert_eq!(z.card_counts.get().0, 1, "one blob copied");
        let writes = card.writes;
        // the second freeze finds no room: the copy's RAM, not a program
        let c = s.alloc(4, 4).unwrap();
        assert!(s.write(c, |px| px.fill(0xFF00_FF00)));
        assert_eq!(card.writes, writes, "making room wrote nothing");
        assert!(!s.lost(16 + 3) && !s.lost(16 + 4), "both kept");
        assert_eq!(z.len(), 2);
        // the second copied too, then the first opens again
        while z.copy_step(&mut card, crate::frozen::STEP).is_some() {}
        assert!(z.bring_back(first, &mut card), "read back");
        s.set_owner(first);
        assert!(s.thaw(first), "back warm from the card");
        assert!(s.is_live(first_pic));
        if first == 16 + 3 {
            assert_eq!(s.read(a, |px| px.to_vec()).unwrap(), a_px, "exact");
        }
        assert!(!s.lost(16 + 5), "5 frozen in turn, kept");
    }

    /// R788: a picture kept only on the card is never thawed missing: the
    /// card pulled, its program opens fresh (lost) and a program still in
    /// RAM is untouched; and a log too small for both copies keeps the
    /// older one and stops copying (never a write loop).
    #[test]
    fn a_picture_lost_on_the_card_opens_its_program_fresh() {
        for pulled in [false, true] {
            let s = store();
            let z = frozen(80);
            s.set_frozen(z);
            // a log of 1 block holds one blob
            let mut card = Swap::new(1);
            z.set_card(1);
            let _shells = s.alloc(8, 8).unwrap();
            s.set_owner(16 + 3);
            let a = s.alloc(4, 4).unwrap();
            assert!(s.write(a, noisy(1)));
            s.set_owner(16 + 4);
            let b = s.alloc(4, 4).unwrap();
            assert!(s.write(b, noisy(9)));
            s.set_owner(16 + 5);
            let _ = s.alloc(4, 4).unwrap();
            let first = if s.is_live(a) { 16 + 4 } else { 16 + 3 };
            let second = if first == 16 + 3 { 16 + 4 } else { 16 + 3 };
            while z.copy_step(&mut card, crate::frozen::STEP).is_some() {}
            let _ = s.alloc(4, 4).unwrap();
            assert!(!s.lost(first), "on the card");
            if pulled {
                card.fail = true;
                z.card_gone();
                assert!(!z.bring_back(first, &mut card));
                s.set_owner(first);
                assert!(!s.thaw(first), "fresh, never a picture missing");
            } else {
                // the second can't go over the first's (older) copy
                let writes = card.writes;
                for _ in 0..10 {
                    assert_eq!(z.copy_step(&mut card, crate::frozen::STEP), None);
                }
                assert_eq!(card.writes, writes, "no write loop");
                // read back if the arena has room (here it holds one blob
                // and the second has no copy to give way): back warm, else
                // fresh, never a picture missing
                s.set_owner(first);
                let back = z.bring_back(first, &mut card);
                assert_eq!(s.thaw(first), back, "warm only when read back");
            }
            s.set_owner(second);
            assert!(s.thaw(second), "the one in RAM untouched ({pulled})");
        }
    }

    /// R788: with no card the card tier changes nothing: nothing copied,
    /// nothing released, the oldest let go as before.
    #[test]
    fn no_card_no_card_tier() {
        let z = frozen(4096);
        let mut card = Swap::new(8);
        assert!(z.put(16 + 3, 1, 1, false, &[0xFF00_0000; 16]));
        assert_eq!(z.copy_step(&mut card, crate::frozen::STEP), None);
        assert!(!z.release_one(0));
        assert_eq!(card.writes, 0);
    }

    /// R788: a blob larger than one step goes to the card over several
    /// idle steps, whole blocks each, and the copy starts again on a blob
    /// that changed under it (thawed meanwhile) instead of finishing a
    /// stale one.
    #[test]
    fn a_big_blob_goes_over_several_steps() {
        let z = frozen(200_000);
        let mut card = Swap::new(512);
        z.set_card(512);
        let noise: Vec<u32> = (0..12_000u32)
            .map(|i| i.wrapping_mul(0x9E37_79B9) ^ (i << 7))
            .collect();
        assert!(z.put(16 + 3, 1, 1, false, &noise));
        let mut steps = 0;
        while let Some(n) = z.copy_step(&mut card, crate::frozen::STEP) {
            assert!(n <= crate::frozen::STEP);
            steps += 1;
        }
        assert!(steps >= 3, "48 KB in 16 KB steps: {steps}");
        assert!(z.release_one(0));
        assert!(z.bring_back(16 + 3, &mut card));
        let mut back = vec![0u32; noise.len()];
        let (i, ..) = z.of(16 + 3).next().unwrap();
        assert!(z.take(i, &mut back));
        assert_eq!(back, noise, "exact through the card");
        // a copy cut off by a thaw: the next step starts a new blob
        assert!(z.put(16 + 4, 2, 1, false, &noise));
        assert!(z.copy_step(&mut card, crate::frozen::STEP).is_some());
        let (j, ..) = z.of(16 + 4).next().unwrap();
        assert!(z.take(j, &mut back));
        assert!(z.put(16 + 4, 2, 2, false, &noise));
        while z.copy_step(&mut card, crate::frozen::STEP).is_some() {}
        assert!(z.release_one(0) && z.bring_back(16 + 4, &mut card));
        let (j, ..) = z.of(16 + 4).next().unwrap();
        assert!(z.take(j, &mut back));
        assert_eq!(back, noise);
    }

    /// O5 P5: a program's own memory kept beside its pictures: exact, from
    /// RAM and from the card alone, replaced by a newer copy, and let go
    /// with its pictures.
    #[test]
    fn a_programs_memory_goes_to_the_card_and_comes_back_exact() {
        let z = frozen(200_000);
        let mut card = Swap::new(1024);
        z.set_card(1024);
        // 25 pages: half of it code-like noise, half zeroed
        let mem: Vec<u8> = (0..100 * 1024u32)
            .map(|i| {
                if i < 50_000 {
                    (i.wrapping_mul(i ^ 0x5bd1).wrapping_mul(0x9E37_79B9) >> 24) as u8
                } else {
                    0
                }
            })
            .collect();
        let mut bounce = vec![0u8; crate::frozen::BLOCK];
        let keep = |z: &crate::frozen::Frozen, m: &[u8], bounce: &mut [u8]| {
            z.put_memory(19, m.len(), bounce, &mut |at, out| {
                out.copy_from_slice(&m[at..at + out.len()]);
            })
        };
        let back = |z: &crate::frozen::Frozen, bounce: &mut [u8]| {
            let mut got = vec![0xEE; mem.len()];
            let n = z.take_memory(19, bounce, &mut |at, p| {
                got[at..at + p.len()].copy_from_slice(p)
            });
            (n, got)
        };
        assert!(keep(z, &mem, &mut bounce));
        assert_eq!((z.memory(19), z.memory(20)), (mem.len(), 0));
        let held = z.bytes();
        assert!(held < mem.len() * 6 / 10, "{held} bytes");
        // a newer copy takes the old one's place
        assert!(keep(z, &mem, &mut bounce));
        assert_eq!((z.len(), z.bytes()), (1, held));
        assert_eq!(back(z, &mut bounce), (Some(mem.len()), mem.clone()));
        assert!(z.is_empty() && z.memory(19) == 0);
        assert_eq!(back(z, &mut bounce).0, None);
        // to the card, its RAM given up, and back
        assert!(keep(z, &mem, &mut bounce));
        while z.copy_step(&mut card, crate::frozen::STEP).is_some() {}
        assert!(z.release_one(0));
        assert_eq!((z.bytes(), z.memory(19)), (0, mem.len()));
        assert!(z.bring_back(19, &mut card));
        assert_eq!(back(z, &mut bounce), (Some(mem.len()), mem.clone()));
        // only on the card and not read back: none, and let go
        assert!(keep(z, &mem, &mut bounce));
        while z.copy_step(&mut card, crate::frozen::STEP).is_some() {}
        assert!(z.release_one(0));
        assert_eq!(back(z, &mut bounce).0, None);
        assert!(z.is_empty());
        // gone with its program's pictures
        assert!(keep(z, &mem, &mut bounce));
        z.drop_owner(19);
        assert_eq!(z.memory(19), 0);
        // no room: nothing kept
        let small = frozen(20_000);
        assert!(!keep(small, &mem, &mut bounce));
        assert!(small.is_empty());
    }

    /// The frozen store itself: exact for pictures that shrink and for
    /// noise (kept raw), several held at once, compacted when its end is
    /// reached, the oldest named first.
    #[test]
    fn the_frozen_store_keeps_pictures_exactly() {
        let z = frozen(70_000);
        let flat = vec![0xFF20_4060u32; 9000]; // 36 KB: three pieces
        let noise: Vec<u32> = (0..3000u32)
            .map(|i| i.wrapping_mul(0x9E37_79B9) ^ (i << 7))
            .collect();
        assert!(z.put(17, 1, 5, true, &flat));
        assert!(z.put(18, 2, 9, false, &noise));
        assert!(
            z.bytes() < 12_000 + 600,
            "flat shrinks, noise kept raw: {}",
            z.bytes()
        );
        assert_eq!(z.oldest(), Some(17));
        let (i, slot, era, sealed, words) = z.of(17).next().unwrap();
        assert_eq!((slot, era, sealed, words), (1, 5, true, 9000));
        let mut back = vec![0u32; 9000];
        assert!(!z.take(i, &mut back[..10]), "a wrong size takes nothing");
        assert!(z.take(i, &mut back));
        assert_eq!(back, flat);
        // fill and empty many times: compaction keeps it going
        for k in 0..50u32 {
            let p: Vec<u32> = (0..2000u32).map(|i| i.wrapping_mul(k + 3)).collect();
            assert!(z.put(19, 3, k as u16, false, &p), "round {k}");
            let (i, ..) = z.of(19).next().unwrap();
            let mut b = vec![0u32; 2000];
            assert!(z.take(i, &mut b));
            assert_eq!(b, p);
        }
        let (i, ..) = z.of(18).next().unwrap();
        let mut b = vec![0u32; 3000];
        assert!(z.take(i, &mut b));
        assert_eq!(b, noise);
        assert!(z.is_empty());
    }

    /// R953: the frozen store's high-water mark is the most its arena held
    /// at once, kept after the pictures are taken back, against the
    /// arena's size.
    #[test]
    fn the_frozen_store_remembers_its_high_water() {
        let z = frozen(70_000);
        assert_eq!(z.high_water(), (0, 70_000));
        let noise = |n: u32| -> Vec<u32> {
            (0..3000u32)
                .map(|i| i.wrapping_mul(0x9E37_79B9 ^ n) ^ (i << 7))
                .collect()
        };
        assert!(z.put(18, 2, 9, false, &noise(1)));
        let one = z.high_water().0;
        assert!(one >= 12_000, "a raw piece held: {one}");
        assert!(z.put(19, 3, 9, false, &noise(2)));
        let two = z.high_water().0;
        assert!(two >= one + 12_000, "both held: {two}");
        for owner in [18, 19] {
            let (i, ..) = z.of(owner).next().unwrap();
            let mut b = vec![0u32; 3000];
            assert!(z.take(i, &mut b));
        }
        assert!(z.is_empty());
        assert_eq!(z.high_water(), (two, 70_000), "the mark stays");
    }
}
