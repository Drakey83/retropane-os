//! Game Mode's test game (G7a, docs/design/game-mode-build.md G7): the
//! kernel starts it as Game Mode's one program, in user mode, while Full
//! Mode's processes are frozen, and it checks each thing the kernel gives a
//! game in place of what the bare test image did privileged:
//!
//! 1. **The large region:** 4 MiB at `LARGE_SECTIONS` in sections, each
//!    megabyte written and read back.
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
//! It reports (`SYS_REPORT`): the failed checks (a bit each), the drains'
//! time, the copy's time (OS timer ticks, 3.25 MHz; the profile's samples
//! in its top half) and the descriptors the channel ran with the refusals
//! seen and the sleep's time; the kernel then ends it.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// The large region the kernel maps for this game.
pub const LARGE_LEN: usize = 4 << 20;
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
        CLOCK_GAME, CLOCK_GPU_MOVING, CLOCK_QUIET, Device, DmaDesc, ICACHE_LOCK_MOST, Large,
        PROFILE_DRAIN, PROFILE_EVENT, PROFILE_STOP, PROFILE_TIMER, Window, cache, clock, dma,
        icache, is_err, large_cache, media_roundtrip, profile, report, sleep, thread,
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
        }
    }

    rp_hal_user::entry!(main);

    const OSCR: usize = 0x10;

    fn main(_: u32, _: u32, _: u32, _: u32) -> ! {
        let mut fail = 0;
        let mut ost = Window::of(Device::Ost);
        let mut status = Window::of(Device::DmaStatus);
        let mut big = Large::new(LARGE_LEN);

        // 1. The large region.
        for mb in 0..LARGE_LEN >> 20 {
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

        // 10. Write-allocate sections: on, off, on (left on), every
        // section each time; the region's words still read back.
        for on in [true, false, true] {
            if large_cache(on) != (LARGE_LEN >> 20) as u32 {
                fail |= FAIL_LARGE_CACHE;
            }
        }
        for mb in 0..LARGE_LEN >> 20 {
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

        // The sleep in units of 100 us, beside the copy's pieces and the
        // refusals.
        let slept_100us = (slept / 325).min(0xFFFF);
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
    fn a_copy_piece_is_both_sides_moving_with_no_refused_flag() {
        let c = copy_cmd(4096);
        assert_eq!(c & 0x1FFF, 4096);
        assert_eq!(c >> 30, 0b11);
        // Interrupts, fly-by, compare: bits 19-25 clear.
        assert_eq!(c & (0x7F << 19), 0);
    }
}
