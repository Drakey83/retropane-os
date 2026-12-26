//! App programs loaded from storage (the owner, 2026-11-14: every app its
//! own program, loaded when opened and released when left;
//! docs/design/app-scope.md).
//!
//! An app is a PE user image (`hal/user/user.x`, `xtask/src/userimg.rs`)
//! kept as a file: in internal storage once RetroPane is installed, on the
//! SD card in this test stage (the same file, only the storage under it
//! differs: bare metal first). Opening one reads the file into one buffer
//! (a press has often read it already), then lays it out in the program's
//! own memory ([`load`], `rp_kernel_os::room_open`), as much as it needs,
//! every absolute address relocated to where that is.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile ran each app as a
//! process from ROM or RAM, in one of 32 slots; a shell with its apps
//! compiled in (our first version) had to fit them all in one image; our
//! second gave each a fixed 320 KiB of the shell's own memory, read and
//! slid into shape there (R548), with a tenth app nowhere to go and every
//! press reading over whatever the slot held. Ours reads into one buffer
//! nothing else lives in and takes pages only as the program's own file
//! says, so an app costs storage until it is opened and only its own size
//! then; the copy from the buffer is the same work as the slide was.

use rp_kernel_pe::{Image, MACHINE_ARM, PAGE, Relocations, dir, scn};

/// The programs, in the Start menu's order: the name and the card file's
/// stem (`<stem>A.PAK`, ... as `cargo xtask load` puts them).
pub const PROGRAMS: [(&str, [u8; 5]); 10] = [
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
    // The films on the cards (R1111).
    ("Videos", *b"APVID"),
];

/// Where the program of `stem` stands in [`PROGRAMS`]: an index worked out
/// by the compiler, so a program added to the list moves nobody's.
///
/// # Panics
///
/// No program has the name (a build that asks for one stops).
#[must_use]
pub const fn at(stem: [u8; 5]) -> usize {
    let mut i = 0;
    while i < PROGRAMS.len() {
        let s = PROGRAMS[i].1;
        // (the stems share their first two letters)
        if s[2] == stem[2] && s[3] == stem[3] && s[4] == stem[4] {
            return i;
        }
        i += 1;
    }
    panic!("no program has this name")
}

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

/// The most memory a program may take, its zeroed RAM too: a room's
/// addresses (`rp_kernel_os::ROOM`). What it takes is what its file says,
/// in whole pages, and only while it is open or kept (O5 P5). Until then
/// each of nine had 320 KiB of the RAM pool for good (R779 M5a, R780),
/// open or not, and a tenth had nowhere to go.
pub const ROOM: usize = 1 << 20;
/// The largest app's file: the buffer an app's or a page's file is read
/// into, the press's read ahead too, before it is laid out in the app's
/// own memory (the largest, 2026-12-24: Music's, 343,552 B; `cargo xtask
/// cross` holds every app's file under it). TLS's program and the music
/// decoders' need none of it: they are laid into their own pages as they
/// are read ([`load_as_read`], R1057; TLS's 418 KB with Mozilla's roots
/// had made it 448 KiB).
pub const FILE: usize = 352 * 1024;
/// The buffer Game Mode's start keeps: the zeros written when the swap
/// file is first made, and a small game's file when the kernel lends no
/// megabytes for it (the probe game is 5,632 bytes). The apps and the
/// Classic desktop don't use it: they are read into their slots (R548;
/// it was their 224 KiB file buffer until 2026-12-05).
pub const GAME_FILE: usize = 64 * 1024;
/// The largest relocation table read.
pub const RELOCS: usize = 16 * 1024;
/// The scratch [`load`] needs, and the piece an app's memory is kept and
/// brought back by (`rp_draw::frozen::BLOCK`).
pub const SCRATCH: usize = RELOCS;
const _: () = assert!(SCRATCH >= rp_draw::frozen::BLOCK);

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
    /// No memory for it, or not all of it.
    NoMemory,
    /// The memory doesn't start on a page: the image's sections keep their
    /// alignment only from a page-aligned base (an 8-byte value read by
    /// `ldrd` faults on the X51v's ARMv5 off an 8-byte boundary; kit
    /// os-0031: slot 6 at ...642c, every Pages and Music open a DataAbort).
    Misaligned,
}

