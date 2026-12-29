//! RetroPane's Windows Mobile personality (ADR-0043): Game Mode's one
//! program, which loads an old program below itself, gives it our own
//! system libraries and starts it. The program is the first file on the
//! list the shell made of what it may read (ADR-0043 rule 8).

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
extern crate alloc;

#[cfg(target_os = "none")]
mod device;

#[cfg(target_os = "none")]
mod sound;

#[cfg(target_os = "none")]
mod host {
    use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use rp_ce_api::traps::Trap;
    use rp_ce_api::{Dll, Entry, Key, Library, entry, sorted};
    use rp_ce_load::disk::Disk;
    use rp_ce_load::saves::{self, How, error};
    use rp_ce_load::sys::desk::{Desk, Input, Screen};
    use rp_ce_load::sys::tape::Tape;
    use rp_ce_load::sys::tape::reel::Reel;
    use rp_ce_load::sys::wave::Heard;
    use rp_ce_load::sys::{self, Machine, SYSTEM, Sys};
    use rp_ce_load::view::{Path, View};
    use rp_ce_load::windows::Rect;
    use rp_ce_load::{Memory, Source, describe, load};
    use rp_hal_ce::{
        About, At, Block, Change, FLOATS, HZ, LONGEST, Opened, Pages, Program, Reader, Shared,
        WAYS, Where, exit, go, guard, list_word, missing_at, nap, serve_faults, set_last_error,
        start, stir, take_list, ticks, way,
    };
    use rp_hal_user::{
        FILE_BLOCK, LOG_MOST, fault_end, log, space_units, space_write, tape_blocks, tape_write,
    };
    use rp_kernel_gamemode::space::UNIT;

    rp_hal_ce::program!(main, our_fault);
    rp_hal_ce::calls!(answer);
    rp_hal_ce::missing!(missing);
    rp_hal_ce::faulted!(faulted);
    rp_hal_ce::libraries!(library, function_of);
    rp_hal_ce::files!(FOLDER);

    #[global_allocator]
    static HEAP: rp_hal_ce::Heap = rp_hal_ce::Heap;

    /// The report of a program that wasn't loaded, or called a function
    /// that isn't here.
    const NOT_LOADED: u32 = 0xCE00_0001;
    const NOT_HERE: u32 = 0xCE00_0002;

    const PANIC: u32 = 0xCE00_00EE;

    fn our_fault(at: Option<&core::panic::Location<'_>>) -> ! {
        let mut line = Line::new();
        line.put(b"ce: our own fault, ");
        if let Some(at) = at {
            line.put(at.file().as_bytes());
            line.put(b" line ");
            line.number(at.line());
        }
        line.say();
        exit(PANIC)
    }

    /// The program's process, as the libraries in safe code have it.
    struct Process;

    static DESK: Shared<Desk> = Shared::new(Desk::new());

    /// Where [`SYSTEM`]'s functions are.
    static CALLED: [At; SYSTEM.len()] = {
        let ours = rp_hal_ce::COREDLL;
        let mut all = [ours[0].1; SYSTEM.len()];
        let mut k = 0;
        while k < all.len() {
            let mut i = 0;
            // (a name that isn't there stops the build)
            while !same(ours[i].0, SYSTEM[k]) {
                i += 1;
            }
            all[k] = ours[i].1;
            k += 1;
        }
        all
    };

    const fn same(a: &str, b: &str) -> bool {
        let (a, b) = (a.as_bytes(), b.as_bytes());
        let mut k = 0;
        while k < a.len() && k < b.len() && a[k] == b[k] {
            k += 1;
        }
        k == a.len() && k == b.len()
    }

