//! `coredll`'s functions, by name. In the order the games' ranking asks
//! (docs/research/api-backlog-games.md); what isn't here yet ends the
//! program only when called, and is named (`missing!`).
//!
//! Any of the program's threads may be in here at once: what they share is
//! behind one short lock ([`Shared`]), what is each one's own is by its place
//! ([`Each`]). `qsort`'s comparison may call back in: nothing is held or
//! borrowed across it.

use core::cell::Cell;
use core::ffi::{c_int, c_void};

use rp_hal_api::RegisterBus;
use rp_hal_user::{
    BOARD_LARGE_WORD, Device, LARGE_SECTIONS, PROGRAM_VA, Window, board_word, log, sleep,
};
use rp_heap::Heap;

use crate::cpp;
use crate::edge::{arm, call};
use crate::faults::{is_bad_code, is_bad_read, is_bad_write};
use crate::files;
use crate::libraries::{
    free_library, function_a, function_w, load_library, load_library_ex, module_handle, new_words,
    storage_call, storage_get, storage_set,
};
use crate::pages::fresh;
use crate::print as pr;
use crate::regions::{PAGE, Page, Regions, STEP};
use crate::strings::{self as st, Token};
use crate::text;
use crate::threads::{self as th, Each, PLACES, Shared};

/// What the functions remember.
struct State {
    heap: Option<Heap<'static>>,
    rand: u32,
    /// The OS timer's counter last read, and the ticks counted so far.
    clock: (u32, u64),
    /// The program's pages, in bytes.
    pages: u32,
}

static STATE: Shared<State> = Shared::new(State {
    heap: None,
    rand: 1,
    clock: (0, 0),
    pages: 0,
});

/// Each thread's last error.
static ERRORS: Each<Cell<u32>> = Each::new([const { Cell::new(0) }; PLACES]);

/// A thread starts with none of what the one before at its place left.
pub fn new_thread_words(place: usize) {
    set_last_error(0);
    new_words(place);
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(f)
}

