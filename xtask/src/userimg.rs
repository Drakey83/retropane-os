//! User process images (ADR-0009, ADR-0016): a program linked by
//! `hal/user/user.x` (an ELF with its relocations kept) becomes a PE file
//! the kernel's loader maps at any base: `.text` (read + execute), `.rdata`
//! (read), `.data` (read + write, `.bss` included) and `.reloc` (a
//! `HIGHLOW` fix-up for every absolute address in them).
//!
//! The ELF is our own linker's output, but read as untrusted anyway: every
//! offset and size is bounds-checked, and a relocation type this packer
//! doesn't understand is an error, never silently dropped.

use std::path::Path;

use rp_kernel_pe::build::{self, Header, SectionSpec};
use rp_kernel_pe::{Dir, MACHINE_ARM, scn};

/// The base `user.x` links at (the PE's preferred base).
pub const BASE: u32 = 0x0001_0000;

/// The programs packaged, by crate name (`target/.../release/<name>.pe`).
pub const IMAGES: &[&str] = &[
    "rp-display-host",
    // Game Mode's test game (G7a), embedded in the test kernel.
    "rp-game-probe",
    // The organiser's app programs (docs/design/app-scope.md): loaded by
    // the shell when opened, released when left.
    "rp-app-calendar",
    "rp-app-contacts",
    "rp-app-tasks",
    "rp-app-notes",
    "rp-app-calculator",
    // Settings (O3-5) and the Classic desktop (O3-2), loaded the same way.
    "rp-app-settings",
    "rp-app-classic",
    // The ring's pages beside Today (spb-pages.md SPB-7f).
    "rp-app-home",
    // Wireless (docs/design/wireless.md): Wi-Fi and Bluetooth.
    "rp-app-wireless",
    // The full-screen Music app (R763).
    "rp-app-music",
    // The films on the cards (R1111).
    "rp-app-videos",
    // The PC and what syncs with it (R940).
    "rp-app-legacysync",
    // The cards' folders and files (R1352).
    "rp-app-files",
    "rp-app-install",
    // Run 2's touch and button test (R1151): put in Calculator's place on
    // the card for one run, never on a kit.
    "rp-drivertest",
    // The music decoders (os-slim F5): loaded by the shell when music
    // first needs them, let go after a minute of none.
    "rp-decode",
    // TLS (os-slim F6): loaded by the shell when a station first asks
    // for https://, let go after a minute with none.
    "rp-tls-program",
    // What runs a Windows Mobile program (ADR-0043), as Game Mode's one
    // program, above the program it loads ([`base`]).
    "rp-ce",
    // The film engine (R1111, ADR-0042 rule 10): loaded by the shell when
    // a film is wanted, let go when Videos is left.
    "rp-film-program",
];

/// Where a program of ours is linked: at [`BASE`], but the one that loads
/// others there itself (its `build.rs`; `layout::LARGE_BASE`).
fn base(name: &str) -> u32 {
    if name == "rp-ce" { 0x7800_0000 } else { BASE }
}

/// The program that runs old programs says so in its file, so that no other
/// game is given their files (`rp_today::oldfiles::is_host`).
fn say_host(name: &str, pe: &mut [u8]) {
    use rp_today::oldfiles::{HOST_AT, HOST_SAYS};
    if name == "rp-ce"
        && let Some(to) = pe.get_mut(HOST_AT..HOST_AT + HOST_SAYS.len())
    {
        to.copy_from_slice(&HOST_SAYS);
    }
}

