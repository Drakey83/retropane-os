//! Loads a Windows Mobile program into its own process (ADR-0043 rules 1
//! to 5): its pages laid out and moved if they must be, every import
//! written into its table, then each page given the rights its file asks for.
//!
//! Rule 0. Windows Mobile refuses a program with one import it can't find,
//! before it runs a line. Here such an import points at a guard of its own
//! that ends the program and names the function, and only if the program
//! calls it: most of what an old program imports it never calls (its C
//! library's failure paths), so far more programs run, and the first line
//! of the log says what the next one needs.
//!
//! Safe code, checked on the PC: the pages and the functions' addresses
//! come through [`Memory`] and `resolve`.

#![cfg_attr(not(any(test, feature = "pretend")), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod disk;
pub mod queue;
pub mod saves;
pub mod solid;
pub mod sys;
pub mod unwind;
pub mod view;
pub mod windows;

use rp_ce_api::Key;
use rp_kernel_pe::{FillError, Image, Import, PAGE, Relocations, dir, for_each_import};

/// Where every program loads (`rp_hal_user::PROGRAM_VA`).
pub const BASE: u32 = 0x0001_0000;
/// A guard's length (`rp_hal_ce::GUARD`).
pub const GUARD: u32 = 16;

/// The program's pages, by RVA (`rp_hal_ce::Pages`).
pub trait Memory {
    /// `bytes` written at `off`: whether they fit.
    fn write(&mut self, off: u32, bytes: &[u8]) -> bool;
    /// Whole pages that are run from now on; `write`: written too.
    fn code(&mut self, off: u32, len: u32, write: bool) -> bool;
    /// Whole pages that can only be read from now on.
    fn constants(&mut self, off: u32, len: u32) -> bool;
}

/// Why a program wasn't loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a program for this processor, or a damaged one.
    Damaged,
    /// A library, not a program.
    Library,
    /// It must run at another address and doesn't say how to move it.
    Fixed,
    /// The kernel gave no pages, or wouldn't change their rights.
    Memory,
    /// Its first instruction isn't in its code.
    Entry,
}

impl Refused {
    /// For the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Damaged => "not a Windows Mobile program, or a damaged one",
            Self::Library => "a library, not a program",
            Self::Fixed => "linked for another address, with no relocations",
            Self::Memory => "no memory for it",
            Self::Entry => "it starts outside its code",
        }
    }
}

/// A program ready to start.
#[derive(Debug, PartialEq, Eq)]
pub struct Loaded<M> {
    /// Its pages.
    pub pages: M,
    /// Their length, its guards' included.
    pub len: u32,
    /// Where it starts (RVA).
    pub entry: u32,
    /// Functions it imports, and how many of them we don't have.
    pub imports: u32,
    /// Those that end it if called.
    pub missing: u32,
}

/// What a page is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Data,
    Constants,
    Code,
    Both,
}

/// The program's file, read a piece at a time: `read(at, to)` fills `to`,
/// and says whether the file holds that much.
pub struct Source<R> {
    /// The file's bytes.
    pub size: u32,
    /// See above.
    pub read: R,
}

impl<R: FnMut(u32, &mut [u8]) -> bool> Source<R> {
    fn fill(&mut self, at: u32, to: &mut [u8]) -> Result<(), ()> {
        let end = u32::try_from(to.len()).ok().and_then(|n| at.checked_add(n));
        if end.is_some_and(|end| end <= self.size) && (self.read)(at, to) {
            Ok(())
        } else {
            Err(())
        }
    }

    /// What its first page says of it.
    fn image(&mut self) -> Result<Image, Refused> {
        // (in the heap: a page is more than a frame of the stack may be)
        let mut head = alloc::vec![0; PAGE as usize];
        let n = self.size.min(PAGE) as usize;
        self.fill(0, &mut head[..n])
            .map_err(|()| Refused::Damaged)?;
        Image::parse(&head[..n]).map_err(|_| Refused::Damaged)
    }
}

