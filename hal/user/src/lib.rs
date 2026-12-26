//! The user-mode runtime (ADR-0016): what a compiled RetroPane process
//! links to reach the kernel.
//!
//! - The system-call ABI: `SWI #0`, the number in `r7`, arguments in
//!   `r0`-`r3`, the result in `r0` (an error is `0xFFFFFFxx`).
//! - With the `runtime` feature, the process entry `_start`: the kernel
//!   starts a thread there with `r0 = 0` and `r1` = the thread's role, and
//!   enters a server there for each call with `r0` = the caller's slot
//!   (2-32) and `r1`-`r3` its arguments. The program supplies
//!   [`entry!`]'s function.
//! - [`Window`]: a device's registers the kernel mapped into this process
//!   (uncached, at its grant's fixed address), as a [`RegisterBus`] for
//!   the ordinary drivers.
//!
//! The kernel crates use the constants only; the entry and the window's
//! volatile accesses are this crate's only `unsafe` for user code.

#![no_std]

use rp_hal_api::RegisterBus;

pub mod app;
pub mod grants;
// The atomic operations LLVM calls on ARMv5 (no LDREX/STREX), for a
// program whose crates need them: TLS's program (`heap`, os-slim F6;
// rustls's `Arc`). The HAL's own file, shared, not copied: its "mask" is
// [`rt`]'s, below.
#[cfg(feature = "heap")]
#[path = "../../pxa27x/src/atomics.rs"]
pub mod atomics;

/// What the shared `atomics` masks with in a program: nothing. User mode
/// can't mask interrupts, and needs to: a program the shell calls is
/// entered by one thread, one call at a time (its holder, the shell's
/// `image::held`; TLS's by its one worker), so nothing else touches its
/// memory between an operation's read and its write.
#[cfg(all(feature = "heap", target_arch = "arm", target_os = "none"))]
mod rt {
    #[inline(always)]
    pub(crate) fn irq_save() -> u32 {
        0
    }
    #[inline(always)]
    pub(crate) fn irq_restore(_: u32) {}
}