    impl Machine for Process {
        fn read(&self, at: u32, to: &mut [u8]) {
            Program.read(at, to);
        }
        fn write(&self, at: u32, from: &[u8]) {
            Program.write(at, from);
        }
        fn bytes(&self, at: u32, len: usize, f: &mut dyn FnMut(&mut [u8])) {
            Program.bytes(at, len, f);
        }
        fn call(&self, f: u32, a: [u32; 4]) -> u32 {
            Program.call(f, a)
        }
        fn system(&self, which: Sys, a: [u32; 4]) -> u32 {
            Program.call(CALLED[which as usize].address(), a)
        }
        fn error(&self, e: u32) {
            set_last_error(e);
        }
        fn exit(&self, code: u32) -> ! {
            given_back();
            exit(code)
        }
        fn thread(&self) -> usize {
            Program.thread()
        }
        fn desk(&self, f: &mut dyn FnMut(&mut Desk)) {
            DESK.with(f);
        }
        fn wake(&self, place: usize) {
            stir(place);
        }
        fn nap(&self, ms: u32) {
            nap(ms);
        }
        fn input(&self) -> Option<Input> {
            super::device::input()
        }
        fn screen(&self) -> (i32, i32) {
            super::device::size()
        }
        fn show(&self, s: Screen, part: Rect) {
            super::device::show(s, part);
            if !SHOWN.load(Relaxed) && !SHOWN.swap(true, Relaxed) {
                note("its first picture is on the screen", b"", None);
            }
        }
        fn voice(&self, rate: u32, channels: u32) -> Option<u32> {
            super::sound::open(rate, channels)
        }
        fn voice_end(&self, v: u32) {
            super::sound::close(v);
        }
        fn voice_loud(&self, v: u32, loud: u32) {
            super::sound::loud(v, loud);
        }
        fn voice_hold(&self, v: u32, still: bool) {
            super::sound::hold(v, still);
        }
        fn heard(&self, v: u32) -> Heard {
            super::sound::heard(v)
        }
        fn say(&self, v: u32, samples: &[i16]) {
            super::sound::say(v, samples);
        }
        fn mix(&self) -> u32 {
            super::sound::mix()
        }
        fn keep_going(&self) -> bool {
            // (past the last of a program's functions is ours)
            go(sys::count())
        }
        fn solid(&self) -> Option<(u32, u32)> {
            super::device::solid()
        }
        fn texels(&self, at: u32, texels: &[u16]) {
            super::device::texels(at, texels);
        }
        fn texels_back(&self, at: u32, to: &mut [u16]) {
            super::device::texels_back(at, to);
        }
        fn frame(&self, words: &[u32]) {
            super::device::frame(words);
        }
        fn drawn(&self) {
            super::device::drawn();
        }
        fn glass(&self, y: usize, to: &mut [u16]) {
            super::device::seen(y, to);
        }
        fn over(&self, y: usize, row: &[u16]) {
            super::device::over(y, row);
        }
        fn front(&self, on: bool) {
            super::device::front(on);
        }
        fn note(&self, what: &str, n: u32) {
            note(what, b"", Some(n));
        }
        fn taping(&self) -> bool {
            TAPING.load(Relaxed)
        }
        fn reel(&self) {
            reel(false);
        }
    }

    /// The functions called so far, a bit each, for the emulator's log.
    static CALLS: [AtomicU32; 32] = [const { AtomicU32::new(0) }; 32];

    /// The first call of each function said, by its name: a run that stops
    /// says how far it came. Not on the X51v, where it would cost each call.
    fn first_call(which: usize) {
        let Some(word) = CALLS.get(which / 32) else {
            return;
        };
        let bit = 1 << (which % 32);
        if word.fetch_or(bit, Relaxed) & bit == 0
            && let Some(name) = sys::name(which)
        {
            say_at("first call of ", name.as_bytes(), None);
        }
    }

    fn answer(which: usize, args: u32) -> u64 {
        if rp_ce_load::solid::FOR_THE_MODEL {
            first_call(which);
        }
        sys::answer(&Process, which, args)
    }

