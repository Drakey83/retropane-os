//! Game Mode's test game (G7a, docs/design/game-mode-build.md G7): the
//! kernel starts it as Game Mode's one program, in user mode, while Full
//! Mode's processes are frozen, and it checks each thing the kernel gives a
//! game in place of what the bare test image did privileged:
//!
//! 1. **The large region:** every megabyte at `LARGE_SECTIONS` in
//!    sections (4 MiB at first; since O4c-5 as many as the board page
//!    says), each written and read back.
//! 2. **The clock:** the OS timer's counter through its read-only window.
//! 3. **Cache calls:** 256 write-buffer drains timed (the system call's
//!    cost on its own).
//! 4. **DMA:** 64 KiB copied by the game's channel from one large-region
//!    buffer to another, the source across a megabyte edge (two sections,
//!    rarely one physical run, so the kernel splits a descriptor), the chain
//!    named in the game's own addresses; the channel's status read through
//!    the controller's read-only window; every word checked.
//! 5. **Refusals:** a chain naming the kernel's memory, a channel the game
//!    doesn't hold, a cache call on memory not its own and an unknown
//!    operation are each refused.
//!
//! G7a-2 adds: the media unit, a timed sleep and the I-cache lock (first
//! batch); a second thread (the screen pump's stand-in: it counts 1 ms
//! sleeps while the first thread works, and is left running for the kernel
//! to end), the clock profiles (left on the long CS3 tier for the kernel to
//! put back), write-allocate sections (left on), and the profiler (timer
//! samples drained into the large region and checked; the event sampler's
//! refusal only, R391); each with refusals.
//!
//! O4c-5 adds the port runner's grants (the shell starts the probe with
//! them, its large region sized by the memory free): the board page (the
//! region's length, every megabyte of it written, the image area's tail
//! first), the run log (`SYS_LOG`), the bulk chain (`SYS_DMA_CHAIN`) on the
//! 2700G feed's channel, a copy out of the 2700G's memory named by its
//! physical address, the audio's ring started and stopped by the kernel
//! (`SYS_DMA_CTL`), and each one's refusals.
//!
//! O4c-7 adds the 2700G left as a game leaves it: every word of its memory
//! written, the graphics plane pointed elsewhere, the gamma table and the
//! chip's clock changed, for the shell to put back.
//!
//! It reports (`SYS_REPORT`): the failed checks (a bit each), the drains'
//! time, the copy's time (OS timer ticks, 3.25 MHz; the profile's samples
//! in its top half) and the descriptors the channel ran with the refusals
//! seen and the sleep's time; the kernel then ends it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// The large region's first part the checks use (the kernel maps at
/// least this; the board page says how much).
pub const LARGE_LEN: usize = 4 << 20;
/// The 2700G feed's channel (`dma_map::UDC`): the bulk chain's.
pub const FEED: u32 = 3;
/// The audio's channel (`dma_map::AUDIO`): the ring's.
pub const AUDIO: u32 = 1;
/// The bulk chain's copy target: 64 KiB in the third megabyte.
pub const CHAIN_DST: usize = 0x2A_0000;
/// The 2700G memory read's target in the large region (4 KiB).
pub const VRAM_DST: usize = 0x2B_0000;
/// The 2700G memory read's source: its last megabyte (physical).
pub const VRAM_SRC: u32 = 0x0CF0_0000;
/// The audio ring: 44 KiB (the mixer's, `DMA_RING_BYTES`) at 2.75 MiB.
pub const RING_AT: usize = 0x2C_0000;
/// Its length.
pub const RING_LEN: u32 = 11 * 4096;
/// The I2S controller's sample FIFO (`SADR`, physical).
pub const I2S_FIFO: u32 = 0x4040_0080;
/// The line the probe logs (the emulator check looks for it).
pub const LOG_LINE: &[u8] = b"probe: the run log takes a game's line\n";
/// What it logs of an old program's calls, in an OS built with old programs
/// and in one without.
pub const HOST_ONLY_LINE: &[u8] = b"probe: every old-program call refused but the first\n";
/// See [`HOST_ONLY_LINE`].
pub const NO_HOST_LINE: &[u8] = b"probe: every old-program call refused, the first too\n";
/// How many seconds it stays open once its checks are done: the last byte.
/// 0 as built; `emu-game --swap` writes its own in the copy it puts on the
/// card, to change that card while the game runs (without it the game was
/// over in 0.1 s, before the card moved: 2026-12-25).
pub static HOLD: [u8; 8] = *b"HOLD-S:\0";
/// [`HOLD`]'s bit for a game that stops answering (`emu-game --hang`, R482):
/// it says its save is on the card, then spins with no system call.
pub const HANG: u8 = 0x80;
/// The line it logs as it begins to wait.
pub const HOLD_LINE: &[u8] = b"probe: held open\n";
/// The DMA channel the kernel grants it (`dma_map::SD`, the runner's card
/// channel: in Game Mode the game holds the card).
pub const CHANNEL: u32 = 0;
/// The copy's length: 64 KiB (16 descriptors of 4 KiB).
pub const COPY_LEN: usize = 64 * 1024;
/// Its source: 32 KiB short of the first megabyte edge.
pub const COPY_SRC: usize = (1 << 20) - 32 * 1024;
/// Its target, in the third megabyte.
pub const COPY_DST: usize = 0x28_0000;
// The copy crosses one megabyte edge, its target after it, both inside
// the region, in 16 descriptors of 4 KiB.
const _: () = assert!(
    COPY_SRC < 1 << 20
        && COPY_SRC + COPY_LEN > 1 << 20
        && COPY_DST >= COPY_SRC + COPY_LEN
        && COPY_DST + COPY_LEN <= LARGE_LEN
        && COPY_LEN / 4096 == 16
);
/// Drains timed.
pub const DRAINS: u32 = 256;
/// Step 16's word over all of the 2700G's memory (two magenta pixels: a
/// screen the shell didn't put back shows plainly).
pub const SCRIBBLE: u32 = 0xF81F_F81F;
/// The 2700G's registers in its register grant (`MBX_REG_OFFSET` past
/// CS3, the grant from `0x0FF0_0000`).
pub const MBX_REGS_AT: u32 = 0x000E_0000;
/// The graphics plane's start (`rp_drv_mbx_display::reg::GSCADR`).
pub const GSCADR: usize = 0x2060;
/// The gamma table (`reg::GFXGAM0`).
pub const GFXGAM0: usize = 0x2250;
/// The chip's clock (`clock::MBXCLK`).
pub const MBXCLK: usize = 0x054;

