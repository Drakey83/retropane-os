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
/// delegation): each of the two programs built from the pages' crate now
/// drops the other's half at compile time (`rp-app-home`'s `only-ring` and
/// `only-music`): the ring's program 231 -> 154 KB of code, Music's 231 ->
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
}

/// Lays `file` out in `slot` (whose first byte is at address `at`),
/// relocated to it: the entry's address, or why not. `scratch` holds the
/// relocation table and a page ([`SCRATCH`] bytes; never on the stack: the
/// image's 24 KiB stack overflowed with them there, emu-apps 2026-11-14).
pub fn load(file: &[u8], slot: &mut [u8], at: u32, scratch: &mut [u8]) -> Result<u32, Refused> {
    if scratch.len() < SCRATCH {
        return Err(Refused::TooBig);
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

#[cfg(test)]
mod tests {
    use super::*;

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
