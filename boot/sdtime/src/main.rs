//! Report-only test image (docs/research/storage-speed.md): how fast is the
//! SD card on the X51v, and where does the time go?
//!
//! - **S1 registers:** CID, CSD (deselect, CMD9/CMD10, select again), SCR
//!   (ACMD51), SD status (ACMD13: speed class, AU size), the CMD6 function
//!   query (mode 0: asks, switches nothing).
//! - **S2 reads** by the driver (`read_many`), PIO and DMA: 4 KiB, 64 KiB,
//!   1 MiB commands, 4 MiB each way, plus single blocks (CMD17); then one
//!   raw CMD18 split into its phases (command, data, CMD12).
//! - **S3 clock codes:** 64 blocks at `CLKRT` 0 (19.5 MHz, the documented
//!   top) and at the reserved code 7, compared and timed; reads only.
//! - **S0 the test file:** `SDTIME.BIN` (2 MiB of a fixed pattern) is
//!   created through the FAT layer if missing (timed: a FAT write), and
//!   must be contiguous.
//! - **S4 writes**, only inside `SDTIME.BIN`, and only after every one of
//!   its blocks matched the pattern: the same bytes are written back, so a cut leaves
//!   the file as it was. 4 KiB, 64 KiB and 1 MiB commands, PIO and DMA,
//!   with and without ACMD23 (pre-erase); each split into the data phase,
//!   CMD12 (the card's busy) and the CMD13 polls after. Single-block
//!   writes too. Then the whole file is read back against the pattern.
//! - **S5 the FAT layer:** a 1 MiB file put and removed (`SDFAT.TMP`), and
//!   `SDTIME.BIN` read through `read_file`.
//!
//! Everything it writes is inside `/rp-storage-bench/`, which it removes
//! at the end (file, then the empty folder); nothing else on the card is
//! written, replaced or deleted. The loader resets the card when this
//! returns.
//!
//! **The Game Mode run** (`RP_SDTIME_GAMEMODE`, R364) instead measures
//! design B's full tier on the card: `GAMEMODE.BIN` (30 MiB) preallocated
//! in one run of clusters (timed), written whole three times in 1 MiB DMA
//! commands (without ACMD23, with it, and again over the same blocks), each
//! MiB timed (min, median, max: the card's stalls), then read back and
//! checked; the file and the folder removed after. Only inside
//! `/rp-storage-bench/`.
//!
//! **The guard run** (`RP_SDTIME_GUARD`, quality audit C32) instead checks
//! block numbers off the end of the card: the HAL's card-log writer (G1)
//! and the driver's `read`, `read_many`, `write`, `write_many` and the
//! block-device interface (G3, G4) refuse them before any command (the
//! read-command count unchanged, each refusal in microseconds), a run
//! crossing the end is refused whole, and the last block reads and stays as
//! it was. G6 reads after a read of the last block, with the card's
//! status between (run 1 found every read failing after one; version 2
//! found why: C46), and every one must succeed. It writes nothing: every write it tries is off the card, and
//! each carries the last block's own bytes, so even one that got through
//! would leave the card as it was. No folder, no file.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed with the verdict.
pub const MARKER: &str = "RETROPANE-SDTIME";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_cpld::Cpld;
    use rp_drv_pxa_mmc::PxaMmc;
    use rp_drv_sdcard::{BLOCK, Command, Error, Response, SdCard, SdHost, mbr_partitions};
    use rp_fat::Volume;
    use rp_hal_api::{BlockDevice, BlockError};
    use rp_hal_pxa27x::{Mmio, dma::Dma, rt};
    use rp_hal_x51v::devices::{self, RunLog};
    use rp_hal_x51v::{cardsink, cardwrite};

    use super::MARKER;

    rp_image::entry!(main);

    macro_rules! log {
        ($($t:tt)*) => {{ let _ = writeln!(RunLog, $($t)*); }};
    }

    type Host = PxaMmc<Mmio, Dma>;
    type Card = SdCard<Host>;

    /// The test file and its size (blocks).
    /// The image's own folder: it writes and deletes nothing outside it
    /// (the card holds the owner's and other sessions' files).
    const DIR: &str = "rp-storage-bench";
    const FILE: &str = "rp-storage-bench/SDTIME.BIN";
    const FILE_BLOCKS: u32 = 4096;
    /// The FAT test's file.
    const FAT_FILE: &str = "rp-storage-bench/SDFAT.TMP";
    /// Bytes each speed measurement moves.
    const TOTAL: usize = 4 << 20;
    /// Bytes each write measurement moves.
    const WRITE_TOTAL: usize = 1 << 20;
    /// CMD13 polls before a write counts as stuck.
    const READY_POLLS: u32 = 200_000;

    /// SDTIME.BIN's word `w` of block `b`.
    fn pattern(b: u32, w: u32) -> u32 {
        b.wrapping_mul(0x9E37_79B1) ^ w.wrapping_mul(0x85EB_CA6B) ^ 0x5D7E_5A1E
    }

    fn ns(ticks: u32) -> u64 {
        u64::from(ticks) * 4000 / 13
    }

    fn kib_s(bytes: usize, ticks: u32) -> u64 {
        (bytes as u64 * u64::from(rt::TICK_HZ)) / (u64::from(ticks.max(1)) * 1024)
    }

    fn checksum(data: &[u8]) -> u32 {
        data.as_chunks::<4>().0.iter().fold(0x811C_9DC5, |h, w| {
            (h ^ u32::from_le_bytes(*w)).wrapping_mul(0x0100_0193)
        })
    }

    fn main() -> ! {
        rt::init_mmu();
        if GAMEMODE {
            log!(
                "{MARKER} 1: Game Mode's full-tier write pattern (R364, docs/design/game-mode-build.md), version 1"
            );
            gamemode();
        } else if GUARD {
            log!(
                "{MARKER} 1: the guard run, block numbers off the end of the card (quality audit C32), version 6"
            );
            guard();
        } else {
            log!("{MARKER} 1: SD speed, report only (docs/research/storage-speed.md)");
            run();
        }
        log!("{MARKER}: done");
        rp_image::finish()
    }

    fn run() {
        let Some(mut cpld) = devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0) else {
            log!("no CPLD");
            return;
        };
        cpld.set_backlight_enable(true);
        cpld.set_sd_power(true);
        rt::delay_us(10_000);
        let (Some(mmc), Some(dma)) = (rt::take_mmc(), rt::take_dma(rp_hal_pxa27x::dma_map::SD))
        else {
            log!("no MMC or DMA");
            return;
        };
        let mut card =
            match SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ)) {
                Ok(c) => c,
                Err((e, _)) => {
                    log!("S0 card init failed: {}", e.name());
                    return;
                }
            };
        log!(
            "S0 card: {} blocks, high capacity {}, 4-bit {}, rca {:#06x}",
            card.blocks(),
            card.is_high_capacity(),
            card.is_wide(),
            card.rca()
        );
        let Some(scratch) = devices::take_scratch() else {
            log!("no scratch");
            return;
        };
        registers(&mut card);
        let start = match card_partition(&mut card, scratch) {
            Some(s) => s,
            None => return,
        };
        let Some(lba) = test_file(&mut card, start, scratch) else {
            return;
        };
        reads(&mut card, lba, scratch);
        clock_codes(&mut card, lba, scratch);
        writes(&mut card, lba, scratch);
        fat_layer(&mut card, start, scratch);
        clean_up(&mut card, start);
    }

    /// The Game Mode run instead (`RP_SDTIME_GAMEMODE`, see the crate's docs).
    const GAMEMODE: bool = option_env!("RP_SDTIME_GAMEMODE").is_some();
    /// Game Mode's full-tier file: preallocated once, then rewritten whole.
    const GM_FILE: &str = "rp-storage-bench/GAMEMODE.BIN";
    /// Its size: design B's full tier (30 MiB); `RP_SDTIME_GM_MIB` sets
    /// another (the emulator's SD card is 32 MiB).
    const GM_MIB: u32 = match option_env!("RP_SDTIME_GM_MIB") {
        Some(n) => parse_mib(n),
        None => 30,
    };

    /// A size in MiB from the build's environment (1..=64).
    const fn parse_mib(s: &str) -> u32 {
        let b = s.as_bytes();
        let mut n = 0u32;
        let mut i = 0;
        while i < b.len() {
            assert!(b[i].is_ascii_digit(), "RP_SDTIME_GM_MIB: digits only");
            n = n * 10 + (b[i] - b'0') as u32;
            i += 1;
        }
        assert!(n >= 1 && n <= 64, "RP_SDTIME_GM_MIB: 1 to 64");
        n
    }
    const GM_BYTES: usize = (GM_MIB as usize) << 20;
    /// Blocks in one write or read command (1 MiB).
    const GM_RUN: u32 = 2048;

    /// The Game Mode run (R364): the write pattern design B's full tier
    /// uses, on the owner's card, inside the image's own folder only.
    fn gamemode() {
        let Some(mut cpld) = devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0) else {
            log!("no CPLD");
            return;
        };
        cpld.set_backlight_enable(true);
        cpld.set_sd_power(true);
        rt::delay_us(10_000);
        let (Some(mmc), Some(dma)) = (rt::take_mmc(), rt::take_dma(rp_hal_pxa27x::dma_map::SD))
        else {
            log!("no MMC or DMA");
            return;
        };
        let mut card =
            match SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ)) {
                Ok(c) => c,
                Err((e, _)) => {
                    log!("M0 card init failed: {}", e.name());
                    return;
                }
            };
        log!(
            "M0 card: {} blocks, high capacity {}, 4-bit {}",
            card.blocks(),
            card.is_high_capacity(),
            card.is_wide()
        );
        let Some(scratch) = devices::take_scratch() else {
            log!("no scratch");
            return;
        };
        let Some(start) = card_partition(&mut card, scratch) else {
            return;
        };
        // M1: the one-time preallocation (a run of clusters, zeros).
        let lba = {
            let mut vol = match Volume::mount(&mut card, start) {
                Ok(v) => v,
                Err(e) => {
                    log!("M1 not FAT32 ({}): nothing written", e.name());
                    return;
                }
            };
            rt::check_in();
            let t0 = rt::ticks();
            let r = vol.reserve(GM_FILE, GM_BYTES, &mut scratch[..1 << 20]);
            let t = rt::ticks().wrapping_sub(t0);
            match r {
                Ok(r) => {
                    log!(
                        "M1 {GM_FILE} preallocated, {GM_MIB} MiB in one run at LBA {}: {} ms, {} KiB/s",
                        r.lba,
                        ns(t) / 1_000_000,
                        kib_s(GM_BYTES, t)
                    );
                    r.lba
                }
                Err(e) => {
                    log!("M1 preallocation failed: {}", e.name());
                    return;
                }
            }
        };
        card.host_mut().set_dma(true, true);
        let buf = &mut scratch[..GM_RUN as usize * BLOCK];
        // M2-M4: the file written whole three times (a first switch, the
        // same with ACMD23, then a later switch over the same blocks).
        for (pass, pre_erase) in [(2, false), (3, true), (4, false)] {
            let mut p = Phases::default();
            let mut each = [0u32; GM_MIB as usize];
            let t0 = rt::ticks();
            for (i, slot) in each.iter_mut().enumerate() {
                rt::check_in();
                let at = i as u32 * GM_RUN;
                let s = rt::ticks();
                write_raw(&mut card, lba, at, buf, pre_erase, &mut p);
                *slot = rt::ticks().wrapping_sub(s);
            }
            let t = rt::ticks().wrapping_sub(t0);
            each.sort_unstable();
            log!(
                "M{pass} write {GM_MIB} MiB in 1 MiB runs, DMA, ACMD23 {pre_erase}: {} KiB/s, {} ms; per MiB min {} med {} max {} ms; busy {} ms in {} polls; {} by DMA, {} failed",
                kib_s(GM_BYTES, t),
                ns(t) / 1_000_000,
                ns(each[0]) / 1_000_000,
                ns(each[each.len() / 2]) / 1_000_000,
                ns(each[each.len() - 1]) / 1_000_000,
                ns(p.stop.wrapping_add(p.ready)) / 1_000_000,
                p.polls,
                p.dma,
                p.failed
            );
        }
        // M5: read back whole (the thaw) and checked against the pattern.
        let mut bad = 0u32;
        let mut failed = 0u32;
        let t0 = rt::ticks();
        for i in 0..GM_MIB {
            rt::check_in();
            let at = i * GM_RUN;
            if card.read_many(lba + at, buf).is_err() {
                failed += 1;
                continue;
            }
            for (k, block) in buf.as_chunks::<BLOCK>().0.iter().enumerate() {
                let b = at + k as u32;
                let ok = block
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .all(|(w, v)| u32::from_le_bytes(*v) == pattern(b, w as u32));
                if !ok {
                    bad += 1;
                }
            }
        }
        let t = rt::ticks().wrapping_sub(t0);
        log!(
            "M5 read back {GM_MIB} MiB in 1 MiB runs, DMA, checked: {} KiB/s with the check, {} ms; {bad} blocks differ, {failed} reads failed",
            kib_s(GM_BYTES, t),
            ns(t) / 1_000_000
        );
        card.host_mut().set_dma(false, false);
        // M6: the file and the folder removed, nothing else.
        let Ok(mut vol) = Volume::mount(&mut card, start) else {
            log!("M6 clean-up: mount failed; {DIR} left on the card");
            return;
        };
        let file = vol.remove(GM_FILE);
        let dir = vol.remove(DIR);
        log!(
            "M6 clean-up: {GM_FILE} {}, {DIR} {}",
            file.map_or_else(|e| e.name(), |()| "removed"),
            dir.map_or_else(|e| e.name(), |()| "removed")
        );
    }

    /// The guard run instead (`RP_SDTIME_GUARD`, see the crate's docs).
    const GUARD: bool = option_env!("RP_SDTIME_GUARD").is_some();

    /// The guard run's tally.
    struct Checks {
        checks: u32,
        bad: u32,
    }

    impl Checks {
        fn expect(&mut self, what: &str, ok: bool) {
            self.checks += 1;
            if !ok {
                self.bad += 1;
            }
            log!("  {} {what}", if ok { "ok " } else { "BAD" });
        }
    }

    /// Microseconds from 3.25 MHz ticks.
    fn us(ticks: u32) -> u32 {
        ticks / 13 * 4
    }

    /// A refusal is the driver's own check, no command: well under a
    /// command's time (a block read takes milliseconds on the X51v).
    const REFUSE_US: u32 = 200;

    /// The guard run (quality audit C32): block numbers off the end of the
    /// card refused before any command, the last block still read, and no
    /// write reaching the card.
    fn guard() {
        let mut c = Checks { checks: 0, bad: 0 };
        let Some(mut cpld) = devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0) else {
            log!("no CPLD");
            return;
        };
        cpld.set_backlight_enable(true);
        cpld.set_sd_power(true);
        rt::delay_us(10_000);
        let (Some(mut mmc), Some(dma)) = (rt::take_mmc(), rt::take_dma(rp_hal_pxa27x::dma_map::SD))
        else {
            log!("no MMC or DMA");
            return;
        };
        // G1, the HAL's card-log writer, with the card the loader handed
        // over: its guard comes before any register is touched.
        let sector = [0u8; BLOCK];
        let handed = cardsink::current().map(|s| cardwrite::Sd {
            rca: s.sd.rca as u16,
            high_capacity: s.sd.flags & 1 != 0,
            wide: s.sd.flags & 2 != 0,
            blocks: s.sd.blocks,
        });
        match handed {
            Some(sd) if sd.blocks > 0 => {
                log!(
                    "G1 the card-log writer: the loader handed over {} blocks",
                    sd.blocks
                );
                for lba in [sd.blocks, sd.blocks.saturating_add(1), u32::MAX] {
                    let t0 = rt::ticks();
                    let wrote = cardwrite::sd_write(&mut mmc, sd, lba, &sector);
                    let t = us(rt::ticks().wrapping_sub(t0));
                    c.expect(
                        format_line(format_args!("block {lba} refused in {t} us")).as_str(),
                        !wrote && t < REFUSE_US,
                    );
                }
            }
            _ => log!(
                "G1 skipped: no card log on the SD card this run (the loader handed over no card)"
            ),
        }
        let mut card =
            match SdCard::try_init(PxaMmc::with_dma(mmc, dma).with_clock(rt::ticks, rt::TICK_HZ)) {
                Ok(card) => card,
                Err((e, _)) => {
                    log!("G0 card init failed: {}", e.name());
                    return;
                }
            };
        let n = card.blocks();
        log!(
            "G0 card: {n} blocks, high capacity {}, 4-bit {}",
            card.is_high_capacity(),
            card.is_wide()
        );
        if n < 2 {
            log!("G0 no capacity: nothing to check against");
            return;
        }
        if let Some(sd) = handed {
            c.expect("the loader's capacity is the driver's", sd.blocks == n);
        }
        // G2, the last block: read twice (the boundary from inside).
        let mut last = [0u8; BLOCK];
        let mut again = [0u8; BLOCK];
        let r1 = card.read(n - 1, &mut last);
        c.expect(
            format_line(format_args!("the last block reads: {r1:?}")).as_str(),
            r1.is_ok(),
        );
        let r2 = card.read(n - 1, &mut again);
        c.expect(
            format_line(format_args!("and again, the same: {r2:?}")).as_str(),
            r2.is_ok() && last == again,
        );
        // Every end-of-card wait the driver makes from here is logged, with
        // the step that made it (C46's follow-up: 5 of 31 ended unseen in
        // version 5, where unknown).
        let mut waits = 0u32;
        end_waits(&card, &mut waits, "G2");
        // G3, reads off the end: refused, no command (the read count
        // unchanged), fast. The SDSC wrap point (2^23 blocks: its byte
        // address wraps to 0) only where it lies off this card.
        let wrap = 1u32 << 23;
        let mut lbas = [n, n.saturating_add(1), u32::MAX, wrap];
        let k = if wrap >= n { 4 } else { 3 };
        let mut two = [0u8; 2 * BLOCK];
        for &lba in &lbas[..k] {
            let r0 = card.reads();
            let t0 = rt::ticks();
            let one = card.read(lba, &mut again);
            let many = card.read_many(lba, &mut two);
            let t = us(rt::ticks().wrapping_sub(t0));
            c.expect(
                format_line(format_args!(
                    "read of block {lba}: {one:?}, {many:?} in {t} us, {} commands",
                    card.reads() - r0
                ))
                .as_str(),
                one == Err(Error::OutOfRange)
                    && many == Err(Error::OutOfRange)
                    && card.reads() == r0
                    && t < 2 * REFUSE_US,
            );
        }
        // A run crossing the end: none of it read, not even its first
        // block (which is on the card).
        let r0 = card.reads();
        let crossing = card.read_many(n - 1, &mut two);
        c.expect(
            format_line(format_args!(
                "2 blocks from the last: {crossing:?}, {} commands",
                card.reads() - r0
            ))
            .as_str(),
            crossing == Err(Error::OutOfRange) && card.reads() == r0,
        );
        let blocks = card.read_blocks(n, &mut two);
        c.expect(
            format_line(format_args!("the block-device interface: {blocks:?}")).as_str(),
            blocks == Err(BlockError::OutOfRange),
        );
        // G4, writes off the end. Each writes the last block's own bytes,
        // so even a write that got through would leave the card as it was
        // (and the owner's SDHC card rejects addresses past its end itself).
        two[..BLOCK].copy_from_slice(&last);
        two[BLOCK..].copy_from_slice(&last);
        lbas[3] = n - 1;
        for (k, &lba) in lbas.iter().enumerate() {
            let t0 = rt::ticks();
            let (what, r) = if k < 3 {
                ("1 block", card.write(lba, &last))
            } else {
                ("2 blocks", card.write_many(lba, &two))
            };
            let t = us(rt::ticks().wrapping_sub(t0));
            c.expect(
                format_line(format_args!("write of {what} at {lba}: {r:?} in {t} us")).as_str(),
                r == Err(Error::OutOfRange) && t < REFUSE_US,
            );
        }
        let w = card.write_blocks(n, &two[..BLOCK]);
        c.expect(
            format_line(format_args!("the block-device interface, writing: {w:?}")).as_str(),
            w == Err(BlockError::OutOfRange),
        );
        let r = card.read(n - 1, &mut again);
        c.expect(
            format_line(format_args!("the last block as it was: {r:?}")).as_str(),
            r.is_ok() && last == again,
        );
        end_waits(&card, &mut waits, "G4's last read");
        // G5, the driver still works after the refusals.
        let r = card.read(0, &mut again);
        c.expect(
            format_line(format_args!("block 0 reads: {r:?}")).as_str(),
            r.is_ok(),
        );
        // G6, run 1's finding (2026-10-21: after the last block's second
        // read every read failed, block 0's too): what each read after a
        // read of the last block returns, and the card's status (CMD13)
        // between them. Version 2 found the card raising OUT_OF_RANGE on a
        // last-block read and reporting it in the next command (C46); the
        // driver now collects it after such a read, so every read here
        // must succeed and CMD13 must find it gone.
        log!("G6 the reads after the last block (each result, then CMD13's status word):");
        let mut failed = 0u32;
        let rca = u32::from(card.rca()) << 16;
        for (step, lba) in [
            (1, Some(1)),
            (2, Some(2)),
            (3, Some(n - 1)),
            (4, None),
            (5, Some(3)),
            (6, Some(4)),
            (7, Some(n - 1)),
            (8, Some(5)),
            (9, None),
            (10, Some(6)),
        ] {
            match lba {
                Some(lba) => {
                    let r = card.read(lba, &mut again);
                    failed += u32::from(r.is_err());
                    log!("  G6 {step}: block {lba}: {r:?}");
                    end_waits(&card, &mut waits, "G6");
                }
                None => {
                    let st = card.host_mut().command(Command::new(13, rca, Response::R1));
                    failed += u32::from(!matches!(st, Ok(w) if w[0] & (1 << 31) == 0));
                    log!(
                        "  G6 {step}: CMD13 {:?}",
                        st.map(|w| format_line(format_args!("0x{:08x}", w[0])))
                            .as_ref()
                            .map(Line::as_str)
                    );
                }
            }
        }
        c.expect(
            format_line(format_args!(
                "G6 every read after the last block succeeds: {failed} failed ({} collected after it)",
                card.end_settles()
            ))
            .as_str(),
            failed == 0,
        );
        g7(&mut card, n, &mut waits);
        let (checks, bad) = (c.checks, c.bad);
        log!("{MARKER}: the guard run: {checks} checks, {bad} BAD");
    }

    /// CMD13's status word, or `None` if it went unanswered.
    fn status(card: &mut Card) -> Option<u32> {
        let rca = u32::from(card.rca()) << 16;
        card.host_mut()
            .command(Command::new(13, rca, Response::R1))
            .ok()
            .map(|w| w[0])
    }

    /// G7 (version 4, quality audit C46): when the card raises OUT_OF_RANGE
    /// after a read of its last block. Version 3 found a CMD13 straight
    /// after the read too early and one a few milliseconds later in time.
    /// G7a: 20 times, the last block read, then CMD13 every ~50 us for 50 ms
    /// at most: when the bit first shows, and that the next CMD13 is clean.
    /// G7b: after the read, one idle wait, then one CMD13 (time against
    /// commands: does it show after a wait alone?), then one more. Measured,
    /// not judged.
    fn g7(card: &mut Card, n: u32, waits: &mut u32) {
        const OOR: u32 = 1 << 31;
        let mut one = [0u8; BLOCK];
        log!(
            "G7a the last block read, then CMD13 every ~50 us up to 50 ms: when OUT_OF_RANGE shows"
        );
        let (mut seen, mut first_us, mut last_us, mut polls_max) = (0u32, u32::MAX, 0u32, 0u32);
        for k in 0..20 {
            rt::check_in();
            // Start clean: whatever an earlier read left, collected.
            for _ in 0..3 {
                rt::delay_us(20_000);
                let _ = status(card);
            }
            let r = card.read(n - 1, &mut one);
            let t0 = rt::ticks();
            let mut found = None;
            let mut polls = 0u32;
            while us(rt::ticks().wrapping_sub(t0)) < 50_000 {
                polls += 1;
                let st = status(card);
                if st.is_some_and(|w| w & OOR != 0) {
                    found = Some((us(rt::ticks().wrapping_sub(t0)), st.unwrap_or(0)));
                    break;
                }
                rt::delay_us(50);
            }
            let after = status(card);
            match found {
                Some((t, w)) => {
                    seen += 1;
                    first_us = first_us.min(t);
                    last_us = last_us.max(t);
                    polls_max = polls_max.max(polls);
                    log!(
                        "  G7a {}: read {r:?}; OUT_OF_RANGE at {t} us (poll {polls}, 0x{w:08x}); the next CMD13 {after:x?}",
                        k + 1
                    );
                }
                None => log!(
                    "  G7a {}: read {r:?}; no OUT_OF_RANGE in 50 ms ({polls} polls); the next CMD13 {after:x?}",
                    k + 1
                ),
            }
            end_waits(card, waits, "G7a");
        }
        log!(
            "G7a: OUT_OF_RANGE in {seen} of 20, first seen {} us to {last_us} us after the read (at most {polls_max} polls)",
            if first_us == u32::MAX { 0 } else { first_us }
        );
        log!("G7b the last block read, an idle wait, one CMD13, then one more:");
        for wait in [100u32, 500, 1_000, 2_000, 5_000, 10_000] {
            rt::check_in();
            for _ in 0..3 {
                rt::delay_us(20_000);
                let _ = status(card);
            }
            let r = card.read(n - 1, &mut one);
            rt::delay_us(wait);
            let a = status(card);
            let b = status(card);
            log!("  G7b wait {wait} us: read {r:?}; CMD13 {a:x?}, then {b:x?}");
            end_waits(card, waits, "G7b");
        }
        log!(
            "  G7 the driver collected after {} last-block reads in all; its OUT_OF_RANGE never came after {} (the driver waits for it: G7 then finds none; each wait is logged as `end wait`, version 6)",
            card.end_settles(),
            card.end_unseen()
        );
    }

    /// Logs how each of the driver's end-of-card waits since `from` ended
    /// (`SdCard::end_wait`), naming the step that made them: C46's
    /// follow-up, where the waits that end with no OUT_OF_RANGE come from.
    fn end_waits(card: &Card, from: &mut u32, step: &str) {
        while *from < card.end_settles() {
            let k = *from + 1;
            match card.end_wait(*from) {
                Some(Some(p)) => log!("  end wait {k} ({step}): OUT_OF_RANGE at CMD13 {p}"),
                Some(None) => {
                    log!("  end wait {k} ({step}): UNSEEN (no OUT_OF_RANGE in the driver's bound)")
                }
                None => log!("  end wait {k} ({step}): no longer remembered"),
            }
            *from += 1;
        }
    }

    /// A check's description, formatted (the log's lines are short).
    fn format_line(args: core::fmt::Arguments) -> Line {
        let mut l = Line::new();
        let _ = l.write_fmt(args);
        l
    }

    /// Removes the test file and the image's folder, nothing else.
    fn clean_up(card: &mut Card, start: u32) {
        let Ok(mut vol) = Volume::mount(&mut *card, start) else {
            log!("S6 clean-up: mount failed; {DIR} left on the card");
            return;
        };
        let file = vol.remove(FILE);
        let dir = vol.remove(DIR);
        log!(
            "S6 clean-up: {FILE} {}, {DIR} {}",
            file.map_or_else(|e| e.name(), |()| "removed"),
            dir.map_or_else(|e| e.name(), |()| "removed")
        );
    }

    fn addr(card: &Card, lba: u32) -> u32 {
        if card.is_high_capacity() {
            lba
        } else {
            lba * BLOCK as u32
        }
    }

    fn hex(tag: &str, data: &[u8]) {
        for (k, row) in data.chunks(32).enumerate() {
            let mut line = Line::new();
            for b in row {
                let _ = write!(line, "{b:02x}");
            }
            log!("{tag} {:02x}: {}", k * 32, line.as_str());
        }
    }

    /// S1.
    fn registers(card: &mut Card) {
        let rca = u32::from(card.rca()) << 16;
        let h = card.host_mut();
        let deselect = h.command(Command::new(7, 0, Response::None));
        let csd = h.command(Command::new(9, rca, Response::R2));
        let cid = h.command(Command::new(10, rca, Response::R2));
        let select = h.command(Command::new(7, rca, Response::R1b));
        log!(
            "S1 deselect {:?} select {:?}",
            deselect.is_ok(),
            select.is_ok()
        );
        match csd {
            Ok(r) => log!("S1 CSD {:08x}{:08x}{:08x}{:08x}", r[0], r[1], r[2], r[3]),
            Err(e) => log!("S1 CSD failed {e:?}"),
        }
        match cid {
            Ok(r) => log!("S1 CID {:08x}{:08x}{:08x}{:08x}", r[0], r[1], r[2], r[3]),
            Err(e) => log!("S1 CID failed {e:?}"),
        }
        let mut scr = [0u8; 8];
        let r = h
            .command(Command::new(55, rca, Response::R1))
            .and_then(|_| h.read_short(Command::new(51, 0, Response::R1), &mut scr));
        match r {
            Ok(_) => hex("S1 SCR", &scr),
            Err(e) => log!("S1 SCR failed {e:?}"),
        }
        let mut status = [0u8; 64];
        let r = h
            .command(Command::new(55, rca, Response::R1))
            .and_then(|_| h.read_short(Command::new(13, 0, Response::R1), &mut status));
        match r {
            Ok(_) => hex("S1 SD status", &status),
            Err(e) => log!("S1 SD status failed {e:?}"),
        }
        let mut f = [0u8; 64];
        match h.read_short(Command::new(6, 0x00FF_FFFF, Response::R1), &mut f) {
            Ok(_) => hex("S1 CMD6 query", &f),
            Err(e) => log!("S1 CMD6 query failed {e:?}"),
        }
        // One CMD13: what a busy poll costs.
        let t0 = rt::ticks();
        for _ in 0..100 {
            let _ = h.command(Command::new(13, rca, Response::R1));
        }
        log!(
            "S1 CMD13 costs {} ns",
            ns(rt::ticks().wrapping_sub(t0)) / 100
        );
    }

    fn card_partition(card: &mut Card, scratch: &mut [u8]) -> Option<u32> {
        let block: &mut [u8; BLOCK] = (&mut scratch[..BLOCK]).try_into().ok()?;
        if card.read(0, block).is_err() {
            log!("S0 block 0 unreadable");
            return None;
        }
        let start = mbr_partitions(block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        log!("S0 partition 1 at {start}");
        Some(start)
    }

    /// Finds SDTIME.BIN, checks it is contiguous and holds the pattern
    /// throughout; its first block's LBA.
    fn test_file(card: &mut Card, start: u32, scratch: &mut [u8]) -> Option<u32> {
        let file = {
            let mut vol = match Volume::mount(&mut *card, start) {
                Ok(v) => v,
                Err(e) => {
                    log!("S0 not FAT32 ({}): no write or FAT tests", e.name());
                    return None;
                }
            };
            match vol.find(FILE) {
                Ok(f) => f,
                Err(rp_fat::Error::NotFound) => {
                    // Made here: the loader's `put` takes under 1 MiB.
                    let (data, rest) = scratch.split_at_mut(FILE_BLOCKS as usize * BLOCK);
                    fill(data, 0);
                    rt::check_in();
                    let t0 = rt::ticks();
                    let put = vol.put(FILE, data, &mut rest[..64 * 1024]);
                    let t = rt::ticks().wrapping_sub(t0);
                    log!(
                        "S0 {FILE} made through the FAT layer: {} KiB/s ({} us), {}",
                        kib_s(data.len(), t),
                        ns(t) / 1000,
                        put.as_ref().map_or_else(|e| e.name(), |_| "ok")
                    );
                    if put.is_err() {
                        return None;
                    }
                    match vol.find(FILE) {
                        Ok(f) => f,
                        Err(e) => {
                            log!("S0 {FILE} after put: {}", e.name());
                            return None;
                        }
                    }
                }
                Err(e) => {
                    log!("S0 {FILE}: {}", e.name());
                    return None;
                }
            }
        };
        if file.size() != FILE_BLOCKS * BLOCK as u32 || file.first_cluster() < 2 {
            log!(
                "S0 {FILE} is {} bytes, not {}",
                file.size(),
                FILE_BLOCKS * 512
            );
            return None;
        }
        // The boot sector's geometry (FAT32, 512-byte sectors).
        let bpb = &mut scratch[..BLOCK];
        card.read_many(start, bpb).ok()?;
        let spc = u32::from(bpb[13]);
        let reserved = u32::from(u16::from_le_bytes([bpb[14], bpb[15]]));
        let fats = u32::from(bpb[16]);
        let fat_sz = u32::from_le_bytes([bpb[36], bpb[37], bpb[38], bpb[39]]);
        if spc == 0 || !spc.is_power_of_two() || fats == 0 {
            log!("S0 boot sector odd: spc {spc} fats {fats}");
            return None;
        }
        let fat_start = start + reserved;
        let data_start = fat_start + fats * fat_sz;
        let first = file.first_cluster();
        let clusters = FILE_BLOCKS.div_ceil(spc);
        // Contiguous: each cluster's FAT entry names the next.
        let mut sector = u32::MAX;
        let fat = &mut scratch[BLOCK..2 * BLOCK];
        for k in 0..clusters {
            let c = first + k;
            let s = fat_start + c / 128;
            if s != sector {
                card.read_many(s, fat).ok()?;
                sector = s;
            }
            let i = (c % 128) as usize * 4;
            let next =
                u32::from_le_bytes([fat[i], fat[i + 1], fat[i + 2], fat[i + 3]]) & 0x0FFF_FFFF;
            let want_end = k + 1 == clusters;
            if (want_end && next < 0x0FFF_FFF8) || (!want_end && next != c + 1) {
                log!("S0 {FILE} isn't contiguous (cluster {c} -> {next:#x}): no write tests");
                return None;
            }
        }
        let lba = data_start + (first - 2) * spc;
        log!(
            "S0 {FILE}: cluster {first}, {spc} sectors a cluster, LBA {lba}..{}",
            lba + FILE_BLOCKS
        );
        let bad = verify(card, lba, scratch);
        if bad != 0 {
            log!("S0 {FILE}: {bad} blocks don't hold the pattern: no write tests");
            return None;
        }
        log!("S0 {FILE}: every block holds the pattern");
        Some(lba)
    }

    /// Blocks of the test file that don't hold the pattern.
    fn verify(card: &mut Card, lba: u32, scratch: &mut [u8]) -> u32 {
        let chunk = 128u32;
        let mut bad = 0;
        for c in 0..FILE_BLOCKS / chunk {
            rt::check_in();
            let buf = &mut scratch[..chunk as usize * BLOCK];
            if card.read_many(lba + c * chunk, buf).is_err() {
                bad += chunk;
                continue;
            }
            for (k, block) in buf.as_chunks::<BLOCK>().0.iter().enumerate() {
                let b = c * chunk + k as u32;
                let ok = block
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .all(|(w, v)| u32::from_le_bytes(*v) == pattern(b, w as u32));
                if !ok {
                    bad += 1;
                }
            }
        }
        bad
    }

    /// S2.
    fn reads(card: &mut Card, lba: u32, scratch: &mut [u8]) {
        for dma in [false, true] {
            card.host_mut().set_dma(dma, false);
            for blocks in [8usize, 128, 2048] {
                let bytes = blocks * BLOCK;
                let n = TOTAL / bytes;
                let before = card.host().dma_transfers();
                let t0 = rt::ticks();
                let mut failed = 0;
                for i in 0..n {
                    rt::check_in();
                    let at = lba + ((i * blocks) as u32 % FILE_BLOCKS);
                    if card.read_many(at, &mut scratch[..bytes]).is_err() {
                        failed += 1;
                    }
                }
                let t = rt::ticks().wrapping_sub(t0);
                log!(
                    "S2 read {} KiB x{n} dma {dma}: {} KiB/s, {} us a command, {} by DMA, {failed} failed",
                    bytes / 1024,
                    kib_s(TOTAL, t),
                    ns(t) / 1000 / n as u64,
                    card.host().dma_transfers() - before
                );
            }
        }
        card.host_mut().set_dma(false, false);
        let t0 = rt::ticks();
        for i in 0..256u32 {
            let block: &mut [u8; BLOCK] = (&mut scratch[..BLOCK]).try_into().expect("a block");
            let _ = card.read(lba + i, block);
        }
        let t = rt::ticks().wrapping_sub(t0);
        log!(
            "S2 read single blocks x256: {} KiB/s, {} us each",
            kib_s(256 * BLOCK, t),
            ns(t) / 1000 / 256
        );
        // One raw CMD18 of 128 blocks by phase, PIO and DMA.
        for dma in [false, true] {
            card.host_mut().set_dma(dma, false);
            let a = addr(card, lba);
            let h = card.host_mut();
            let t0 = rt::ticks();
            let r = h.read_blocks(
                Command::new(18, a, Response::R1),
                &mut scratch[..128 * BLOCK],
            );
            let t1 = rt::ticks();
            let stop = h.command(Command::new(12, 0, Response::R1b));
            let t2 = rt::ticks();
            log!(
                "S2 raw CMD18 128 blocks dma {dma}: command+data {} us ({} ns a block; the 4-bit bus at 19.5 MHz needs 52.5 us a block), CMD12 {} us, ok {} {}",
                ns(t1.wrapping_sub(t0)) / 1000,
                ns(t1.wrapping_sub(t0)) / 128,
                ns(t2.wrapping_sub(t1)) / 1000,
                r.is_ok(),
                stop.is_ok()
            );
        }
        card.host_mut().set_dma(false, false);
        // Command start-up: CMD18 of 1 block vs 8.
        for blocks in [1usize, 2, 8] {
            let a = addr(card, lba);
            let h = card.host_mut();
            let t0 = rt::ticks();
            let r = h.read_blocks(
                Command::new(18, a, Response::R1),
                &mut scratch[..blocks * BLOCK],
            );
            let _ = h.command(Command::new(12, 0, Response::R1b));
            log!(
                "S2 raw CMD18 {blocks} blocks + CMD12: {} us, ok {}",
                ns(rt::ticks().wrapping_sub(t0)) / 1000,
                r.is_ok()
            );
        }
    }

    /// S3: the documented top clock code and the reserved one, reads only.
    fn clock_codes(card: &mut Card, lba: u32, scratch: &mut [u8]) {
        card.host_mut().set_dma(false, false);
        let mut want = 0;
        for code in [0u32, 7, 0] {
            card.host_mut().set_clkrt_raw(code);
            let a = addr(card, lba);
            let h = card.host_mut();
            let buf = &mut scratch[..64 * BLOCK];
            buf.fill(0);
            let t0 = rt::ticks();
            let r = h.read_blocks(Command::new(18, a, Response::R1), buf);
            let t1 = rt::ticks();
            let stop = h.command(Command::new(12, 0, Response::R1b));
            let sum = checksum(buf);
            if code == 0 && want == 0 {
                want = sum;
            }
            log!(
                "S3 CLKRT {code}: 64 blocks in {} us ({} KiB/s), read {:?}, stop {}, data {}",
                ns(t1.wrapping_sub(t0)) / 1000,
                kib_s(64 * BLOCK, t1.wrapping_sub(t0)),
                r.err(),
                stop.is_ok(),
                if sum == want { "same" } else { "DIFFERENT" }
            );
            if r.is_err() || stop.is_err() {
                // Back to a known state: the card's status, then on.
                let rca = u32::from(card.rca()) << 16;
                let _ = card.host_mut().command(Command::new(13, rca, Response::R1));
            }
        }
        card.host_mut().set_clock(rp_drv_sdcard::TRANSFER_HZ);
    }

    /// Fills `buf` with the pattern of the test file's blocks from `first`.
    fn fill(buf: &mut [u8], first: u32) {
        for (k, block) in buf.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
            for (w, v) in block.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *v = pattern(first + k as u32, w as u32).to_le_bytes();
            }
        }
    }

    #[derive(Default)]
    struct Phases {
        data: u32,
        stop: u32,
        ready: u32,
        polls: u32,
        failed: u32,
        dma: u32,
    }

    /// One raw multi-block write of the pattern back over itself.
    fn write_raw(
        card: &mut Card,
        lba: u32,
        at: u32,
        buf: &mut [u8],
        pre_erase: bool,
        p: &mut Phases,
    ) {
        let blocks = (buf.len() / BLOCK) as u32;
        fill(buf, at);
        let rca = u32::from(card.rca()) << 16;
        let a = addr(card, lba + at);
        let before = card.host().dma_transfers();
        let h = card.host_mut();
        if pre_erase {
            let ok = h
                .command(Command::new(55, rca, Response::R1))
                .and_then(|_| h.command(Command::new(23, blocks, Response::R1)))
                .is_ok();
            if !ok {
                p.failed += 1;
            }
        }
        let t0 = rt::ticks();
        let r = h.write_blocks(Command::new(25, a, Response::R1), buf);
        let t1 = rt::ticks();
        let stop = h.command(Command::new(12, 0, Response::R1b));
        let t2 = rt::ticks();
        let mut polls = 0;
        loop {
            polls += 1;
            match h.command(Command::new(13, rca, Response::R1)) {
                Ok(s) if s[0] & (1 << 8) != 0 && (s[0] >> 9) & 0xF != 7 => break,
                _ if polls >= READY_POLLS => {
                    p.failed += 1;
                    break;
                }
                _ => {}
            }
        }
        let t3 = rt::ticks();
        if r.is_err() || stop.is_err() {
            p.failed += 1;
        }
        p.data = p.data.wrapping_add(t1.wrapping_sub(t0));
        p.stop = p.stop.wrapping_add(t2.wrapping_sub(t1));
        p.ready = p.ready.wrapping_add(t3.wrapping_sub(t2));
        p.polls += polls;
        p.dma += card.host().dma_transfers() - before;
    }

    /// S4.
    fn writes(card: &mut Card, lba: u32, scratch: &mut [u8]) {
        for dma in [false, true] {
            for pre_erase in [false, true] {
                card.host_mut().set_dma(false, dma);
                for blocks in [8usize, 128, 2048] {
                    let bytes = blocks * BLOCK;
                    let n = WRITE_TOTAL / bytes;
                    let mut p = Phases::default();
                    let t0 = rt::ticks();
                    for i in 0..n {
                        rt::check_in();
                        let at = (i * blocks) as u32 % FILE_BLOCKS;
                        write_raw(card, lba, at, &mut scratch[..bytes], pre_erase, &mut p);
                    }
                    let t = rt::ticks().wrapping_sub(t0);
                    log!(
                        "S4 write {} KiB x{n} dma {dma} ACMD23 {pre_erase}: {} KiB/s; data {} us, CMD12 (busy) {} us, CMD13 {} us in {} polls; {} by DMA, {} failed",
                        bytes / 1024,
                        kib_s(WRITE_TOTAL, t),
                        ns(p.data) / 1000,
                        ns(p.stop) / 1000,
                        ns(p.ready) / 1000,
                        p.polls,
                        p.dma,
                        p.failed
                    );
                }
            }
        }
        card.host_mut().set_dma(false, false);
        // Single-block writes (CMD24), 64 of them.
        let t0 = rt::ticks();
        let mut failed = 0;
        for i in 0..64u32 {
            rt::check_in();
            let block: &mut [u8; BLOCK] = (&mut scratch[..BLOCK]).try_into().expect("a block");
            fill(block, i);
            if card.write(lba + i, block).is_err() {
                failed += 1;
            }
        }
        let t = rt::ticks().wrapping_sub(t0);
        log!(
            "S4 write single blocks x64: {} KiB/s, {} us each, {failed} failed",
            kib_s(64 * BLOCK, t),
            ns(t) / 1000 / 64
        );
        // The driver's own path (ACMD23 on, PIO writes), 64 KiB x16.
        let t0 = rt::ticks();
        let mut failed = 0;
        for i in 0..16u32 {
            rt::check_in();
            let buf = &mut scratch[..128 * BLOCK];
            fill(buf, i * 128);
            if card.write_many(lba + i * 128, buf).is_err() {
                failed += 1;
            }
        }
        let t = rt::ticks().wrapping_sub(t0);
        log!(
            "S4 driver write_many 64 KiB x16: {} KiB/s, {failed} failed",
            kib_s(WRITE_TOTAL, t)
        );
        let bad = verify(card, lba, scratch);
        log!("S4 read back: {bad} blocks of {FILE_BLOCKS} differ from the pattern");
    }

    /// S5.
    fn fat_layer(card: &mut Card, start: u32, scratch: &mut [u8]) {
        let (data, rest) = scratch.split_at_mut(1 << 20);
        let (work, _) = rest.split_at_mut(64 * 1024);
        fill(data, 0);
        let mut vol = match Volume::mount(&mut *card, start) {
            Ok(v) => v,
            Err(e) => {
                log!("S5 mount: {}", e.name());
                return;
            }
        };
        rt::check_in();
        let t0 = rt::ticks();
        let put = vol.put(FAT_FILE, data, work);
        let t1 = rt::ticks();
        rt::check_in();
        let removed = vol.remove(FAT_FILE);
        let t2 = rt::ticks();
        log!(
            "S5 put {FAT_FILE} 1 MiB: {} KiB/s ({} us), {}; remove {} us, {}",
            kib_s(1 << 20, t1.wrapping_sub(t0)),
            ns(t1.wrapping_sub(t0)) / 1000,
            put.map_or_else(|e| e.name(), |_| "ok"),
            ns(t2.wrapping_sub(t1)) / 1000,
            removed.map_or_else(|e| e.name(), |()| "ok")
        );
        let file = match vol.find(FILE) {
            Ok(f) => f,
            Err(e) => {
                log!("S5 {FILE}: {}", e.name());
                return;
            }
        };
        for (name, len) in [("4 KiB", 4096usize), ("64 KiB", 64 * 1024)] {
            rt::check_in();
            let mut sum = 0u32;
            let t0 = rt::ticks();
            let r = vol.read_file(&file, &mut work[..len], |piece| {
                sum = sum.wrapping_add(piece.len() as u32);
            });
            let t = rt::ticks().wrapping_sub(t0);
            log!(
                "S5 read_file {FILE} ({name} scratch): {} KiB/s, {} bytes, {}",
                kib_s(sum as usize, t),
                sum,
                r.map_or_else(|e| e.name(), |()| "ok")
            );
        }
    }

    /// A short log line built in place.
    struct Line {
        buf: [u8; 96],
        len: usize,
    }

    impl Line {
        fn new() -> Self {
            Self {
                buf: [0; 96],
                len: 0,
            }
        }
        fn as_str(&self) -> &str {
            core::str::from_utf8(&self.buf[..self.len]).unwrap_or("?")
        }
    }

    impl Write for Line {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let b = s.as_bytes();
            let n = b.len().min(self.buf.len() - self.len);
            self.buf[self.len..self.len + n].copy_from_slice(&b[..n]);
            self.len += n;
            Ok(())
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
