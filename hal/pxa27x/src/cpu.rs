//! XScale MMU, cache and TLB control for the kernel's VM (ADR-0008), and
//! recoverable aborts.
//!
//! Cache and TLB operations are the XScale Core Developer's Manual set: the
//! XScale has no "clean and invalidate D line" or "clean entire D-cache"
//! operation, so lines are cleaned then invalidated, and the whole D-cache is
//! cleaned with the manual's method: allocating every line of a reserved,
//! cacheable 32 KiB region (evicting, and so writing back, everything else),
//! then invalidating. Addresses are modified virtual addresses (FCSE).

/// `n` (at least 1) dependent multiplies by `k`, each using the product
/// before (`mul` then `mov`), returning the last: timed over many, the time
/// a multiply by `k` holds the next instruction that needs its result. The
/// XScale ends a multiply early when its `Rs` operand (`k` here) has few
/// significant bits ([Intel] claim, Core Developer's Manual; measured by
/// `rp-probe`'s `mul_chain_*` rows). An odd `k` keeps an odd `x` odd, so the
/// chain never collapses to 0.
#[inline(never)]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn mul_chain(n: u32, k: u32, x: u32) -> u32 {
    let mut x = x;
    let mut n = n.max(1);
    // SAFETY: arithmetic on registers only; `t` is an `out` operand, so it
    // never shares a register with `x` (MUL's Rd and Rm must differ on
    // ARMv5) or `k`.
    unsafe {
        core::arch::asm!(
            "2:",
            "mul {t}, {x}, {k}",
            "mov {x}, {t}",
            "subs {n}, {n}, #1",
            "bne 2b",
            t = out(reg) _,
            x = inout(reg) x,
            k = in(reg) k,
            n = inout(reg) n,
            options(nomem, nostack),
        );
    }
    let _ = n;
    x
}

/// Straight-line code made in RAM, for measuring the I-cache (the
/// performance gate's V1): a run of moves of a register to itself, then the
/// return. Nothing else can be put in it, so running it is safe.
pub struct StraightCode<'a>(&'a mut [u32]);

impl<'a> StraightCode<'a> {
    /// The code made in `buf` and brought to where fetches see it: the
    /// D-cache written back, the I-cache and branch targets discarded.
    /// `None` when `buf` is empty or not on a cache line.
    #[must_use]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
    pub fn new(buf: &'a mut [u32]) -> Option<Self> {
        const NOP: u32 = 0xE1A0_0000; // mov r0, r0
        const RETURN: u32 = 0xE12F_FF1E; // bx lr
        let at = buf.as_ptr() as u32;
        if at & (LINE - 1) != 0 {
            return None;
        }
        buf.fill(NOP);
        *buf.last_mut()? = RETURN;
        clean_range(at, 4 * buf.len() as u32);
        // SAFETY: cache maintenance only: the I-cache and the branch
        // targets are fetched again from memory.
        unsafe {
            core::arch::asm!("mcr p15, 0, {z}, c7, c5, 0", z = in(reg) 0u32, options(nostack));
        }
        cpwait();
        Some(Self(buf))
    }

    /// Runs it once.
    #[inline(never)]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
    pub fn run(&self) {
        // SAFETY: `new` filled the borrowed words with whole ARM
        // instructions that change nothing and end by returning, and made
        // them visible to fetches; nothing can write them since.
        unsafe {
            let f: extern "C" fn() = core::mem::transmute(self.0.as_ptr());
            f();
        }
    }
}

/// D-cache line size.
pub const LINE: u32 = 32;
/// D-cache size (32-way, 32 sets of 32-byte lines).
pub const DCACHE_SIZE: u32 = 32 * 1024;
/// The reserved region the whole-cache clean allocates lines in: the last
/// 32 KiB of the high vectors' MiB (`mmu::HIGH_PHYS`), kept free by
/// `boot/link.x` (R208: 0xA80F8000 until 2026-12-01).
pub const CLEAN_REGION: u32 = 0xA85F_8000;

/// CPWAIT: makes a CP15 change take effect before the next instruction.
#[inline(always)]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
fn cpwait() {
    // SAFETY: reads a CP15 register and waits on it; no state changes.
    unsafe {
        core::arch::asm!(
            "mrc p15, 0, {t}, c2, c0, 0",
            "mov {t}, {t}",
            "sub pc, pc, #4",
            t = out(reg) _,
            options(nostack)
        );
    }
}

/// Writes back and discards the D-cache lines, and discards the I-cache
/// lines, of `mva..mva + len`.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn clean_invalidate_range(mva: u32, len: u32) {
    let mut line = mva & !(LINE - 1);
    let end = mva.saturating_add(len);
    while line < end {
        // SAFETY: cache maintenance by address has no effect on program
        // state other than making memory (not cache) hold the data.
        unsafe {
            core::arch::asm!(
                "mcr p15, 0, {a}, c7, c10, 1", // clean D line
                "mcr p15, 0, {a}, c7, c6, 1",  // invalidate D line
                "mcr p15, 0, {a}, c7, c5, 1",  // invalidate I line
                a = in(reg) line,
                options(nostack)
            );
        }
        line += LINE;
    }
    drain_write_buffer();
}

