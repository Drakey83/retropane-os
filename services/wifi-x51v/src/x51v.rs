//! The device's half: the card's files and ADR-0029's generator, as
//! `rp-wifistart` proved them on the X51v.

use core::fmt::Write;

use rp_crypto::drbg::{self, Generator, Pool};
use rp_drv_pxa_mmc::PxaMmc;
use rp_drv_sdcard::{SdCard, mbr_partitions};
use rp_fat::AnyVolume;
use rp_hal_api::{BlockDevice, BlockError};
use rp_hal_pxa27x::dma::Dma;
use rp_hal_pxa27x::soc::irq;
use rp_hal_pxa27x::{Mmio, rt};

type Sd = SdCard<PxaMmc<Mmio, Dma>>;

/// The board's CPLD as every program takes it.
pub type BoardCpld = rp_drv_cpld::Cpld<Mmio, rp_drv_cpld::handover::Table<'static>>;

fn play(steps: &[crate::Step], gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>, cpld: &mut BoardCpld) {
    for s in steps {
        match *s {
            crate::Step::Reset(held) => {
                gpio.make_output(crate::WIFI_RESET, held);
            }
            crate::Step::Set(r, b) => cpld.set(r, b),
            crate::Step::Clear(r, b) => cpld.clear(r, b),
            crate::Step::Wait(us) => rt::delay_us(us),
        }
        rt::check_in();
    }
}

/// The power-up a step at a time, for a caller that must not wait (the
/// OS's loop draws the screen meanwhile; today-0178: the whole sequence in
/// one pass, 155 ms of it fixed waits, held the screen with the firmware's
/// upload for 797 ms): from step `at`, the steps until a wait of 2 ms or
/// more, then that wait. `Some((next, us))`: come back for `next` after
/// `us`; `None`: every step done, the [`crate::POWER_UP_SETTLE_US`] after
/// them included, and the reset released ([`power_finish`]'s to check).
pub fn power_step(
    at: usize,
    gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>,
    cpld: &mut BoardCpld,
) -> Option<(usize, u32)> {
    let steps = &crate::POWER_UP;
    let mut i = at;
    while i < steps.len() {
        if let crate::Step::Wait(us) = steps[i]
            && us >= 2_000
        {
            return Some((i + 1, us));
        }
        play(&steps[i..=i], gpio, cpld);
        i += 1;
    }
    if i == steps.len() {
        // the settle after the last step
        return Some((i + 1, crate::POWER_UP_SETTLE_US));
    }
    gpio.make_output(crate::WIFI_RESET, false);
    None
}

/// After [`power_step`]'s last: 1 ms, then whether the chip runs.
pub fn power_finish(gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>, cpld: &mut BoardCpld) -> bool {
    rt::delay_us(1_000);
    crate::running(|r| cpld.shadow(r), gpio.read(crate::WIFI_RESET))
}

/// The chip powered up by [`crate::POWER_UP`] and its reset released;
/// true if it is then [`crate::running`].
#[inline(never)]
pub fn power_up(gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>, cpld: &mut BoardCpld) -> bool {
    play(&crate::POWER_UP, gpio, cpld);
    rt::delay_us(crate::POWER_UP_SETTLE_US);
    gpio.make_output(crate::WIFI_RESET, false);
    rt::delay_us(1_000);
    crate::running(|r| cpld.shadow(r), gpio.read(crate::WIFI_RESET))
}

/// The chip powered down by [`crate::POWER_DOWN`], its reset held.
#[inline(never)]
pub fn power_down(gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>, cpld: &mut BoardCpld) {
    play(&crate::POWER_DOWN, gpio, cpld);
}

/// The card read only, each block a watchdog check-in.
struct Fed<'a>(&'a mut Sd);

impl BlockDevice for Fed<'_> {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        rt::check_in();
        self.0.read_blocks(lba, buf)
    }
    fn write_blocks(&mut self, _lba: u32, _buf: &[u8]) -> Result<(), BlockError> {
        // Read only: a Wi-Fi image never writes the card itself (its log
        // goes by the loader's card sink).
        Err(BlockError::ReadOnly)
    }
}

