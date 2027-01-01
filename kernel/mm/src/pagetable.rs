//! The page tables: one first-level table for the whole system (the FCSE
//! single address space, ADR-0003) and coarse second-level tables created on
//! demand.
//!
//! Second-level tables are 1 KiB, so four share one frame (a "slab"); a
//! table is freed when its last mapping goes, and a frame when its last
//! table goes. Memory for tables is reached through [`PhysMem`] and frames
//! come from a [`FrameAlloc`], so this module is pure logic: the HAL supplies
//! the real implementations, tests supply fakes.
//!
//! **VIVT caches** (ADR-0003) set the order of every unmap: clean and
//! invalidate the page's cache lines while its mapping is still valid, then
//! clear the descriptor, then invalidate its TLB entry ([`Mmu`]). New
//! mappings need no maintenance: ARMv5 TLBs never hold faulting entries.

use crate::arm::{self, Ap, Attrs, Cache, L1, L2};
use crate::frames::Frames;

/// Physical memory as the kernel sees it.
///
/// Contract for [`zero`](Self:zero) and [`copy`](Self:copy): when they
/// return, RAM holds the result and no cache line holds the destination under
/// any address (on VIVT caches, a dirty line under the kernel's address would
/// hide the data from a user mapping at another address). The HAL meets this
/// by cleaning after writing through the direct map, or by DMA.
///
/// Contract for [`sync`](Self:sync): [`PageTables`] calls it after writing
/// descriptors, and it must make them visible to the MMU's table walker
/// (clean the D-cache lines; whether the XScale walker sees the D-cache is an
/// open question, ADR-0006).
pub trait PhysMem {
    /// The first-level table (4096 entries).
    fn l1(&mut self) -> &mut [u32; 4096];
    /// Physical address of the first-level table.
    fn l1_phys(&self) -> u32;
    /// Makes `len` bytes of page-table memory at physical `phys` visible to
    /// the table walker.
    fn sync(&mut self, phys: u32, len: u32);
    /// The coarse table at physical `phys` (1 KiB aligned, inside a frame
    /// from the frame allocator).
    fn l2(&mut self, phys: u32) -> &mut [u32; 256];
    /// Physical address of frame `f`.
    fn frame_phys(&self, f: usize) -> u32;
    /// The frame containing physical address `phys`.
    fn phys_frame(&self, phys: u32) -> usize;
    /// Fills the 4 KiB page at `phys` with zeros.
    fn zero(&mut self, phys: u32);
    /// Runs `f` on the 4 KiB page at `phys` in place (no page-sized copies:
    /// kernel stacks are small). On entry `f` sees what's in RAM (the caller
    /// has cleaned any user mapping's cache lines); when it returns, RAM
    /// holds what `f` wrote and no cache line holds the page under the
    /// kernel's address, as for [`zero`](Self:zero).
    fn with_page<R>(&mut self, phys: u32, f: impl FnOnce(&mut [u8; 4096]) -> R) -> R;
    /// A kernel-private page (never mapped for a process, so it can't alias),
    /// for the kernel's own structures such as the compressed page store.
    fn kernel_page(&mut self, phys: u32) -> &mut [u8; 4096];
    /// Copies the 4 KiB page at `src` to `dst`.
    fn copy(&mut self, dst: u32, src: u32);
}

/// Cache and TLB maintenance, by modified virtual address.
pub trait Mmu {
    /// Writes back and discards the D-cache lines of the page at `mva`, and
    /// discards its I-cache lines. Called while the page is still mapped.
    fn clean_page(&mut self, mva: u32);
    /// Discards the TLB entry for `mva`.
    fn invalidate_tlb(&mut self, mva: u32);
    /// Writes back and discards both caches entirely (cheaper than many
    /// per-page operations for big ranges).
    fn clean_all(&mut self);
    /// Discards every TLB entry.
    fn invalidate_tlb_all(&mut self);
}

/// Where page-table frames come from.
pub trait FrameAlloc {
    /// Allocates 2^`order` frames, returning the first.
    fn alloc(&mut self, order: usize) -> Option<usize>;
    /// Frees a block from [`alloc`](Self:alloc).
    fn free(&mut self, f: usize);
}

impl<const N: usize> FrameAlloc for Frames<N> {
    fn alloc(&mut self, order: usize) -> Option<usize> {
        Frames::alloc(self, order)
    }

    fn free(&mut self, f: usize) {
        let r = Frames::free(self, f);
        // A failed free is a kernel bug (double free); never let it pass.
        debug_assert!(r.is_ok(), "freeing a frame that isn't allocated");
    }
}

/// Why a mapping was refused.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum MapError {
    /// No memory for a second-level table.
    NoMemory,
    /// Something is already mapped there.
    AlreadyMapped,
    /// The address or physical address isn't aligned to the page size.
    Misaligned,
    /// The megabyte is mapped as a section or a table in another domain.
    Conflict,
    /// Every slab slot is in use.
    TooManyTables,
}

impl MapError {
    /// A short name for logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            MapError::NoMemory => "no memory",
            MapError::AlreadyMapped => "already mapped",
            MapError::Misaligned => "misaligned",
            MapError::Conflict => "conflict",
            MapError::TooManyTables => "too many tables",
        }
    }
}

/// One page that was unmapped, as reported to the caller.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Unmapped {
    /// Its address.
    pub mva: u32,
    /// The physical page (for a large page, the 4 KiB piece at `mva`).
    pub phys: u32,
    /// Its attributes.
    pub attrs: Attrs,
}

/// Frames holding second-level tables: at most this many (4 tables each,
/// 4 MiB of mapped address space per frame).
pub const MAX_SLABS: usize = 256;
/// Above this many pages, an unmap cleans the whole cache once instead of
/// page by page (32 KiB D-cache: a page-by-page clean of more than a few
/// pages costs more than cleaning everything).
pub const CLEAN_ALL_THRESHOLD: u32 = 8;

const PAGE: u32 = 4096;
const LARGE: u32 = 64 * 1024;
const MIB: u32 = 1 << 20;

/// The system's page tables.
pub struct PageTables {
    /// Valid second-level entries per first-level index (to free empty tables).
    used: [u16; 4096],
    /// Frames carved into tables (frame + 1; 0 = unused slot).
    slab_frame: [u16; MAX_SLABS],
    /// Per slab: bit q set = quarter q is free.
    slab_free: [u8; MAX_SLABS],
}

impl Default for PageTables {
    fn default() -> Self {
        Self::new()
    }
}