/// Call a port (`r0` handle, `r1`-`r3` arguments): the server's answer.
pub const SYS_CALL: u32 = 1;
/// End the call this activation serves, answering `r0`.
pub const SYS_RETURN: u32 = 2;
/// Hand a handle on (`r0` handle, `r1` slot, `r2` rights).
pub const SYS_GRANT: u32 = 4;
/// End the calling process (`r0` exit code).
pub const SYS_EXIT: u32 = 5;
/// Wait for a granted interrupt (`r0`: the line's number in the board's
/// grant): re-arms the line, blocks until it fires, and returns the pin's
/// level (0 or 1). Only the process the line is granted to may wait.
pub const SYS_IRQ_WAIT: u32 = 7;
/// A test program's report (`r0`-`r3`); its thread then ends.
pub const SYS_REPORT: u32 = 8;
/// The word in `r0` a game's first thread starts with when the test kernel
/// (`boot/kernel`, Game Mode G7a) starts it: that kernel gives a game its
/// large region, clock, cache, DMA and profile calls but none of the OS's
/// grants for the port runner (the board page, `SYS_LOG`, the bulk chain,
/// the audio's ring: os-build.md O4c-5), so a game that checks those
/// (`ports/game-probe`) checks them only when started without it. The OS
/// starts a game's first thread with 0.
pub const START_TEST_KERNEL: u32 = 0x6737_A000;
/// Game Mode's game only (G7): a cache operation on its own memory (`r0`
/// the operation: 0 clean, 1 discard, 2 clean then discard, 3 drain the
/// write buffer; `r1` the address, `r2` the length, at most 64 KiB).
pub const SYS_CACHE: u32 = 9;
/// Game Mode's game only (G7): start DMA channel `r0` (one the game holds)
/// on the chain at `r1`, `r2` descriptors of [`DmaDesc`], in its own
/// addresses; the kernel checks and translates it and starts the channel.
/// The descriptors the channel runs (a descriptor splits where its pages
/// aren't physically contiguous), or an error code.
pub const SYS_DMA: u32 = 10;
/// Sleep `r0` ticks of the OS timer (3.25 MHz, at most one second): a
/// thread's timed wait (G7a-2: the screen pump a bare image ran from a
/// timer interrupt).
pub const SYS_SLEEP: u32 = 11;
/// [`SYS_SLEEP`]'s `r1`, for Game Mode's game: the sleep also ends at the
/// 2700G's interrupt line (R960: its TA or its render done), and `r0` comes
/// back 1 when that ended it.
pub const SLEEP_GPU_LINE: u32 = 1;
/// Game Mode's game only (G7a-2): `r0` 0 locks the I-cache lines of its
/// own code at `r1`, `r2` bytes (at most [`ICACHE_LOCK_MOST`] in all);
/// 1 unlocks them all. The kernel unlocks them on every way out.
pub const SYS_ICACHE: u32 = 12;
/// Game Mode's game only (G7a-2): start the game's second thread at `r0`
/// (an address in its own code, in its slot or its large region:
/// `extern "C" fn(u32) -> !`), `r1` passed in
/// its `r0`. It runs one step more urgent than the game's first thread (a
/// screen pump woken by [`SYS_SLEEP`] pre-empts the frame, as the bare
/// image's timer interrupt did); a game has at most [`GAME_THREADS`]. The
/// kernel ends every thread of the game on its way out. 0 or an error code.
pub const SYS_THREAD: u32 = 13;
/// Threads a game may have (its first included).
pub const GAME_THREADS: u32 = 2;
/// Game Mode's game only (G7a-2): run the clock profile `r0` ([`CLOCK_FULL`]
/// and the rest): never a register, never past 624 MHz or the clock the
/// session ran. The core clock in kHz after it, or an error code. The
/// kernel puts the session's clocks back on every way out.
pub const SYS_CLOCK: u32 = 14;
/// The session's clocks and CS3 timing, as the game found them.
pub const CLOCK_FULL: u32 = 0;
/// Dell's 624 MHz, CS3 at Windows Mobile's tier (the 2700G on a rung of
/// ADR-0035's ladder).
pub const CLOCK_GAME: u32 = 1;
/// 624 MHz with CS3's long tier: while the game moves its 2700G's clock.
pub const CLOCK_GPU_MOVING: u32 = 2;
/// 208 MHz: a menu or a pause.
pub const CLOCK_QUIET: u32 = 3;
/// Game Mode's game only (G7a-2): `r0` 1 maps its large region
/// write-allocate (the XScale's X bit: sections and 4 KiB pages, those
/// mapped and those to come), 0 write-back again. The region's megabytes,
/// or an error code.
pub const SYS_LARGE_CACHE: u32 = 15;
/// Game Mode's game only (G7a-2): the kernel's profiler of the game's PC.
/// `r0` [`PROFILE_TIMER`] starts it at `r3` Hz (10 to 10,000) into the
/// game's buffer at `r1`, `r2` bytes (in its large region, written only by
/// a drain); [`PROFILE_EVENT`] | event << 8 starts it every `r3` events
/// (at least 1,000) of a performance-monitor event; [`PROFILE_DRAIN`]
/// copies the samples taken since into the buffer; [`PROFILE_STOP`] drains
/// and stops. Drain and stop return the samples in the buffer so far.
/// Each sample is 8 bytes: the PC, then its caller.
pub const SYS_PROFILE: u32 = 16;
/// [`SYS_PROFILE`]: stop (after a last drain).
pub const PROFILE_STOP: u32 = 0;
/// [`SYS_PROFILE`]: start on the timer.
pub const PROFILE_TIMER: u32 = 1;
/// [`SYS_PROFILE`]: start on an event (`| event << 8`).
pub const PROFILE_EVENT: u32 = 2;
/// [`SYS_PROFILE`]: drain.
pub const PROFILE_DRAIN: u32 = 3;
/// Game Mode's game only (O4c): a line for the run log (`r0` the address,
/// `r1` the length, at most [`LOG_MOST`] bytes of the game's own memory).
/// The bare runner wrote its lines to the serial port and the loader's
/// log; under the kernel they go to the kernel's run log, which the PC and
/// the card log read.
pub const SYS_LOG: u32 = 17;
/// The most bytes one [`SYS_LOG`] call writes.
pub const LOG_MOST: u32 = 256;
/// Game Mode's game only (O4c): a frame's chain in the controller's own
/// form (`r0` the channel, `r1` the address of `r2` descriptors of four
/// words: `DDADR` (not read: the chain is the array, in order), source,
/// target, `DCMD`). Memory sides are the game's addresses; device sides
/// the device's physical address inside a granted DMA-side window, as the
/// hardware names it. Checked in one pass and copied into the kernel's
/// chain (`rp_kernel_gamemode::dma::translate_bulk`), then started.
pub const SYS_DMA_CHAIN: u32 = 18;
/// Game Mode's game only (O4c): a DMA channel's control (`r0`: the
/// operation in bits 0-7, the channel in 8-15; for [`DMA_RING_START`] the
/// request line in 16-23 and the FIFO's width in 24-31). [`DMA_ABORT`]
/// stops the channel; the ring operations run the audio's looping ring in
/// the kernel's chain ([`DMA_RING_START`]: `r1` the ring's address, `r2`
/// its length, `r3` the FIFO's physical address; the answer the piece's
/// bytes), move its end ([`DMA_RING_END_AT`]: `r1` the offset; the answer
/// `rp_hal_api::RingEnd` as a number), stop it, say whether it stopped,
/// and give the ring's physical base (to read the position from the
/// status page with no call).
pub const SYS_DMA_CTL: u32 = 19;
/// Game Mode's game only (M7b): the record the OS handed the game (a
/// headset's running stream, `rp_bt::handover`), a word at a time, so the
/// kernel never writes the game's memory: `r0` [`HANDED_READ`] with `r1`
/// the word's index answers it (or an error past the record's end, or
/// with none handed); [`HANDED_WRITE`] with `r1` the index and `r2` the
/// word sets it in the record handed back to the OS after the game;
/// [`HANDED_WORDS`] answers its length in words (0: none).
pub const SYS_HANDED: u32 = 20;
/// An app's request for something of its own (O5 P3,
/// docs/design/app-processes.md): `r0` which ([`app`]'s numbers), `r1`-`r3`
/// its words. The shell answers it, for the calling app alone; a game's is
/// refused.
pub const SYS_APP: u32 = 21;
/// Game Mode's program only (ADR-0043): pages of its own at [`PROGRAM_VA`],
/// where a Windows Mobile program sits, for a program that loads one.
/// `r0` [`PROGRAM_PAGES`]: `r2` bytes of zeroed pages there, once a run;
/// [`PROGRAM_CODE`] and [`PROGRAM_CONST`]: the pages `r1`, `r2` bytes among
/// them are from now on code, or constants; [`PROGRAM_BOTH`]: code that can
/// still be written, for a program whose file asks for it (ADR-0043 rule 4).
/// 0 or an error code.
pub const SYS_PROGRAM: u32 = 22;
/// [`SYS_PROGRAM`]: make the pages.
pub const PROGRAM_PAGES: u32 = 0;
/// [`SYS_PROGRAM`]: pages to run.
pub const PROGRAM_CODE: u32 = 1;
/// [`SYS_PROGRAM`]: pages to read.
pub const PROGRAM_CONST: u32 = 2;
/// [`SYS_PROGRAM`]: pages to run that the program writes too.
pub const PROGRAM_BOTH: u32 = 3;
/// Where a Windows Mobile program is linked and loaded
/// (`rp_kernel_mm::layout::PROCESS_IMAGE_BASE`; the kernel checks they
/// agree).
pub const PROGRAM_VA: u32 = 0x0001_0000;
/// [`SYS_HANDED`]: a word read.
pub const HANDED_READ: u32 = 0;
/// [`SYS_HANDED`]: a word written back.
pub const HANDED_WRITE: u32 = 1;
/// [`SYS_HANDED`]: the record's length in words.
pub const HANDED_WORDS: u32 = 2;
/// The longest record (bytes).
pub const HANDED_MOST: usize = 64;