    /// The old compiler's arithmetic, straight at the routines.
    static ARITHMETIC: [Entry<At>; FLOATS.len()] = {
        let mut list = [entry(Dll::Coredll, FLOATS[0].0, FLOATS[0].1); FLOATS.len()];
        let mut i = 1;
        while i < list.len() {
            list[i] = entry(Dll::Coredll, FLOATS[i].0, FLOATS[i].1);
            i += 1;
        }
        sorted(list)
    };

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
    fn function(dll: Dll, key: Key<'_>) -> Option<u32> {
        let direct = |list| Library::new(Dll::Coredll, list).find(key).map(At::address);
        if dll == Dll::Coredll
            && let Some(at) = direct(&COREDLL).or_else(|| direct(&ARITHMETIC))
        {
            return Some(at);
        }
        sys::find(dll, key).filter(|&k| k < WAYS).map(way)
    }

    /// The handles `LoadLibrary` gives, one a library in [`Dll::ALL`]'s
    /// order: no address of anything.
    const LIBRARIES: u32 = 0xCE00_0010;

    /// A library by its file name, one with functions here: a program told
    /// that an empty one is there would lose its other path.
    fn library(name: &[u8]) -> u32 {
        let known = Dll::named(name).filter(|&d| sys::has(d));
        let place = known.and_then(|d| Dll::ALL.iter().position(|&a| a == d));
        if place.is_none() {
            note("a library that isn't here: ", name, None);
        }
        place.map_or(0, |k| LIBRARIES + k as u32)
    }

    fn function_of(library: u32, number: u16, name: &[u8]) -> u32 {
        let key = match number {
            0 => Key::Name(name),
            n => Key::Number(n),
        };
        let dll = Dll::ALL.get(library.wrapping_sub(LIBRARIES) as usize);
        let found = dll.and_then(|&d| function(d, key));
        if found.is_none() {
            note(
                "a function looked up that isn't here: ",
                name,
                Some(number.into()),
            );
        }
        found.unwrap_or(0)
    }

    fn view() -> Option<View<fn(usize) -> Option<u32>>> {
        View::new(list_word)
    }

    /// The program's files, what it saved over them.
    struct Folder(Shared<Disk>);

    static FOLDER: Folder = Folder(Shared::new(Disk::new()));

    /// The space's words from a unit on.
    fn table(unit: u32, words: &[u32]) -> Result<(), u32> {
        let at = words.as_ptr() as usize as u32;
        space_write(unit * (UNIT / FILE_BLOCK), at, 4 * words.len() as u32)
            .then_some(())
            .ok_or(error::WRITE_FAULT)
    }

    fn at(path: &[u8]) -> Result<Path, u32> {
        Path::new(path).ok_or(error::PATH_NOT_FOUND)
    }

    impl rp_hal_ce::Disk for Folder {
        fn find(&self, path: &[u8]) -> Option<u32> {
            let (v, p) = (view()?, Path::new(path)?);
            self.0.with(|d| d.find(&v, &p))
        }

        fn next(&self, search: &[u8], from: u32) -> Option<u32> {
            let (v, p) = (view()?, Path::new(search)?);
            self.0.with(|d| d.next(&v, &p, from))
        }

        fn about(&self, k: u32, name: &mut [u8; LONGEST]) -> Option<About> {
            let v = view()?;
            let a = self.0.with(|d| d.about(&v, k, name))?;
            Some(About {
                size: a.size,
                folder: a.folder,
                name: a.name,
            })
        }

        fn own_path(&self, path: &mut [u8; LONGEST]) -> usize {
            view()
                .and_then(|v| v.own_path(path).map(<[u8]>::len))
                .unwrap_or(0)
        }