/// The heap: all of the process's large region.
fn heap<R>(f: impl FnOnce(&mut Heap<'static>) -> R) -> R {
    with(|s| {
        f(s.heap.get_or_insert_with(|| {
            let words = board_word(BOARD_LARGE_WORD) as usize / 8;
            // SAFETY: the kernel mapped that many zeroed bytes there for
            // this process at its start; made once, here alone. The program
            // can write them too: the heap's walk stays inside them
            // whatever they say (rp-heap).
            Heap::new(unsafe {
                core::slice::from_raw_parts_mut(LARGE_SECTIONS as usize as *mut u64, words)
            })
        }))
    })
}

/// The program's block whose end was written past, if one was: where it is
/// and how long. For the emulator's log.
pub(crate) fn spoiled() -> Option<(u32, u32)> {
    let (at, n) = heap(|h| h.spoiled())?;
    Some((place(at) as usize as u32, 8 * n as u32))
}

/// The heap's bytes nobody has.
pub(crate) fn room() -> u32 {
    heap(|h| 8 * h.words().len() - h.held().0) as u32
}

/// A block's address by its word in the heap, and back.
fn place(word: usize) -> *mut c_void {
    (LARGE_SECTIONS as usize + 8 * word) as *mut c_void
}

fn word(p: *mut c_void) -> Option<usize> {
    let off = (p as usize).checked_sub(LARGE_SECTIONS as usize)?;
    off.is_multiple_of(8).then_some(off / 8)
}

pub(crate) extern "C" fn malloc(n: usize) -> *mut c_void {
    heap(|h| h.take(n)).map_or(core::ptr::null_mut(), place)
}

pub(crate) extern "C" fn free(p: *mut c_void) {
    if let Some(w) = word(p) {
        heap(|h| h.give(w));
    }
}

unsafe extern "C" fn calloc(n: usize, each: usize) -> *mut c_void {
    let Some(all) = n.checked_mul(each) else {
        return core::ptr::null_mut();
    };
    let p = malloc(all);
    if !p.is_null() {
        // SAFETY: a block of at least `all` bytes, just made.
        unsafe { core::ptr::write_bytes(p.cast::<u8>(), 0, all) };
    }
    p
}

/// How many bytes the block at word `w` has.
fn held(w: usize) -> usize {
    heap(|h| h.length(w)).map_or(0, |n| n * 8)
}

/// `LocalSize`.
extern "C" fn local_size(p: *mut c_void) -> usize {
    word(p).map_or(0, held)
}

/// `HeapSize`: a heap, flags, a block.
extern "C" fn heap_size(_heap: u32, _flags: u32, p: *mut c_void) -> usize {
    word(p).map_or(usize::MAX, held)
}

unsafe extern "C" fn realloc(p: *mut c_void, n: usize) -> *mut c_void {
    let Some(w) = word(p) else {
        return malloc(n);
    };
    if n == 0 {
        free(p);
        return core::ptr::null_mut();
    }
    let had = held(w);
    if n <= had {
        return p;
    }
    let to = malloc(n);
    if !to.is_null() {
        // SAFETY: the old block's `had` bytes into a new, larger one.
        unsafe { core::ptr::copy_nonoverlapping(p.cast::<u8>(), to.cast::<u8>(), had) };
        free(p);
    }
    to
}

/// `LocalAlloc`: fixed memory only (`LMEM_MOVEABLE` isn't on Windows CE).
unsafe extern "C" fn local_alloc(flags: u32, n: usize) -> *mut c_void {
    const LMEM_ZEROINIT: u32 = 0x40;
    if flags & LMEM_ZEROINIT != 0 {
        // SAFETY: as `calloc`'s own.
        unsafe { calloc(n, 1) }
    } else {
        malloc(n)
    }
}

/// `LocalFree`: null when it is freed.
extern "C" fn local_free(p: *mut c_void) -> *mut c_void {
    free(p);
    core::ptr::null_mut()
}

unsafe extern "C" fn qsort(base: *mut u8, n: usize, each: usize, compare: usize) {
    let at = |i: usize| base.wrapping_add(i * each);
    let mut less = |a, b| {
        let (a, b) = (at(a) as usize as u32, at(b) as usize as u32);
        // SAFETY: the program's function, given two of its things.
        unsafe { call(compare, a, b, 0, 0) }.cast_signed() < 0
    };
    text::sort(n, &mut less, &mut |a, b| {
        for k in 0..each {
            // SAFETY: the program's own memory (the crate's docs): bytes of two of the array's things.
            unsafe { core::ptr::swap(at(a).add(k), at(b).add(k)) };
        }
    });
}

extern "C" fn rand() -> c_int {
    with(|s| {
        let (next, r) = text::rand(s.rand);
        s.rand = next;
        r
    })
}

extern "C" fn srand(seed: u32) {
    with(|s| s.rand = seed);
}

/// The OS timer's rate.
pub const HZ: u32 = 3_250_000;

/// Its ticks since the process started, from the page the kernel lets it
/// read. The counter comes round every 22 minutes: a program that asks for
/// no time in that long loses those minutes.
pub fn ticks() -> u64 {
    const OSCR: usize = 0x10;
    with(|s| {
        // (read with the lock held: a later reading noted first would make
        // this one a step back)
        let now = Window::of(Device::Ost).read32(OSCR);
        s.clock.1 += u64::from(now.wrapping_sub(s.clock.0));
        s.clock.0 = now;
        s.clock.1
    })
}

extern "C" fn get_tick_count() -> u32 {
    (ticks() / u64::from(HZ / 1_000)) as u32
}

/// `QueryPerformanceCounter` and `QueryPerformanceFrequency`: the same
/// timer, a third of a microsecond a step.
unsafe extern "C" fn counter(to: *mut u64) -> u32 {
    // SAFETY: the program's own word (the crate's docs).
    unsafe { to.write_unaligned(ticks()) };
    1
}

unsafe extern "C" fn counter_rate(to: *mut u64) -> u32 {
    // SAFETY: as `counter`.
    unsafe { to.write_unaligned(u64::from(HZ)) };
    1
}

/// `InterlockedIncrement` and the rest: one thread, so a plain step; the
/// new value, but for an exchange, the old.
unsafe extern "C" fn interlocked_up(p: *mut i32) -> i32 {
    // SAFETY: as `counter`.
    unsafe {
        *p = (*p).wrapping_add(1);
        *p
    }
}

unsafe extern "C" fn interlocked_down(p: *mut i32) -> i32 {
    // SAFETY: as `counter`.
    unsafe {
        *p = (*p).wrapping_sub(1);
        *p
    }
}

/// `SetRect`: left, top, right, bottom.
unsafe extern "C" fn set_rect(r: *mut [i32; 4], l: i32, t: i32, right: i32, b: i32) -> u32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: as `counter`.
    unsafe { *r = [l, t, right, b] };
    1
}

