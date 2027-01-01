//! Bare-metal runtime for RetroPane images on the PXA27x.
//!
//! Provides `_start`: the first code that runs when the SD launcher (or QEMU)
//! jumps into a RetroPane image in SDRAM. It puts the CPU in a known state,
//! sets up the stack, clears `.bss` and calls the image's `rp_main`.
//!
//! The image must define `rp_main` with the [`entry!`](crate:entry) macro and
//! link with a script that provides `__stack_top`, `__irq_stack_top`,
//! `__exc_stack_top`, `__bss_start` and `__bss_end` (see `boot/link.x`).
//!
//! It also provides the bring-up MMU ([`init_mmu`]: caches, write buffer,
//! high vectors), exception handling and a periodic tick with idle
//! ([`start_tick`], [`wait_tick`]), so images never busy-wait.

use core::ptr::NonNull;

use rp_hal_api::RegisterBus;

use crate::devmap::va;
use crate::{BTUART_BASE, FFUART_BASE, Mmio, UART_WINDOW};

/// The exception entries' frame-pointer work, in a frame-pointer build only
/// (`--cfg rp_frame_pointers`, ADR-0001; backtrace.rs): `start` clears r11
/// before `rp_main`, so the chain ends there; `keep <reg>` keeps the
/// faulting code's r11 for the crash path (`<reg>` a scratch register the
/// entry overwrites anyway); `fiq` the same from FIQ mode, whose r11 is its
/// own: the store with `^` takes the user bank's, which every other mode
/// shares. Every other build gets nothing: no instruction, no address moved.
#[cfg(rp_frame_pointers)]
macro_rules! fp_asm {
    (start) => {
        "    mov     r11, #0"
    };
    (keep $r:ident) => {
        concat!(
            "    ldr     ",
            stringify!($r),
            ", =rp_fault_fp\n",
            "    str     r11, [",
            stringify!($r),
            "]"
        )
    };
    (fiq) => {
        "    ldr     r8, =rp_fault_fp\n    stmia   r8, {{r11}}^\n    nop"
    };
}
#[cfg(not(rp_frame_pointers))]
macro_rules! fp_asm {
    ($($t:tt)*) => {
        ""
    };
}