/// [`SYS_DMA_CTL`]: stop the channel.
pub const DMA_ABORT: u32 = 0;
/// [`SYS_DMA_CTL`]: start the ring.
pub const DMA_RING_START: u32 = 1;
/// [`SYS_DMA_CTL`]: move the ring's end.
pub const DMA_RING_END_AT: u32 = 2;
/// [`SYS_DMA_CTL`]: stop the ring.
pub const DMA_RING_STOP: u32 = 3;
/// [`SYS_DMA_CTL`]: 1 if the ring stopped at its end, else 0.
pub const DMA_RING_STOPPED: u32 = 4;
/// [`SYS_DMA_CTL`]: the ring's physical base (the status page's `DSADR`
/// minus it is the position).
pub const DMA_RING_BASE: u32 = 5;

/// The board page (O4c): the CPLD's shadow table, which the bare image
/// keeps at a fixed place in low RAM; the kernel copies the OS's table
/// into this page of the game's (`rp_hal_x51v`'s `CPLD_TABLE_WORDS` words
/// at offset 0) at the start and back at the end, so the board's state the
/// game left is the OS's again. Its own page, after the device windows.
pub const BOARD_VA: usize = GRANT_VA + 13 * 4096;
/// The board page's word holding the large region's mapped length from
/// [`LARGE_SECTIONS`] (the kernel sizes it by the memory free at the
/// game's start, O4c-6), after the CPLD's table.
pub const BOARD_LARGE_WORD: usize = 16;
/// The board page's word the kernel sets nonzero to ask the game to end
/// (R570: Power held 3 s): the game's input says it as an event
/// (`RP_EV_SYS`, `RP_SYS_QUIT`), so a game closes what it writes (the
/// engine's demo, its settings) before the kernel's way back; one that
/// doesn't is ended after the grace. A word the game reads each poll at no
/// cost, where a system call would cost one a frame.
pub const BOARD_QUIT_WORD: usize = 17;

