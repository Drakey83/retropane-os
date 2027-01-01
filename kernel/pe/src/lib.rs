//! PE/COFF images for the loader (ADR-0009): parsing, laying out the image
//! view page by page, and relocating each page as it's filled.
//!
//! Format facts are from Microsoft's public "PE Format" specification. WM5
//! and WM6.x binaries are PE32 with machine `0x01C2` (ARM with Thumb
//! interworking, "ARMV4I") or `0x01C0` (ARM).
//!
//! The loader never copies a whole image. It describes the image as it lies
//! in memory (the *image view*: headers, then each section at its RVA, zero
//! fill elsewhere), and the page cache fills one view page at a time with
//! [`Image::fill_page`], reading only the file ranges that page needs, then
//! applies that page's base relocations with [`Relocations::apply`] (PE
//! groups relocations by 4 KiB page, which makes this cheap). Pages nobody
//! touches are never read or relocated.
//!
//! Every input is untrusted: malformed images give an [`Error`], never a
//! panic or an out-of-bounds access.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// Page size of the image view.
pub const PAGE: u32 = 4096;

/// Largest image (`SizeOfImage`) accepted: a process slot, 32 MiB, the most
/// any Windows CE 5 process could map. Every RVA and size validated against
/// it stays far from `u32::MAX`, so arithmetic on them can't overflow;
/// values read from inside the image (import and export tables) are
/// checked where they're used.
pub const MAX_IMAGE: u32 = 32 << 20;

/// `IMAGE_FILE_MACHINE_ARM`.
pub const MACHINE_ARM: u16 = 0x01C0;
/// `IMAGE_FILE_MACHINE_THUMB` (ARM with Thumb interworking: WM's ARMV4I).
pub const MACHINE_THUMB: u16 = 0x01C2;

/// Most sections an image may have (bounded, ADR-0005 rule 9). Measured, not
/// the PE format's 96: of about 1,600 Windows Mobile images the most is 18
/// (`THPS2.exe`, whose maths routines each have one of their own); a slot
/// costs 28 bytes wherever a parsed image is held.
pub const MAX_SECTIONS: usize = 24;

/// Why an image was refused.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Error {
    /// Shorter than its headers say.
    Truncated,
    /// No `MZ` / `PE\0\0` signature.
    NotPe,
    /// Not PE32 (`0x10B`) or not an ARM machine.
    Unsupported,
    /// More than [`MAX_SECTIONS`] sections.
    TooManySections,
    /// A section or directory lies outside the image or overlaps wrongly.
    BadLayout,
    /// A base relocation type the loader doesn't implement.
    BadRelocation,
}

impl Error {
    /// A short name for logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Error::Truncated => "truncated",
            Error::NotPe => "not PE",
            Error::Unsupported => "unsupported",
            Error::TooManySections => "too many sections",
            Error::BadLayout => "bad layout",
            Error::BadRelocation => "bad relocation",
        }
    }
}