const SHT_REL: u32 = 9;
const SHT_RELA: u32 = 4;
/// A section with no bytes in the file: zeroed RAM.
const SHT_NOBITS: u32 = 8;
/// ARM relocation types: absolute words (fixed up) and position-relative
/// ones (nothing to do when the whole image moves).
const R_ARM_NONE: u32 = 0;
const R_ARM_ABS32: u32 = 2;
const R_ARM_REL32: u32 = 3;
const R_ARM_CALL: u32 = 28;
const R_ARM_JUMP24: u32 = 29;
/// Thumb's calls and branches (cold code built as Thumb, ADR-0015, as
/// rp-pim's is): PC-relative, nothing to do when the whole image moves.
const R_ARM_THM_CALL: u32 = 10;
const R_ARM_THM_JUMP24: u32 = 30;
const R_ARM_THM_JUMP11: u32 = 102;
const R_ARM_THM_JUMP8: u32 = 103;
const R_ARM_THM_JUMP19: u32 = 51;
const R_ARM_TARGET1: u32 = 38;
const R_ARM_V4BX: u32 = 40;
const R_ARM_PREL31: u32 = 42;

struct Section<'a> {
    name: &'a str,
    kind: u32,
    addr: u32,
    offset: usize,
    size: usize,
    info: usize,
    link: usize,
}

/// The ELF's symbol table: SHT_SYMTAB.
const SHT_SYMTAB: u32 = 2;

/// Whether `name` is a veneer lld inserted that holds its target's absolute
/// address (`__ARMv5LongLdrPcThunk_`, `__ARMv7ABSLongThunk_`,...):
/// --emit-relocs lists no relocation for the linker's own veneers, so the
/// loader can't fix it and a call through it jumps to the address the
/// program was linked at (kit os-0018, 2026-12-11: the Pages app crashed on
/// one). The position-independent ones (`__ARMV5PILongThunk_`, from
/// `--pic-veneer`) jump by distance and are fine. The part before `Thunk`
/// is lld's kind; the rest is the target's name, never read.
fn absolute_veneer(name: &str) -> bool {
    name.split_once("Thunk")
        .is_some_and(|(kind, _)| kind.starts_with("__") && !kind.contains("PI"))
}

/// The names of the ELF's symbols that are [`absolute_veneer`]s.
fn absolute_veneers<'a>(elf: &'a [u8], secs: &[Section<'_>]) -> Result<Vec<&'a str>, String> {
    let mut out = Vec::new();
    for t in secs.iter().filter(|s| s.kind == SHT_SYMTAB) {
        let names = secs.get(t.link).ok_or("the symbols' names missing")?;
        let strtab = elf
            .get(names.offset..names.offset.checked_add(names.size).ok_or("overflow")?)
            .ok_or("symbol names outside the file")?;
        let table = elf
            .get(t.offset..t.offset.checked_add(t.size).ok_or("overflow")?)
            .ok_or("symbols outside the file")?;
        for e in table.as_chunks::<16>().0 {
            let at = u32::from_le_bytes([e[0], e[1], e[2], e[3]]) as usize;
            let name = strtab
                .get(at..)
                .and_then(|s| s.split(|&b| b == 0).next())
                .and_then(|s| std::str::from_utf8(s).ok())
                .unwrap_or("");
            if absolute_veneer(name) {
                out.push(name);
            }
        }
    }
    Ok(out)
}

fn u16_at(d: &[u8], at: usize) -> Result<u16, String> {
    d.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| format!("ELF truncated at {at:#x}"))
}

fn u32_at(d: &[u8], at: usize) -> Result<u32, String> {
    d.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| format!("ELF truncated at {at:#x}"))
}