/// The top of a game's first thread's stack; thread `k`'s top is
/// `STACKS_TOP - k * STACK_SPAN` (the kernel maps them; the user build of
/// the HAL tells its threads apart by the stack they run on).
pub const STACKS_TOP: u32 = 0x0200_0000;
/// Each game thread's stack span.
pub const STACK_SPAN: u32 = 4 << 20;

/// The most code a game may keep locked in the I-cache: half of its 32 KiB
/// (a set keeps at most 28 of 32 lines locked; the rest stays for the
/// game's other code and the kernel's).
pub const ICACHE_LOCK_MOST: u32 = 16 * 1024;

/// A DMA descriptor as a game writes it for [`SYS_DMA`]: its own source
/// and target addresses (a device side: an address in its granted window)
/// and the PXA27x `DCMD` word (no interrupts, fly-by or compare).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct DmaDesc {
    /// The source.
    pub src: u32,
    /// The target.
    pub dst: u32,
    /// `DCMD`.
    pub cmd: u32,
}

/// The first error code: results at or above it are errors.
pub const ERR: u32 = 0xFFFF_FF00;

/// Whether a call's result is an error code.
#[must_use]
pub const fn is_err(v: u32) -> bool {
    v >= ERR
}

#[cfg(target_os = "none")]
mod arch {
    /// One system call. In a Thumb image (ADR-0015 option 3) an ARM
    /// function of its own: the call's number goes in r7, which Thumb code
    /// keeps as its frame pointer, so Thumb can't name it in `asm!`. Inlined
    /// as before in the ARM images, which pay nothing for it.
    #[cfg_attr(not(target_feature = "thumb-mode"), inline(always))]
    #[cfg_attr(
        target_feature = "thumb-mode",
        inline(never),
        instruction_set(arm::a32)
    )]
    pub fn syscall(n: u32, a0: u32, a1: u32, a2: u32, a3: u32) -> u32 {
        let r: u32;
        // SAFETY: `SWI` enters the kernel, which reads r0-r3 and r7 and
        // writes r0; it touches no other register or memory of ours.
        unsafe {
            core::arch::asm!(
                "swi #0",
                inlateout("r0") a0 => r,
                in("r1") a1,
                in("r2") a2,
                in("r3") a3,
                in("r7") n,
                options(nostack),
            );
        }
        r
    }
}