/// A program laid out: what the shell then needs to know of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placed {
    /// Its entry's address.
    pub entry: u32,
    /// Where what it may change starts (its data): its headers, code and
    /// constants lie before, on pages of their own. ([`Self::len`]: it has
    /// none it may change, so it is no app.)
    pub own: usize,
    /// The bytes it takes, zeroed RAM too: whole pages.
    pub len: usize,
}

/// Lays `file` out at address `at`, relocated to it. `room` makes the
/// memory, once the file is found good (how many bytes, zeroed, whole
/// pages, and `scratch` to use meanwhile; `false`: there isn't any);
/// `page` then hands each page to be
/// filled (`false`: it can't). `scratch` holds the relocation table
/// ([`SCRATCH`] bytes, never on the stack: the image's 24 KiB stack
/// overflowed with it there, emu-apps 2026-11-14).
#[allow(clippy::type_complexity)]
pub fn load(
    file: &[u8],
    at: u32,
    scratch: &mut [u8],
    room: &mut dyn FnMut(usize, &mut [u8]) -> bool,
    page: &mut dyn FnMut(usize, &mut dyn FnMut(&mut [u8; PAGE as usize])) -> bool,
) -> Result<Placed, Refused> {
    if !at.is_multiple_of(PAGE) {
        return Err(Refused::Misaligned);
    }
    let (image, len, own) = looked_at(file, scratch.len())?;
    let read = |off: u32, buf: &mut [u8]| -> Result<(), ()> {
        let off = off as usize;
        let src = off
            .checked_add(buf.len())
            .and_then(|end| file.get(off..end));
        buf.copy_from_slice(src.ok_or(())?);
        Ok(())
    };
    let rd = image.dirs[dir::BASERELOC];
    if !room(len, scratch) {
        return Err(Refused::NoMemory);
    }
    // The relocation table, read from the image's view.
    let table = scratch.get_mut(..rd.size as usize).ok_or(Refused::TooBig)?;
    image
        .read_view(rd.rva, table, read)
        .map_err(|_| Refused::NotProgram)?;
    let relocs = Relocations::new(table).map_err(|_| Refused::NotProgram)?;
    let delta = at.wrapping_sub(image.image_base);
    for p in 0..image.pages() {
        let mut whole = false;
        let there = page(p as usize, &mut |out| {
            whole = image.load_page(p, out, &relocs, delta, read).is_ok();
        });
        if !there || !whole {
            return Err(Refused::NotProgram);
        }
    }
    Ok(Placed {
        entry: at + image.entry,
        own,
        len,
    })
}

/// The image `file` starts with (its headers are enough), the bytes it
/// takes and where what it may change starts, once it is found good: ARM,
/// not too big, no code it could write, an entry, and a relocation table
/// `scratch` bytes hold.
fn looked_at(file: &[u8], scratch: usize) -> Result<(Image, usize, usize), Refused> {
    let image = Image::parse(file).map_err(|_| Refused::NotProgram)?;
    if image.machine != MACHINE_ARM {
        return Err(Refused::NotProgram);
    }
    let len = (image.pages() as usize) * PAGE as usize;
    if len > ROOM {
        return Err(Refused::TooBig);
    }
    if image.writable_code() {
        return Err(Refused::WritableCode);
    }
    if image.entry == 0 || image.entry >= image.image_size {
        return Err(Refused::NoEntry);
    }
    if image.dirs[dir::BASERELOC].size as usize > RELOCS.min(scratch) {
        return Err(Refused::TooBig);
    }
    let own = changes_from(&image);
    Ok((image, len, own))
}

/// The first bytes of a program's file [`load_as_read`] looks at: its
/// headers.
pub const HEAD: usize = 1024;

