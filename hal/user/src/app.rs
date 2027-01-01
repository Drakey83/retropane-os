//! The app-program runtime (2026-11-14: every app its own program;
//! docs/design/app-scope.md).
//!
//! An app is a PE user image like any process (`hal/user/user.x`,
//! `xtask/src/userimg.rs`). Until the shell runs on the kernel, the shell
//! itself loads it (relocated by `rp-kernel-pe` into memory it owns) and
//! calls its entry once with an opening record; the entry puts the app's
//! state in its own `.bss` ([`AppSlot`]) and hands back the program. Under
//! the kernel the same image becomes a process and the same program is
//! driven over IPC (ADR-0016); only this runtime changes.
//!
//! - [`app_entry!`]: the entry the shell calls, `rp_app_entry(&mut T)`.
//! - With the `app` feature, `_start` (the PE's entry point) branches to
//!   it, and the panic handler stops on an undefined instruction, which the
//!   shell's fault handler reports with the app's address (in the test
//!   stage an app shares the shell's address space: quality audit C99).

use core::cell::{Cell, UnsafeCell};
use core::mem::MaybeUninit;

/// One value of `T` in a program's `.bss`, made once: the app's state.
/// The image is loaded afresh (its `.bss` zeroed) each time it opens, so
/// "once" is once per opening.
pub struct AppSlot<T> {
    taken: Cell<bool>,
    value: UnsafeCell<MaybeUninit<T>>,
}

// SAFETY: the value is reached only through the one `&'static mut` that
// `put_with` hands out, at most once (the flag), so it is never shared; an
// app program runs on the shell's one thread (ARMv5 has no atomics, and
// nothing here needs them).
unsafe impl<T> Sync for AppSlot<T> {}

impl<T> AppSlot<T> {
    /// An empty slot.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            taken: Cell::new(false),
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// The value made by `make`, the first time; `None` after.
    // The one `&'static mut` ever made of the value (the flag): the lint
    // sees only a shared `self` lending a unique borrow (as
    // rp_hal_x51v:cardsink's).
    #[allow(clippy::mut_from_ref)]
    pub fn put_with(&'static self, make: impl FnOnce() -> T) -> Option<&'static mut T> {
        if self.taken.replace(true) {
            return None;
        }
        // SAFETY: the flag was clear, so no reference to the value exists,
        // and none will be made again; the cell lives as long as the image.
        let cell = unsafe { &mut *self.value.get() };
        Some(cell.write(make()))
    }

    /// Makes the value with `init` in the slot itself (`init` writes it
    /// through the `MaybeUninit`, `rp_hal_mem::in_place!`, a field at a
    /// time, and returns it), for an app's state too big to be made on the
    /// stack and moved (the stack rule, P6: Contacts' 31 KB, Notes' 11 KB);
    /// `None` after the first time. As `rp_hal_pxa27x::rt::Slot::put_in`.
    #[allow(clippy::mut_from_ref)]
    pub fn put_in(
        &'static self,
        init: impl FnOnce(&'static mut MaybeUninit<T>) -> &'static mut T,
    ) -> Option<&'static mut T> {
        if self.taken.replace(true) {
            return None;
        }
        // SAFETY: as `put_with`: the flag was clear, so this is the only
        // reference ever made of the value.
        Some(init(unsafe { &mut *self.value.get() }))
    }
}

impl<T> Default for AppSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// The entry the shell calls: `app_entry!(Opening, open)` makes
/// `rp_app_entry(&mut Opening)` call `open`; its last two arguments are the
/// calls' record and what answers one (`rp_app_serve`, O5 P3).
#[macro_export]
macro_rules! app_entry {
    ($t:ty, $f:path, $call:ty, $answer:path) => {
        #[unsafe(no_mangle)]
        extern "Rust" fn rp_app_entry(o: &mut $t) {
            $f(o)
        }
        #[unsafe(no_mangle)]
        extern "Rust" fn rp_app_serve(c: &mut $call) {
            $answer(c)
        }
    };
}

/// A request to the thread that called the program (a program the shell
/// calls from its own threads: os-slim F5's decoders, F6's TLS): `op` and
/// three words, the answer.
#[cfg(target_os = "none")]
#[must_use]
pub fn ask(op: u32, a: u32, b: u32, c: u32) -> u32 {
    super::arch::syscall(super::SYS_APP, op, a, b, c)
}

/// Memory beside a program's own, lent by the shell for as long as this is
/// held: what only some of its work wants, no larger than that work needs.
#[cfg(target_os = "none")]
pub struct Space {
    op: u32,
    at: u32,
    len: usize,
}

#[cfg(target_os = "none")]
impl Space {
    /// `len` bytes, zeroed, by request `op` (its first word the bytes, 0 to
    /// give them back; its answer their address, on a page); `None` where
    /// there are none to spare. One at a time.
    #[must_use]
    pub fn new(op: u32, len: usize) -> Option<Self> {
        let at = ask(op, len as u32, 0, 0);
        (len > 0 && at != 0 && at.is_multiple_of(4096)).then_some(Self { op, at, len })
    }

