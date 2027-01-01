//! The device's half: the card's files and ADR-0029's generator, as
//! `rp-wifistart` proved them on the X51v.

use core::fmt::Write;

use rp_crypto::drbg::{self, Generator, Pool};
use rp_drv_pxa_mmc::PxaMmc;
use rp_drv_sdcard::{SdCard, mbr_partitions};
use rp_fat::AnyVolume;
use rp_hal_api::{BlockDevice, BlockError};
use rp_hal_pxa27x::dma::Dma;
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
    rest(gpio, cpld);
}

/// The reset of a chip without a supply low ([`crate::LINE_LOW`]): after the
/// power-down, and at the start for one never powered since the reset.
pub fn rest(gpio: &mut rp_drv_pxa_gpio::Gpio<Mmio>, cpld: &BoardCpld) {
    if crate::LINE_LOW
        && rp_hal_x51v::savings::on(rp_hal_x51v::savings::LINES, crate::LINE_FORCED)
        && crate::unpowered(|r| cpld.shadow(r))
    {
        gpio.make_output(crate::WIFI_RESET, false);
    }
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

/// ADR-0029's generator from source A, seeded beside the program (quality
/// audit C113): the 32 kHz crystal's ticks timed by the core clock in the
/// timer's own interrupt ([`rp_hal_pxa27x::jitter`]; `rp-noise` run 4's
/// way, 0.0629 bit a sample on the X51v), into the SHA-256 pool under both
/// health tests. A program with a screen to keep moving (the OS) hashes
/// what came a pass and starts it before the bytes are needed; a test
/// image runs it whole ([`generator`]).
///
/// Iterate: Windows Mobile seeds its generator from whatever the kernel
/// gathered and never says how much; Linux credits interrupt timing in its
/// interrupt path. Ours counts each sample's measured entropy and both
/// health tests before a key is made, and spends none of the loop's time
/// waiting for a tick (4.4 s of it until 2026-12-25).
pub struct Seeding {
    pool: Pool,
    failed: bool,
    /// When a sample last came, and the times in a row the sampler was
    /// started again with none since.
    heard: u32,
    dry: u8,
    began: u32,
    busy: u32,
}

/// See [`Seeding::run`].
const DRY: u8 = 4;

impl Seeding {
    /// The timer channel taken and sampling, the pool empty; `None` (said
    /// in `out`) if it is already taken or doesn't count.
    #[inline(never)]
    pub fn start(out: &mut dyn Write) -> Option<Self> {
        rt::cycle_counter_start();
        if rt::take_ost_channels().is_none() {
            let _ = writeln!(out, "  the generator: no OS timer channels");
            return None;
        }
        if !rt::jitter_start() {
            let _ = rt::jitter_stop();
            let _ = writeln!(out, "  the generator: the 32 kHz channel doesn't count");
            return None;
        }
        Some(Self {
            pool: Pool::new(drbg::SOURCE_A_MILLIBITS),
            failed: false,
            heard: rt::ticks(),
            dry: 0,
            began: rt::ticks(),
            busy: 0,
        })
    }

    /// All samples taken, or the source failed.
    #[must_use]
    pub fn done(&self) -> bool {
        self.failed || self.pool.samples() >= NOISE_SAMPLES
    }

    /// What came since the last pass hashed in; true once
    /// [`done`](Self:done). A sampler that stopped (the loop away for 2 s,
    /// a game's run) or fell silent for a second is started again; [`DRY`]
    /// starts in a row with no sample and the source is refused.
    #[inline(never)]
    pub fn run(&mut self) -> bool {
        let t0 = rt::ticks();
        let mut some = [0u16; 128];
        while !self.done() {
            let (n, on) = rt::jitter_drain(&mut some);
            for s in &some[..n] {
                self.pool.add(*s);
            }
            if n > 0 {
                (self.heard, self.dry) = (t0, 0);
            }
            if n < some.len() {
                let silent = n == 0 && t0.wrapping_sub(self.heard) > rt::TICK_HZ;
                if (!on || silent) && !self.done() {
                    self.dry += 1;
                    self.heard = t0;
                    let _ = rt::jitter_stop();
                    self.failed = !rt::jitter_start() && self.dry >= DRY || self.dry > DRY;
                }
                break;
            }
        }
        self.busy = self.busy.wrapping_add(rt::ticks().wrapping_sub(t0));
        self.done()
    }

    /// The rest of it now, waited for (2 s at most from the start).
    #[inline(never)]
    pub fn run_whole(&mut self) {
        let was = rt::irqs_enabled_now();
        rt::irq_enable();
        while !self.run() {
            rt::check_in();
            rt::delay_us(1000);
        }
        if !was {
            rt::irq_disable();
        }
    }

    /// The generator from the pool, every other IRQ's timing so far mixed
    /// in (credited nothing); `None` (and no key made) if a health test
    /// failed or the ticks didn't come. What happened goes to `out`.
    #[inline(never)]
    pub fn finish(mut self, out: &mut dyn Write) -> Option<Generator> {
        let (missed, lost) = rt::jitter_stop();
        let (words, n) = rt::irq_pool();
        for w in words {
            self.pool.mix(&w.to_le_bytes());
        }
        self.pool.mix(&n.to_le_bytes());
        self.pool.mix(&rt::ticks().to_le_bytes());
        let (samples, credited) = (self.pool.samples(), self.pool.credited());
        let us = |t: u32| u64::from(t) * 1_000_000 / u64::from(rt::TICK_HZ);
        let (took, busy) = (us(rt::ticks().wrapping_sub(self.began)), us(self.busy));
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
                    "  the generator: {samples} samples of the 32 kHz crystal's jitter, {credited} bits credited (256 needed), both health tests passed, {missed} ticks resynchronised, {lost} lost to a full ring, in {took} us, {busy} us of them the loop's"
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
    s.run_whole();
    s.finish(out)
}