        fn open(&self, path: &[u8], how: rp_hal_ce::lines::How) -> Result<Opened, u32> {
            let v = view().ok_or(error::FILE_NOT_FOUND)?;
            let how = How {
                write: how.write,
                make: how.make,
                only_new: how.only_new,
                empty: how.empty,
            };
            let p = at(path)?;
            let o = self.0.with(|d| d.open(&v, &p, how)).inspect_err(|_| {
                let more = |n: u32| n.checked_sub(1);
                if MISSING.fetch_update(Relaxed, Relaxed, more).is_ok() {
                    note("no such file, or it can't be written: ", path, None);
                }
            })?;
            Ok(Opened {
                entry: o.entry,
                work: o.work,
                size: o.size,
                existed: o.existed,
            })
        }

        fn page(&self, work: u32, page: u32) -> Where {
            match self.0.with(|d| d.page(work, page)) {
                saves::Where::Space(unit, n) => Where::Space(unit, n),
                saves::Where::Card(n) => Where::Card(n),
                saves::Where::Zeros => Where::Zeros,
            }
        }

        fn write(&self, work: u32, page: u32, n: u32, size: u32) -> Result<(u32, u32), u32> {
            self.0
                .with(|d| d.saves()?.write(work as usize, page, n, size))
        }

        fn resize(&self, work: u32, size: u32) -> Result<(), u32> {
            self.0.with(|d| d.saves()?.resize(work as usize, size))
        }

        fn close(&self, work: u32) {
            self.0.with(|d| {
                if let Ok(s) = d.saves() {
                    s.close(work as usize);
                }
            });
        }

        fn change(&self, what: Change<'_>) -> Result<bool, u32> {
            let v = view().ok_or(error::FILE_NOT_FOUND)?;
            let t = &mut table;
            self.0.with(|d| {
                match what {
                    Change::Rename(a, b) => return d.rename(&v, &at(a)?, &at(b)?, t),
                    Change::Delete(p) => d.delete(&v, &at(p)?, t),
                    Change::Folder(p) => d.folder(&v, &at(p)?, t),
                    Change::Keep(work) => d.saves()?.keep(work as usize, t),
                }
                .map(|()| true)
            })
        }
    }