    /// Them.
    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the shell opened `len` bytes there to this program alone,
        // zeroed, until they are given back, which only the drop does; this
        // is their one owner (`Space::new` makes one an answer).
        unsafe { core::slice::from_raw_parts_mut(self.at as usize as *mut u8, self.len) }
    }
}

#[cfg(target_os = "none")]
impl Drop for Space {
    fn drop(&mut self) {
        let _ = ask(self.op, 0, 0, 0);
    }
}

/// A value a program changes in place from one thread at a time (its
/// calls come from one thread, one after another): [`AppCell::with`]
/// refuses a second hold while one is out (a re-entry), never shares.
pub struct AppCell<T> {
    busy: Cell<bool>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only inside `with`, one hold at a time (the
// flag), and a program's calls come from one thread at a time.
unsafe impl<T> Sync for AppCell<T> {}

impl<T> AppCell<T> {
    /// Holding `value`.
    pub const fn new(value: T) -> Self {
        Self {
            busy: Cell::new(false),
            value: UnsafeCell::new(value),
        }
    }

    /// `f` with the value; `None` while another hold is out.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        if self.busy.replace(true) {
            return None;
        }
        // SAFETY: the flag was clear: no other reference to the value is
        // live, and none is made until it is cleared below.
        let r = f(unsafe { &mut *self.value.get() });
        self.busy.set(false);
        Some(r)
    }
}

#[cfg(feature = "heap")]
/// A program's heap (`#[global_allocator]`): `rp_heap` over `W` words of
/// its own `.bss`, made on the first request (never a piece on a stack).
pub struct AppArena<const W: usize> {
    words: UnsafeCell<[u64; W]>,
    heap: AppCell<Option<rp_heap::Heap<'static>>>,
}

#[cfg(feature = "heap")]
// SAFETY: the words are lent once, to the heap, inside `AppCell`'s one
// hold; a program's calls come from one thread at a time.
unsafe impl<const W: usize> Sync for AppArena<W> {}

#[cfg(feature = "heap")]
impl<const W: usize> AppArena<W> {
    /// Nothing taken yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            words: UnsafeCell::new([0; W]),
            heap: AppCell::new(None),
        }
    }

    /// Bytes held now, and the most ever.
    #[must_use]
    pub fn held(&self) -> (usize, usize) {
        self.heap
            .with(|h| h.as_ref().map_or((0, 0), rp_heap::Heap::held))
            .unwrap_or((0, 0))
    }

    fn with<R>(&self, f: impl FnOnce(&mut rp_heap::Heap<'static>) -> R) -> Option<R> {
        self.heap.with(|h| {
            // SAFETY: the words are lent here once (the heap is `None`
            // only before), to the heap alone, for the program's life
            // (an arena is a static: it lives as long).
            let h = h.get_or_insert_with(|| rp_heap::Heap::new(unsafe { &mut *self.words.get() }));
            f(h)
        })
    }
}

#[cfg(feature = "heap")]
impl<const W: usize> Default for AppArena<W> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "heap")]
// SAFETY: as the image's `Arena`: a block is `take`'s, inside the one
// piece, 8-aligned (larger alignments refused), as long as asked, no other
// live block's until `give` has it back.
unsafe impl<const W: usize> core::alloc::GlobalAlloc for AppArena<W> {
    // (one copy of each: put in line at every place that asks or gives back
    // they were 14 KB of the secure connections' program)
    #[inline(never)]
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        if l.align() > 8 {
            return core::ptr::null_mut();
        }
        self.with(|h| {
            let at = h.take(l.size())?;
            Some(h.words()[at..].as_mut_ptr().cast::<u8>())
        })
        .flatten()
        .unwrap_or(core::ptr::null_mut())
    }

    #[inline(never)]
    unsafe fn dealloc(&self, p: *mut u8, _: core::alloc::Layout) {
        let _ = self.with(|h| {
            let base = h.words().as_ptr() as usize;
            h.give((p as usize).wrapping_sub(base) / 8);
        });
    }
}

