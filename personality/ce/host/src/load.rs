//! Loads a Windows Mobile program into its own process (ADR-0043 rules 1
//! to 5): its pages laid out and moved if they must be, every import
//! written into its table, then code made code and constants constant.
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

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_kernel_pe::{FillError, Image, Import, PAGE, Relocations, dir, for_each_import};

/// Where every program loads (`rp_hal_user::PROGRAM_VA`).
pub const BASE: u32 = 0x0001_0000;
/// A guard's length (`rp_hal_ce::GUARD`).
pub const GUARD: u32 = 16;

/// The program's pages, by RVA (`rp_hal_ce::Pages`).
pub trait Memory {
    /// `bytes` written at `off`: whether they fit.
    fn write(&mut self, off: u32, bytes: &[u8]) -> bool;
    /// Whole pages that can only be read and run from now on.
    fn code(&mut self, off: u32, len: u32) -> bool;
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

/// Reads the file.
fn reader(file: &[u8]) -> impl FnMut(u32, &mut [u8]) -> Result<(), ()> + '_ {
    move |off, buf| {
        let at = off as usize;
        let from = at
            .checked_add(buf.len())
            .and_then(|end| file.get(at..end))
            .ok_or(())?;
        buf.copy_from_slice(from);
        Ok(())
    }
}

/// Calls `f(number, dll in lower case, import, slot)` for every import.
fn imports(
    img: &Image,
    file: &[u8],
    mut f: impl FnMut(u32, &[u8], Import<'_>, u32),
) -> Result<(), Refused> {
    let mut n = 0;
    for_each_import(img, reader(file), |dll, what, slot| {
        let mut lower = [0u8; rp_kernel_pe::MAX_NAME];
        let name = &mut lower[..dll.len()];
        name.copy_from_slice(dll);
        name.make_ascii_lowercase();
        f(n, name, what, slot);
        n += 1;
    })
    .map_err(|_: FillError<()>| Refused::Damaged)
}

/// Our function for an import, by `resolve(dll, name)`. A number has no
/// name here yet: where `coredll`'s numbers may come from is ADR-0043's
/// open question.
fn ours(
    resolve: &impl Fn(&[u8], &[u8]) -> Option<u32>,
    dll: &[u8],
    what: Import<'_>,
) -> Option<u32> {
    match what {
        Import::Name { name, .. } => resolve(dll, name),
        Import::Ordinal(_) => None,
    }
}

/// The relocation table in the file (empty: none).
fn relocations<'a>(img: &Image, file: &'a [u8]) -> Option<&'a [u8]> {
    let d = img.dirs[dir::BASERELOC];
    if d.size == 0 {
        return Some(&[]);
    }
    let s = img
        .sections()
        .find(|s| d.rva >= s.rva && d.rva - s.rva < s.raw_size)?;
    let into = d.rva - s.rva;
    let at = s.raw_offset.checked_add(into)? as usize;
    let len = d.size.min(s.raw_size - into) as usize;
    file.get(at..at.checked_add(len)?)
}

/// Loads `file`. `pages(len)` makes the program's memory, zeroed;
/// `resolve` is our function for a name; `guard(number)` the code an
/// import with none points at.
///
/// # Errors
/// [`Refused`]: nothing of it may run.
pub fn load<M: Memory>(
    file: &[u8],
    pages: impl FnOnce(u32) -> Option<M>,
    resolve: impl Fn(&[u8], &[u8]) -> Option<u32>,
    guard: impl Fn(u32) -> [u32; 4],
) -> Result<Loaded<M>, Refused> {
    let img = Image::parse(file).map_err(|_| Refused::Damaged)?;
    if img.is_dll() {
        return Err(Refused::Library);
    }
    let table = relocations(&img, file).ok_or(Refused::Damaged)?;
    if img.image_base != BASE && table.is_empty() {
        return Err(Refused::Fixed);
    }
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
        missing += u32::from(ours(&resolve, dll, what).is_none());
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
            reader(file),
        )
        .map_err(|_| Refused::Damaged)?;
        if !mem.write(n * PAGE, &page) {
            return Err(Refused::Memory);
        }
    }
    let (mut at, mut wrote) = (size, true);
    imports(&img, file, |n, dll, what, slot| {
        let to = ours(&resolve, dll, what).unwrap_or_else(|| {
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

    // Each run of pages alike at once. A page both written and run (old
    // linkers put the import table in the code) is code: its table is
    // written already, and what writes to it after that is ended.
    let kind = |n: u32| match img.page_protection(n) {
        Some(p) if p.exec => 2u8,
        Some(p) if p.write => 0,
        _ => 1,
    };
    let mut from = 0;
    while from < img.pages() {
        let k = kind(from);
        let end = (from..img.pages())
            .find(|&n| kind(n) != k)
            .unwrap_or(img.pages());
        let (off, len) = (from * PAGE, (end - from) * PAGE);
        let done = match k {
            2 => mem.code(off, len),
            1 => mem.constants(off, len),
            _ => true,
        };
        if !done {
            return Err(Refused::Memory);
        }
        from = end;
    }
    if guards != 0 && !mem.code(size, guards) {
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
pub fn describe(file: &[u8], number: u32, mut put: impl FnMut(&[u8])) {
    let Ok(img) = Image::parse(file) else {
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

    const HELLO: &[u8] = include_bytes!("../../testprog/hello.wmexe");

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
        fn code(&mut self, off: u32, len: u32) -> bool {
            self.set(off, len, b'x')
        }
        fn constants(&mut self, off: u32, len: u32) -> bool {
            self.set(off, len, b'r')
        }
    }

    fn known(dll: &[u8], name: &[u8]) -> Option<u32> {
        (dll == b"coredll.dll" && name == b"malloc").then_some(0x7800_1000)
    }

    fn guard(n: u32) -> [u32; 4] {
        [1, 2, n, 4]
    }

    #[test]
    fn a_real_program_is_laid_out_bound_and_guarded() {
        let img = Image::parse(HELLO).ok().unwrap();
        let got = load(HELLO, Ram::new, known, guard).unwrap();
        assert_eq!((got.entry, got.imports, got.missing), (img.entry, 29, 28));
        let ram = &got.pages;
        // Its code can't be written, though its linker asked for both.
        assert_eq!(ram.1[(got.entry / PAGE) as usize], b'x');
        assert_eq!(*ram.1.last().unwrap(), b'x', "the guards");
        assert!(ram.1.contains(&b'w'), "its data");
        // Every slot holds our function, or its own guard with its number.
        let (mut bound, mut guards) = (0, 0);
        imports(&img, HELLO, |n, _, what, slot| {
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
        assert_eq!((bound, guards), (1, 28));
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
    fn a_missing_function_is_named() {
        let name = |n| {
            let mut s = Vec::new();
            describe(HELLO, n, |b| s.extend_from_slice(b));
            String::from_utf8(s).unwrap()
        };
        assert!(name(0).starts_with("coredll.dll "));
        assert_ne!(name(0), name(1));
        assert_eq!(name(29), "", "past the last");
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