/// [`load`] with the file read as it goes (R1057): `next` fills what it can
/// of a buffer with the file's next bytes and says how many (0: the end;
/// `None`: it can't be read), and each piece is laid straight into the
/// program's own pages, relocated there once all of it has come. No buffer
/// holds the file, so none has to be as big as the biggest program.
///
/// Iterate: Windows CE mapped a file and read a page at each fault; ours
/// until 2026-12-24 kept the largest program's file in a buffer of the
/// RAM pool for good (448 KiB for TLS's roots). A PE file's sections lie
/// in the order of their addresses, so one read from end to end fills the
/// pages in one pass, 16 KB at a time through the scratch every load has.
#[allow(clippy::type_complexity)]
pub fn load_as_read(
    next: &mut dyn FnMut(&mut [u8]) -> Option<usize>,
    at: u32,
    scratch: &mut [u8],
    room: &mut dyn FnMut(usize, &mut [u8]) -> bool,
    page: &mut dyn FnMut(usize, &mut dyn FnMut(&mut [u8; PAGE as usize])) -> bool,
) -> Result<Placed, Refused> {
    if !at.is_multiple_of(PAGE) {
        return Err(Refused::Misaligned);
    }
    let mut head = [0u8; HEAD];
    let mut got = 0;
    while got < HEAD {
        match next(&mut head[got..]).ok_or(Refused::NotProgram)? {
            0 => break,
            n => got += n,
        }
    }
    let (image, len, own) = looked_at(&head[..got], scratch.len())?;
    if !room(len, scratch) {
        return Err(Refused::NoMemory);
    }
    // the bytes from `rva` in the pages, each page's part handed to `f`
    let mut over = |rva: usize, n: usize, f: &mut dyn FnMut(usize, &mut [u8])| -> bool {
        let mut k = 0;
        while k < n {
            let (p, off) = ((rva + k) / PAGE as usize, (rva + k) % PAGE as usize);
            let m = (n - k).min(PAGE as usize - off);
            if !page(p, &mut |out| f(k, &mut out[off..off + m])) {
                return false;
            }
            k += m;
        }
        true
    };
    let mut whole = true;
    let mut put = |file: usize, bytes: &[u8]| {
        image.lay(file as u32, bytes, |rva, part| {
            whole &= over(rva as usize, part.len(), &mut |k, out| {
                out.copy_from_slice(&part[k..k + out.len()]);
            });
        });
    };
    put(0, &head[..got]);
    let mut file = got;
    loop {
        match next(scratch).ok_or(Refused::NotProgram)? {
            0 => break,
            n => {
                put(file, &scratch[..n]);
                file += n;
            }
        }
    }
    // (a file cut short must not run as if it were whole)
    let ends = |s: &rp_kernel_pe::Section| s.raw_offset as usize + s.raw_size as usize;
    let end = image
        .sections()
        .filter(|s| s.characteristics & scn::UNINIT == 0)
        .map(ends)
        .max();
    if !whole || end.is_none_or(|e| file < e) {
        return Err(Refused::NotProgram);
    }
    // the relocation table out of the pages, then each page's values: the
    // four bytes before it as they were, those after it not yet touched
    let rd = image.dirs[dir::BASERELOC];
    let table = scratch.get_mut(..rd.size as usize).ok_or(Refused::TooBig)?;
    if !over(rd.rva as usize, table.len(), &mut |k, out| {
        table[k..k + out.len()].copy_from_slice(out);
    }) {
        return Err(Refused::NotProgram);
    }
    let relocs = Relocations::new(table).map_err(|_| Refused::NotProgram)?;
    let delta = at.wrapping_sub(image.image_base);
    let mut prev = [0u8; 4];
    for p in 0..image.pages() {
        let start = (p * PAGE) as usize;
        let mut after = [0u8; 4];
        if p + 1 < image.pages()
            && !over(start + PAGE as usize, 4, &mut |_, out| {
                after.copy_from_slice(out)
            })
        {
            return Err(Refused::NotProgram);
        }
        let mut was = [0u8; 4];
        let there = over(start, PAGE as usize, &mut |_, out| {
            if let Ok(out) = <&mut [u8; PAGE as usize]>::try_from(out) {
                was.copy_from_slice(&out[PAGE as usize - 4..]);
                relocs.apply(p, out, prev, after, delta);
            }
        });
        if !there {
            return Err(Refused::NotProgram);
        }
        prev = was;
    }
    Ok(Placed {
        entry: at + image.entry,
        own,
        len,
    })
}