/// Where an app's answering entry lies after its opening one, in bytes
/// (the second word of `_start`).
pub const SERVE: u32 = 4;

/// A value every call of an app shares, made the first time it is asked
/// for: in the app's own `.bss`, as [`AppSlot`].
pub struct AppOnce<T> {
    value: UnsafeCell<Option<T>>,
}

// SAFETY: an app program runs on one thread (as `AppSlot`), so the cell is
// never reached from two.
unsafe impl<T> Sync for AppOnce<T> {}

impl<T> AppOnce<T> {
    /// Not made yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            value: UnsafeCell::new(None),
        }
    }

    /// The value, made by `make` the first time.
    pub fn get(&'static self, make: impl FnOnce() -> T) -> &'static T {
        // SAFETY: shared references only, but for `fill`'s one write, made
        // while the value is `None`: no reference into it exists.
        if unsafe { (*self.value.get()).is_none() } {
            self.fill(make);
        }
        // SAFETY: filled above and never changed again.
        unsafe { (*self.value.get()).as_ref() }.unwrap_or_else(|| {
            loop {
                core::hint::spin_loop();
            }
        })
    }

    /// The value made and put in its place. A frame of its own, gone before
    /// the caller goes on: in an app's entry it took Contacts' past the
    /// stack rule.
    #[inline(never)]
    fn fill(&'static self, make: impl FnOnce() -> T) {
        let v = make();
        // SAFETY: as `get` (`make` could have filled it: then kept).
        unsafe {
            if (*self.value.get()).is_none() {
                *self.value.get() = Some(v);
            }
        }
    }
}

impl<T> Default for AppOnce<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// [`super::SYS_APP`]: a picture of its own asked for (one more: of a slot
/// that size exactly), `r1` nothing, `r2` its width and height; its key.
pub const PIC_ALLOC: u32 = 0;
/// A picture given back: `r1` its key.
pub const PIC_FREE: u32 = 2;
/// A picture to be changed again: `r1` its key; the new one.
pub const PIC_RENEW: u32 = 3;
/// A picture's pixels opened to be written: `r1` its key, `r2` its size;
/// where they lie.
pub const PIC_WRITE: u32 = 4;
/// The same to be read.
pub const PIC_READ: u32 = 5;
/// The pixels closed: `r1` the key.
pub const PIC_SHUT: u32 = 6;
/// The rows a picture just renewed changed: `r1` its key, `r2` its size,
/// `r3` the first and last row (R898, R899).
pub const PIC_ROWS: u32 = 9;
/// How a picture was made (R898): `r1` its key, `r2` and `r3` the
/// recipe's two words ([`rp_draw`'s `Pics::recipe`]).
pub const PIC_RECIPE: u32 = 10;
/// A picture asked for that is only lent its slot (the desktop's: R1146),
/// as [`PIC_ALLOC`]; `r1` 1 when a warm program may be asked for it.
pub const PIC_LENT: u32 = 11;
/// Whether a lent picture is still there: `r1` its key; 1 or 0.
pub const PIC_IS_LENT: u32 = 12;
/// Settings kept: `r1` their name's address, `r2` the values', `r3` the
/// two's lengths; 1 when there were some, copied there.
pub const KEPT_LOAD: u32 = 7;
/// Settings to keep, as [`KEPT_LOAD`]; 1 when they were.
pub const KEPT_SAVE: u32 = 8;

/// A request about a picture ([`PIC_ALLOC`] and on); `u32::MAX` refused.
#[cfg(target_os = "none")]
#[must_use]
pub fn picture(op: u32, key: u32, w: u16, h: u16) -> u32 {
    super::arch::syscall(
        super::SYS_APP,
        op,
        key,
        u32::from(w) | u32::from(h) << 16,
        0,
    )
}