core::arch::global_asm!(
    r#"
    .section .text.start, "ax"
    .global _start
    .type   _start, %function
    .arm
_start:
    @ SVC mode, IRQ and FIQ masked. Whatever Windows Mobile (or QEMU) left
    @ behind, we now own the CPU.
    msr     cpsr_c, #0xD3
    @ r2 as the starter left it, kept for `rt::handoff` (r6): HaRET (as a
    @ Linux boot) puts its ATAG list's address there, with the command line
    @ the owner chose by which script he started (R193). Nothing below uses
    @ r6 before it is stored.
    mov     r6, r2
    @ ...and r0 (r7): 0 from HaRET and QEMU, the start's token from the
    @ loader (C77), which an image checks before handing back to it.
    mov     r7, r0

    @ ...and the memory: stop what Windows Mobile left running that writes
    @ RAM by itself, before we use any of it. All 32 DMA channels (DCSRn:
    @ RUN off), and the USB device controller (its driver's transfers).
    @ On the real X51v, images hung at random early points only while the
    @ Axim was docked with USB active.
    @ The channels that were running are kept for `rt::handoff` (r4),
    @ read only with the DMA clock on (r5: CKEN as found; without it a
    @ channel can't run). The UDC is only stopped, not read: a read of a
    @ block that isn't there faults, and nothing catches a fault yet (the
    @ emulator has no UDC unless asked for one). The writes stay
    @ unconditional, as before.
    ldr     r0, =0x41300004
    ldr     r5, [r0]
    mov     r4, #0
    ldr     r0, =0x40000000
    mov     r1, #0
    mov     r2, #1
0:  tst     r5, #0x01000000
    beq     4f
    ldr     r3, [r0]
    tst     r3, #0x80000000
    orrne   r4, r4, r2
4:  str     r1, [r0], #4
    movs    r2, r2, lsl #1
    bne     0b
    ldr     r0, =0x40600000
    str     r1, [r0]

    @ Stacks: IRQ, abort (its own when the image sizes one: the kernel
    @ resolves page faults there), undefined, then SVC, where we stay.
    @ Interrupts stay masked throughout.
    msr     cpsr_c, #0xD2
    ldr     sp, =__irq_stack_top
    msr     cpsr_c, #0xD7
    ldr     sp, =__abt_stack_top
    msr     cpsr_c, #0xDB
    ldr     sp, =__exc_stack_top
    @ FIQ: the soft run limit only (terminal: back to the loader), so it
    @ can share the exception stack.
    msr     cpsr_c, #0xD1
    ldr     sp, =__exc_stack_top
    msr     cpsr_c, #0xD3
    ldr     sp, =__stack_top

    @ Zero .bss (word-aligned by the linker script).
    ldr     r0, =__bss_start
    ldr     r1, =__bss_end
    mov     r2, #0
1:  cmp     r0, r1
    strlo   r2, [r0], #4
    blo     1b
    ldr     r0, =rp_handoff_dma
    str     r4, [r0]
    ldr     r0, =rp_handoff_r2
    str     r6, [r0]
    ldr     r0, =rp_handoff_r0
    str     r7, [r0]

    @ Paint the SVC stack below us, so `stack_used` can find how deep it
    @ went (a silent overflow into .bss lost a glyph atlas, 2026-10-14).
    ldr     r0, =__stack_bottom
    ldr     r1, =0x5741434B
    sub     r3, sp, #16
3:  cmp     r0, r3
    strlo   r1, [r0], #4
    blo     3b
"#,
    fp_asm!(start),
    r#"
    bl      rp_main
2:  b       2b

    @ Exception vectors, copied to the high-vector page by init_mmu. Each slot
    @ loads its handler's absolute address from the word 32 bytes later.
    .global rp_vectors
    .balign 4
rp_vectors:
    ldr     pc, [pc, #24]
    ldr     pc, [pc, #24]
    ldr     pc, [pc, #24]
    ldr     pc, [pc, #24]
    ldr     pc, [pc, #24]
    ldr     pc, [pc, #24]
    ldr     pc, [pc, #24]
    ldr     pc, [pc, #24]
    .word   _start, rp_undef_entry, rp_swi_fault, rp_pabt_entry
    .word   rp_dabt_entry, rp_undef_entry, rp_irq_entry, rp_fiq_entry

    @ FIQ: only the soft run limit is routed here (`arm_run_limit`). It
    @ never returns: the program goes back to its starter. The interrupted
    @ code's mode and flags kept for the report first (quality audit C61:
    @ every run-limit report said spsr 0; r8-r12 are FIQ's own).
rp_fiq_entry:
    mrs     r9, spsr
    ldr     r8, =rp_fault_spsr
    str     r9, [r8]
    @ Where it was stuck: the interrupted instruction (lr_fiq - 4), the
    @ report's address (2026-11-14: a frozen run's report said 0).
    sub     r9, lr, #4
    ldr     r8, =rp_fault_pc
    str     r9, [r8]
"#,
    fp_asm!(fiq),
    r#"
    bl      rp_fiq

    @ IRQ: move straight to SVC mode and save a full frame on the
    @ interrupted context's SVC stack (a thread's kernel stack), so the
    @ kernel can switch threads before returning to user mode (ADR-0010).
    @ The IRQ stack only holds 3 scratch words. Frame (18 words): r0-r12,
    @ user sp, user lr, svc lr, pc, cpsr.
rp_irq_entry:
    sub     lr, lr, #4
    stmdb   sp, {{r0, lr}}              @ scratch: [sp-8] = r0, [sp-4] = pc
    mrs     lr, spsr
    str     lr, [sp, #-12]              @ scratch: [sp-12] = cpsr
    sub     r0, sp, #12
    msr     cpsr_c, #0x93               @ SVC, IRQ masked (FIQ open: run limit)
    sub     sp, sp, #72
    stmib   sp, {{r1-r12}}              @ r1-r12 at +4..+48
    ldmia   r0, {{r1, r2, r3}}          @ cpsr, r0, pc
    str     r2, [sp]
    str     lr, [sp, #60]               @ svc lr (live if the kernel was interrupted)
    str     r3, [sp, #64]
    str     r1, [sp, #68]
    add     r0, sp, #52
    stmia   r0, {{sp, lr}}^             @ user sp and lr
    nop
    mov     r0, sp
    @ R1002: the handler's code is called with sp 8-aligned, as the AAPCS
    @ asks at every call. An interrupt may land between two pushes with
    @ sp 4 mod 8, and the frame sits just below it; the pump's code then
    @ ran misaligned and its first strd to the stack faulted (K13's bench
    @ kit on the X51v: __udivmoddi4's remainder, then the mixer's tick).
    @ r4 keeps the frame's address across the call (callee-saved, and the
    @ frame restores it below); a thread switch inside returns with it.
    mov     r4, sp
    bic     sp, sp, #7
    bl      rp_irq_frame
    mov     sp, r4
    ldr     r0, [sp, #68]
    msr     spsr_cxsf, r0
    add     r0, sp, #52
    ldmia   r0, {{sp, lr}}^
    nop
    add     lr, sp, #60                 @ lr -> {{svc lr, pc}}
    ldmia   sp, {{r0-r12}}
    add     sp, sp, #72                 @ IRQs are masked: the frame can't be overwritten
    ldmia   lr, {{lr, pc}}^             @ svc lr, pc; CPSR = SPSR

    @ Faults: report kind and faulting address, then stop.
    @ Undefined instruction: report and stop. (Lazy iWMMXt switching patches
    @ its own entry into the vector page, iwmmxt.rs, and falls back here.)
    .global rp_undef_entry
    .type   rp_undef_entry, %function
rp_undef_entry:
    @ A probe's instruction registered in .rp_fixup (a coprocessor that
    @ may not exist, diag::coprocessor_survey) resumes at its fixup
    @ instead (ADR-0040 step 7g7); anything else is reported as before.
    stmfd   sp!, {{r0-r3, r12, lr}}
    sub     r0, lr, #4
    bl      rp_undef_fixup
    cmp     r0, #0
    strne   r0, [sp, #20]
    ldmfdne sp!, {{r0-r3, r12, pc}}^
    ldmfd   sp!, {{r0-r3, r12, lr}}
    @ Inside a guarded call (R694, `guarded`): its catcher decides.
    ldr     r1, =rp_guard
    ldr     r1, [r1]
    cmp     r1, #0
    bxne    r1
    .global rp_undef_report
    .type   rp_undef_report, %function
rp_undef_report:
"#,
    fp_asm!(keep r1),
    r#"
    mrs     r0, spsr
    ldr     r1, =rp_fault_spsr
    str     r0, [r1]
    mov     r0, #1
    sub     r1, lr, #4
    b       rp_fault
    @ SWI with no system-call handler: report and stop. user.rs patches the
    @ real entry (rp_swi_entry) into the vector page when a handler is set,
    @ so images without system calls don't link it.
rp_swi_fault:
"#,
    fp_asm!(keep r1),
    r#"
    mrs     r0, spsr                    @ the mode and flags for the report
    ldr     r1, =rp_fault_spsr          @ (quality audit C61)
    str     r0, [r1]
    mov     r0, #2
    sub     r1, lr, #4
    b       rp_fault
    @ Aborts: from user mode, the user-abort entry (user.rs, installed at
    @ run time through rp_user_abort_entry) takes over with r0 = kind and
    @ the six words just pushed: the fault is handled in the thread's own
    @ context (ADR-0010 rule 5). Otherwise ask rp_abort: it returns where
    @ to resume (the faulting instruction for a resolved page fault, a
    @ try_read / try_write fixup) or 0 to report the fault and stop.
rp_pabt_entry:
    sub     lr, lr, #4
    stmfd   sp!, {{r0-r3, r12, lr}}
    mov     r0, #3
    b       2f
rp_dabt_entry:
    sub     lr, lr, #8
    stmfd   sp!, {{r0-r3, r12, lr}}
    mov     r0, #4
2:  mrs     r1, spsr
    and     r1, r1, #0x1F
    cmp     r1, #0x10
    bne     1f
    ldr     r1, =rp_user_abort_entry
    ldr     r1, [r1]
    cmp     r1, #0
    bxne    r1
1:  str     r0, [sp, #-4]!              @ keep the kind across the call
    mov     r1, lr
    bl      rp_abort
    ldr     r12, [sp], #4
    cmp     r0, #0
    strne   r0, [sp, #20]
    ldmfdne sp!, {{r0-r3, r12, pc}}^
    @ Unresolved, inside a guarded call (R694, `guarded`): its catcher
    @ decides.
    ldr     r3, =rp_guard
    ldr     r3, [r3, #4]
    cmp     r3, #0
    bxne    r3
    .global rp_abort_report
    .type   rp_abort_report, %function
rp_abort_report:
    mrs     r2, spsr                    @ unresolved: the faulting mode and
    ldr     r3, =rp_fault_spsr          @ flags for the report (C44: only
    str     r2, [r3]                    @ the undefined entry kept them)
"#,
    fp_asm!(keep r3),
    r#"
    mov     r0, r12                     @ report and stop
    ldr     r1, [sp, #20]               @ the faulting pc
    b       rp_fault
    .ltorg
    "#
);

/// Where an abort taken in user mode goes (0: like any other abort). Set by
/// `user::set_user_fault_handler`, so images without user mode don't link
/// the user-abort entry.
#[unsafe(export_name = "rp_user_abort_entry")]
static mut USER_ABORT_ENTRY: u32 = 0;

/// Routes aborts from user mode to `entry` (see `USER_ABORT_ENTRY`).
pub(crate) fn set_user_abort_entry(entry: u32) {
    // SAFETY: a plain word read only by the abort entries; set during setup.
    unsafe { core::ptr::addr_of_mut!(USER_ABORT_ENTRY).write_volatile(entry) }
}

/// Defines the image's entry point. `$path` must be a `fn() -> !`. The
/// moment it starts is recorded for [`since_start`] (boot-time budgets).
#[macro_export]
macro_rules! entry {
    ($path:path) => {
        #[unsafe(export_name = "rp_main")]
        extern "C" fn __rp_main() -> ! {
            $crate::rt::mark_start();
            let f: fn() -> ! = $path;
            f()
        }
    };
}

/// The OS timer when the image's code started.
static mut START: u32 = 0;

/// Time since the image started, past the OS timer's wrap ([`uptime_ms`]).
static mut UPTIME: crate::elapsed::Elapsed = crate::elapsed::Elapsed::starting_at(0);

/// DMA channels found running at the image's first instruction (one bit
/// each), recorded by `_start` before it stopped them.
#[unsafe(export_name = "rp_handoff_dma")]
static mut HANDOFF_DMA: u32 = 0;

/// `r2` at the image's first instruction (a Linux-style starter's ATAG list
/// address; anything at all from other starters), recorded by `_start`.
#[unsafe(export_name = "rp_handoff_r2")]
static mut HANDOFF_R2: u32 = 0;

/// `r0` at the image's first instruction (the loader's start token, C77),
/// recorded by `_start`.
#[unsafe(export_name = "rp_handoff_r0")]
static mut HANDOFF_R0: u32 = 0;

/// What the previous owner of the CPU (Windows Mobile through HaRET, or a
/// RetroPane image through the loader) left running that writes memory by
/// itself. `_start` stops all of it before anything else; this says what
/// it found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handoff {
    /// DMA channels that were running (bit n = channel n).
    pub dma_running: u32,
    /// `r2` as the starter left it: HaRET's (and QEMU's) ATAG list address
    /// at a start after Windows Mobile; untrusted, checked before any use
    /// (`rp_hal_x51v::atags`).
    pub r2: u32,
    /// `r0` as the starter left it: 0 from HaRET and QEMU, the start's
    /// token from the loader ([`crate::handback::token`], quality audit C77).
    pub r0: u32,
}

/// What `_start` found running (see [`Handoff`]).
#[must_use]
pub fn handoff() -> Handoff {
    // SAFETY: plain words written once by `_start` before `rp_main`.
    unsafe {
        Handoff {
            dma_running: core::ptr::addr_of!(HANDOFF_DMA).read(),
            r2: core::ptr::addr_of!(HANDOFF_R2).read(),
            r0: core::ptr::addr_of!(HANDOFF_R0).read(),
        }
    }
}

/// How waiting for the hand-off's DMA to stop went ([`wait_handoff_dma`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaStopped {
    /// OS timer ticks spent waiting.
    pub waited: u32,
    /// Channels that still hadn't stopped when the wait gave up.
    pub stuck: u32,
}

/// DMA channel status registers (`DCSRn`, 4 bytes apart).
const DCSR0: usize = 0x4000_0000;
/// `DCSR.STOPINTR`: the channel is stopped (also set after reset).
const DCSR_STOPPED: u32 = 1 << 3;

/// Waits until every DMA channel `_start` found running reports stopped,
/// at most `timeout_us`. Clearing `RUN` doesn't stop a channel at once: it
/// finishes the transfer in flight first. This is the condition the first
/// reads of a shared bus device (the 2700G) wait for after the hand-off.
pub fn wait_handoff_dma(timeout_us: u32) -> DmaStopped {
    let running = handoff().dma_running;
    let limit = timeout_us.saturating_mul(OSCR_TICKS_PER_US_X4).div_ceil(4);
    let start = ticks();
    let mut wait = crate::elapsed::Wait::new(start, limit);
    let mut stuck = running;
    while stuck != 0 {
        let mut left = 0;
        for ch in 0..32 {
            if stuck & (1 << ch) != 0 {
                // SAFETY: DCSRn of a channel that was running, so the DMA
                // clock is on (`_start` read it with CKEN checked); reading
                // a status register has no side effects.
                let s = unsafe { (va(DCSR0 + ch * 4) as *const u32).read_volatile() };
                if s & DCSR_STOPPED == 0 {
                    left |= 1 << ch;
                }
            }
        }
        stuck = left;
        if stuck == 0 || wait.over(ticks()) {
            break;
        }
    }
    DmaStopped {
        waited: ticks().wrapping_sub(start),
        stuck,
    }
}

/// Records now as the image's start (called by [`entry!`]).
#[doc(hidden)]
pub fn mark_start() {
    // SAFETY: written once, before anything else runs.
    unsafe {
        let now = ticks();
        core::ptr::addr_of_mut!(START).write(now);
        core::ptr::addr_of_mut!(UPTIME).write(crate::elapsed::Elapsed::starting_at(now));
    }
}

/// Milliseconds since the image started, counting smoothly through the OS
/// timer's 22-minute wrap and wrapping only at 2^32 ms (49.7 days), so
/// `uptime_ms().wrapping_sub(then)` is right for any span under that. For
/// a long-running program's deadlines and windows: `ticks() / 3250` drops
/// back to 0 every 22 minutes instead. It must be called at least once per
/// 22 minutes (a main loop calls it every pass); not from interrupt handlers.
#[must_use]
#[inline(never)]
pub fn uptime_ms() -> u32 {
    // SAFETY: single-threaded main-line use only (documented); the value is
    // a plain struct updated in place.
    let ms = unsafe { (*core::ptr::addr_of_mut!(UPTIME)).ms_at(ticks()) };
    // Keeping the low 32 bits is the wrap described above.
    ms as u32
}

/// OS timer ticks (3.25 MHz) since the image's code started: boot time.
#[must_use]
pub fn since_start() -> u32 {
    // SAFETY: written once at entry; read-only after.
    ticks().wrapping_sub(unsafe { core::ptr::addr_of!(START).read() })
}

/// Single-use guard for the boot-time FFUART handle.
static mut FFUART_TAKEN: bool = false;
/// Single-use guard for the keypad controller.
static mut KEYPAD_TAKEN: bool = false;
/// Single-use guard for the BTUART.
static mut BTUART_TAKEN: bool = false;
/// Single-use guard for the GPIO controller.
static mut GPIO_TAKEN: bool = false;
/// Single-use guard for SSP1.
static mut SSP1_TAKEN: bool = false;
/// Single-use guard for the MMC controller.
static mut MMC_TAKEN: bool = false;
/// Single-use guard for PWM0.
static mut PWM0_TAKEN: bool = false;
/// Single-use guards for the DMA channels (one bit each).
static mut DMA_TAKEN: u32 = 0;

/// Hands out the FFUART register bank once.
///
/// Must be called before interrupts are enabled (it's not reentrant). The PXA27x
/// is single-core, and ARMv5 has no atomics, so a plain flag is sufficient here.
pub fn take_ffuart() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled, so
    // nothing can race this read-modify-write of the flag.
    let taken = unsafe { core::ptr::addr_of_mut!(FFUART_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // Windows Mobile may have left the FFUART's clock off (the X51v has no
    // serial port fitted), and an unclocked UART never reports TX space.
    enable_clock(CKEN_FFUART);
    let base = NonNull::new(va(FFUART_BASE) as *mut u32)?;
    // SAFETY: FFUART_BASE..+UART_WINDOW is the FFUART register window (PXA27x
    // memory map), identity-mapped with the MMU off, and the flag above
    // guarantees a single owner.
    Some(unsafe { Mmio::new(base, UART_WINDOW) })
}

/// The BTUART's bank given back (the radio powered down: R667's switch),
/// its clock off; [`take_btuart`] hands it out again. Taking the bank by
/// value is the proof no other owner holds it.
pub fn give_btuart(bus: Mmio) {
    drop(bus);
    disable_clock(CKEN_BTUART);
    // SAFETY: single core; the bank's only owner was given back above, and
    // no interrupt handler touches the flag.
    unsafe { core::ptr::addr_of_mut!(BTUART_TAKEN).write(false) };
}

/// No record is handed to a bare image (Game Mode's game only, M7b).
pub fn handed(_out: &mut [u8; 64]) -> usize {
    0
}

/// Nothing to hand back in a bare image.
pub fn hand_back(_bytes: &[u8]) -> bool {
    false
}

/// Hands out the BTUART register bank once, its clock on (the Bluetooth
/// radio's port; `rp-btstart`). The same rules as [`take_ffuart`].
#[must_use]
pub fn take_btuart() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled, so
    // nothing can race this read-modify-write of the flag.
    let taken = unsafe { core::ptr::addr_of_mut!(BTUART_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_BTUART);
    let base = NonNull::new(va(BTUART_BASE) as *mut u32)?;
    // SAFETY: BTUART_BASE..+UART_WINDOW is the BTUART register window (PXA27x
    // memory map), mapped as the other peripherals are, and the flag above
    // guarantees a single owner.
    Some(unsafe { Mmio::new(base, UART_WINDOW) })
}

/// An FFUART handle for fault and panic reporting only, usable even after
/// [`take_ffuart`] handed out the normal one. Output may interleave with the
/// owner's; that's acceptable when the system is stopping anyway.
#[must_use]
pub fn emergency_uart() -> Mmio {
    // (its clock may be among those nothing uses, R659)
    enable_clock(CKEN_FFUART);
    // SAFETY: the FFUART window is valid MMIO; this is only used on paths that
    // never return to the code holding the normal handle (faults, panics).
    unsafe {
        Mmio::new(
            NonNull::new_unchecked(va(FFUART_BASE) as *mut u32),
            UART_WINDOW,
        )
    }
}

/// Reads the CPU's Main ID register (CP15 c0).
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn cpu_id() -> u32 {
    let id: u32;
    // SAFETY: reading the ID register has no side effects and is allowed in
    // any privileged mode, which RetroPane always runs in at this point.
    unsafe {
        core::arch::asm!("mrc p15, 0, {0}, c0, c0, 0", out(reg) id, options(nomem, nostack));
    }
    id
}

/// OS timer counter 0 (OSCR0): free-running at 3.25 MHz after reset.
const OSCR0: usize = 0x40A0_0010;
/// OSCR0 ticks per 4 microseconds (3.25 MHz = 13 ticks / 4 µs).
const OSCR_TICKS_PER_US_X4: u32 = 13;

/// OS timer frequency.
pub const TICK_HZ: u32 = crate::elapsed::TICK_HZ;

pub use crate::elapsed::Elapsed;

impl Elapsed {
    /// Starts counting now. For any span that can exceed a few minutes:
    /// `ticks().wrapping_sub(t0)` wraps after 22 minutes (see [`crate::elapsed`]).
    #[must_use]
    pub fn start() -> Self {
        Self::starting_at(ticks())
    }

    /// Milliseconds since [`Elapsed::start`]; read at least once per 22 minutes.
    pub fn ms(&mut self) -> u64 {
        self.ms_at(ticks())
    }
}

/// The free-running OS timer (3.25 MHz), for timing and benchmarks.
#[inline]
#[must_use]
pub fn ticks() -> u32 {
    // SAFETY: OSCR0 is a counter register in the PXA27x OS timer block,
    // identity-mapped with the MMU off; reading it has no side effects.
    unsafe { (va(OSCR0) as *const u32).read_volatile() }
}

/// Busy-waits at least `us` microseconds using the OS timer; ends, roughly
/// timed, even with the timer standing still ([`crate::elapsed::Wait`]).
// One copy for every caller (ADR-0005 rule 8: size).
#[inline(never)]
#[optimize(size)]
pub fn delay_us(us: u32) {
    let ticks_for = us.saturating_mul(OSCR_TICKS_PER_US_X4).div_ceil(4);
    let mut wait = crate::elapsed::Wait::new(ticks(), ticks_for);
    while !wait.over(ticks()) {
        core::hint::spin_loop();
    }
}

/// Clock manager: clock enable register (CKEN).
const CKEN: usize = 0x4130_0004;
/// CKEN bit for the keypad controller.
pub const CKEN_KEYPAD: u32 = 19;
/// Keypad controller base.
const KEYPAD_BASE: usize = 0x4150_0000;

/// `CKEN` bit for the FFUART.
pub const CKEN_FFUART: u32 = 6;
/// `CKEN` bit for the BTUART (bluetooth.md: Dell's power-up sets it
/// first).
pub const CKEN_BTUART: u32 = 7;

/// The peripheral clock enables (`CKEN`), read only (for logs).
#[must_use]
pub fn clock_enables() -> u32 {
    // SAFETY: CKEN is the clock manager's clock enable register, identity-
    // mapped; a read has no side effect.
    unsafe { (va(CKEN) as *const u32).read_volatile() }
}

/// Disables a peripheral clock (`CKEN` bit `bit`): its unit idle.
pub fn disable_clock(bit: u32) {
    let cken = va(CKEN) as *mut u32;
    let was = irq_save();
    // SAFETY: as `enable_clock`.
    unsafe { cken.write_volatile(cken.read_volatile() & !(1 << bit)) }
    irq_restore(was);
}

/// `f` with unit `bit`'s clock on, off again after if it was: for a unit
/// borrowed now and then whose clock something else may have taken away. The
/// core stops dead at the first touch of a unit without its clock, with no
/// fault and no watchdog of ours (R1505: the USB host, borrowed to look
/// unplugged after the savings had turned it off).
pub fn with_clock<R>(bit: u32, f: impl FnOnce() -> R) -> R {
    let was = clock_enables() & 1 << bit != 0;
    if !was {
        enable_clock(bit);
        // (the write has landed before the unit is touched)
        let _ = clock_enables();
    }
    let r = f();
    if !was {
        disable_clock(bit);
    }
    r
}

/// Enables a peripheral clock (`CKEN` bit `bit`).
pub fn enable_clock(bit: u32) {
    let cken = va(CKEN) as *mut u32;
    let was = irq_save();
    // SAFETY: CKEN is the clock manager's clock enable register, identity-
    // mapped with the MMU off; single core with IRQs masked, so this
    // read-modify-write can't race.
    unsafe { cken.write_volatile(cken.read_volatile() | (1 << bit)) }
    irq_restore(was);
}

/// The oscillator configuration register (`OSCC`) as found: bit 1 the
/// 32.768 kHz oscillator on, bit 2 its output (GPIO10's clock, the
/// Bluetooth radio's slow clock) enabled. Read only.
#[must_use]
pub fn oscc() -> u32 {
    // SAFETY: OSCC (0x4130_0008) is the clock manager's oscillator
    // configuration register, mapped as CKEN is; a read has no effect.
    unsafe { (va(0x4130_0008) as *const u32).read_volatile() }
}

/// Sets `bits` in `OSCC` (the others kept): bit 1 turns the 32.768 kHz
/// oscillator on (it can't be turned off again until a reset), bit 2
/// enables its output on GPIO10 (Dell's Bluetooth power-up sets both,
/// bluetooth.md).
pub fn oscc_set(bits: u32) {
    let r = va(0x4130_0008) as *mut u32;
    // SAFETY: OSCC is the clock manager's oscillator configuration
    // register, mapped as CKEN is; only the oscillator's on and output
    // bits are meant here, the rest written back as read.
    unsafe { r.write_volatile(r.read_volatile() | (bits & 0b110)) }
}

/// The peripheral clock enables (`CKEN`) set to `value` whole: to put back
/// what [`clock_enables`] read, after a measurement turned some off
/// (`rp-glesfeat` test G12: Windows Mobile's set during a render).
pub fn set_clock_enables(value: u32) {
    // SAFETY: CKEN is the clock manager's clock enable register, identity-
    // mapped; the caller writes back a value read from it, or one with
    // clocks of peripherals it doesn't use cleared.
    unsafe { (va(CKEN) as *mut u32).write_volatile(value) }
}

/// The day clock's trim (`RTTR`), the reset's cause (`RCSR`) and, with the
/// keypad's clock on, the buttons' settling time (`KPKDI`), as found (R740).
/// Read only: nothing of ours writes any of them, so they are what ran
/// before our loader left. That is Windows Mobile or, after a reset with
/// none of it, Dell's start code alone: these can't say which.
#[must_use]
pub fn trims_found() -> (u32, u32, Option<u32>) {
    // SAFETY: registers mapped as `CKEN` is; a read of any has no side
    // effect, and the keypad's only answers with its clock on.
    let rd = |a: usize| unsafe { (va(a) as *const u32).read_volatile() };
    let keypad = clock_enables() & 1 << CKEN_KEYPAD != 0;
    (
        rd(0x4090_000C),
        rd(0x40F0_0030),
        keypad.then(|| rd(KEYPAD_BASE + 0x48)),
    )
}

/// Hands out the keypad controller once, with its clock enabled.
pub fn take_keypad() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(KEYPAD_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_KEYPAD);
    let base = NonNull::new(va(KEYPAD_BASE) as *mut u32)?;
    // SAFETY: the keypad controller's register window (PXA27x memory map,
    // 0x4C bytes used), identity-mapped; the flag guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x100) })
}

/// CKEN bit for SSP1.
pub const CKEN_SSP1: u32 = 23;

/// Hands out the GPIO controller once.
pub fn take_gpio() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(GPIO_TAKEN).replace(true) };
    if taken {
        return None;
    }
    let base = NonNull::new(va(0x40E0_0000) as *mut u32)?;
    // SAFETY: the GPIO controller's register window (PXA27x memory map, up to
    // 0x130 used), identity-mapped; the flag guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x200) })
}

/// The GPIO controller for a crash path only, once [`take_gpio`] has handed
/// it out (so its owner set the pins up): a crash's put-back that must
/// drive pins the owner drove (the core voltage's, before the clock is put
/// back), like [`emergency_uart`]. `None` if no one took it.
#[must_use]
pub fn emergency_gpio() -> Option<Mmio> {
    // SAFETY: a plain read of the flag; single core.
    if !unsafe { core::ptr::addr_of!(GPIO_TAKEN).read() } {
        return None;
    }
    let base = NonNull::new(va(0x40E0_0000) as *mut u32)?;
    // SAFETY: the same window as `take_gpio`'s. This second handle aliases
    // the owner's, acceptable only on paths that never return to the owner
    // (fault and panic handlers), as `emergency_uart`.
    Some(unsafe { Mmio::new(base, 0x200) })
}

/// The pins handed out by [`take_gpio_pin`] (bit `n` of word `n / 32`).
static mut GPIO_PINS_TAKEN: [u32; 4] = [0; 4];

/// The GPIO window for one pin of a thread other than the controller's
/// owner (R779 M4a: the pen's thread drives the touch controller's chip
/// select and reads its pen line while the loop owns the rest), each pin
/// once. Only for [`rp_drv_pxa_gpio`]-style single accesses of that pin's
/// bit: the set and clear registers (write-only, one bit each) and the
/// level register (read-only), never a read-modify-write, so it can't
/// race the (which never writes those registers for this pin). `None` if
/// the pin doesn't exist or was handed out.
pub fn take_gpio_pin(pin: u8) -> Option<Mmio> {
    if pin > 120 {
        return None;
    }
    let (w, bit) = (usize::from(pin / 32), 1u32 << (pin % 32));
    // SAFETY: single core; the shell's threads start after the pins are
    // taken (and the flag is only read and written here, on the loop).
    let taken = unsafe {
        let p = core::ptr::addr_of_mut!(GPIO_PINS_TAKEN);
        let was = (*p)[w] & bit != 0;
        (*p)[w] |= bit;
        was
    };
    if taken {
        return None;
    }
    let base = NonNull::new(va(0x40E0_0000) as *mut u32)?;
    // SAFETY: the GPIO window (as `take_gpio`'s), aliased on purpose: its
    // user touches only this pin's set, clear and level bits, each one
    // access, which no other owner read-modify-writes.
    Some(unsafe { Mmio::new(base, 0x200) })
}

/// Single-use guards for the I2C and I2S controllers.
static mut I2C_TAKEN: bool = false;
static mut I2S_TAKEN: bool = false;
/// CKEN bit for the I2C controller.
pub const CKEN_I2C: u32 = 14;
/// CKEN bit for the I2S controller.
pub const CKEN_I2S: u32 = 8;

/// Hands out the (standard) I2C controller once, with its clock enabled.
pub fn take_i2c() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(I2C_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_I2C);
    let base = NonNull::new(va(0x4030_1680) as *mut u32)?;
    // SAFETY: the I2C controller's registers (PXA27x memory map: IBMR at
    // 0x40301680, ISAR the last at +0x20), identity-mapped; the flag
    // guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x24) })
}

/// Hands out the I2S controller once, with its clock enabled.
pub fn take_i2s() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(I2S_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_I2S);
    let base = NonNull::new(va(0x4040_0000) as *mut u32)?;
    // SAFETY: the I2S controller's registers (PXA27x memory map, SADR the
    // last at +0x80), identity-mapped; the flag guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x84) })
}

/// Hands out SSP1 once, with its clock enabled.
pub fn take_ssp1() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(SSP1_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_SSP1);
    let base = NonNull::new(va(0x4100_0000) as *mut u32)?;
    // SAFETY: SSP1's register window (PXA27x memory map), identity-mapped;
    // the flag guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x40) })
}

/// CKEN bit for the MMC/SD controller.
pub const CKEN_MMC: u32 = 12;

/// Hands out the USB device controller once, with its clock enabled.
pub fn take_udc() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(UDC_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_UDC);
    let base = NonNull::new(va(0x4060_0000) as *mut u32)?;
    // SAFETY: the USB device controller's register window (PXA27x memory
    // map; registers up to 0x45C, docs/hw/udc.md), identity-mapped; the flag
    // guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x1000) })
}

/// Single-use guard for the USB device controller.
static mut UDC_TAKEN: bool = false;
/// CKEN bit for the USB device controller.
pub const CKEN_UDC: u32 = 11;

/// Hands out the USB host controller (OHCI, base `0x4C000000`) once, with
/// its clock enabled. On the X51v its port 2 shares the USB connector's
/// transceiver with the device controller (`UP2OCR.HXS`, docs/hw/udc.md).
pub fn take_uhc() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(UHC_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_UHC);
    let base = NonNull::new(va(0x4C00_0000) as *mut u32)?;
    // SAFETY: the USB host controller's register window (PXA27x memory map:
    // the OHCI registers, then UHCHR at 0x64 and the PXA27x additions up to
    // 0x6C), identity-mapped; the flag guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x100) })
}

/// Single-use guard for the USB host controller.
static mut UHC_TAKEN: bool = false;
/// CKEN bit for the USB host controller.
pub const CKEN_UHC: u32 = 10;

/// Run at every [`check_in`] ([`on_check_in`]).
static mut CHECK_IN_HOOK: Option<fn()> = None;

/// Sets what [`check_in`] runs each time: the card log's catch-up of
/// lines a busy card held back (`rp_hal_x51v::cardsink::catch_up`,
/// quality audit C59), which this layer can't name.
pub fn on_check_in(f: fn()) {
    // SAFETY: single core, main thread only (the card log's writer and
    // `check_in`'s callers).
    unsafe { core::ptr::addr_of_mut!(CHECK_IN_HOOK).write(Some(f)) };
}

/// Run once before the MMC/SD controller is handed out ([`on_mmc_take`]).
static mut MMC_TAKE_HOOK: Option<fn()> = None;

/// Sets what [`take_mmc`] runs before it hands the controller out: the
/// card log's wait for a sector the card is still programming
/// (`rp_hal_x51v::cardsink::settle`, quality audit C59), which this layer
/// can't name.
pub fn on_mmc_take(f: fn()) {
    // SAFETY: single core, main thread only (the card log's writer).
    unsafe { core::ptr::addr_of_mut!(MMC_TAKE_HOOK).write(Some(f)) };
}

/// Hands out the MMC/SD controller once, with its clock enabled, after
/// [`on_mmc_take`]'s wait.
pub fn take_mmc() -> Option<Mmio> {
    // SAFETY: a plain read of the flag; single core.
    if unsafe { core::ptr::addr_of!(MMC_TAKEN).read() } {
        return None;
    }
    // SAFETY: as in `on_mmc_take`.
    if let Some(f) = unsafe { core::ptr::addr_of_mut!(MMC_TAKE_HOOK).replace(None) } {
        f();
    }
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(MMC_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_MMC);
    let base = NonNull::new(va(0x4110_0000) as *mut u32)?;
    // SAFETY: the MMC controller's register window (PXA27x memory map, up to
    // 0x50 used), identity-mapped; the flag guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x100) })
}

/// The MMC/SD controller's registers for the card log
/// (`rp_hal_x51v::cardlog`), only while this program hasn't taken it
/// ([`take_mmc`]): a program that drives the card itself has it to itself
/// from then on, and the card log moves elsewhere. Not the handle: each
/// use is one sector write from the main thread, never interleaved with
/// the commands because there is no owner.
pub fn mmc_if_untaken() -> Option<Mmio> {
    // SAFETY: a plain read of the flag; single core.
    if unsafe { core::ptr::addr_of!(MMC_TAKEN).read() } {
        return None;
    }
    enable_clock(CKEN_MMC);
    let base = NonNull::new(va(0x4110_0000) as *mut u32)?;
    // SAFETY: as in `take_mmc`; the flag (checked above) says no handle
    // from `take_mmc` exists in this program.
    Some(unsafe { Mmio::new(base, 0x100) })
}

/// CKEN bit for the DMA controller.
pub const CKEN_DMA: u32 = 24;

/// Hands out DMA channel `ch` (one `crate::dma_map` lists) once
/// (`_start` stopped every channel), with the controller's clock enabled.
pub fn take_dma(ch: u32) -> Option<crate::dma::Dma> {
    if !crate::dma_map::listed(ch) {
        return None;
    }
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { &mut *core::ptr::addr_of_mut!(DMA_TAKEN) };
    if *taken & (1 << ch) != 0 {
        return None;
    }
    *taken |= 1 << ch;
    enable_clock(CKEN_DMA);
    Some(crate::dma::Dma::new(ch))
}

/// A second handle to DMA channel `ch`, whether or not it was taken: for
/// the OS's kernel lending a channel to Game Mode's game while the
/// channel's owner (the shell) is frozen (os-build.md O4c-5). The handle
/// shares the channel's descriptor slots (this image's zeroed RAM, never
/// the frozen RAM). `None` for a channel `crate::dma_map` doesn't list.
///
/// # Safety
/// The channel's owner must not use it for the handle's whole life: its
/// transfers stopped before the lend, and the handle halted and dropped
/// before the owner runs again.
pub unsafe fn lend_dma(ch: u32) -> Option<crate::dma::Dma> {
    if !crate::dma_map::listed(ch) {
        return None;
    }
    enable_clock(CKEN_DMA);
    Some(crate::dma::Dma::new(ch))
}

/// The MMC/SD controller's registers lent while their owner (the program
/// that [`take_mmc`]'d them) can't run: Game Mode's kernel writes the
/// frozen shell's swap file through them (os-build.md O4c-6c). Its clock
/// enabled.
///
/// # Safety
/// The user must not run, nor any card log write, until the handle is
/// dropped; the caller leaves the controller idle between commands.
pub unsafe fn lend_mmc() -> Option<Mmio> {
    enable_clock(CKEN_MMC);
    let base = NonNull::new(va(0x4110_0000) as *mut u32)?;
    // SAFETY: the MMC controller's register window, as `take_mmc`'s; the
    // caller's contract keeps the one owner away meanwhile.
    Some(unsafe { Mmio::new(base, 0x100) })
}

/// PWM0 for a crash path only, once [`take_pwm0`] has handed it out: a way
/// out that must light the screen its owner darkened, like
/// [`emergency_gpio`]. `None` if no one took it.
#[must_use]
pub fn emergency_pwm0() -> Option<Mmio> {
    // SAFETY: a plain read of the flag; single core.
    if !unsafe { core::ptr::addr_of!(PWM0_TAKEN).read() } {
        return None;
    }
    let base = NonNull::new(va(0x40B0_0000) as *mut u32)?;
    // SAFETY: the same window as `take_pwm0`'s, aliasing its owner's:
    // acceptable only on paths that never return to the owner.
    Some(unsafe { Mmio::new(base, 0x10) })
}

/// CKEN bit for PWM0 (and PWM2).
pub const CKEN_PWM0: u32 = 0;

/// Hands out PWM0 (the X51v's backlight) once, with its clock enabled.
pub fn take_pwm0() -> Option<Mmio> {
    // SAFETY: single core, IRQs masked by `_start` and not yet re-enabled.
    let taken = unsafe { core::ptr::addr_of_mut!(PWM0_TAKEN).replace(true) };
    if taken {
        return None;
    }
    enable_clock(CKEN_PWM0);
    let base = NonNull::new(va(0x40B0_0000) as *mut u32)?;
    // SAFETY: PWM0's three registers (PXA27x memory map, 0x10 bytes; PWM2
    // follows at +0x10 and is not handed out), identity-mapped; the flag
    // guarantees one owner.
    Some(unsafe { Mmio::new(base, 0x10) })
}

// --------------------------------------------------------------------------
// MMU, exceptions, tick and idle
// --------------------------------------------------------------------------

/// What went wrong, for the fault handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Undefined instruction (or an unexpected vector).
    Undefined,
    /// SWI with no handler yet.
    Swi,
    /// Prefetch abort.
    PrefetchAbort,
    /// Data abort.
    DataAbort,
    /// The program ran past the run limit its starter set (the soft
    /// watchdog, [`arm_run_limit`]) without checking in.
    RunLimit,
    /// A panic inside a guarded call ([`abandon_guarded`]).
    Panic,
    /// An FIQ that wasn't the run limit ([`fiq_left`]); called an undefined
    /// instruction until 2026-12-26, which sent the search the wrong way.
    StrayFiq,
}

impl Fault {
    /// A short fixed name (no `Debug` formatting needed).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Undefined => "Undefined",
            Self::Swi => "Swi",
            Self::PrefetchAbort => "PrefetchAbort",
            Self::DataAbort => "DataAbort",
            Self::RunLimit => "RunLimit",
            Self::Panic => "Panic",
            Self::StrayFiq => "StrayFiq",
        }
    }
}

static mut FAULT_HANDLER: Option<fn(Fault, u32) -> !> = None;
static mut TICK_PERIOD: u32 = 0;
static mut TICKS: u32 = 0;
/// OS timer match 1 is a one-shot alarm (tickless) rather than the tick.
static mut ALARM_MODE: bool = false;
/// The one alarm's two users (R779 M1b-2): a sleeping thread's own
/// deadline ([`sleep_until`]) and the scheduler's next one
/// ([`set_alarm`]). Match 1 is armed for the sooner still ahead, so a
/// thread that sleeps while another is due later (the shell's loop
/// beside its sound thread) can't push the other's wake back, nor the
/// scheduler's re-arming cut a sleep short of nothing. Channels 4-11 share
/// the run limit's FIQ and match 2 is the spare sampler's, so match 1 is
/// shared rather than another taken. `None`, or a time passed: no
/// deadline. Written with IRQs masked.
static mut SLEEP_AT: Option<u32> = None;
static mut SCHED_AT: Option<u32> = None;
/// What match 1 is armed for while its interrupt is enabled at the timer
/// and the controller (`None`: not armed, or not known), so a deadline it
/// already serves costs no register access
/// ([`crate::elapsed::alarm_serves`]). Every write of match 1 in this file
/// goes with one of this, IRQs masked. If the timer moved a missed match a
/// little later, this holds the earlier time, which then no longer counts
/// as ahead: the next deadline arms it again.
static mut ALARM_AT: Option<u32> = None;

/// Notes what match 1 is armed for ([`ALARM_AT`]).
#[inline]
fn alarm_is(at: Option<u32>) {
    // SAFETY: a plain word; every caller has IRQs masked (the handler, or
    // under `irq_save`), and one core.
    unsafe { core::ptr::addr_of_mut!(ALARM_AT).write(at) };
}

/// The sooner of `at` and `other` that is still ahead of `now` (`at` if
/// neither is: arming it reports that it has passed).
const fn sooner(at: u32, other: Option<u32>, now: u32) -> u32 {
    match other {
        Some(o) if (o.wrapping_sub(now) as i32) > 0 && (o.wrapping_sub(at) as i32) < 0 => o,
        _ => at,
    }
}
/// Run on every tick after the sample ([`set_tick_hook`]).
static mut TICK_HOOK: Option<fn()> = None;
/// Interrupt claims and signals (ADR-0007). Written by the IRQ handler and,
/// with IRQs masked, by main code.
static mut DISPATCH: crate::soc::Dispatch = crate::soc::Dispatch::new();
/// Whether the interrupt controller has been reset into a known state.
static mut INTC_READY: bool = false;

const INTC_BASE: usize = 0x40D0_0000;
const OST_BASE: usize = 0x40A0_0000;

pub(crate) fn intc() -> crate::soc::Intc<Mmio> {
    // SAFETY: the interrupt controller's register window; the HAL is its only
    // user (images reach it through start_tick / the IRQ path).
    crate::soc::Intc(unsafe { Mmio::new(NonNull::new_unchecked(va(INTC_BASE) as *mut u32), 0x100) })
}

/// The watchdog (OS timer match 3). Not single-owner: the loader feeds it
/// while it waits, and an image it started may feed it too; each feed is
/// two writes that only move the deadline forward.
#[must_use]
pub fn watchdog() -> crate::soc::Watchdog<Mmio> {
    // SAFETY: the OS timer's register window; the watchdog touches only
    // match 3 and OWER, which nothing else uses.
    crate::soc::Watchdog(unsafe {
        Mmio::new(NonNull::new_unchecked(va(OST_BASE) as *mut u32), 0x20)
    })
}

static mut SPARE_TIMER_TAKEN: bool = false;

/// Hands out OS timer match channel 2 once (its interrupt: `soc::irq::OST2`),
/// quiesced: whatever an earlier image left armed or pending is cleared, so
/// take it before claiming its interrupt line.
pub fn take_spare_timer() -> Option<crate::soc::SpareTimer<Mmio>> {
    // SAFETY: single core; IRQs masked by the caller's setup, as for the
    // other single-owner devices.
    let taken = unsafe { core::ptr::addr_of_mut!(SPARE_TIMER_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // SAFETY: the OS timer's register window. The spare timer touches only
    // channel 2's match, status and enable bits (read-modify-write of OIER
    // with IRQs masked by its owner's callers), the alarm only channel 1's.
    let mut t = crate::soc::SpareTimer(unsafe {
        Mmio::new(NonNull::new_unchecked(va(OST_BASE) as *mut u32), 0x20)
    });
    t.quiesce();
    Some(t)
}

static mut OST_CHANNELS_TAKEN: bool = false;

/// Hands out OS timer channels 5-11 once ([`crate::soc::OstChannels`]).
pub fn take_ost_channels() -> Option<crate::soc::OstChannels<Mmio>> {
    // SAFETY: single core; called during setup.
    let taken = unsafe { core::ptr::addr_of_mut!(OST_CHANNELS_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // SAFETY: the OS timer's register window. `OstChannels` touches only
    // channels 5-11's counters and match controls, which nothing else uses
    // (the run limit is channel 4, the alarm 1, the spare 2, the watchdog 3).
    Some(crate::soc::OstChannels(unsafe {
        Mmio::new(NonNull::new_unchecked(va(OST_BASE) as *mut u32), 0xE0)
    }))
}

/// Starts the XScale's cycle counter (CP14 `PMNC`: enable, reset `CCNT`, a
/// count every cycle, not every 64th). Privileged modes only.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn cycle_counter_start() {
    // SAFETY: writes the performance monitor's control register (PXA27x:
    // CP14 c0, c1); it only starts and resets the counters, which nothing
    // else in RetroPane uses yet. No interrupts are enabled (INTEN stays 0).
    unsafe {
        core::arch::asm!("mcr p14, 0, {v}, c0, c1, 0", v = in(reg) 0b101u32, options(nostack, nomem))
    }
    let was = irq_save();
    // SAFETY: IRQs masked, as for every use of the two words.
    unsafe {
        (*core::ptr::addr_of_mut!(QUICK)).forget();
        core::ptr::addr_of_mut!(QUICK_ON).write(true);
    }
    irq_restore(was);
}

/// The switch's time between two reads of the timer; IRQs masked.
static mut QUICK: crate::elapsed::Quick = crate::elapsed::Quick::new();
/// The cycle counter runs: [`switch_ticks`] may use it.
static mut QUICK_ON: bool = false;

/// The OS timer's time for a scheduling decision ([`crate::elapsed::Quick`]:
/// a little late at most, never early); with no cycle counter started, the
/// timer itself. Not for timing: that is [`ticks`].
#[must_use]
pub fn switch_ticks() -> u32 {
    let masked = Masked::now();
    let now = switch_ticks_masked(&masked);
    masked.done();
    now
}

/// [`switch_ticks`] for a caller that has masked IRQs already.
#[must_use]
#[inline]
pub fn switch_ticks_masked(_: &Masked) -> u32 {
    // SAFETY: IRQs masked: the handler, the only other user, can't run.
    let (on, q) = unsafe {
        (
            core::ptr::addr_of!(QUICK_ON).read(),
            &mut *core::ptr::addr_of_mut!(QUICK),
        )
    };
    match on.then(|| q.at(cycles())).flatten() {
        Some(t) => t,
        None => {
            let t = ticks();
            // (the counter after the timer: the wait between is left out,
            // so late, not early)
            q.took(t, cycles());
            t
        }
    }
}

/// Whether the way of an old program's thread switch is timed part by part
/// (`RP_SWITCH_LAPS`, a test build).
pub const LAPS: bool = option_env!("RP_SWITCH_LAPS").is_some();
/// The last mark, and each part's cycles and times.
static mut LAP: (u32, [[u32; 2]; 16]) = (0, [[0; 2]; 16]);

/// What the core waited for, counted over the same switches: each set of
/// events for [`LAP_SPAN`] of them in turn, by the core's own counters.
pub const LAP_EVENTS: [[crate::pmu::Event; 3]; 4] = {
    use crate::pmu::Event as E;
    [
        [E::Instruction, E::IcacheMiss, E::IcacheStall],
        [E::DataStall, E::Branch, E::BranchMiss],
        [E::DcacheAccess, E::DcacheMiss, E::BufferStallCycles],
        [E::ItlbMiss, E::DtlbMiss, E::DcacheWriteback],
    ]
};
/// Switches a set is counted for.
pub const LAP_SPAN: u32 = 4_000;
/// The switches so far, the running span and each set's sums (its cycles
/// last).
static mut LAP_COUNTS: (u32, Option<crate::pmu::Span>, [[u32; 4]; 4]) = (0, None, [[0; 4]; 4]);

/// One more switch: the next set's turn after every [`LAP_SPAN`], round and
/// round, each set's quickest round kept: the X51v's first count
/// (2026-12-31) had the program's start in two of its sets, 70 times a
/// switch's cycles. IRQs masked (the callers').
pub fn lap_count() {
    if LAPS {
        // SAFETY: IRQs masked, one core: nothing else has it now.
        let c = unsafe { &mut *core::ptr::addr_of_mut!(LAP_COUNTS) };
        if c.0.is_multiple_of(LAP_SPAN) {
            let k = (c.0 / LAP_SPAN) as usize % LAP_EVENTS.len();
            if let Some(s) = c.1.take() {
                let sums = &mut c.2[(k + LAP_EVENTS.len() - 1) % LAP_EVENTS.len()];
                let n = crate::pmu::read(s);
                if sums[3] == 0 || n.cycles < sums[3] {
                    *sums = [n.events[0], n.events[1], n.events[2], n.cycles];
                }
            }
            c.1 = Some(crate::pmu::start(LAP_EVENTS[k]));
        }
        c.0 = c.0.wrapping_add(1);
    }
}

/// Each set's sums over the [`LAP_SPAN`] switches of its quickest round.
#[must_use]
pub fn lap_counts() -> [[u32; 4]; 4] {
    let was = irq_save();
    // SAFETY: IRQs masked.
    let c = unsafe { core::ptr::addr_of!(LAP_COUNTS).read() }.2;
    irq_restore(was);
    c
}

/// The cycles since the last mark are part `k`'s. A long one (a sleep, an
/// interrupt's work) is left out. IRQs masked (the callers').
///
/// Rule 0: a sampling profiler says where the program counter was at each
/// tick, which a switch masks; one stopwatch handed on from part to part
/// leaves nothing between them uncounted.
#[inline(always)]
pub fn lap(k: usize) {
    if LAPS {
        let now = cycles();
        // SAFETY: IRQs masked, one core: nothing else has it now.
        let l = unsafe { &mut *core::ptr::addr_of_mut!(LAP) };
        let took = now.wrapping_sub(l.0);
        if took < 20_000
            && let Some(p) = l.1.get_mut(k)
        {
            p[0] = p[0].wrapping_add(took);
            p[1] += 1;
        }
        // (the marks' own work isn't in the next part)
        l.0 = cycles();
    }
}

/// Each part's cycles and times so far.
#[must_use]
pub fn laps() -> [[u32; 2]; 16] {
    let was = irq_save();
    // SAFETY: IRQs masked.
    let l = unsafe { core::ptr::addr_of!(LAP).read() }.1;
    irq_restore(was);
    l
}

/// The XScale's cycle counter (CP14 `CCNT`, c1, c1): core clock cycles
/// since [`cycle_counter_start`], wrapping. A few cycles to read, against
/// ~846 ns for an OS timer register.
#[inline]
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn cycles() -> u32 {
    let c: u32;
    // Not `nomem`: the compiler must not move memory accesses across it
    // (timed loops would time nothing).
    // SAFETY: a read of the cycle counter; no side effects.
    unsafe { core::arch::asm!("mrc p14, 0, {c}, c1, c1, 0", c = out(reg) c, options(nostack)) }
    c
}

/// The whole OS timer block (channels 0-11), for the run limit.
fn ost_block() -> Mmio {
    // SAFETY: the OS timer's register window, channels 0-11 (0xE0 bytes).
    // The run limit touches only channel 4's registers and bit 4 of the
    // shared status and enable registers (read-modify-write with IRQs
    // masked, or from the IRQ handler).
    unsafe { Mmio::new(NonNull::new_unchecked(va(OST_BASE) as *mut u32), 0xE0) }
}

/// Arms the *soft watchdog*: if the program started next doesn't check in
/// ([`keep_alive`]) within `ms` milliseconds, an interrupt makes it fault
/// with [`Fault::RunLimit`], and its fault handler takes it back to its
/// starter (the loader) with a crash report, instead of the hardware
/// watchdog resetting the device (which lands the X51v on Dell's factory
/// prompt). OS timer channel 4 keeps its settings across the hand-off, so
/// every image built on this runtime is covered without doing anything.
/// The hardware watchdog stays as the backstop, for a program that hangs
/// with interrupts off.
pub fn arm_run_limit(ms: u32) {
    use crate::soc::ost_reg::{OIER, OMCR4, OSCR4, OSMR4, OSSR};
    let was = irqs_enabled_now();
    irq_disable();
    let mut t = ost_block();
    let enabled = t.read32(OIER);
    t.write32(OIER, enabled & !(1 << 4));
    t.write32(OSSR, 1 << 4);
    t.write32(OMCR4, 2); // 1 ms ticks
    t.write32(OSMR4, ms.max(1));
    t.write32(OSCR4, 0);
    let enabled = t.read32(OIER);
    t.write32(OIER, enabled | 1 << 4);
    route_run_limit();
    if was {
        irq_enable();
    }
}

/// Turns the soft watchdog off (the program is back, or never started).
pub fn disarm_run_limit() {
    use crate::soc::ost_reg::{OIER, OMCR4, OSSR};
    let was = irqs_enabled_now();
    irq_disable();
    let mut t = ost_block();
    let enabled = t.read32(OIER);
    t.write32(OIER, enabled & !(1 << 4));
    t.write32(OMCR4, 0);
    t.write32(OSSR, 1 << 4);
    let mut i = intc();
    // (the generator's sampler shares the line: left to it while it runs)
    if !jitter_on() {
        i.disable(crate::soc::irq::OST_4_11);
        i.route_fiq(crate::soc::irq::OST_4_11, false);
    }
    if was {
        irq_enable();
    }
}

/// Routes the run limit's interrupt to FIQ and unmasks it. FIQ, not IRQ:
/// a program spinning with interrupts off (IRQ masked) is still stopped,
/// since RetroPane code never masks FIQ once its vectors are in place.
///
/// While the generator's sampler runs (2 s after a start, [`jitter_start`])
/// the line it shares is an IRQ and the limit is seen there: a program
/// stuck with IRQs masked in those seconds is the hardware watchdog's.
fn route_run_limit() {
    let mut i = intc();
    i.route_fiq(crate::soc::irq::OST_4_11, !jitter_on());
    i.enable(crate::soc::irq::OST_4_11);
}

/// The FIQ handler: the run limit expired (the only FIQ source). Faults
/// with [`Fault::RunLimit`]; the program's fault handler takes it back to
/// its starter.
#[unsafe(no_mangle)]
extern "C" fn rp_fiq() -> ! {
    let left = crate::soc::FiqLeft::read(&mut ost_block(), &mut intc().0);
    // SAFETY: as `clear_fiq_left`.
    unsafe { core::ptr::addr_of_mut!(FIQ_LEFT).write(left) };
    let expired = left.matched & 1 << 4 != 0;
    disarm_run_limit();
    // SAFETY: a plain word the FIQ entry wrote just before this call.
    let pc = unsafe { core::ptr::addr_of!(FAULT_PC).read_volatile() };
    report_fault(
        if expired {
            Fault::RunLimit
        } else {
            Fault::StrayFiq
        },
        pc,
    )
}

/// What a program adds to a run limit's crash report.
pub type LimitNote = fn(&mut dyn core::fmt::Write) -> core::fmt::Result;

static LIMIT_NOTE: Global<Option<LimitNote>> = Global::new(None);

/// Sets the program's own line in a run limit's crash report (the OS's:
/// [`alarm_note`]; a test image carries none, for its size).
pub fn set_limit_note(f: LimitNote) {
    LIMIT_NOTE.with(|x| *x = Some(f));
}

/// The line [`set_limit_note`] set, if any.
#[must_use]
pub fn limit_note() -> Option<LimitNote> {
    LIMIT_NOTE.with(|x| *x)
}

/// [`alarm_state`] as a line of the crash report.
///
/// # Errors
/// The writer's.
pub fn alarm_note(w: &mut dyn core::fmt::Write) -> core::fmt::Result {
    w.write_str("\nalarm: now, match, loop, threads, status, enable, mask:")?;
    for x in alarm_state() {
        write!(w, " {x:08x}")?;
    }
    Ok(())
}

/// The wake-up alarm as it stands, for a run limit's crash report (the
/// loop's wait never ended in `emu-today-bt`, 2026-12-15, and nothing said
/// which half of it was lost): the counter, match 1, the loop's deadline
/// and the threads' (0: none), the timer's status and enable bits, and the
/// interrupt controller's mask.
#[must_use]
pub fn alarm_state() -> [u32; 7] {
    use crate::soc::ost_reg::{OIER, OSCR0, OSMR1, OSSR};
    let mut t = ost_block();
    // SAFETY: plain words, read in the crash path with IRQs masked.
    let (sleep, sched) = unsafe {
        (
            core::ptr::addr_of!(SLEEP_AT).read(),
            core::ptr::addr_of!(SCHED_AT).read(),
        )
    };
    [
        t.read32(OSCR0),
        t.read32(OSMR1),
        sleep.unwrap_or(0),
        sched.unwrap_or(0),
        t.read32(OSSR),
        t.read32(OIER),
        intc().0.read32(crate::soc::intc_reg::ICMR),
    ]
}

/// Whether a soft run limit is armed.
#[must_use]
pub fn run_limit_armed() -> bool {
    ost_block().read32(crate::soc::ost_reg::OIER) & 1 << 4 != 0
}

/// The armed run limit's length in milliseconds, if one is armed.
#[must_use]
pub fn run_limit_ms() -> Option<u32> {
    run_limit_armed().then(|| ost_block().read32(crate::soc::ost_reg::OSMR4))
}

/// How far past the soft run limit the hardware watchdog is fed by
/// [`check_in`]: the soft limit must always fire first (it returns to the
/// loader with a report; the watchdog's reset lands the X51v on Dell's
/// factory prompt), so the watchdog is only the backstop for a program
/// hung with interrupts off. As the loader arms them at launch.
pub const WATCHDOG_MARGIN_MS: u32 = 30_000;

/// Built with `RP_OWNER_PRESENT`: a risky run watched.
pub const OWNER_PRESENT: bool = option_env!("RP_OWNER_PRESENT").is_some();

/// What such an image says first, on the screen and in its log. `cargo
/// xtask load` refuses an image that holds it unless told he is there.
pub const PRESENT_LINE: &str = if option_env!("RP_POWER_STANDBY_BUTTON").is_some() {
    "OWNER PRESENT: the safety reset is put off 20 min. The screen turns grey ON PURPOSE once, for a minute at most. Grey for 90 s: press reset."
} else if option_env!("RP_POWER_STANDBY_DRAW").is_some() {
    "OWNER PRESENT: the safety reset is put off 20 min. The screen is grey ON PURPOSE for about 80 minutes. Still grey after 100: press reset."
} else if option_env!("RP_POWER_STANDBY").is_some() {
    "OWNER PRESENT: the safety reset is put off 20 min. The screen goes DARK ON PURPOSE five times, never over 25 s. Dark for 40 s: press reset. Nothing before that."
} else {
    "OWNER PRESENT: the safety reset is put off 20 min. If the screen freezes or stays dark for 1 minute after it should have ended, press reset. Windows Mobile starts."
};

static mut PUT_OFF: bool = false;

fn put_off() -> bool {
    // SAFETY: one word, the image's main line its only writer.
    OWNER_PRESENT && unsafe { core::ptr::addr_of!(PUT_OFF).read() }
}

/// The watchdog put off 20 min, and kept there by every [`check_in`]: its
/// reset lands the X51v on Dell's factory-restore prompt, the reset button
/// in Windows Mobile (seen so far, not proven). The soft run limit stays as
/// it is. The line to say first, or `None`, nothing changed, in a build
/// without `RP_OWNER_PRESENT`. Called again after a sleep it does no harm.
#[must_use = "said on the screen and in the log before anything else"]
pub fn owner_present() -> Option<&'static str> {
    if !OWNER_PRESENT {
        return None;
    }
    // SAFETY: as in `put_off`.
    unsafe { core::ptr::addr_of_mut!(PUT_OFF).write(true) };
    let mut wd = watchdog();
    if wd.armed() {
        wd.feed(crate::soc::PRESENT_TICKS);
    }
    Some(PRESENT_LINE)
}

/// The watchdog back at its usual margin: the last thing before the loader
/// has the Axim again.
pub fn owner_present_over() {
    if put_off() {
        // SAFETY: as in `put_off`.
        unsafe { core::ptr::addr_of_mut!(PUT_OFF).write(false) };
        let mut wd = watchdog();
        if wd.armed() {
            wd.feed(WATCHDOG_MARGIN_MS * (TICK_HZ / 1000));
        }
    }
}

/// The longest a program under a starter's deadlines may go without
/// [`check_in`]: half the run limit (or of the watchdog's margin when no
/// run limit is armed). Programs that sleep cap their sleeps to it.
#[must_use]
pub fn check_in_every_ms() -> u32 {
    run_limit_ms().unwrap_or(WATCHDOG_MARGIN_MS) / 2
}

/// Checks in with both of the starter's deadlines: the soft run limit starts
/// again, and the hardware watchdog (if armed) is fed for the run limit
/// plus [`WATCHDOG_MARGIN_MS`], keeping the soft limit first. The one way
/// images check in (2026-10-13: images feeding the watchdog only as long as
/// the run limit let it win the race, and an idle image reset the device).
pub fn check_in() {
    // The stack's guard (C27): an overflow stops here with its name, before
    // what it overwrote below the stack is used.
    if !stack_guard_intact() {
        panic!("stack overflow: the guard words at the SVC stack's bottom were written");
    }
    // SAFETY: one word, written by the main loop's `loop_pass` only.
    if let Some(f) = unsafe { core::ptr::addr_of!(LOOP_HOOK).read() } {
        f();
    }
    // SAFETY: as in `on_check_in`.
    if let Some(f) = unsafe { core::ptr::addr_of!(CHECK_IN_HOOK).read() } {
        f();
    }
    keep_alive();
    let mut wd = watchdog();
    if wd.armed() {
        // the user is there: never pulled back while the run goes on
        if put_off() {
            wd.feed(crate::soc::PRESENT_TICKS);
            return;
        }
        let ms = run_limit_ms()
            .unwrap_or(0)
            .saturating_add(WATCHDOG_MARGIN_MS);
        wd.feed(ms.saturating_mul(TICK_HZ / 1000));
    }
}

/// The main loop's last pass (ticks) and how long it may go without one
/// (ticks; 0: not watched). The X51v's unattended run os-0037-paging-3
/// (2026-12-15) never came back: a loop stuck in a wait that checks in
/// keeps both deadlines fed, so nothing ended it and its log stayed on the
/// card until the reset.
static LOOP_WATCH: Global<(u32, u32)> = Global::new((0, 0));

/// [`loop_watch`] once a loop has armed it ([`loop_pass`]), for
/// [`check_in`] to run.
static mut LOOP_HOOK: Option<fn()> = None;

/// A main loop stuck in a wait that checks in: neither deadline fires
/// (each check-in starts them again), so the run is stopped here and
/// returns to the loader with its log (the crash report's return address
/// names the wait). Reached through [`LOOP_HOOK`], which only
/// [`loop_pass`] sets: an image that never arms it links none of this (a
/// `track_caller` version cost the small test images up to 1.5 KB, an
/// out-of-line one still 12 B past rp-reconnect's budget).
fn loop_watch() {
    let (t, limit) = LOOP_WATCH.with(|w| *w);
    if limit != 0 && ticks().wrapping_sub(t) > limit {
        LOOP_WATCH.with(|w| w.1 = 0);
        panic!("the main loop made no pass in 60 s: stuck in a wait that checks in");
    }
}

/// A main loop's pass: [`check_in`] stops the run (returning to the
/// loader with its place named) once `limit_ms` pass with no other.
pub fn loop_pass(limit_ms: u32) {
    LOOP_WATCH.with(|w| *w = (ticks(), limit_ms.saturating_mul(TICK_HZ / 1000)));
    // SAFETY: one word, the main loop its only writer.
    unsafe { core::ptr::addr_of_mut!(LOOP_HOOK).write(Some(loop_watch)) };
}

/// The loop's watch off until its next [`loop_pass`] (a game runs in its
/// place, checking in the while).
pub fn loop_watch_off() {
    LOOP_WATCH.with(|w| w.1 = 0);
}

/// Checks in with the soft watchdog: the run limit starts again from now
/// (nothing happens if none is armed). Long-running programs call it as
/// they make progress, as they feed the hardware watchdog.
pub fn keep_alive() {
    if run_limit_armed() {
        ost_block().write32(crate::soc::ost_reg::OSCR4, 0);
    }
}

fn ostimer() -> crate::soc::OsTimer<Mmio> {
    // SAFETY: the OS timer's register window; the HAL is its only writer.
    crate::soc::OsTimer(unsafe {
        Mmio::new(NonNull::new_unchecked(va(OST_BASE) as *mut u32), 0x20)
    })
}

/// Sets what runs on an unexpected exception (gets the kind and the faulting
/// instruction's address). Call before [`init_mmu`].
pub fn set_fault_handler(f: fn(Fault, u32) -> !) {
    // SAFETY: single core with IRQs masked during setup, so nothing reads the
    // handler while it's being written.
    unsafe { core::ptr::addr_of_mut!(FAULT_HANDLER).write(Some(f)) }
}

/// What an abort handler is told.
#[derive(Clone, Copy)]
pub struct Abort {
    /// Data abort (true) or prefetch abort (false).
    pub data: bool,
    /// Address of the faulting instruction.
    pub pc: u32,
    /// Data aborts: the Fault Status Register.
    pub fsr: u32,
    /// Data aborts: the faulting (modified virtual) address. Prefetch aborts:
    /// the instruction's address.
    pub addr: u32,
}

static mut ABORT_HANDLER: Option<fn(Abort) -> bool> = None;

/// Sets the abort handler: called (in abort mode, IRQs masked) for every
/// data and prefetch abort. Returning true means "resolved": the faulting
/// instruction runs again. False reports it as a fault (the fault handler).
/// The image must size an abort stack for it (`__abt_stack_size`, see
/// `boot/link.x`).
///
/// # Panics
/// It has none: an abort taken while the run limit reports would write over
/// that report's own stack.
pub fn set_abort_handler(f: fn(Abort) -> bool) {
    unsafe extern "C" {
        static __abt_stack_top: [u8; 0];
        static __exc_stack_top: [u8; 0];
    }
    // SAFETY: linker symbols; only their addresses are taken.
    let (abort, shared) = unsafe {
        (
            core::ptr::addr_of!(__abt_stack_top).addr(),
            core::ptr::addr_of!(__exc_stack_top).addr(),
        )
    };
    assert!(
        core::hint::black_box(abort) != core::hint::black_box(shared),
        "no abort stack"
    );
    // SAFETY: called during setup, before any abort it could race with.
    unsafe { core::ptr::addr_of_mut!(ABORT_HANDLER).write(Some(f)) }
}

#[unsafe(no_mangle)]
extern "C" fn rp_abort(kind: u32, pc: u32) -> u32 {
    let data = kind == 4;
    // SAFETY: written once during setup.
    if let Some(f) = unsafe { core::ptr::addr_of!(ABORT_HANDLER).read() } {
        let (fsr, addr) = if data {
            crate::cpu::fault_registers()
        } else {
            (0, pc)
        };
        if f(Abort {
            data,
            pc,
            fsr,
            addr,
        }) {
            return pc; // resolved: retry the instruction
        }
    }
    // Not resolvable: a try_read/try_write resumes at its fixup.
    fixup_for(pc).unwrap_or(0)
}

/// What `_start` paints the SVC stack with.
const STACK_PAINT: u32 = 0x5741_434B;

/// The words at the SVC stack's bottom that must still hold the paint: its
/// guard (quality audit C27, C90). A frame that reaches them has used all
/// but 32 bytes of the stack, and one more call writes `.bss` below it;
/// [`check_in`] and every image's return and crash report check them, so
/// an overflow is a named report, not a silent corruption or a hang.
pub const STACK_GUARD_WORDS: usize = 8;

/// Whether the stack's guard words ([`STACK_GUARD_WORDS`]) still hold the
/// paint `_start` laid.
#[must_use]
pub fn stack_guard_intact() -> bool {
    unsafe extern "C" {
        static __stack_bottom: [u32; 0];
    }
    // SAFETY: the linker script reserves the SVC stack from
    // `__stack_bottom` (boot/link.x), at least 16 KiB: its first words are
    // only read.
    unsafe {
        let bottom = core::ptr::addr_of!(__stack_bottom).cast::<u32>();
        (0..STACK_GUARD_WORDS).all(|i| bottom.add(i).read_volatile() == STACK_PAINT)
    }
}

/// The SVC stack: (bytes the deepest call reached, bytes it has), from the
/// paint `_start` laid down. Deepest = the lowest word no longer painted;
/// all of it used means it probably overflowed into `.bss` below.
#[must_use]
pub fn stack_used() -> (usize, usize) {
    unsafe extern "C" {
        static __stack_bottom: [u32; 0];
        static __stack_top: [u32; 0];
    }
    // SAFETY: the linker script reserves the SVC stack between these two
    // symbols (boot/link.x); words below the current frame are only read.
    unsafe {
        let bottom = core::ptr::addr_of!(__stack_bottom).cast::<u32>();
        let top = core::ptr::addr_of!(__stack_top).cast::<u32>();
        let size = top as usize - bottom as usize;
        let mut p = bottom;
        while p < top && p.read_volatile() == STACK_PAINT {
            p = p.add(1);
        }
        (top as usize - p as usize, size)
    }
}

/// The undefined-instruction entry's question: where a registered probe
/// instruction at `pc` resumes (0: none, report the fault).
#[unsafe(no_mangle)]
extern "C" fn rp_undef_fixup(pc: u32) -> u32 {
    fixup_for(pc).unwrap_or(0)
}

/// The fixup address registered for a faulting instruction at `pc`.
fn fixup_for(pc: u32) -> Option<u32> {
    unsafe extern "C" {
        static __rp_fixup_start: [u32; 0];
        static __rp_fixup_end: [u32; 0];
    }
    // SAFETY: the linker places every (fault pc, fixup pc) word pair from
    // `.rp_fixup` between these two symbols (boot/link.x); read-only data.
    unsafe {
        let mut p = core::ptr::addr_of!(__rp_fixup_start).cast::<u32>();
        let end = core::ptr::addr_of!(__rp_fixup_end).cast::<u32>();
        while p < end {
            if p.read() == pc {
                return Some(p.add(1).read());
            }
            p = p.add(2);
        }
    }
    None
}

/// Reads the word at `addr` (any address, user or kernel), returning `None`
/// instead of faulting if it can't be read: an unmapped page the VM can't
/// resolve, another process's domain, no permission. For the kernel touching
/// memory it can't trust (system-call pointers, protection tests).
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn try_read(addr: usize) -> Option<u32> {
    let (value, failed): (u32, u32);
    // SAFETY: a single load; if it aborts and the VM can't resolve it, the
    // abort path resumes at label 2 (registered in .rp_fixup), which only
    // sets the failure flag. No memory is written.
    unsafe {
        core::arch::asm!(
            "mov {f}, #0",
            "1: ldr {v}, [{a}]",
            "b 3f",
            "2: mov {f}, #1",
            "mov {v}, #0",
            "3:",
            ".pushsection .rp_fixup, \"a\"",
            ".word 1b, 2b",
            ".popsection",
            a = in(reg) addr,
            v = out(reg) value,
            f = out(reg) failed,
            options(nostack, readonly),
        );
    }
    (failed == 0).then_some(value)
}

/// Writes `value` to `addr`, returning false instead of faulting if it can't
/// be written (see [`try_read`]).
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn try_write(addr: usize, value: u32) -> bool {
    let failed: u32;
    // SAFETY: a single store to an address the caller chose to probe; if it
    // aborts and can't be resolved, the fixup at label 2 sets the flag.
    unsafe {
        core::arch::asm!(
            "mov {f}, #0",
            "1: str {v}, [{a}]",
            "b 3f",
            "2: mov {f}, #1",
            "3:",
            ".pushsection .rp_fixup, \"a\"",
            ".word 1b, 2b",
            ".popsection",
            a = in(reg) addr,
            v = in(reg) value,
            f = out(reg) failed,
            options(nostack),
        );
    }
    failed == 0
}

pub use crate::global::{Global, Lend, Slot};

/// The SPSR at the last fault, kept by its exception entry.
#[unsafe(export_name = "rp_fault_spsr")]
static mut FAULT_SPSR: u32 = 0;

/// The interrupted instruction when the run limit stopped a program, kept
/// by the FIQ entry or the IRQ path: where it was stuck, the report's
/// address (until 2026-11-14 a run-limit report said `at 0x00000000`).
#[unsafe(export_name = "rp_fault_pc")]
static mut FAULT_PC: u32 = 0;

/// The CPSR of the code that hit the last fault (mode bits, and bit 5 for
/// Thumb state): kept by every fault's entry (the aborts since C44, the run
/// limit's since C61).
#[must_use]
pub fn fault_spsr() -> u32 {
    // SAFETY: a plain word, written by the exception entry before the
    // handler that reads it runs.
    unsafe { core::ptr::addr_of!(FAULT_SPSR).read_volatile() }
}

/// The faulting code's r11 at the last fault, kept by the exception entry
/// (`fp_asm!`): where the crash path's backtrace starts. Frame-pointer
/// builds only (backtrace.rs).
#[cfg(rp_frame_pointers)]
#[unsafe(export_name = "rp_fault_fp")]
static mut FAULT_FP: u32 = 0;

/// The frame pointer where the last fault happened (0: none kept).
#[cfg(rp_frame_pointers)]
#[must_use]
pub fn fault_fp() -> u32 {
    // SAFETY: a plain word, written by the exception entry before the
    // handler that reads it runs.
    unsafe { core::ptr::addr_of!(FAULT_FP).read_volatile() }
}

/// The caller's own frame pointer (r11): its frame record, where a
/// backtrace from the caller starts. Always inlined, so it is the
/// caller's. Frame-pointer builds only (backtrace.rs).
#[cfg(rp_frame_pointers)]
#[inline(always)]
#[must_use]
pub fn frame_pointer() -> u32 {
    let fp: u32;
    // SAFETY: reads a register; nothing else changes.
    unsafe {
        core::arch::asm!("mov {}, r11", out(reg) fp, options(nomem, nostack, preserves_flags))
    };
    fp
}

/// The stack pointer: where a may-omit build's crash scans for its calls
/// (backtrace.rs, os-slim F4). Always inlined, so it is the caller's.
#[cfg(not(rp_frame_pointers))]
#[inline(always)]
#[must_use]
pub fn stack_pointer() -> u32 {
    let sp: u32;
    // SAFETY: reads a register; nothing else changes.
    unsafe {
        core::arch::asm!("mov {}, sp", out(reg) sp, options(nomem, nostack, preserves_flags))
    };
    sp
}

/// The faulted code's own stack, where a fault's `CALLS` line starts; 0 for a
/// fault in another mode than the image's.
///
/// The handler runs on the exception's own stack: a scan from there named
/// the handler and never who was in the crashed code (emu-today-motion,
/// 2026-12-31: a `memcmp` with no caller).
#[cfg(not(rp_frame_pointers))]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
#[must_use]
pub fn fault_stack() -> u32 {
    if fault_spsr() & 0x1F != 0x13 {
        return 0;
    }
    let sp: u32;
    // SAFETY: into supervisor mode with interrupts masked and back to the
    // mode it was, no memory touched between. Only that mode's sp is read,
    // and r0 and r1 are the same registers in both.
    unsafe {
        core::arch::asm!(
            "mrs r1, cpsr",
            "msr cpsr_c, #0xD3",
            "mov r0, sp",
            "msr cpsr_c, r1",
            out("r0") sp,
            out("r1") _,
            options(nomem, nostack, preserves_flags)
        );
    }
    sp
}

/// Reports an unrecoverable fault through the fault handler.
pub(crate) fn report_fault(kind: Fault, addr: u32) -> ! {
    // The numbers the exception entries pass to rp_fault.
    let code = match kind {
        Fault::Undefined => 1,
        Fault::Swi => 2,
        Fault::PrefetchAbort => 3,
        Fault::DataAbort => 4,
        Fault::RunLimit => 5,
        Fault::Panic => 6,
        Fault::StrayFiq => 7,
    };
    rp_fault(code, addr)
}

#[unsafe(no_mangle)]
extern "C" fn rp_fault(kind: u32, addr: u32) -> ! {
    let kind = match kind {
        2 => Fault::Swi,
        3 => Fault::PrefetchAbort,
        4 => Fault::DataAbort,
        5 => Fault::RunLimit,
        6 => Fault::Panic,
        7 => Fault::StrayFiq,
        _ => Fault::Undefined,
    };
    // SAFETY: written once during setup, before any exception can occur.
    if let Some(f) = unsafe { core::ptr::addr_of!(FAULT_HANDLER).read() } {
        f(kind, addr);
    }
    loop {
        core::hint::spin_loop();
    }
}

static mut PREEMPT_HOOK: Option<fn()> = None;
static mut SIGNAL_HOOK: Option<fn(u32)> = None;

/// Two lines whose interrupts are timed ([`time_line`]): each line's id
/// (one more than it; 0 none), whether it came since [`line_came`] was
/// last asked, and when (ticks). Written with IRQs masked.
static mut CAME: [(u32, bool, u32); 2] = [(0, false, 0); 2];

/// From now on, when `line`'s interrupt comes is kept in `slot` (0 or 1),
/// for the time from the hardware to what answers it (docs/drivers: the
/// pen's and the buttons'). One read of the timer an interrupt of that
/// line's; two compares any other's.
pub fn time_line(slot: usize, line: &IrqLine) {
    let id = line.id() + 1;
    let was = irq_save();
    // SAFETY: IRQs masked: the handler, the only other user, can't run.
    unsafe {
        if let Some(c) = (*core::ptr::addr_of_mut!(CAME)).get_mut(slot) {
            *c = (id, false, 0);
        }
    }
    irq_restore(was);
}

/// When `slot`'s line last interrupted, once each ([`time_line`]).
#[must_use]
pub fn line_came(slot: usize) -> Option<u32> {
    let was = irq_save();
    // SAFETY: as in `time_line`.
    let at = unsafe {
        (*core::ptr::addr_of_mut!(CAME))
            .get_mut(slot)
            .and_then(|c| core::mem::replace(&mut c.1, false).then_some(c.2))
    };
    irq_restore(was);
    at
}

/// The sampler ([`start_sampling`]): where its samples go, how many fit,
/// how many are in, and how many ticks found it full. Touched by main code
/// only with IRQs masked, by the tick's handler otherwise.
static mut SAMPLE_BUF: *mut u8 = core::ptr::null_mut();
static mut SAMPLE_CAP: u32 = 0;
static mut SAMPLE_N: u32 = 0;
static mut SAMPLE_FULL: u32 = 0;
/// The event sampler's period ([`start_event_sampling`]): a sample every
/// this many events counted by `PMN0`; 0 while the tick samples (or
/// nothing does).
static mut SAMPLE_EVERY: u32 = 0;
/// The event sampler's running totals ([`event_totals`]): core cycles, the
/// sampled event, then `PMN1`-`PMN3`'s events; and the cycle counter at the
/// last sample.
#[cfg(feature = "event-sampling")]
static mut EVENT_TOTALS: [u64; 5] = [0; 5];
#[cfg(feature = "event-sampling")]
static mut EVENT_CCNT: u32 = 0;
/// Bytes a sample takes: the interrupted instruction, then the return
/// address, each a little-endian word.
pub const SAMPLE_BYTES: usize = 8;

/// Samples where the program is, `hz` times a second, into `buf`, whose
/// every [`SAMPLE_BYTES`] become one sample: the interrupted instruction
/// and the interrupted mode's return address (for a leaf function, such as
/// a software-float helper, the place that called it). The tick runs on
/// the OS timer's channel 1 and IRQs are turned on; what code runs with
/// IRQs masked is sampled where it unmasks them. Answers where a program's
/// time goes on the X51v with no change to the program (R285).
pub fn start_sampling(buf: &'static mut [u8], hz: u32) {
    irq_disable();
    // SAFETY: IRQs are masked, so the tick's handler can't run; `buf` is
    // held here until `stop_sampling` gives it back.
    unsafe {
        core::ptr::addr_of_mut!(SAMPLE_CAP).write((buf.len() / SAMPLE_BYTES) as u32);
        core::ptr::addr_of_mut!(SAMPLE_N).write_volatile(0);
        core::ptr::addr_of_mut!(SAMPLE_FULL).write(0);
        core::ptr::addr_of_mut!(SAMPLE_BUF).write(buf.as_mut_ptr());
    }
    start_tick(hz);
}

/// The spare-timer sampler's period in OS timer ticks
/// ([`start_spare_sampling`]); 0 while it isn't running.
static mut SPARE_PERIOD: u32 = 0;

/// [`start_sampling`] on OS timer match 2, the spare channel, instead of
/// match 1: for a kernel, whose scheduler's tickless alarm is match 1 (the
/// tick would have replaced it). Each match takes a sample and sets the
/// next one `period` after it (not after the interrupt, so the rate holds).
/// IRQs are left as they were. `Err(buf)` (nothing started, the buffer
/// back: os-build.md O4b, a kernel's one sample page isn't lost to a
/// refusal) if the spare channel is taken ([`take_spare_timer`]) or a
/// sampler runs.
/// [`stop_sampling`] stops it and gives the channel and the buffer back;
/// [`drain_samples`] reads what it took meanwhile.
pub fn start_spare_sampling(buf: &'static mut [u8], hz: u32) -> Result<(), &'static mut [u8]> {
    let was = irq_save();
    // SAFETY: IRQs masked: the handler can't read these meanwhile; the
    // spare channel's flag is shared with `take_spare_timer` (single core).
    let ok = unsafe {
        let busy = !core::ptr::addr_of!(SAMPLE_BUF).read().is_null();
        if busy || core::ptr::addr_of_mut!(SPARE_TIMER_TAKEN).replace(true) {
            false
        } else {
            let period = TICK_HZ / hz.clamp(1, TICK_HZ);
            core::ptr::addr_of_mut!(SAMPLE_CAP).write((buf.len() / SAMPLE_BYTES) as u32);
            core::ptr::addr_of_mut!(SAMPLE_N).write_volatile(0);
            core::ptr::addr_of_mut!(SAMPLE_FULL).write(0);
            core::ptr::addr_of_mut!(SAMPLE_BUF).write(buf.as_mut_ptr());
            core::ptr::addr_of_mut!(SPARE_PERIOD).write(period);
            true
        }
    };
    if ok {
        ensure_intc();
        let mut t = spare();
        t.quiesce();
        let at = t.now().wrapping_add(TICK_HZ / hz.clamp(1, TICK_HZ));
        t.arm(at);
        intc().enable(crate::soc::irq::OST2);
    }
    irq_restore(was);
    if ok { Ok(()) } else { Err(buf) }
}

/// The spare channel's registers (match 2), for the sampler.
fn spare() -> crate::soc::SpareTimer<Mmio> {
    // SAFETY: the OS timer's register window; only channel 2's match,
    // status and enable bits are touched (OIER read-modify-written with
    // IRQs masked), and only while the sampler owns the channel.
    crate::soc::SpareTimer(unsafe {
        Mmio::new(NonNull::new_unchecked(va(OST_BASE) as *mut u32), 0x20)
    })
}

/// The spare-timer sampler's match: acknowledged, the next set `period`
/// after this one (or after now, if that has passed), and a sample.
fn spare_sample(frame: *const u32) {
    // SAFETY: the IRQ handler; written only with IRQs masked.
    let period = unsafe { core::ptr::addr_of!(SPARE_PERIOD).read() };
    let mut t = spare();
    let now = t.now();
    let was = t.0.read32(crate::soc::ost_reg::OSMR2);
    let mut at = was.wrapping_add(period);
    if at.wrapping_sub(now).wrapping_sub(1) >= period {
        at = now.wrapping_add(period);
    }
    t.arm(at);
    sample(frame);
}

/// Hands the samples taken since the start or the last drain to `f` (the
/// filled part of the buffer, [`SAMPLE_BYTES`] each), then starts the
/// buffer over, the sampler running on; IRQs masked meanwhile. Returns how
/// many samples found the buffer full since the last drain (lost), or
/// `None` if no sampler runs.
pub fn drain_samples(f: &mut dyn FnMut(&[u8])) -> Option<u32> {
    let was = irq_save();
    // SAFETY: IRQs masked: the handler can't write the buffer or the
    // counts meanwhile; `SAMPLE_BUF` is the `&'static mut [u8]` a start
    // was given, `SAMPLE_N` samples of it written.
    let full = unsafe {
        let buf = core::ptr::addr_of!(SAMPLE_BUF).read();
        if buf.is_null() {
            None
        } else {
            let n = core::ptr::addr_of!(SAMPLE_N).read_volatile() as usize;
            f(core::slice::from_raw_parts(buf, n * SAMPLE_BYTES));
            core::ptr::addr_of_mut!(SAMPLE_N).write_volatile(0);
            Some(core::ptr::addr_of_mut!(SAMPLE_FULL).replace(0))
        }
    };
    irq_restore(was);
    full
}

/// Samples where the program is every `every` events `event` (an XScale
/// event number, `pmu::Event`) into `buf`, as [`start_sampling`] does on
/// the tick: `PMN0` counts the event from `-every` up and its overflow
/// interrupt (the interrupt controller's source 12) takes the sample and
/// starts it again. With `event` 0x02 (cycles stalled on a load in flight)
/// the samples fall where the program waits on memory, not merely where it
/// runs; with 0x0B, where its data-cache misses are. Iterate, don't imitate
/// (rule 0, R324 run 88: the frames are bus-bound): a timer profile ranks
/// functions by time, which hides which of them wait on the bus; Linux's
/// `perf record -e` samples on a counter's overflow the same way, here
/// with no kernel or driver under it. The tick's own work (its hook) goes
/// on if started; it no longer samples. The monitor's other counters are
/// left to count (`PMN1`: data-cache misses, `PMN2`: instructions), and
/// the cycle counter is not reset.
#[cfg(feature = "event-sampling")]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn start_event_sampling(buf: &'static mut [u8], event: u8, every: u32) {
    irq_disable();
    let every = every.max(1_000);
    // SAFETY: IRQs are masked, so no handler runs; `buf` is held until
    // `stop_sampling` gives it back.
    unsafe {
        core::ptr::addr_of_mut!(SAMPLE_CAP).write((buf.len() / SAMPLE_BYTES) as u32);
        core::ptr::addr_of_mut!(SAMPLE_N).write_volatile(0);
        core::ptr::addr_of_mut!(SAMPLE_FULL).write(0);
        core::ptr::addr_of_mut!(SAMPLE_BUF).write(buf.as_mut_ptr());
        core::ptr::addr_of_mut!(SAMPLE_EVERY).write(every);
        core::ptr::addr_of_mut!(EVENT_TOTALS).write([0; 5]);
        core::ptr::addr_of_mut!(EVENT_CCNT).write(cycles());
    }
    // PMN1-PMN3 count the other bus waits for [`event_totals`]: cycles with
    // the write and fill buffers full, cycles the I-cache could not
    // deliver, and data-cache misses.
    let sel = u32::from(event) | 0x08 << 8 | 0x01 << 16 | 0x0B << 24;
    // SAFETY: the performance monitor's registers (CP14; XScale core:
    // EVTSEL c8, c1; PMNC c0, c1 with E on and nothing reset, the cycle
    // counter running as `cycle_counter_start` left it; PMN0 c0, c2; the
    // overflow flags c5, c1, written 1 to clear; INTEN c4, c1, bit 1
    // PMN0's). Only the sampler uses the event counters in a runner.
    unsafe {
        core::arch::asm!(
            "mcr p14, 0, {sel}, c8, c1, 0",
            "mcr p14, 0, {on}, c0, c1, 0",
            "mcr p14, 0, {start}, c0, c2, 0",
            "mcr p14, 0, {z}, c1, c2, 0",
            "mcr p14, 0, {z}, c2, c2, 0",
            "mcr p14, 0, {z}, c3, c2, 0",
            "mcr p14, 0, {all}, c5, c1, 0",
            "mcr p14, 0, {en}, c4, c1, 0",
            sel = in(reg) sel,
            on = in(reg) 1u32,
            start = in(reg) every.wrapping_neg(),
            all = in(reg) 0x1Fu32,
            z = in(reg) 0u32,
            en = in(reg) 0b10u32,
            options(nostack),
        );
    }
    ensure_intc();
    intc().enable(crate::soc::irq::PMU);
    irq_enable();
}

/// The event sampler's overflow: the flags cleared, `PMN0` started again
/// from `-every`, and a sample; IRQs masked (the IRQ handler).
#[cfg(feature = "event-sampling")]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn event_sample(frame: *const u32) {
    // SAFETY: only the IRQ handler and (IRQs masked) the start and stop
    // touch it.
    let every = unsafe { core::ptr::addr_of!(SAMPLE_EVERY).read() };
    let flags: u32;
    // SAFETY: the overflow flags read and cleared (CP14 c5, c1).
    unsafe {
        core::arch::asm!(
            "mrc p14, 0, {f}, c5, c1, 0",
            "mcr p14, 0, {f}, c5, c1, 0",
            f = out(reg) flags,
            options(nostack),
        );
    }
    if every != 0 && flags & 0b10 != 0 {
        // SAFETY: PMN0 written (CP14 c0, c2).
        unsafe {
            core::arch::asm!(
                "mcr p14, 0, {v}, c0, c2, 0",
                v = in(reg) every.wrapping_neg(),
                options(nostack)
            );
        }
        let (a, b, c): (u32, u32, u32);
        // SAFETY: PMN1-PMN3 read and zeroed (CP14 c1-c3, c2; PMN3 at c3, c2
        // as the XScale manual has it).
        unsafe {
            core::arch::asm!(
                "mrc p14, 0, {a}, c1, c2, 0",
                "mrc p14, 0, {b}, c2, c2, 0",
                "mrc p14, 0, {c}, c3, c2, 0",
                "mcr p14, 0, {z}, c1, c2, 0",
                "mcr p14, 0, {z}, c2, c2, 0",
                "mcr p14, 0, {z}, c3, c2, 0",
                a = out(reg) a,
                b = out(reg) b,
                c = out(reg) c,
                z = in(reg) 0u32,
                options(nostack),
            );
        }
        let now = cycles();
        // SAFETY: the IRQ handler is the only writer while sampling.
        unsafe {
            let t = &mut *core::ptr::addr_of_mut!(EVENT_TOTALS);
            let last = core::ptr::addr_of_mut!(EVENT_CCNT).replace(now);
            t[0] += u64::from(now.wrapping_sub(last));
            t[1] += u64::from(every);
            t[2] += u64::from(a);
            t[3] += u64::from(b);
            t[4] += u64::from(c);
        }
        sample(frame);
    }
}

/// The event sampler's totals so far, as of its last sample: core cycles,
/// the sampled event, cycles with the data cache's buffers full, cycles
/// the I-cache could not deliver, and data-cache misses. Zero when the
/// event sampler isn't running.
#[must_use]
#[cfg(feature = "event-sampling")]
pub fn event_totals() -> [u64; 5] {
    let was = irq_save();
    // SAFETY: IRQs masked: the handler can't write it meanwhile.
    let t = unsafe { core::ptr::addr_of!(EVENT_TOTALS).read() };
    irq_restore(was);
    t
}

/// R346's frames ([`sample_keep`]): keep one sample in this many of a
/// frame that was not slow (0: every sample, the sampler as it was), a
/// frame this long or longer (us) kept whole; where this frame's samples
/// start; the running count the one-in-N picks from.
static mut SAMPLE_KEEP: u32 = 0;
static mut SAMPLE_SLOW_US: u32 = 0;
static mut SAMPLE_MARK: u32 = 0;
static mut SAMPLE_PHASE: u32 = 0;

/// The mark before a slow frame's samples ([`sample_frame`]): its first
/// word (never an instruction's address); the second is the frame's
/// samples (low 16 bits) and its milliseconds (high 16).
pub const SAMPLE_SLOW_MARK: u32 = 0xFFFF_FFFF;

/// R346: a long run's samples kept by the frame (the fights: a 15-minute
/// free play at 1,000 a second fills the room at 65 s, and the tick that
/// samples also drives the screen's 1 ms pump, so the rate stays).
/// Iterate, don't imitate (rule 0): a profiler's usual answer is a lower
/// rate or a ring of the last seconds, which either blurs the hitches or
/// keeps only the end; ours keeps every sample of a frame that took
/// `slow_us` or longer (the hitches themselves, at full rate, behind a
/// [`SAMPLE_SLOW_MARK`]), and one in `every` of the others (the whole
/// run's picture), decided as each frame ends ([`sample_frame`]).
pub fn sample_keep(every: u32, slow_us: u32) {
    let was = irq_save();
    // SAFETY: IRQs masked: the tick's handler can't run meanwhile.
    unsafe {
        core::ptr::addr_of_mut!(SAMPLE_KEEP).write(every);
        core::ptr::addr_of_mut!(SAMPLE_SLOW_US).write(slow_us);
        core::ptr::addr_of_mut!(SAMPLE_MARK).write(core::ptr::addr_of!(SAMPLE_N).read_volatile());
        core::ptr::addr_of_mut!(SAMPLE_PHASE).write(0);
    }
    irq_restore(was);
}

/// R346: a frame ended, `us` after the last ([`sample_keep`]): its
/// samples kept whole behind a mark if it was slow (and `counted`: the
/// first frame's time is no frame's), else one in N of them. A few
/// words moved with IRQs masked; nothing when not sampling by frames.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn sample_frame(us: u32, counted: bool) {
    let was = irq_save();
    // SAFETY: IRQs masked: the tick's handler (the only other writer of
    // the samples and their count) can't run; every sample moved lies
    // inside the buffer's first `SAMPLE_N` samples, the mark written at
    // `SAMPLE_N` only when it is below `SAMPLE_CAP`.
    unsafe {
        let every = core::ptr::addr_of!(SAMPLE_KEEP).read();
        let buf = core::ptr::addr_of!(SAMPLE_BUF).read();
        if every == 0 || buf.is_null() {
            irq_restore(was);
            return;
        }
        let n = core::ptr::addr_of!(SAMPLE_N).read_volatile();
        let m = core::ptr::addr_of!(SAMPLE_MARK).read().min(n);
        let cap = core::ptr::addr_of!(SAMPLE_CAP).read();
        let slow = counted && us >= core::ptr::addr_of!(SAMPLE_SLOW_US).read();
        let end = if slow && n < cap && n > m {
            // the frame's samples up one, the mark before them
            core::ptr::copy(
                buf.add(m as usize * SAMPLE_BYTES),
                buf.add((m as usize + 1) * SAMPLE_BYTES),
                (n - m) as usize * SAMPLE_BYTES,
            );
            let at = buf.add(m as usize * SAMPLE_BYTES);
            let ms = (us / 1000).min(0xFFFF);
            at.cast::<[u8; 4]>()
                .write_unaligned(SAMPLE_SLOW_MARK.to_le_bytes());
            at.add(4)
                .cast::<[u8; 4]>()
                .write_unaligned(((n - m).min(0xFFFF) | ms << 16).to_le_bytes());
            n + 1
        } else {
            // (a slow frame with no room for its mark: one in N, as any)
            let mut phase = core::ptr::addr_of!(SAMPLE_PHASE).read();
            let mut w = m;
            for i in m..n {
                if phase % every == 0 {
                    if w != i {
                        core::ptr::copy(
                            buf.add(i as usize * SAMPLE_BYTES),
                            buf.add(w as usize * SAMPLE_BYTES),
                            SAMPLE_BYTES,
                        );
                    }
                    w += 1;
                }
                phase = phase.wrapping_add(1);
            }
            core::ptr::addr_of_mut!(SAMPLE_PHASE).write(phase);
            w
        };
        core::ptr::addr_of_mut!(SAMPLE_N).write_volatile(end);
        core::ptr::addr_of_mut!(SAMPLE_MARK).write(end);
    }
    irq_restore(was);
}

/// R346: the one-in-N and the slow frames' length [`sample_keep`] set.
#[must_use]
pub fn sample_kept() -> (u32, u32) {
    // SAFETY: plain reads of words written with IRQs masked.
    unsafe {
        (
            core::ptr::addr_of!(SAMPLE_KEEP).read(),
            core::ptr::addr_of!(SAMPLE_SLOW_US).read(),
        )
    }
}

/// Samples taken so far.
#[must_use]
pub fn samples_taken() -> u32 {
    // SAFETY: a plain read of a word the handler writes whole.
    unsafe { core::ptr::addr_of!(SAMPLE_N).read_volatile() }
}

/// Stops the sampler, its tick, and IRQs (as before it started): the
/// buffer back, the samples in it, and the ticks that found it full.
/// `None` when it was not running.
pub fn stop_sampling() -> Option<(&'static mut [u8], u32, u32)> {
    stop_sampler(true)
}

/// [`stop_sampling`] for a kernel: the spare-timer or event sampler
/// stopped, the tick (match 1, the scheduler's alarm) left alone, and IRQs
/// as they were.
pub fn stop_kernel_sampling() -> Option<(&'static mut [u8], u32, u32)> {
    let was = irq_save();
    let r = stop_sampler(false);
    irq_restore(was);
    r
}

#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn stop_sampler(tick: bool) -> Option<(&'static mut [u8], u32, u32)> {
    irq_disable();
    // SAFETY: IRQs masked: the spare sampler's period read and cleared,
    // its channel quiesced and given back.
    if unsafe { core::ptr::addr_of_mut!(SPARE_PERIOD).replace(0) } != 0 {
        intc().disable(crate::soc::irq::OST2);
        spare().quiesce();
        // SAFETY: as above.
        unsafe { core::ptr::addr_of_mut!(SPARE_TIMER_TAKEN).write(false) };
    } else if tick {
        stop_tick();
    }
    // SAFETY: IRQs masked: the event sampler's overflow interrupt off at
    // the counter (INTEN 0) and at the controller, its period cleared.
    #[cfg(feature = "event-sampling")]
    unsafe {
        if core::ptr::addr_of_mut!(SAMPLE_EVERY).replace(0) != 0 {
            core::arch::asm!("mcr p14, 0, {z}, c4, c1, 0", z = in(reg) 0u32, options(nostack));
            intc().disable(crate::soc::irq::PMU);
        }
    }
    // SAFETY: IRQs are masked and the tick stopped: nothing else touches
    // the sampler; the pointer and length are the `&'static mut [u8]`
    // `start_sampling` was given and kept.
    unsafe {
        let buf = core::ptr::addr_of_mut!(SAMPLE_BUF).replace(core::ptr::null_mut());
        if buf.is_null() {
            return None;
        }
        let cap = core::ptr::addr_of!(SAMPLE_CAP).read() as usize;
        Some((
            core::slice::from_raw_parts_mut(buf, cap * SAMPLE_BYTES),
            core::ptr::addr_of!(SAMPLE_N).read_volatile(),
            core::ptr::addr_of!(SAMPLE_FULL).read(),
        ))
    }
}

/// Where the sampler may read memory to name a sample's caller
/// ([`set_sample_window`]): `[lo, hi)`, empty by default.
static mut SAMPLE_LO: u32 = 0;
static mut SAMPLE_HI: u32 = 0;

/// Lets the sampler name the caller of a function that uses `lr` as a
/// data register (run 57, 2026-11-17: the engine's `memset` and
/// `__aeabi_memcpy4` fill and copy with `lr` among eight registers, so
/// ~3% of Half-Life's samples had a caller of 0): when the interrupted
/// `lr` is not a return address (a word in `[lo, hi)` whose word before is
/// a `bl` or `blx`), the first return address in the interrupted stack's
/// 16 top words is taken instead, the frame the function pushed on
/// entry. `[lo, hi)` must be mapped RAM holding the code and the stacks
/// (the runner: all of SDRAM). Iterate, don't imitate (rule 0): gprof
/// and perf unwind with frame pointers or DWARF tables the build does not
/// keep; the classic stack-scan heuristic (a word after a call) costs a
/// few reads and needs nothing from the program.
pub fn set_sample_window(lo: u32, hi: u32) {
    // SAFETY: set before sampling starts (the tick's handler reads them).
    unsafe {
        core::ptr::addr_of_mut!(SAMPLE_LO).write(lo);
        core::ptr::addr_of_mut!(SAMPLE_HI).write(hi);
    }
}

/// `a` a return address: inside the window, after a `bl`, `blx` (either
/// form) on a word boundary.
fn is_return(a: u32, lo: u32, hi: u32) -> bool {
    if a % 4 != 0 || a < lo.saturating_add(4) || a >= hi {
        return false;
    }
    // SAFETY: `a - 4` lies in the window, mapped RAM by the caller of
    // `set_sample_window`, word-aligned.
    let w = unsafe { ((a - 4) as *const u32).read_volatile() };
    (w & 0x0F00_0000 == 0x0B00_0000 && w >> 28 != 0xF)
        || w >> 25 == 0x7D
        || w & 0x0FFF_FFF0 == 0x012F_FF30
}

/// The caller to record for a sample: `lr`, or a return address found on
/// the stack at `sp` when `lr` is not one (see [`set_sample_window`]).
fn caller(lr: u32, sp: u32) -> u32 {
    // SAFETY: plain reads of words set before sampling started.
    let (lo, hi) = unsafe {
        (
            core::ptr::addr_of!(SAMPLE_LO).read(),
            core::ptr::addr_of!(SAMPLE_HI).read(),
        )
    };
    if lo >= hi || is_return(lr, lo, hi) || sp % 4 != 0 || sp < lo || sp >= hi - 64 {
        return lr;
    }
    for k in 0..16 {
        // SAFETY: `sp + 4k` is inside the window (checked above), aligned.
        let w = unsafe { ((sp + 4 * k) as *const u32).read_volatile() };
        if is_return(w, lo, hi) {
            return w;
        }
    }
    lr
}

/// One sample from the IRQ entry's `frame`, if the sampler runs.
fn sample(frame: *const u32) {
    // SAFETY: in the IRQ handler, IRQs masked: the only writer while the
    // sampler runs; `frame` is the 18-word frame (r0-r12, user sp, user
    // lr, svc lr, pc, cpsr); a sample is written inside the buffer's
    // `SAMPLE_CAP` samples.
    unsafe {
        let buf = core::ptr::addr_of!(SAMPLE_BUF).read();
        if buf.is_null() {
            return;
        }
        let n = core::ptr::addr_of!(SAMPLE_N).read_volatile();
        if n >= core::ptr::addr_of!(SAMPLE_CAP).read() {
            let full = core::ptr::addr_of_mut!(SAMPLE_FULL);
            full.write(full.read().wrapping_add(1));
            return;
        }
        let cpsr = frame.add(17).read();
        let pc = frame.add(16).read();
        // Supervisor mode's lr was saved apart; user and system mode's
        // is the user one.
        let lr = if cpsr & 0x1F == 0x13 {
            frame.add(15).read()
        } else {
            frame.add(14).read()
        };
        // The interrupted stack: user and system mode's is the saved user
        // sp; supervisor mode's is just above the frame (rp_irq_entry
        // pushed its 72 bytes there).
        let sp = if cpsr & 0x1F == 0x13 {
            (frame as u32).wrapping_add(72)
        } else {
            frame.add(13).read()
        };
        let lr = caller(lr, sp);
        let at = buf.add(n as usize * SAMPLE_BYTES);
        at.cast::<[u8; 4]>().write_unaligned(pc.to_le_bytes());
        at.add(4)
            .cast::<[u8; 4]>()
            .write_unaligned(lr.to_le_bytes());
        core::ptr::addr_of_mut!(SAMPLE_N).write_volatile(n + 1);
    }
}

/// Sets what runs when a claimed interrupt fires (after the first-level
/// handler masked and recorded it): the kernel's chance to wake the thread
/// waiting for it, e.g. by setting the event that thread waits on, so an
/// `IrqLine` is a waitable object (ADR-0010 rule 7). Gets the line's id
/// ([`IrqLine::id`]); runs in the IRQ handler, IRQs masked, and must not
/// switch threads (rescheduling happens on the way out: the preempt hook,
/// or the idle loop).
pub fn set_signal_hook(f: fn(u32)) {
    // SAFETY: set during setup, before the lines it serves are claimed.
    unsafe { core::ptr::addr_of_mut!(SIGNAL_HOOK).write(Some(f)) }
}

/// Sets what runs after an interrupt taken in user mode, before returning to
/// it: the kernel's chance to preempt the thread (quantum over, a more
/// urgent thread woken). Runs in SVC mode on the thread's kernel stack with
/// IRQs masked, and may switch threads. Interrupts taken in kernel mode don't
/// call it then (the kernel is non-preemptive, ADR-0010 rule 4): they leave
/// it owed, and it runs when that system call or user fault returns to user
/// mode, so a quantum that ends inside the kernel isn't lost.
/// With [`set_kernel_preemption`] on, an interrupt taken in kernel (SVC)
/// mode calls it too, unless a [`preempt_disable`] section is held (then
/// it runs when the section ends).
pub fn set_preempt_hook(f: fn()) {
    // SAFETY: set during setup, before interrupts from user mode can occur.
    unsafe { core::ptr::addr_of_mut!(PREEMPT_HOOK).write(Some(f)) }
}

/// The cycle counter when the last IRQ reached [`rp_irq_frame`] (0 until
/// [`cycle_counter_start`]): interrupt timing for the random number
/// generator's collector (ADR-0029 R1) and its measurement (`rp-noise`).
static mut IRQ_CYCLES: u32 = 0;

/// The cycle counter's value when the last IRQ was entered.
#[must_use]
pub fn last_irq_cycles() -> u32 {
    // SAFETY: a plain read of a word the IRQ path writes whole.
    unsafe { core::ptr::addr_of!(IRQ_CYCLES).read_volatile() }
}

/// Every IRQ's arrival (`CCNT`) stirred into eight words, one word an IRQ
/// in turn: ADR-0029's source A (two-crystal jitter by interrupt, measured
/// 0.0629 bit a sample on the X51v, docs/hw/entropy.md) gathered as the
/// device runs, for [`irq_pool`]'s readers to condense (SHA-256). A
/// rotate and an XOR a sample (Linux's `add_interrupt_randomness` keeps a
/// fast pool the same way); nothing is credited here (ADR-0029 R1: the
/// restart test is still to run).
static mut IRQ_POOL: [u32; 8] = [0; 8];
/// Samples stirred in so far (its low bits pick the word).
static mut IRQ_POOL_N: u32 = 0;

/// The interrupt-timing pool ([`IRQ_POOL`]) and how many samples it holds.
#[must_use]
pub fn irq_pool() -> ([u32; 8], u32) {
    let was = irqs_enabled_now();
    irq_disable();
    // SAFETY: IRQs masked: the IRQ path, the only writer, can't run.
    let out = unsafe {
        (
            core::ptr::addr_of!(IRQ_POOL).read(),
            core::ptr::addr_of!(IRQ_POOL_N).read(),
        )
    };
    if was {
        irq_enable();
    }
    out
}

/// ADR-0029's source A taken by the timer's interrupt ([`crate::jitter`]);
/// touched only with IRQs masked.
static mut JITTER: Option<crate::jitter::Jitter<'static>> = None;

/// Runs `f` on the sampler and its channel, IRQs masked.
fn with_jitter<T>(
    f: impl FnOnce(&mut Option<crate::jitter::Jitter<'static>>, &mut crate::soc::OstChannels<Mmio>) -> T,
) -> T {
    let was = irq_save();
    // SAFETY: IRQs masked, so the handler (its only other user) can't run;
    // `OstChannels` touches channel 5 alone here.
    let r = f(
        unsafe { &mut *core::ptr::addr_of_mut!(JITTER) },
        &mut crate::soc::OstChannels(ost_block()),
    );
    irq_restore(was);
    r
}

/// Whether the sampler has the timer's shared line.
fn jitter_on() -> bool {
    with_jitter(|j, _| j.as_ref().is_some_and(crate::jitter::Jitter::on))
}

/// The line back to the run limit's way: FIQ if one is armed, else off.
fn jitter_line_back() {
    if run_limit_armed() {
        route_run_limit();
    } else {
        intc().disable(crate::soc::irq::OST_4_11);
    }
}

/// The samples between two drains: 31 ms of the crystal, a late frame's
/// worth; more are lost, never waited for. (Only a program that samples
/// carries it: the linker leaves it out of the rest.)
static mut JITTER_RING: [u16; 1024] = [0; 1024];

/// Starts sampling the 32 kHz crystal's ticks by interrupt
/// (the caller holds [`take_ost_channels`]); false if its count can't be
/// met. The cycle counter must run ([`cycle_counter_start`]).
pub fn jitter_start() -> bool {
    ensure_intc();
    let was = irq_save();
    // The line off FIQ before the first match is armed: it may still be
    // the run limit's, and a match met there, IRQs masked or not, is an
    // FIQ nobody asked for: a crash (emu-radios, 2026-12-25).
    intc().route_fiq(crate::soc::irq::OST_4_11, false);
    let on = with_jitter(|j, ost| {
        // the sampler before, if any, gone first: the ring has one borrower
        *j = None;
        // SAFETY: borrowed only by the sampler in `JITTER`, just dropped.
        let ring = unsafe { &mut *core::ptr::addr_of_mut!(JITTER_RING) };
        j.insert(crate::jitter::Jitter::start(ring, ost)).on()
    });
    if on {
        intc().enable(crate::soc::irq::OST_4_11);
    } else {
        jitter_line_back();
    }
    irq_restore(was);
    on
}

/// The samples taken since the last call into `out`: how many, and whether
/// the sampler still runs.
pub fn jitter_drain(out: &mut [u16]) -> (usize, bool) {
    with_jitter(|j, _| j.as_mut().map_or((0, false), |j| (j.drain(out), j.on())))
}

/// The sampler stopped and its line given back: the ticks missed and the
/// samples lost to a full ring.
pub fn jitter_stop() -> (u32, u32) {
    let was = irq_save();
    let r = with_jitter(|j, ost| {
        j.take().map_or((0, 0), |mut j| {
            j.stop(ost);
            (j.missed, j.lost)
        })
    });
    jitter_line_back();
    irq_restore(was);
    r
}

#[unsafe(no_mangle)]
extern "C" fn rp_irq_frame(frame: *const u32) {
    // First, before any dispatch: the timestamp, stirred into the pool.
    let c = cycles();
    // SAFETY: IRQs are masked in the handler; the only writer.
    unsafe {
        core::ptr::addr_of_mut!(IRQ_CYCLES).write_volatile(c);
        (*core::ptr::addr_of_mut!(QUICK)).forget();
        let n = core::ptr::addr_of!(IRQ_POOL_N).read();
        let w = &mut (*core::ptr::addr_of_mut!(IRQ_POOL))[(n & 7) as usize];
        *w = w.rotate_left(7) ^ c;
        core::ptr::addr_of_mut!(IRQ_POOL_N).write(n.wrapping_add(1));
    }
    rp_irq(frame);
    // SAFETY: `frame` is the 18-word frame the IRQ entry built; word 17 is
    // the interrupted CPSR.
    let cpsr = unsafe { frame.add(17).read() };
    // SAFETY: written once during setup.
    if let Some(h) = unsafe { core::ptr::addr_of!(PREEMPT_HOOK).read() } {
        // SAFETY: both words are written only with IRQs masked (here, in
        // the handler, they're masked too).
        let kernel_cut = cpsr & 0x1F == 0x13
            && unsafe { core::ptr::addr_of!(KERNEL_PREEMPT).read() }
            && unsafe { core::ptr::addr_of!(PREEMPT_COUNT).read() } == 0;
        // (R779 M1b-2) why an interrupt in kernel mode did or didn't cut in
        // SAFETY: IRQs masked here; read with them masked.
        unsafe {
            let k = if cpsr & 0x1F != 0x13 {
                3
            } else if kernel_cut {
                0
            } else if !core::ptr::addr_of!(KERNEL_PREEMPT).read() {
                1
            } else {
                2
            };
            let c = &mut (*core::ptr::addr_of_mut!(CUT_COUNTS))[k];
            *c = c.wrapping_add(1);
        }
        if cpsr & 0x1F == 0x10 || kernel_cut {
            h();
            // An alarm that came while a thread in the kernel was handing
            // the CPU to this one is owed still, and this way back to the
            // program asks nobody else: a program that then made no call
            // left every other thread asleep for good (2026-12-29).
            preempt_if_pending();
        } else {
            // The kernel isn't preemptible: the hook runs on its way back
            // to user mode instead (a quantum that ends during a system
            // call must not be lost). SAFETY: IRQs are masked here, and the
            // flag is otherwise touched only with IRQs masked.
            unsafe { core::ptr::addr_of_mut!(RESCHED_PENDING).write(true) };
        }
    }
}

/// An interrupt arrived while the kernel ran: the preempt hook is owed on
/// the next return to user mode (`rp_user_return` in user.rs reads it).
#[unsafe(export_name = "rp_resched_pending")]
static mut RESCHED_PENDING: bool = false;

/// Kernel-mode preemption is on (R779 M1, docs/design/multitasking.md):
/// an interrupt taken in SVC mode runs the preempt hook too, so the shell's
/// threads, which run in kernel mode, cut into each other on an
/// interrupt's return (Linux's PREEMPT model). Off by default: ADR-0010
/// rule 4's non-preemptive kernel (Game Mode's system calls) is unchanged.
static mut KERNEL_PREEMPT: bool = false;

/// (R779 M1b-2) interrupts returning to kernel mode that cut in, that
/// didn't (preemption off; held off by `preempt_disable`), and those from
/// another mode.
static mut CUT_COUNTS: [u32; 4] = [0; 4];

/// [`CUT_COUNTS`] read (for a run log).
#[must_use]
pub fn cut_counts() -> [u32; 4] {
    let was = irq_save();
    // SAFETY: IRQs masked: the handler is the only other writer.
    let c = unsafe { core::ptr::addr_of!(CUT_COUNTS).read() };
    irq_restore(was);
    c
}
/// Sections held against kernel-mode preemption ([`preempt_disable`]),
/// nested. Global, not per thread: a thread never switches away while it
/// holds one (a voluntary switch inside one is a bug, as Linux's
/// "scheduling while atomic"), and preemption only happens at zero.
static mut PREEMPT_COUNT: u32 = 0;

/// Turns kernel-mode preemption on or off; the previous setting.
///
/// While it's on, every switch point (the scheduler's `reschedule`) must
/// run with IRQs masked, restoring its own thread's saved mask after the
/// switch: an interrupt between choosing the next thread and switching
/// stacks would otherwise save the CPU as the wrong thread.
pub fn set_kernel_preemption(on: bool) -> bool {
    let was = irqs_enabled_now();
    irq_disable();
    // SAFETY: IRQs masked: the IRQ path, the only other reader, can't run.
    let old = unsafe { core::ptr::addr_of_mut!(KERNEL_PREEMPT).replace(on) };
    if was {
        irq_enable();
    }
    old
}

/// Holds off kernel-mode preemption until the matching
/// [`preempt_enable`]: for a section that must not be cut (a device's
/// transfer in steps, a command stream) but may take interrupts. Never
/// block or switch threads inside one.
pub fn preempt_disable() {
    let was = irqs_enabled_now();
    irq_disable();
    // SAFETY: IRQs masked: the IRQ path, the only other reader, can't run.
    unsafe {
        let c = core::ptr::addr_of_mut!(PREEMPT_COUNT);
        c.write(c.read().saturating_add(1));
    }
    if was {
        irq_enable();
    }
}

/// Ends a [`preempt_disable`] section; at the outermost, a preemption an
/// interrupt asked for meanwhile is paid at once (the hook runs here).
pub fn preempt_enable() {
    let was = irqs_enabled_now();
    irq_disable();
    // SAFETY: IRQs masked: the IRQ path, the only other reader, can't run.
    let now = unsafe {
        let c = core::ptr::addr_of_mut!(PREEMPT_COUNT);
        let n = c.read().saturating_sub(1);
        c.write(n);
        n
    };
    if was {
        irq_enable();
    }
    // Only with kernel-mode preemption on: otherwise what's owed is the
    // return to user mode's (ADR-0010 rule 4), never paid mid-call.
    // SAFETY: a plain read of a word written whole with IRQs masked.
    if now == 0 && unsafe { core::ptr::addr_of!(KERNEL_PREEMPT).read_volatile() } {
        preempt_if_pending();
    }
}

/// How many [`preempt_disable`] sections are held (0: preemptible).
#[must_use]
pub fn preempt_count() -> u32 {
    // SAFETY: a plain read of a word written whole with IRQs masked.
    unsafe { core::ptr::addr_of!(PREEMPT_COUNT).read_volatile() }
}

/// On the way back to user mode (end of a system call or user fault), or
/// at the end of a [`preempt_disable`] section: runs the preempt hook if an
/// interrupt asked for it meanwhile.
#[unsafe(export_name = "rp_pay_preempt")]
pub(crate) extern "C" fn preempt_if_pending() {
    let was = irqs_enabled_now();
    irq_disable();
    // (again: while another thread ran, one more may have been asked for)
    // SAFETY: IRQs are masked, so the IRQ handler can't touch the flag now.
    while unsafe { core::ptr::addr_of_mut!(RESCHED_PENDING).replace(false) } {
        // SAFETY: written once during setup.
        if let Some(h) = unsafe { core::ptr::addr_of!(PREEMPT_HOOK).read() } {
            h();
        }
        irq_disable();
    }
    if was {
        irq_enable();
    }
}

/// `frame`: the IRQ entry's 18-word frame (`rp_irq_frame`).
fn rp_irq(frame: *const u32) {
    let pending = intc().pending();
    // The soft watchdog: the program ran past its limit. Disarm (one shot)
    // and fault, which its handler turns into a return to the loader, with
    // the interrupted code's mode and flags (quality audit C61) and, in a
    // frame-pointer build, its r11 for the backtrace (frame words 17, 11).
    if pending & (1 << crate::soc::irq::OST_4_11) != 0
        && ost_block().read32(crate::soc::ost_reg::OSSR) & 1 << 4 != 0
    {
        disarm_run_limit();
        // SAFETY: `frame` is the IRQ entry's frame; FAULT_SPSR and FAULT_FP
        // are plain words only the crash path reads, IRQs masked here.
        unsafe {
            core::ptr::addr_of_mut!(FAULT_SPSR).write_volatile(frame.add(17).read());
            #[cfg(rp_frame_pointers)]
            core::ptr::addr_of_mut!(FAULT_FP).write_volatile(frame.add(11).read());
        }
        // Where it was stuck: the frame's pc (word 16).
        // SAFETY: as above.
        report_fault(Fault::RunLimit, unsafe { frame.add(16).read() });
    }
    // The generator's sampler: its channel's match, on the same line.
    let mut sampled = 0;
    if pending & (1 << crate::soc::irq::OST_4_11) != 0 && jitter_on() {
        sampled = 1 << crate::soc::irq::OST_4_11;
        let c = last_irq_cycles();
        let still = with_jitter(|j, ost| {
            j.as_mut().is_some_and(|j| {
                j.tick(ost, c);
                j.on()
            })
        });
        if !still {
            jitter_line_back();
        }
    }
    if pending & (1 << crate::soc::irq::OST1) != 0 {
        // SAFETY: the IRQ handler is the only writer of TICKS (main code only
        // reads it), and TICK_PERIOD is set before the tick interrupt is enabled.
        unsafe {
            if core::ptr::addr_of!(ALARM_MODE).read() {
                // One-shot: acknowledged, then armed again for whichever
                // of the two deadlines is still ahead (R779 M1b-2: the
                // loop's sleep fired first and the scheduler's later one,
                // the sound thread's wake, was never armed while the loop
                // was busy: the emulator's 2 s hold lapped the ring with
                // the thread asleep), else disarmed.
                let now = ticks();
                let ahead = |x: Option<u32>| x.filter(|t| (t.wrapping_sub(now) as i32) > 0);
                let next = match (
                    ahead(core::ptr::addr_of!(SLEEP_AT).read()),
                    ahead(core::ptr::addr_of!(SCHED_AT).read()),
                ) {
                    (Some(a), b) => Some(sooner(a, b, now)),
                    (None, b) => b,
                };
                match next {
                    Some(t) => ostimer().alarm_surely(t),
                    None => ostimer().stop(),
                }
                alarm_is(next);
            } else {
                alarm_is(None);
                ostimer().rearm(core::ptr::addr_of!(TICK_PERIOD).read());
            }
            let t = core::ptr::addr_of_mut!(TICKS);
            t.write_volatile(t.read_volatile().wrapping_add(1));
        }
        // (nor for the spare timer's sampler: a kernel's alarm is this match,
        // and its 300 a second were told as looks at even times, 2026-12-31)
        // SAFETY: words only written with IRQs masked.
        if unsafe {
            core::ptr::addr_of!(SAMPLE_EVERY).read() == 0
                && core::ptr::addr_of!(SPARE_PERIOD).read() == 0
        } {
            sample(frame);
        }
        // SAFETY: written only with IRQs masked (`set_tick_hook`).
        if let Some(h) = unsafe { core::ptr::addr_of!(TICK_HOOK).read() } {
            h();
        }
    }
    // The spare-timer sampler's match (only while it runs: otherwise match
    // 2's interrupt belongs to whoever took the spare timer).
    // SAFETY: a word only written with IRQs masked.
    let spare_sampling = unsafe { core::ptr::addr_of!(SPARE_PERIOD).read() } != 0;
    if spare_sampling && pending & (1 << crate::soc::irq::OST2) != 0 {
        spare_sample(frame);
    }
    // Everything else: mask and signal its owner, or mask and record it as
    // unclaimed (ADR-0007). No driver code runs here. That includes the
    // shared OS timer line when it isn't the run limit (channels 5-11 as an
    // IRQ, `rp-noise`): left out, it was never masked and fired forever
    // (2026-10-15, found in the emulator).
    #[cfg(feature = "event-sampling")]
    if pending & (1 << crate::soc::irq::PMU) != 0 {
        event_sample(frame);
    }
    let mine = if spare_sampling {
        1 << crate::soc::irq::OST2
    } else {
        0
    };
    let other =
        pending & !(1 << crate::soc::irq::OST1 | 1 << crate::soc::irq::PMU | mine | sampled);
    if other != 0 {
        // SAFETY: we're in the IRQ handler with IRQs masked, and main code
        // only touches DISPATCH with IRQs masked, so this access is exclusive.
        unsafe {
            let hook = core::ptr::addr_of!(SIGNAL_HOOK).read();
            (*core::ptr::addr_of_mut!(DISPATCH)).handle(
                &mut intc(),
                &mut gpio_edges(),
                other,
                &mut |line| {
                    for c in &mut *core::ptr::addr_of_mut!(CAME) {
                        if c.0 == line + 1 {
                            (c.1, c.2) = (true, ticks());
                        }
                    }
                    if let Some(h) = hook {
                        h(line);
                    }
                },
            );
        }
    }
}

/// Interrupt sources that fired with no owner and were masked (bit n = IRQ
/// n). On the real X51v these are sources Windows Mobile left enabled.
#[must_use]
pub fn unclaimed_irqs() -> u64 {
    with_dispatch(|d| d.unclaimed)
}

/// GPIO edges that fired with no owner (bit n of word b = GPIO 32b + n);
/// their edge detection is now off.
#[must_use]
pub fn unclaimed_gpio_irqs() -> [u32; 4] {
    with_dispatch(|d| d.unclaimed_gpio)
}

/// Masks IRQs, returning whether they were enabled (for [`irq_restore`]).
/// Not generic, so critical sections cost one call, not a copy per caller;
/// ARM, so that call makes none of its own (Thumb can't touch the CPSR).
#[inline(never)]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub(crate) fn irq_save() -> bool {
    irq_mask()
}

/// [`irq_save`] in place, for ARM code: the CPSR read once.
#[inline]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub(crate) fn irq_mask() -> bool {
    let was: u32;
    // SAFETY: setting the I bit in CPSR only defers interrupts.
    unsafe {
        core::arch::asm!("mrs {w}, cpsr", "orr {t}, {w}, #0x80", "msr cpsr_c, {t}", w = out(reg) was, t = out(reg) _, options(nostack));
    }
    was & 0x80 == 0
}

#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub(crate) fn irq_restore(was_enabled: bool) {
    if was_enabled {
        irq_enable();
    }
}