fn sections(d: &[u8]) -> Result<(u32, Vec<Section<'_>>), String> {
    if d.get(..6) != Some(&[0x7F, b'E', b'L', b'F', 1, 1][..]) {
        return Err("not a little-endian ELF32 file".into());
    }
    if u16_at(d, 18)? != 40 {
        return Err("not an ARM ELF".into());
    }
    let entry = u32_at(d, 24)?;
    let shoff = u32_at(d, 32)? as usize;
    let shentsize = usize::from(u16_at(d, 46)?);
    let shnum = usize::from(u16_at(d, 48)?);
    let shstrndx = usize::from(u16_at(d, 50)?);
    if shentsize < 40 {
        return Err("bad section header size".into());
    }
    let header = |i: usize| -> Result<[u32; 10], String> {
        let at = shoff
            .checked_add(i.checked_mul(shentsize).ok_or("overflow")?)
            .ok_or("overflow")?;
        let mut h = [0u32; 10];
        for (k, v) in h.iter_mut().enumerate() {
            *v = u32_at(d, at + 4 * k)?;
        }
        Ok(h)
    };
    let names = header(shstrndx)?;
    let (names_at, names_len) = (names[4] as usize, names[5] as usize);
    let strtab = d
        .get(names_at..names_at.checked_add(names_len).ok_or("overflow")?)
        .ok_or("section names outside the file")?;
    let mut out = Vec::with_capacity(shnum);
    for i in 0..shnum {
        let h = header(i)?;
        let name_at = h[0] as usize;
        let name = strtab
            .get(name_at..)
            .and_then(|s| s.split(|&b| b == 0).next())
            .and_then(|s| std::str::from_utf8(s).ok())
            .ok_or("bad section name")?;
        out.push(Section {
            name,
            kind: h[1],
            addr: h[3],
            offset: h[4] as usize,
            size: h[5] as usize,
            info: h[7] as usize,
            link: h[6] as usize,
        });
    }
    Ok((entry, out))
}

/// The PE file for the ELF `elf`.
#[cfg(test)]
pub fn package(elf: &[u8]) -> Result<Vec<u8>, String> {
    package_at(elf, BASE)
}