/// Calls `f(place, dll, import, slot)` for every import.
fn imports<R: FnMut(u32, &mut [u8]) -> bool>(
    img: &Image,
    file: &mut Source<R>,
    mut f: impl FnMut(u32, &[u8], Import<'_>, u32),
) -> Result<(), Refused> {
    let mut n = 0;
    for_each_import(
        img,
        |at, to| file.fill(at, to),
        |dll, what, slot| {
            f(n, dll, what, slot);
            n += 1;
        },
    )
    .map_err(|_: FillError<()>| Refused::Damaged)
}

/// How an import asks for its function.
fn key(what: Import<'_>) -> Key<'_> {
    match what {
        Import::Name { name, .. } => Key::Name(name),
        Import::Ordinal(n) => Key::Number(n),
    }
}

/// Where the relocation table is in the file, and its length (0: none).
fn relocations(img: &Image) -> Option<(u32, u32)> {
    let d = img.dirs[dir::BASERELOC];
    if d.size == 0 {
        return Some((0, 0));
    }
    let s = img
        .sections()
        .find(|s| d.rva >= s.rva && d.rva - s.rva < s.raw_size)?;
    let into = d.rva - s.rva;
    Some((
        s.raw_offset.checked_add(into)?,
        d.size.min(s.raw_size - into),
    ))
}

/// Loads `file`. `room(n)` lends `n` bytes until this returns;
/// `pages(len)` makes the program's memory, zeroed;
/// `resolve(dll, key)` is our function for an import; `guard(place)` the code an
/// import with none points at.
///
/// # Errors
/// [`Refused`]: nothing of it may run.
pub fn load<'r, M: Memory, R: FnMut(u32, &mut [u8]) -> bool>(
    file: &mut Source<R>,
    room: impl FnOnce(usize) -> Option<&'r mut [u8]>,
    pages: impl FnOnce(u32) -> Option<M>,
    resolve: impl Fn(&[u8], Key<'_>) -> Option<u32>,
    guard: impl Fn(u32) -> [u32; 4],
) -> Result<Loaded<M>, Refused> {
    let img = file.image()?;
    if img.is_dll() {
        return Err(Refused::Library);
    }
    let (at, len) = relocations(&img).ok_or(Refused::Damaged)?;
    let moved = img.image_base != BASE;
    if moved && len == 0 {
        return Err(Refused::Fixed);
    }
    // (read only if it is to be moved, and never more than the file holds)
    let len = if moved { len } else { 0 };
    if len > file.size {
        return Err(Refused::Damaged);
    }
    let table: &mut [u8] = match len {
        0 => &mut [],
        n => room(n as usize)
            .and_then(|r| r.get_mut(..n as usize))
            .ok_or(Refused::Memory)?,
    };
    file.fill(at, table).map_err(|()| Refused::Damaged)?;
    let table = Relocations::new(table).map_err(|_| Refused::Damaged)?;
    if !img
        .page_protection(img.entry / PAGE)
        .is_some_and(|p| p.exec)
    {
        return Err(Refused::Entry);
    }

    let size = img.pages() * PAGE;
    let (mut all, mut missing, mut inside) = (0, 0, true);
    imports(&img, file, |_, dll, what, slot| {
        all += 1;
        missing += u32::from(resolve(dll, key(what)).is_none());
        inside &= slot.is_multiple_of(4) && slot.checked_add(4).is_some_and(|e| e <= size);
    })?;
    if !inside {
        return Err(Refused::Damaged);
    }
    // The guards' pages lie after the image's (4096 imports a library at
    // most: `for_each_import`), so the sum can't wrap.
    let guards = (missing * GUARD).next_multiple_of(PAGE);
    let mut mem = pages(size + guards).ok_or(Refused::Memory)?;

    let mut page = [0u8; PAGE as usize];
    for n in 0..img.pages() {
        img.load_page(
            n,
            &mut page,
            &table,
            BASE.wrapping_sub(img.image_base),
            |at, to| file.fill(at, to),
        )
        .map_err(|_| Refused::Damaged)?;
        if !mem.write(n * PAGE, &page) {
            return Err(Refused::Memory);
        }
    }
    let (mut at, mut wrote) = (size, true);
    imports(&img, file, |n, dll, what, slot| {
        let to = resolve(dll, key(what)).unwrap_or_else(|| {
            for (i, w) in (0u32..).zip(guard(n)) {
                wrote &= mem.write(at + 4 * i, &w.to_le_bytes());
            }
            at += GUARD;
            BASE + at - GUARD
        });
        wrote &= mem.write(slot, &to.to_le_bytes());
    })?;
    if !wrote {
        return Err(Refused::Memory);
    }

    // Each run of pages alike at once. Both written and run stays both
    // (ADR-0043 rule 4: packed programs, and those that make code; ARMv5
    // runs any page it can read, so refusing would protect nothing).
    let kind = |n: u32| match img.page_protection(n) {
        Some(p) if p.exec && p.write => Kind::Both,
        Some(p) if p.exec => Kind::Code,
        Some(p) if p.write => Kind::Data,
        _ => Kind::Constants,
    };
    let mut from = 0;
    while from < img.pages() {
        let k = kind(from);
        let end = (from..img.pages())
            .find(|&n| kind(n) != k)
            .unwrap_or(img.pages());
        let (off, len) = (from * PAGE, (end - from) * PAGE);
        let done = match k {
            Kind::Both => mem.code(off, len, true),
            Kind::Code => mem.code(off, len, false),
            Kind::Constants => mem.constants(off, len),
            Kind::Data => true,
        };
        if !done {
            return Err(Refused::Memory);
        }
        from = end;
    }
    if guards != 0 && !mem.code(size, guards, false) {
        return Err(Refused::Memory);
    }
    Ok(Loaded {
        pages: mem,
        len: size + guards,
        entry: img.entry,
        imports: all,
        missing,
    })
}

/// Names import `number` of `file` for the log: `put` gets the pieces.
pub fn describe<R: FnMut(u32, &mut [u8]) -> bool>(
    file: &mut Source<R>,
    number: u32,
    mut put: impl FnMut(&[u8]),
) {
    let Ok(img) = file.image() else {
        return;
    };
    let _ = imports(&img, file, |n, dll, what, _| {
        if n != number {
            return;
        }
        put(dll);
        put(b" ");
        match what {
            Import::Name { name, .. } => put(name),
            Import::Ordinal(o) => {
                let mut d = [0u8; 5];
                let mut left = o;
                let mut i = d.len();
                loop {
                    i -= 1;
                    d[i] = b'0' + (left % 10) as u8;
                    left /= 10;
                    if left == 0 {
                        break;
                    }
                }
                put(b"@");
                put(&d[i..]);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_ce_api::{Dll, Entry, Library, entry, sorted};

    /// What `hello.c` and its start-up code import.
    const IMPORTS: u32 = 94;

    /// The same program, its imports by name and by number.
    const HELLO: &[u8] = include_bytes!("../../testprog/hello.wmexe");
    const BY_NUMBER: &[u8] = include_bytes!("../../testprog/hello-n.wmexe");

    /// A file in memory.
    fn from(file: &[u8]) -> Source<impl FnMut(u32, &mut [u8]) -> bool + '_> {
        Source {
            size: file.len() as u32,
            read: |at, to: &mut [u8]| {
                let at = at as usize;
                match file.get(at..at + to.len()) {
                    Some(b) => to.copy_from_slice(b),
                    None => return false,
                }
                true
            },
        }
    }

    /// What a program of the asks for that isn't here: `RP_CE_SCAN`, its
    /// file. `rp_hal_ce`'s own are printed too: it is not built on the PC.
    #[test]
    #[ignore = "needs RP_CE_SCAN"]
    fn a_programs_functions_that_are_not_here() {
        let file = std::fs::read(std::env::var("RP_CE_SCAN").unwrap()).unwrap();
        let mut source = from(&file);
        let img = source.image().unwrap();
        imports(&img, &mut source, |_, dll, what, _| {
            let k = key(what);
            let d = Dll::named(dll);
            if d.is_some_and(|d| crate::sys::find(d, k).is_some()) {
                return;
            }
            let name = match k {
                Key::Name(n) => String::from_utf8_lossy(n).into_owned(),
                Key::Number(n) => d
                    .and_then(|d| d.name_of(n))
                    .map_or_else(|| format!("number {n}"), String::from),
            };
            println!(
                "IMPORT {} {name}",
                String::from_utf8_lossy(dll).to_lowercase()
            );
        })
        .unwrap();
    }

    fn load<M: Memory>(
        file: &[u8],
        pages: impl FnOnce(u32) -> Option<M>,
        resolve: impl Fn(&[u8], Key<'_>) -> Option<u32>,
        guard: impl Fn(u32) -> [u32; 4],
    ) -> Result<Loaded<M>, Refused> {
        let mut room = vec![0; file.len()];
        super::load(&mut from(file), |_| Some(&mut room), pages, resolve, guard)
    }

    /// Pages as the kernel keeps them: a right given up stays so.
    #[derive(Debug, PartialEq, Eq)]
    struct Ram(Vec<u8>, Vec<u8>);

    impl Ram {
        fn new(len: u32) -> Option<Self> {
            assert_eq!(len % PAGE, 0);
            Some(Self(
                vec![0; len as usize],
                vec![b'w'; (len / PAGE) as usize],
            ))
        }
        fn set(&mut self, off: u32, len: u32, to: u8) -> bool {
            for p in &mut self.1[(off / PAGE) as usize..((off + len) / PAGE) as usize] {
                assert_eq!(*p, b'w', "rights only go down, once");
                *p = to;
            }
            true
        }
        fn word(&self, at: u32) -> u32 {
            let at = at as usize;
            u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap())
        }
    }

    impl Memory for Ram {
        fn write(&mut self, off: u32, bytes: &[u8]) -> bool {
            for i in 0..bytes.len() {
                assert_eq!(self.1[(off as usize + i) / PAGE as usize], b'w');
            }
            self.0[off as usize..off as usize + bytes.len()].copy_from_slice(bytes);
            true
        }
        fn code(&mut self, off: u32, len: u32, write: bool) -> bool {
            self.set(off, len, if write { b'b' } else { b'x' })
        }
        fn constants(&mut self, off: u32, len: u32) -> bool {
            self.set(off, len, b'r')
        }
    }

    fn known(dll: &[u8], what: Key<'_>) -> Option<u32> {
        static OURS: [Entry<u32>; 1] = sorted([entry(Dll::Coredll, "malloc", 0x7800_1000)]);
        Library::new(Dll::named(dll)?, &OURS).find(what)
    }

    fn guard(n: u32) -> [u32; 4] {
        [1, 2, n, 4]
    }

    #[test]
    fn a_real_program_is_laid_out_bound_and_guarded() {
        let img = Image::parse(HELLO).ok().unwrap();
        let got = load(HELLO, Ram::new, known, guard).unwrap();
        assert_eq!(
            (got.entry, got.imports, got.missing),
            (img.entry, IMPORTS, IMPORTS - 1)
        );
        let ram = &got.pages;
        // CeGCC's linker asks for code that can be written: it stays so.
        assert_eq!(ram.1[(got.entry / PAGE) as usize], b'b');
        assert_eq!(*ram.1.last().unwrap(), b'x', "the guards");
        assert!(ram.1.contains(&b'w'), "its data");
        // Every slot holds our function, or its own guard with its number.
        let (mut bound, mut guards) = (0, 0);
        imports(&img, &mut from(HELLO), |n, _, what, slot| {
            let to = ram.word(slot);
            if matches!(
                what,
                Import::Name {
                    name: b"malloc",
                    ..
                }
            ) {
                assert_eq!(to, 0x7800_1000);
                bound += 1;
            } else {
                assert_eq!(to, BASE + img.pages() * PAGE + guards * GUARD);
                assert_eq!(ram.word(to - BASE + 8), n);
                guards += 1;
            }
        })
        .unwrap();
        assert_eq!((bound, guards), (1, got.missing));
        // The bytes are the file's.
        let text = img.sections().next().unwrap();
        let (r, f, n) = (
            text.rva as usize,
            text.raw_offset as usize,
            text.raw_size.min(text.virtual_size) as usize,
        );
        assert_eq!(ram.0[r..r + n], HELLO[f..f + n]);
    }

    #[test]
    fn a_function_is_found_by_its_number() {
        let img = Image::parse(BY_NUMBER).ok().unwrap();
        let (mut by_number, mut malloc) = (0, 0);
        let got = load(BY_NUMBER, Ram::new, known, guard).unwrap();
        imports(&img, &mut from(BY_NUMBER), |_, _, what, slot| {
            by_number += u32::from(matches!(what, Import::Ordinal(_)));
            if got.pages.word(slot) == 0x7800_1000 {
                assert!(matches!(what, Import::Ordinal(1041)));
                malloc += 1;
            }
        })
        .unwrap();
        assert_eq!((by_number, malloc), (got.imports, 1));
        let mut s = Vec::new();
        describe(&mut from(BY_NUMBER), 0, |b| s.extend_from_slice(b));
        let s = String::from_utf8(s).unwrap();
        assert!(s.starts_with("COREDLL.dll @"), "{s}");
    }

    #[test]
    fn a_missing_function_is_named() {
        let name = |n| {
            let mut s = Vec::new();
            describe(&mut from(HELLO), n, |b| s.extend_from_slice(b));
            String::from_utf8(s).unwrap()
        };
        assert!(name(0).starts_with("COREDLL.dll "));
        assert_ne!(name(0), name(1));
        assert_eq!(name(IMPORTS), "", "past the last");
    }

    #[test]
    fn what_may_not_run_is_refused() {
        let with = |at: usize, b: &[u8]| {
            let mut f = HELLO.to_vec();
            f[at..at + b.len()].copy_from_slice(b);
            load(&f, Ram::new, known, guard).err()
        };
        let pe = u32::from_le_bytes(HELLO[0x3C..0x40].try_into().unwrap()) as usize;
        assert_eq!(with(0, b"ZM"), Some(Refused::Damaged));
        assert_eq!(with(pe + 23, &[0x21]), Some(Refused::Library));
        let base = 0x0040_0000u32.to_le_bytes();
        assert_eq!(with(pe + 24 + 28, &base), Some(Refused::Fixed));
        assert_eq!(with(pe + 24 + 16, &[0; 4]), Some(Refused::Entry));
        assert_eq!(
            load(HELLO, |_| None::<Ram>, known, guard).err(),
            Some(Refused::Memory)
        );
    }

    #[test]
    fn a_damaged_file_never_panics() {
        let all = |f: &[u8]| {
            let _ = load(f, Ram::new, known, guard);
        };
        for n in (0..HELLO.len()).step_by(61) {
            all(&HELLO[..n]);
        }
        let mut f = HELLO.to_vec();
        for at in 0..1024.min(f.len()) {
            for v in [0x00, 0x7F, 0xFF] {
                let was = core::mem::replace(&mut f[at], v);
                all(&f);
                f[at] = was;
            }
        }
    }
}
