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
//! Iterate, don't imitate (rule 0): Windows Mobile ran each app as a
//! process from ROM or RAM; a shell with its apps compiled in (our first
//! version) had to fit them all in one image. Ours keeps one slot and loads only
//! the app in use, from the same file format the kernel will start as a
//! process, so a new app costs storage, not image space or RAM.

use rp_kernel_pe::{Image, MACHINE_ARM, PAGE, Relocations, dir};

/// The programs, in the Start menu's order: the name and the card file's
/// stem (`<stem>A.PAK`, ... as `cargo xtask load` puts them).
pub const PROGRAMS: [(&str, [u8; 5]); 7] = [
    ("Calendar", *b"APCAL"),
    ("Contacts", *b"APCON"),
    ("Tasks", *b"APTSK"),
    ("Notes", *b"APNOT"),
    ("Calculator", *b"APCLC"),
    ("Settings", *b"APSET"),
    // The ring's pages beside Today (spb-pages.md SPB-7f).
    ("Pages", *b"APHOM"),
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
pub const SLOT: usize = 256 * 1024;
/// The largest program file read: the slot's size. A file whose program
/// fits the slot is never much bigger than it (its headers and the
/// relocations' few KB), so a smaller buffer only refused programs that
/// would run (2026-12-05: Contacts' file 201,728 bytes past 192 KiB,
/// its program 250 KiB of the slot's 256). 64 KB of the RAM pool more.
/// The better way, reading each page from the card straight into the slot
/// with no file buffer (192 KiB back), is R507.
pub const FILE: usize = SLOT;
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

#[cfg(test)]
mod tests {
    use super::*;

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