fn u16_at(b: &[u8], off: usize) -> Result<u16, Error> {
    let s = b.get(off..off + 2).ok_or(Error::Truncated)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], off: usize) -> Result<u32, Error> {
    let s = b.get(off..off + 4).ok_or(Error::Truncated)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Section characteristics bits.
pub mod scn {
    /// Contains code.
    pub const CODE: u32 = 0x0000_0020;
    /// Uninitialised data.
    pub const UNINIT: u32 = 0x0000_0080;
    /// Shared between processes.
    pub const SHARED: u32 = 0x1000_0000;
    /// Executable.
    pub const EXECUTE: u32 = 0x2000_0000;
    /// Readable.
    pub const READ: u32 = 0x4000_0000;
    /// Writable.
    pub const WRITE: u32 = 0x8000_0000;
}

/// One section.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(test, derive(Debug))]
pub struct Section {
    /// Name (up to 8 bytes, NUL padded).
    pub name: [u8; 8],
    /// Size in memory.
    pub virtual_size: u32,
    /// Address relative to the image base.
    pub rva: u32,
    /// Bytes stored in the file (the rest of `virtual_size` is zero).
    pub raw_size: u32,
    /// Where the stored bytes start in the file.
    pub raw_offset: u32,
    /// [`scn`] bits.
    pub characteristics: u32,
}

impl Section {
    /// Size in memory (some linkers leave `virtual_size` 0: use the raw size).
    #[must_use]
    pub fn mem_size(&self) -> u32 {
        if self.virtual_size == 0 {
            self.raw_size
        } else {
            self.virtual_size
        }
    }
}

/// A data directory entry.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(test, derive(Debug))]
pub struct Dir {
    /// Relative virtual address.
    pub rva: u32,
    /// Size in bytes.
    pub size: u32,
}

/// Data directory indices.
pub mod dir {
    /// Exports.
    pub const EXPORT: usize = 0;
    /// Imports.
    pub const IMPORT: usize = 1;
    /// The signature. Its "RVA" is an offset in the file: it is never loaded.
    pub const SECURITY: usize = 4;
    /// Base relocations.
    pub const BASERELOC: usize = 5;
}

/// A parsed image (from its headers alone).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Image {
    /// Machine type ([`MACHINE_ARM`] or [`MACHINE_THUMB`]).
    pub machine: u16,
    /// COFF characteristics (`0x2000` = DLL, `0x0001` = relocations stripped).
    pub characteristics: u16,
    /// Entry point RVA (0 for resource-only DLLs).
    pub entry: u32,
    /// Preferred load address.
    pub image_base: u32,
    /// Size of the image in memory.
    pub image_size: u32,
    /// Size of the headers in the file (also mapped at the base).
    pub header_size: u32,
    /// Section alignment in memory.
    pub section_alignment: u32,
    /// Subsystem (9 = Windows CE GUI).
    pub subsystem: u16,
    /// Data directories (missing ones are zero).
    pub dirs: [Dir; 16],
    sections: [Section; MAX_SECTIONS],
    count: usize,
}

impl Image {
    /// Parses the headers. `headers` must hold at least the DOS header, PE
    /// headers and section table (the first `SizeOfHeaders` bytes always do).
    pub fn parse(headers: &[u8]) -> Result<Self, Error> {
        let mut img = Self::EMPTY;
        img.parse_into(headers)?;
        Ok(img)
    }

    /// No image: what [`parse_into`](Self:parse_into) fills.
    pub const EMPTY: Self = Self {
        machine: 0,
        characteristics: 0,
        entry: 0,
        image_base: 0,
        image_size: 0,
        header_size: 0,
        section_alignment: 0,
        subsystem: 0,
        dirs: [Dir { rva: 0, size: 0 }; 16],
        sections: [Section {
            name: [0; 8],
            virtual_size: 0,
            rva: 0,
            raw_size: 0,
            raw_offset: 0,
            characteristics: 0,
        }; MAX_SECTIONS],
        count: 0,
    };