/// The word that IRQs are masked, for [`crate::global::Global::with_masked`]:
/// said once where they are masked, not asked of the CPU at every table.
/// Whoever holds it lets no IRQ in before [`Self::done`]; a table's own mark
/// still stops the program if one did and came to the same table.
#[must_use]
pub struct Masked {
    was: bool,
}

impl Masked {
    /// IRQs masked from here.
    #[inline]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
    pub fn now() -> Self {
        Self { was: irq_mask() }
    }

    /// The same where IRQs are known to be on, as on the way in from a
    /// program's call: masked once, not asked what they were.
    #[inline]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
    pub fn from_open() -> Self {
        irq_disable();
        Self { was: true }
    }

    /// IRQs as [`Self::now`] found them.
    #[inline]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
    pub fn done(self) {
        irq_restore(self.was);
    }
}

/// Runs `f` on the interrupt dispatch state with IRQs masked.
fn with_dispatch<T>(f: impl FnOnce(&mut crate::soc::Dispatch) -> T) -> T {
    let was = irq_save();
    // SAFETY: IRQs are masked, so the IRQ handler (the only other user) can't
    // run until we're done.
    let r = f(unsafe { &mut *core::ptr::addr_of_mut!(DISPATCH) });
    irq_restore(was);
    r
}