#[cfg(not(target_os = "none"))]
mod arch {
    /// Host builds (tests, lints) have no kernel.
    pub fn syscall(_: u32, _: u32, _: u32, _: u32, _: u32) -> u32 {
        super::ERR | 0xFF
    }
}

/// Calls the port behind `handle` with three arguments.
#[must_use]
pub fn call(handle: u32, a: u32, b: u32, c: u32) -> u32 {
    arch::syscall(SYS_CALL, handle, a, b, c)
}

/// [`SYS_PROGRAM`]: whether it was done.
#[must_use]
pub fn program(op: u32, va: u32, len: u32) -> bool {
    arch::syscall(SYS_PROGRAM, op, va, len, 0) == 0
}

/// Answers the call this activation serves; never comes back.
pub fn ret(v: u32) -> ! {
    arch::syscall(SYS_RETURN, v, 0, 0, 0);
    // Not in a call: nothing to return to.
    exit(ERR | 5)
}

/// Waits for the granted interrupt `line`; the pin's level after it fired,
/// or an error code.
#[must_use]
pub fn irq_wait(line: u32) -> u32 {
    arch::syscall(SYS_IRQ_WAIT, line, 0, 0, 0)
}

/// A test program's report; the thread ends.
pub fn report(a: u32, b: u32, c: u32, d: u32) -> ! {
    arch::syscall(SYS_REPORT, a, b, c, d);
    exit(ERR | 8)
}

/// A cache operation on this process's own memory ([`SYS_CACHE`]); 0 or an
/// error code.
#[must_use]
pub fn cache(op: u32, addr: u32, len: u32) -> u32 {
    arch::syscall(SYS_CACHE, op, addr, len, 0)
}

/// Starts DMA channel `channel` on `chain` ([`SYS_DMA`]): the descriptors
/// the channel runs, or an error code.
#[must_use]
pub fn dma(channel: u32, chain: &[DmaDesc]) -> u32 {
    arch::syscall(
        SYS_DMA,
        channel,
        chain.as_ptr() as usize as u32,
        chain.len() as u32,
        0,
    )
}

/// Hands a frame's chain of `count` four-word descriptors at `chain` to
/// channel `channel` ([`SYS_DMA_CHAIN`]); 0 or an error code.
#[must_use]
pub fn dma_chain(channel: u32, chain: *const u32, count: u32) -> u32 {
    arch::syscall(SYS_DMA_CHAIN, channel, chain as usize as u32, count, 0)
}

/// A channel's control ([`SYS_DMA_CTL`]).
#[must_use]
pub fn dma_ctl(op: u32, a: u32, b: u32, c: u32) -> u32 {
    arch::syscall(SYS_DMA_CTL, op, a, b, c)
}

/// The record the OS handed this game ([`SYS_HANDED`]) copied into
/// `out`: its length in bytes (0 with none). Words are read only below
/// the count, so every answer is data.
pub fn handed(out: &mut [u8; HANDED_MOST]) -> usize {
    let words = arch::syscall(SYS_HANDED, HANDED_WORDS, 0, 0, 0) as usize;
    if words > HANDED_MOST / 4 {
        return 0;
    }
    for (k, w) in out
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .take(words)
        .enumerate()
    {
        *w = arch::syscall(SYS_HANDED, HANDED_READ, k as u32, 0, 0).to_le_bytes();
    }
    4 * words
}