    /// [`parse`](Self:parse) into a place the caller has, for a thread with
    /// little stack: the headers are written once, where they stay. By value
    /// they are copied on the way out, four copies deep in a page fault, and
    /// each section slot costs every one of them (24 slots for 16 took 896
    /// bytes of a 4 KB kernel stack, 2026-12-26). After an error what is
    /// here is no image.
    ///
    /// # Errors
    /// As [`parse`](Self:parse).
    pub fn parse_into(&mut self, headers: &[u8]) -> Result<(), Error> {
        self.count = 0;
        if headers.get(0..2) != Some(b"MZ") {
            return Err(Error::NotPe);
        }
        let pe = u32_at(headers, 0x3C)? as usize;
        match headers.get(pe..pe.saturating_add(4)) {
            None => return Err(Error::Truncated),
            Some(sig) if sig != b"PE\0\0" => return Err(Error::NotPe),
            Some(_) => {}
        }
        let coff = pe + 4;
        let machine = u16_at(headers, coff)?;
        let count = usize::from(u16_at(headers, coff + 2)?);
        let opt_size = usize::from(u16_at(headers, coff + 16)?);
        let characteristics = u16_at(headers, coff + 18)?;
        let opt = coff + 20;
        if u16_at(headers, opt)? != 0x10B || !matches!(machine, MACHINE_ARM | MACHINE_THUMB) {
            return Err(Error::Unsupported);
        }
        if count > MAX_SECTIONS {
            return Err(Error::TooManySections);
        }
        let ndirs = (u32_at(headers, opt + 92)? as usize).min(16);
        if opt_size < 96 + ndirs * 8 {
            return Err(Error::BadLayout);
        }
        for (i, d) in self.dirs.iter_mut().enumerate() {
            *d = if i < ndirs {
                Dir {
                    rva: u32_at(headers, opt + 96 + i * 8)?,
                    size: u32_at(headers, opt + 100 + i * 8)?,
                }
            } else {
                Dir::default()
            };
        }
        self.machine = machine;
        self.characteristics = characteristics;
        self.entry = u32_at(headers, opt + 16)?;
        self.image_base = u32_at(headers, opt + 28)?;
        self.section_alignment = u32_at(headers, opt + 32)?;
        self.image_size = u32_at(headers, opt + 56)?;
        self.header_size = u32_at(headers, opt + 60)?;
        self.subsystem = u16_at(headers, opt + 68)?;
        let table = opt + opt_size;
        let mut kept = 0;
        for i in 0..count {
            let at = table + i * 40;
            let raw = headers.get(at..at + 40).ok_or(Error::Truncated)?;
            let mut name = [0u8; 8];
            name.copy_from_slice(&raw[..8]);
            let s = Section {
                name,
                virtual_size: u32_at(raw, 8)?,
                rva: u32_at(raw, 12)?,
                raw_size: u32_at(raw, 16)?,
                raw_offset: u32_at(raw, 20)?,
                characteristics: u32_at(raw, 36)?,
            };
            // (one of no bytes is nowhere: a packer leaves its place at 0,
            // before the others, and Windows CE loads the program)
            if s.virtual_size != 0 || s.raw_size != 0 {
                self.sections[kept] = s;
                kept += 1;
            }
        }
        // (the slots past them as `EMPTY` has them, whatever was here)
        self.sections[kept..].fill(Section::default());
        self.count = kept;
        let valid = self.validate();
        if valid.is_err() {
            self.count = 0;
        }
        valid
    }

    fn validate(&self) -> Result<(), Error> {
        if self.image_size == 0 || self.image_size > MAX_IMAGE || self.header_size > self.image_size
        {
            return Err(Error::BadLayout);
        }
        let view_end = self.view_end();
        let mut prev_end = self.header_size;
        for s in self.sections() {
            let end = s.rva.checked_add(s.mem_size()).ok_or(Error::BadLayout)?;
            // Sections must ascend without overlapping and fit the image.
            if s.rva < prev_end || end > view_end {
                return Err(Error::BadLayout);
            }
            s.raw_offset
                .checked_add(s.raw_size)
                .ok_or(Error::BadLayout)?;
            prev_end = end;
        }
        for (i, d) in self.dirs.iter().enumerate() {
            // (a signature lies past the sections in the file, so past the
            // view of an image with little zeroed RAM: `rsaenh.dll`)
            if d.size != 0 && i != dir::SECURITY {
                let end = d.rva.checked_add(d.size).ok_or(Error::BadLayout)?;
                if end > view_end {
                    return Err(Error::BadLayout);
                }
            }
        }
        Ok(())
    }

    /// The end of the image view: the image's size in whole pages (at most
    /// [`MAX_IMAGE`], which `parse` checks).
    fn view_end(&self) -> u32 {
        self.pages() * PAGE
    }

    /// The sections, in address order.
    pub fn sections(&self) -> impl Iterator<Item = &Section> {
        self.sections[..self.count].iter()
    }

    /// Whether this is a DLL.
    #[must_use]
    pub fn is_dll(&self) -> bool {
        self.characteristics & 0x2000 != 0
    }

    /// Number of pages in the image view.
    #[must_use]
    pub fn pages(&self) -> u32 {
        self.image_size.div_ceil(PAGE)
    }

    /// Fills `out` with view page `page` (its RVA is `page * PAGE`), not yet
    /// relocated. `read(file_offset, buf)` reads from the image file.
    pub fn fill_page<E>(
        &self,
        page: u32,
        out: &mut [u8; PAGE as usize],
        read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    ) -> Result<(), FillError<E>> {
        if page >= self.pages() {
            return Err(FillError::Image(Error::BadLayout));
        }
        self.read_view(page * PAGE, out, read)
    }