/// [`package`] for a program linked at `base` (`user.x`'s
/// `__rp_image_base`): the PE prefers that base.
///
/// # Errors
/// As [`package`].
pub fn package_at(elf: &[u8], base: u32) -> Result<Vec<u8>, String> {
    let (entry, secs) = sections(elf)?;
    let bad = absolute_veneers(elf, &secs)?;
    if !bad.is_empty() {
        return Err(format!(
            "{} linker veneer(s) holding an absolute address no relocation lists \
             (link with --pic-veneer): {}",
            bad.len(),
            bad.join(", ")
        ));
    }
    let want = [
        (".text", scn::CODE | scn::EXECUTE | scn::READ),
        (".rdata", scn::READ),
        (".data", scn::READ | scn::WRITE),
    ];
    // (index, bytes, its size in memory, rva, flags)
    let mut kept: Vec<(usize, &[u8], u32, u32, u32)> = Vec::new();
    for (name, flags) in want {
        let Some(i) = secs.iter().position(|s| s.name == name) else {
            continue;
        };
        let s = &secs[i];
        if s.size == 0 {
            continue;
        }
        let rva = s
            .addr
            .checked_sub(base)
            .filter(|r| r.is_multiple_of(0x1000) && *r >= 0x1000)
            .ok_or_else(|| format!("{name} at {:#x}: not page-aligned past the base", s.addr))?;
        // Zeroed RAM (SHT_NOBITS, an app's state: emu-apps 2026-11-14)
        // has no bytes in the file: packed as memory the loader zeroes, not
        // as whatever the file held at its offset.
        let bytes = if s.kind == SHT_NOBITS {
            &[][..]
        } else {
            elf.get(s.offset..s.offset.checked_add(s.size).ok_or("overflow")?)
                .ok_or_else(|| format!("{name} outside the file"))?
        };
        // Its zeros at the end left to the loader, which zeroes a section
        // past its bytes (the same memory): a `.data` with initialised
        // words carries its `.bss` in the one section (user.x), and TLS's
        // program's 104 KB heap was 106 KB of zeros in its file (os-slim
        // F6). Whole words, so the file's next section stays aligned.
        let end = bytes
            .iter()
            .rposition(|&b| b != 0)
            .map_or(0, |i| (i + 4) & !3);
        let bytes = &bytes[..end.min(bytes.len())];
        kept.push((i, bytes, s.size as u32, rva, flags));
    }
    // Every absolute word in a kept section, by address.
    let mut fixups: Vec<u32> = Vec::new();
    for r in secs
        .iter()
        .filter(|s| s.kind == SHT_REL || s.kind == SHT_RELA)
    {
        if !kept.iter().any(|k| k.0 == r.info) {
            continue; // debug information and the like
        }
        if r.kind == SHT_RELA {
            return Err(format!("{}: RELA relocations not expected", r.name));
        }
        let table = elf
            .get(r.offset..r.offset.checked_add(r.size).ok_or("overflow")?)
            .ok_or_else(|| format!("{} outside the file", r.name))?;
        for e in table.as_chunks::<8>().0 {
            let at = u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
            let kind = e[4].into();
            match kind {
                R_ARM_ABS32 | R_ARM_TARGET1 => fixups.push(at),
                R_ARM_NONE | R_ARM_REL32 | R_ARM_CALL | R_ARM_JUMP24 | R_ARM_V4BX
                | R_ARM_PREL31 | R_ARM_THM_CALL | R_ARM_THM_JUMP24 | R_ARM_THM_JUMP11
                | R_ARM_THM_JUMP8 | R_ARM_THM_JUMP19 => {}
                other => {
                    return Err(format!(
                        "{}: relocation type {other} at {at:#x} not supported",
                        r.name
                    ));
                }
            }
        }
    }
    fixups.sort_unstable();
    fixups.dedup();
    // `.reloc`: one block per page, after the last section.
    let end = kept
        .iter()
        .map(|k| (k.3 + k.2).next_multiple_of(0x1000))
        .max()
        .ok_or("no code")?;
    let mut rel = vec![0u8; 16 + fixups.len() * 4 + 8 * fixups.len()];
    let mut len = 0;
    let mut i = 0;
    while i < fixups.len() {
        let rva = fixups[i] - base;
        let page = rva & !0xFFF;
        let mut offsets = Vec::new();
        while i < fixups.len() && (fixups[i] - base) & !0xFFF == page {
            offsets.push(((fixups[i] - base) & 0xFFF) as u16);
            i += 1;
        }
        len += build::reloc_block(&mut rel[len..], page, &offsets).map_err(|e| e.name())?;
    }
    rel.truncate(len);
    // An image at the large region's start always runs there
    // (`target::game`'s `load_image`): its table was never read, and stood
    // in the program's memory, 8 KB of the old programs' runner's 512.
    if base == rp_kernel_mm::layout::LARGE_BASE {
        rel.clear();
    }
    let mut specs: Vec<SectionSpec<'_>> = kept
        .iter()
        .map(|&(i, bytes, vsize, rva, flags)| SectionSpec {
            name: secs[i].name.as_bytes(),
            rva,
            vsize,
            data: bytes,
            characteristics: flags,
        })
        .collect();
    if !rel.is_empty() {
        specs.push(SectionSpec {
            name: b".reloc",
            rva: end,
            vsize: rel.len() as u32,
            data: &rel,
            characteristics: scn::READ,
        });
    }
    let header = Header {
        machine: MACHINE_ARM,
        image_base: base,
        entry: entry.checked_sub(base).ok_or("entry below the base")?,
        dll: false,
        relocs: (!rel.is_empty()).then_some(Dir {
            rva: end,
            size: rel.len() as u32,
        }),
    };
    let total: usize = 0x400 + specs.iter().map(|s| s.data.len() + 0x200).sum::<usize>();
    let mut out = vec![0u8; total];
    let n = build::write(&mut out, &header, &specs).map_err(|e| e.name())?;
    out.truncate(n);
    Ok(out)
}