fn gpio_edges() -> crate::soc::GpioEdges<Mmio> {
    // SAFETY: the GPIO controller's window. The interrupt layer uses only the
    // edge registers (GRER, GFER, GEDR), which GPIO drivers never touch
    // (ADR-0007 rule 7), so sharing the window with `take_gpio`'s owner is
    // safe on one core.
    crate::soc::GpioEdges(unsafe {
        Mmio::new(NonNull::new_unchecked(va(0x40E0_0000) as *mut u32), 0x200)
    })
}

/// Resets the interrupt controller once (everything masked, IRQ not FIQ, only
/// unmasked sources wake from idle).
fn ensure_intc() {
    // SAFETY: called from main code; the flag is only touched here.
    let ready = unsafe { core::ptr::addr_of_mut!(INTC_READY).replace(true) };
    if !ready {
        intc().reset();
        // A run limit armed by whoever started this program stays live.
        if run_limit_armed() {
            route_run_limit();
        }
    }
}

pub use crate::soc::Edge;

/// An interrupt this code owns (ADR-0007): the first-level handler masks it
/// and signals it; the owner services its device, then calls
/// [`done`](Self:done) to unmask it.
pub struct IrqLine {
    src: Src,
}

#[derive(Clone, Copy)]
enum Src {
    Intc(u32),
    Gpio(u8, Edge),
}