/// Discards the D-cache lines of `mva..mva + len` without writing them back,
/// after a device wrote that memory (Linux's `dma_unmap` for a device's
/// writes does the same on ARM): a dirty line would otherwise overwrite
/// what the device wrote. A line the range covers only in part is written
/// back first (its other bytes may be the caller's newer data), as Linux
/// does at the edges.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn invalidate_range(mva: u32, len: u32) {
    let end = mva.saturating_add(len);
    let mut line = mva & !(LINE - 1);
    while line < end {
        let whole = line >= mva && line.saturating_add(LINE) <= end;
        // SAFETY: a whole line's bytes are the range's, which the device
        // has just written to memory; a partial line is cleaned first, so
        // nothing outside the range is lost.
        unsafe {
            if !whole {
                core::arch::asm!("mcr p15, 0, {}, c7, c10, 1", in(reg) line, options(nostack));
            }
            core::arch::asm!("mcr p15, 0, {}, c7, c6, 1", in(reg) line, options(nostack));
        }
        line += LINE;
    }
    drain_write_buffer();
}

/// Writes back (without discarding) the D-cache lines of `va..va + len`:
/// for memory the kernel wrote through one address that the MMU or another
/// address will read.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn clean_range(va: u32, len: u32) {
    let mut line = va & !(LINE - 1);
    let end = va.saturating_add(len);
    while line < end {
        // SAFETY: as in `clean_invalidate_range`.
        unsafe { core::arch::asm!("mcr p15, 0, {}, c7, c10, 1", in(reg) line, options(nostack)) };
        line += LINE;
    }
    drain_write_buffer();
}

/// Writes back and discards the whole D-cache, and discards the I-cache and
/// branch target buffer.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn clean_invalidate_all() {
    let mut line = CLEAN_REGION;
    while line < CLEAN_REGION + DCACHE_SIZE {
        // SAFETY: line allocate claims a cache line for the reserved region
        // without reading memory, evicting (writing back) whatever it held.
        // The region is never used for data, so its own lines are junk and
        // are discarded by the invalidate below.
        unsafe { core::arch::asm!("mcr p15, 0, {}, c7, c2, 5", in(reg) line, options(nostack)) };
        line += LINE;
    }
    // SAFETY: everything dirty has been written back; invalidating loses
    // nothing.
    unsafe {
        core::arch::asm!(
            "mov {t}, #0",
            "mcr p15, 0, {t}, c7, c10, 4", // drain write buffer
            "mcr p15, 0, {t}, c7, c6, 0",  // invalidate D-cache
            "mcr p15, 0, {t}, c7, c5, 0",  // invalidate I-cache and BTB
            t = out(reg) _,
            options(nostack)
        );
    }
    cpwait();
}

/// Waits for buffered writes to reach memory.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn drain_write_buffer() {
    // SAFETY: draining the write buffer only waits.
    unsafe { core::arch::asm!("mcr p15, 0, {}, c7, c10, 4", in(reg) 0u32, options(nostack)) };
}

/// Discards the instruction and data TLB entries for `mva`.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn invalidate_tlb_entry(mva: u32) {
    // SAFETY: TLB entries are refetched from the page tables on demand.
    unsafe {
        core::arch::asm!(
            "mcr p15, 0, {a}, c8, c5, 1", // I TLB entry
            "mcr p15, 0, {a}, c8, c6, 1", // D TLB entry
            a = in(reg) mva,
            options(nostack)
        );
    }
    cpwait();
}

/// Translates `mva` and locks its entry in the D-TLB, so it never misses
/// (the CPU gate's C4: TLB lock-down). The entry is discarded first, as a
/// lock of an address the TLB already holds would hold it twice. Locked
/// entries leave fewer for the rest; [`unlock_dtlb`] frees them all.
/// The encoding (`c10, c8, 0`), recalled from Intel's XScale core manual,
/// is **verified on the X51v** (rp-probe pages run 3, 2026-10-22,
/// `probe-0070`: 16 of 64 thrashing pages locked, the D-TLB's misses fell
/// from 4,224 to 3,264 a pass; docs/hw/cpu.md). Dell's kernel never locks.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn lock_dtlb(mva: u32) {
    // SAFETY: TLB maintenance only: the locked entry is a translation of
    // the live tables, as a walk would load; no memory is touched but the
    // walk's own reads.
    unsafe {
        core::arch::asm!(
            "mcr p15, 0, {a}, c8, c6, 1",  // discard the D TLB entry
            "mcr p15, 0, {a}, c10, c8, 0", // translate and lock it
            a = in(reg) mva,
            options(nostack)
        );
    }
    cpwait();
}

