//! App programs loaded from storage (the owner, 2026-11-14: every app its
//! own program, loaded when opened and released when left;
//! docs/design/app-scope.md).
//!
//! An app is a PE user image (`hal/user/user.x`, `xtask/src/userimg.rs`)
//! kept as a file: in internal storage once RetroPane is installed, on the
//! SD card in this test stage (the same file, only the storage under it
//! differs: bare metal first). Opening one reads the file, lays its view out
//! in the program slot with every absolute address relocated to where the
//! slot is (`rp-kernel-pe`, the kernel's own loader for processes), and
//! returns the entry the shell calls (`rt::call_program`). Leaving the app
//! frees nothing: the next opening loads over the slot.
//!
//! The file is read straight into the slot and laid out where it lies
//! ([`load_in_place`], R548, 2026-12-05). Rule 0: Windows CE and the
//! textbook loader read a file into one buffer and copy its sections into
//! another (our first version: a 192 KiB, then 224 KiB, buffer beside the
//! 256 KiB slot, and a program one byte past the buffer "wasn't on the
//! card"); a desktop OS maps the file's pages. Ours has the file whole in
//! RAM already, so its sections are slid up to their addresses from the
//! last one down (each lies at or above its place in the file, so none
//! lands on bytes not yet moved) and every listed address is fixed where it
//! is. It wins: no second buffer (160 KiB of the pool back; the game path
//! keeps a small one), one limit instead of two (a program that fits its
//! slot loads), and no page-sized copies. [`load`] stays as the reference
//! the build compares every program against.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile ran each app as a
//! process from ROM or RAM; a shell with its apps compiled in (our first
//! version) had to fit them all in one image. Ours keeps one slot and loads only
//! the app in use, from the same file format the kernel will start as a
//! process, so a new app costs storage, not image space or RAM.

use rp_kernel_pe::{Image, MACHINE_ARM, MAX_SECTIONS, PAGE, Relocations, Section, dir, scn};

/// The programs, in the Start menu's order: the name and the card file's
/// stem (`<stem>A.PAK`, ... as `cargo xtask load` puts them).
pub const PROGRAMS: [(&str, [u8; 5]); 9] = [
    ("Calendar", *b"APCAL"),
    ("Contacts", *b"APCON"),
    ("Tasks", *b"APTSK"),
    ("Notes", *b"APNOT"),
    ("Calculator", *b"APCLC"),
    ("Settings", *b"APSET"),
    // The ring's pages beside Today (spb-pages.md SPB-7f).
    ("Pages", *b"APHOM"),
    // Wi-Fi and Bluetooth (docs/design/wireless.md).
    ("Wireless", *b"APWLS"),
    // The full-screen Music app (R763), the pages' crate's Music app.
    ("Music", *b"APMUS"),
];

/// The desktops that are programs (docs/design/classic-desktop.md C1):
/// Classic's card file. Modern is the shell's own.
pub const CLASSIC: (&str, [u8; 5]) = ("Classic", *b"DKCLS");

/// A game port as Game Mode starts it (os-build.md O4b).
#[derive(Clone, Copy, Debug)]
pub struct GamePort {
    /// Its name ([`rp_app::system::GAMES`]').
    pub name: &'static str,
    /// The card file's stem.
    pub stem: [u8; 5],
    /// The large region the kernel maps for it (whole MiB, in sections),
    /// or 0 for as much as the memory free at its start allows
    /// (`rp_kernel_os::LARGE_ALL`).
    pub large: u32,
    /// The device windows it is granted (`rp_hal_user::grants`).
    pub grants: &'static [rp_hal_user::Device],
    /// Its own icon's files on the card, the first found taken
    /// ([`crate::gameicon`]: an ICO, else a TGA).
    pub icon: &'static [&'static str],
}

/// The game ports, in [`rp_app::system::GAMES`]' order. Half-Life's file
/// is the G7a probe game until O4c-7 points the icon at the runner, started
/// as the runner will be (its grants, its region sized by the memory free),
/// so the probe checks every grant and call the runner has, and reports.
pub const GAMES: [GamePort; 1] = [GamePort {
    name: "Half-Life",
    stem: *b"GMHLF",
    large: 0,
    grants: &rp_hal_user::grants::RUNNER,
    icon: &["Ports/valve/game.ico", "Ports/valve/game.tga"],
}];