    /// Reads `out.len()` bytes of the image view from `rva`, unrelocated:
    /// zero, then the headers and every section's file bytes that fall in
    /// the range. Past the end of the image reads as zero.
    pub fn read_view<E>(
        &self,
        rva: u32,
        out: &mut [u8],
        mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    ) -> Result<(), FillError<E>> {
        out.fill(0);
        let lo = rva;
        let hi = rva
            .checked_add(out.len() as u32)
            .ok_or(FillError::Image(Error::BadLayout))?;
        // The headers occupy RVA 0..header_size, from file offset 0.
        let pieces = core::iter::once((0, self.header_size, 0)).chain(
            self.sections()
                .filter(|s| s.characteristics & scn::UNINIT == 0)
                .map(|s| (s.rva, s.raw_size.min(s.mem_size()), s.raw_offset)),
        );
        for (rva, len, file) in pieces {
            let (a, b) = (rva.max(lo), (rva + len).min(hi));
            if a < b {
                let dst = &mut out[(a - lo) as usize..(b - lo) as usize];
                read(file + (a - rva), dst).map_err(FillError::Read)?;
            }
        }
        Ok(())
    }

    /// Where the file's bytes `bytes`, from file offset `at`, lie in the
    /// image view: `put` gets each part's RVA and its bytes
    /// ([`read_view`](Self:read_view) the other way round, for a file that
    /// comes in order and is kept nowhere but in the view).
    pub fn lay(&self, at: u32, bytes: &[u8], mut put: impl FnMut(u32, &[u8])) {
        let (lo, hi) = (u64::from(at), u64::from(at) + bytes.len() as u64);
        let pieces = core::iter::once((0, self.header_size, 0)).chain(
            self.sections()
                .filter(|s| s.characteristics & scn::UNINIT == 0)
                .map(|s| (s.rva, s.raw_size.min(s.mem_size()), s.raw_offset)),
        );
        for (rva, len, file) in pieces {
            let file = u64::from(file);
            let (a, b) = (file.max(lo), (file + u64::from(len)).min(hi));
            if a < b
                && let Some(to) = rva.checked_add((a - file) as u32)
            {
                put(to, &bytes[(a - lo) as usize..(b - lo) as usize]);
            }
        }
    }

    /// Fills view page `page` and applies its base relocations: the page as
    /// it reads at a load address `delta` above the preferred base. The
    /// four bytes either side, for values straddling the page's edges, are
    /// read from the view too, so pages load in any order and alone.
    pub fn load_page<E>(
        &self,
        page: u32,
        out: &mut [u8; PAGE as usize],
        relocs: &Relocations<'_>,
        delta: u32,
        mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    ) -> Result<(), FillError<E>> {
        self.fill_page(page, out, &mut read)?;
        if delta != 0 {
            let (mut prev, mut next) = ([0u8; 4], [0u8; 4]);
            if page > 0 {
                self.read_view(page * PAGE - 4, &mut prev, &mut read)?;
            }
            self.read_view((page + 1) * PAGE, &mut next, &mut read)?;
            relocs.apply(page, out, prev, next, delta);
        }
        Ok(())
    }

    /// Whether any view page would be both writable and executable. The
    /// loader refuses such images (W^X): code can't be rewritten, and
    /// written data can't run.
    #[must_use]
    pub fn writable_code(&self) -> bool {
        (0..self.pages()).any(|p| self.page_protection(p).is_some_and(|q| q.write && q.exec))
    }

    /// The memory protection of view page `page`: the union of everything
    /// that lies in it (headers are read-only). `None` for a page no section
    /// covers (it stays unmapped: a guard).
    #[must_use]
    pub fn page_protection(&self, page: u32) -> Option<Protection> {
        if page >= self.pages() {
            return None; // past the image: unmapped
        }
        let lo = page * PAGE;
        let hi = lo + PAGE;
        let mut p: Option<Protection> = (lo < self.header_size).then_some(Protection::default());
        for s in self.sections() {
            let end = s.rva + s.mem_size().max(1);
            if s.rva < hi && end > lo {
                let q = p.get_or_insert_with(Protection::default);
                let c = s.characteristics;
                q.write |= c & scn::WRITE != 0;
                q.exec |= c & (scn::EXECUTE | scn::CODE) != 0;
                q.shared |= c & scn::SHARED != 0;
            }
        }
        p
    }
}