/// `bytes` (a whole number of words, at most the handed record's) written
/// into the record the OS reads after the game. False if refused.
pub fn hand_back(bytes: &[u8]) -> bool {
    if !bytes.len().is_multiple_of(4) {
        return false;
    }
    bytes.as_chunks::<4>().0.iter().enumerate().all(|(k, w)| {
        let v = u32::from_le_bytes(*w);
        arch::syscall(SYS_HANDED, HANDED_WRITE, k as u32, v, 0) == 0
    })
}

/// The game thread this code runs on (0 the first), from its stack.
#[must_use]
pub fn thread_index(sp: u32) -> u32 {
    STACKS_TOP.wrapping_sub(sp).wrapping_sub(1) / STACK_SPAN
}

/// Sleeps `ticks` of the OS timer ([`SYS_SLEEP`]); 0 or an error code.
#[must_use]
pub fn sleep(ticks: u32) -> u32 {
    arch::syscall(SYS_SLEEP, ticks, 0, 0, 0)
}

/// [`sleep`] that the 2700G's interrupt line also ends
/// ([`SLEEP_GPU_LINE`]): 1 if the line did, 0 if the time did, or an error
/// code.
#[must_use]
pub fn sleep_or_gpu(ticks: u32) -> u32 {
    arch::syscall(SYS_SLEEP, ticks, SLEEP_GPU_LINE, 0, 0)
}

/// Locks (`op` 0) this game's code at `addr`, `len` bytes, in the I-cache,
/// or unlocks it all (`op` 1) ([`SYS_ICACHE`]); 0 or an error code.
#[must_use]
pub fn icache(op: u32, addr: u32, len: u32) -> u32 {
    arch::syscall(SYS_ICACHE, op, addr, len, 0)
}

/// Starts this game's second thread at `entry` with `arg` ([`SYS_THREAD`]);
/// 0 or an error code.
#[must_use]
pub fn thread(entry: extern "C" fn(u32) -> !, arg: u32) -> u32 {
    arch::syscall(SYS_THREAD, entry as usize as u32, arg, 0, 0)
}

/// Runs clock profile `profile` ([`SYS_CLOCK`]): the core clock in kHz
/// after it, or an error code.
#[must_use]
pub fn clock(profile: u32) -> u32 {
    arch::syscall(SYS_CLOCK, profile, 0, 0, 0)
}

/// Maps the large region write-allocate (`on`) or write-back
/// ([`SYS_LARGE_CACHE`]): the region's megabytes, or an error code.
#[must_use]
pub fn large_cache(on: bool) -> u32 {
    arch::syscall(SYS_LARGE_CACHE, u32::from(on), 0, 0, 0)
}

/// The profiler ([`SYS_PROFILE`]): `op`, the buffer at `addr`, `len`
/// bytes, and the rate or period `arg`.
#[must_use]
pub fn profile(op: u32, addr: u32, len: u32, arg: u32) -> u32 {
    arch::syscall(SYS_PROFILE, op, addr, len, arg)
}

/// The XScale's media unit (iWMMXt) from user mode: `v` written to the
/// general control register `wCGR0` and read back. The kernel switches the
/// unit lazily (a thread's first media instruction traps once), so a
/// thread that uses it pays nothing until it does.
#[must_use]
pub fn media_roundtrip(v: u32) -> u32 {
    #[cfg(target_os = "none")]
    {
        let r: u32;
        // SAFETY: coprocessor 1's `wCGR0` (TMCR then TMRC), a register
        // of this thread's own media state; no memory is touched.
        unsafe {
            core::arch::asm!(
                "mcr p1, 0, {v}, c8, c0, 0",
                "mrc p1, 0, {r}, c8, c0, 0",
                v = in(reg) v,
                r = out(reg) r,
                options(nomem, nostack)
            );
        }
        r
    }
    #[cfg(not(target_os = "none"))]
    v
}

