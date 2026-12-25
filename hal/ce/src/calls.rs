//! `coredll`'s functions, by name. In the order the games' ranking asks
//! (docs/research/api-backlog-games.md); what isn't here yet ends the
//! program only when called, and is named (`missing!`).
//!
//! One thread: `CreateThread` isn't here, so nothing below is entered twice
//! at once, but `qsort`'s comparison may call back in: no state is borrowed
//! across it.

use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void};

use rp_ce_api::{Dll, Entry, Key, Library, entry, sorted};
use rp_hal_api::RegisterBus;
use rp_hal_user::{
    BOARD_LARGE_WORD, Device, LARGE_SECTIONS, PROGRAM_VA, Window, board_word, exit, log, sleep,
};
use rp_heap::Heap;

use crate::pages::fresh;
use crate::strings::{self as st, Token};
use crate::text;

/// What the functions remember.
struct State {
    heap: Option<Heap<'static>>,
    error: u32,
    rand: u32,
    /// The OS timer's counter last read, and the ticks counted so far.
    clock: (u32, u64),
    /// The program's pages, in bytes.
    pages: u32,
}

struct Kept(UnsafeCell<State>);
// SAFETY: one thread (the module's docs).
unsafe impl Sync for Kept {}

static STATE: Kept = Kept(UnsafeCell::new(State {
    heap: None,
    error: 0,
    rand: 1,
    clock: (0, 0),
    pages: 0,
}));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    // SAFETY: one thread, and no `f` here calls the program or `with`.
    f(unsafe { &mut *STATE.0.get() })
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

/// A block's address by its word in the heap, and back.
fn place(word: usize) -> *mut c_void {
    (LARGE_SECTIONS as usize + 8 * word) as *mut c_void
}

fn word(p: *mut c_void) -> Option<usize> {
    let off = (p as usize).checked_sub(LARGE_SECTIONS as usize)?;
    off.is_multiple_of(8).then_some(off / 8)
}

extern "C" fn malloc(n: usize) -> *mut c_void {
    heap(|h| h.take(n)).map_or(core::ptr::null_mut(), place)
}