    /// The program's file, on the list first.
    fn program() -> Option<Source<impl FnMut(u32, &mut [u8]) -> bool>> {
        let size = view()?.file(0)?.size;
        let mut file = Reader::new(0, size);
        Some(Source {
            size,
            read: move |at, to: &mut [u8]| file.read(at, to),
        })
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

    /// Whether the program showed a picture yet.
    static SHOWN: AtomicBool = AtomicBool::new(false);

    /// Whether a recording is made of the program.
    static TAPING: AtomicBool = AtomicBool::new(false);

    /// Where its tape goes.
    static REEL: Shared<Option<Reel>> = Shared::new(None);

    /// The recording begins, if the shell set a run aside for one.
    fn record() {
        let Some(r) = Reel::new(tape_blocks()) else {
            return;
        };
        let t = Tape::new(&Process);
        REEL.with(|to| *to = Some(r));
        DESK.with(|d| d.tape = Some(alloc::boxed::Box::new(t)));
        TAPING.store(true, Relaxed);
        note("a recording of the program begins", b"", None);
    }

    /// What the tape has, to the card, one thread's after another's; at the
    /// `end` all of it.
    fn reel(end: bool) {
        REEL.with(|to| {
            let Some(r) = to else { return };
            let (mut got, mut on) = (alloc::vec::Vec::new(), true);
            DESK.with(|d| {
                if let Some(t) = &mut d.tape {
                    got = t.take();
                }
            });
            let put = &mut |at: u32, w: &[u32]| tape_write(at, w);
            on &= r.add(&got, put);
            if end && on {
                let all = to.take().is_some_and(|r| r.end(put));
                note(
                    "the recording ends, whole (1) or not: ",
                    b"",
                    Some(all.into()),
                );
            } else if !on {
                *to = None;
                note(
                    "the recording ends: its room or the card is full",
                    b"",
                    None,
                );
            }
            if end || !on {
                TAPING.store(false, Relaxed);
                DESK.with(|d| d.tape = None);
            }
        });
    }

    /// How many lines there may be of what a program asked for and didn't
    /// get, and of how it goes: a run log is no place for each frame's.
    static NOTES: AtomicU32 = AtomicU32::new(400);
    /// Of them, for files that weren't there: a game that looks for hundreds
    /// used up every line, and its frames were never told (Heretic).
    static MISSING: AtomicU32 = AtomicU32::new(12);

    /// The device given back, as the program ends.
    fn given_back() {
        reel(true);
        super::sound::end();
        let lost = super::device::end();
        if lost != 0 {
            note("3D frames the 2700G never finished: ", b"", Some(lost));
        }
    }

    /// Such a line, with the run's ms, after `what`, a name and a number.
    fn note(what: &str, name: &[u8], n: Option<u32>) {
        let more = |n: u32| n.checked_sub(1);
        if NOTES.fetch_update(Relaxed, Relaxed, more).is_err() {
            return;
        }
        say_at(what, name, n);
    }

    /// [`note`], however many there were.
    fn say_at(what: &str, name: &[u8], n: Option<u32>) {
        let mut line = Line::new();
        line.put(b"ce: at ");
        line.number((ticks() * 1000 / u64::from(HZ)) as u32);
        line.put(b" ms: ");
        line.put(what.as_bytes());
        line.put(name);
        if let Some(n) = n {
            line.number(n);
        }
        line.say();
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

    fn main() -> ! {
        let mut line = Line::new();
        line.put(b"ce: ");
        let to = missing_at();
        let from = ticks();
        // (first: only a process that takes its own faults is given files)
        if !serve_faults() {
            exit(NOT_LOADED)
        }
        let Some(mut file) = take_list().then(program).flatten() else {
            line.put(b"no program to run");
            line.say();
            exit(NOT_LOADED)
        };
        note("the program's file is open, bytes: ", b"", Some(file.size));
        FOLDER.0.with(|d| d.space(space_units()));
        let mut words = None;
        let room = &mut words;
        let got = match load(
            &mut file,
            |n| Some(room.insert(Block::new(n)?).bytes()),
            |len| Pages::new(len).map(Own),
            |dll: &[u8], key: Key<'_>| function(Dll::named(dll)?, key),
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
        let size = file.size;
        // (their memory is the program's now)
        drop((file, words));
        let took = (ticks() - from) * 1_000_000 / u64::from(HZ);
        line.put(b"the program loaded in ");
        line.number(u32::try_from(took).unwrap_or(u32::MAX));
        line.put(b" us from its ");
        line.number(size);
        line.put(b" bytes, ");
        line.number(got.len / 1024);
        line.put(b" KiB of pages at most, ");
        line.number(got.imports);
        line.put(b" functions imported, ");
        line.number(got.missing);
        line.put(b" not here");
        line.say();
        // (its image is in place: its marks can be read)
        let small = !sys::res::sees_all(&sys::Cx::new(&Process, 0));
        super::device::take(small);
        if rp_ce_load::solid::FOR_THE_MODEL {
            note(
                "built for the emulator's 2700G, NOT for the X51v",
                b"",
                None,
            );
        }
        record();
        note("the program starts", b"", None);
        let code = start(got.pages.0, got.entry);
        given_back();
        exit(code)
    }

    /// The exit Microsoft's start-up code makes, by a jump to a reserved
    /// address (`rp_ce_api::traps`); anything else is the program's own
    /// fault, and ends it.
    fn faulted(pc: u32, r0: u32, r1: u32, _: u32) -> ! {
        if Trap::is_exit(pc, r0) {
            exit(r1)
        }
        fault_end()
    }

    fn missing(which: u32) -> ! {
        let mut line = Line::new();
        line.put(b"ce: the program called ");
        if let Some(mut file) = program() {
            describe(&mut file, which, |b| line.put(b));
        }
        line.put(b", which isn't here: ended");
        line.say();
        exit(NOT_HERE)
    }
}