/// Each of `files` (a path and its room) read whole in one card session
/// (the controller is taken once); `fat` the file system's working room.
/// Each file's length, or why not.
pub fn read_files<const N: usize>(
    files: [(&str, &mut [u8]); N],
    fat: &mut [u8],
) -> [Result<usize, &'static str>; N] {
    let mut sd = match mount(fat) {
        Ok(sd) => sd,
        Err(why) => return [Err(why); N],
    };
    let start = sd.1;
    let Ok(mut vol) = AnyVolume::mount(Fed(&mut sd.0), start) else {
        return [Err("not FAT or exFAT"); N];
    };
    files.map(|(path, buf)| read_one(&mut vol, path, buf, fat))
}

/// The card started and its first partition's start.
fn mount(fat: &mut [u8]) -> Result<(Sd, u32), &'static str> {
    let (mmc, dma) = (
        rt::take_mmc().ok_or("no SD controller")?,
        rt::take_dma(rp_hal_pxa27x::dma_map::SD).ok_or("no DMA channel")?,
    );
    let mut sd = SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ))
        .map_err(|_| "no SD card")?;
    let block = fat
        .first_chunk_mut::<{ rp_drv_sdcard::BLOCK }>()
        .ok_or("no room for a sector")?;
    sd.read(0, block).map_err(|_| "card read")?;
    let start = mbr_partitions(block)
        .and_then(|p| p[0])
        .map_or(0, |p| p.start);
    Ok((sd, start))
}

/// The file at `path` on `vol` into `buf`; its length.
fn read_one<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    path: &str,
    buf: &mut [u8],
    fat: &mut [u8],
) -> Result<usize, &'static str> {
    let mut have = 0usize;
    let mut fits = true;
    vol.read_back(path, fat, &mut |piece| {
        let end = have + piece.len();
        match buf.get_mut(have..end) {
            Some(to) => {
                to.copy_from_slice(piece);
                have = end;
            }
            None => fits = false,
        }
    })
    .map_err(|_| "not on the card")?;
    if fits {
        Ok(have)
    } else {
        Err("larger than its room: refused")
    }
}

/// Source A's samples for the generator: 65,536 32 kHz ticks (2 s), 2,064
/// bits credited at half the measured rate, eight times ADR-0029's 256
/// (Claude's call: margin while the restart test, R651, is still to run).
pub const NOISE_SAMPLES: u32 = 65_536;

/// OS timer channel 5 counts the 32 kHz clock only with OMCR bit 6
/// (entropy.md): 0xC1.
const NOISE_CH: u8 = 5;
const NOISE_MODE: u32 = 0xC1;
/// 10 ms at 624 MHz: hundreds of ticks.
const NOISE_TIMEOUT: u32 = 6_240_000;

/// Waits for the next tick's interrupt, up to [`NOISE_TIMEOUT`].
fn noise_wait(line: &mut rt::IrqLine) -> bool {
    let t = rt::cycles();
    while !line.take() {
        if rt::cycles().wrapping_sub(t) > NOISE_TIMEOUT {
            return false;
        }
    }
    true
}

/// Syncs to a fresh tick: the match armed `margin` ticks past the count
/// read, 2 first and doubled to 64 while the count has already reached it
/// when it's armed (an interrupt or a slow bus between the read and the
/// write; the emulator's time is the PC's). A passed match never fires, so
/// each try is checked as it's armed ([`OstChannels::arm_match_ahead`])
/// instead of waited out (R669: one try lost every emulator run; the
/// emulator's rp-v0.50.0 timer, met only on the wrap as the PXA27x does,
/// left even four tries failing, 2026-12-10). The tick's time is `at`.
///
/// [`OstChannels::arm_match_ahead`]: rp_hal_pxa27x::soc::OstChannels::arm_match_ahead
fn noise_sync(
    ost: &mut rp_hal_pxa27x::soc::OstChannels<Mmio>,
    line: &mut rt::IrqLine,
    at: &mut u32,
) -> bool {
    let mut margin = 2u32;
    while margin <= 64 {
        rt::irq_disable();
        *at = ost.count(NOISE_CH).wrapping_add(margin);
        let ahead = ost.arm_match_ahead(NOISE_CH, *at);
        line.done();
        rt::irq_enable();
        if ahead && noise_wait(line) {
            return true;
        }
        margin *= 2;
    }
    false
}