/// Where what `image` may change starts: its first section it may write.
/// Its end (so it is refused as an app) when it has none, or when code or
/// constants lie after it: only the relocation table may, which is used up
/// once it is laid out.
fn changes_from(image: &Image) -> usize {
    let relocs = image.dirs[dir::BASERELOC].rva;
    let may = |s: &rp_kernel_pe::Section| s.characteristics & scn::WRITE != 0;
    let first = image.sections().filter(|s| may(s)).map(|s| s.rva).min();
    let from = first
        .filter(|&f| {
            image
                .sections()
                .all(|s| s.rva < f || may(s) || s.rva == relocs)
        })
        .unwrap_or(image.image_size);
    from.next_multiple_of(PAGE) as usize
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
    /// The bytes read before `at`'s and handed on ([`Self::next`]).
    gone: usize,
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

/// Whether a card log sector is sent in a sleep with `left` ticks to go,
/// when one took `cost` ticks lately: with a millisecond to spare (the card
/// programs it after, polled, never waited in). Until 2026-12-16 half the
/// sleep had to hold it: the loop's sleeps are 7.94 ms and the first cost 4,
/// so none ever did and 128 KB of log waited for a long sleep (today-0138).
#[must_use]
pub const fn log_fits(left: u32, cost: u32) -> bool {
    left >= cost.saturating_add(3250)
}

/// A sector's write cost after a sleep too short for it: down a 32nd, so
/// one slow write (11.6 ms, today-0138) holds the log off half a second,
/// not for the rest of the session.
#[must_use]
pub const fn log_cost_waited(cost: u32) -> u32 {
    cost - cost / 32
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
            gone: 0,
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
        self.gone + self.at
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
        if self.gone + self.at > 0 {
            PackEnd::Read(self.gone + self.at)
        } else {
            PackEnd::Missing
        }
    }

    /// The file's next bytes, at most `out`'s length, into `out`, for a
    /// reader that keeps none of them (R1057, [`load_as_read`]): how many
    /// (0: the end), `None` when it can't be read.
    pub fn next<D: rp_hal_api::BlockDevice>(
        &mut self,
        card: &mut D,
        start: u32,
        out: &mut [u8],
    ) -> Option<usize> {
        self.gone += core::mem::take(&mut self.at);
        while self.at == 0 && self.end.is_none() {
            self.step(card, start, out, out.len());
        }
        match self.end {
            Some(PackEnd::Missing | PackEnd::TooBig(_)) => None,
            _ => Some(self.at),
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

/// Where the file being read a piece at a time lies on the card (R1119),
/// so only its first piece looks for it; the pieces after are one read
/// each straight off the card.
///
/// Rule 0: the file system's way (Windows Mobile's `ReadFile`, Linux's) is
/// a handle held open, its place trusted while everyone writes through the
/// one cache. Here an app, the PC or a pulled card can change the volume
/// between two pieces: ours holds a number, no handle, and looks the file
/// up once more before its last piece, so what was deleted or replaced
/// meanwhile is never read out as whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilePlace {
    /// The path (hashed), the card's number.
    of: (u32, u32),
    /// Its first sector and its size, when it is one run.
    run: Option<(u32, u64)>,
}

impl FilePlace {
    /// Nothing looked for yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            of: (0, 0),
            run: None,
        }
    }

    /// `path`'s bytes from `at` into `out`, off the card numbered `id`
    /// whose volume is at `start`: how many (0: its end, or it isn't there
    /// as it was).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn read<D: rp_hal_api::BlockDevice>(
        &mut self,
        card: &mut D,
        start: u32,
        id: u32,
        path: &str,
        at: u64,
        out: &mut [u8],
    ) -> usize {
        let of = (
            path.bytes().fold(0x811C_9DC5, |h: u32, c| {
                (h ^ u32::from(c)).wrapping_mul(0x0100_0193)
            }),
            id,
        );
        let kept = self.run.filter(|_| self.of == of);
        if let Some((lba, size)) = kept {
            let n = size.saturating_sub(at).min(out.len() as u64) as usize;
            let last = at + n as u64 >= size;
            if last && Self::find(card, start, path) != kept {
                *self = Self::new();
                return 0;
            }
            return direct(card, lba, at, &mut out[..n]).map_or(0, |()| n);
        }
        *self = Self {
            of,
            run: Self::find(card, start, path),
        };
        if let Some((lba, size)) = self.run {
            let n = size.saturating_sub(at).min(out.len() as u64) as usize;
            return direct(card, lba, at, &mut out[..n]).map_or(0, |()| n);
        }
        // in pieces on the card: the file system finds each
        let mut got = 0;
        let ok = rp_fat::AnyVolume::mount(&mut *card, start).is_ok_and(|mut v| {
            crate::cardread::with(|scratch| {
                v.read_range(path, at, out.len() as u64, scratch, &mut |b| {
                    let k = b.len().min(out.len() - got);
                    out[got..got + k].copy_from_slice(&b[..k]);
                    got += k;
                })
                .is_ok()
            })
        });
        if ok { got } else { 0 }
    }

    /// `path`'s first sector and size, if it is one run.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn find<D: rp_hal_api::BlockDevice>(
        card: &mut D,
        start: u32,
        path: &str,
    ) -> Option<(u32, u64)> {
        let mut vol = rp_fat::AnyVolume::mount(&mut *card, start).ok()?;
        let (size, _) =
            crate::cardread::with(|scratch| vol.read_range(path, 0, 0, scratch, &mut |_| {}))
                .ok()?;
        vol.extent(path)
            .ok()
            .filter(|e| size > 0 && u64::from(e.sectors) * 512 >= size)
            .map(|e| (e.lba, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card holding `files` (name, bytes) and its volume's first sector.
    #[test]
    fn a_program_is_found_by_its_name_wherever_it_stands() {
        for (i, (name, stem)) in PROGRAMS.iter().enumerate() {
            assert_eq!(at(*stem), i, "{name}");
        }
        assert_eq!(PROGRAMS[at(*b"APMUS")].0, "Music");
    }

    #[test]
    fn the_card_logs_pieces_follow_what_a_sector_took() {
        let ms = 3250;
        // the loop's own sleeps (7.94 ms) hold one at the first cost
        assert!(log_fits(25_805, 4 * ms));
        assert!(!log_fits(20 * ms, 21 * ms));
        assert!(!log_fits(0, 0) && !log_fits(u32::MAX - 1, u32::MAX));
        // a slow one holds the log off half a second of such sleeps at most
        let mut cost = log_cost(4 * ms, 11_594 * 13 / 4);
        let mut waits = 0;
        while !log_fits(25_805, cost) {
            (cost, waits) = (log_cost_waited(cost), waits + 1);
        }
        assert!((2..=30).contains(&waits), "{waits}");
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

    /// R1119 (kit 18: a screen recording's sending held the OS up to 50 ms
    /// a pass, the file found again for each 1.9 KB): a file read a piece
    /// at a time is looked for at its first piece and once more before its
    /// last; between them a piece is at most three reads.
    #[test]
    fn a_file_sent_piece_by_piece_is_looked_for_once() {
        let a: Vec<u8> = (0..70_001u32).map(|i| (i * 7) as u8).collect();
        let (img, start) = card_of(&[("TESTPA.PAK", &a)]);
        let mut card = Counting(Card(img), 0);
        let (mut p, mut got, mut out) = (FilePlace::new(), Vec::new(), [0u8; 1920]);
        let mut dear = 0;
        loop {
            let was = card.1;
            let n = p.read(
                &mut card,
                start,
                1,
                "TESTPA.PAK",
                got.len() as u64,
                &mut out,
            );
            dear += u32::from(card.1 - was > 3);
            got.extend_from_slice(&out[..n]);
            if n < out.len() {
                break;
            }
        }
        assert!(got == a, "the same bytes");
        assert!(dear <= 2, "looked for {dear} times");
    }

    /// R1119: deleted while it is being read: never read out to its end.
    #[test]
    fn a_file_deleted_part_way_is_never_whole() {
        let a = vec![5u8; 9000];
        let (img, start) = card_of(&[("TESTPA.PAK", &a), ("TESTPB.PAK", &a)]);
        let mut card = Card(img);
        let (mut p, mut out) = (FilePlace::new(), [0u8; 1920]);
        let mut at = p.read(&mut card, start, 1, "TESTPA.PAK", 0, &mut out);
        assert_eq!(at, 1920);
        rp_fat::AnyVolume::mount(&mut card, start)
            .unwrap()
            .remove("TESTPA.PAK")
            .unwrap();
        loop {
            let n = p.read(&mut card, start, 1, "TESTPA.PAK", at as u64, &mut out);
            if n == 0 {
                break;
            }
            at += n;
        }
        assert!(at < a.len(), "{at} bytes said");
        // another file, or another card: looked for afresh
        assert_eq!(p.read(&mut card, start, 1, "TESTPB.PAK", 0, &mut out), 1920);
        assert_eq!(
            p.read(&mut card, start, 2, "TESTPB.PAK", 8990, &mut out),
            10
        );
        assert_eq!(p.read(&mut card, start, 2, "NONE.PAK", 0, &mut out), 0);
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

    /// R1057: a file taken a piece at a time and kept nowhere is the same
    /// bytes, whatever the piece, over the edge of its parts; a file not
    /// there is never an empty one.
    #[test]
    fn a_pack_taken_piece_by_piece_is_the_pack() {
        let a: Vec<u8> = (0..70_000u32).map(|i| (i * 7) as u8).collect();
        let b: Vec<u8> = (0..33_333u32).map(|i| (i * 3 + 1) as u8).collect();
        let (img, start) = card_of(&[("TESTPA.PAK", &a), ("TESTPB.PAK", &b)]);
        let want = [&a[..], &b[..]].concat();
        for piece in [512, 4096 + 7, SCRATCH, 1 << 20] {
            let (mut got, mut out) = (Vec::new(), vec![0u8; piece]);
            let mut r = PackRead::new(*b"TESTP");
            loop {
                match r.next(&mut Card(img.clone()), start, &mut out) {
                    Some(0) => break,
                    Some(n) => got.extend_from_slice(&out[..n]),
                    None => panic!("not read at {piece}"),
                }
            }
            assert!(got == want, "pieces of {piece}");
            assert_eq!(
                (r.end(), r.read()),
                (Some(PackEnd::Read(want.len())), want.len())
            );
        }
        let mut r = PackRead::new(*b"OTHER");
        assert_eq!(r.next(&mut Card(img), start, &mut [0; 512]), None);
        assert_eq!(r.end(), Some(PackEnd::Missing));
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
        program_ending(scn::READ)
    }

    /// The same, its last section (after its data) the relocations, or
    /// something else that it may not change.
    fn program_ending(last: u32) -> Vec<u8> {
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
                characteristics: last,
            },
        ];
        let header = Header {
            machine: MACHINE_ARM,
            entry: 0x1004,
            image_base: 0x0040_0000,
            dll: false,
            relocs: (last == scn::READ).then_some(rp_kernel_pe::Dir {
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

    /// `file` laid out at `at` in memory made when it is asked for: what
    /// `load` said, and the memory; and the same of it laid out as it is
    /// read (R1057), in pieces of several sizes.
    fn laid(file: &[u8], at: u32) -> (Result<Placed, Refused>, Vec<u8>) {
        let whole = laid_by(file, at, None);
        for piece in [1, 512, 4096 + 7, 1 << 20] {
            let read = laid_by(file, at, Some(piece));
            assert_eq!(read.0, whole.0, "as read, {piece} at a time");
            if whole.0.is_ok() {
                assert!(read.1 == whole.1, "as read, {piece} at a time");
            }
        }
        whole
    }

    fn laid_by(file: &[u8], at: u32, piece: Option<usize>) -> (Result<Placed, Refused>, Vec<u8>) {
        let mut sc = vec![0xA5u8; SCRATCH];
        let mem = core::cell::RefCell::new(Vec::new());
        let mut from = 0;
        let mut next = |out: &mut [u8]| {
            let n = out.len().min(piece.unwrap_or(0)).min(file.len() - from);
            out[..n].copy_from_slice(&file[from..from + n]);
            from += n;
            Some(n)
        };
        let mut room = |len: usize, sc: &mut [u8]| {
            // (making the room may use the scratch: `rooms::make_way`)
            sc.fill(0x5A);
            assert!(len.is_multiple_of(4096) && mem.borrow().is_empty());
            mem.borrow_mut().resize(len, 0u8);
            true
        };
        let mut page = |page: usize, fill: &mut dyn FnMut(&mut [u8; 4096])| {
            let mut m = mem.borrow_mut();
            let Some(p) = m.as_chunks_mut::<4096>().0.get_mut(page) else {
                return false;
            };
            fill(p);
            true
        };
        let r = match piece {
            None => load(file, at, &mut sc, &mut room, &mut page),
            Some(_) => load_as_read(&mut next, at, &mut sc, &mut room, &mut page),
        };
        (r, mem.into_inner())
    }

    #[test]
    fn a_base_off_a_page_is_refused() {
        // kit os-0031: slot 6 began at ...642c; every 8-byte load in the
        // program faulted on the X51v.
        let file = program();
        for at in [0xA9F7_642C, 0xA900_0004, 0xA900_0800] {
            let (r, mem) = laid(&file, at);
            assert_eq!((r, mem.len()), (Err(Refused::Misaligned), 0));
        }
    }

    #[test]
    fn a_program_takes_its_own_size_and_is_moved_there() {
        let file = program();
        let at = 0x8030_0000;
        let (r, mem) = laid(&file, at);
        // Its data starts at 0x3000; its relocations, after its zeroed
        // RAM, are the last thing in it.
        let want = Placed {
            entry: at + 0x1004,
            own: 0x3000,
            len: 0x8000,
        };
        assert_eq!((r, mem.len()), (Ok(want), 0x8000));
        // An address was moved (not a view left as the file had it), one
        // across two pages whole, and the zeroed RAM reads zero.
        assert_eq!(
            &mem[0x3010..0x3014],
            &(at + 0x3010).to_le_bytes(),
            "a listed address"
        );
        assert_eq!(&mem[0x3FFE..0x4002], &(at + 0x3FFE).to_le_bytes());
        assert!(mem[0x6000..0x7000].iter().all(|&b| b == 0));
        // At its preferred base the file's own bytes.
        let (r, mem) = laid(&file, 0x0040_0000);
        assert!(r.is_ok());
        assert_eq!(&mem[0x3010..0x3014], &0x0040_3010u32.to_le_bytes());
    }

    #[test]
    fn code_after_its_data_makes_it_no_app() {
        let f = program_ending(scn::READ | scn::CODE | scn::EXECUTE);
        let (r, mem) = laid(&f, 0x0040_0000);
        assert_eq!(r.map(|p| p.own), Ok(mem.len()));
    }

    #[test]
    fn no_memory_is_said_and_a_page_not_there_is_a_failure() {
        let file = program();
        let mut sc = vec![0u8; SCRATCH];
        let mut asked = 0;
        let mut never = |_: usize, _: &mut dyn FnMut(&mut [u8; 4096])| -> bool { panic!() };
        let r = load(
            &file,
            0,
            &mut sc,
            &mut |len, _| {
                asked = len;
                false
            },
            &mut never,
        );
        assert_eq!((r, asked), (Err(Refused::NoMemory), 0x8000));
        let r = load(&file, 0, &mut sc, &mut |_, _| true, &mut |_, _| false);
        assert_eq!(r, Err(Refused::NotProgram));
        // No room for the relocations.
        let r = load(&file, 0, &mut [0; 8], &mut |_, _| true, &mut never);
        assert_eq!(r, Err(Refused::TooBig));
    }

    #[test]
    fn junk_short_and_empty_files_are_refused() {
        let file = program();
        assert_eq!(
            laid(&file[..file.len() - 0x400], 0x8000_0000).0,
            Err(Refused::NotProgram)
        );
        for f in [&[][..], &[0x4D; 512]] {
            assert_eq!(laid(f, 0x8000_0000).0, Err(Refused::NotProgram));
        }
        // An MZ header with nothing behind it.
        let mut f = vec![0u8; 512];
        f[..2].copy_from_slice(b"MZ");
        assert_eq!(laid(&f, 0x8000_0000).0, Err(Refused::NotProgram));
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