/// A page's protection in the image view.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(test, derive(Debug))]
pub struct Protection {
    /// Writable (private copy-on-write, unless `shared`).
    pub write: bool,
    /// Executable.
    pub exec: bool,
    /// Writes are shared by all processes (`IMAGE_SCN_MEM_SHARED`).
    pub shared: bool,
}

/// Why a page couldn't be filled.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum FillError<E> {
    /// The image is malformed.
    Image(Error),
    /// Reading the file failed.
    Read(E),
}

/// An image's base relocations, indexed by page.
///
/// PE groups relocations into blocks of one 4 KiB page each, so relocating a
/// page needs only its own block, plus the previous page's for a 32-bit
/// value that straddles the boundary.
pub struct Relocations<'a> {
    data: &'a [u8],
}

/// `IMAGE_REL_BASED_ABSOLUTE`: padding.
const REL_ABSOLUTE: u16 = 0;
/// `IMAGE_REL_BASED_HIGHLOW`: add the delta to a 32-bit value.
const REL_HIGHLOW: u16 = 3;

impl<'a> Relocations<'a> {
    /// The relocation directory's contents (read from the image view).
    /// Checks every block's framing and every entry's type up front, so
    /// [`apply`](Self:apply) can't meet anything it doesn't understand.
    pub fn new(data: &'a [u8]) -> Result<Self, Error> {
        let r = Self { data };
        let mut prev_page = None;
        for block in r.blocks() {
            let (page_rva, entries) = block?;
            if !page_rva.is_multiple_of(PAGE) || prev_page.is_some_and(|p| page_rva <= p) {
                return Err(Error::BadLayout);
            }
            prev_page = Some(page_rva);
            for e in entries.as_chunks::<2>().0 {
                let e = u16::from_le_bytes([e[0], e[1]]);
                if !matches!(e >> 12, REL_ABSOLUTE | REL_HIGHLOW) {
                    return Err(Error::BadRelocation);
                }
            }
        }
        Ok(r)
    }

    fn blocks(&self) -> impl Iterator<Item = Result<(u32, &'a [u8]), Error>> {
        let data = self.data;
        let mut at = 0usize;
        core::iter::from_fn(move || {
            if at + 8 > data.len() {
                return None;
            }
            let page = u32_at(data, at).ok()?;
            let size = u32_at(data, at + 4).ok()? as usize;
            if size == 0 && page == 0 {
                return None; // zero padding after the last block
            }
            if size < 8 || !size.is_multiple_of(2) || at + size > data.len() {
                at = data.len();
                return Some(Err(Error::BadLayout));
            }
            let entries = &data[at + 8..at + size];
            at += size;
            Some(Ok((page, entries)))
        })
    }