extern "C" fn abs(n: c_int) -> c_int {
    n.wrapping_abs()
}

/// One thread, so one place in a string each (both widths).
static TOKENS: Each<(Token<u8>, Token<u16>)> =
    Each::new([const { (Token::new(), Token::new()) }; PLACES]);

unsafe extern "C" fn strtok(s: *mut u8, marks: *const u8) -> *mut u8 {
    // SAFETY: the program's own strings.
    unsafe { TOKENS.mine().0.next(s, marks) }
}

unsafe extern "C" fn wcstok(s: *mut u16, marks: *const u16) -> *mut u16 {
    // SAFETY: the program's own strings.
    unsafe { TOKENS.mine().1.next(s, marks) }
}

extern "C" fn get_last_error() -> u32 {
    ERRORS.mine().get()
}

/// `SetLastError`.
pub extern "C" fn set_last_error(e: u32) {
    ERRORS.mine().set(e);
}

/// `OutputDebugStringW`: the run log, plain characters, others as `?`.
unsafe extern "C" fn debug_string(s: *const u16) {
    let mut line = [0u8; 128];
    let mut p = s;
    loop {
        let mut n = 0;
        while n < line.len() {
            // SAFETY: as `qsort`; no further than the end mark.
            let c = unsafe { *p };
            if c == 0 {
                break;
            }
            line[n] = u8::try_from(c).ok().filter(u8::is_ascii).unwrap_or(b'?');
            n += 1;
            p = p.wrapping_add(1);
        }
        if n == 0 {
            return;
        }
        log(&line[..n]);
    }
}

/// `FlushInstructionCache`: the program wrote code there. No address: all
/// of the program's own pages, whose length the loader left here.
extern "C" fn flush_code(_: u32, at: u32, len: u32) -> u32 {
    let (at, len) = if at == 0 {
        (PROGRAM_VA, with(|s| s.pages))
    } else {
        (at, len)
    };
    u32::from(fresh(at, len))
}

/// Says how long the program's pages are, its libraries' with them.
pub(crate) fn pages_are(len: u32) {
    with(|s| s.pages = len);
}

/// What [`pages_are`] was told last.
pub(crate) fn pages() -> u32 {
    with(|s| s.pages)
}

/// `TerminateProcess`: its own only, the one there is.
extern "C" fn terminate_process(_: u32, code: u32) -> u32 {
    files::exit(code)
}

/// No file is written and no floating-point state is kept: nothing to do
/// (`_fcloseall`: only a program that is ending calls it).
extern "C" fn nothing() -> c_int {
    0
}

static REGIONS: Shared<Regions> = Shared::new(Regions::new());

const DENIED: u32 = 5;
const NO_ROOM: u32 = 8;
const BAD_PARAMETER: u32 = 87;

/// `VirtualAlloc`: a region anywhere, or pages of one it has. (Every page may
/// be written and run, whatever it asks: ADR-0043 rule 4.)
#[optimize(size)]
extern "C" fn virtual_alloc(at: usize, len: usize, kind: u32, _rights: u32) -> usize {
    const COMMIT: u32 = 0x1000;
    const RESERVE: u32 = 0x2000;
    let commit = kind & COMMIT != 0;
    if at != 0 {
        let given = commit.then(|| REGIONS.with(|r| r.give(at, len, true)));
        if let Some(at) = given.flatten() {
            return at;
        }
        if kind & RESERVE != 0 {
            return at_that_place(at, len, commit);
        }
        set_last_error(BAD_PARAMETER);
        return 0;
    }
    let Some(need) = Regions::need(len) else {
        set_last_error(BAD_PARAMETER);
        return 0;
    };
    let place = REGIONS.with(|r| heap(|h| r.place(h, LARGE_SECTIONS as usize, len, !commit)));
    if let Some(at) = place {
        let made = at_that_place(at, len, commit);
        if made != 0 {
            return made;
        }
    }
    // (none at a multiple of 64 KB: any page's start)
    let block = malloc(need).cast::<u8>();
    let base = REGIONS.with(|r| {
        // SAFETY: a block of that many bytes, freed only as the region is.
        let base = (!block.is_null())
            .then(|| unsafe { r.add(block, None, len) })
            .flatten()?;
        if commit {
            r.give(base, len, true)?;
        }
        Some(base)
    });
    base.unwrap_or_else(|| {
        free(block.cast());
        set_last_error(NO_ROOM);
        0
    })
}