extern "C" fn free(p: *mut c_void) {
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

unsafe extern "C" fn realloc(p: *mut c_void, n: usize) -> *mut c_void {
    let Some(w) = word(p) else {
        return malloc(n);
    };
    if n == 0 {
        free(p);
        return core::ptr::null_mut();
    }
    let had = heap(|h| {
        w.checked_sub(1)
            .and_then(|i| h.words().get(i))
            .map_or(0, |&head| (head >> 1) as usize * 8)
    });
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

type Compare = extern "C" fn(*const u8, *const u8) -> c_int;

unsafe extern "C" fn qsort(base: *mut u8, n: usize, each: usize, compare: Compare) {
    let at = |i: usize| base.wrapping_add(i * each);
    text::sort(n, &mut |a, b| compare(at(a), at(b)) < 0, &mut |a, b| {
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
    let now = Window::of(Device::Ost).read32(OSCR);
    with(|s| {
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
struct Tokens(Token<u8>, Token<u16>);
// SAFETY: one thread (the module's docs).
unsafe impl Sync for Tokens {}
static TOKENS: Tokens = Tokens(Token::new(), Token::new());

unsafe extern "C" fn strtok(s: *mut u8, marks: *const u8) -> *mut u8 {
    // SAFETY: the program's own strings.
    unsafe { TOKENS.0.next(s, marks) }
}

unsafe extern "C" fn wcstok(s: *mut u16, marks: *const u16) -> *mut u16 {
    // SAFETY: the program's own strings.
    unsafe { TOKENS.1.next(s, marks) }
}

/// `Sleep`: `INFINITE` for ever; the kernel sleeps a second at most a call.
extern "C" fn sleep_ms(ms: u32) {
    const INFINITE: u32 = !0;
    let mut left = ms;
    loop {
        let n = left.min(1_000);
        let _ = sleep(n * (HZ / 1_000));
        if ms != INFINITE {
            left -= n;
            if left == 0 {
                return;
            }
        }
    }
}

extern "C" fn get_last_error() -> u32 {
    with(|s| s.error)
}

extern "C" fn set_last_error(e: u32) {
    with(|s| s.error = e);
}

/// The start of a `CRITICAL_SECTION` as the SDK lays it out: how often it
/// is held, and by whom.
#[repr(C)]
struct Section {
    count: i32,
    owner: u32,
}

unsafe extern "C" fn section_clear(s: *mut Section) {
    // SAFETY: as `qsort`: the program's own section.
    unsafe { *s = Section { count: 0, owner: 0 } };
}

/// One thread: it is never held by another.
unsafe extern "C" fn section_enter(s: *mut Section) {
    // SAFETY: as `section_clear`.
    let s = unsafe { &mut *s };
    s.count += 1;
    s.owner = 1;
}

unsafe extern "C" fn section_leave(s: *mut Section) {
    // SAFETY: as `section_clear`.
    let s = unsafe { &mut *s };
    s.count = (s.count - 1).max(0);
    if s.count == 0 {
        s.owner = 0;
    }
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

/// Says how long the program's pages are, before it starts.
pub(crate) fn pages_are(len: u32) {
    with(|s| s.pages = len);
}

/// `TerminateProcess`: its own only, the one there is.
extern "C" fn terminate_process(_: u32, code: u32) -> u32 {
    exit(code)
}

/// No files are open and no floating-point state is kept: nothing to do.
extern "C" fn nothing() -> c_int {
    0
}

/// Where a function is.
#[derive(Clone, Copy)]
struct At(*const ());
// SAFETY: the address of code, which nothing changes.
unsafe impl Sync for At {}

/// `coredll` as we have it: each name checked against the published list
/// while this is built, bound by its number (rp-ce-api).
static COREDLL: [Entry<At>; 75] = sorted([
    core("malloc", malloc as *const ()),
    core("free", free as *const ()),
    core("calloc", calloc as *const ()),
    core("realloc", realloc as *const ()),
    core("LocalAlloc", local_alloc as *const ()),
    core("LocalFree", local_free as *const ()),
    core("memcpy", st::mem_move as *const ()),
    core("memmove", st::mem_move as *const ()),
    core("memset", st::mem_set as *const ()),
    core("memcmp", st::mem_cmp as *const ()),
    core("memchr", st::mem_chr as *const ()),
    core("strlen", st::len::<u8> as *const ()),
    core("wcslen", st::len::<u16> as *const ()),
    core("strcpy", st::cpy::<u8> as *const ()),
    core("wcscpy", st::cpy::<u16> as *const ()),
    core("strcat", st::cat::<u8> as *const ()),
    core("wcscat", st::cat::<u16> as *const ()),
    core("strncpy", st::ncpy::<u8> as *const ()),
    core("wcsncpy", st::ncpy::<u16> as *const ()),
    core("strncat", st::ncat::<u8> as *const ()),
    core("wcsncat", st::ncat::<u16> as *const ()),
    core("strcmp", st::cmp::<u8> as *const ()),
    core("wcscmp", st::cmp::<u16> as *const ()),
    core("strncmp", st::ncmp::<u8> as *const ()),
    core("wcsncmp", st::ncmp::<u16> as *const ()),
    core("_stricmp", st::icmp::<u8> as *const ()),
    core("_wcsicmp", st::icmp::<u16> as *const ()),
    core("_strnicmp", st::nicmp::<u8> as *const ()),
    core("_wcsnicmp", st::nicmp::<u16> as *const ()),
    core("strchr", st::chr::<u8> as *const ()),
    core("wcschr", st::chr::<u16> as *const ()),
    core("strrchr", st::rchr::<u8> as *const ()),
    core("wcsrchr", st::rchr::<u16> as *const ()),
    core("strstr", st::find::<u8> as *const ()),
    core("wcsstr", st::find::<u16> as *const ()),
    core("_strupr", st::upr::<u8> as *const ()),
    core("_wcsupr", st::upr::<u16> as *const ()),
    core("_strlwr", st::lwr::<u8> as *const ()),
    core("_wcslwr", st::lwr::<u16> as *const ()),
    core("atoi", st::number::<u8> as *const ()),
    core("atol", st::number::<u8> as *const ()),
    core("_wtol", st::number::<u16> as *const ()),
    core("tolower", st::lower as *const ()),
    core("towlower", st::lower as *const ()),
    core("toupper", st::upper as *const ()),
    core("towupper", st::upper as *const ()),
    core("strtok", strtok as *const ()),
    core("wcstok", wcstok as *const ()),
    core("abs", abs as *const ()),
    core("SetRect", set_rect as *const ()),
    core("QueryPerformanceCounter", counter as *const ()),
    core("QueryPerformanceFrequency", counter_rate as *const ()),
    core("InterlockedIncrement", interlocked_up as *const ()),
    core("InterlockedDecrement", interlocked_down as *const ()),
    core("??2@YAPAXI@Z", malloc as *const ()),
    core("??_U@YAPAXI@Z", malloc as *const ()),
    core("??3@YAXPAX@Z", free as *const ()),
    core("??_V@YAXPAX@Z", free as *const ()),
    core("qsort", qsort as *const ()),
    core("rand", rand as *const ()),
    core("srand", srand as *const ()),
    core("GetTickCount", get_tick_count as *const ()),
    core("Sleep", sleep_ms as *const ()),
    core("GetLastError", get_last_error as *const ()),
    core("SetLastError", set_last_error as *const ()),
    core("InitializeCriticalSection", section_clear as *const ()),
    core("DeleteCriticalSection", section_clear as *const ()),
    core("EnterCriticalSection", section_enter as *const ()),
    core("LeaveCriticalSection", section_leave as *const ()),
    core("OutputDebugStringW", debug_string as *const ()),
    core("TerminateProcess", terminate_process as *const ()),
    core("_fcloseall", nothing as *const ()),
    core("_fpreset", nothing as *const ()),
    core("fflush", nothing as *const ()),
    core("FlushInstructionCache", flush_code as *const ()),
]);

const fn core(name: &str, at: *const ()) -> Entry<At> {
    entry(Dll::Coredll, name, At(at))
}

/// Our function for `key` of the library `dll`: where it is.
#[must_use]
pub fn function(dll: &[u8], key: Key<'_>) -> Option<u32> {
    match Dll::named(dll)? {
        Dll::Coredll => Library::new(Dll::Coredll, &COREDLL)
            .find(key)
            .map(|at| at.0 as usize as u32),
        _ => None,
    }
}