/// Writes `line` to the run log ([`SYS_LOG`]), in pieces of at most
/// [`LOG_MOST`] bytes.
pub fn log(line: &[u8]) {
    for piece in line.chunks(LOG_MOST as usize) {
        arch::syscall(SYS_LOG, piece.as_ptr() as u32, piece.len() as u32, 0, 0);
    }
}

/// One [`SYS_LOG`] call on the bytes at `addr` (the game's address),
/// `len` of them: 0 or an error code (the probe's refusals; [`log`] is
/// the writer's form).
pub fn log_at(addr: u32, len: u32) -> u32 {
    arch::syscall(SYS_LOG, addr, len, 0, 0)
}

/// Word `word` of the board page ([`BOARD_VA`]; [`BOARD_LARGE_WORD`] the
/// large region's mapped length) in a game granted the CPLD; a fault (the
/// game's end) in one that isn't.
///
/// # Panics
/// Past the page's 1024 words.
#[must_use]
pub fn board_word(word: usize) -> u32 {
    assert!(word < 1024, "outside the board page");
    // SAFETY: inside the board page the kernel maps read and write at
    // `BOARD_VA` (or an unmapped page, a fault the kernel turns into the
    // game's end); aligned; a plain RAM word, read volatile as another
    // writer (the kernel, before the game started) filled it.
    unsafe { ((BOARD_VA + 4 * word) as *const u32).read_volatile() }
}

/// Ends the process.
pub fn exit(code: u32) -> ! {
    arch::syscall(SYS_EXIT, code, 0, 0, 0);
    #[allow(clippy::empty_loop)]
    loop {}
}

/// Where the kernel maps granted device windows in a process (its own
/// addresses), one 4 KiB page per device in [`Device`] order.
pub const GRANT_VA: usize = 0x0060_0000;

/// The devices a board can grant a process (the kernel's grant table says
/// which process gets which).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Device {
    /// PXA27x PWM0 (the X51v's backlight).
    Pwm0 = 0,
    /// The OS timer's registers, read only (a game's clock: `OSCR0` at
    /// offset 0x10, 3.25 MHz).
    Ost = 1,
    /// The DMA controller's first page, read only (a game reads its
    /// channels' `DCSR`; it starts them through [`SYS_DMA`]).
    DmaStatus = 2,
    /// The GPIO controller.
    Gpio = 3,
    /// The keypad controller.
    Keypad = 4,
    /// The I2C page (the codec's control bus).
    I2c = 5,
    /// The I2S controller (the codec's samples).
    I2s = 6,
    /// SSP1 (the touch screen's controller).
    Ssp1 = 7,
    /// The card controller.
    Mmc = 8,
    /// The board's CPLD.
    Cpld = 9,
    /// The 2700G's 16 MiB of memory (sections, [`grants::VRAM_VA`]).
    Vram = 10,
    /// The megabyte holding the 2700G's registers (a section,
    /// [`grants::MBX_REGS_VA`]).
    MbxRegs = 11,
    /// The BTUART (the Bluetooth radio's line): its FIFO a DMA side, for
    /// a headset's stream the OS hands the game (M7b).
    BtUart = 12,
}

impl Device {
    /// Where its window is in a process it's granted to.
    #[must_use]
    pub const fn va(self) -> usize {
        GRANT_VA + self as usize * 4096
    }
}

/// A device's registers, mapped into this process by the kernel at the
/// fixed address of its grant. In a process the device isn't granted to,
/// the page is unmapped and an access faults: no other memory can be
/// reached through a window.
pub struct Window {
    base: usize,
}

impl Window {
    /// The window of `device`.
    #[must_use]
    pub const fn of(device: Device) -> Self {
        Self { base: device.va() }
    }

    fn at(&self, offset: usize) -> *mut u32 {
        assert!(
            offset.is_multiple_of(4) && offset < 4096,
            "outside the device window"
        );
        (self.base + offset) as *mut u32
    }
}