/// Claims interrupt-controller source `n` (`soc::irq`), unmasked and ready.
/// `None` if it's taken, out of range, or a GPIO summary source.
pub fn take_irq(n: u32) -> Option<IrqLine> {
    ensure_intc();
    if !with_dispatch(|d| d.claim(n)) {
        return None;
    }
    let line = IrqLine { src: Src::Intc(n) };
    with_dispatch(|_| intc().enable(n));
    irq_enable();
    Some(line)
}

/// Claims GPIO `pin`'s edge interrupt, armed for `edge`. `None` if taken.
pub fn take_gpio_irq(pin: u8, edge: Edge) -> Option<IrqLine> {
    ensure_intc();
    if !with_dispatch(|d| d.claim_gpio(pin)) {
        return None;
    }
    with_dispatch(|_| {
        let mut i = intc();
        for n in [
            crate::soc::irq::GPIO0,
            crate::soc::irq::GPIO1,
            crate::soc::irq::GPIO_X,
        ] {
            i.enable(n);
        }
        gpio_edges().arm(pin, edge);
    });
    irq_enable();
    Some(IrqLine {
        src: Src::Gpio(pin, edge),
    })
}

/// GPIO `pin` watched from now on for either edge ([`gpio_moved`]): kept
/// by the interrupt layer whoever runs, a game included, and nobody woken
/// for it (R1168). False if the pin is claimed.
#[inline(never)]
pub fn watch_gpio(pin: u8) -> bool {
    ensure_intc();
    let ok = with_dispatch(|d| {
        let ok = d.watch_gpio(pin);
        if ok {
            let mut i = intc();
            for n in [
                crate::soc::irq::GPIO0,
                crate::soc::irq::GPIO1,
                crate::soc::irq::GPIO_X,
            ] {
                i.enable(n);
            }
            gpio_edges().arm(pin, Edge::Both);
        }
        ok
    });
    irq_enable();
    ok
}