/// What each app takes open, in KB (its zeroed RAM too, whole pages), as
/// built on 2026-12-28 for kit 23 (R1189). Against kit 21's: Classic was
/// 172 and Home 392 (choosing several, the photo grid and the pages since),
/// the music decoders 536 (Windows Media's three kinds), the films 576
/// (Windows Media Video 9, its frames kept for the next). Raised after
/// kit 23, against its own build symbol by symbol: Classic from 284 (its
/// slide show opens the photos itself: 38 KB, the JPEG decoder and the
/// picture's making), Music from 492 (covers and the dial made in slices:
/// 12 KB), Calendar from 260 (0.8 KB that crossed a page), Tasks from 236
/// (it lists 255 tasks, R689: 13.4 KB of its own store; its code is 0.3 KB
/// more). Classic down from 332 with the Game, Radar and Radio widgets in:
/// 380 as it was built, 252 built for size as the other pages are. Home from
/// 484 (2026-12-29): every game on the Games page has its own picture, a
/// tapped one is large at once and the tiles glide (R682): 19 KB, 13 once its
/// pixel work was shared; the RAM is only taken while a page is up.
/// The old programs' runner is not raised here: its 496 and [`MAY_GROW`] are
/// the owner's 512 KB (`size::OLD_PROGRAMS`, 2026-12-28), his to change.
const TAKES: &[(&str, usize)] = &[
    ("rp-app-calculator", 120),
    ("rp-app-calendar", 280),
    ("rp-app-classic", 252),
    ("rp-app-contacts", 296),
    // (6,144 rows of open folders kept, so that none is read twice, 300 KB;
    // the search's folders and finds, 160; both gone as it closes. The
    // design holds it to 1 MB: files-rule0)
    ("rp-app-files", 760),
    ("rp-app-install", 440),
    ("rp-app-home", 500),
    ("rp-app-legacysync", 108),
    ("rp-app-music", 512),
    ("rp-app-notes", 288),
    ("rp-app-settings", 264),
    ("rp-app-tasks", 260),
    ("rp-app-videos", 264),
    ("rp-app-wireless", 172),
    ("rp-ce", 496),
    ("rp-decode", 616),
    ("rp-display-host", 8),
    // (from 56 on 2026-12-30: the 26 rounds that look for a way of writing SD
    // cards that loses nothing, R1344; a test, its RAM taken only while open)
    ("rp-drivertest", 60),
    ("rp-film-program", 904),
    ("rp-game-probe", 20),
    ("rp-tls-program", 524),
];

/// How much an app may grow past its [`TAKES`] before the build stops.
const MAY_GROW: usize = 16;

/// What the emulator's own build of `rp-ce` (`RP_CE_MODEL`, never in a kit)
/// may take past the X51v's: the names of Windows Mobile's functions, for
/// its log, the pictures' unpacking (its constants are 72 KB more on
/// 2026-12-28) and the last calls kept to be told when a program ends (16 KB,
/// 2026-12-29: 628 KB laid out against the X51v's 532 that day). 104 since
/// 2026-12-30, with 130 functions' names more: 630,784 bytes laid out against
/// the X51v's 524,288 from the same source. The X51v's build carries none of
/// it and is held to its own [`TAKES`].
pub fn for_the_model(name: &str) -> usize {
    let on = ["RP_CE_MODEL", "RP_CE_TELL"];
    let on = name == "rp-ce" && on.iter().any(|v| std::env::var_os(v).is_some());
    if on { 104 * 1024 } else { 0 }
}

/// Whether app `name` takes no more memory open (`len` bytes) than it may.
///
/// Iterate: until R1189 the 352 KiB buffer every app's file was read into
/// was what stopped one from growing, by chance and only the largest. An
/// app has 1 MiB of addresses now, so each is held to its own size: more
/// is a decision, made here with its reason, not something found later in
/// the free memory.
fn grown(name: &str, len: usize) -> Result<(), String> {
    match TAKES.iter().find(|(n, _)| *n == name) {
        Some(&(_, kb)) if len > (kb + MAY_GROW) * 1024 => Err(format!(
            "{name}.pe takes {} KB open, more than {MAY_GROW} past its {kb} (userimg::TAKES): make it smaller, or raise its number there and say why",
            len / 1024
        )),
        Some(_) => Ok(()),
        None => Err(format!(
            "{name}.pe takes {} KB open and has no size to be held to: give it one (userimg::TAKES)",
            len / 1024
        )),
    }
}