/// A region's block given back, or cut to the `left` bytes that are others'.
#[optimize(size)]
fn let_go(block: usize, left: usize) {
    let block = block as *mut c_void;
    if left == 0 {
        free(block);
    } else if let Some(w) = word(block) {
        heap(|h| h.resize(w, left / 8));
    }
}

/// A region where the program wants it, if it is free there.
#[inline(never)]
#[optimize(size)]
fn at_that_place(at: usize, len: usize, commit: bool) -> usize {
    /// `ERROR_INVALID_ADDRESS`: not there; it may ask for another place.
    const NOT_THERE: u32 = 487;
    let base = at & !(STEP - 1);
    let all = len.saturating_add(at - base);
    let made = REGIONS.with(|r| {
        let block = heap(|h| r.at(h, LARGE_SECTIONS as usize, base, all))?;
        // SAFETY: the block just taken or grown holds them, cut or given
        // back only as the region is.
        let made = unsafe { r.add(block as *mut u8, Some(base), all) };
        if made.is_none() {
            // (no room to list it)
            let_go(block, base.saturating_sub(block));
        } else if commit {
            r.give(at, len, true);
        }
        made
    });
    made.unwrap_or_else(|| {
        set_last_error(NOT_THERE);
        0
    })
}

/// `GlobalMemoryStatus`: the X51v's 64 MB, and of it what is really free. A
/// game picks its textures by this, or a file on the card for what it is told
/// has no room: too little said makes it slow, too much makes it fail.
#[optimize(size)]
unsafe extern "C" fn memory_status(to: *mut [u32; 8]) {
    const ALL: u32 = 64 << 20;
    /// A program's own addresses, as Windows CE has them.
    const SLOT: u32 = 32 << 20;
    let free = room();
    let used = 100 - free.min(ALL) / (ALL / 100);
    let v = [32, used, ALL, free, 0, 0, SLOT, free.min(SLOT)];
    // SAFETY: the program's own memory.
    unsafe { to.write_unaligned(v) };
}

/// `VirtualQuery`: what is at an address, and for how long.
#[optimize(size)]
unsafe extern "C" fn virtual_query(at: usize, to: *mut [u32; 7], len: usize) -> usize {
    const LEN: usize = 28;
    /// `PAGE_EXECUTE_READWRITE`, `MEM_PRIVATE`, `MEM_IMAGE`.
    const ALL: u32 = 0x40;
    const PRIVATE: u32 = 0x2_0000;
    const IMAGE: u32 = 0x100_0000;
    /// `MEM_COMMIT`, `MEM_RESERVE`, `MEM_FREE`.
    const GIVEN: u32 = 0x1000;
    const KEPT: u32 = 0x2000;
    const FREE: u32 = 0x1_0000;
    /// Past the last address a program may have.
    const TOP: usize = 0x8000_0000;
    /// Threads' stacks: the first's, below it the others'.
    const SLOT: usize = rp_hal_user::STACKS_TOP as usize;
    const MAIN: usize = SLOT - rp_hal_user::STACK_SPAN as usize;
    const EACH: usize = rp_hal_user::SMALL_STACK as usize;
    const STACKS: usize = MAIN - (rp_hal_user::PROGRAM_THREADS as usize - 1) * EACH;
    if to.is_null() || len < LEN || at >= TOP {
        set_last_error(BAD_PARAMETER);
        return 0;
    }
    let at = at & !(PAGE - 1);
    let own = rp_hal_user::PROGRAM_VA as usize;
    let end = own + pages() as usize;
    let heap_at = LARGE_SECTIONS as usize;
    // (whose, how long, in use, its own)
    let (whose, long, how, what) = if at < own {
        (0, own - at, FREE, 0)
    } else if at < end {
        (own, end - at, GIVEN, IMAGE)
    } else if at < STACKS {
        (end, STACKS - at, KEPT, PRIVATE)
    } else if at < SLOT {
        // (its bottom is where a program looks how much stack it has left)
        let (from, to) = if at < MAIN {
            (at / EACH * EACH, at / EACH * EACH + EACH)
        } else {
            (MAIN, SLOT)
        };
        (from, to - at, GIVEN, PRIVATE)
    } else if at < heap_at {
        (SLOT, heap_at - at, KEPT, PRIVATE)
    } else {
        let page = REGIONS.with(|r| {
            heap(|h| {
                if at < heap_at + 8 * h.words().len() {
                    r.page(h, heap_at, at)
                } else {
                    Page::End
                }
            })
        });
        match page {
            Page::Given(whose, n) => (whose, n, GIVEN, PRIVATE),
            Page::Kept(whose, n) => (whose, n, KEPT, PRIVATE),
            Page::Free(n) => (0, n, FREE, 0),
            Page::End => (at, TOP - at, GIVEN, PRIVATE),
        }
    };
    let now = match how {
        FREE => 1,
        KEPT => 0,
        _ => ALL,
    };
    let first = if how == FREE { 0 } else { ALL };
    let v = [at as u32, whose as u32, first, long as u32, how, now, what];
    // SAFETY: the program's own memory, of the length it says.
    unsafe { to.write_unaligned(v) };
    LEN
}