/// Whether watched GPIO `pin` moved since [`watch_gpio`].
#[must_use]
pub fn gpio_moved(pin: u8) -> bool {
    with_dispatch(|d| d.gpio_moved(pin))
}

/// Whether claimed GPIO `pin`'s edge came since the last look, taking it
/// and arming `edge` again: for the kernel in its preempt hook, while the
/// line's owner is frozen under a game (R960).
#[inline(never)]
pub fn gpio_edge_again(pin: u8, edge: Edge) -> bool {
    let came = with_dispatch(|d| d.take_gpio_signal(pin));
    if came {
        gpio_edges().arm(pin, edge);
    }
    came
}

impl IrqLine {
    /// The id the signal hook gets for this line: the controller source
    /// number, or `soc::gpio_line(pin)` for a GPIO edge.
    #[must_use]
    pub fn id(&self) -> u32 {
        match self.src {
            Src::Intc(n) => n,
            Src::Gpio(pin, _) => crate::soc::gpio_line(pin),
        }
    }

    /// Consumes a pending signal: true if the interrupt fired since the last
    /// call. The source stays masked until [`done`](Self:done).
    #[inline(never)]
    pub fn take(&mut self) -> bool {
        let src = self.src;
        with_dispatch(|d| match src {
            Src::Intc(n) => d.take_signal(n),
            Src::Gpio(pin, _) => d.take_gpio_signal(pin),
        })
    }

    /// Sleeps (idle mode) until the interrupt fires, consuming the signal.
    pub fn wait(&mut self) {
        loop {
            // Check-then-idle with IRQs masked: a signal can't slip in between.
            irq_disable();
            if self.take() {
                irq_enable();
                return;
            }
            idle();
            irq_enable();
        }
    }

    /// Unmasks the interrupt again (CE's `InterruptDone`). For a GPIO, edge
    /// detection is re-armed; an edge while it was off isn't remembered, so
    /// owners re-check the pin's level after this.
    #[inline(never)]
    pub fn done(&mut self) {
        let was = irq_save();
        match self.src {
            Src::Intc(n) => intc().enable(n),
            Src::Gpio(pin, edge) => gpio_edges().arm(pin, edge),
        }
        irq_restore(was);
    }
}

/// Sleeps (idle mode) until the tick advances or any claimed interrupt is
/// signalled. Consumes nothing: check the lines with [`IrqLine::take`].
pub fn wait_any_signal() {
    let start = tick_count();
    loop {
        irq_disable();
        // SAFETY: IRQs are masked (exclusive access to DISPATCH).
        let pending = unsafe { (*core::ptr::addr_of!(DISPATCH)).any_signalled() };
        if pending || tick_count() != start {
            irq_enable();
            return;
        }
        idle();
        irq_enable();
    }
}

/// Whether IRQs are enabled at the CPU (for code that must restore it).
pub fn irqs_enabled_now() -> bool {
    irqs_enabled()
}

#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn irqs_enabled() -> bool {
    let cpsr: u32;
    // SAFETY: reading CPSR has no side effects.
    unsafe { core::arch::asm!("mrs {}, cpsr", out(reg) cpsr, options(nostack, nomem)) };
    cpsr & 0x80 == 0
}

/// Turns on the bring-up MMU: identity map ([`crate::mmu::X51V_BRINGUP`]),
/// I/D caches, write buffer, branch prediction and high vectors.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn init_mmu() {
    unsafe extern "C" {
        static rp_vectors: [u32; 16];
    }
    // SAFETY: interrupts are masked and the MMU is off. L1_TABLE (16 KiB) and
    // VECTORS_PHYS (64 bytes) are reserved SDRAM below/above every image
    // (boot/link.x), so writing them clobbers nothing. The table maps the code
    // currently running at its own address, so execution continues seamlessly.
    let ctl: u32;
    unsafe {
        let vectors = core::ptr::addr_of!(rp_vectors).cast::<u32>();
        core::ptr::copy_nonoverlapping(vectors, crate::mmu::VECTORS_PHYS as *mut u32, 16);
        let table = &mut *(crate::mmu::L1_TABLE as *mut [u32; 4096]);
        crate::mmu::build(table, crate::mmu::X51V_BRINGUP);
        core::arch::asm!(
            "mov {t}, #0",
            "mcr p15, 0, {t}, c7, c7, 0",   // invalidate I/D caches and BTB
            "mcr p15, 0, {t}, c8, c7, 0",   // invalidate TLBs
            "mcr p15, 0, {t}, c7, c10, 4",  // drain write buffer
            "mcr p15, 0, {ttb}, c2, c0, 0", // translation table base
            "mov {t}, #1",
            "mcr p15, 0, {t}, c3, c0, 0",   // domain 0 = client
            "mrc p15, 0, {t}, c1, c0, 0",
            "orr {ctl}, {t}, {bits}",       // M C W Z I V
            t = out(reg) _,
            ctl = out(reg) ctl,
            ttb = in(reg) crate::mmu::L1_TABLE,
            bits = in(reg) (1u32 << 0) | (1 << 2) | (1 << 3) | (1 << 11) | (1 << 12) | (1 << 13),
            options(nostack),
        );
        // The enable itself from one aligned cache line (see rp_mmu_on).
        rp_mmu_on(ctl);
    }
    clear_fiq_left();
    // Vectors in place: a run limit armed by this program's starter may now
    // stop it, even with IRQs masked (FIQ is never masked again).
    if run_limit_armed() {
        fiq_enable();
    }
}

static mut FIQ_LEFT: crate::soc::FiqLeft = crate::soc::FiqLeft {
    waiting: 0,
    waiting2: 0,
    matched: 0,
    allowed: 0,
};

/// The FIQ to the run limit alone, whatever ran before us.
fn clear_fiq_left() {
    let was = crate::soc::FiqLeft::clear(&mut ost_block(), &mut intc().0);
    // SAFETY: one plain value, written here with interrupts masked and in
    // the FIQ handler, which never returns.
    unsafe { core::ptr::addr_of_mut!(FIQ_LEFT).write(was) };
}