/// The program slot: the largest app's view and its zeroed RAM (the five
/// measured 16-49 KB of file on 2026-11-14; the view is a little more).
/// 256 -> 512 KiB on 2026-12-13 (Claude's call, the owner's delegation
/// 2026-11-30): the Pages and Music programs (one crate, each carrying the
/// other's code and state) laid out at 360,448 bytes, past 256 KiB, and
/// never opened (kit os-0030's emulator check); the slots are the RAM
/// pool's (two: 512 KB more of its ~34 MB unused), and the build now
/// refuses any program that doesn't load in it (`xtask` `package_all`).
/// 512 -> 320 KiB on 2026-12-14 (R780, Claude's call, the same
/// delegation): each of the two programs built from the pages' crate
/// dropped the other's half at compile time (features then; since R787c
/// the Music app is its own crate, `rp-app-music`, which the ring's
/// depends on for the shared card pipeline: neither carries the other's
/// code at all): the ring's program 231 -> 154 KB of code, Music's 231 ->
/// 169 KB, laid out about 278 and 291 KB with their state; the slot keeps
/// a little over 10% above the largest, and the build still refuses any
/// program past it. 384 KB of the RAM pool back, and both files a third
/// smaller to read from the card at each opening.
pub const SLOT: usize = 320 * 1024;
/// The buffer Game Mode's start keeps: the zeros written when the swap
/// file is first made, and a small game's file when the kernel lends no
/// megabytes for it (the probe game is 5,632 bytes). The apps and the
/// Classic desktop don't use it: they are read into their slots (R548;
/// it was their 224 KiB file buffer until 2026-12-05).
pub const GAME_FILE: usize = 64 * 1024;
/// The largest relocation table read.
pub const RELOCS: usize = 16 * 1024;
/// The scratch [`load`] needs: the relocation table and a page.
pub const SCRATCH: usize = RELOCS + PAGE as usize;

/// Why a program didn't load.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not a PE file, or not ARM, or its layout is wrong.
    NotProgram,
    /// Bigger than the slot.
    TooBig,
    /// Code that could also be written (W^X).
    WritableCode,
    /// No entry point inside the image.
    NoEntry,
    /// The slot doesn't start on a page: the image's sections keep their
    /// alignment only from a page-aligned base (an 8-byte value read by
    /// `ldrd` faults on the X51v's ARMv5 off an 8-byte boundary; kit
    /// os-0031: slot 6 at ...642c, every Pages and Music open a DataAbort).
    Misaligned,
}

/// Lays `file` out in `slot` (whose first byte is at address `at`),
/// relocated to it: the entry's address, or why not. `scratch` holds the
/// relocation table and a page ([`SCRATCH`] bytes; never on the stack: the
/// image's 24 KiB stack overflowed with them there, emu-apps 2026-11-14).
pub fn load(file: &[u8], slot: &mut [u8], at: u32, scratch: &mut [u8]) -> Result<u32, Refused> {
    if scratch.len() < SCRATCH {
        return Err(Refused::TooBig);
    }
    if !at.is_multiple_of(PAGE) {
        return Err(Refused::Misaligned);
    }
    let (table, page) = scratch.split_at_mut(RELOCS);
    let page: &mut [u8; PAGE as usize] = (&mut page[..PAGE as usize])
        .try_into()
        .map_err(|_| Refused::TooBig)?;
    let image = Image::parse(file).map_err(|_| Refused::NotProgram)?;
    if image.machine != MACHINE_ARM {
        return Err(Refused::NotProgram);
    }
    if image.image_size as usize > slot.len() {
        return Err(Refused::TooBig);
    }
    if image.writable_code() {
        return Err(Refused::WritableCode);
    }
    if image.entry == 0 || image.entry >= image.image_size {
        return Err(Refused::NoEntry);
    }
    let read = |off: u32, buf: &mut [u8]| -> Result<(), ()> {
        let src = file.get(off as usize..off as usize + buf.len()).ok_or(())?;
        buf.copy_from_slice(src);
        Ok(())
    };
    // The relocation table, read from the image's view.
    let rd = image.dirs[dir::BASERELOC];
    let n = (rd.size as usize).min(RELOCS);
    if rd.size as usize > RELOCS {
        return Err(Refused::TooBig);
    }
    image
        .read_view(rd.rva, &mut table[..n], read)
        .map_err(|_| Refused::NotProgram)?;
    let relocs = Relocations::new(&table[..n]).map_err(|_| Refused::NotProgram)?;
    let delta = at.wrapping_sub(image.image_base);
    // The whole slot cleared first: a program's zeroed RAM must read zero
    // (its one-shot state cells), and the pool it comes from holds the last
    // program's bytes (emu-apps 2026-11-14: Calendar's slot read "taken").
    slot.fill(0);
    for p in 0..image.pages() {
        image
            .load_page(p, page, &relocs, delta, read)
            .map_err(|_| Refused::NotProgram)?;
        let from = (p * PAGE) as usize;
        let to = (from + PAGE as usize).min(slot.len());
        slot[from..to].copy_from_slice(&page[..to - from]);
    }
    Ok(at + image.entry)
}