/// Misses in a row after which the crystal's ticks count as stopped.
const MISSES_IN_ROW: u32 = 100;

/// ADR-0029's generator from source A, seeded a slice at a time
/// (quality audit C113): the 32 kHz crystal's ticks taken as interrupts,
/// each timed by the core clock as the IRQ path is entered (`rp-noise`
/// run 4's way, 0.0629 bit a sample on the X51v), into the SHA-256 pool
/// under both health tests. A program with a screen to keep moving (the
/// OS) runs a few milliseconds of it a pass and starts it before the
/// bytes are needed; a test image runs it whole ([`generator`]).
///
/// Iterate: Windows Mobile seeds its generator from whatever the kernel
/// gathered and never says how much; Linux credits interrupt timing in its
/// interrupt path. Ours counts each sample's measured entropy and both
/// health tests before a key is made, and (this slicing) spends those 2 s
/// of sampling beside the screen instead of freezing it.
pub struct Seeding {
    ost: rp_hal_pxa27x::soc::OstChannels<Mmio>,
    line: rt::IrqLine,
    pool: Pool,
    missed: u32,
    pace: crate::pace::Pace,
    failed: bool,
    busy: u32,
}

impl Seeding {
    /// The timer channel and its interrupt taken, the pool empty; `None`
    /// (said in `out`) if either is already taken.
    #[inline(never)]
    pub fn start(out: &mut dyn Write) -> Option<Self> {
        rt::cycle_counter_start();
        let Some(mut ost) = rt::take_ost_channels() else {
            let _ = writeln!(out, "  the generator: no OS timer channels");
            return None;
        };
        // the run limit (channel 4) shares the interrupt: off while it is
        // claimed, as each slice does
        let limit = rt::run_limit_ms();
        rt::disarm_run_limit();
        let line = rt::take_irq(irq::OST_4_11);
        if let Some(ms) = limit {
            rt::arm_run_limit(ms);
        }
        let Some(line) = line else {
            let _ = writeln!(out, "  the generator: the timer interrupt taken");
            return None;
        };
        ost.set_mode(NOISE_CH, 0);
        ost.set_mode(NOISE_CH, NOISE_MODE);
        ost.set_count(NOISE_CH, 0);
        Some(Self {
            ost,
            line,
            pool: Pool::new(drbg::SOURCE_A_MILLIBITS),
            missed: 0,
            pace: crate::pace::Pace::new(),
            failed: false,
            busy: 0,
        })
    }

    /// All samples taken, or the source failed.
    #[must_use]
    pub fn done(&self) -> bool {
        self.failed || self.pool.samples() >= NOISE_SAMPLES
    }