/// The FIQ this program's start found waiting that wasn't the run limit
/// (cleared then), or the one that stopped it: for the log.
#[must_use]
pub fn fiq_left() -> Option<crate::soc::FiqLeft> {
    // SAFETY: as `clear_fiq_left`.
    let left = unsafe { core::ptr::addr_of!(FIQ_LEFT).read() };
    left.stray().then_some(left)
}

/// Unmasks FIQ (CPSR F bit) in the current mode.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn fiq_enable() {
    // SAFETY: clears only the F bit; the FIQ vector is installed (callers).
    unsafe {
        core::arch::asm!("mrs {t}, cpsr", "bic {t}, {t}, #0x40", "msr cpsr_c, {t}", t = out(reg) _, options(nostack));
    }
}

/// Single-use guard for the KData page.
static mut KDATA_TAKEN: bool = false;

/// Hands out the KData page (ADR-0010 rule 8) once, zeroed: splits the
/// bring-up map's top MiB into pages ([`crate::mmu::high_pages`]), so the
/// page at [`crate::mmu::KDATA_VIRT`] is user read-only and the vector page
/// becomes kernel-only. The kernel writes the page through that one user
/// address (privileged writes pass a user-read-only page), so a VIVT cache
/// never holds a second alias and no write needs cache maintenance. Call
/// after [`init_mmu`], during setup; images that never call it keep the
/// plain section.
#[inline(never)]
pub fn take_kdata_page() -> Option<&'static mut [u32; 1024]> {
    // SAFETY: single core, called during setup: nothing races the flag.
    let taken = unsafe { core::ptr::addr_of_mut!(KDATA_TAKEN).replace(true) };
    if taken {
        return None;
    }
    // Lines cached under the old mapping of this address go first.
    crate::cpu::clean_invalidate_range(crate::mmu::KDATA_VIRT, 4096);
    // SAFETY: HIGH_L2 and L1_TABLE are reserved SDRAM, identity-mapped
    // (boot/link.x), used by nothing else. The new entry maps the vector
    // page to the same physical page as the section did, so an exception
    // taken while the TLB still holds the old entry finds its vectors.
    unsafe {
        let l2 = &mut *(crate::mmu::HIGH_L2 as *mut [u32; 256]);
        crate::mmu::high_pages(l2);
        // (An opaque length: LLVM unrolled the 32-line loop to 380 bytes.)
        crate::cpu::clean_range(crate::mmu::HIGH_L2, core::hint::black_box(1024));
        let l1 = (crate::mmu::L1_TABLE as *mut u32).add(crate::mmu::HIGH_L1_INDEX);
        l1.write_volatile(crate::mmu::coarse(crate::mmu::HIGH_L2));
        crate::cpu::clean_range(l1 as u32, 4);
    }
    crate::cpu::invalidate_tlb_all();
    // SAFETY: KDATA_VIRT now maps KDATA_PHYS, reserved for it, read/write
    // for the kernel; the flag makes this the only reference.
    let page = unsafe { &mut *(crate::mmu::KDATA_VIRT as *mut [u32; 1024]) };
    page.fill(0);
    Some(page)
}

/// Turns the bring-up map's ordinary-RAM sections in `[from, to)` (whole
/// MiBs of SDRAM, mapped as [`crate::mmu::Memory::Normal`]) to write-back
/// with read **and write** allocate: the XScale's X bit (bit 12, TEX[0])
/// with C and B (Intel's XScale core developer's manual, the X bit's
/// table). The PXA270's cache otherwise allocates a line on a read only,
/// so a table one stage writes and the next reads (Half-Life's model
/// records, R306) goes to SDRAM and back. Only the allocation policy
/// changes: the lines stay valid and write-back, so no cache maintenance
/// of the data is needed; the table words are cleaned and the TLB
/// invalidated. Returns the sections changed (0: refused, nothing done).
/// Unmeasured on the X51v until the run that asks for it (`-rpwalloc`).
pub fn write_allocate_sections(from: u32, to: u32) -> u32 {
    const MIB: u32 = 1 << 20;
    let normal = crate::mmu::section(0, crate::mmu::Memory::Normal) & 0xFFFFF;
    if from % MIB != 0 || to % MIB != 0 || from >= to {
        return 0;
    }
    if !crate::mmu::SDRAM.contains(&from) || !crate::mmu::SDRAM.contains(&(to - 1)) {
        return 0;
    }
    let mut n = 0;
    for mib in (from >> 20)..(to >> 20) {
        // SAFETY: L1_TABLE is the bring-up table (reserved SDRAM, identity
        // mapped, boot/link.x); each word read and changed only where it
        // is an identity-mapped normal section of SDRAM (checked), its
        // address and access bits kept: nothing moves.
        unsafe {
            let e = (crate::mmu::L1_TABLE as *mut u32).add(mib as usize);
            let v = e.read_volatile();
            if v & 0xFFFFF != normal || v >> 20 != mib {
                continue;
            }
            e.write_volatile(v | 1 << 12);
            crate::cpu::clean_range(e as u32, 4);
        }
        n += 1;
    }
    crate::cpu::drain_write_buffer();
    crate::cpu::invalidate_tlb_all();
    n
}

/// The OS timer's registers replaced by plain SDRAM at `phys` in the
/// bring-up map (the MMU on), so [`ticks`] never moves again in this image:
/// for `rp-crash`'s test that a crash gets home with the timer dead
/// (quality audit C126). The timer itself is untouched: the next image,
/// its map its own, reads the real one. False (nothing done) for a `phys`
/// that is not a whole MiB of SDRAM.
pub fn dead_timer_probe(phys: u32) -> bool {
    if !crate::mmu::SDRAM.contains(&phys) || phys % (1 << 20) != 0 {
        return false;
    }
    // SAFETY: L1_TABLE is the bring-up table (reserved SDRAM, identity
    // mapped, boot/link.x); the one word changed maps the OS timer's MiB,
    // whose registers only this runtime reaches, to SDRAM the caller owns.
    unsafe {
        let entry = (crate::mmu::L1_TABLE as *mut u32).add(OST_BASE >> 20);
        entry.write_volatile(crate::mmu::section(phys, crate::mmu::Memory::Device));
        crate::cpu::clean_range(entry as u32, 4);
    }
    crate::cpu::drain_write_buffer();
    crate::cpu::invalidate_tlb_all();
    true
}

/// Maps the 1 MiB at `virt` to SDRAM at `phys` in the bring-up map (normal
/// memory, as the RAM sections), for self-tests of addresses no bring-up
/// region covers: the native process slots (`0xC0000000`-`0xFDFFFFFF`,
/// `rp_kernel_mm::layout`). Refuses (false) anything but a MiB-aligned
/// `virt` in that range that maps nothing yet, and a MiB of SDRAM. The
/// caller keeps its view coherent: the same frame at two virtual addresses
/// in the VIVT cache (clean before reading through the other).
pub fn map_test_section(virt: u32, phys: u32) -> bool {
    const MIB: u32 = 1 << 20;
    let native = (0xC000_0000..0xFE00_0000).contains(&virt);
    let ram = crate::mmu::SDRAM.contains(&phys);
    if !native || !ram || virt % MIB != 0 || phys % MIB != 0 {
        return false;
    }
    let index = (virt >> 20) as usize;
    // SAFETY: L1_TABLE is the bring-up table (reserved SDRAM, identity
    // mapped, boot/link.x); one word of it, for an address the bring-up
    // map leaves unmapped (checked), so nothing that runs moves.
    unsafe {
        let entry = (crate::mmu::L1_TABLE as *mut u32).add(index);
        if entry.read_volatile() != 0 {
            return false;
        }
        entry.write_volatile(crate::mmu::section(phys, crate::mmu::Memory::Normal));
        crate::cpu::clean_range(entry as u32, 4);
    }
    crate::cpu::invalidate_tlb_all();
    true
}

/// Reads 2700G local memory from byte `offset` into `dst` through a cached
/// view, so the bus sees 32-byte line fills in place of single words (R25).
/// The view is one MiB at a time at `0xC0000000` (an address the bring-up
/// map leaves unmapped), made for the copy and taken away after it. Only
/// reads go through it, and its lines are discarded before and after, so no
/// line can be stale or ever written back over the chip's picture. False
/// (nothing read) unless `offset` and `dst` are whole cache lines, the range
/// lies in the 16 MiB, and the view's address is free.
pub fn read_local_by_lines(offset: u32, dst: &mut [u32]) -> bool {
    const VIEW: u32 = 0xC000_0000;
    const CS3: u32 = 0x0C00_0000;
    const MIB: u32 = 1 << 20;
    let Ok(len) = u32::try_from(4 * dst.len()) else {
        return false;
    };
    let line = crate::cpu::LINE - 1;
    if (offset | len | dst.as_ptr() as u32) & line != 0
        || offset.checked_add(len).is_none_or(|end| end > 16 * MIB)
    {
        return false;
    }
    let entry = crate::mmu::L1_TABLE as usize + 4 * (VIEW >> 20) as usize;
    let entry = entry as *mut u32;
    // SAFETY: a word of the bring-up table (reserved SDRAM, identity
    // mapped, boot/link.x), only read here.
    if unsafe { entry.read_volatile() } != 0 {
        return false;
    }
    let map = |word: u32| {
        // SAFETY: the same word, for an address nothing else maps or uses
        // (checked above): no running code's view moves.
        unsafe { entry.write_volatile(word) };
        crate::cpu::clean_range(entry as u32, 4);
        crate::cpu::drain_write_buffer();
        crate::cpu::invalidate_tlb_all();
    };
    let mut at = 0;
    while at < len {
        let from = offset + at;
        let n = (len - at).min(MIB - from % MIB);
        let view = VIEW + from % MIB;
        map(crate::mmu::section(CS3 + from, crate::mmu::Memory::Normal));
        crate::cpu::invalidate_range(view, n);
        // SAFETY: `view..view + n` is mapped to local memory just above and
        // is plain memory to read; `dst` holds `len` bytes, `at + n <= len`,
        // and SDRAM never overlaps chip select 3.
        unsafe {
            core::ptr::copy_nonoverlapping(
                view as *const u32,
                dst.as_mut_ptr().add(at as usize / 4),
                n as usize / 4,
            );
        }
        crate::cpu::invalidate_range(view, n);
        map(0);
        at += n;
    }
    true
}

core::arch::global_asm!(
    r#"
    .section .text.rp_mmu, "ax"
    .arm
    .global rp_mmu_on
    .type   rp_mmu_on, %function
    @ rp_mmu_on(control): writes CP15 control (MMU and caches on) and
    @ returns. The write, the CPWAIT and what follows it must share one
    @ 32-byte cache line: measured on the X51v, a build whose CPWAIT branch
    @ ended a line took an undefined-instruction fault on the first word of
    @ the next line (docs/hw/README.md). Linux keeps its __turn_mmu_on
    @ aligned for the same reason.
    .balign 32
rp_mmu_on:
    mcr     p15, 0, r0, c1, c0, 0
    mrc     p15, 0, r1, c2, c0, 0      @ CPWAIT
    mov     r1, r1
    sub     pc, pc, #4
    bx      lr
    "#
);

unsafe extern "C" {
    fn rp_mmu_on(control: u32);
}

/// Reads the word at `addr` to exercise the fault path: an unmapped address
/// raises a data abort, which the runtime reports through the fault handler
/// and never returns. Only for self-tests on addresses with no read side
/// effects (unmapped space, plain RAM); never point it at device FIFOs.
#[must_use]
pub fn fault_probe(addr: usize) -> u32 {
    // SAFETY: bare metal with the bring-up map: the read either hits mapped
    // memory (the caller promises no read side effects there) or aborts into
    // the fault handler, which doesn't return.
    unsafe { (addr as *const u32).read_volatile() }
}

core::arch::global_asm!(
    r#"
    .section .text.rp_guard, "ax"
    .arm
    @ rp_guard_call(call, context): `call(context)` with the fault path
    @ armed to come back here (R694): 1 when it returned, 0 when it
    @ faulted. Kept for the way back: the callee-saved registers and the
    @ return on the stack, the stack's place and the CPSR in
    @ rp_guard_record; armed by the catchers' addresses in rp_guard, which
    @ the exception entries test (so an image without guarded calls links
    @ none of this).
    .global rp_guard_call
    .type   rp_guard_call, %function
rp_guard_call:
    @ Ten words, not nine: the stack stays 8-byte aligned for the call
    @ (AAPCS). Nine left every guarded call 4 off, and the XScale faults
    @ an LDRD or STRD at an address not a multiple of 8 (kit os-0019:
    @ Calendar's time-zone guess and the Pages program's 64-bit divide,
    @ never in QEMU, which doesn't check). r3 is scratch: kept for the
    @ count only.
    stmfd   sp!, {{r3-r11, lr}}
    @ The guard this one is inside (R694: a loop's pass guarded, the apps
    @ it calls guarded inside it): its way back and its catchers kept on
    @ the stack.
    ldr     r2, =rp_guard_record
    ldmia   r2, {{r4, r5}}
    ldr     r12, =rp_guard
    ldmia   r12, {{r6, r7}}
    stmfd   sp!, {{r4-r7}}
    mrs     r3, cpsr
    stmia   r2, {{r3, sp}}
    adr     r3, rp_guard_undef
    adr     r4, rp_guard_abort
    stmia   r12, {{r3, r4}}             @ armed
    mov     r3, r0
    mov     r0, r1
    blx     r3
    mov     r0, #1
    @ The way out either way: the outer guard back (none: disarmed), r0
    @ the answer.
rp_guard_out:
    ldmfd   sp!, {{r4-r7}}
    ldr     r2, =rp_guard_record
    stmia   r2, {{r4, r5}}
    ldr     r2, =rp_guard
    stmia   r2, {{r6, r7}}
    ldmfd   sp!, {{r3-r11, pc}}
    @ An undefined instruction inside (undefined mode, the faulting
    @ registers live, lr past the instruction): caught when it came from
    @ SVC mode, or from an app in user mode (O5 P2, `user::call_user`
    @ inside `guarded`), else reported as before.
rp_guard_undef:
    mrs     r0, spsr
    and     r1, r0, #0x1F
    cmp     r1, #0x13
    cmpne   r1, #0x10
    bne     rp_undef_report
    mov     r1, #1
    sub     r2, lr, #4
    b       1f
    @ An abort inside (abort mode, r0-r3, r12 and the pc stacked, r12 the
    @ kind): the stack popped, then as above.
rp_guard_abort:
    mrs     r0, spsr
    and     r1, r0, #0x1F
    cmp     r1, #0x13
    bne     rp_abort_report
    mov     r1, r12
    ldr     r2, [sp, #20]
    add     sp, sp, #24
1:  ldr     r3, =rp_guard_record
    str     r1, [r3, #8]                @ the kind
    str     r2, [r3, #12]               @ and the pc
    bic     r0, r0, #0x20               @ resume in ARM state
    orr     r0, r0, #0x13               @ and in SVC mode (from user mode)
    msr     spsr_cxsf, r0
    adr     lr, rp_guard_resume
    movs    pc, lr
    @ Back in SVC mode: the stack and interrupt mask as at the call.
    .global rp_guard_resume
    .type   rp_guard_resume, %function
rp_guard_resume:
    ldr     r2, =rp_guard_record
    ldmia   r2, {{r3, sp}}
    msr     cpsr_c, r3
    mov     r0, #0
    b       rp_guard_out
    .ltorg
    "#
);

/// The catchers while a guarded call is armed (R694): the undefined
/// entry's, the abort entry's; 0 when none is. Tested by the exception
/// entries, written by `rp_guard_call` only.
#[unsafe(export_name = "rp_guard")]
static mut GUARD_ARMED: [u32; 2] = [0; 2];

/// The guarded call's way back and its last fault: the CPSR and the
/// stack's place at the call, the fault's kind (the entries' numbers) and
/// pc.
#[unsafe(export_name = "rp_guard_record")]
static mut GUARD: [u32; 4] = [0; 4];

unsafe extern "C" {
    fn rp_guard_call(call: extern "C" fn(*mut u8), context: *mut u8) -> u32;
}

/// Threads whose guarded calls are kept through a switch (R847): the
/// shell's loop, idle and helpers, numbered from 0 (a game's threads call
/// no guarded code of the shell's).
pub const GUARD_THREADS: usize = 16;

/// Each thread's guarded call while another runs (R847): its catchers,
/// its way back, its last fault and its token: [`GUARD_ARMED`], [`GUARD`],
/// [`GUARD_NOW`].
static mut GUARDS: [[u32; 7]; GUARD_THREADS] = [[0; 7]; GUARD_THREADS];
/// The threads whose words in [`GUARDS`] are not all 0 (bit `i`: thread
/// `i`): a switch between two that never made a guarded call copies none.
static mut GUARDS_KEPT: u32 = 0;
const _: () = assert!(GUARD_THREADS <= 32);

/// The guarded call the running thread is in ([`crate::held::Live`]'s
/// token; 0: in none). What it takes ([`crate::global`]) is marked with it,
/// so a hold whose call a fault ended is known for what it is: nobody's.
static mut GUARD_NOW: u32 = 0;

/// The guarded calls under way, every thread's, nested ones too.
static mut GUARD_LIVE: crate::held::Live = crate::held::Live::new();

/// The mark of a hold taken now ([`crate::held`]).
pub(crate) fn hold_mark() -> u32 {
    // SAFETY: a word read; the switch keeps it the running thread's own.
    // (Not volatile: in an image with no guarded calls nothing writes it,
    // and the compiler drops the whole of this.)
    crate::held::mark(unsafe { core::ptr::addr_of!(GUARD_NOW).read() })
}

/// Whether a hold so marked is someone's still: false once a fault ended
/// the guarded call that took it. IRQs masked. (Inlined where it is asked,
/// once: with no guarded calls in the image it is always so, and the
/// compiler drops it.)
#[inline]
pub(crate) fn hold_live(mark: u32) -> bool {
    // SAFETY: IRQs masked (the callers'): no guarded call begins or ends
    // meanwhile.
    unsafe { (*core::ptr::addr_of!(GUARD_LIVE)).live(mark) }
}

/// The guarded call is the running thread's alone (R847): at a switch
/// from `from` to `to`, `from`'s kept and `to`'s put back. The record was
/// one for the whole image, from before the shell had threads: a helper's
/// fault while the loop's guarded app call was armed came back on the
/// loop's stack in the helper's place. A thread past [`GUARD_THREADS`]
/// keeps none (it never holds one); none of it ever leaks to the next.
/// IRQs masked (the switch's).
pub(crate) fn guard_switch(from: usize, to: usize) {
    // SAFETY: IRQs masked and one core: the exception entries that read
    // these words can't run now, and only the switch moves them.
    unsafe {
        let armed = core::ptr::addr_of_mut!(GUARD_ARMED);
        let record = core::ptr::addr_of_mut!(GUARD);
        let now = [
            (*armed)[0],
            (*armed)[1],
            (*record)[0],
            (*record)[1],
            (*record)[2],
            (*record)[3],
            core::ptr::addr_of!(GUARD_NOW).read(),
        ];
        let kept = core::ptr::addr_of_mut!(GUARDS_KEPT);
        let bit = |i: usize| if i < GUARD_THREADS { 1u32 << i } else { 0 };
        let any = now.iter().fold(0, |a, w| a | w) != 0;
        if !any && *kept & (bit(from) | bit(to)) == 0 {
            return;
        }
        if let Some(g) = (*core::ptr::addr_of_mut!(GUARDS)).get_mut(from) {
            *g = now;
            *kept = if any {
                *kept | bit(from)
            } else {
                *kept & !bit(from)
            };
        }
        let next = (*core::ptr::addr_of!(GUARDS))
            .get(to)
            .copied()
            .unwrap_or([0; 7]);
        armed.write_volatile([next[0], next[1]]);
        record.write_volatile([next[2], next[3], next[4], next[5]]);
        core::ptr::addr_of_mut!(GUARD_NOW).write_volatile(next[6]);
    }
}

/// Runs the closure `context` points at (a `&mut dyn FnMut()`).
extern "C" fn guard_trampoline(context: *mut u8) {
    // SAFETY: `guarded` passes a pointer to its `&mut dyn FnMut()`, alive
    // for the whole call.
    let f = unsafe { &mut *context.cast::<&mut dyn FnMut()>() };
    f();
}

/// The image's own code and constants, whole pages: from its start to where
/// what changes starts (`__data_start`, boot/link.x).
#[must_use]
pub fn code_and_constants() -> core::ops::Range<usize> {
    unsafe extern "C" {
        static _start: u8;
        static __data_start: u8;
    }
    // (their addresses only, nothing read)
    let (from, to) = (&raw const _start, &raw const __data_start);
    from.addr()..to.addr() / 4096 * 4096
}

/// The image's busiest code, whole pages of its own (`__fast_start` to
/// `__fast_end`, boot/link.x); empty in an image without a list of it.
#[must_use]
pub fn fast_code() -> core::ops::Range<usize> {
    unsafe extern "C" {
        static __fast_start: u8;
        static __fast_end: u8;
    }
    // (their addresses only, nothing read)
    let (from, to) = (&raw const __fast_start, &raw const __fast_end);
    from.addr()..to.addr()
}

/// The page of [`fast_code`] at `page` copied to `to`, a page of the internal
/// SRAM, and both written out, no line of the page left in the data cache:
/// the page may be repointed to it. False, nothing done, for any other page.
pub fn copy_fast_page(page: usize, to: &mut [u32; 1024]) -> bool {
    let code = fast_code();
    if !page.is_multiple_of(4096) || page < code.start || page + 4096 > code.end {
        return false;
    }
    // SAFETY: a page of the image's own code (checked), mapped, readable,
    // word aligned and never written while the image runs.
    let from = unsafe { &*(page as *const [u32; 1024]) };
    to.copy_from_slice(from);
    crate::cpu::clean_range(to.as_ptr().addr() as u32, 4096);
    crate::cpu::clean_invalidate_range(page as u32, 4096);
    true
}

/// Runs `f` so that a fault inside it (a data or prefetch abort, an
/// undefined instruction, a panic, in SVC mode) returns `false` here instead of
/// ending the image (R694: restarted instead of lost): the stack goes back to where it was at the call, the
/// callee-saved registers and the interrupt mask with it. What `f` had
/// under way is abandoned: no destructor of its frames runs, so the caller
/// must never call into what faulted again (`rp_app::guard::Guarded`).
/// What it held ([`crate::global::Global`], [`crate::global::Lend`]) is
/// free again for the next to ask: a hold is marked with its guarded call,
/// and a mark whose call has ended is nobody's. A guarded call inside
/// another is its own: a fault in it comes back there, the outer one still
/// armed. Faults in IRQ or FIQ handlers, and the run limit, still end the image.
pub fn guarded(f: &mut dyn FnMut()) -> bool {
    let was = irq_save();
    // SAFETY: IRQs masked: the switch and other threads' guarded calls,
    // these words' other users, can't run meanwhile.
    let (outer, mine) = unsafe {
        let now = core::ptr::addr_of_mut!(GUARD_NOW);
        let outer = now.read_volatile();
        // (none left: the call shares the outer one's mark, and what a
        // fault in it held stays held, a panic at its next use)
        let mine = (*core::ptr::addr_of_mut!(GUARD_LIVE)).begin();
        now.write_volatile(mine.unwrap_or(outer));
        (outer, mine)
    };
    irq_restore(was);
    let mut f = f;
    let context = core::ptr::addr_of_mut!(f).cast::<u8>();
    // SAFETY: `rp_guard_call` saves what AAPCS asks a callee to keep,
    // calls the trampoline with `context` (alive across the call) and
    // returns 1; on a fault the exception entries resume at
    // `rp_guard_resume`, which restores exactly that saved state and
    // returns 0 from the same call, so the Rust caller sees an ordinary
    // return either way.
    let ran = unsafe { rp_guard_call(guard_trampoline, context) != 0 };
    let was = irq_save();
    // SAFETY: as above.
    unsafe {
        if let Some(t) = mine {
            (*core::ptr::addr_of_mut!(GUARD_LIVE)).end(t);
        }
        core::ptr::addr_of_mut!(GUARD_NOW).write_volatile(outer);
    }
    irq_restore(was);
    ran
}

/// Ends the running thread's guarded call as a fault does (a panic inside
/// it: `kind`, at `pc`): never returns then. Returns when there is no
/// guarded call to end: none under way, or not the thread's own code (an
/// interrupt or exception handler, whose fault still ends the image).
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn abandon_guarded(kind: Fault, pc: u32) {
    let cpsr: u32;
    // SAFETY: reading CPSR has no side effects.
    unsafe { core::arch::asm!("mrs {}, cpsr", out(reg) cpsr, options(nostack, nomem)) };
    // SAFETY: a plain read; the switch keeps it the running thread's own.
    let armed = unsafe { core::ptr::addr_of!(GUARD_ARMED[0]).read_volatile() };
    if armed == 0 || cpsr & 0x1F != 0x13 {
        return;
    }
    note_guarded_fault(kind, pc);
    // SAFETY: `rp_guard_resume` is the way back armed by this thread's innermost
    // `rp_guard_call`, still on this stack: it restores the stack, the
    // registers and the interrupt mask kept there, as after a fault. In SVC
    // mode, as it expects.
    unsafe { core::arch::asm!("b rp_guard_resume", options(noreturn)) }
}

/// What ends a guarded call that panicked: an image's crash path sets it if
/// it runs guarded calls; in every other image nothing does, and the compiler
/// drops the panic handler's question with all it would call.
static mut UNIT_PANICKED: Option<fn(&core::panic::PanicInfo)> = None;

/// `end` asked first at every panic ([`unit_panicked`]).
pub fn set_unit_panicked(end: fn(&core::panic::PanicInfo)) {
    // SAFETY: written during setup, before a panic could read it.
    unsafe { core::ptr::addr_of_mut!(UNIT_PANICKED).write(Some(end)) }
}

/// The panic handler's first step: ends the guarded call the panic is in,
/// never returning then; returns when the panic is the image's.
pub fn unit_panicked(info: &core::panic::PanicInfo) {
    // SAFETY: a plain read of a word written once during setup.
    if let Some(end) = unsafe { core::ptr::addr_of!(UNIT_PANICKED).read() } {
        end(info);
    }
}

/// Whether the running thread is in a guarded call.
#[must_use]
pub fn in_guarded() -> bool {
    // SAFETY: a plain read; the switch keeps it the running thread's own.
    unsafe { core::ptr::addr_of!(GUARD_ARMED[0]).read_volatile() != 0 }
}

/// A fault of the guarded call's that its caller caught another way (an
/// app's abort in user mode, O5 P2), kept for [`guarded_fault`].
pub fn note_guarded_fault(kind: Fault, pc: u32) {
    let k = match kind {
        Fault::Undefined => 1,
        Fault::PrefetchAbort => 3,
        Fault::Panic => 6,
        Fault::StrayFiq => 7,
        _ => 4,
    };
    // SAFETY: plain writes of the record's last words, which only a guarded
    // call's end and this thread touch.
    unsafe {
        core::ptr::addr_of_mut!(GUARD[2]).write_volatile(k);
        core::ptr::addr_of_mut!(GUARD[3]).write_volatile(pc);
    }
}

/// The last fault a guarded call caught: its kind and the faulting pc.
#[must_use]
pub fn guarded_fault() -> (Fault, u32) {
    // SAFETY: plain reads of the record.
    let (kind, pc) = unsafe {
        (
            core::ptr::addr_of!(GUARD[2]).read_volatile(),
            core::ptr::addr_of!(GUARD[3]).read_volatile(),
        )
    };
    let kind = match kind {
        1 => Fault::Undefined,
        3 => Fault::PrefetchAbort,
        6 => Fault::Panic,
        7 => Fault::StrayFiq,
        _ => Fault::DataAbort,
    };
    (kind, pc)
}

/// Calls an app program's entry (`rp_hal_user::app_entry!`) with `arg`:
/// first writes back and discards the caches over `image` (the program's
/// bytes just written there are code now), then calls `entry` as
/// `extern "Rust" fn(&mut A)` and returns when it does.
///
/// The caller loaded `image` from a PE file it checked (`rp_today::program`:
/// the machine, the size, the layout, relocated to where it lies) and
/// `entry` is that file's entry point inside `image`; the program was built
/// from the same sources in the same build, its `A` the caller's. In the
/// test stage the program shares the shell's address space (quality audit
/// C99); under the kernel it is a process instead (ADR-0016).
///
/// The call is [`guarded`] (R694): a fault in the program's start returns
/// `false`, and the caller treats the program as not opened.
pub fn call_program<A>(entry: usize, image: &[u8], arg: &mut A) -> bool {
    let at = image.as_ptr() as usize;
    if entry < at || entry >= at + image.len() {
        return false;
    }
    crate::cpu::clean_invalidate_range(at as u32, image.len() as u32);
    // SAFETY: `entry` lies inside `image`, which holds a relocated program
    // the caller loaded and checked, whose entry is `extern "Rust" fn(&mut
    // A)` (`app_entry!`); the caches over it were cleaned and the I-cache
    // discarded, so the CPU fetches what was written.
    let f: extern "Rust" fn(&mut A) =
        unsafe { core::mem::transmute::<usize, extern "Rust" fn(&mut A)>(entry) };
    guarded(&mut || f(arg))
}

/// Jumps to `addr` to exercise the fault path's prefetch abort: an
/// unmapped address can't be fetched, so the runtime reports it through
/// the fault handler, which doesn't return. Only for self-tests
/// (`rp-crash`), with an address nothing is mapped at.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn prefetch_probe(addr: usize) -> ! {
    // SAFETY: the branch target is unmapped (the caller's promise), so the
    // fetch aborts into the fault handler, which never returns; nothing
    // runs at `addr`.
    unsafe { core::arch::asm!("bx {a}", a = in(reg) addr, options(noreturn)) }
}

/// Loads a doubleword (`LDRD`) from `addr`, to exercise the XScale's
/// alignment fault (R718, R790): off an 8-byte boundary it takes a data
/// abort on the PXA27x (kit os-0031: every Pages and Music open), which
/// the fault handler reports and never returns from. Only for self-tests
/// (`rp-crash`) on plain RAM.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
#[must_use]
pub fn ldrd_probe(addr: usize) -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: a read of plain RAM the caller names (no side effects); off
    // 8 bytes it aborts into the fault handler, which doesn't return.
    unsafe {
        core::arch::asm!(
            "ldrd r2, r3, [r0]",
            in("r0") addr,
            out("r2") lo,
            out("r3") hi,
            options(nostack, readonly)
        );
    }
    u64::from(hi) << 32 | u64::from(lo)
}

/// Runs a permanently undefined instruction (`UDF #0`, 0xE7F000F0) to
/// exercise the fault path's undefined-instruction report, which doesn't
/// return. Only for self-tests (`rp-crash`).
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn undefined_probe() -> ! {
    // SAFETY: the instruction traps to the undefined vector, whose handler
    // reports through the fault handler and never returns.
    unsafe { core::arch::asm!(".inst 0xe7f000f0", options(noreturn)) }
}

/// Makes a system call (`SVC #0`) with no handler, to exercise the fault
/// path's SWI report, which doesn't return. Only for self-tests
/// (`rp-crash`), in an image that sets no system-call handler.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn swi_probe() -> ! {
    // SAFETY: with no system-call handler the SWI vector reports through
    // the fault handler and never returns.
    unsafe { core::arch::asm!("svc #0", options(noreturn)) }
}

/// Masks IRQs at the CPU.
#[inline]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn irq_disable() {
    // SAFETY: setting the I bit in CPSR only defers interrupts.
    unsafe {
        core::arch::asm!("mrs {t}, cpsr", "orr {t}, {t}, #0x80", "msr cpsr_c, {t}", t = out(reg) _, options(nostack));
    }
}