impl RegisterBus for Window {
    fn read32(&mut self, offset: usize) -> u32 {
        // SAFETY: inside the grant page (`at` checks), aligned; the page is
        // the device's registers (uncached) or unmapped (a fault, which the
        // kernel turns into a restart): never ordinary memory.
        unsafe { self.at(offset).read_volatile() }
    }
    fn write32(&mut self, offset: usize, value: u32) {
        // SAFETY: as above.
        unsafe { self.at(offset).write_volatile(value) }
    }
}

/// Where Game Mode's large region starts in the game's process (G4,
/// `rp_kernel_mm::layout::LARGE_BASE`; the kernel checks they agree).
pub const LARGE_BASE: u32 = 0x7800_0000;
/// The large region's first part: a game's image when it is linked there
/// (`rp_kernel_mm::layout::LARGE_IMAGE_SPAN`; the port runner is, so its
/// modules reach it with a plain branch).
pub const LARGE_IMAGE_SPAN: u32 = 2 << 20;
/// Where the kernel maps a game's sections (`layout::LARGE_SECTIONS`).
pub const LARGE_SECTIONS: u32 = LARGE_BASE + LARGE_IMAGE_SPAN;

/// The game's part of Game Mode's large region (G7): `len` bytes from
/// [`LARGE_SECTIONS`] the kernel mapped in 1 MiB sections, read and written a
/// word at a time by offset. A word outside the mapped part faults (the
/// kernel ends the game): nothing else can be reached through it.
pub struct Large {
    len: usize,
}

impl Large {
    /// The first `len` bytes of the region (what the kernel mapped).
    #[must_use]
    pub const fn new(len: usize) -> Self {
        Self { len }
    }

    /// The address of byte `offset` (for a DMA descriptor or a cache call).
    #[must_use]
    pub const fn addr(&self, offset: usize) -> u32 {
        LARGE_SECTIONS + offset as u32
    }

    fn at(&self, offset: usize) -> *mut u32 {
        assert!(
            offset.is_multiple_of(4) && offset < self.len,
            "outside the large region"
        );
        (LARGE_SECTIONS as usize + offset) as *mut u32
    }

    /// The word at `offset`.
    #[must_use]
    pub fn read(&self, offset: usize) -> u32 {
        // SAFETY: inside the mapped part (`at` checks), aligned; memory
        // only this process maps and no Rust value lives in (it is outside
        // the image), and a device may have written it: volatile.
        unsafe { self.at(offset).read_volatile() }
    }

    /// Writes the word at `offset`.
    pub fn write(&mut self, offset: usize, value: u32) {
        // SAFETY: as in `read`.
        unsafe { self.at(offset).write_volatile(value) }
    }
}

/// Names the program's entry: `fn(r0, r1, r2, r3) -> !` (see the crate
/// docs for what the kernel passes).
#[macro_export]
macro_rules! entry {
    ($f:path) => {
        #[unsafe(no_mangle)]
        extern "C" fn rp_user_entry(r0: u32, r1: u32, r2: u32, r3: u32) -> ! {
            $f(r0, r1, r2, r3)
        }
    };
}

#[cfg(all(target_os = "none", feature = "runtime"))]
core::arch::global_asm!(
    r#"
    .section .text._start, "ax"
    .arm
    .global _start
    @ The kernel gives us sp and r0-r3; everything else is zero.
_start:
    b       rp_user_entry
"#
);

/// A program fault: the kernel restarts a supervised host, or stops the
/// test. Never unwinds (panic = abort).
#[cfg(all(target_os = "none", feature = "runtime"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // The first page is never mapped in a process: a clean, attributable
    // fault (not address 0 itself, which the compiler may assume unused).
    // SAFETY: the read faults; the kernel never resumes it.
    unsafe { (0x10 as *const u32).read_volatile() };
    exit(ERR | 0xEE)
}