/// Fetches the I-cache line holding `mva` and locks it there (CP15 c9, c1,
/// 0; Intel's XScale core manual, "locking instructions in the
/// instruction cache": a set holds at most 28 locked lines of its 32, and
/// a lock past that is not taken). The line must hold code that won't
/// change while locked: [`unlock_icache`] before any code is loaded.
/// R324 run 92 (2026-11-18): the cascade's heavy frames lose 44.5% of
/// their cycles to the I-cache. A claim until the X51v's counters show
/// the locked code's stalls gone.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn lock_icache_line(mva: u32) {
    // SAFETY: cache maintenance only: the line is fetched from memory as
    // an ordinary miss would, and kept.
    unsafe {
        core::arch::asm!(
            "mcr p15, 0, {a}, c9, c1, 0",
            a = in(reg) mva & !(LINE - 1),
            options(nostack)
        );
    }
    cpwait();
}

/// Unlocks every locked I-cache line ([`lock_icache_line`]) and discards
/// the I-cache and the branch target buffer, so nothing locked outlives
/// the code it held.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn unlock_icache() {
    // SAFETY: cache maintenance only; the discarded lines are fetched
    // again from memory.
    unsafe {
        core::arch::asm!(
            "mcr p15, 0, {z}, c9, c1, 1", // unlock the I-cache
            "mcr p15, 0, {z}, c7, c5, 0", // invalidate the I-cache and BTB
            z = in(reg) 0u32,
            options(nostack)
        );
    }
    cpwait();
}

/// Unlocks every locked D-TLB entry ([`lock_dtlb`]; the same caveat).
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn unlock_dtlb() {
    // SAFETY: TLB maintenance only; unlocked entries are replaced as
    // ordinary ones.
    unsafe { core::arch::asm!("mcr p15, 0, {}, c10, c8, 1", in(reg) 0u32, options(nostack)) };
    cpwait();
}

/// Discards every TLB entry.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn invalidate_tlb_all() {
    // SAFETY: as in `invalidate_tlb_entry`.
    unsafe { core::arch::asm!("mcr p15, 0, {}, c8, c7, 0", in(reg) 0u32, options(nostack)) };
    cpwait();
}

/// Makes the MMU use the first-level table at physical `table` (16 KiB
/// aligned). The caller must have written the table back to memory
/// ([`clean_range`]) and it must map the code running now at its current
/// address.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn switch_table(table: u32) {
    assert!(
        table.is_multiple_of(16 * 1024),
        "L1 tables are 16 KiB aligned"
    );
    // SAFETY: per the contract above, the new table maps the running code
    // identically, so execution continues; stale TLB entries are discarded.
    unsafe {
        core::arch::asm!(
            "mcr p15, 0, {z}, c7, c10, 4", // drain write buffer
            "mcr p15, 0, {t}, c2, c0, 0",  // TTB
            "mcr p15, 0, {z}, c8, c7, 0",  // invalidate TLBs
            t = in(reg) table,
            z = in(reg) 0u32,
            options(nostack)
        );
    }
    cpwait();
}

/// The Domain Access Control Register.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
#[must_use]
pub fn dacr() -> u32 {
    let v: u32;
    // SAFETY: reads a CP15 register; no state changes.
    unsafe { core::arch::asm!("mrc p15, 0, {}, c3, c0, 0", out(reg) v, options(nomem, nostack)) };
    v
}

/// Sets the Domain Access Control Register.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn set_dacr(dacr: u32) {
    // SAFETY: changes which domains are accessible; the caller's own code and
    // stack are in domain 0, which RetroPane always keeps accessible.
    unsafe { core::arch::asm!("mcr p15, 0, {}, c3, c0, 0", in(reg) dacr, options(nostack)) };
    cpwait();
}

/// Sets the FCSE process ID (0-127): addresses below 32 MiB now mean slot
/// `pid`. No cache or TLB maintenance is needed: that's the point of FCSE.
///
/// # Panics
/// If `pid` is 128 or more.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn set_pid(pid: u32) {
    assert!(pid < 128, "the FCSE PID is 7 bits");
    // SAFETY: the running kernel lives above 32 MiB, so relocating the bottom
    // slot doesn't move it.
    unsafe { core::arch::asm!("mcr p15, 0, {}, c13, c0, 0", in(reg) pid << 25, options(nostack)) };
    cpwait();
}

/// Reads the Fault Status and Fault Address registers (after a data abort).
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn fault_registers() -> (u32, u32) {
    let (fsr, far): (u32, u32);
    // SAFETY: reading FSR and FAR has no side effects.
    unsafe {
        core::arch::asm!(
            "mrc p15, 0, {s}, c5, c0, 0",
            "mrc p15, 0, {a}, c6, c0, 0",
            s = out(reg) fsr,
            a = out(reg) far,
            options(nostack, nomem)
        );
    }
    (fsr, far)
}

/// Writes `value` to `addr` with a plain store: for kernel self-tests that
/// touch memory through the page tables (it may fault, and the abort handler
/// decides what happens).
pub fn poke(addr: usize, value: u32) {
    // SAFETY: test-only access through the MMU: the store either hits mapped
    // writable memory the caller owns, or aborts into the abort handler.
    unsafe { (addr as *mut u32).write_volatile(value) }
}