/// Check bits in the report's first word: a large-region word read back
/// wrong.
pub const FAIL_LARGE: u32 = 1 << 0;
/// The OS timer didn't move.
pub const FAIL_CLOCK: u32 = 1 << 1;
/// A drain call failed.
pub const FAIL_DRAIN: u32 = 1 << 2;
/// The kernel refused the copy's chain.
pub const FAIL_DMA_START: u32 = 1 << 3;
/// The channel stopped on a bus error or not within 0.1 s.
pub const FAIL_DMA_DONE: u32 = 1 << 4;
/// A copied word differs.
pub const FAIL_DMA_DATA: u32 = 1 << 5;
/// A refusal didn't come.
pub const FAIL_REFUSALS: u32 = 1 << 6;
/// A cache call on the game's own memory failed.
pub const FAIL_CACHE: u32 = 1 << 7;
/// The media unit's register didn't read back what was written.
pub const FAIL_MEDIA: u32 = 1 << 8;
/// A 10 ms sleep was refused, or took under 10 ms or over 110 ms.
pub const FAIL_SLEEP: u32 = 1 << 9;
/// Locking or unlocking its own code in the I-cache was refused.
pub const FAIL_ICACHE: u32 = 1 << 10;
/// The sleep: 10 ms of the OS timer's 3.25 MHz.
pub const SLEEP_TICKS: u32 = 32_500;
/// The code locked: 256 bytes from the entry.
pub const LOCK_LEN: u32 = 256;
/// The second thread didn't start, or counted fewer than
/// [`PUMPS_LEAST`] sleeps while the first spun for [`SPIN_TICKS`].
pub const FAIL_THREAD: u32 = 1 << 11;
/// A clock profile didn't give its core clock.
pub const FAIL_CLOCK_PROFILE: u32 = 1 << 12;
/// The large region's sections weren't all switched, or a word read back
/// wrong under write-allocate.
pub const FAIL_LARGE_CACHE: u32 = 1 << 13;
/// The profiler didn't start, drain, stop, or its samples aren't PCs.
pub const FAIL_PROFILE: u32 = 1 << 14;
/// The board page's length isn't whole megabytes of at least
/// [`LARGE_LEN`].
pub const FAIL_BOARD: u32 = 1 << 15;
/// A line of its own memory wasn't taken by the run log.
pub const FAIL_LOG: u32 = 1 << 16;
/// The bulk chain was refused, didn't finish, or copied wrong (the large
/// region's copy, or the 2700G memory's read).
pub const FAIL_CHAIN: u32 = 1 << 17;
/// The audio's ring didn't start, give its base, or stop.
pub const FAIL_RING: u32 = 1 << 18;
/// The O4c-5 refusals expected.
pub const REFUSALS_O4C: u32 = 7;
/// The second thread's sleep: 1 ms.
pub const PUMP_TICKS: u32 = 3_250;
/// The first thread's spin with no system call: 20 ms.
pub const SPIN_TICKS: u32 = 65_000;
/// Sleeps the second thread must count meanwhile (20 at best).
pub const PUMPS_LEAST: u32 = 5;
/// The profile's buffer in the large region: 64 KiB at 3 MiB.
pub const PROFILE_AT: usize = 0x30_0000;
/// Its length.
pub const PROFILE_LEN: usize = 64 * 1024;
/// The second thread's count: a word at 3.5 MiB in the large region.
pub const PUMPS_AT: usize = 0x38_0000;
/// The word that stops the second thread too ([`HANG`]).
pub const HANG_AT: usize = PUMPS_AT + 4;
/// What it is then.
pub const HANG_WORD: u32 = 0x4841_4E47;
/// The timer profile's rate (Hz).
pub const PROFILE_HZ: u32 = 2_000;
/// Refusals expected.
pub const REFUSALS: u32 = 14;

