//! RetroPane's Windows Mobile personality (ADR-0043): Game Mode's one
//! program, which loads an old program below itself, gives it our own
//! system libraries and starts it. The program is the first file on the
//! list the shell made of what it may read (ADR-0043 rule 8).

#![cfg_attr(target_os = "none", no_std, no_main)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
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
    use rp_ce_load::catch::{Caught, Site, raised};
    use rp_ce_load::disk::Disk;
    use rp_ce_load::known;
    use rp_ce_load::saves::{self, How, error};
    use rp_ce_load::sys::desk::{Desk, Held, Input, Screen};
    use rp_ce_load::sys::tape::Tape;
    use rp_ce_load::sys::tape::reel::Reel;
    use rp_ce_load::sys::wave::Heard;
    use rp_ce_load::sys::{self, Machine, SYSTEM, Sys};
    use rp_ce_load::view::{Path, View};
    use rp_ce_load::windows::Rect;
    use rp_ce_load::{BASE, Memory, Source, describe, load};
    use rp_hal_ce::{
        About, At, Block, Change, FLOATS, HZ, LONGEST, LOOKED_UP, Opened, PLACES, Pages, Program,
        Reader, Shared, TRACING, Where, begin, block, block_over, door, exit, fault_left,
        fault_raised, go, guard, list_word, looked_up, missing_at, nap, serve_faults,
        set_last_error, set_up, stack_said, start, stir, take_list, ticks, told as calls_told, way,
    };
    use rp_hal_user::{
        FAULT_UNDEFINED, FILE_BLOCK, LOG_MOST, fault_end, fault_register, log, picture_held,
        space_units, space_write, tape_blocks, tape_ready, tape_write,
    };
    use rp_kernel_gamemode::space::UNIT;

    rp_hal_ce::program!(main, our_fault);
    rp_hal_ce::calls!(answer);
    rp_hal_ce::missing!(missing);
    rp_hal_ce::faulted!(faulted);
    rp_hal_ce::raised!(walked);
    rp_hal_ce::libraries!(library, function_of);
    rp_hal_ce::files!(FOLDER);

    #[global_allocator]
    static HEAP: rp_hal_ce::Heap = rp_hal_ce::Heap;

    /// The report of a program that wasn't loaded, or called a function
    /// that isn't here.
    const NOT_LOADED: u32 = 0xCE00_0001;

    const PANIC: u32 = 0xCE00_00EE;

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn our_fault(at: Option<&core::panic::Location<'_>>) -> ! {
        let mut line = Line::new();
        line.put(b"ce: our own fault, ");
        if let Some(at) = at {
            line.put(at.file().as_bytes());
            line.put(b" line ");
            line.number(at.line());
        }
        line.say();
        if TRACING {
            stack_said();
        }
        // (what it held is held for ever: closing that would wait for itself)
        rp_hal_ce::at_exit(|| ());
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
        fn word(&self, at: u32) -> u32 {
            Program.word(at)
        }
        fn lend(&self, at: u32, len: usize, f: &mut dyn FnMut(&[u8])) {
            Program.lend(at, len, f);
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
            exit(code)
        }
        fn thread(&self) -> usize {
            Program.thread()
        }
        fn desk(&self) -> Held<'_> {
            DESK.take()
        }
        fn numbered(&self, n: u32) -> Option<usize> {
            rp_hal_ce::place_numbered(n)
        }
        fn number_of(&self, place: usize) -> Option<u32> {
            rp_hal_ce::number_at(place)
        }
        fn wake(&self, place: usize) {
            stir(place);
        }
        fn nap(&self, ms: u32) {
            nap(ms);
        }
        fn input(&self) -> Option<Input> {
            // (from its first look on, for a program without sound too)
            self.keep_going();
            match super::device::input() {
                Some(Input::Key(k, down)) if PAD_TURNED.load(Relaxed) => {
                    Some(Input::Key(known::pad_turned(k), down))
                }
                i => i,
            }
        }
        fn screen(&self) -> (i32, i32) {
            super::device::size()
        }
        fn held(&self, way: u32) {
            if HELD.load(Relaxed) != way {
                HELD.store(way, Relaxed);
                picture_held(way);
            }
        }
        fn way(&self) -> u32 {
            HELD.load(Relaxed)
        }
        fn tag(&self, x: i32, y: i32, row: &[u16]) {
            super::device::tag(x, y, row);
        }
        fn down(&self) {
            super::device::down();
        }
        fn show(&self, s: Screen, part: Rect) {
            super::device::show(s, part);
            if HELD.load(Relaxed) == 0 {
                // (a window's: upright, until a game says otherwise)
                self.held(1);
            }
            if !SHOWN.load(Relaxed) && !SHOWN.swap(true, Relaxed) {
                note("its first picture is on the screen", b"", None);
            }
            // (a game that draws in pieces shows most of its screen in one)
            if (part.r - part.l) * (part.b - part.t) >= s.w * s.h / 4 {
                pictures_told();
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
            /// A press shorter than this may be missed, ms.
            const WATCHED_MS: u32 = 10;
            super::device::watch();
            super::sound::mix().min(WATCHED_MS)
        }
        fn keep_going(&self) -> bool {
            // (past the last of a program's functions is ours)
            GOING.load(Relaxed)
                || !GOING.swap(true, Relaxed) && {
                    let there = go(sys::count());
                    GOING.store(there, Relaxed);
                    there
                }
        }
        fn shows_fps(&self) -> bool {
            use rp_kernel_gamemode::files::{SHOW_FPS, WANTS_AT};
            list_word(WANTS_AT).is_some_and(|w| w & SHOW_FPS != 0)
        }
        fn fps_left(&self) -> bool {
            use rp_kernel_gamemode::files::{FPS_AT_LEFT, WANTS_AT};
            list_word(WANTS_AT).is_some_and(|w| w & FPS_AT_LEFT != 0)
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
        fn pour(&self, words: &[u32]) -> usize {
            super::device::pour(words)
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
        #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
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

    /// The timers with a thread of their own.
    static MMTIMER: [Entry<At>; 2] = {
        let ours = rp_hal_ce::MMTIMER;
        sorted([
            entry(Dll::Mmtimer, ours[0].0, ours[0].1),
            entry(Dll::Mmtimer, ours[1].0, ours[1].1),
        ])
    };

    /// Our function for `key` of the library `dll`.
    fn function(dll: Dll, key: Key<'_>) -> Option<u32> {
        let direct = |list| Library::new(Dll::Coredll, list).find(key).map(At::address);
        if dll == Dll::Coredll
            && let Some(at) = direct(&COREDLL).or_else(|| direct(&ARITHMETIC))
        {
            return Some(at);
        }
        if dll == Dll::Mmtimer
            && let Some(at) = Library::new(dll, &MMTIMER).find(key)
        {
            return Some(at.address());
        }
        sys::find(dll, key).and_then(way)
    }

    /// The handles `LoadLibrary` gives, one a library in [`Dll::ALL`]'s
    /// order: no address of anything.
    const LIBRARIES: u32 = 0xCE00_0010;

    /// A path's last name.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn leaf(path: &[u8]) -> &[u8] {
        let mut parts = path.rsplit(|c| matches!(c, b'\\' | b'/'));
        parts.next().unwrap_or(path)
    }

    /// Our library by its name, one with functions here: a program told that
    /// an empty one is there would lose its other path.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn ours(name: &[u8]) -> Option<u32> {
        let known = Dll::named(name).filter(|&d| sys::has(d))?;
        let place = Dll::ALL.iter().position(|&a| a == known)?;
        Some(LIBRARIES + place as u32)
    }

    /// A library by its path or name: ours first, then the program's own,
    /// loaded if it isn't and `load` says so.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn library(path: &[u8], load: bool) -> u32 {
        let found = ours(leaf(path)).or_else(|| match load {
            true => bring(path),
            false => brought(own_library(path)?.0),
        });
        if found.is_none() {
            note("a library that isn't here: ", path, None);
        }
        found.unwrap_or(0)
    }

    /// A library of the program's own: its place on the list of files, and
    /// where it is loaded.
    #[derive(Clone, Copy)]
    struct Brought {
        file: u32,
        base: u32,
    }

    /// Those loaded, in turn: the more a game brings (Cube, seven), the more
    /// it has tried to be its own system.
    static BROUGHT: Shared<([Brought; 24], usize)> =
        Shared::new(([Brought { file: 0, base: 0 }; 24], 0));

    /// The program's pages, for a library to be put behind them; none while
    /// a thread does that.
    static PAGES: Shared<Option<Own>> = Shared::new(None);

    /// Where the library that is entry `file` of the list is loaded.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn brought(file: u32) -> Option<u32> {
        let find = |b: &Brought| (b.file == file).then_some(b.base);
        BROUGHT.with(|(all, n)| all[..*n].iter().find_map(find))
    }

    /// The program's own library `path` on the list of files, and its bytes:
    /// where the path says, or by its name beside the program, where Windows
    /// CE looks.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn own_library(path: &[u8]) -> Option<(u32, u32)> {
        let v = view()?;
        let name = leaf(path);
        let find = |p: &[u8]| v.find(&Path::new(p)?);
        let there = (name.len() < path.len()).then(|| find(path)).flatten();
        let k = there.or_else(|| {
            let mut all = [0; LONGEST];
            let own = v.own_path(&mut all)?.len();
            let from = own - leaf(&all[..own]).len();
            let bare = !name.contains(&b'.');
            let ends: &[u8] = if bare { b".dll" } else { b"" };
            let mut end = from;
            for &c in name.iter().chain(ends) {
                *all.get_mut(end)? = c;
                end += 1;
            }
            // (then anywhere among the program's files: Quake 3 keeps its own
            // in a folder and has them copied to Windows' by hand)
            find(&all[..end]).or_else(|| {
                let mut one = [0; LONGEST];
                (0..v.files()).find(|&k| {
                    v.leaf(k, &mut one)
                        .is_some_and(|l| l.eq_ignore_ascii_case(&all[from..end]))
                })
            })
        })?;
        let f = v.file(k).filter(|f| !f.folder)?;
        Some((k as u32, f.size))
    }

    /// The program's own library `path`, loaded with those it needs, each
    /// told that it is, the ones needed first.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn bring(path: &[u8]) -> Option<u32> {
        let (file, _) = own_library(path)?;
        if let Some(at) = brought(file) {
            return Some(at);
        }
        let mut pages = loop {
            match PAGES.with(Option::take) {
                Some(p) => break p,
                None => nap(1),
            }
        };
        let mut new = alloc::vec::Vec::new();
        let at = bring_into(&mut pages, path, 8, &mut new);
        // (its first function may load another: the pages are back by then)
        PAGES.with(|p| *p = Some(pages));
        let mut agreed = true;
        for l in new {
            agreed &= told(l);
        }
        at.filter(|_| agreed)
    }

    /// The library at `base`, its first function `entry` from there, told
    /// that it is loaded; whether it agreed.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn told((base, entry): (u32, u32)) -> bool {
        let agreed = entry == 0 || begin(base, base + entry);
        if !agreed {
            note("a library that wouldn't start, at ", b"", Some(base));
        }
        agreed
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn bring_into(
        pages: &mut Own,
        path: &[u8],
        deep: u32,
        new: &mut alloc::vec::Vec<(u32, u32)>,
    ) -> Option<u32> {
        let (k, size) = own_library(path)?;
        if let Some(at) = brought(k) {
            return Some(at);
        }
        let mut file = source(k, size);
        bring_needs(pages, &rp_ce_load::needs(&mut file), deep, new);
        // (two that need each other: it came in with the other)
        if let Some(at) = brought(k) {
            return Some(at);
        }
        let from = ticks();
        let place = BROUGHT.with(|b| b.1);
        let (start, to) = (pages.0.len(), missing_at());
        let mut words = None;
        let room = &mut words;
        let mem = &mut *pages;
        let got = rp_ce_load::library(
            &mut file,
            start,
            |n| Some(room.insert(Block::new(n)?).bytes()),
            |len| mem.0.more(len).then_some(mem),
            imported,
            |n| guard((place as u32 + 1) << 16 | n, to),
        );
        let took = ((ticks() - from) * 1000 / u64::from(HZ)) as u32;
        let (entry, missing) = match got {
            Ok(got) => (got.entry, got.missing),
            Err(e) => {
                note("a library of its own refused: ", path, None);
                note(e.name(), b"", None);
                return None;
            }
        };
        let base = BASE + start;
        let kept = BROUGHT.with(|(all, n)| {
            let to = all.get_mut(*n)?;
            *to = Brought { file: k, base };
            *n += 1;
            Some(())
        });
        kept?;
        note("its own library loaded: ", leaf(path), None);
        note("... in ms ", b"", Some(took));
        note(
            "... functions it asks for that aren't here: ",
            b"",
            Some(missing),
        );
        new.push((base, entry));
        Some(base)
    }

    /// Those of `names` that are the program's own libraries, loaded.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn bring_needs(
        pages: &mut Own,
        names: &[alloc::vec::Vec<u8>],
        deep: u32,
        new: &mut alloc::vec::Vec<(u32, u32)>,
    ) {
        if deep == 0 {
            return;
        }
        for name in names {
            if Dll::named(name).is_none() && bring_into(pages, name, deep - 1, new).is_none() {
                note("a library it needs that isn't here: ", name, None);
            }
        }
    }

    /// What an import is: ours, or in a library of the program's own.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn imported(dll: &[u8], key: Key<'_>) -> Option<u32> {
        match Dll::named(dll) {
            Some(d) => function(d, key).map(|at| noted(d, key, at)),
            None => exported(brought(own_library(dll)?.0)?, key),
        }
    }

    /// The function at `at`, through a door that notes its calls in a build
    /// that does ([`TRACING`]): not one that only works something out, which
    /// would push the calls that tell something off the list.
    fn noted(dll: Dll, key: Key<'_>, at: u32) -> u32 {
        const DULL: [&str; 16] = [
            "??_7",
            "mem",
            "str",
            "wcs",
            "_wcs",
            "_str",
            "to",
            "is",
            "__",
            "_is",
            "rand",
            "gl",
            "GetTickCount",
            "fread",
            "QueryPerf",
            "Interlocked",
        ];
        if !TRACING {
            return at;
        }
        let name = match key {
            Key::Name(n) => n,
            Key::Number(n) => dll.name_of(n).map_or(&b"?"[..], str::as_bytes),
        };
        let dull = |d: &&str| name.starts_with(d.as_bytes());
        let sum = Library::new(Dll::Coredll, &ARITHMETIC).find(key).is_some();
        if dll == Dll::Coredll && sum || DULL.iter().any(|d| dull(&d)) {
            return at;
        }
        // (`setjmp` comes back twice)
        let back = !name.windows(3).any(|w| w == b"jmp" || w == b"Exc");
        let name: &'static [u8] = alloc::vec::Vec::leak(name.to_vec());
        let made = alloc::boxed::Box::leak(alloc::boxed::Box::new(door(at, name, back)));
        core::ptr::from_ref(made) as usize as u32
    }

    /// `key` of the program's own library at `base`.
    fn exported(base: u32, key: Key<'_>) -> Option<u32> {
        rp_ce_load::export(|at, to| Program.read(at, to), base, key)
    }

    /// The program's own setup library, which the Installer left beside it
    /// (`rp_app_install::SETUP`), run once, before the program's first start.
    ///
    /// Iterate: Windows Mobile ran it inside its installer, with every right
    /// there is, before anybody had started the program. Here it is one more
    /// library of the program's, behind the program's own wall: what it can
    /// spoil is that program's folder.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn first_start() {
        const LIBRARY: &[u8] = b"rp-setup.dll";
        let cx = sys::Cx::new(&Process, 0);
        if own_library(LIBRARY).is_none() || sys::reg::was_set_up(&cx, false) {
            return;
        }
        let mut own = [0; LONGEST];
        let path = view().and_then(|v| Some(v.own_path(&mut own)?.len()));
        let (Some(base), Some(n)) = (bring(LIBRARY), path) else {
            return;
        };
        let own = &own[..n];
        let dir = &own[..n - (leaf(own).len() + 1).min(n)];
        let wide: alloc::vec::Vec<u16> = dir.iter().map(|&c| c.into()).collect();
        let at = cx.alloc(2 * wide.len() as u32 + 2);
        if at == 0 {
            return;
        }
        cx.put_wide(at, wide.len() + 1, &wide);
        let of = |name: &[u8]| exported(base, Key::Name(name));
        note("its setup library is run", b"", None);
        if !set_up(of(b"Install_Init"), of(b"Install_Exit"), at) {
            note("it broke: the program is opened all the same", b"", None);
        }
        cx.free(at);
        // (one that ends the program here is run again the next time)
        sys::reg::was_set_up(&cx, true);
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn function_of(library: u32, number: u16, name: &[u8]) -> u32 {
        let key = match number {
            0 => Key::Name(name),
            n => Key::Number(n),
        };
        let dll = Dll::ALL.get(library.wrapping_sub(LIBRARIES) as usize);
        let found = match dll {
            Some(&d) => function(d, key).map(|at| noted(d, key, at)),
            // (a handle that is no library's is nowhere)
            None => BROUGHT
                .with(|(all, n)| all[..*n].iter().any(|b| b.base == library))
                .then(|| exported(library, key))
                .flatten(),
        };
        if found.is_none() {
            note(
                "a function looked up that isn't here: ",
                name,
                Some(number.into()),
            );
        }
        // (by number: the program knows that it is there, and won't look)
        found
            .or_else(|| {
                dll.filter(|_| number != 0)?;
                looked_up((library - LIBRARIES) << 16 | u32::from(number))
            })
            .unwrap_or(0)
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

        #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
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

        #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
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
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn program() -> Option<Source<impl FnMut(u32, &mut [u8]) -> bool>> {
        Some(source(0, view()?.file(0)?.size))
    }

    /// Entry `k` of the list, a file of `size` bytes.
    fn source(k: u32, size: u32) -> Source<impl FnMut(u32, &mut [u8]) -> bool> {
        let mut file = Reader::new(k, size);
        Source {
            size,
            read: move |at, to: &mut [u8]| file.read(at, to),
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

    /// Whether the program showed a picture yet.
    static SHOWN: AtomicBool = AtomicBool::new(false);
    /// The pictures of a 2D game shown, and when the last line told of them.
    static PICTURES: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

    /// Another picture shown: how fast they come goes in the log, as a 3D
    /// game's frames do.
    fn pictures_told() {
        const EVERY: u32 = 128;
        let n = PICTURES[0].fetch_add(1, Relaxed);
        if n.is_multiple_of(EVERY) {
            let now = (ticks() * 1000 / u64::from(HZ)) as u32;
            let was = PICTURES[1].swap(now, Relaxed);
            if n > 0 {
                let took = Some(now.wrapping_sub(was));
                note("pictures shown: the last 128 took, ms: ", b"", took);
            }
        }
    }

    /// Which way its picture is held, as the kernel was told last.
    static HELD: AtomicU32 = AtomicU32::new(0);

    /// The D-pad is turned for the program ([`known`]).
    static PAD_TURNED: AtomicBool = AtomicBool::new(false);

    /// The thread that keeps the sound going and watches the buttons is there.
    static GOING: AtomicBool = AtomicBool::new(false);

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
            let (mut got, mut on, mut cost) = (alloc::vec::Vec::new(), true, 0);
            let now = Process.system(Sys::Clock, [0; 4]);
            DESK.with(|d| {
                if let Some(t) = &mut d.tape {
                    t.asks(now);
                    cost = t.cost;
                    if end {
                        t.ends(now);
                    }
                    if end || t.whole(now) {
                        got = t.take(now);
                    }
                }
            });
            let put = &mut |at: u32, w: &[u32]| tape_write(at, w);
            r.add(&got);
            on &= end || r.send(now, &mut tape_ready, put);
            let line = r.waits();
            DESK.with(|d| {
                if let Some(t) = &mut d.tape {
                    t.line = line;
                }
            });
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
                note("ms its pictures and the card took: ", b"", Some(cost));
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
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn given_back() {
        reel(true);
        super::sound::end();
        let lost = super::device::end();
        if lost != 0 {
            note("3D frames the 2700G never finished: ", b"", Some(lost));
        }
    }

    /// Such a line, with the run's ms, after `what`, a name and a number.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn note(what: &str, name: &[u8], n: Option<u32>) {
        let more = |n: u32| n.checked_sub(1);
        if NOTES.fetch_update(Relaxed, Relaxed, more).is_err() {
            return;
        }
        say_at(what, name, n);
    }

    /// [`note`], however many there were.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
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

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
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
        let mut own = Own(Pages::none());
        let mut new = alloc::vec::Vec::new();
        let names = rp_ce_load::needs(&mut file);
        let (mem, told_later) = (&mut own, &mut new);
        let got = match load(
            &mut file,
            |n| Some(room.insert(Block::new(n)?).bytes()),
            // (the program lies first, its libraries behind it, before its
            // table of functions is filled)
            |len| {
                mem.0.more(len).then_some(())?;
                bring_needs(mem, &names, 8, told_later);
                Some(mem)
            },
            imported,
            |n| guard(n, to),
        ) {
            Ok(got) => (got.len, got.imports, got.missing, got.entry),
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
        PAGES.with(|p| *p = Some(own));
        let (len, imports, missing, entry) = got;
        let took = (ticks() - from) * 1_000_000 / u64::from(HZ);
        line.put(b"the program loaded in ");
        line.number(u32::try_from(took).unwrap_or(u32::MAX));
        line.put(b" us from its ");
        line.number(size);
        line.put(b" bytes, ");
        line.number(len / 1024);
        line.put(b" KiB of pages at most, ");
        line.number(imports);
        line.put(b" functions imported, ");
        line.number(missing);
        line.put(b" not here");
        line.say();
        // (its image is in place: its marks can be read)
        let small = !sys::res::sees_all(&sys::Cx::new(&Process, 0));
        super::device::take(small);
        let mut own = [0; rp_kernel_gamemode::files::NAME_MOST];
        if let Some(path) = view().and_then(|v| Some(v.own_path(&mut own)?.len())) {
            PAD_TURNED.store(known::wants_pad_turned(&own[..path]), Relaxed);
            super::device::hands(&own[..path]);
        }
        if rp_ce_load::solid::FOR_THE_MODEL {
            note(
                "built for the emulator's 2700G, NOT for the X51v",
                b"",
                None,
            );
        }
        rp_hal_ce::at_exit(given_back);
        record();
        note("the program starts", b"", None);
        for l in new {
            told(l);
        }
        first_start();
        let code = start(BASE + entry);
        exit(code)
    }

    /// The exit Microsoft's start-up code makes, by a jump to a reserved
    /// address (`rp_ce_api::traps`); anything else is the program's own
    /// fault, and ends it.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn faulted(pc: u32, r0: u32, r1: u32, addr: u32) -> ! {
        if Trap::is_exit(pc, r0) {
            exit(r1)
        }
        // (the program's own `__try` first, once for each)
        if pc < BASE_OF_OURS && !UNCAUGHT.swap(false, Relaxed) {
            const NO_ACCESS: u32 = 0xC000_0005;
            const NO_INSTRUCTION: u32 = 0xC000_001D;
            let unknown = fault_register(FAULT_UNDEFINED) == 1;
            fault_raised(if unknown { NO_INSTRUCTION } else { NO_ACCESS }, addr);
        }
        fault_left();
        if TRACING {
            calls_told(pc);
        }
        fault_end()
    }

    /// This image starts past every program's code.
    const BASE_OF_OURS: u32 = 0x7800_0000;
    /// The fault about to be made again is one nobody caught.
    static UNCAUGHT: AtomicBool = AtomicBool::new(false);
    /// Each thread's errors whose `catch` runs.
    static CAUGHT: Shared<[alloc::vec::Vec<Caught>; PLACES]> =
        Shared::new([const { alloc::vec::Vec::new() }; PLACES]);

    impl Site for Process {
        fn word(&self, at: u32) -> Option<u32> {
            let theirs = at.is_multiple_of(4) && (BASE..BASE_OF_OURS).contains(&at);
            // (what it threw may be in the heap, past this image)
            (theirs || at > BASE_OF_OURS).then(|| Program.word(at))
        }
        fn put(&self, at: u32, v: u32) {
            Program.write(at, &v.to_le_bytes());
        }
        fn block(&self, f: u32, a: u32, frame: u32) -> u32 {
            block(f, a, frame)
        }
        fn call(&self, f: u32, a: [u32; 4]) -> u32 {
            Program.call(f, a)
        }
        fn table(&self, pc: u32) -> Option<(u32, u32)> {
            let word = |at| Program.word(at);
            let of = |base| rp_ce_load::functions(word, base, pc);
            let own = |b: &Brought| of(b.base);
            of(BASE).or_else(|| BROUGHT.with(|(all, n)| all[..*n].iter().find_map(own)))
        }
        fn over(&self) -> u32 {
            block_over()
        }
        fn caught(&self, f: &mut dyn FnMut(&mut alloc::vec::Vec<Caught>)) {
            let me = Program.thread();
            CAUGHT.with(|all| f(&mut all[me]));
        }
    }

    /// An error of the program's: whether it caught it.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn walked(at: u32, code: u32, flags: u32, args: &[u32]) -> bool {
        let caught = raised(&Process, at, code, flags, args);
        if !caught {
            note("an error the program doesn't catch: ", b"", Some(code));
            UNCAUGHT.store(true, Relaxed);
        }
        caught
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    /// A function that isn't here was called: what its library says when
    /// something fails, so that the program goes on without it.
    ///
    /// Iterate: Windows CE refuses to load a program that asks for one
    /// function it hasn't got; here it loads, is told no, and the log names
    /// what to build next.
    fn missing(which: u32) -> u32 {
        const NOT_SUPPORTED: u32 = 50;
        const NOT_MADE: u32 = 0x8000_4001;
        static TOLD: Shared<alloc::vec::Vec<(u32, u32)>> = Shared::new(alloc::vec::Vec::new());
        let told = TOLD.with(|t| t.iter().find(|t| t.0 == which).map(|t| t.1));
        if let Some(answer) = told {
            set_last_error(NOT_SUPPORTED);
            return answer;
        }
        let mut line = Line::new();
        line.put(b"ce: the program called ");
        let from = line.1;
        if which & LOOKED_UP != 0 {
            let dll = Dll::ALL.get((which & !LOOKED_UP) as usize >> 16);
            line.put(dll.map_or("", |d| d.name()).as_bytes());
            line.put(b" @");
            line.number(which & 0xFFFF);
        }
        // (the high half: 1 and up, one of its own libraries)
        let k = match (which >> 16).checked_sub(1) {
            _ if which & LOOKED_UP != 0 => None,
            None => Some(0),
            Some(k) => BROUGHT.with(|(all, _)| all.get(k as usize).map(|b| b.file)),
        };
        let size = |k: u32| Some((k, view()?.file(k as usize)?.size));
        let file = k.and_then(size).map(|(k, size)| source(k, size));
        if let Some(mut file) = file {
            describe(&mut file, which & 0xFFFF, |b| line.put(b));
        }
        let to = line.1;
        let mut name = [0; LOG_MOST as usize];
        let name = &mut name[..to - from];
        name.copy_from_slice(&line.0[from..to]);
        name.make_ascii_lowercase();
        let has = |w: &[u8]| name.windows(w.len()).any(|n| n == w);
        let of = |d: &&[u8]| name.starts_with(d);
        // (what answers yes or no, or an address, among those that don't)
        let answer = if has(b"path") || has(b"time") || has(b"mem") {
            0
        } else if of(&&b"ws2"[..]) || of(&&b"winsock"[..]) {
            u32::MAX
        } else if [&b"ole"[..], b"ce", b"pim", b"ddraw", b"d3d"]
            .iter()
            .any(of)
            || has(b" shget")
            || has(b" stringc")
        {
            NOT_MADE
        } else {
            0
        };
        line.put(b", which isn't here: told so");
        line.say();
        TOLD.with(|t| t.push((which, answer)));
        set_last_error(NOT_SUPPORTED);
        answer
    }
}