/// Packages every program in [`IMAGES`] built in `release` (next to it,
/// `<name>.pe`), reporting its sizes.
pub fn package_all(release: &Path) -> Result<(), String> {
    // (every one past its size said at once: a build takes minutes)
    let mut past = Vec::new();
    for name in IMAGES {
        let elf_path = release.join(name);
        let elf = std::fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
        let mut pe = package_at(&elf, base(name)).map_err(|e| format!("{name}: {e}"))?;
        say_host(name, &mut pe);
        // It must load (kit os-0030's emulator check: the Pages and Music
        // programs, laid out past their slot, passed the build and never
        // opened on the device), at an address like the device's, a piece
        // of its file at a time as the shell reads it (R1057, R1189).
        use rp_today::program::{ROOM, SCRATCH, load_as_read};
        let mut memory = vec![[0u8; 4096]; ROOM / 4096];
        let mut from = 0;
        let mut next = |out: &mut [u8]| {
            let n = out.len().min(pe.len() - from);
            out[..n].copy_from_slice(&pe[from..from + n]);
            from += n;
            Some(n)
        };
        let placed = load_as_read(
            &mut next,
            0x8030_0000,
            &mut vec![0u8; SCRATCH],
            &mut |len, _| len <= ROOM,
            &mut |p, fill| memory.get_mut(p).map(fill).is_some(),
        )
        .map_err(|why| format!("{name}.pe doesn't load in an app's own memory ({why:?})"))?;
        past.extend(grown(name, placed.len.saturating_sub(for_the_model(name))).err());
        let pages = placed.len / 4096;
        let out = release.join(format!("{name}.pe"));
        // R1036, R1041 (2026-12-24; the kit's stage and load each compiled
        // the kernel and rp-today again, ten minutes): the kernel's build
        // watches these files, so one written again with the same bytes, a
        // new time, rebuilt it and the OS on every packaging. Its time kept
        // when nothing changed.
        if std::fs::read(&out).ok().as_deref() != Some(&pe[..]) {
            std::fs::write(&out, &pe).map_err(|e| format!("{}: {e}", out.display()))?;
        }
        // the file, and what it takes open, its zeroed RAM too
        eprintln!(
            "    {name}.pe: {} bytes, {} laid out ({pages} pages, its own from {})",
            pe.len(),
            placed.len,
            placed.own
        );
    }
    if past.is_empty() {
        Ok(())
    } else {
        Err(past.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_kernel_pe::Image;

    /// One program's file size without the hour's `cross` (a look, no
    /// check): `RP_ELF=<its elf> cargo test -p xtask one_programs_file -- --ignored --nocapture`.
    #[test]
    #[ignore = "a look at one built program (RP_ELF)"]
    fn one_programs_file() {
        let elf = std::fs::read(std::env::var_os("RP_ELF").expect("RP_ELF")).unwrap();
        // (`RP_NAME` its name, `RP_PE` where to put the file: one program made
        // again for a device run without the image's minutes)
        let name = std::env::var("RP_NAME").unwrap_or_default();
        let mut pe = package_at(&elf, base(&name)).unwrap();
        say_host(&name, &mut pe);
        println!("file: {} bytes", pe.len());
        if let Some(to) = std::env::var_os("RP_PE") {
            std::fs::write(to, &pe).unwrap();
        }
    }

    /// R1189: every program is held to the memory in [`TAKES`].
    #[test]
    fn a_program_that_grew_stops_the_build() {
        for name in IMAGES {
            let kb = TAKES.iter().find(|(n, _)| n == name).expect(name).1;
            assert_eq!(grown(name, kb * 1024), Ok(()));
            if *name == "rp-ce" {
                assert_eq!((kb + MAY_GROW) as u64 * 1024, crate::size::OLD_PROGRAMS);
            }
            assert_eq!(grown(name, (kb + MAY_GROW) * 1024), Ok(()));
            let more = grown(name, (kb + MAY_GROW) * 1024 + 4096);
            assert!(more.is_err_and(|e| e.contains("say why")), "{name}");
        }
        assert!(
            grown("rp-app-new", 4096).is_err(),
            "a new one is given a size"
        );
    }

    #[test]
    fn a_veneer_holding_an_absolute_address_is_told_apart() {
        // lld's absolute kinds (ARMv5's interworking one crashed kit os-0018)
        for bad in [
            "__ARMv5LongLdrPcThunk__RNvMs0_NtCs_6rp_pim5store5Store3rec",
            "__ARMv5ABSLongThunk_x",
            "__ARMv7ABSLongThunk_x",
            "__Thumbv7ABSLongThunk_x",
            "__ARMv4ABSLongBXThunk_x",
        ] {
            assert!(absolute_veneer(bad), "{bad}");
        }
        // position-independent ones, and names that only look alike (a
        // target whose own name holds "PI" or "Thunk")
        for good in [
            "__ARMV5PILongThunk_x",
            "__ARMV7PILongThunk_x",
            "__ThumbV7PILongThunk_x",
            "__ARMv4PILongBXThunk_x",
            "main",
            "R_Thunker",
            "_RNv3PIck5Thunk",
        ] {
            assert!(!absolute_veneer(good), "{good}");
        }
        // the target's name never counts: an absolute kind stays one
        assert!(absolute_veneer("__ARMv5LongLdrPcThunk_PIck"));
    }

    /// A minimal ARM ELF: `.text` at the base's first page with `code`, and
    /// `.rel.text` with `rels` (offset in `.text`, type).
    fn elf(code: &[u8], text_addr: u32, rels: &[(u32, u8)]) -> Vec<u8> {
        let names = b"\0.text\0.rel.text\0.shstrtab\0";
        let mut rel = Vec::new();
        for &(off, kind) in rels {
            rel.extend_from_slice(&(text_addr + off).to_le_bytes());
            rel.extend_from_slice(&u32::from(kind).to_le_bytes());
        }
        let text_at = 52;
        let rel_at = text_at + code.len();
        let names_at = rel_at + rel.len();
        let sh_at = (names_at + names.len()).next_multiple_of(4);
        let mut d = vec![0u8; sh_at + 4 * 40];
        d[..6].copy_from_slice(&[0x7F, b'E', b'L', b'F', 1, 1]);
        d[18..20].copy_from_slice(&40u16.to_le_bytes());
        d[24..28].copy_from_slice(&text_addr.to_le_bytes());
        d[32..36].copy_from_slice(&(sh_at as u32).to_le_bytes());
        d[46..48].copy_from_slice(&40u16.to_le_bytes());
        d[48..50].copy_from_slice(&4u16.to_le_bytes());
        d[50..52].copy_from_slice(&3u16.to_le_bytes());
        d[text_at..rel_at].copy_from_slice(code);
        d[rel_at..names_at].copy_from_slice(&rel);
        d[names_at..names_at + names.len()].copy_from_slice(names);
        let mut sh = |i: usize, f: [u32; 10]| {
            for (k, v) in f.iter().enumerate() {
                let at = sh_at + i * 40 + 4 * k;
                d[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        };
        sh(
            1,
            [
                1,
                1,
                6,
                text_addr,
                text_at as u32,
                code.len() as u32,
                0,
                0,
                4,
                0,
            ],
        );
        sh(
            2,
            [
                7,
                SHT_REL,
                0,
                0,
                rel_at as u32,
                rel.len() as u32,
                0,
                1,
                4,
                8,
            ],
        );
        sh(
            3,
            [17, 3, 0, 0, names_at as u32, names.len() as u32, 0, 0, 1, 0],
        );
        d
    }

    #[test]
    fn absolute_words_become_highlow_fixups_and_branches_dont() {
        let code = [0u8; 64];
        let pe = package(&elf(&code, BASE + 0x1000, &[(8, 2), (20, 28), (40, 38)])).unwrap();
        let image = Image::parse(&pe).ok().expect("the packed image parses");
        assert_eq!((image.image_base, image.entry), (BASE, 0x1000));
        let d = image.dirs[rp_kernel_pe::dir::BASERELOC];
        let s = image.sections().find(|s| s.rva == d.rva).unwrap();
        let rel = &pe[s.raw_offset as usize..][..d.size as usize];
        // One block for page 0x1000: offsets 8 and 40 (types 2 and 38), not
        // the branch (28).
        assert_eq!(&rel[..4], &0x1000u32.to_le_bytes());
        let entries: Vec<u16> = rel[8..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .filter(|&e| e != 0)
            .collect();
        assert_eq!(entries, [0x3008, 0x3028]);
        assert!(!image.writable_code());
    }

    #[test]
    fn a_sections_zeros_at_its_end_are_left_to_the_loader() {
        // four bytes, then zeros to the section's end (os-slim F6: a
        // program's heap after its initialised data)
        let mut code = [0u8; 64];
        code[..4].copy_from_slice(&[1, 2, 3, 4]);
        let pe = package(&elf(&code, BASE + 0x1000, &[])).unwrap();
        let image = Image::parse(&pe).ok().expect("the packed image parses");
        let s = image.sections().find(|s| s.rva == 0x1000).unwrap();
        // its memory whole; in the file only its words up to the last
        // non-zero one, the rest zeroed by the loader
        assert_eq!(s.mem_size(), 64);
        assert_eq!(s.raw_size, 4);
        assert_eq!(&pe[s.raw_offset as usize..][..4], &[1, 2, 3, 4]);
        // all zeros: no bytes at all
        let pe = package(&elf(&[0u8; 64], BASE + 0x1000, &[])).unwrap();
        let image = Image::parse(&pe).ok().expect("the packed image parses");
        let s = image.sections().find(|s| s.rva == 0x1000).unwrap();
        assert_eq!((s.mem_size(), s.raw_size), (64, 0));
    }

    #[test]
    fn hostile_or_unexpected_input_is_refused() {
        let code = [0u8; 16];
        assert!(package(b"not an elf").is_err());
        // only the old programs' host says it is one, and loads as before
        let mut pe = package(&elf(&code, BASE + 0x1000, &[(8, 2)])).unwrap();
        say_host("rp-game-probe", &mut pe);
        assert!(!rp_today::oldfiles::is_host(&pe));
        let before = Image::parse(&pe).map(|i| i.entry).ok();
        say_host("rp-ce", &mut pe);
        assert!(rp_today::oldfiles::is_host(&pe));
        assert_eq!(Image::parse(&pe).map(|i| i.entry).ok(), before);
        assert!(package(&elf(&code, BASE + 0x1000, &[])[..60]).is_err());
        // A relocation type this packer doesn't understand.
        assert!(package(&elf(&code, BASE + 0x1000, &[(0, 43)])).is_err());
        // Code not page-aligned, or below the image's first page.
        assert!(package(&elf(&code, BASE + 0x1004, &[])).is_err());
        assert!(package(&elf(&code, BASE, &[])).is_err());
        // Section offsets past the end.
        let mut bad = elf(&code, BASE + 0x1000, &[]);
        let sh_at = u32::from_le_bytes(bad[32..36].try_into().unwrap()) as usize;
        bad[sh_at + 40 + 16..sh_at + 40 + 20].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        assert!(package(&bad).is_err());
        // Every truncation of a valid file fails cleanly (no panic).
        let good = elf(&code, BASE + 0x1000, &[(4, 2)]);
        for n in 0..good.len() {
            let _ = package(&good[..n]);
        }
    }
}
