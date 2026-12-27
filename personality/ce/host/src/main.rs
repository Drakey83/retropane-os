//! RetroPane's Windows Mobile personality (ADR-0043): Game Mode's one
//! program, which loads an old program below itself, gives it our own
//! system libraries and starts it. For now the program is the one inside
//! it (`personality/ce/testprog`); from storage comes with the files.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
mod host {
    use rp_ce_api::{Dll, Entry, Key, Library, entry, sorted};
    use rp_ce_load::{Memory, describe, load};
    use rp_hal_ce::{At, HZ, Pages, guard, missing_at, start, ticks};
    use rp_hal_user::{LOG_MOST, exit, log};

    rp_hal_user::entry!(main);
    rp_hal_ce::missing!(missing);

    static PROGRAM: &[u8] = include_bytes!("../../testprog/hello-n.wmexe");

    /// The report of a program that wasn't loaded, or called a function
    /// that isn't here.
    const NOT_LOADED: u32 = 0xCE00_0001;
    const NOT_HERE: u32 = 0xCE00_0002;

    /// `coredll` as we have it: each name checked against the published
    /// list while this is built, then found by its number.
    static COREDLL: [Entry<At>; rp_hal_ce::COREDLL.len()] = {
        let ours = rp_hal_ce::COREDLL;
        let mut list = [entry(Dll::Coredll, ours[0].0, ours[0].1); rp_hal_ce::COREDLL.len()];
        let mut i = 1;
        while i < ours.len() {
            list[i] = entry(Dll::Coredll, ours[i].0, ours[i].1);
            i += 1;
        }
        sorted(list)
    };

    /// Our function for `key` of the library `dll`.
    fn function(dll: &[u8], key: Key<'_>) -> Option<u32> {
        match Dll::named(dll)? {
            Dll::Coredll => Library::new(Dll::Coredll, &COREDLL)
                .find(key)
                .map(At::address),
            _ => None,
        }
    }

    struct Own(Pages);

    impl Memory for Own {
        fn write(&mut self, off: u32, bytes: &[u8]) -> bool {
            self.0.write(off, bytes)
        }
        fn code(&mut self, off: u32, len: u32, write: bool) -> bool {
            self.0.code(off, len, write)
        }
        fn constants(&mut self, off: u32, len: u32) -> bool {
            self.0.constants(off, len)
        }
    }

    /// One line of the log, put together from its pieces.
    struct Line([u8; LOG_MOST as usize], usize);

    impl Line {
        const fn new() -> Self {
            Self([0; LOG_MOST as usize], 0)
        }
        fn put(&mut self, b: &[u8]) {
            for &c in b {
                if let Some(to) = self.0.get_mut(self.1) {
                    *to = c;
                    self.1 += 1;
                }
            }
        }
        fn number(&mut self, n: u32) {
            if n >= 10 {
                self.number(n / 10);
            }
            self.put(&[b'0' + (n % 10) as u8]);
        }
        fn say(&mut self) {
            self.put(b"\n");
            log(&self.0[..self.1]);
        }
    }

    fn main(_: u32, _: u32, _: u32, _: u32) -> ! {
        let mut line = Line::new();
        line.put(b"ce: ");
        let to = missing_at();
        let from = ticks();
        let got = match load(
            PROGRAM,
            |len| Pages::new(len).map(Own),
            function,
            |n| guard(n, to),
        ) {
            Ok(got) => got,
            Err(e) => {
                line.put(b"the program refused: ");
                line.put(e.name().as_bytes());
                line.say();
                exit(NOT_LOADED)
            }
        };
        let took = (ticks() - from) * 1_000_000 / u64::from(HZ);
        line.put(b"the program loaded in ");
        line.number(u32::try_from(took).unwrap_or(u32::MAX));
        line.put(b" us from its ");
        line.number(PROGRAM.len() as u32);
        line.put(b" bytes, ");
        line.number(got.len / 1024);
        line.put(b" KiB of pages at most, ");
        line.number(got.imports);
        line.put(b" functions imported, ");
        line.number(got.missing);
        line.put(b" not here");
        line.say();
        exit(start(got.pages.0, got.entry))
    }

    fn missing(which: u32) -> ! {
        let mut line = Line::new();
        line.put(b"ce: the program called ");
        describe(PROGRAM, which, |b| line.put(b));
        line.put(b", which isn't here: ended");
        line.say();
        exit(NOT_HERE)
    }
}