/// [`load`] without a second buffer (R548): the file is the first `len`
/// bytes of `slot` itself (read straight into it), laid out where it lies
/// and relocated to `at`, the slot's address. The same bytes as [`load`]
/// (the build compares the two for every program, `xtask` `package_all`).
/// `scratch` holds the relocation table ([`RELOCS`] bytes at least). A
/// refused file leaves the slot's bytes as they fell.
pub fn load_in_place(
    slot: &mut [u8],
    len: usize,
    at: u32,
    scratch: &mut [u8],
) -> Result<u32, Refused> {
    if scratch.len() < RELOCS || len > slot.len() {
        return Err(Refused::TooBig);
    }
    if !at.is_multiple_of(PAGE) {
        return Err(Refused::Misaligned);
    }
    let image = Image::parse(&slot[..len]).map_err(|_| Refused::NotProgram)?;
    if image.machine != MACHINE_ARM {
        return Err(Refused::NotProgram);
    }
    let size = image.image_size as usize;
    if size > slot.len() {
        return Err(Refused::TooBig);
    }
    if image.writable_code() {
        return Err(Refused::WritableCode);
    }
    if image.entry == 0 || image.entry >= image.image_size {
        return Err(Refused::NoEntry);
    }
    // Each section's stored bytes: (where in the file, where in the view,
    // how many), in address order.
    let mut parts = [(0usize, 0usize, 0usize); MAX_SECTIONS];
    let mut count = 0;
    for (p, s) in parts.iter_mut().zip(image.sections()) {
        *p = stored(s);
        count += 1;
    }
    let parts = &parts[..count];
    let head = image.header_size as usize;
    // Checked whole before a byte moves. Going down from the view's end,
    // each section must end under the one above it (`top`), in the view
    // and in the file both, and lie no lower in the view than in the file:
    // then sliding it up lands on nothing still to be moved.
    let mut top = size;
    for &(raw, rva, n) in parts.iter().rev() {
        let fits = |a: usize| a.checked_add(n).is_some_and(|end| end <= top);
        if !fits(rva) || (n > 0 && (raw > rva || !fits(raw) || raw + n > len)) {
            return Err(Refused::NotProgram);
        }
        top = rva;
    }
    if head > top || head > len {
        return Err(Refused::NotProgram);
    }
    // Slid up, last first; everything between two sections' bytes zeroed
    // (a program's zeroed RAM must read zero, and the gaps hold file bytes
    // or the last program's).
    let mut top = slot.len();
    for &(raw, rva, n) in parts.iter().rev() {
        if n > 0 {
            slot.copy_within(raw..raw + n, rva);
        }
        slot[rva + n..top].fill(0);
        top = rva;
    }
    slot[head..top].fill(0);
    // The relocation table, copied out of the view it is fixed in.
    let rd = image.dirs[dir::BASERELOC];
    if rd.size as usize > RELOCS {
        return Err(Refused::TooBig);
    }
    let table = &mut scratch[..rd.size as usize];
    let from = rd.rva as usize;
    // Past the view's end reads as zero (as `Image::read_view` has it).
    table.fill(0);
    if let Some(have) = slot.get(from..size.max(from)) {
        let n = have.len().min(table.len());
        table[..n].copy_from_slice(&have[..n]);
    }
    let relocs = Relocations::new(table).map_err(|_| Refused::NotProgram)?;
    let view = (image.pages() as usize * PAGE as usize).min(slot.len());
    relocs.apply_view(&mut slot[..view], at.wrapping_sub(image.image_base));
    Ok(at + image.entry)
}

/// A section's stored bytes: where in the file, where in the view, how
/// many (none for a section of zeroed RAM).
fn stored(s: &Section) -> (usize, usize, usize) {
    let n = if s.characteristics & scn::UNINIT == 0 {
        s.raw_size.min(s.mem_size())
    } else {
        0
    };
    (s.raw_offset as usize, s.rva as usize, n as usize)
}

/// A program's file read from the card a piece at a time (R779 M3b): its
/// parts (`<stem>A.PAK`, `<stem>B.PAK`, ... as `cargo xtask load` writes
/// them) one after another into the slot, from where the last piece
/// stopped. The opening reads through it whole, at once; a press on an
/// app starts one in the storage worker's time first, so the opening finds
/// most of the file read (M3's plan: the tap's 100-150 ms covers most of a
/// 150-170 KB file at the card's ~1.6 MB/s).
///
/// Rule 0: Windows Mobile read an app when it was launched (from ROM or
/// the file system, on the tap's release); Android and iOS keep processes
/// warm or prewarm the ones a model predicts. Ours starts on the press
/// itself, the one moment the next app is known for sure, in time that
/// was idle (the loop's sleeps between a press and its release), into the
/// slot the opening reads into anyway: no second buffer, no guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackRead {
    stem: [u8; 5],
    part: u8,
    off: u64,
    at: usize,
    end: Option<PackEnd>,
    /// The part's first sector and size once its first piece found it in
    /// one run (staged packs are): its later pieces each one read straight
    /// off the card, no mount, no lookup, no FAT (K9, as songs).
    run: Option<(u32, u64)>,
}