/// The word the copy's source holds at byte `off`.
#[must_use]
pub const fn pattern(off: usize) -> u32 {
    (off as u32).wrapping_mul(0x9E37_79B1) ^ 0x6A4D_0001
}

/// `DCMD` for a memory-to-memory piece of `len` bytes: both addresses
/// increment, 32-byte bursts, word width.
#[must_use]
pub const fn copy_cmd(len: u32) -> u32 {
    1 << 31 | 1 << 30 | 3 << 16 | 3 << 14 | len
}

/// `DCSR`'s stop state: the channel ran its chain to the end.
pub const DCSR_STOPSTATE: u32 = 1 << 3;
/// `DCSR`'s bus error.
pub const DCSR_BUSERR: u32 = 1 << 0;

#[cfg(target_os = "none")]
mod game {
    use super::*;
    use rp_hal_api::RegisterBus;
    use rp_hal_user::{
        BOARD_LARGE_WORD, CLOCK_GAME, CLOCK_GPU_MOVING, CLOCK_QUIET, DMA_RING_BASE, DMA_RING_START,
        DMA_RING_STOP, Device, DmaDesc, FAULT_READ, ICACHE_LOCK_MOST, LARGE_SECTIONS, LOG_MOST,
        Large, PROFILE_DRAIN, PROFILE_EVENT, PROFILE_STOP, PROFILE_TIMER, PROGRAM_FAULTS,
        PROGRAM_TIME, Window, board_word, cache, clock, dma, dma_chain, dma_ctl, grants, icache,
        is_err, large_cache, log, log_at, media_roundtrip, profile, program, report, sleep, thread,
    };