#[optimize(size)]
extern "C" fn virtual_free(at: usize, len: usize, kind: u32) -> c_int {
    const DECOMMIT: u32 = 0x4000;
    const RELEASE: u32 = 0x8000;
    let ok = match kind {
        DECOMMIT => REGIONS.with(|r| r.give(at, len, false)).is_some(),
        // (its size must be 0: the whole region)
        RELEASE if len == 0 => {
            let block = REGIONS.with(|r| r.free(at));
            if let Some((block, left)) = block {
                let_go(block as usize, left);
            }
            block.is_some()
        }
        _ => false,
    };
    if !ok {
        set_last_error(BAD_PARAMETER);
    }
    c_int::from(ok)
}

/// `VirtualCopy`: a device's registers, or memory by its place in the chips.
/// No program has either (ADR-0043 rule 8): refused, and it goes on.
extern "C" fn virtual_copy(_to: u32, _from: u32, _len: u32, _rights: u32) -> c_int {
    set_last_error(DENIED);
    0
}

/// `GetLocalTime`. The kernel is asked once; the clock here counts on.
#[optimize(size)]
unsafe extern "C" fn local_time(to: *mut [u16; 8]) {
    static FIRST: Shared<(u32, u64)> = Shared::new((0, 0));
    let now = ticks();
    let (s, from) = FIRST.with(|f| {
        if f.0 == 0 {
            *f = (rp_hal_user::local_time(), now);
        }
        *f
    });
    let ms = now.saturating_sub(from) / u64::from(HZ / 1_000);
    let s = s.wrapping_add((ms / 1_000) as u32);
    // SAFETY: the program's own memory.
    unsafe { to.write_unaligned(text::system_time(s, (ms % 1_000) as u16)) };
}

/// Where a function is, as the program calls it: ARM code ([`arm!`]).
#[derive(Clone, Copy)]
pub struct At(pub(crate) *const ());
// SAFETY: the address of code, which nothing changes.
unsafe impl Sync for At {}

impl At {
    /// `f`: ARM code, or what [`arm!`] makes.
    pub(crate) const fn new(f: *const ()) -> Self {
        Self(f)
    }

    /// Its address.
    #[must_use]
    pub fn address(self) -> u32 {
        self.0 as usize as u32
    }
}

/// `mmtimer`'s that need a thread, by name.
pub const MMTIMER: [(&str, At); 2] = [
    ("timeSetEvent", At(arm!(crate::timers::time_set_event))),
    ("timeKillEvent", At(arm!(crate::timers::time_kill_event))),
];

