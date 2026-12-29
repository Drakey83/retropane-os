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

use crate::edge::{arm, call};
use crate::faults::{is_bad_code, is_bad_read, is_bad_write};
use crate::files;
use crate::libraries::{
    free_library, function_a, function_w, load_library, load_library_ex, module_handle, new_words,
    storage_call, storage_get, storage_set,
};
use crate::pages::fresh;
use crate::print as pr;
use crate::regions::Regions;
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
    heap(|h| {
        w.checked_sub(1)
            .and_then(|i| h.words().get(i))
            .map_or(0, |&head| (head >> 1) as usize * 8)
    })
}

/// `LocalSize`.
extern "C" fn local_size(p: *mut c_void) -> usize {
    word(p).map_or(0, held)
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

/// Says how long the program's pages are, before it starts.
pub(crate) fn pages_are(len: u32) {
    with(|s| s.pages = len);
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
    let commit = kind & COMMIT != 0;
    if at != 0 {
        // (a region at a place it names can't be had, as documented it may)
        let given = commit.then(|| REGIONS.with(|r| r.give(at, len, true)));
        return given.flatten().unwrap_or_else(|| {
            set_last_error(BAD_PARAMETER);
            0
        });
    }
    let Some(need) = Regions::need(len) else {
        set_last_error(BAD_PARAMETER);
        return 0;
    };
    let block = malloc(need).cast::<u8>();
    let base = REGIONS.with(|r| {
        // SAFETY: a block of that many bytes, freed only as the region is.
        let base = (!block.is_null())
            .then(|| unsafe { r.add(block, len) })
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

#[optimize(size)]
extern "C" fn virtual_free(at: usize, len: usize, kind: u32) -> c_int {
    const DECOMMIT: u32 = 0x4000;
    const RELEASE: u32 = 0x8000;
    let ok = match kind {
        DECOMMIT => REGIONS.with(|r| r.give(at, len, false)).is_some(),
        // (its size must be 0: the whole region)
        RELEASE if len == 0 => {
            let block = REGIONS.with(|r| r.free(at));
            free(block.unwrap_or_default().cast());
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
pub struct At(*const ());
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

/// `coredll`'s functions here, by name. A constant, for the table above
/// this crate to be made from while building (`personality/ce/host`): the
/// names never reach the device.
pub const COREDLL: [(&str, At); 156] = [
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
    ("fclose", At(arm!(files::fclose))),
    ("fread", At(arm!(files::fread))),
    ("fgetc", At(arm!(files::fgetc))),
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
    ("VirtualCopy", At(arm!(virtual_copy))),
    ("GetLocalTime", At(arm!(local_time))),
    ("malloc", At(arm!(malloc))),
    ("free", At(arm!(free))),
    ("calloc", At(arm!(calloc))),
    ("realloc", At(arm!(realloc))),
    ("LocalAlloc", At(arm!(local_alloc))),
    ("LocalSize", At(arm!(local_size))),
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
    ("Sleep", At(arm!(sleep_ms))),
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
    ("GetExitCodeThread", At(arm!(th::exit_code))),
    ("SetThreadPriority", At(arm!(th::set_priority))),
    ("GetThreadPriority", At(arm!(th::priority))),
    ("CloseHandle", At(arm!(th::close_handle))),
    ("CreateEventW", At(arm!(th::create_event))),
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
    ("setjmp", At(crate::ways::rp_ce_setjmp as *const ())),
    ("longjmp", At(crate::ways::rp_ce_longjmp as *const ())),
    ("CreateFileForMappingW", At(arm!(files::create_file))),
    ("CreateFileMappingW", At(arm!(files::create_mapping))),
    ("MapViewOfFile", At(arm!(files::map_view))),
    ("FlushViewOfFile", At(arm!(files::flush_view))),
    ("UnmapViewOfFile", At(arm!(files::unmap_view))),
];
