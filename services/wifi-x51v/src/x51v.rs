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

/// ADR-0029's generator from source A: the 32 kHz crystal's ticks taken as
/// interrupts, each timed by the core clock as the IRQ path is entered
/// (`rp-noise` run 4's way, 0.0629 bit a sample on the X51v), into the
/// SHA-256 pool under both health tests; `None` (and no key made) if a
/// test fails or the ticks don't come. What happened goes to `out`.
#[inline(never)]
pub fn generator(out: &mut dyn Write) -> Option<Generator> {
    // OS timer channel 5 counts the 32 kHz clock only with OMCR bit 6
    // (entropy.md): 0xC1
    const CH: u8 = 5;
    const MODE: u32 = 0xC1;
    // 10 ms at 624 MHz: hundreds of ticks
    const TIMEOUT: u32 = 6_240_000;
    let t0 = rt::ticks();
    rt::cycle_counter_start();
    let Some(mut ost) = rt::take_ost_channels() else {
        let _ = writeln!(out, "  the generator: no OS timer channels");
        return None;
    };
    let limit = rt::run_limit_ms();
    rt::disarm_run_limit();
    let Some(mut line) = rt::take_irq(irq::OST_4_11) else {
        let _ = writeln!(out, "  the generator: the timer interrupt taken");
        if let Some(ms) = limit {
            rt::arm_run_limit(ms);
        }
        return None;
    };
    ost.set_mode(CH, 0);
    ost.set_mode(CH, MODE);
    ost.set_count(CH, 0);
    let mut pool = Pool::new(drbg::SOURCE_A_MILLIBITS);
    let wait = |line: &mut rt::IrqLine| {
        let t = rt::cycles();
        while !line.take() {
            if rt::cycles().wrapping_sub(t) > TIMEOUT {
                return false;
            }
        }
        true
    };
    let mut at = ost.count(CH).wrapping_add(2);
    rt::irq_disable();
    ost.arm_match(CH, at);
    line.done();
    rt::irq_enable();
    let mut ok = wait(&mut line);
    // The first match two ticks ahead can already be past when it's armed
    // (an interrupt or a slow bus between the read and the write; the
    // emulator's time is the PC's): a passed match never fires, so it's
    // re-armed from a fresh count, up to 4 tries, as rp-noise's sync does
    // (R669: one try lost every emulator run).
    for _ in 1..4 {
        if ok {
            break;
        }
        rt::irq_disable();
        at = ost.count(CH).wrapping_add(2);
        ost.arm_match(CH, at);
        line.done();
        rt::irq_enable();
        ok = wait(&mut line);
    }
    if !ok {
        // what the timer saw: is the channel counting, did it match, may
        // it interrupt, and did the controller see it
        let now = ost.count(CH);
        let (ossr, oier) = ost.status();
        let _ = writeln!(
            out,
            "  the generator: no tick interrupt: channel {CH} count {now}, match {at}, OSSR {ossr:#05x}, OIER {oier:#05x}"
        );
    }
    let mut prev = rt::last_irq_cycles();
    let mut missed = 0u32;
    // ticks between samples: 1, doubled (to 16) at each miss, so a core
    // that can't take every tick (a busy bus; the emulator, whose time is
    // the PC's) still samples; a sample across k ticks holds at least one
    // tick's jitter, so the credit a sample stays as measured (R669)
    let mut step = 1u32;
    while ok && pool.samples() < NOISE_SAMPLES {
        rt::irq_disable();
        at = at.wrapping_add(step);
        ost.arm_match(CH, at);
        line.done();
        rt::irq_enable();
        if pool.samples() % 4096 == 0 {
            rt::check_in();
        }
        if !wait(&mut line) {
            // a match already past: resynchronised, not counted
            missed += 1;
            step = (step * 2).min(16);
            rt::irq_disable();
            at = ost.count(CH).wrapping_add(2);
            ost.arm_match(CH, at);
            line.done();
            rt::irq_enable();
            ok = missed < 100 && wait(&mut line);
            prev = rt::last_irq_cycles();
            continue;
        }
        let c = rt::last_irq_cycles();
        pool.add(c.wrapping_sub(prev) as u16);
        prev = c;
    }
    rt::irq_disable();
    ost.disarm_match(CH);
    ost.set_mode(CH, 0);
    drop(line);
    if let Some(ms) = limit {
        rt::arm_run_limit(ms);
    }
    // mixed, credited nothing: every other IRQ's timing so far
    let (words, n) = rt::irq_pool();
    for w in words {
        pool.mix(&w.to_le_bytes());
    }
    pool.mix(&n.to_le_bytes());
    pool.mix(&rt::ticks().to_le_bytes());
    let (samples, credited) = (pool.samples(), pool.credited());
    let us = u64::from(rt::ticks().wrapping_sub(t0)) * 1_000_000 / u64::from(rt::TICK_HZ);
    match pool.seed() {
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