/// `coredll`'s functions here, by name. A constant, for the table above
/// this crate to be made from while building (`personality/ce/host`): the
/// names never reach the device.
pub const COREDLL: [(&str, At); 189] = [
    ("CreateFileW", At(arm!(files::create_file))),
    ("ReadFile", At(arm!(files::read_file))),
    ("WriteFile", At(arm!(files::write_file))),
    ("SetFilePointer", At(arm!(files::set_file_pointer))),
    ("GetFileSize", At(arm!(files::file_size))),
    ("GetFileAttributesW", At(arm!(files::attributes))),
    ("GetModuleFileNameW", At(arm!(files::module_file_name))),
    ("FindFirstFileW", At(arm!(files::find_first))),
    ("FindNextFileW", At(arm!(files::find_next))),
    ("FindClose", At(arm!(files::find_close))),
    ("fopen", At(arm!(files::fopen))),
    ("_wfopen", At(arm!(files::wfopen))),
    ("_wfreopen", At(arm!(files::wfreopen))),
    ("_getstdfilex", At(arm!(files::standard))),
    ("_fileno", At(arm!(files::file_number))),
    ("CopyFileW", At(arm!(files::copy_file))),
    ("SetFileAttributesW", At(arm!(files::set_attributes))),
    ("GetFileInformationByHandle", At(arm!(files::about_handle))),
    ("GetCommandLineW", At(arm!(crate::pages::command_line))),
    ("fclose", At(arm!(files::fclose))),
    ("fread", At(arm!(files::fread))),
    ("fgetc", At(arm!(files::fgetc))),
    ("ungetc", At(arm!(files::ungetc))),
    ("fwrite", At(arm!(files::fwrite))),
    ("fputs", At(arm!(files::fputs))),
    ("fputc", At(arm!(files::fputc))),
    ("fflush", At(arm!(files::fflush))),
    ("DeleteFileW", At(arm!(files::delete_file))),
    ("MoveFileW", At(arm!(files::move_file))),
    ("CreateDirectoryW", At(arm!(files::create_directory))),
    ("SetEndOfFile", At(arm!(files::set_end_of_file))),
    ("FlushFileBuffers", At(arm!(files::flush_file))),
    ("fgets", At(arm!(files::fgets))),
    ("feof", At(arm!(files::feof))),
    ("fseek", At(arm!(files::fseek))),
    ("ftell", At(arm!(files::ftell))),
    ("LoadLibraryW", At(arm!(load_library))),
    ("LoadLibraryExW", At(arm!(load_library_ex))),
    ("FreeLibrary", At(arm!(free_library))),
    ("GetModuleHandleW", At(arm!(module_handle))),
    ("GetProcAddressA", At(arm!(function_a))),
    ("GetProcAddressW", At(arm!(function_w))),
    ("TlsCall", At(arm!(storage_call))),
    ("TlsGetValue", At(arm!(storage_get))),
    ("TlsSetValue", At(arm!(storage_set))),
    ("IsBadCodePtr", At(arm!(is_bad_code))),
    ("IsBadReadPtr", At(arm!(is_bad_read))),
    ("IsBadWritePtr", At(arm!(is_bad_write))),
    ("sprintf", At(pr::rp_ce_sprintf as *const ())),
    ("_gcvt", At(arm!(pr::gcvt))),
    ("vsprintf", At(pr::rp_ce_vsprintf as *const ())),
    ("_snprintf", At(pr::rp_ce_snprintf as *const ())),
    ("_vsnprintf", At(pr::rp_ce_vsnprintf as *const ())),
    ("swprintf", At(pr::rp_ce_swprintf as *const ())),
    ("vswprintf", At(pr::rp_ce_vswprintf as *const ())),
    ("_snwprintf", At(pr::rp_ce_snwprintf as *const ())),
    ("_vsnwprintf", At(pr::rp_ce_vsnwprintf as *const ())),
    ("wsprintfW", At(pr::rp_ce_wsprintf as *const ())),
    ("wvsprintfW", At(pr::rp_ce_wvsprintf as *const ())),
    ("fprintf", At(pr::rp_ce_fprintf as *const ())),
    ("vfprintf", At(pr::rp_ce_vfprintf as *const ())),
    ("printf", At(pr::rp_ce_printf as *const ())),
    ("vprintf", At(pr::rp_ce_vprintf as *const ())),
    ("VirtualAlloc", At(arm!(virtual_alloc))),
    ("VirtualFree", At(arm!(virtual_free))),
    ("GlobalMemoryStatus", At(arm!(memory_status))),
    ("VirtualQuery", At(arm!(virtual_query))),
    ("VirtualCopy", At(arm!(virtual_copy))),
    ("GetLocalTime", At(arm!(local_time))),
    ("malloc", At(arm!(malloc))),
    ("free", At(arm!(free))),
    ("calloc", At(arm!(calloc))),
    ("realloc", At(arm!(realloc))),
    ("LocalAlloc", At(arm!(local_alloc))),
    ("LocalSize", At(arm!(local_size))),
    ("_msize", At(arm!(local_size))),
    ("HeapSize", At(arm!(heap_size))),
    ("LocalFree", At(arm!(local_free))),
    ("memcpy", At(arm!(st::mem_move))),
    ("memmove", At(arm!(st::mem_move))),
    ("memset", At(arm!(st::mem_set))),
    ("memcmp", At(arm!(st::mem_cmp))),
    ("memchr", At(arm!(st::mem_chr))),
    ("strlen", At(arm!(st::len::<u8>))),
    ("wcslen", At(arm!(st::len::<u16>))),
    ("strcpy", At(arm!(st::cpy::<u8>))),
    ("wcscpy", At(arm!(st::cpy::<u16>))),
    ("strcat", At(arm!(st::cat::<u8>))),
    ("wcscat", At(arm!(st::cat::<u16>))),
    ("strncpy", At(arm!(st::ncpy::<u8>))),
    ("wcsncpy", At(arm!(st::ncpy::<u16>))),
    ("strncat", At(arm!(st::ncat::<u8>))),
    ("wcsncat", At(arm!(st::ncat::<u16>))),
    ("strcmp", At(arm!(st::cmp::<u8>))),
    ("wcscmp", At(arm!(st::cmp::<u16>))),
    ("strncmp", At(arm!(st::ncmp::<u8>))),
    ("wcsncmp", At(arm!(st::ncmp::<u16>))),
    ("_stricmp", At(arm!(st::icmp::<u8>))),
    ("_wcsicmp", At(arm!(st::icmp::<u16>))),
    ("_strnicmp", At(arm!(st::nicmp::<u8>))),
    ("_wcsnicmp", At(arm!(st::nicmp::<u16>))),
    ("strchr", At(arm!(st::chr::<u8>))),
    ("wcschr", At(arm!(st::chr::<u16>))),
    ("strrchr", At(arm!(st::rchr::<u8>))),
    ("wcsrchr", At(arm!(st::rchr::<u16>))),
    ("strstr", At(arm!(st::find::<u8>))),
    ("wcsstr", At(arm!(st::find::<u16>))),
    ("_strupr", At(arm!(st::upr::<u8>))),
    ("_wcsupr", At(arm!(st::upr::<u16>))),
    ("_strlwr", At(arm!(st::lwr::<u8>))),
    ("_wcslwr", At(arm!(st::lwr::<u16>))),
    ("atoi", At(arm!(st::number::<u8>))),
    ("atol", At(arm!(st::number::<u8>))),
    ("_wtol", At(arm!(st::number::<u16>))),
    ("tolower", At(arm!(st::lower))),
    ("towlower", At(arm!(st::lower))),
    ("toupper", At(arm!(st::upper))),
    ("towupper", At(arm!(st::upper))),
    ("strtok", At(arm!(strtok))),
    ("wcstok", At(arm!(wcstok))),
    ("abs", At(arm!(abs))),
    ("SetRect", At(arm!(set_rect))),
    ("QueryPerformanceCounter", At(arm!(counter))),
    ("QueryPerformanceFrequency", At(arm!(counter_rate))),
    ("InterlockedIncrement", At(arm!(interlocked_up))),
    ("InterlockedDecrement", At(arm!(interlocked_down))),
    ("??2@YAPAXI@Z", At(arm!(malloc))),
    ("??_U@YAPAXI@Z", At(arm!(malloc))),
    ("??3@YAXPAX@Z", At(arm!(free))),
    ("??_V@YAXPAX@Z", At(arm!(free))),
    ("qsort", At(arm!(qsort))),
    ("rand", At(arm!(rand))),
    ("srand", At(arm!(srand))),
    ("GetTickCount", At(arm!(get_tick_count))),
    ("Sleep", At(arm!(th::sleep_ms))),
    ("GetLastError", At(arm!(get_last_error))),
    ("SetLastError", At(arm!(set_last_error))),
    ("InitializeCriticalSection", At(arm!(th::section_clear))),
    ("DeleteCriticalSection", At(arm!(th::section_clear))),
    ("EnterCriticalSection", At(arm!(th::section_enter))),
    ("LeaveCriticalSection", At(arm!(th::section_leave))),
    ("TryEnterCriticalSection", At(arm!(th::section_try))),
    ("CreateThread", At(arm!(th::create_thread))),
    ("ExitThread", At(arm!(th::exit_thread))),
    ("ResumeThread", At(arm!(th::resume))),
    ("SuspendThread", At(arm!(th::suspend))),
    ("GetExitCodeThread", At(arm!(th::exit_code))),
    ("SetThreadPriority", At(arm!(th::set_priority))),
    ("GetThreadPriority", At(arm!(th::priority))),
    ("CloseHandle", At(arm!(th::close_handle))),
    ("CreateEventW", At(arm!(th::create_event))),
    ("OpenEventW", At(arm!(th::open_event))),
    ("EventModify", At(arm!(th::event_modify))),
    ("CreateMutexW", At(arm!(th::create_mutex))),
    ("ReleaseMutex", At(arm!(th::release_mutex))),
    ("CreateSemaphoreW", At(arm!(th::create_semaphore))),
    ("ReleaseSemaphore", At(arm!(th::release_semaphore))),
    ("WaitForSingleObject", At(arm!(th::wait_one))),
    ("WaitForMultipleObjects", At(arm!(th::wait_many))),
    ("OutputDebugStringW", At(arm!(debug_string))),
    ("TerminateProcess", At(arm!(terminate_process))),
    ("_fcloseall", At(arm!(nothing))),
    ("_fpreset", At(arm!(nothing))),
    ("FlushInstructionCache", At(arm!(flush_code))),
    ("RaiseException", At(crate::raise::rp_ce_raise as *const ())),
    (
        "__CxxThrowException",
        At(crate::raise::rp_ce_throw as *const ()),
    ),
    (
        "??_7exception@std@@6B@",
        At((&raw const cpp::EXCEPTION).cast()),
    ),
    ("??_7type_info@@6B@", At((&raw const cpp::TYPE).cast())),
    ("??0exception@std@@QAA@XZ", At(arm!(cpp::exception_new))),
    ("??0exception@std@@QAA@PBD@Z", At(arm!(cpp::exception_says))),
    (
        "??0exception@std@@QAA@ABV01@@Z",
        At(arm!(cpp::exception_copy)),
    ),
    (
        "??4exception@std@@QAAAAV01@ABV01@@Z",
        At(arm!(cpp::exception_copy)),
    ),
    ("??1exception@std@@UAA@XZ", At(arm!(cpp::exception_over))),
    (
        "?what@exception@std@@UBAPBDXZ",
        At(arm!(cpp::exception_what)),
    ),
    ("??8type_info@@QBAHABV0@@Z", At(arm!(cpp::type_same))),
    ("??9type_info@@QBAHABV0@@Z", At(arm!(cpp::type_other))),
    ("?name@type_info@@QBAPBDXZ", At(arm!(cpp::type_name))),
    ("?raw_name@type_info@@QBAPBDXZ", At(arm!(cpp::type_name))),
    ("__RTtypeid", At(arm!(cpp::type_of))),
    ("__RTDynamicCast", At(arm!(cpp::cast))),
    ("setjmp", At(crate::ways::rp_ce_setjmp as *const ())),
    ("longjmp", At(crate::ways::rp_ce_longjmp as *const ())),
    ("CreateFileForMappingW", At(arm!(files::create_file))),
    ("CreateFileMappingW", At(arm!(files::create_mapping))),
    ("MapViewOfFile", At(arm!(files::map_view))),
    ("FlushViewOfFile", At(arm!(files::flush_view))),
    ("UnmapViewOfFile", At(arm!(files::unmap_view))),
    ("fwprintf", At(pr::rp_ce_fwprintf as *const ())),
    ("vfwprintf", At(pr::rp_ce_vfwprintf as *const ())),
];