impl PageTables {
    /// Empty bookkeeping (all zero: lives in `.bss`). The first-level table
    /// itself is reached through [`PhysMem::l1`] and starts all faults.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            used: [0; 4096],
            slab_frame: [0; MAX_SLABS],
            slab_free: [0; MAX_SLABS],
        }
    }

    /// Maps the 1 MiB section at `mva` to `phys` (kernel mappings: the direct
    /// map, device windows).
    pub fn map_section(
        &mut self,
        mem: &mut impl PhysMem,
        mva: u32,
        phys: u32,
        domain: u32,
        attrs: Attrs,
    ) -> Result<(), MapError> {
        if !mva.is_multiple_of(MIB) || !phys.is_multiple_of(MIB) {
            return Err(MapError::Misaligned);
        }
        let l1 = &mut mem.l1()[(mva >> 20) as usize];
        if *l1 != 0 {
            return Err(MapError::AlreadyMapped);
        }
        *l1 = arm::l1_section(phys, domain, attrs);
        let at = mem.l1_phys() + (mva >> 20) * 4;
        mem.sync(at, 4);
        Ok(())
    }

    /// Unmaps the 1 MiB section at `mva` (megabyte aligned), dropping its
    /// TLB entry; the physical base it mapped, or `None` (nothing changed)
    /// if the megabyte isn't a section. The caller has written back the
    /// section's cache lines while it was still mapped.
    pub fn unmap_section(
        &mut self,
        mem: &mut impl PhysMem,
        mmu: &mut impl Mmu,
        mva: u32,
    ) -> Option<u32> {
        let idx = (mva >> 20) as usize;
        let L1::Section { phys, .. } = arm::l1_decode(mem.l1()[idx]) else {
            return None;
        };
        mem.l1()[idx] = 0;
        let at = mem.l1_phys() + idx as u32 * 4;
        mem.sync(at, 4);
        mmu.invalidate_tlb(mva & !(MIB - 1));
        Some(phys)
    }

    /// Whether the megabyte holding `mva` is mapped as a section.
    #[must_use]
    pub fn is_section(&self, mem: &mut impl PhysMem, mva: u32) -> bool {
        matches!(
            arm::l1_decode(mem.l1()[(mva >> 20) as usize]),
            L1::Section { .. }
        )
    }

    /// Maps the 4 KiB page at `mva` to `phys`.
    pub fn map_small(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut impl FrameAlloc,
        mva: u32,
        phys: u32,
        domain: u32,
        attrs: Attrs,
    ) -> Result<(), MapError> {
        if !mva.is_multiple_of(PAGE) || !phys.is_multiple_of(PAGE) {
            return Err(MapError::Misaligned);
        }
        let table = self.table_for(mem, frames, mva, domain)?;
        let i = ((mva >> 12) & 0xFF) as usize;
        let t = mem.l2(table);
        if t[i] != 0 {
            return Err(MapError::AlreadyMapped);
        }
        t[i] = arm::l2_small(phys, attrs);
        mem.sync(table + i as u32 * 4, 4);
        self.used[(mva >> 20) as usize] += 1;
        Ok(())
    }

    /// Maps the 64 KiB page at `mva` to `phys` (one TLB entry for 16 pages,
    /// ADR-0006 rule 2).
    pub fn map_large(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut impl FrameAlloc,
        mva: u32,
        phys: u32,
        domain: u32,
        attrs: Attrs,
    ) -> Result<(), MapError> {
        if !mva.is_multiple_of(LARGE) || !phys.is_multiple_of(LARGE) {
            return Err(MapError::Misaligned);
        }
        let table = self.table_for(mem, frames, mva, domain)?;
        let first = ((mva >> 12) & 0xF0) as usize;
        let t = mem.l2(table);
        if t[first..first + 16].iter().any(|&e| e != 0) {
            // A table created just now for this call stays (empty) until its
            // megabyte is next unmapped; harmless and bounded.
            return Err(MapError::AlreadyMapped);
        }
        t[first..first + 16].fill(arm::l2_large(phys, attrs));
        mem.sync(table + first as u32 * 4, 64);
        self.used[(mva >> 20) as usize] += 16;
        Ok(())
    }

    /// The physical address and attributes `mva` translates to.
    pub fn translate(&self, mem: &mut impl PhysMem, mva: u32) -> Option<(u32, Attrs)> {
        match arm::l1_decode(mem.l1()[(mva >> 20) as usize]) {
            L1::Section { phys, attrs, .. } => Some((phys | (mva & (MIB - 1)), attrs)),
            L1::Coarse { table_phys, .. } => {
                match arm::l2_decode(mem.l2(table_phys)[((mva >> 12) & 0xFF) as usize]) {
                    L2::Small { phys, attrs } => Some((phys | (mva & (PAGE - 1)), attrs)),
                    L2::Large { phys, attrs } => Some((phys | (mva & (LARGE - 1)), attrs)),
                    L2::Fault | L2::Stored(_) => None,
                }
            }
            L1::Fault | L1::Fine => None,
        }
    }

    /// [`Self::translate`] with the bytes from `mva` to the end of what
    /// maps it (its section, large page or page): physically contiguous
    /// with the same attributes. A DMA chain's checks ask once a megabyte
    /// of sections, not once a page (os-build.md O4c-5).
    pub fn translate_run(&self, mem: &mut impl PhysMem, mva: u32) -> Option<(u32, Attrs, u32)> {
        let unit = match arm::l1_decode(mem.l1()[(mva >> 20) as usize]) {
            L1::Section { .. } => MIB,
            L1::Coarse { table_phys, .. } => {
                match arm::l2_decode(mem.l2(table_phys)[((mva >> 12) & 0xFF) as usize]) {
                    L2::Large { .. } => LARGE,
                    _ => PAGE,
                }
            }
            L1::Fault | L1::Fine => return None,
        };
        let (pa, attrs) = self.translate(mem, mva)?;
        Some((pa, attrs, unit - (mva & (unit - 1))))
    }

    /// Changes the permissions of every page mapped in `mva..mva + len`.
    /// Physical pages and cache policy stay as they are (a device window
    /// must never become cacheable). Returns how many entries changed.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn protect(
        &mut self,
        mem: &mut impl PhysMem,
        mmu: &mut impl Mmu,
        mva: u32,
        len: u32,
        ap: Ap,
    ) -> u32 {
        let mut changed = 0;
        let big = len / PAGE > CLEAN_ALL_THRESHOLD;
        // Sections wholly inside the range (a section is changed whole).
        if len > 0 {
            let last = mva.saturating_add(len - 1) >> 20;
            for idx in (mva >> 20)..=last {
                let sec = idx << 20;
                let inside = sec >= mva
                    && u64::from(sec) + u64::from(MIB) <= u64::from(mva) + u64::from(len);
                if let L1::Section {
                    phys,
                    domain,
                    attrs,
                } = arm::l1_decode(mem.l1()[idx as usize])
                    && inside
                    && attrs.ap != ap
                {
                    mem.l1()[idx as usize] = arm::l1_section(phys, domain, Attrs { ap, ..attrs });
                    let at = mem.l1_phys() + idx * 4;
                    mem.sync(at, 4);
                    mmu.invalidate_tlb(sec);
                    changed += 1;
                }
            }
        }
        self.for_each_entry(mem, mva, len, |t, i, page_mva| {
            let new = match arm::l2_decode(t[i]) {
                L2::Small { phys, attrs } => arm::l2_small(phys, Attrs { ap, ..attrs }),
                L2::Large { phys, attrs } => arm::l2_large(phys, Attrs { ap, ..attrs }),
                L2::Fault | L2::Stored(_) => return,
            };
            if new != t[i] {
                t[i] = new;
                changed += 1;
                if !big {
                    mmu.invalidate_tlb(page_mva);
                }
            }
        });
        if big && changed > 0 {
            mmu.invalidate_tlb_all();
        }
        changed
    }

    /// Changes the permissions of exactly `mva..mva + len` (whole pages) in
    /// memory mapped by sections, splitting the sections and large pages its
    /// ends fall inside ([`Self::split`]), and nothing around it. Returns how
    /// many descriptors changed (O5 P3: what an app may write, inside RAM the
    /// kernel maps by the megabyte).
    ///
    /// # Errors
    /// Not whole pages, or no memory for a table.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn protect_exact(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut impl FrameAlloc,
        mmu: &mut impl Mmu,
        mva: u32,
        len: u32,
        ap: Ap,
    ) -> Result<u32, MapError> {
        if !mva.is_multiple_of(PAGE) || !len.is_multiple_of(PAGE) {
            return Err(MapError::Misaligned);
        }
        for edge in [mva, mva.wrapping_add(len)] {
            if len > 0 && !edge.is_multiple_of(MIB) {
                self.split(mem, frames, mmu, edge)?;
            }
        }
        Ok(self.protect(mem, mmu, mva, len, ap))
    }

    /// Makes `mva` (page aligned) a boundary between mappings: the section
    /// it falls inside becomes 16 large pages, the large page it falls
    /// inside 16 small ones, each with the same memory and attributes. The
    /// new table is whole before one word puts it in place, so the megabyte
    /// is never unmapped: the code, stack and tables in use may lie in it.
    ///
    /// # Errors
    /// No memory for a table, or the megabyte isn't mapped.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn split(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut impl FrameAlloc,
        mmu: &mut impl Mmu,
        mva: u32,
    ) -> Result<(), MapError> {
        if !mva.is_multiple_of(PAGE) {
            return Err(MapError::Misaligned);
        }
        let idx = (mva >> 20) as usize;
        let table = match arm::l1_decode(mem.l1()[idx]) {
            L1::Section {
                phys,
                domain,
                attrs,
            } => {
                let table = self.alloc_table(mem, frames)?;
                for (k, run) in mem.l2(table).as_chunks_mut::<16>().0.iter_mut().enumerate() {
                    run.fill(arm::l2_large(phys + k as u32 * LARGE, attrs));
                }
                mem.sync(table, 1024);
                self.used[idx] = 256;
                mem.l1()[idx] = arm::l1_coarse(table, domain);
                let at = mem.l1_phys() + idx as u32 * 4;
                mem.sync(at, 4);
                mmu.invalidate_tlb(mva & !(MIB - 1));
                table
            }
            L1::Coarse { table_phys, .. } => table_phys,
            L1::Fault | L1::Fine => return Err(MapError::Conflict),
        };
        if mva.is_multiple_of(LARGE) {
            return Ok(());
        }
        let first = ((mva >> 12) & 0xF0) as usize;
        let t = mem.l2(table);
        if let L2::Large { phys, attrs } = arm::l2_decode(t[first]) {
            for (k, e) in t[first..first + 16].iter_mut().enumerate() {
                *e = arm::l2_small(phys + k as u32 * PAGE, attrs);
            }
            mem.sync(table + first as u32 * 4, 64);
            // (a core may hold the large page's entry under any of its pages)
            mmu.invalidate_tlb_all();
        }
        Ok(())
    }

    /// Puts the page at `mva` onto the memory at `phys`, its permissions and
    /// its domain kept, splitting what it lies in ([`Self::split`]). The
    /// caller has written `phys` with the same bytes and holds no line of
    /// the page in the data cache, so what runs there runs on: the busiest
    /// code on the processor's own memory (ADR-0006, 54 ns a line against
    /// 238 on the X51v), its addresses unmoved. Returns where it was.
    ///
    /// # Errors
    /// Not a page, no memory for a table, or nothing mapped there.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn repoint(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut impl FrameAlloc,
        mmu: &mut impl Mmu,
        mva: u32,
        phys: u32,
    ) -> Result<u32, MapError> {
        if !phys.is_multiple_of(PAGE) {
            return Err(MapError::Misaligned);
        }
        // both its ends a boundary: a page of its own
        for edge in [mva, mva.wrapping_add(PAGE)] {
            if !edge.is_multiple_of(MIB) {
                self.split(mem, frames, mmu, edge)?;
            }
        }
        let L1::Coarse { table_phys, .. } = arm::l1_decode(mem.l1()[(mva >> 20) as usize]) else {
            return Err(MapError::Conflict);
        };
        let i = (mva >> 12) & 0xFF;
        let e = &mut mem.l2(table_phys)[i as usize];
        let L2::Small { phys: was, attrs } = arm::l2_decode(*e) else {
            return Err(MapError::Conflict);
        };
        *e = arm::l2_small(phys, attrs);
        mem.sync(table_phys + i * 4, 4);
        mmu.invalidate_tlb(mva);
        Ok(was)
    }

    /// Switches every mapping in `mva..mva + len` between the two
    /// write-back policies ([`Cache::write_back`]): to `cache`, which must
    /// be one of them (`None`, nothing changed, otherwise). Sections
    /// wholly inside and 4 KiB pages (written as extended small pages when
    /// write-allocate, [`arm::l2_small`]) both change; a mapping of any
    /// other policy (a device window) is left as it is, and so is a large
    /// page (no X here). No cache maintenance is needed: the lines stay
    /// valid under either, and dirty ones are written back under either.
    /// The TLB is dropped for what changed. Returns how many descriptors
    /// changed (G7a-2: Game Mode's large region, asked for by the game;
    /// pages to come take the policy from the region, [`crate::space::Vm::set_cache`]).
    pub fn set_cache(
        &mut self,
        mem: &mut impl PhysMem,
        mmu: &mut impl Mmu,
        mva: u32,
        len: u32,
        cache: Cache,
    ) -> Option<u32> {
        if !cache.write_back() {
            return None;
        }
        let mut changed = 0;
        let end = u64::from(mva) + u64::from(len);
        let mut sec = mva.next_multiple_of(MIB);
        while u64::from(sec) + u64::from(MIB) <= end {
            let idx = (sec >> 20) as usize;
            if let L1::Section {
                phys,
                domain,
                attrs,
            } = arm::l1_decode(mem.l1()[idx])
                && attrs.cache.write_back()
                && attrs.cache != cache
            {
                mem.l1()[idx] = arm::l1_section(phys, domain, Attrs { cache, ..attrs });
                let at = mem.l1_phys() + idx as u32 * 4;
                mem.sync(at, 4);
                changed += 1;
            }
            let Some(next) = sec.checked_add(MIB) else {
                break;
            };
            sec = next;
        }
        self.for_each_entry(mem, mva, len, |t, i, _| {
            if let L2::Small { phys, attrs } = arm::l2_decode(t[i])
                && attrs.cache.write_back()
                && attrs.cache != cache
            {
                t[i] = arm::l2_small(phys, Attrs { cache, ..attrs });
                changed += 1;
            }
        });
        if changed > 0 {
            mmu.invalidate_tlb_all();
        }
        Some(changed)
    }

    /// Unmaps every page in `mva..mva + len`, reporting each one to
    /// `release` (which frees or returns the frame, and gets the frame
    /// allocator for that). Large pages must be
    /// unmapped whole.
    pub fn unmap<F: FrameAlloc>(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut F,
        mmu: &mut impl Mmu,
        mva: u32,
        len: u32,
        mut release: impl FnMut(Unmapped, &mut F),
    ) {
        let big = len / PAGE > CLEAN_ALL_THRESHOLD;
        if big {
            mmu.clean_all(); // while everything is still mapped
        }
        let used = &mut self.used;
        Self::walk(mem, mva, len, |t, i, page_mva| {
            let (phys, attrs, large) = match arm::l2_decode(t[i]) {
                L2::Small { phys, attrs } => (phys, attrs, false),
                L2::Large { phys, attrs } => (phys | (page_mva & (LARGE - 1)), attrs, true),
                L2::Fault => return,
                L2::Stored(_) => {
                    // Stored pages are drained first (take_stored), so their
                    // payloads are freed; reaching one here leaks it.
                    debug_assert!(false, "unmapping a stored page without take_stored");
                    return;
                }
            };
            debug_assert!(
                !large || {
                    let base = page_mva & !(LARGE - 1);
                    base >= mva
                        && u64::from(base) + u64::from(LARGE) <= u64::from(mva) + u64::from(len)
                },
                "large pages must be unmapped whole"
            );
            if !big {
                mmu.clean_page(page_mva);
            }
            release(
                Unmapped {
                    mva: page_mva,
                    phys,
                    attrs,
                },
                frames,
            );
            t[i] = 0;
            if !big {
                mmu.invalidate_tlb(page_mva);
            }
            used[(page_mva >> 20) as usize] -= 1;
        });
        if big {
            mmu.invalidate_tlb_all();
        }
        // Free the tables this emptied (their TLB entries are already gone).
        if len > 0 {
            let last = mva.saturating_add(len - 1) >> 20;
            for idx in (mva >> 20)..=last {
                self.free_table(mem, frames, idx as usize);
            }
        }
    }

    /// Calls `f(table, index, mva)` for every second-level entry in range
    /// (megabytes without a coarse table are skipped), then syncs the
    /// entries visited.
    fn walk(
        mem: &mut impl PhysMem,
        mva: u32,
        len: u32,
        mut f: impl FnMut(&mut [u32; 256], usize, u32),
    ) {
        let end = mva.saturating_add(len);
        let mut page = mva & !(PAGE - 1);
        while page < end {
            let idx = (page >> 20) as usize;
            if let L1::Coarse { table_phys, .. } = arm::l1_decode(mem.l1()[idx]) {
                let t = mem.l2(table_phys);
                let stop = end.min((page | (MIB - 1)).saturating_add(1));
                let first = (page >> 12) & 0xFF;
                let mut n = 0;
                while page < stop {
                    f(t, ((page >> 12) & 0xFF) as usize, page);
                    page += PAGE;
                    n += 1;
                }
                // The walk may have changed any entry it visited.
                mem.sync(table_phys + first * 4, n * 4);
            } else {
                page = (page | (MIB - 1)).saturating_add(1);
            }
            if page == 0 {
                break; // wrapped past the top of the address space
            }
        }
    }

    fn for_each_entry(
        &mut self,
        mem: &mut impl PhysMem,
        mva: u32,
        len: u32,
        f: impl FnMut(&mut [u32; 256], usize, u32),
    ) {
        Self::walk(mem, mva, len, f);
    }

    /// The coarse table for `mva`'s megabyte, creating it if needed.
    fn table_for(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut impl FrameAlloc,
        mva: u32,
        domain: u32,
    ) -> Result<u32, MapError> {
        let idx = (mva >> 20) as usize;
        match arm::l1_decode(mem.l1()[idx]) {
            L1::Coarse {
                table_phys,
                domain: d,
            } => {
                if d == domain {
                    Ok(table_phys)
                } else {
                    Err(MapError::Conflict)
                }
            }
            L1::Section { .. } | L1::Fine => Err(MapError::Conflict),
            L1::Fault => {
                let table = self.alloc_table(mem, frames)?;
                mem.l2(table).fill(0);
                mem.sync(table, 1024);
                mem.l1()[idx] = arm::l1_coarse(table, domain);
                let at = mem.l1_phys() + idx as u32 * 4;
                mem.sync(at, 4);
                self.used[idx] = 0;
                Ok(table)
            }
        }
    }

    fn alloc_table(
        &mut self,
        mem: &mut impl PhysMem,
        frames: &mut impl FrameAlloc,
    ) -> Result<u32, MapError> {
        // A free quarter in an existing slab first.
        if let Some(s) = (0..MAX_SLABS).find(|&s| self.slab_frame[s] != 0 && self.slab_free[s] != 0)
        {
            let q = self.slab_free[s].trailing_zeros();
            self.slab_free[s] &= !(1 << q);
            let frame = usize::from(self.slab_frame[s] - 1);
            return Ok(mem.frame_phys(frame) + q * 1024);
        }
        let s = (0..MAX_SLABS)
            .find(|&s| self.slab_frame[s] == 0)
            .ok_or(MapError::TooManyTables)?;
        let frame = frames.alloc(0).ok_or(MapError::NoMemory)?;
        debug_assert!(frame < usize::from(u16::MAX), "frame index fits in u16");
        self.slab_frame[s] = frame as u16 + 1;
        self.slab_free[s] = 0b1110; // quarter 0 handed out now
        Ok(mem.frame_phys(frame))
    }

    fn free_table(&mut self, mem: &mut impl PhysMem, frames: &mut impl FrameAlloc, idx: usize) {
        let L1::Coarse { table_phys, .. } = arm::l1_decode(mem.l1()[idx]) else {
            return;
        };
        if self.used[idx] != 0 {
            return; // remapped since it emptied
        }
        mem.l1()[idx] = 0;
        let at = mem.l1_phys() + idx as u32 * 4;
        mem.sync(at, 4);
        let frame = mem.phys_frame(table_phys);
        let q = (table_phys % PAGE) / 1024;
        let Some(s) = (0..MAX_SLABS).find(|&s| usize::from(self.slab_frame[s]) == frame + 1) else {
            debug_assert!(false, "table not in any slab");
            return;
        };
        self.slab_free[s] |= 1 << q;
        if self.slab_free[s] == 0b1111 {
            self.slab_frame[s] = 0;
            self.slab_free[s] = 0;
            frames.free(frame);
        }
    }

    /// Moves every coarse table and section in `mva..mva + len` to `domain` (a process
    /// gaining or losing its ARM domain, see [`crate::domains`]): rewrites
    /// the first-level descriptors, syncs them and drops the TLB entries,
    /// which cache the old domain. Returns how many tables moved.
    pub fn retag(
        &mut self,
        mem: &mut impl PhysMem,
        mmu: &mut impl Mmu,
        mva: u32,
        len: u32,
        domain: u32,
    ) -> u32 {
        let mut moved = 0;
        let first = (mva >> 20) as usize;
        let count = (len as usize).div_ceil(MIB as usize);
        for idx in first..(first + count).min(4096) {
            let new = match arm::l1_decode(mem.l1()[idx]) {
                L1::Coarse {
                    table_phys,
                    domain: d,
                } if d != domain => arm::l1_coarse(table_phys, domain),
                // A section carries its domain itself (Game Mode's big
                // blocks, R363).
                L1::Section {
                    phys,
                    domain: d,
                    attrs,
                } if d != domain => arm::l1_section(phys, domain, attrs),
                _ => continue,
            };
            mem.l1()[idx] = new;
            let at = mem.l1_phys() + idx as u32 * 4;
            mem.sync(at, 4);
            moved += 1;
        }
        if moved > 0 {
            mmu.invalidate_tlb_all();
        }
        moved
    }

    /// Replaces the small page mapped at `mva` with a stored entry carrying
    /// `payload` (a compressed copy's handle), returning the physical page
    /// it held. The caller has already cleaned the page's cache lines and
    /// read its contents. `None` (and nothing changed) if `mva` isn't a
    /// mapped small page.
    pub fn store(
        &mut self,
        mem: &mut impl PhysMem,
        mmu: &mut impl Mmu,
        mva: u32,
        payload: u32,
    ) -> Option<u32> {
        let (table, i) = self.entry(mem, mva)?;
        let L2::Small { phys, .. } = arm::l2_decode(mem.l2(table)[i]) else {
            return None;
        };
        mem.l2(table)[i] = arm::l2_stored(payload);
        mem.sync(table + i as u32 * 4, 4);
        mmu.invalidate_tlb(mva & !(PAGE - 1));
        Some(phys)
    }

    /// Replaces the stored entry at `mva` with one carrying `payload`, or
    /// clears it (`payload` 0). False (and nothing changed) if the entry
    /// isn't a stored one. No TLB maintenance: a fault entry is never
    /// cached.
    pub fn replace_stored(&mut self, mem: &mut impl PhysMem, mva: u32, payload: u32) -> bool {
        let Some((table, i)) = self.entry(mem, mva) else {
            return false;
        };
        if !matches!(arm::l2_decode(mem.l2(table)[i]), L2::Stored(_)) {
            return false;
        }
        mem.l2(table)[i] = if payload == 0 {
            // Cleared: no longer a used entry (a stored one counts as used,
            // and a fault entry mapped again counts again: without this the
            // table's count stayed one too high and it was never freed).
            self.used[(mva >> 20) as usize] -= 1;
            0
        } else {
            arm::l2_stored(payload)
        };
        mem.sync(table + i as u32 * 4, 4);
        true
    }

    /// The payload stored at `mva`, if its entry is a stored one.
    pub fn stored(&self, mem: &mut impl PhysMem, mva: u32) -> Option<u32> {
        let (table, i) = self.entry(mem, mva)?;
        match arm::l2_decode(mem.l2(table)[i]) {
            L2::Stored(p) => Some(p),
            _ => None,
        }
    }

    /// Rewrites the payload of every stored entry in `mva..mva + len` that
    /// `f` maps to a new one (Game Mode's full tier: a compressed copy's
    /// frame came back elsewhere), returning how many changed. No TLB
    /// maintenance: a fault entry is never cached.
    pub fn rewrite_stored(
        &mut self,
        mem: &mut impl PhysMem,
        mva: u32,
        len: u32,
        mut f: impl FnMut(u32) -> Option<u32>,
    ) -> u32 {
        let mut n = 0;
        self.for_each_entry(mem, mva, len, |t, i, _| {
            if let L2::Stored(p) = arm::l2_decode(t[i])
                && let Some(q) = f(p)
            {
                t[i] = arm::l2_stored(q);
                n += 1;
            }
        });
        n
    }

    /// Maps `phys` at `mva` in place of its stored entry (the page came
    /// back). No TLB maintenance: a fault entry is never cached.
    pub fn restore(
        &mut self,
        mem: &mut impl PhysMem,
        mva: u32,
        phys: u32,
        attrs: Attrs,
    ) -> Result<(), MapError> {
        let (table, i) = self.entry(mem, mva).ok_or(MapError::Conflict)?;
        if !matches!(arm::l2_decode(mem.l2(table)[i]), L2::Stored(_)) {
            return Err(MapError::AlreadyMapped);
        }
        mem.l2(table)[i] = arm::l2_small(phys, attrs);
        mem.sync(table + i as u32 * 4, 4);
        Ok(())
    }

    /// Clears stored entries from `mva` towards `end`, putting their
    /// payloads in `out`, and returns how many it took and where to resume
    /// (`>= end` when done). Stops when `out` is full, so callers free each
    /// batch (which needs memory access the walk can't share) and continue:
    /// bounded, and nothing is lost.
    pub fn take_stored(
        &mut self,
        mem: &mut impl PhysMem,
        mva: u32,
        end: u32,
        out: &mut [u32],
    ) -> (usize, u32) {
        let mut n = 0;
        let mut page = mva & !(PAGE - 1);
        while page < end && n < out.len() {
            let idx = (page >> 20) as usize;
            let next_mib = (page | (MIB - 1)).wrapping_add(1);
            if let L1::Coarse { table_phys, .. } = arm::l1_decode(mem.l1()[idx]) {
                let mut changed = None;
                while page < end && page != next_mib && n < out.len() {
                    let i = ((page >> 12) & 0xFF) as usize;
                    if let L2::Stored(p) = arm::l2_decode(mem.l2(table_phys)[i]) {
                        out[n] = p;
                        n += 1;
                        mem.l2(table_phys)[i] = 0;
                        self.used[idx] -= 1;
                        changed = Some(changed.map_or((i, i), |(a, _): (usize, usize)| (a, i)));
                    }
                    page += PAGE;
                }
                if let Some((a, b)) = changed {
                    mem.sync(table_phys + a as u32 * 4, (b - a + 1) as u32 * 4);
                }
            } else {
                page = next_mib;
            }
            if page == 0 {
                return (n, u32::MAX); // wrapped past the top
            }
        }
        (n, page)
    }

    /// The coarse table and index holding `mva`'s entry.
    fn entry(&self, mem: &mut impl PhysMem, mva: u32) -> Option<(u32, usize)> {
        match arm::l1_decode(mem.l1()[(mva >> 20) as usize]) {
            L1::Coarse { table_phys, .. } => Some((table_phys, ((mva >> 12) & 0xFF) as usize)),
            _ => None,
        }
    }

    /// Frames currently holding second-level tables.
    #[must_use]
    pub fn table_frames(&self) -> usize {
        self.slab_frame.iter().filter(|&&f| f != 0).count()
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! Host fakes for [`PhysMem`] and [`Mmu`].
    use super::*;
    use std::collections::HashMap;

    /// Where the fake pretends its first-level table lives.
    pub const FAKE_L1: u32 = 0xA800_4000;

    /// RAM as a map of 4 KiB pages, based at the X51v's SDRAM address.
    pub struct Ram {
        pub l1: Box<[u32; 4096]>,
        pub pages: HashMap<u32, Box<[u32; 1024]>>,
        /// Every `sync(phys, len)` call, in order.
        pub synced: Vec<(u32, u32)>,
        /// Kernel-private pages, as bytes.
        pub bytes: HashMap<u32, Box<[u8; 4096]>>,
    }

    impl Ram {
        pub fn new() -> Self {
            Self {
                l1: Box::new([0; 4096]),
                pages: HashMap::new(),
                synced: Vec::new(),
                bytes: HashMap::new(),
            }
        }

        pub fn page(&mut self, phys: u32) -> &mut [u32; 1024] {
            self.pages
                .entry(phys & !0xFFF)
                .or_insert_with(|| Box::new([0xDEAD_BEEF; 1024]))
        }
    }

    impl PhysMem for Ram {
        fn l1(&mut self) -> &mut [u32; 4096] {
            &mut self.l1
        }
        fn l1_phys(&self) -> u32 {
            FAKE_L1
        }
        fn sync(&mut self, phys: u32, len: u32) {
            self.synced.push((phys, len));
        }
        fn l2(&mut self, phys: u32) -> &mut [u32; 256] {
            let off = ((phys & 0xFFF) / 4) as usize;
            let page = self.page(phys);
            (&mut page[off..off + 256]).try_into().unwrap()
        }
        fn frame_phys(&self, f: usize) -> u32 {
            crate::layout::RAM_PHYS + (f as u32) * 4096
        }
        fn phys_frame(&self, phys: u32) -> usize {
            ((phys - crate::layout::RAM_PHYS) / 4096) as usize
        }
        fn zero(&mut self, phys: u32) {
            self.page(phys).fill(0);
        }
        fn with_page<R>(&mut self, phys: u32, f: impl FnOnce(&mut [u8; 4096]) -> R) -> R {
            let mut bytes = [0u8; 4096];
            for (o, w) in bytes
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(self.page(phys).iter())
            {
                *o = w.to_le_bytes();
            }
            let r = f(&mut bytes);
            for (w, b) in self.page(phys).iter_mut().zip(bytes.as_chunks::<4>().0) {
                *w = u32::from_le_bytes(*b);
            }
            r
        }
        fn kernel_page(&mut self, phys: u32) -> &mut [u8; 4096] {
            self.bytes
                .entry(phys & !0xFFF)
                .or_insert_with(|| Box::new([0; 4096]))
        }
        fn copy(&mut self, dst: u32, src: u32) {
            let s = *self.page(src);
            *self.page(dst) = s;
        }
    }

    /// Records every maintenance operation in order.
    #[derive(Default)]
    pub struct Log(pub Vec<String>);

    impl Mmu for Log {
        fn clean_page(&mut self, mva: u32) {
            self.0.push(format!("clean {mva:#x}"));
        }
        fn invalidate_tlb(&mut self, mva: u32) {
            self.0.push(format!("tlb {mva:#x}"));
        }
        fn clean_all(&mut self) {
            self.0.push("clean all".into());
        }
        fn invalidate_tlb_all(&mut self) {
            self.0.push("tlb all".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Log, Ram};
    use super::*;
    use crate::arm::Ap;

    const RW: Attrs = Attrs {
        ap: Ap::UserWrite,
        cache: Cache::WriteBack,
    };
    const RO: Attrs = Attrs {
        ap: Ap::UserRead,
        cache: Cache::WriteBack,
    };

    fn setup() -> (PageTables, Ram, Frames<256>) {
        let mut f = Frames::<256>::new();
        f.add_range(0, 256).unwrap();
        (PageTables::new(), Ram::new(), f)
    }

    fn phys(f: usize) -> u32 {
        crate::layout::RAM_PHYS + f as u32 * 4096
    }

    /// Rights changed over any run of pages inside sections: exactly those
    /// pages, every address still the same memory, at every step.
    #[test]
    fn rights_change_on_exactly_the_pages_asked() {
        const KERNEL_READ: Attrs = Attrs {
            ap: Ap::UserRead,
            cache: Cache::WriteBack,
        };
        let base = 0xA810_0000u32;
        let mut r = 7u32;
        let mut next = |n: u32| {
            r = r.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (r >> 12) % n
        };
        for _ in 0..40 {
            let (mut pt, mut ram, mut fr) = setup();
            for k in 0..3 {
                let at = base + (k << 20);
                pt.map_section(&mut ram, at, at, 0, KERNEL_READ).unwrap();
            }
            let mut want = [Ap::UserRead; 768];
            for _ in 0..6 {
                let from = next(768);
                let n = 1 + next(768 - from);
                let ap = if next(2) == 0 {
                    Ap::UserWrite
                } else {
                    Ap::UserRead
                };
                pt.protect_exact(
                    &mut ram,
                    &mut fr,
                    &mut Log::default(),
                    base + from * PAGE,
                    n * PAGE,
                    ap,
                )
                .unwrap();
                want[from as usize..(from + n) as usize].fill(ap);
                for (p, w) in want.iter().enumerate() {
                    let at = base + p as u32 * PAGE + 0x24;
                    let (phys, attrs) = pt.translate(&mut ram, at).expect("still mapped");
                    assert_eq!((phys, attrs.ap), (at, *w), "page {p}");
                    assert_eq!(attrs.cache, Cache::WriteBack);
                }
            }
        }
    }

    #[test]
    fn whole_megabytes_stay_sections() {
        let (mut pt, mut ram, mut fr) = setup();
        for k in 0..2u32 {
            let at = 0xA810_0000 + (k << 20);
            pt.map_section(&mut ram, at, at, 0, RO).unwrap();
        }
        pt.protect_exact(
            &mut ram,
            &mut fr,
            &mut Log::default(),
            0xA810_0000,
            2 << 20,
            Ap::UserWrite,
        )
        .unwrap();
        assert!(pt.is_section(&mut ram, 0xA810_0000) && pt.is_section(&mut ram, 0xA820_0000));
        assert_eq!(pt.table_frames(), 0);
        assert!(
            pt.split(&mut ram, &mut fr, &mut Log::default(), 0x4000_0000)
                .is_err()
        );
    }

    #[test]
    fn a_page_is_repointed_alone_and_back() {
        let (mut pt, mut ram, mut fr) = setup();
        let (at, own) = (0xA810_0000, 0x5C00_8000);
        pt.map_section(&mut ram, at, at, 0, RO).unwrap();
        // a megabyte's first page, one inside, its last
        for page in [at, at + 0x1_3000, at + 0xF_F000] {
            let mut log = Log::default();
            let was = pt.repoint(&mut ram, &mut fr, &mut log, page, own).unwrap();
            assert_eq!(was, page);
            assert_eq!(pt.translate(&mut ram, page + 4), Some((own + 4, RO)));
            for other in (at..at + MIB).step_by(0x1000).filter(|&o| o != page) {
                assert_eq!(pt.translate(&mut ram, other), Some((other, RO)));
            }
            assert_eq!(pt.repoint(&mut ram, &mut fr, &mut log, page, was), Ok(own));
            assert_eq!(pt.translate(&mut ram, page), Some((page, RO)));
        }
        let mut log = Log::default();
        assert!(
            pt.repoint(&mut ram, &mut fr, &mut log, at + 4, own)
                .is_err()
        );
        assert!(
            pt.repoint(&mut ram, &mut fr, &mut log, at, own + 4)
                .is_err()
        );
        assert!(
            pt.repoint(&mut ram, &mut fr, &mut log, 0x4000_0000, own)
                .is_err()
        );
    }

    #[test]
    fn maps_and_translates_small_pages() {
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x0A01_0000, phys(100), 3, RW)
            .unwrap();
        assert_eq!(
            pt.translate(&mut ram, 0x0A01_0123),
            Some((phys(100) + 0x123, RW))
        );
        assert_eq!(pt.translate(&mut ram, 0x0A01_1000), None);
        // One coarse table in domain 3 for that megabyte.
        assert!(matches!(
            arm::l1_decode(ram.l1[0x0A0]),
            L1::Coarse { domain: 3, .. }
        ));
        assert_eq!(pt.table_frames(), 1);
    }

    #[test]
    fn every_descriptor_write_is_synced() {
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x0A01_3000, phys(100), 3, RW)
            .unwrap();
        let table = match arm::l1_decode(ram.l1[0x0A0]) {
            L1::Coarse { table_phys, .. } => table_phys,
            _ => unreachable!(),
        };
        assert_eq!(
            ram.synced,
            [
                (table, 1024),                         // new table zeroed
                (super::fake::FAKE_L1 + 0x0A0 * 4, 4), // L1 entry
                (table + 0x13 * 4, 4),                 // the page's entry
            ]
        );
        ram.synced.clear();
        pt.unmap(
            &mut ram,
            &mut fr,
            &mut Log::default(),
            0x0A01_3000,
            0x1000,
            |_, _| {},
        );
        assert_eq!(
            ram.synced,
            [(table + 0x13 * 4, 4), (super::fake::FAKE_L1 + 0x0A0 * 4, 4)],
            "cleared entry, then the freed table's L1 entry"
        );
    }

    #[test]
    fn never_overwrites_a_mapping() {
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x1000, phys(10), 0, RW)
            .unwrap();
        assert_eq!(
            pt.map_small(&mut ram, &mut fr, 0x1000, phys(11), 0, RW),
            Err(MapError::AlreadyMapped)
        );
        assert_eq!(pt.translate(&mut ram, 0x1000), Some((phys(10), RW)));
        assert_eq!(
            pt.map_small(&mut ram, &mut fr, 0x2000, phys(12), 1, RW),
            Err(MapError::Conflict),
            "same megabyte, other domain"
        );
        assert_eq!(
            pt.map_small(&mut ram, &mut fr, 0x2001, phys(12), 0, RW),
            Err(MapError::Misaligned)
        );
    }

    #[test]
    fn four_tables_share_one_frame() {
        let (mut pt, mut ram, mut fr) = setup();
        let before = fr.free_frames();
        for mib in 0..4u32 {
            pt.map_small(&mut ram, &mut fr, mib << 20, phys(50 + mib as usize), 0, RW)
                .unwrap();
        }
        assert_eq!(pt.table_frames(), 1);
        assert_eq!(before - fr.free_frames(), 1);
        pt.map_small(&mut ram, &mut fr, 4 << 20, phys(60), 0, RW)
            .unwrap();
        assert_eq!(pt.table_frames(), 2);
    }

    #[test]
    fn large_pages_fill_sixteen_entries() {
        let (mut pt, mut ram, mut fr) = setup();
        let p = crate::layout::RAM_PHYS + 0x10_0000;
        pt.map_large(&mut ram, &mut fr, 0x0403_0000, p, 0, RO)
            .unwrap();
        assert_eq!(pt.translate(&mut ram, 0x0403_0000), Some((p, RO)));
        assert_eq!(pt.translate(&mut ram, 0x0403_FFFC), Some((p + 0xFFFC, RO)));
        assert_eq!(pt.translate(&mut ram, 0x0404_0000), None);
        assert_eq!(
            pt.map_small(&mut ram, &mut fr, 0x0403_5000, phys(1), 0, RW),
            Err(MapError::AlreadyMapped)
        );
        assert_eq!(
            pt.map_large(&mut ram, &mut fr, 0x0403_1000, p, 0, RO),
            Err(MapError::Misaligned)
        );
    }

    #[test]
    fn unmap_cleans_while_mapped_then_clears_then_invalidates() {
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x5000, phys(7), 0, RW)
            .unwrap();
        pt.map_small(&mut ram, &mut fr, 0x6000, phys(8), 0, RW)
            .unwrap();
        let mut mmu = Log::default();
        let mut released = Vec::new();
        // `release` sees each page while the cache is clean and before the
        // TLB entry goes; the exact order matters on VIVT caches.
        pt.unmap(&mut ram, &mut fr, &mut mmu, 0x5000, 0x2000, |u, _| {
            released.push(u)
        });
        assert_eq!(
            mmu.0,
            ["clean 0x5000", "tlb 0x5000", "clean 0x6000", "tlb 0x6000"]
        );
        assert_eq!(released.len(), 2);
        assert_eq!(released[0].phys, phys(7));
        assert_eq!(pt.translate(&mut ram, 0x5000), None);
        // The megabyte emptied: its table and the slab frame are freed.
        assert_eq!(ram.l1[0], 0);
        assert_eq!(pt.table_frames(), 0);
        assert_eq!(fr.free_frames(), 256);
    }

    #[test]
    fn big_unmaps_clean_everything_once() {
        let (mut pt, mut ram, mut fr) = setup();
        for i in 0..20u32 {
            pt.map_small(&mut ram, &mut fr, i * 4096, phys(100 + i as usize), 0, RW)
                .unwrap();
        }
        let mut mmu = Log::default();
        let mut n = 0;
        pt.unmap(&mut ram, &mut fr, &mut mmu, 0, 20 * 4096, |_, _| n += 1);
        assert_eq!(n, 20);
        assert_eq!(mmu.0, ["clean all", "tlb all"]);
    }

    #[test]
    fn unmap_reports_every_piece_of_a_large_page() {
        let (mut pt, mut ram, mut fr) = setup();
        let p = crate::layout::RAM_PHYS + 0x20_0000;
        pt.map_large(&mut ram, &mut fr, 0x0001_0000, p, 0, RW)
            .unwrap();
        let mut got = Vec::new();
        pt.unmap(
            &mut ram,
            &mut fr,
            &mut Log::default(),
            0x0001_0000,
            0x1_0000,
            |u, _| {
                got.push(u.phys);
            },
        );
        assert_eq!(got.len(), 16);
        assert_eq!(got[1], p + 0x1000);
        assert_eq!(pt.table_frames(), 0);
    }

    #[test]
    fn a_large_page_never_lands_on_small_pages() {
        // One small page inside the 64 KiB: the large page is refused and
        // the small one stays as it was.
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x1_3000, phys(5), 0, RW)
            .unwrap();
        let p = crate::layout::RAM_PHYS + 0x20_0000;
        assert_eq!(
            pt.map_large(&mut ram, &mut fr, 0x1_0000, p, 0, RW),
            Err(MapError::AlreadyMapped)
        );
        assert_eq!(pt.translate(&mut ram, 0x1_3000), Some((phys(5), RW)));
        assert_eq!(pt.translate(&mut ram, 0x1_0000), None);
    }

    #[test]
    #[should_panic(expected = "unmapped whole")]
    fn half_a_large_page_cannot_be_unmapped() {
        let (mut pt, mut ram, mut fr) = setup();
        let p = crate::layout::RAM_PHYS + 0x20_0000;
        pt.map_large(&mut ram, &mut fr, 0x0001_0000, p, 0, RW)
            .unwrap();
        pt.unmap(
            &mut ram,
            &mut fr,
            &mut Log::default(),
            0x0001_8000,
            0x8000,
            |_, _| {},
        );
    }

    #[test]
    fn protect_rewrites_attributes_and_invalidates() {
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x3000, phys(3), 0, RW)
            .unwrap();
        let mut mmu = Log::default();
        assert_eq!(
            pt.protect(&mut ram, &mut mmu, 0x3000, 0x2000, Ap::UserRead),
            1
        );
        assert_eq!(pt.translate(&mut ram, 0x3000), Some((phys(3), RO)));
        assert_eq!(mmu.0, ["tlb 0x3000"]);
        // Already read-only: nothing to do.
        assert_eq!(
            pt.protect(&mut ram, &mut mmu, 0x3000, 0x1000, Ap::UserRead),
            0
        );
    }

    #[test]
    fn protect_keeps_the_cache_policy() {
        let (mut pt, mut ram, mut fr) = setup();
        let dev = Attrs {
            ap: Ap::UserWrite,
            cache: Cache::Device,
        };
        pt.map_small(&mut ram, &mut fr, 0x7000, 0x4000_0000, 0, dev)
            .unwrap();
        pt.protect(&mut ram, &mut Log::default(), 0x7000, 0x1000, Ap::UserRead);
        let (_, attrs) = pt.translate(&mut ram, 0x7000).unwrap();
        assert_eq!(attrs.cache, Cache::Device, "device memory stays uncached");
        assert_eq!(attrs.ap, Ap::UserRead);
    }

    #[test]
    fn retag_moves_a_slot_to_another_domain() {
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x0A01_0000, phys(1), 3, RW)
            .unwrap();
        pt.map_small(&mut ram, &mut fr, 0x0A20_0000, phys(2), 3, RW)
            .unwrap();
        pt.map_small(&mut ram, &mut fr, 0x0C00_0000, phys(3), 4, RW)
            .unwrap(); // next slot
        let mut mmu = Log::default();
        assert_eq!(pt.retag(&mut ram, &mut mmu, 0x0A00_0000, 32 << 20, 15), 2);
        assert!(matches!(
            arm::l1_decode(ram.l1[0x0A0]),
            L1::Coarse { domain: 15, .. }
        ));
        assert!(matches!(
            arm::l1_decode(ram.l1[0x0A2]),
            L1::Coarse { domain: 15, .. }
        ));
        assert!(
            matches!(arm::l1_decode(ram.l1[0x0C0]), L1::Coarse { domain: 4, .. }),
            "other slot untouched"
        );
        assert_eq!(mmu.0, ["tlb all"]);
        // Mappings survive, and new ones in that megabyte use the new domain.
        assert_eq!(pt.translate(&mut ram, 0x0A01_0000), Some((phys(1), RW)));
        pt.map_small(&mut ram, &mut fr, 0x0A01_1000, phys(4), 15, RW)
            .unwrap();
        // Nothing to move: no TLB flush.
        mmu.0.clear();
        assert_eq!(pt.retag(&mut ram, &mut mmu, 0x0A00_0000, 32 << 20, 15), 0);
        assert!(mmu.0.is_empty());
    }

    #[test]
    fn stored_entries_replace_and_restore_mappings() {
        let (mut pt, mut ram, mut fr) = setup();
        pt.map_small(&mut ram, &mut fr, 0x5000, phys(9), 0, RW)
            .unwrap();
        let mut mmu = Log::default();
        assert_eq!(pt.store(&mut ram, &mut mmu, 0x5000, 0x77), Some(phys(9)));
        assert_eq!(mmu.0, ["tlb 0x5000"]);
        assert_eq!(pt.translate(&mut ram, 0x5000), None, "faults now");
        assert_eq!(pt.stored(&mut ram, 0x5000), Some(0x77));
        assert_eq!(
            pt.store(&mut ram, &mut mmu, 0x5000, 0x78),
            None,
            "not mapped"
        );
        assert_eq!(
            pt.map_small(&mut ram, &mut fr, 0x5000, phys(10), 0, RW),
            Err(MapError::AlreadyMapped),
            "a stored entry isn't free"
        );
        pt.restore(&mut ram, 0x5000, phys(10), RW).unwrap();
        assert_eq!(pt.translate(&mut ram, 0x5000), Some((phys(10), RW)));
        assert_eq!(pt.stored(&mut ram, 0x5000), None);
    }

    #[test]
    fn take_stored_drains_in_bounded_batches() {
        let (mut pt, mut ram, mut fr) = setup();
        let mut mmu = Log::default();
        // 300 stored pages across two megabytes, one ordinary mapping.
        for k in 0..300u32 {
            let mva = 0x0010_0000 + k * 4096;
            pt.map_small(&mut ram, &mut fr, mva, phys(20), 0, RW)
                .unwrap();
            pt.store(&mut ram, &mut mmu, mva, k + 1).unwrap();
        }
        pt.map_small(&mut ram, &mut fr, 0x0030_0000, phys(21), 0, RW)
            .unwrap();
        let mut got = Vec::new();
        let mut buf = [0u32; 64];
        let (mut at, end) = (0x0010_0000, 0x0040_0000);
        while at < end {
            let (n, next) = pt.take_stored(&mut ram, at, end, &mut buf);
            assert!(n <= 64);
            got.extend_from_slice(&buf[..n]);
            at = next;
        }
        assert_eq!(
            got,
            (1..=300).collect::<Vec<_>>(),
            "every payload, in order, once"
        );
        assert_eq!(pt.stored(&mut ram, 0x0010_0000), None);
        assert_eq!(
            pt.translate(&mut ram, 0x0030_0000),
            Some((phys(21), RW)),
            "mapping untouched"
        );
        // The emptied tables are freed by the normal unmap.
        pt.unmap(
            &mut ram,
            &mut fr,
            &mut mmu,
            0x0010_0000,
            0x0030_0000,
            |_, _| {},
        );
        pt.unmap(&mut ram, &mut fr, &mut mmu, 0x0030_0000, 0x1000, |_, _| {});
        assert_eq!(pt.table_frames(), 0);
    }

    #[test]
    fn sections_for_the_kernel_direct_map() {
        let (mut pt, mut ram, _) = setup();
        let k = Attrs {
            ap: Ap::Kernel,
            cache: Cache::WriteBack,
        };
        pt.map_section(&mut ram, 0x8000_0000, 0xA800_0000, 0, k)
            .unwrap();
        assert_eq!(pt.translate(&mut ram, 0x8001_2345), Some((0xA801_2345, k)));
        assert_eq!(
            pt.map_section(&mut ram, 0x8000_0000, 0xA810_0000, 0, k),
            Err(MapError::AlreadyMapped)
        );
        assert_eq!(
            pt.map_small(
                &mut ram,
                &mut Frames::<4>::new(),
                0x8000_1000,
                phys(1),
                0,
                k
            ),
            Err(MapError::Conflict)
        );
    }

    #[test]
    fn sections_and_pages_switch_between_the_write_back_policies_only() {
        let (mut pt, mut ram, mut fr) = setup();
        let wb = Attrs {
            ap: Ap::UserWrite,
            cache: Cache::WriteBack,
        };
        let dev = Attrs {
            cache: Cache::Device,
            ..wb
        };
        let wa = Attrs {
            cache: Cache::WriteAllocate,
            ..wb
        };
        // Three sections, a device section, then a megabyte of pages.
        for k in 0..3 {
            pt.map_section(
                &mut ram,
                0x7800_0000 + k * MIB,
                0xA810_0000 + k * MIB,
                5,
                wb,
            )
            .unwrap();
        }
        pt.map_section(&mut ram, 0x7830_0000, 0x4000_0000, 5, dev)
            .unwrap();
        pt.map_small(&mut ram, &mut fr, 0x7840_0000, phys(9), 5, wb)
            .unwrap();
        // A device page beside it, which no policy switch may touch.
        pt.map_small(&mut ram, &mut fr, 0x7840_1000, phys(10), 5, dev)
            .unwrap();
        let mut mmu = Log::default();
        // Not a write-back policy: refused, nothing changed.
        for c in [Cache::Device, Cache::WriteCombine] {
            assert_eq!(
                pt.set_cache(&mut ram, &mut mmu, 0x7800_0000, 5 * MIB, c),
                None
            );
        }
        assert!(mmu.0.is_empty());
        // The range's first megabyte is cut short (only wholly inside
        // sections change): 0x7800_1000.. covers sections 1 and 2, and the
        // page (an extended small page with X).
        assert_eq!(
            pt.set_cache(
                &mut ram,
                &mut mmu,
                0x7800_1000,
                5 * MIB - 0x1000,
                Cache::WriteAllocate
            ),
            Some(3)
        );
        assert_eq!(mmu.0, ["tlb all"]);
        assert_eq!(pt.translate(&mut ram, 0x7800_0000), Some((0xA810_0000, wb)));
        assert_eq!(pt.translate(&mut ram, 0x7810_0004), Some((0xA820_0004, wa)));
        assert_eq!(pt.translate(&mut ram, 0x7820_0000), Some((0xA830_0000, wa)));
        assert_eq!(ram.l1[0x782] & arm::SECTION_X, arm::SECTION_X);
        // The device section is left alone; the page allocates.
        assert_eq!(
            pt.translate(&mut ram, 0x7830_0000),
            Some((0x4000_0000, dev))
        );
        assert_eq!(pt.translate(&mut ram, 0x7840_0000), Some((phys(9), wa)));
        assert_eq!(pt.translate(&mut ram, 0x7840_1000), Some((phys(10), dev)));
        // Again: nothing to do. Then back to write-back, all three (two
        // sections and the page).
        assert_eq!(
            pt.set_cache(
                &mut ram,
                &mut mmu,
                0x7810_0000,
                2 * MIB,
                Cache::WriteAllocate
            ),
            Some(0)
        );
        assert_eq!(
            pt.set_cache(&mut ram, &mut mmu, 0x7800_0000, 5 * MIB, Cache::WriteBack),
            Some(3)
        );
        assert_eq!(ram.l1[0x782] & arm::SECTION_X, 0);
        assert_eq!(pt.translate(&mut ram, 0x7840_0000), Some((phys(9), wb)));
        assert_eq!(pt.translate(&mut ram, 0x7840_1000), Some((phys(10), dev)));
        // A range to the top of the address space ends (no wrap).
        assert_eq!(
            pt.set_cache(&mut ram, &mut mmu, 0xFFF0_0000, MIB, Cache::WriteBack),
            Some(0)
        );
    }

    #[test]
    fn out_of_memory_is_reported() {
        let mut pt = PageTables::new();
        let mut ram = Ram::new();
        let mut none = Frames::<4>::new(); // no frames added
        assert_eq!(
            pt.map_small(&mut ram, &mut none, 0, phys(1), 0, RW),
            Err(MapError::NoMemory)
        );
    }
}