/// [`PIC_ROWS`]: picture `key` (`w` x `h`) changed rows `y0` to `y1`
/// alone since it was renewed.
#[cfg(target_os = "none")]
pub fn picture_rows(key: u32, w: u16, h: u16, y0: u16, y1: u16) {
    let _ = super::arch::syscall(
        super::SYS_APP,
        PIC_ROWS,
        key,
        u32::from(w) | u32::from(h) << 16,
        u32::from(y0) | u32::from(y1) << 16,
    );
}

/// [`PIC_RECIPE`]: picture `key` was made as `a` and `b` say.
#[cfg(target_os = "none")]
pub fn picture_recipe(key: u32, a: u32, b: u32) {
    let _ = super::arch::syscall(super::SYS_APP, PIC_RECIPE, key, a, b);
}

/// `f` with the pixels of picture `key`, its own and not yet shown, to
/// write; `false`: refused, `f` not called.
#[cfg(target_os = "none")]
pub fn pixels(key: u32, w: u16, h: u16, f: &mut dyn FnMut(&mut [u32])) -> bool {
    let at = picture(PIC_WRITE, key, w, h);
    if at == u32::MAX {
        return false;
    }
    // SAFETY: the shell opened `w` x `h` words there to this app alone,
    // until the request below closes them, and refuses a picture already
    // open; they are whole words on a page.
    f(unsafe {
        core::slice::from_raw_parts_mut(at as usize as *mut u32, usize::from(w) * usize::from(h))
    });
    let _ = picture(PIC_SHUT, key, w, h);
    true
}

/// [`pixels`] to read.
#[cfg(target_os = "none")]
pub fn pixels_read(key: u32, w: u16, h: u16, f: &mut dyn FnMut(&[u32])) -> bool {
    let at = picture(PIC_READ, key, w, h);
    if at == u32::MAX {
        return false;
    }
    // SAFETY: as `pixels`, to read.
    f(unsafe {
        core::slice::from_raw_parts(at as usize as *const u32, usize::from(w) * usize::from(h))
    });
    let _ = picture(PIC_SHUT, key, w, h);
    true
}

/// The settings kept under `name`, into `vals`; whether there were some.
#[cfg(target_os = "none")]
#[must_use]
pub fn kept_load(name: &[u8], vals: &mut [u8]) -> bool {
    let lens = name.len() as u32 & 0xFFFF | (vals.len() as u32) << 16;
    let (n, v) = (
        name.as_ptr().addr() as u32,
        vals.as_mut_ptr().expose_provenance() as u32,
    );
    super::arch::syscall(super::SYS_APP, KEPT_LOAD, n, v, lens) == 1
}

/// `vals` kept under `name`; whether they were.
#[cfg(target_os = "none")]
#[must_use]
pub fn kept_save(name: &[u8], vals: &[u8]) -> bool {
    let lens = name.len() as u32 & 0xFFFF | (vals.len() as u32) << 16;
    let (n, v) = (name.as_ptr().addr() as u32, vals.as_ptr().addr() as u32);
    super::arch::syscall(super::SYS_APP, KEPT_SAVE, n, v, lens) == 1
}

#[cfg(all(target_os = "none", feature = "app"))]
core::arch::global_asm!(
    r#"
    .section .text._start, "ax"
    .arm
    .global _start
    @ Two entries, a word each: the opening (r0 = the opening record),
    @ and 4 bytes on (`SERVE`) a call to answer (r0 = the call). Run in
    @ user mode (O5), the way back is SYS_RETURN; run in the shell's mode
    @ (the desktop, until P4 ends), it is lr.
_start:
    b       1f
    b       2f
1:  push    {{r4, lr}}
    bl      rp_app_entry
    b       3f
2:  push    {{r4, lr}}
    bl      rp_app_serve
3:  mrs     r4, cpsr
    tst     r4, #0xF
    popne   {{r4, pc}}
    mov     r7, #2
    swi     #0
"#
);

/// An app's fault: stops on `UDF`, which the shell's fault handler reports
/// with the address (the test stage has no process to end). Never unwinds.
#[cfg(all(target_os = "none", feature = "app"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: a permanently undefined instruction; the fault handler never
    // returns here.
    unsafe { core::arch::asm!("udf #0", options(noreturn)) }
}
