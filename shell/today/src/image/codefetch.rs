//! What a line of code costs that isn't in the instruction cache, from the
//! main memory and from the PXA270's own (the mixer's unattended run only;
//! `rp_hal_pxa27x::codewalk`).
//!
//! Rule 0: Dell's system leaves the 256 KiB of on-chip memory all but unused
//! and an operating system's textbook puts data there, buffers and stacks.
//! The X51v's own counters say our time goes elsewhere: a film's thread waits
//! 23 % of its cycles for its instructions (2026-12-31), and four of five
//! lines fetched are the system's. Before the busiest of them move there,
//! this says what a line costs in each.

use rp_hal_pxa27x::{codewalk, diag, sram_map};
use rp_hal_x51v::devices::RunLog;
use rp_log_macro::rp_logln;

const WORDS: usize = codewalk::LINE * codewalk::LINES;
const _: () = assert!(sram_map::KERNEL_MID.size == WORDS * 4);

/// Once a run, in the test's own `room` and an unused part of the SRAM.
#[inline(never)]
#[optimize(size)]
pub(super) fn time(room: &mut [u8]) {
    let Some(own) = diag::take_sram_range(sram_map::KERNEL_MID) else {
        return;
    };
    let skip = room.as_ptr().align_offset(32);
    let main = room
        .get_mut(skip..skip + WORDS * 4)
        .and_then(rp_hal_mem::bytes_as_words_mut);
    let Some(main) = main else {
        let _ = rp_logln!(RunLog, "group: code fetch not timed: no room");
        return;
    };
    let all = codewalk::LINES;
    // (512 lines all stay in the cache: the jumps alone)
    let _ = rp_logln!(
        RunLog,
        "group: code fetch: {} ns a line from the main memory, {} from the SRAM; {} and {} with every line in the cache",
        codewalk::time(main, all, 40),
        codewalk::time(own, all, 40),
        codewalk::time(main, 512, 40),
        codewalk::time(own, 512, 40)
    );
}