/// Unmasks IRQs at the CPU.
#[inline]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn irq_enable() {
    // SAFETY: the vectors and IRQ stack are set up by `_start` / `init_mmu`.
    unsafe {
        core::arch::asm!("mrs {t}, cpsr", "bic {t}, {t}, #0x80", "msr cpsr_c, {t}", t = out(reg) _, options(nostack));
    }
}

/// Whether [`idle`] sleeps at the run clock ([`idle_turbo_off`]).
static mut IDLE_SLOW: bool = false;

/// ADR-0031 D2 rule 2: from now on (`on`), a core at turbo sleeps with
/// turbo off and has it back before its first instruction after the wake.
/// Off until asked for; what it was. Dell never does it (its idle keeps
/// the clock) and the ADR's first plan was to wake at the run clock and
/// speed up only if a thread woke, which runs every interrupt's handler
/// at a third of the speed: here the turbo is back with the interrupts
/// still masked, so nothing ever runs slow. No PLL relock either way.
pub fn idle_turbo_off(on: bool) -> bool {
    let was = irq_save();
    // SAFETY: IRQs masked; read only by `idle`, with IRQs masked too.
    let before = unsafe { core::ptr::addr_of_mut!(IDLE_SLOW).replace(on) };
    irq_restore(was);
    before
}

/// Whether [`idle`] keeps [`SLEPT`] ([`count_sleeps`]).
static mut COUNT_SLEEPS: bool = false;

/// Has [`idle`] count its sleeps for [`slept`] from now on. Off until asked
/// for: the sleep every image takes stays the one instruction the X51v has
/// always run, and the count, not yet shown on it (rp-power's docked run
/// hung in a counted sleep, cause open: quality audit C126), is a build's
/// own choice.
pub fn count_sleeps(on: bool) {
    let was = irq_save();
    // SAFETY: IRQs masked; a plain flag.
    unsafe { core::ptr::addr_of_mut!(COUNT_SLEEPS).write(on) };
    irq_restore(was);
}

/// Ticks spent in [`idle`], and the times it was entered, both wrapping.
static mut SLEPT: (u32, u32) = (0, 0);

/// How long the core has slept (ticks of [`TICK_HZ`]) and how many times,
/// both wrapping: two readings give the share asleep and the wake-ups a
/// second between them, what a battery reading needs beside it (R659, R858).
/// Both stand still until [`count_sleeps`].
#[must_use]
pub fn slept() -> (u32, u32) {
    let was = irq_save();
    // SAFETY: IRQs masked; written only by `idle`.
    let v = unsafe { core::ptr::addr_of!(SLEPT).read() };
    irq_restore(was);
    v
}

/// Enters idle mode until an unmasked interrupt is pending (PWRMODE = 1),
/// at the run clock where [`idle_turbo_off`] asked for it, counted where
/// [`count_sleeps`] did.
pub fn idle() {
    // SAFETY: a plain flag, written with IRQs masked.
    if !unsafe { core::ptr::addr_of!(COUNT_SLEEPS).read() } {
        return idle_clocked();
    }
    let from = ticks();
    idle_clocked();
    let took = ticks().wrapping_sub(from);
    let was = irq_save();
    // SAFETY: IRQs masked.
    unsafe {
        let s = core::ptr::addr_of_mut!(SLEPT);
        let (t, n) = s.read();
        s.write((t.wrapping_add(took), n.wrapping_add(1)));
    }
    irq_restore(was);
}

/// [`idle`] without its count.
fn idle_clocked() {
    use crate::clocks::{self, clkcfg};
    // SAFETY: a plain flag, written with IRQs masked.
    let slow = unsafe { core::ptr::addr_of!(IDLE_SLOW).read() };
    // With IRQs on, a handler would run before the turbo is back, and one
    // that switches threads would leave the next one slow: never then.
    if !slow || irqs_enabled() {
        return idle_as_is();
    }
    let c = clocks::read_clkcfg() & !clkcfg::F;
    if c & clkcfg::T == 0 {
        return idle_as_is();
    }
    clocks::set_clkcfg(c & !clkcfg::T);
    idle_as_is();
    clocks::set_clkcfg(c);
}

/// Idle mode at whatever clock is set.
#[inline]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn idle_as_is() {
    // SAFETY: idle stops the core clock until an interrupt; state is kept.
    unsafe { core::arch::asm!("mcr p14, 0, {m}, c7, c0, 0", m = in(reg) 1u32, options(nostack)) }
}

/// The idle loop's sleep: unless `ready()` (checked with IRQs masked, so a
/// wake-up can't slip in between the check and the sleep), sleeps until any
/// unmasked interrupt is pending, then lets it be taken. Unlike
/// [`wait_tick`], a device interrupt ends the sleep too.
pub fn idle_until_interrupt(ready: impl FnOnce() -> bool) {
    let was = irq_save();
    if !ready() {
        idle();
    }
    irq_restore(was);
    irq_enable();
}

/// R779 M2: the sleep's nap (the kernel's shell threads install it): the
/// caller waits in the scheduler until `at` or any interrupt, so a less
/// urgent thread runs meanwhile; false when it can't (not the shell's
/// thread, a game running), and the CPU idles here as before.
static IDLE_HOOK: Global<Option<fn(u32) -> bool>> = Global::new(None);

/// What a sleep just ended by a signal was ended by: the interrupt source, or
/// 64 and the pin for a GPIO's (a test's: whose wakes a page has).
#[must_use]
pub fn woken_by() -> Option<u32> {
    let was = irq_save();
    // SAFETY: IRQs are masked (exclusive access to DISPATCH).
    let by = unsafe { (*core::ptr::addr_of!(DISPATCH)).first_signal() };
    irq_restore(was);
    by
}

/// [`sleep_until`]'s nap installed (R779 M2).
pub fn set_idle_hook(h: Option<fn(u32) -> bool>) {
    IDLE_HOOK.with(|x| *x = h);
}

/// Sleeps until OS-timer value `at`, any signal, or `ready()`; another
/// thread's alarm doesn't end it where threads preempt (checked with
/// IRQs masked). The alarm is armed and the tick count taken with IRQs
/// masked, before the sleep: arming the alarm, then calling
/// [`wait_any_signal`] (or [`idle_until_interrupt`]) let an alarm due at
/// once fire in between, unseen, and the sleep lasted until the next
/// interrupt (run, 2026-10-31: the Today image froze 24 s until a key
/// press; the kernel's idle threads had the same gap). Returns at once if
/// `at` has passed. IRQs are enabled on return.
pub fn sleep_until(at: u32, ready: impl Fn() -> bool) {
    ensure_intc();
    let was = irq_save();
    let start = tick_count();
    // SAFETY: written with IRQs masked; read only by the IRQ handler.
    unsafe { core::ptr::addr_of_mut!(ALARM_MODE).write(true) };
    // SAFETY: IRQs masked: the only other writers mask them too.
    let sched = unsafe {
        core::ptr::addr_of_mut!(SLEEP_AT).write(Some(at));
        core::ptr::addr_of!(SCHED_AT).read()
    };
    let now = ticks();
    let first = sooner(at, sched, now);
    let armed = (at.wrapping_sub(now) as i32) > 0 && {
        // noted even if it came too late: a time passed serves nobody
        alarm_is(Some(first));
        ostimer().alarm(first)
    };
    intc().enable(crate::soc::irq::OST1);
    if armed {
        loop {
            // SAFETY: IRQs are masked (exclusive access to DISPATCH).
            let signalled = unsafe { (*core::ptr::addr_of!(DISPATCH)).any_signalled() };
            // its deadline reached ends it too: the alarm's tick can be
            // lost (`sleep_over`, kit os-0035's hang)
            // Another thread's alarm is not this sleep's: with preemption on,
            // that thread has run by now, and this one sleeps on. The film
            // test on the X51v (2026-12-31): 1,677 of the loop's 1,751 sleeps
            // in 20 s were ended by the film's and the sound's alarms, a
            // round of the whole loop each, with nothing for it to do.
            // SAFETY: a plain word, written by main code only.
            let theirs = unsafe { core::ptr::addr_of!(KERNEL_PREEMPT).read_volatile() };
            let ticked = !theirs && tick_count() != start;
            if crate::elapsed::sleep_over(signalled, ready(), ticked, at, ticks()) {
                break;
            }
            // Idle with IRQs masked: a pending one ends it; then it is taken.
            // With the shell's threads on, a nap in the scheduler instead
            // (R779 M2: a less urgent thread runs; any interrupt wakes it).
            let nap = IDLE_HOOK.with(|h| *h);
            if !nap.is_some_and(|n| n(at)) {
                // The alarm written again for the CPU to wait on, unless
                // it has just matched: since it was armed above, a nap's
                // threads, the scheduler and other sleepers have had the
                // timer, and any of them can have left it for a later
                // deadline or none.
                if !ostimer().alarm_met() {
                    // SAFETY: IRQs masked: the only other writers mask them.
                    let sched = unsafe {
                        core::ptr::addr_of_mut!(SLEEP_AT).write(Some(at));
                        core::ptr::addr_of!(SCHED_AT).read()
                    };
                    let first = sooner(at, sched, ticks());
                    ostimer().alarm_surely(first);
                    alarm_is(Some(first));
                }
                idle();
            }
            irq_enable();
            irq_disable();
        }
    }
    // SAFETY: IRQs masked, as above.
    unsafe { core::ptr::addr_of_mut!(SLEEP_AT).write(None) };
    irq_restore(was);
    irq_enable();
}

/// Starts a periodic tick at `hz` on OS timer match 1 and enables IRQs.
/// Requires [`init_mmu`] (for the vectors) first.
pub fn start_tick(hz: u32) {
    let period = TICK_HZ / hz.clamp(1, TICK_HZ);
    // SAFETY: IRQs are still masked; the handler reads these only after the
    // tick interrupt is enabled below.
    unsafe {
        core::ptr::addr_of_mut!(TICK_PERIOD).write(period);
        core::ptr::addr_of_mut!(TICKS).write_volatile(0);
    }
    ensure_intc();
    let was = irq_save();
    alarm_is(None);
    irq_restore(was);
    ostimer().start(period);
    intc().enable(crate::soc::irq::OST1);
    irq_enable();
}

/// Arms a one-shot alarm at OS-timer value `at` (tickless scheduling), or at
/// once if it has passed: an interrupt always comes. IRQs must be enabled
/// for it to wake anything (threads start with them on). When it fires,
/// [`tick_count`] advances, so [`wait_tick`] and [`wait_any_signal`]
/// return. Replaces the periodic tick.
pub fn set_alarm(at: u32) {
    set_alarm_from(at, ticks());
}

/// [`set_alarm`] with the counter just read as `now`: a scheduling point
/// has read it already, and a read takes 846 ns on the X51v. An alarm
/// that serves `at` as it stands is left alone, no register touched.
pub fn set_alarm_from(at: u32, now: u32) {
    ensure_intc();
    // SAFETY: written with IRQs masked (below) before the interrupt it
    // affects is enabled; read only by the IRQ handler.
    let was = irq_save();
    unsafe { core::ptr::addr_of_mut!(ALARM_MODE).write(true) };
    // SAFETY: IRQs masked: the only other writers mask them too.
    let sleep = unsafe {
        core::ptr::addr_of_mut!(SCHED_AT).write(Some(at));
        core::ptr::addr_of!(SLEEP_AT).read()
    };
    let want = sooner(at, sleep, now);
    // SAFETY: IRQs masked, as every writer of it.
    if !crate::elapsed::alarm_serves(unsafe { core::ptr::addr_of!(ALARM_AT).read() }, want, now) {
        ostimer().alarm_surely(want);
        intc().enable(crate::soc::irq::OST1);
        alarm_is(Some(want));
    }
    // Leaves the CPU's IRQ state as it was: this is also called from the
    // preempt hook, which must return with IRQs masked.
    irq_restore(was);
}

/// [`set_alarm_from`] for a caller that has masked IRQs already: an alarm
/// that serves as it stands takes a few words' reads and one write, no call
/// and no question to the controller.
#[inline]
pub fn set_alarm_masked(_: &Masked, at: u32, now: u32) {
    // SAFETY: IRQs masked, as every writer of these words.
    let serves = unsafe {
        core::ptr::addr_of!(ALARM_MODE).read()
            && crate::elapsed::alarm_serves(
                core::ptr::addr_of!(ALARM_AT).read(),
                sooner(at, core::ptr::addr_of!(SLEEP_AT).read(), now),
                now,
            )
    };
    if serves {
        // SAFETY: as above.
        unsafe { core::ptr::addr_of_mut!(SCHED_AT).write(Some(at)) };
    } else {
        set_alarm_from(at, now);
    }
}

/// Whether the tick's interrupt arrives (quality audit C126): a tick
/// started, waited for awake and by the counter, 5 ms at most, and stopped
/// again, IRQs left masked. For a program's start, before anything of its
/// own uses the tick.
pub fn tick_arrives() -> bool {
    start_tick(1000);
    let mut wait = crate::elapsed::Wait::new(ticks(), TICK_HZ / 200);
    let mut came = false;
    while !came && !wait.over(ticks()) {
        came = tick_count() != 0;
    }
    stop_tick();
    irq_disable();
    came
}

/// The tick's interrupt masked at the controller, the tick itself left
/// running: for a test build that loses it on purpose (C126).
pub fn lose_tick_probe() {
    with_dispatch(|_| {
        alarm_is(None);
        intc().disable(crate::soc::irq::OST1);
    });
}

/// Stops the periodic tick (so an idle system sleeps until a real event).
pub fn stop_tick() {
    with_dispatch(|_| {
        alarm_is(None);
        intc().disable(crate::soc::irq::OST1);
        ostimer().stop();
    });
}

/// A function the tick runs after its sample, IRQs masked (Half-Life kit
/// 69: the screen's pump, so a frame's render starts within a tick of the
/// chip having taken the frame, not at the program's next clock read).
/// `None` takes it off. It must be short and must not wait.
pub fn set_tick_hook(f: Option<fn()>) {
    let was = irq_save();
    // SAFETY: IRQs masked: the handler can't read it meanwhile.
    unsafe { core::ptr::addr_of_mut!(TICK_HOOK).write(f) };
    irq_restore(was);
}

/// Ticks since [`start_tick`].
#[inline]
#[must_use]
pub fn tick_count() -> u32 {
    // SAFETY: a single aligned word written only by the IRQ handler.
    unsafe { core::ptr::addr_of!(TICKS).read_volatile() }
}

/// Sleeps (idle mode) until the next tick, then returns the tick count.
pub fn wait_tick() -> u32 {
    let start = tick_count();
    loop {
        // Check-then-idle with IRQs masked, so a tick can't slip in between
        // the check and the idle and leave us asleep.
        irq_disable();
        if tick_count() != start {
            irq_enable();
            return tick_count();
        }
        idle();
        irq_enable();
    }
}