/// Where the first part of each program's file lies (`PROGRAMS`' order)
/// when it is one run on the card at `start` (staged packs are): its first
/// sector and size, all found with one mount at the shell's start, so a
/// press's read-ahead and an opening read straight off the card, no mount
/// or lookup (`PackRead::known`; on the X51v a mount and a lookup took ~90
/// ms, past any of the loop's sleeps). `None`: no such file, empty, or in
/// pieces.
pub fn find_runs<D: rp_hal_api::BlockDevice>(
    card: &mut D,
    start: u32,
) -> [Option<(u32, u64)>; PROGRAMS.len()] {
    let mut out = [None; PROGRAMS.len()];
    let Ok(mut vol) = rp_fat::AnyVolume::mount(&mut *card, start) else {
        return out;
    };
    for (k, (_, stem)) in PROGRAMS.iter().enumerate() {
        let name = [
            stem[0], stem[1], stem[2], stem[3], stem[4], b'A', b'.', b'P', b'A', b'K',
        ];
        let Ok(file) = core::str::from_utf8(&name) else {
            continue;
        };
        let Ok((size, _)) =
            crate::cardread::with(|scratch| vol.read_range(file, 0, 0, scratch, &mut |_| {}))
        else {
            continue;
        };
        out[k] = vol
            .extent(file)
            .ok()
            .filter(|e| size > 0 && u64::from(e.sectors) * 512 >= size)
            .map(|e| (e.lba, size));
    }
    out
}

/// The card log's sectors to write in a sleep with `left` ticks to go,
/// when a sector took `cost` ticks lately: as many as half the time left
/// holds, up to 16; none without the time for one at that cost (K9,
/// os-0035's fourth motion run: sized at a fixed 4 ms a sector, 49 writes
/// ran past the loop's wake, 14 ms on average, 24 ms the worst).
#[must_use]
pub const fn log_sectors(left: u32, cost: u32) -> usize {
    let n = (left / 2) / if cost == 0 { 1 } else { cost };
    if n > 16 { 16 } else { n as usize }
}

/// A sector's write cost after one measured at `per` ticks: up at once
/// to a slower one (a card's slow write repeats), down an eighth of the
/// way to a faster one.
#[must_use]
pub const fn log_cost(cost: u32, per: u32) -> u32 {
    if per >= cost {
        per
    } else {
        cost - (cost - per) / 8
    }
}

/// The least of a sleep a direct piece starts in: 2 ms (ticks at 3.25
/// MHz), a command's setup and 1 KB at the card's rate, with the rest of
/// half the time left to spare.
pub const DIRECT_PIECE: u32 = 2 * 3250;

/// How a [`PackRead`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackEnd {
    /// The whole file read: its length.
    Read(usize),
    /// No part on the card, or the card not readable.
    Missing,
    /// Past the slot: how many bytes it reached.
    TooBig(usize),
}

impl PackRead {
    /// Program `stem`'s file, nothing read yet.
    #[must_use]
    pub const fn new(stem: [u8; 5]) -> Self {
        Self {
            stem,
            part: b'A',
            off: 0,
            at: 0,
            end: None,
            run: None,
        }
    }

    /// Program `stem`'s file, nothing read yet, its first part known to
    /// lie in one run (`run`, from [`find_runs`]): every piece of that part
    /// one read straight off the card, the first too (K9: a press's
    /// read-ahead in the pen's 4 ms sleeps, where a mount and lookup never
    /// fit).
    #[must_use]
    pub const fn known(stem: [u8; 5], run: Option<(u32, u64)>) -> Self {
        let mut r = Self::new(stem);
        r.run = run;
        r
    }

    /// The program's stem.
    #[must_use]
    pub const fn stem(&self) -> [u8; 5] {
        self.stem
    }

    /// The bytes read so far.
    #[must_use]
    pub const fn read(&self) -> usize {
        self.at
    }

    /// How it ended, once it has.
    #[must_use]
    pub const fn end(&self) -> Option<PackEnd> {
        self.end
    }

    /// Whether the next piece fits a sleep with `left` ticks to go, when
    /// a piece that mounts the card and finds the part took `found` ticks
    /// lately: one read straight off the card (the part's run known) needs
    /// [`DIRECT_PIECE`]; one that mounts and looks up needs twice `found`
    /// (os-0035's motion run on the X51v: a first piece started with 132
    /// us left took 27 ms, the carousel's frame waiting on it).
    #[must_use]
    pub const fn fits(&self, left: u32, found: u32) -> bool {
        if self.run.is_some() {
            left >= DIRECT_PIECE
        } else {
            left >= found.saturating_mul(2)
        }
    }

    /// Whether the next piece reads straight off the card (the part's run
    /// known), not through the mount and the lookup.
    #[must_use]
    pub const fn direct(&self) -> bool {
        self.run.is_some()
    }