    /// The second thread: the screen pump's stand-in, a 1 ms sleep and a
    /// count in the large region's word at [`PUMPS_AT`] (it alone writes
    /// it; the target has no atomics, and a volatile word is all two
    /// threads need for one writer), for ever (the kernel ends it with the
    /// game).
    extern "C" fn pump(_: u32) -> ! {
        let mut big = Large::new(LARGE_LEN);
        loop {
            if sleep(PUMP_TICKS) == 0 {
                big.write(PUMPS_AT, big.read(PUMPS_AT) + 1);
            }
            // (the whole game stops answering: `HANG`)
            while big.read(HANG_AT) == HANG_WORD {}
        }
    }

    rp_hal_user::entry!(main);

    const OSCR: usize = 0x10;

    fn main(start: u32, _: u32, _: u32, _: u32) -> ! {
        let mut fail = 0;
        let mut ost = Window::of(Device::Ost);
        let mut status = Window::of(Device::DmaStatus);
        // Started by the OS (the port runner's grants: checks 0 and 12-16)
        // or by the test kernel (G7a's checks only; reading the board page
        // there is a fault, the game's end: boot_kernel, 2026-12-05).
        let os = start != rp_hal_user::START_TEST_KERNEL;
        // 0. The board page: the region's length, as the kernel sized it.
        let mapped = if os {
            board_word(BOARD_LARGE_WORD) as usize
        } else {
            LARGE_LEN
        };
        let region = if mapped >= LARGE_LEN && mapped.is_multiple_of(1 << 20) {
            mapped
        } else {
            fail |= FAIL_BOARD;
            LARGE_LEN
        };
        let mut big = Large::new(region);

        // 1. The large region, every megabyte (the image area's tail
        // first, then the kernel's sections).
        for mb in 0..region >> 20 {
            for off in [0, 0x4_0004, 0xF_FFFC] {
                let at = (mb << 20) + off;
                big.write(at, 0x1A26_0000 + at as u32);
                if big.read(at) != 0x1A26_0000 + at as u32 {
                    fail |= FAIL_LARGE;
                }
            }
        }

        // 1b. The second thread, running from here to the end.
        big.write(PUMPS_AT, 0);
        big.write(HANG_AT, 0);
        if thread(pump, 0) != 0 {
            fail |= FAIL_THREAD;
        }

        // 2. The clock moves.
        let t0 = ost.read32(OSCR);
        let mut spins = 0u32;
        while ost.read32(OSCR) == t0 && spins < 100_000 {
            spins += 1;
        }
        if spins == 100_000 {
            fail |= FAIL_CLOCK;
        }

        // 3. Drains.
        let t0 = ost.read32(OSCR);
        for _ in 0..DRAINS {
            if cache(3, 0, 0) != 0 {
                fail |= FAIL_DRAIN;
            }
        }
        let drains = ost.read32(OSCR).wrapping_sub(t0);

        // 4. DMA: the source filled, the target cleared, both made memory's.
        for off in (0..COPY_LEN).step_by(4) {
            big.write(COPY_SRC + off, pattern(off));
            big.write(COPY_DST + off, 0);
        }
        let len = COPY_LEN as u32;
        if cache(0, big.addr(COPY_SRC), len) != 0 || cache(2, big.addr(COPY_DST), len) != 0 {
            fail |= FAIL_CACHE;
        }
        let mut chain = [DmaDesc::default(); COPY_LEN / 4096];
        for (k, d) in chain.iter_mut().enumerate() {
            *d = DmaDesc {
                src: big.addr(COPY_SRC + k * 4096),
                dst: big.addr(COPY_DST + k * 4096),
                cmd: copy_cmd(4096),
            };
        }
        let t0 = ost.read32(OSCR);
        let ran = dma(CHANNEL, &chain);
        let mut copy = 0;
        if is_err(ran) {
            fail |= FAIL_DMA_START;
        } else {
            // At most ~0.1 s (325,000 ticks).
            loop {
                let s = status.read32(4 * CHANNEL as usize);
                copy = ost.read32(OSCR).wrapping_sub(t0);
                if s & DCSR_BUSERR != 0 || copy > 325_000 {
                    fail |= FAIL_DMA_DONE;
                    break;
                }
                if s & DCSR_STOPSTATE != 0 {
                    break;
                }
            }
            if cache(1, big.addr(COPY_DST), len) != 0 {
                fail |= FAIL_CACHE;
            }
            for off in (0..COPY_LEN).step_by(4) {
                if big.read(COPY_DST + off) != pattern(off) {
                    fail |= FAIL_DMA_DATA;
                }
            }
        }

        // This game's entry, for the I-cache lock.
        let code = main as fn(u32, u32, u32, u32) -> ! as usize as u32;

        // 5. Refusals: nothing started, an error each.
        let mut refused = 0;
        let kernel = [DmaDesc {
            src: big.addr(COPY_SRC),
            dst: 0xA800_8000,
            cmd: copy_cmd(64),
        }];
        refused += u32::from(is_err(dma(CHANNEL, &kernel)));
        refused += u32::from(is_err(dma(CHANNEL + 5, &chain[..1])));
        refused += u32::from(is_err(cache(0, 0xA800_8000, 64)));
        refused += u32::from(is_err(cache(7, big.addr(0), 64)));
        refused += u32::from(is_err(sleep(0)));
        refused += u32::from(is_err(sleep(3_250_001)));
        refused += u32::from(is_err(icache(0, 0xA800_8000, 64)));
        refused += u32::from(is_err(icache(0, code, ICACHE_LOCK_MOST + 32)));
        refused += u32::from(is_err(thread(pump, 0))); // a third thread
        refused += u32::from(is_err(clock(4)));
        refused += u32::from(is_err(profile(
            PROFILE_TIMER,
            big.addr(PROFILE_AT),
            4096,
            5,
        )));
        refused += u32::from(is_err(profile(PROFILE_TIMER, 0x10_0000, 4096, 1_000)));
        refused += u32::from(is_err(profile(
            PROFILE_EVENT,
            big.addr(PROFILE_AT),
            4096,
            1_000,
        )));
        refused += u32::from(is_err(profile(PROFILE_DRAIN, 0, 0, 0))); // not started
        if refused != REFUSALS {
            fail |= FAIL_REFUSALS;
        }
        // 6. The media unit: its first use traps once into the kernel,
        // which lends it to this thread; the value comes back.
        for v in [0x5A5A_1234, 0x0F1E_2D3C] {
            if media_roundtrip(v) != v {
                fail |= FAIL_MEDIA;
            }
        }

        // 7. A timed sleep (the screen pump's wait).
        let t0 = ost.read32(OSCR);
        let slept = if sleep(SLEEP_TICKS) == 0 {
            ost.read32(OSCR).wrapping_sub(t0)
        } else {
            0
        };
        if !(SLEEP_TICKS..SLEEP_TICKS + 325_000).contains(&slept) {
            fail |= FAIL_SLEEP;
        }
        // The media unit's value survives the sleep (other threads ran).
        if media_roundtrip(0x0F1E_2D3C) != 0x0F1E_2D3C {
            fail |= FAIL_MEDIA;
        }

        // 8. Its own code locked in the I-cache, then unlocked.
        if icache(0, code, LOCK_LEN) != 0 || icache(1, 0, 0) != 0 {
            fail |= FAIL_ICACHE;
        }

        // 9. Clock profiles: 208, the game's (624 MHz, or the session's
        // point if it ran slower: the kernel checks which), then that with
        // CS3's long tier, left there for the kernel to put back.
        let quiet = clock(CLOCK_QUIET);
        let game = clock(CLOCK_GAME);
        if quiet != 208_000
            || !(208_000..=624_000).contains(&game)
            || clock(CLOCK_GPU_MOVING) != game
        {
            fail |= FAIL_CLOCK_PROFILE;
        }

        // 10. Write-allocate: on, off, on (left on), the whole region
        // each time (sections and pages); the region's words still read
        // back.
        for on in [true, false, true] {
            if large_cache(on) != (region >> 20) as u32 {
                fail |= FAIL_LARGE_CACHE;
            }
        }
        for mb in 0..region >> 20 {
            let at = (mb << 20) + 0x8_0000;
            big.write(at, 0x3A11_0C00 + mb as u32);
            if big.read(at) != 0x3A11_0C00 + mb as u32 {
                fail |= FAIL_LARGE_CACHE;
            }
        }

        // 11. The profiler on the timer while this thread spins with no
        // call (the second thread pre-empting it at each of its sleeps),
        // drained, then stopped; every sample a PC, some in this game's
        // code. (The event sampler isn't started here: the emulator's
        // fork traps on its write to PMN3, R391; its refusal is checked
        // above, its run is G7d's, on the X51v.)
        let at = big.addr(PROFILE_AT);
        if profile(PROFILE_TIMER, at, PROFILE_LEN as u32, PROFILE_HZ) != 0 {
            fail |= FAIL_PROFILE;
        }
        let before = big.read(PUMPS_AT);
        let t0 = ost.read32(OSCR);
        while ost.read32(OSCR).wrapping_sub(t0) < SPIN_TICKS {}
        let pumps = big.read(PUMPS_AT).wrapping_sub(before);
        if pumps < PUMPS_LEAST {
            fail |= FAIL_THREAD;
        }
        let drained = profile(PROFILE_DRAIN, 0, 0, 0);
        let samples = profile(PROFILE_STOP, 0, 0, 0);
        let mut ours = 0;
        if is_err(drained) || is_err(samples) || drained == 0 || samples < drained {
            fail |= FAIL_PROFILE;
        } else {
            for k in 0..samples.min((PROFILE_LEN / 8) as u32) as usize {
                let pc = big.read(PROFILE_AT + k * 8);
                if pc == 0 {
                    fail |= FAIL_PROFILE;
                }
                ours += u32::from(pc < 0x0200_0000);
            }
            if ours == 0 {
                fail |= FAIL_PROFILE;
            }
        }

        if os {
            // 12. The run log: a line of its own memory (the emulator check
            // finds it), then its refusals below.
            log(LOG_LINE);
            if log_at(LOG_LINE.as_ptr() as u32, LOG_LINE.len() as u32) != 0 {
                fail |= FAIL_LOG;
            }

            // 13. The bulk chain on the feed's channel: the same 64 KiB copy in
            // the controller's own form (four words a descriptor), then a page
            // of the 2700G's memory named by its physical address, read into
            // the region and compared with the same page through its grant.
            for off in (0..COPY_LEN).step_by(4) {
                big.write(CHAIN_DST + off, 0);
            }
            let n = (COPY_LEN / 4096) as u32;
            if cache(2, big.addr(CHAIN_DST), COPY_LEN as u32) != 0
                || cache(2, big.addr(VRAM_DST), 4096) != 0
            {
                fail |= FAIL_CACHE;
            }
            let mut words = [[0u32; 4]; COPY_LEN / 4096 + 1];
            for (k, d) in words.iter_mut().take(n as usize).enumerate() {
                *d = [
                    0,
                    big.addr(COPY_SRC + k * 4096),
                    big.addr(CHAIN_DST + k * 4096),
                    copy_cmd(4096),
                ];
            }
            words[n as usize] = [0, VRAM_SRC, big.addr(VRAM_DST), copy_cmd(4096)];
            let ran = dma_chain(FEED, words.as_ptr().cast(), n + 1);
            if is_err(ran) || ran < n + 1 {
                fail |= FAIL_CHAIN;
            } else {
                let t0 = ost.read32(OSCR);
                loop {
                    let s = status.read32(4 * FEED as usize);
                    if s & DCSR_BUSERR != 0 || ost.read32(OSCR).wrapping_sub(t0) > 325_000 {
                        fail |= FAIL_CHAIN;
                        break;
                    }
                    if s & DCSR_STOPSTATE != 0 {
                        break;
                    }
                }
                if cache(1, big.addr(CHAIN_DST), COPY_LEN as u32) != 0
                    || cache(1, big.addr(VRAM_DST), 4096) != 0
                {
                    fail |= FAIL_CACHE;
                }
                for off in (0..COPY_LEN).step_by(4) {
                    if big.read(CHAIN_DST + off) != pattern(off) {
                        fail |= FAIL_CHAIN;
                    }
                }
                // The 2700G's memory through its grant (uncached sections at
                // `VRAM_VA`, reached as an offset past the large region's
                // sections: the shell is frozen, so nothing writes it).
                let vram = Large::new((grants::LARGE_TOP + (16 << 20) - LARGE_SECTIONS) as usize);
                let at = (grants::VRAM_VA + (VRAM_SRC - 0x0C00_0000) - LARGE_SECTIONS) as usize;
                for off in (0..4096).step_by(4) {
                    if big.read(VRAM_DST + off) != vram.read(at + off) {
                        fail |= FAIL_CHAIN;
                    }
                }
            }

            // 14. The audio's ring: started by the kernel on this game's
            // contiguous memory, paced by the I2S transmit line (nothing
            // plays: the codec is off, so the first piece waits loaded), its
            // base read, stopped.
            let ring = big.addr(RING_AT);
            if cache(0, ring, RING_LEN) != 0 {
                fail |= FAIL_CACHE;
            }
            let piece = dma_ctl(
                DMA_RING_START | AUDIO << 8 | 3 << 16 | 4 << 24,
                ring,
                RING_LEN,
                I2S_FIFO,
            );
            let base = dma_ctl(DMA_RING_BASE | AUDIO << 8, 0, 0, 0);
            if is_err(piece) || piece == 0 || is_err(base) || base == 0 {
                fail |= FAIL_RING;
            }
            if dma_ctl(DMA_RING_STOP | AUDIO << 8, 0, 0, 0) != 0
                || !is_err(dma_ctl(DMA_RING_BASE | AUDIO << 8, 0, 0, 0))
            {
                fail |= FAIL_RING;
            }

            // 15. The O4c-5 refusals: a feed chain paced by a line, a chain on
            // the audio's channel, a device side outside every grant, a log
            // line of the kernel's memory and one too long, a ring on the
            // card's channel and one on the card's line.
            let mut refused_o4c = 0;
            let one = &words[..1];
            refused_o4c += u32::from(is_err(dma_chain(FEED | 22 << 8, one.as_ptr().cast(), 1)));
            refused_o4c += u32::from(is_err(dma_chain(AUDIO, one.as_ptr().cast(), 1)));
            let stray = [[0, big.addr(COPY_SRC), 0x4130_0000, 1 << 31 | 1 << 28 | 64]];
            refused_o4c += u32::from(is_err(dma_chain(FEED, stray.as_ptr().cast(), 1)));
            refused_o4c += u32::from(is_err(log_at(0xA800_8000, 16)));
            refused_o4c += u32::from(is_err(log_at(big.addr(0), LOG_MOST + 1)));
            refused_o4c += u32::from(is_err(dma_ctl(
                DMA_RING_START | CHANNEL << 8 | 3 << 16 | 4 << 24,
                ring,
                RING_LEN,
                I2S_FIFO,
            )));
            refused_o4c += u32::from(is_err(dma_ctl(
                DMA_RING_START | AUDIO << 8 | 21 << 16 | 4 << 24,
                ring,
                RING_LEN,
                I2S_FIFO,
            )));
            if refused_o4c != REFUSALS_O4C {
                fail |= FAIL_REFUSALS;
            }
            // And what only an old program's host may ask (ADR-0043): its
            // threads, files, space and faults. The OS built without old
            // programs refuses the first call too, the one that makes a
            // process their host (0 asked: nobody).
            let own = big.addr(0);
            if (FAULT_READ..=PROGRAM_TIME).any(|op| program(op, own, 4096)) {
                fail |= FAIL_REFUSALS;
            }
            log(if program(PROGRAM_FAULTS, 0, 4096) {
                HOST_ONLY_LINE
            } else {
                NO_HOST_LINE
            });

            // It stops answering, a picture on the screen (R482).
            if core::hint::black_box(&HOLD)[7] == HANG {
                rp_hal_user::saved(true);
                log(HOLD_LINE);
                big.write(HANG_AT, HANG_WORD);
                while big.read(HANG_AT) == HANG_WORD {}
            }

            // 16. The 2700G left as a game leaves it (os-build.md O4c-7): every
            // word of its memory written, the graphics plane pointed elsewhere,
            // the gamma table and the chip's clock changed. The shell puts it
            // all back (emu-game compares its screen after, pixel for pixel).
            let mut chip = Large::new((grants::MBX_REGS_VA + (1 << 20) - LARGE_SECTIONS) as usize);
            let vram0 = (grants::VRAM_VA - LARGE_SECTIONS) as usize;
            for off in (0..16 << 20).step_by(4) {
                chip.write(vram0 + off, SCRIBBLE);
            }
            let regs0 = (grants::MBX_REGS_VA + MBX_REGS_AT - LARGE_SECTIONS) as usize;
            let clock = chip.read(regs0 + MBXCLK);
            for (o, v) in [
                (GSCADR, 1 << 31 | 0x80_0000 >> 4),
                (GFXGAM0 + 8, 0xFF_FFFF),
                (MBXCLK, clock & !3 | 2),
            ] {
                chip.write(regs0 + o, v);
            }
        }

        // The sleep in units of 100 us, beside the copy's pieces and the
        // refusals.
        let slept_100us = (slept / 325).min(0xFFFF);
        // (read as it lies in the file: the compiler knows only the 0)
        let hold = core::hint::black_box(&HOLD)[7];
        if hold != 0 {
            log(HOLD_LINE);
        }
        for _ in 0..hold {
            sleep(3_250_000);
        }
        report(
            fail,
            drains & 0xFFFF | (game / 1000) << 16,
            copy & 0xFFFF | samples.min(0xFFFF) << 16,
            ran & 0xFF | refused << 8 | slept_100us << 16,
        )
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_never_repeats_inside_the_copy_and_is_never_zero() {
        let mut seen: Vec<u32> = (0..COPY_LEN).step_by(4).map(pattern).collect();
        assert!(seen.iter().all(|&w| w != 0));
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), COPY_LEN / 4);
    }

    #[test]
    fn step_16_writes_the_registers_the_display_driver_names() {
        use rp_drv_mbx_display::{clock, reg};
        assert_eq!(GSCADR, reg::GSCADR);
        assert_eq!(GFXGAM0, reg::GFXGAM0);
        assert_eq!(MBXCLK, clock::MBXCLK);
        assert_eq!(
            0x0C00_0000 + rp_hal_x51v::MBX_REG_OFFSET,
            0x0FF0_0000 + MBX_REGS_AT
        );
    }

    #[test]
    fn a_copy_piece_is_both_sides_moving_with_no_refused_flag() {
        let c = copy_cmd(4096);
        assert_eq!(c & 0x1FFF, 4096);
        assert_eq!(c >> 30, 0b11);
        // Interrupts, fly-by, compare: bits 19-25 clear.
        assert_eq!(c & (0x7F << 19), 0);
    }
}