    fn block_for(&self, page_rva: u32) -> Option<&'a [u8]> {
        self.blocks()
            .flatten()
            .find(|&(p, _)| p == page_rva)
            .map(|(_, e)| e)
    }

    /// Adds `delta` to every 32-bit value the table lists in `view`, the
    /// image's whole view laid out from RVA 0 (a loader that has the view
    /// in one piece, unlike [`apply`](Self:apply)'s a page at a time: no
    /// edge bytes to carry, each value is read and written where it lies).
    /// A value's bytes past the view's end read as zero and aren't written,
    /// as the page way has them: the two give the same bytes.
    pub fn apply_view(&self, view: &mut [u8], delta: u32) {
        if delta == 0 {
            return;
        }
        for (page_rva, entries) in self.blocks().flatten() {
            for e in entries.as_chunks::<2>().0 {
                let e = u16::from_le_bytes([e[0], e[1]]);
                if e >> 12 != REL_HIGHLOW {
                    continue;
                }
                let Some(at) = (page_rva as usize).checked_add(usize::from(e & 0xFFF)) else {
                    continue;
                };
                let mut v = [0u8; 4];
                for (i, b) in v.iter_mut().enumerate() {
                    *b = at
                        .checked_add(i)
                        .and_then(|k| view.get(k))
                        .copied()
                        .unwrap_or(0);
                }
                let fixed = u32::from_le_bytes(v).wrapping_add(delta).to_le_bytes();
                for (i, b) in fixed.iter().enumerate() {
                    if let Some(o) = at.checked_add(i).and_then(|k| view.get_mut(k)) {
                        *o = *b;
                    }
                }
            }
        }
    }

    /// Adds `delta` (load address minus preferred base) to every 32-bit
    /// value in view page `page`, given the page's bytes in `out`. A value
    /// that straddles into the next page has its first bytes here: they're
    /// relocated using `next` (the next page's first 4 bytes, as filled) for
    /// the carry; a value straddling in from the previous page gets its top
    /// bytes fixed the same way. Each page is relocated independently, so
    /// pages can be filled in any order.
    pub fn apply(
        &self,
        page: u32,
        out: &mut [u8; PAGE as usize],
        prev: [u8; 4],
        next: [u8; 4],
        delta: u32,
    ) {
        if delta == 0 {
            return;
        }
        // No page this far out has relocations (blocks are found by RVA).
        let Some(rva) = page.checked_mul(PAGE) else {
            return;
        };
        if let Some(entries) = self.block_for(rva) {
            for e in entries.as_chunks::<2>().0 {
                let e = u16::from_le_bytes([e[0], e[1]]);
                if e >> 12 != REL_HIGHLOW {
                    continue;
                }
                let off = usize::from(e & 0xFFF);
                // The value's four bytes: the ones in this page plus, past the
                // end, the next page's.
                let mut v = [0u8; 4];
                for (i, b) in v.iter_mut().enumerate() {
                    *b = if off + i < PAGE as usize {
                        out[off + i]
                    } else {
                        next[off + i - PAGE as usize]
                    };
                }
                let fixed = u32::from_le_bytes(v).wrapping_add(delta).to_le_bytes();
                for (i, b) in fixed.iter().enumerate() {
                    if off + i < PAGE as usize {
                        out[off + i] = *b;
                    }
                }
            }
        }
        // A value from the previous page's block that ends in this page.
        if page > 0
            && let Some(entries) = self.block_for(rva - PAGE)
        {
            for e in entries.as_chunks::<2>().0 {
                let e = u16::from_le_bytes([e[0], e[1]]);
                let off = usize::from(e & 0xFFF);
                if e >> 12 != REL_HIGHLOW || off + 4 <= PAGE as usize {
                    continue;
                }
                let head = PAGE as usize - off; // bytes in the previous page
                let mut v = [0u8; 4];
                v[..head].copy_from_slice(&prev[4 - head..]);
                v[head..].copy_from_slice(&out[..4 - head]);
                let fixed = u32::from_le_bytes(v).wrapping_add(delta).to_le_bytes();
                out[..4 - head].copy_from_slice(&fixed[head..]);
            }
        }
    }
}

/// One imported function.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Import<'a> {
    /// By ordinal (many CE apps import `coredll` this way).
    Ordinal(u16),
    /// By name, with the exporter's hint index.
    Name {
        /// Where to start looking in the exporter's name table.
        hint: u16,
        /// The name (ASCII, without the NUL).
        name: &'a [u8],
    },
}

/// Longest DLL or function name the loader accepts, its NUL included: C++
/// names carry their types (MFC's reach 71 characters in the ROM's
/// `olece300.dll`).
pub const MAX_NAME: usize = 128;