    /// The next piece, at most `most` bytes, from the card's volume at
    /// `start` into `out` (the slot, the same one every step). A part read
    /// to its end moves to the next; a missing next part ends it.
    pub fn step<D: rp_hal_api::BlockDevice>(
        &mut self,
        card: &mut D,
        start: u32,
        out: &mut [u8],
        most: usize,
    ) {
        if self.end.is_some() {
            return;
        }
        if let Some((lba, size)) = self.run {
            let want = (most as u64).min(size - self.off) as usize;
            let Some(o) = out.get_mut(self.at..self.at + want) else {
                self.end = Some(PackEnd::TooBig(self.at + want));
                return;
            };
            if direct(card, lba, self.off, o).is_err() {
                self.end = Some(PackEnd::Missing);
                return;
            }
            self.at += want;
            self.advance(want, size);
            return;
        }
        // (as `&mut D`: the one copy of the FAT reader every card read
        // uses, not a second built for this)
        let Ok(mut vol) = rp_fat::AnyVolume::mount(&mut *card, start) else {
            self.end = Some(PackEnd::Missing);
            return;
        };
        let name = [
            self.stem[0],
            self.stem[1],
            self.stem[2],
            self.stem[3],
            self.stem[4],
            self.part,
            b'.',
            b'P',
            b'A',
            b'K',
        ];
        let Ok(file) = core::str::from_utf8(&name) else {
            self.end = Some(PackEnd::Missing);
            return;
        };
        let (at, mut over) = (self.at, false);
        let mut got = 0usize;
        let r = crate::cardread::with(|scratch| {
            vol.read_range(file, self.off, most as u64, scratch, &mut |chunk| {
                match out.get_mut(at + got..at + got + chunk.len()) {
                    Some(o) => o.copy_from_slice(chunk),
                    None => over = true,
                }
                got += chunk.len();
            })
        });
        self.at += got;
        match r {
            _ if over => self.end = Some(PackEnd::TooBig(self.at)),
            Ok((size, _)) => {
                let first = self.off == 0;
                self.advance(got, size);
                // the part's run learned on its first piece, if more is left
                if first && self.off > 0 {
                    self.run = vol
                        .extent(file)
                        .ok()
                        .filter(|e| u64::from(e.sectors) * 512 >= size)
                        .map(|e| (e.lba, size));
                }
            }
            Err(rp_fat::Error::NotFound) if self.off == 0 => self.end = Some(self.whole()),
            Err(_) => self.end = Some(PackEnd::Missing),
        }
    }

    /// `got` bytes of a part of `size` read: the next part (its run not
    /// known yet) once this one is read to its end (an empty one ends the
    /// file).
    fn advance(&mut self, got: usize, size: u64) {
        self.off += got as u64;
        if self.off >= size {
            self.run = None;
            if size == 0 || self.part == b'Z' {
                self.end = Some(self.whole());
            } else {
                self.part += 1;
                self.off = 0;
            }
        }
    }

    /// The end once no part is left: read if anything was.
    const fn whole(&self) -> PackEnd {
        if self.at > 0 {
            PackEnd::Read(self.at)
        } else {
            PackEnd::Missing
        }
    }

    /// The rest read at once (each part whole): how it ended.
    pub fn finish<D: rp_hal_api::BlockDevice>(
        &mut self,
        card: &mut D,
        start: u32,
        out: &mut [u8],
    ) -> PackEnd {
        loop {
            if let Some(e) = self.end {
                return e;
            }
            self.step(card, start, out, usize::MAX);
        }
    }
}