    /// More samples for `ticks` of the crystal at most (32 a millisecond);
    /// true once [`done`](Self::done). Bounded by time, not by samples:
    /// those can be 16 ticks apart, and a pass of 96 took 47 ms for 3 (kit
    /// os-0038). The slice syncs to a fresh tick first (the
    /// time between slices is never a sample) and hands the run limit back
    /// as it found it.
    #[inline(never)]
    pub fn run(&mut self, ticks: u32, out: &mut dyn Write) -> bool {
        if self.done() {
            return true;
        }
        let t0 = rt::ticks();
        let was = rt::irqs_enabled_now();
        let limit = rt::run_limit_ms();
        rt::disarm_run_limit();
        let (ost, line) = (&mut self.ost, &mut self.line);
        let _ = line.take();
        let mut at = 0;
        let mut ok = noise_sync(ost, line, &mut at);
        if !ok {
            // what the timer saw: is the channel counting, did it match,
            // may it interrupt, and did the controller see it
            let now = ost.count(NOISE_CH);
            let (ossr, oier) = ost.status();
            let _ = writeln!(
                out,
                "  the generator: no tick interrupt: channel {NOISE_CH} count {now}, match {at}, OSSR {ossr:#05x}, OIER {oier:#05x}"
            );
        }
        let mut prev = rt::last_irq_cycles();
        let from = at;
        // misses in a row: the ticks have stopped only when many come with
        // no sample between (a total over the whole seed failed a seed
        // whenever the core was busy for a while: emu-bthid 2026-12-10,
        // 100 misses by sample 47,902 under the PC's load)
        let mut in_row = 0u32;
        // ticks between samples: 1, doubled (to 16) at each miss and halved
        // again once none is missed (`Pace`), so a core
        // that can't take every tick (a busy bus; the emulator, whose time
        // is the PC's) still samples; a sample across k ticks holds at
        // least one tick's jitter, so the credit a sample stays as measured
        // (R669)
        while ok && self.pool.samples() < NOISE_SAMPLES && at.wrapping_sub(from) < ticks {
            rt::irq_disable();
            at = at.wrapping_add(self.pace.step());
            let ahead = ost.arm_match_ahead(NOISE_CH, at);
            line.done();
            rt::irq_enable();
            if self.pool.samples() % 4096 == 0 {
                rt::check_in();
            }
            // a match the count had already reached never fires (it would
            // wait for the counter to wrap): known at once, not waited out
            if !ahead || !noise_wait(line) {
                // resynchronised, not counted
                self.missed += 1;
                in_row += 1;
                self.pace.missed();
                ok = in_row < MISSES_IN_ROW && noise_sync(ost, line, &mut at);
                prev = rt::last_irq_cycles();
                continue;
            }
            in_row = 0;
            self.pace.took();
            let c = rt::last_irq_cycles();
            self.pool.add(c.wrapping_sub(prev) as u16);
            prev = c;
        }
        rt::irq_disable();
        ost.disarm_match(NOISE_CH);
        if !ok {
            self.failed = true;
        }
        if let Some(ms) = limit {
            rt::arm_run_limit(ms);
        }
        if was {
            rt::irq_enable();
        }
        self.busy = self.busy.wrapping_add(rt::ticks().wrapping_sub(t0));
        self.done()
    }

    /// The generator from the pool, every other IRQ's timing so far mixed
    /// in (credited nothing); `None` (and no key made) if a health test
    /// failed or the ticks didn't come. What happened goes to `out`.
    #[inline(never)]
    pub fn finish(mut self, out: &mut dyn Write) -> Option<Generator> {
        self.ost.set_mode(NOISE_CH, 0);
        let (words, n) = rt::irq_pool();
        for w in words {
            self.pool.mix(&w.to_le_bytes());
        }
        self.pool.mix(&n.to_le_bytes());
        self.pool.mix(&rt::ticks().to_le_bytes());
        let (samples, credited) = (self.pool.samples(), self.pool.credited());
        let (missed, step) = (self.missed, self.pace.step());
        let us = u64::from(self.busy) * 1_000_000 / u64::from(rt::TICK_HZ);
        if self.failed {
            let _ = writeln!(
                out,
                "  the generator refused: the ticks stopped after {samples} samples, {missed} ticks resynchronised: no key made, no join"
            );
            return None;
        }
        match self.pool.seed() {
            Ok(seed) => {
                let _ = writeln!(
                    out,
                    "  the generator: {samples} samples of the 32 kHz crystal's jitter, {credited} bits credited (256 needed), both health tests passed, {missed} ticks resynchronised (sampled every {step} at the end), in {us} us"
                );
                Some(Generator::new(seed))
            }
            Err(e) => {
                let _ = writeln!(
                    out,
                    "  the generator refused: {e:?} after {samples} samples, {missed} ticks resynchronised: no key made, no join"
                );
                None
            }
        }
    }
}

/// ADR-0029's generator from source A, seeded in one go ([`Seeding`] run
/// whole, 2 s): for test images with nothing on screen to keep moving.
/// `None` (and no key made) if a health test fails or the ticks don't
/// come. What happened goes to `out`.
#[inline(never)]
pub fn generator(out: &mut dyn Write) -> Option<Generator> {
    let mut s = Seeding::start(out)?;
    s.run(u32::MAX, out);
    s.finish(out)
}