/// Calls `f(dll, import, iat_rva)` for every imported function, where
/// `iat_rva` is the import address table slot the loader fills with the
/// function's address. `read(rva, buf)` reads the image view (unrelocated is
/// fine: import tables hold RVAs, never absolute addresses).
///
/// Uses the import lookup table when present and the IAT otherwise (CE
/// linkers often leave the lookup table out). Bounded: at most 64 DLLs and
/// 4096 functions per DLL, or [`Error::BadLayout`].
pub fn for_each_import<E>(
    img: &Image,
    mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    mut f: impl FnMut(&[u8], Import<'_>, u32),
) -> Result<(), FillError<E>> {
    let d = img.dirs[dir::IMPORT];
    if d.size == 0 {
        return Ok(());
    }
    for i in 0..64u32 {
        // `d` was validated (inside the image); the RVAs read from it below
        // are anything, so every sum on them is checked.
        let at = d.rva + i * 20;
        let lookup = view_u32(img, at, &mut read)?;
        let name_rva = view_u32(img, at + 12, &mut read)?;
        let iat = view_u32(img, at + 16, &mut read)?;
        if lookup == 0 && name_rva == 0 && iat == 0 {
            return Ok(());
        }
        let mut dll = [0u8; MAX_NAME];
        let dll_len = read_name(img, name_rva, &mut dll, &mut read)?;
        let table = if lookup != 0 { lookup } else { iat };
        for k in 0..4096u32 {
            let mut b = [0u8; 4];
            img.read_view(rva_at(table, k * 4)?, &mut b, &mut read)?;
            let thunk = u32::from_le_bytes(b);
            if thunk == 0 {
                break;
            }
            if k == 4095 {
                return Err(FillError::Image(Error::BadLayout));
            }
            let slot = rva_at(iat, k * 4)?;
            if thunk & 0x8000_0000 != 0 {
                f(&dll[..dll_len], Import::Ordinal(thunk as u16), slot);
            } else {
                let mut h = [0u8; 2];
                img.read_view(thunk, &mut h, &mut read)?;
                let mut name = [0u8; MAX_NAME];
                let n = read_name(img, rva_at(thunk, 2)?, &mut name, &mut read)?;
                f(
                    &dll[..dll_len],
                    Import::Name {
                        hint: u16::from_le_bytes(h),
                        name: &name[..n],
                    },
                    slot,
                );
            }
        }
    }
    Err(FillError::Image(Error::BadLayout))
}

/// `base + off` for an RVA read from inside the image: past `u32::MAX` is a
/// malformed image, not a wrap.
fn rva_at<E>(base: u32, off: u32) -> Result<u32, FillError<E>> {
    base.checked_add(off)
        .ok_or(FillError::Image(Error::BadLayout))
}

fn view_u32<E>(
    img: &Image,
    rva: u32,
    read: &mut impl FnMut(u32, &mut [u8]) -> Result<(), E>,
) -> Result<u32, FillError<E>> {
    let mut b = [0u8; 4];
    img.read_view(rva, &mut b, &mut *read)?;
    Ok(u32::from_le_bytes(b))
}

/// Reads a NUL-terminated name at `rva` into `out`, returning its length.
fn read_name<E>(
    img: &Image,
    rva: u32,
    out: &mut [u8; MAX_NAME],
    read: &mut impl FnMut(u32, &mut [u8]) -> Result<(), E>,
) -> Result<usize, FillError<E>> {
    img.read_view(rva, out, &mut *read)?;
    out.iter()
        .position(|&b| b == 0)
        .ok_or(FillError::Image(Error::BadLayout))
}

/// What an export resolves to.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Export {
    /// Code or data at this RVA in the exporting image.
    Rva(u32),
    /// Forwarded to another DLL: the RVA of a `"DLL.Name"` string.
    Forwarder(u32),
}

/// An image's export directory, for resolving imports against it.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Exports {
    dir: Dir,
    /// First ordinal.
    pub base: u32,
    /// Entries in the address table.
    pub functions: u32,
    /// Entries in the (sorted) name table.
    pub names: u32,
    functions_rva: u32,
    names_rva: u32,
    ordinals_rva: u32,
}