/// `out` from byte `offset` of a file lying in one run from sector `lba`:
/// whole sectors straight into `out` in one command, a partial first or
/// last sector through the card scratch.
fn direct<D: rp_hal_api::BlockDevice>(
    card: &mut D,
    lba: u32,
    offset: u64,
    out: &mut [u8],
) -> Result<(), rp_hal_api::BlockError> {
    const S: usize = 512;
    let (mut at, mut off) = (0usize, offset);
    while at < out.len() {
        let sector = lba + (off / S as u64) as u32;
        let in_sec = (off % S as u64) as usize;
        let left = out.len() - at;
        let n = if in_sec == 0 && left >= S {
            let n = left / S * S;
            card.read_blocks(sector, &mut out[at..at + n])?;
            n
        } else {
            let n = left.min(S - in_sec);
            crate::cardread::with(|scratch| {
                card.read_blocks(sector, &mut scratch[..S])?;
                out[at..at + n].copy_from_slice(&scratch[in_sec..in_sec + n]);
                Ok::<(), rp_hal_api::BlockError>(())
            })?;
            n
        };
        at += n;
        off += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card holding `files` (name, bytes) and its volume's first sector.
    #[test]
    fn the_card_logs_pieces_follow_what_a_sector_took() {
        let ms = 3250;
        // 50 ms left at 4 ms a sector: 6; at 21 ms (os-0035's card): 1
        assert_eq!(log_sectors(50 * ms, 4 * ms), 6);
        assert_eq!(log_sectors(50 * ms, 21 * ms), 1);
        // none without the time for one; never past 16
        assert_eq!(log_sectors(20 * ms, 21 * ms), 0);
        assert_eq!(log_sectors(u32::MAX, 1), 16);
        assert_eq!(log_sectors(10, 0), 5);
        // up at once, down an eighth of the way
        assert_eq!(log_cost(4 * ms, 21 * ms), 21 * ms);
        assert_eq!(log_cost(21 * ms, 5 * ms), 21 * ms - 2 * ms);
    }

    #[test]
    fn every_programs_place_is_found_with_one_mount() {
        // K9: Calendar's and Music's files on the card, the rest not
        let cal: Vec<u8> = (0..70_000u32).map(|i| (i * 7) as u8).collect();
        let mus: Vec<u8> = (0..9_000u32).map(|i| (i * 3) as u8).collect();
        let (img, start) = card_of(&[("APCALA.PAK", &cal), ("APMUSA.PAK", &mus)]);
        let runs = find_runs(&mut Card(img.clone()), start);
        let at = |stem: &[u8; 5]| PROGRAMS.iter().position(|(_, s)| s == stem).unwrap();
        assert_eq!(runs[at(b"APCAL")].map(|r| r.1), Some(cal.len() as u64));
        assert_eq!(
            runs.iter().flatten().count(),
            usize::from(PROGRAMS.iter().any(|(_, s)| s == b"APMUS")) + 1
        );
        // the place read back gives the file, the first piece one command
        let mut card = Counting(Card(img), 0);
        let mut out = vec![0u8; 128 * 1024];
        let mut r = PackRead::known(*b"APCAL", runs[at(b"APCAL")]);
        r.step(&mut card, start, &mut out, 8 * 1024);
        assert_eq!(card.1, 1);
        assert_eq!(
            r.finish(&mut card, start, &mut out),
            PackEnd::Read(cal.len())
        );
        assert_eq!(&out[..cal.len()], &cal[..]);
        // a card that won't mount: none found, never a wrong place
        assert_eq!(
            find_runs(&mut Card(vec![0u8; 512 * 64]), 0),
            [None; PROGRAMS.len()]
        );
    }

    fn card_of(files: &[(&str, &[u8])]) -> (std::vec::Vec<u8>, u32) {
        let files: Vec<_> = files
            .iter()
            .map(|(name, data)| rp_fat::format::Entry { name, data })
            .collect();
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 16 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &files,
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (img, start)
    }

    #[test]
    fn a_pack_read_in_pieces_is_the_pack_read_whole() {
        let a: Vec<u8> = (0..70_000u32).map(|i| (i * 7) as u8).collect();
        let b: Vec<u8> = (0..33_333u32).map(|i| (i * 3 + 1) as u8).collect();
        let (img, start) = card_of(&[("TESTPA.PAK", &a), ("TESTPB.PAK", &b)]);
        let want = [&a[..], &b[..]].concat();
        let mut whole = vec![0u8; 128 * 1024];
        let mut r = PackRead::new(*b"TESTP");
        assert_eq!(
            r.finish(&mut Card(img.clone()), start, &mut whole),
            PackEnd::Read(want.len())
        );
        assert_eq!(&whole[..want.len()], &want[..]);
        // 8 KB pieces (each a fresh mount, as the worker's), then the rest
        for piece in [8 * 1024, 32 * 1024, 4096 + 7] {
            let mut out = vec![0u8; 128 * 1024];
            let mut r = PackRead::new(*b"TESTP");
            for _ in 0..5 {
                r.step(&mut Card(img.clone()), start, &mut out, piece);
            }
            assert!(r.read() > 0 && r.end().is_none(), "part way at {piece}");
            assert_eq!(
                r.finish(&mut Card(img.clone()), start, &mut out),
                PackEnd::Read(want.len())
            );
            assert_eq!(&out[..want.len()], &want[..], "pieces of {piece}");
        }
        // K9: after a part's first piece, each piece is one command
        let mut card = Counting(Card(img.clone()), 0);
        let mut out = vec![0u8; 128 * 1024];
        let mut r = PackRead::new(*b"TESTP");
        // os-0035: a first piece (the mount, the lookup) waits for a sleep
        // twice what one took lately; a direct one needs DIRECT_PIECE
        let found = 27 * 3250;
        assert!(!r.direct());
        assert!(!r.fits(132 * 13 / 4, found));
        assert!(!r.fits(2 * found - 1, found));
        assert!(r.fits(2 * found, found));
        r.step(&mut card, start, &mut out, 8 * 1024);
        assert!(r.direct());
        assert!(!r.fits(DIRECT_PIECE - 1, found));
        assert!(r.fits(DIRECT_PIECE, found));
        let before = card.1;
        r.step(&mut card, start, &mut out, 8 * 1024);
        assert_eq!(card.1 - before, 1, "one read for an aligned 8 KB piece");
        // K9: the run found ahead (a long sleep): the first piece direct too,
        // one command, no mount or lookup, and the same bytes in the end
        let run = {
            let mut c = Card(img.clone());
            let mut vol = rp_fat::AnyVolume::mount(&mut c, start).unwrap();
            vol.extent("TESTPA.PAK")
                .ok()
                .map(|e| (e.lba, a.len() as u64))
        };
        assert!(run.is_some());
        let mut known = PackRead::known(*b"TESTP", run);
        assert!(known.direct() && known.fits(DIRECT_PIECE, u32::MAX / 2));
        let mut card2 = Counting(Card(img.clone()), 0);
        let mut out2 = vec![0u8; 128 * 1024];
        known.step(&mut card2, start, &mut out2, 8 * 1024);
        assert_eq!(card2.1, 1, "the first piece one read");
        assert_eq!(
            known.finish(&mut card2, start, &mut out2),
            PackEnd::Read(want.len())
        );
        assert_eq!(&out2[..want.len()], &want[..]);
        assert_eq!(
            r.finish(&mut card, start, &mut out),
            PackEnd::Read(want.len())
        );
        assert_eq!(&out[..want.len()], &want[..]);
    }

    /// A card counting its read commands.
    struct Counting(Card, u32);

    impl rp_hal_api::BlockDevice for Counting {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), rp_hal_api::BlockError> {
            self.1 += 1;
            self.0.read_blocks(lba, buf)
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            self.0.write_blocks(lba, buf)
        }
    }

    #[test]
    fn a_pack_missing_or_past_the_slot_says_so() {
        let a = vec![9u8; 5000];
        let (img, start) = card_of(&[("TESTPA.PAK", &a)]);
        let mut out = vec![0u8; 4096];
        assert_eq!(
            PackRead::new(*b"OTHER").finish(&mut Card(img.clone()), start, &mut out),
            PackEnd::Missing
        );
        assert_eq!(
            PackRead::new(*b"TESTP").finish(&mut Card(img), start, &mut out),
            PackEnd::TooBig(5000)
        );
    }

    /// A card image as a block device.
    struct Card(Vec<u8>);

    impl rp_hal_api::BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), rp_hal_api::BlockError> {
            let o = lba as usize * 512;
            let src = self
                .0
                .get(o..o + buf.len())
                .ok_or(rp_hal_api::BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(rp_hal_api::BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    /// A small program: code, data with listed addresses (one across a
    /// page's edge), zeroed RAM, its relocation table.
    fn program() -> Vec<u8> {
        use rp_kernel_pe::build::{Header, SectionSpec, reloc_block, write};
        let code: Vec<u8> = (0..0x1800u32).map(|i| (i * 13) as u8).collect();
        let mut data: Vec<u8> = (0..0x2100u32).map(|i| (i * 5 + 1) as u8).collect();
        for at in [0x10usize, 0xFFE, 0x1FFC, 0x20F0] {
            data[at..at + 4].copy_from_slice(&(0x0040_3000u32 + at as u32).to_le_bytes());
        }
        let mut rel = vec![0u8; 64];
        let a = reloc_block(&mut rel, 0x3000, &[0x010, 0xFFE])
            .map_err(|e| e.name())
            .unwrap();
        let b = reloc_block(&mut rel[a..], 0x4000, &[0xFFC])
            .map_err(|e| e.name())
            .unwrap();
        let c = reloc_block(&mut rel[a + b..], 0x5000, &[0x0F0])
            .map_err(|e| e.name())
            .unwrap();
        rel.truncate(a + b + c);
        let specs = [
            SectionSpec {
                name: b".text",
                rva: 0x1000,
                vsize: code.len() as u32,
                data: &code,
                characteristics: scn::CODE | scn::EXECUTE | scn::READ,
            },
            SectionSpec {
                name: b".data",
                rva: 0x3000,
                vsize: 0x2800,
                data: &data,
                characteristics: scn::READ | scn::WRITE,
            },
            SectionSpec {
                name: b".bss",
                rva: 0x6000,
                vsize: 0x1000,
                data: &[],
                characteristics: scn::UNINIT | scn::READ | scn::WRITE,
            },
            SectionSpec {
                name: b".reloc",
                rva: 0x7000,
                vsize: rel.len() as u32,
                data: &rel,
                characteristics: scn::READ,
            },
        ];
        let header = Header {
            machine: MACHINE_ARM,
            entry: 0x1004,
            image_base: 0x0040_0000,
            dll: false,
            relocs: Some(rp_kernel_pe::Dir {
                rva: 0x7000,
                size: rel.len() as u32,
            }),
        };
        let mut out = vec![0u8; 0x8000];
        let n = write(&mut out, &header, &specs)
            .map_err(|e| e.name())
            .unwrap();
        out.truncate(n);
        out
    }

    #[test]
    fn a_slot_off_a_page_is_refused_by_both_loads() {
        // kit os-0031: slot 6 began at ...642c; every 8-byte load in the
        // program faulted on the X51v. Both loads refuse any base off a page.
        let file = program();
        let mut sc = vec![0u8; SCRATCH];
        for at in [0xA9F7_642C, 0xA900_0004, 0xA900_0800] {
            assert_eq!(
                load(&file, &mut vec![0u8; SLOT], at, &mut sc),
                Err(Refused::Misaligned)
            );
            let mut slot = vec![0u8; SLOT];
            slot[..file.len()].copy_from_slice(&file);
            assert_eq!(
                load_in_place(&mut slot, file.len(), at, &mut sc),
                Err(Refused::Misaligned)
            );
        }
    }

    #[test]
    fn a_program_laid_out_in_its_own_slot_equals_the_two_buffer_load() {
        let file = program();
        let at = 0xA900_0000;
        let mut sc = vec![0u8; SCRATCH];
        let mut want = vec![0xEEu8; SLOT];
        let entry = load(&file, &mut want, at, &mut sc).unwrap();
        // The slot as the pool leaves it: the last program's bytes.
        let mut slot = vec![0xC3u8; SLOT];
        slot[..file.len()].copy_from_slice(&file);
        assert_eq!(load_in_place(&mut slot, file.len(), at, &mut sc), Ok(entry));
        assert!(slot == want, "the two loads differ");
        // An address was moved (not a view left as the file had it), and
        // the zeroed RAM reads zero.
        assert_eq!(
            &slot[0x3010..0x3014],
            &(at + 0x3010).to_le_bytes(),
            "a listed address"
        );
        assert_eq!(&slot[0x3FFE..0x4002], &(at + 0x3FFE).to_le_bytes());
        assert!(slot[0x6000..0x7000].iter().all(|&b| b == 0));
        assert!(slot[0x8000..].iter().all(|&b| b == 0));
        // At its preferred base too (nothing to fix).
        let mut want = vec![0u8; SLOT];
        load(&file, &mut want, 0x0040_0000, &mut sc).unwrap();
        let mut slot = vec![0x11u8; SLOT];
        slot[..file.len()].copy_from_slice(&file);
        load_in_place(&mut slot, file.len(), 0x0040_0000, &mut sc).unwrap();
        assert!(slot == want);
    }

    #[test]
    fn a_file_that_cannot_be_slid_into_place_is_refused_not_scrambled() {
        let file = program();
        let mut sc = vec![0u8; SCRATCH];
        let try_it = |f: &[u8], len: usize| {
            let mut slot = vec![0u8; SLOT];
            slot[..f.len()].copy_from_slice(f);
            load_in_place(&mut slot, len, 0xA900_0000, &mut vec![0u8; SCRATCH])
        };
        // Cut short: a section's bytes aren't all there.
        assert_eq!(try_it(&file, file.len() - 0x400), Err(Refused::NotProgram));
        // Longer than the slot, or no room for the table.
        assert_eq!(
            load_in_place(&mut vec![0u8; 512], 513, 0, &mut sc),
            Err(Refused::TooBig)
        );
        assert_eq!(
            load_in_place(&mut vec![0u8; SLOT], 0, 0, &mut [0u8; 8]),
            Err(Refused::TooBig)
        );
        // Junk and empty, as `load` refuses them.
        assert_eq!(try_it(&[], 0), Err(Refused::NotProgram));
        assert_eq!(try_it(&[0x4D; 512], 512), Err(Refused::NotProgram));
        // A section that lies later in the file than in the view (it would
        // be slid down onto bytes not yet moved): every section's file
        // offset is searched for in the section table and the first one's
        // raised past its address.
        let image = Image::parse(&file).map_err(|e| e.name()).unwrap();
        let first = image.sections().next().unwrap();
        let mut bad = file.clone();
        let raw = first.raw_offset.to_le_bytes();
        let rva = first.rva.to_le_bytes();
        let head = image.header_size as usize;
        let hit = (0..head - 12)
            .find(|&i| bad[i..i + 4] == rva && bad[i + 8..i + 12] == raw)
            .expect("the first section's row");
        bad[hit + 8..hit + 12].copy_from_slice(&(first.rva + 0x200).to_le_bytes());
        assert_eq!(try_it(&bad, bad.len()), Err(Refused::NotProgram));
    }

    #[test]
    fn junk_and_empty_files_are_refused() {
        let mut slot = vec![0u8; SLOT];
        let mut sc = vec![0u8; SCRATCH];
        assert_eq!(
            load(&[], &mut slot, 0xA900_0000, &mut sc),
            Err(Refused::NotProgram)
        );
        assert_eq!(
            load(&[0x4D; 512], &mut slot, 0xA900_0000, &mut sc),
            Err(Refused::NotProgram)
        );
        // An MZ header with nothing behind it.
        let mut f = vec![0u8; 512];
        f[..2].copy_from_slice(b"MZ");
        assert_eq!(
            load(&f, &mut slot, 0xA900_0000, &mut sc),
            Err(Refused::NotProgram)
        );
    }

    #[test]
    fn every_program_has_a_card_file_of_its_own() {
        for (i, (_, a)) in PROGRAMS.iter().enumerate() {
            for (_, b) in &PROGRAMS[i + 1..] {
                assert_ne!(a, b);
            }
            assert!(a.iter().all(u8::is_ascii_uppercase));
            assert_ne!(*a, CLASSIC.1);
        }
    }

    #[test]
    fn the_programs_are_in_the_api_s_order() {
        // A program's `Place::App(n)` and the shell's `OpenProgram(n)`
        // name the same app.
        assert_eq!(PROGRAMS.len(), rp_app::system::APPS.len());
        assert_eq!(GAMES.len(), rp_app::system::GAMES.len());
        for (g, want) in GAMES.iter().zip(rp_app::system::GAMES) {
            assert_eq!(g.name, want);
            assert!(g.large.is_multiple_of(1 << 20));
        }
        for ((name, _), api) in PROGRAMS.iter().zip(rp_app::system::APPS) {
            assert_eq!(*name, api);
        }
    }
}
