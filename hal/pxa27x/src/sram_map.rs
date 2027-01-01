//! Who owns which part of the PXA27x's 256 KiB internal SRAM: one table,
//! checked when the code is compiled, as [`crate::dma_map`] is for the DMA
//! channels and `rp-vram-map` for the 2700G's memory (ADR-0006 amendment,
//! the ruling 2026-10-22: a shared layout, not a single owner; backlog CPU
//! C3 and T2).
//!
//! Rule 0: Windows Mobile barely uses the SRAM (Dell's OAL maps it and
//! leaves it; cpu-full-potential.md C3), and Linux's PXA27x port hands it
//! out by a runtime allocator (`sram_alloc`), so who holds what shows only
//! at run time. Ours is fixed and checked by the build: every range has one
//! owner, none overlaps, and each sits where the measurement that justified
//! it put it (page tables at the start: TLB spills 5.2x cheaper; the kept
//! log's two copies 128 KiB apart; upload staging contiguous for DMA, run
//! E1e: 32.2 ms a MiB against 34.8 written straight in).
//!
//! Pure: no hardware access ([`crate::diag::take_sram_range`] hands a range
//! out on the device).

/// The SRAM's size.
pub const SIZE: usize = 256 * 1024;

/// One range's place and owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// Offset from the SRAM's start.
    pub at: usize,
    /// Bytes.
    pub size: usize,
    /// Who uses it.
    pub owner: &'static str,
}

const fn r(at: usize, size: usize, owner: &'static str) -> Range {
    Range { at, size, owner }
}

/// The kernel's first-level table and its busiest second-level tables
/// (ADR-0006 rule 1 and its page-size amendment: a fixed 32 KiB). The
/// first-level table needs 16 KiB alignment: it is at the start.
pub const PAGE_TABLES: Range = r(0x0_0000, 32 * 1024, "page tables (kernel, ADR-0006 rule 1)");
/// Kernel stacks, run queues and the zero buffer (ADR-0006 rules 2-3; not
/// built yet).
pub const KERNEL_LOW: Range = r(
    0x0_8000,
    32 * 1024,
    "kernel stacks and run queues (not built)",
);
/// The kept log's first copy (`rp_hal_x51v::kept::COPIES[0]`).
pub const KEPT_FIRST: Range = r(
    0x1_0000,
    16 * 1024,
    "kept log, first copy (rp_hal_x51v::kept)",
);
/// 2700G upload staging: two 32 KiB halves, one filled by the CPU while
/// DMA sends the other (run E1e). Contiguous, on whole cache lines.
pub const STAGING: Range = r(0x1_4000, 64 * 1024, "2700G upload staging, two halves (T2)");
/// More for the kernel (ADR-0006: stacks, run queues; not built yet).
pub const KERNEL_MID: Range = r(0x2_4000, 48 * 1024, "kernel, more (not built)");
/// The kept log's second copy, 128 KiB after the first.
pub const KEPT_SECOND: Range = r(
    0x3_0000,
    16 * 1024,
    "kept log, second copy (rp_hal_x51v::kept)",
);
/// The pages a program is busiest in, moved here under it while it runs
/// (`rp_kernel_os::room_near`: the film decoder's strip and state).
pub const KERNEL_HIGH: Range = r(0x3_4000, 48 * 1024, "programs' busiest pages (room_near)");

/// The table, in address order.
pub const MAP: [Range; 7] = [
    PAGE_TABLES,
    KERNEL_LOW,
    KEPT_FIRST,
    STAGING,
    KERNEL_MID,
    KEPT_SECOND,
    KERNEL_HIGH,
];

/// Whether the table is sound: in address order, none overlapping, all
/// inside the SRAM, each on whole cache lines (DMA), the page tables on
/// 16 KiB (the first-level table's alignment).
const fn sound() -> bool {
    let mut end = 0;
    let mut i = 0;
    while i < MAP.len() {
        let m = MAP[i];
        if m.size == 0 || m.at < end || !m.at.is_multiple_of(32) || !m.size.is_multiple_of(32) {
            return false;
        }
        end = m.at + m.size;
        i += 1;
    }
    end <= SIZE && PAGE_TABLES.at.is_multiple_of(16 * 1024)
}

const _: () = assert!(
    sound(),
    "SRAM map: ranges out of order, overlapping, past the SRAM or misaligned"
);

/// Where range `r` is in the table (its bit in the taken mask), if listed.
#[must_use]
pub const fn index(range: Range) -> Option<usize> {
    let mut i = 0;
    while i < MAP.len() {
        if MAP[i].at == range.at && MAP[i].size == range.size {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn the_ranges_are_apart_and_in_the_sram() {
        assert!(sound());
        for w in MAP.windows(2) {
            assert!(w[0].at + w[0].size <= w[1].at, "{w:?}");
        }
        let last = MAP[MAP.len() - 1];
        assert!(last.at + last.size <= SIZE);
        // The owner's sums (ADR-0006 amendment): the page tables 32 KiB,
        // staging 64 KiB, the kept log 32 KiB; the rest for the kernel.
        let used: usize = MAP.iter().map(|m| m.size).sum();
        assert_eq!(used, SIZE, "every byte has an owner");
        assert_eq!(KEPT_SECOND.at - KEPT_FIRST.at, 128 * 1024);
        assert_eq!(STAGING.size, 2 * 32 * 1024);
    }

    #[test]
    fn each_range_is_found_by_its_place() {
        for (i, m) in MAP.iter().enumerate() {
            assert_eq!(index(*m), Some(i), "{}", m.owner);
        }
        assert_eq!(index(r(0x100, 32, "not listed")), None);
    }
}