impl Exports {
    /// Reads the export directory, if the image has one.
    pub fn read<E>(
        img: &Image,
        mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    ) -> Result<Option<Self>, FillError<E>> {
        let dir = img.dirs[dir::EXPORT];
        if dir.size == 0 {
            return Ok(None);
        }
        let at = |off: u32, read: &mut _| view_u32(img, dir.rva + off, read);
        let e = Self {
            dir,
            base: at(16, &mut read)?,
            functions: at(20, &mut read)?,
            names: at(24, &mut read)?,
            functions_rva: at(28, &mut read)?,
            names_rva: at(32, &mut read)?,
            ordinals_rva: at(36, &mut read)?,
        };
        let limit = img.view_end();
        let fits = |rva: u32, n: u32, w: u32| {
            u64::from(rva) + u64::from(n) * u64::from(w) <= u64::from(limit)
        };
        if e.functions > 0x1_0000
            || e.names > e.functions
            || !fits(e.functions_rva, e.functions, 4)
            || !fits(e.names_rva, e.names, 4)
            || !fits(e.ordinals_rva, e.names, 2)
        {
            return Err(FillError::Image(Error::BadLayout));
        }
        Ok(Some(e))
    }

    /// The export with ordinal `ordinal`.
    pub fn by_ordinal<E>(
        &self,
        img: &Image,
        ordinal: u32,
        mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    ) -> Result<Option<Export>, FillError<E>> {
        let Some(index) = ordinal
            .checked_sub(self.base)
            .filter(|&i| i < self.functions)
        else {
            return Ok(None);
        };
        let rva = view_u32(img, self.functions_rva + index * 4, &mut read)?;
        Ok(self.classify(rva))
    }

    fn classify(&self, rva: u32) -> Option<Export> {
        if rva == 0 {
            None // a gap in the ordinal range
        } else if rva >= self.dir.rva && rva < self.dir.rva + self.dir.size {
            Some(Export::Forwarder(rva))
        } else {
            Some(Export::Rva(rva))
        }
    }

    /// The export named `name`: tries the `hint` index first (what the
    /// importer's linker saw), then a binary search of the sorted name table.
    pub fn by_name<E>(
        &self,
        img: &Image,
        name: &[u8],
        hint: u16,
        mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    ) -> Result<Option<Export>, FillError<E>> {
        let mut buf = [0u8; MAX_NAME];
        let name_at =
            |i: u32, read: &mut _, buf: &mut [u8; MAX_NAME]| -> Result<usize, FillError<E>> {
                let rva = view_u32(img, self.names_rva + i * 4, read)?;
                read_name(img, rva, buf, read)
            };
        let found = if u32::from(hint) < self.names && {
            let n = name_at(u32::from(hint), &mut read, &mut buf)?;
            &buf[..n] == name
        } {
            Some(u32::from(hint))
        } else {
            let (mut lo, mut hi) = (0, self.names);
            let mut hit = None;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let n = name_at(mid, &mut read, &mut buf)?;
                match buf[..n].cmp(name) {
                    core::cmp::Ordering::Less => lo = mid + 1,
                    core::cmp::Ordering::Greater => hi = mid,
                    core::cmp::Ordering::Equal => {
                        hit = Some(mid);
                        break;
                    }
                }
            }
            hit
        };
        let Some(i) = found else { return Ok(None) };
        let mut o = [0u8; 2];
        img.read_view(self.ordinals_rva + i * 2, &mut o, &mut read)?;
        let index = u32::from(u16::from_le_bytes(o));
        if index >= self.functions {
            return Err(FillError::Image(Error::BadLayout));
        }
        let rva = view_u32(img, self.functions_rva + index * 4, &mut read)?;
        Ok(self.classify(rva))
    }

    /// The `i`th name in the name table and its ordinal (for listing).
    pub fn name_at<E>(
        &self,
        img: &Image,
        i: u32,
        out: &mut [u8; MAX_NAME],
        mut read: impl FnMut(u32, &mut [u8]) -> Result<(), E>,
    ) -> Result<(usize, u32), FillError<E>> {
        if i >= self.names {
            return Err(FillError::Image(Error::BadLayout));
        }
        let rva = view_u32(img, self.names_rva + i * 4, &mut read)?;
        let n = read_name(img, rva, out, &mut read)?;
        let mut o = [0u8; 2];
        img.read_view(self.ordinals_rva + i * 2, &mut o, &mut read)?;
        // The ordinal base is read from the image: anything.
        let ordinal = rva_at(self.base, u32::from(u16::from_le_bytes(o)))?;
        Ok((n, ordinal))
    }
}

pub mod build;

#[cfg(test)]
mod tests;
