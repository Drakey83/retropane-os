//! Image size budgets (ADR-0005 rule 7). Budgets only ever get tighter.

use std::path::Path;

/// A size budget for one bare-metal image.
pub struct Budget {
    /// Image name under `target/<target>/release/`.
    pub image: &'static str,
    /// Max bytes loaded from storage (code + read-only data + initialised data).
    pub max_load: u64,
    /// Max bytes of RAM not backed by the image (zeroed data + stack).
    pub max_zero: u64,
    /// What the image does when the resident loader starts it: part of the
    /// budget so no image can be added without saying (`cargo xtask load`
    /// refuses the ones that never return).
    pub device: OnDevice,
}

/// What an image does when the resident loader starts it on the device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OnDevice {
    /// Returns to the loader when done (or crashes back to it).
    Returns,
    /// The loader itself (it replaces the running one).
    Loader,
    /// Never returns (an emulator test, or one HaRET starts directly):
    /// under the loader it would run into the watchdog. Refused by
    /// `cargo xtask load` unless forced.
    NeverReturns,
}

/// How `image` behaves under the loader (`None`: not one of ours).
#[must_use]
pub fn on_device(image: &str) -> Option<OnDevice> {
    BUDGETS.iter().find(|b| b.image == image).map(|b| b.device)
}

/// What old programs' support may take while one runs (ADR-0043).
pub const OLD_PROGRAMS: u64 = 512 * 1024;

/// Current budgets.
///
/// Rules (ADR-0005 rule 7). **OS components** (what ships on the device,
/// starting with `rp-kernel`: RAM taken from apps) only tighten, except by
/// a raise the project owner approves, with the reason written next to the
/// budget. **Test and bring-up images** (never shipped) may be raised
/// without asking, with the reason written here (the decision,
/// 2026-10-11). Every raise is *ratcheted*: set to the measured size plus
/// about 10%, not to a round number with room to spare, so growth can't
/// accumulate unreviewed, and logged in docs/perf.md.
pub const BUDGETS: &[Budget] = &[
    Budget {
        image: "rp-hello",
        // 24 KiB until 2026-10-11: cold crates built for size cut it to 18 KB.
        // Raised 20 -> 22 KiB on 2026-10-11 (approved): shared HAL start-up
        // code grew (DMA stop, fault diagnostics, aligned MMU transitions,
        // user-fault path); 20.0 KiB measured, +~10%. Ratcheted 22 -> 24 KiB
        // on 2026-10-12 (test image): keys as Windows Mobile programs see them
        // (virtual keys, D-pad repeat, press and hold); 23.2 KiB measured,
        // +~4%. Ratcheted 24 -> 26 KiB on 2026-10-12 (test image): the crash
        // box reads the 2700G's registers to draw on the plane actually on
        // screen (Windows Mobile's, at offset 0); 24.2 KiB measured, +~8%.
        // Ratcheted 26 -> 29 KiB on 2026-10-15 (test image): the CPLD's shadow
        // adopted from the shared table (Windows Mobile's at hand- over,
        // checked; item 77); 26.9 KiB measured, +~8%. Ratcheted 29 -> 38 KiB
        // on 2026-10-21 (test image): quality audit C38, every crash through
        // rp-image (the card-log line, the crash box, the fault's word and
        // SPSR). 34.4 KiB measured, +~10%. Ratcheted 38 -> 40 KiB on
        // 2026-12-08 (test image): R615, the card log's tail ring for what its
        // ring can't take (every image logs through it); 39,008 B measured,
        // +~5%. 41 KiB on 2026-12-15 (Claude's call): the alarm that is always
        // ahead of the counter (`OsTimer::alarm_surely`, the loop's hang).
        max_load: 41 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::NeverReturns,
    },
    // Ratcheted 24 -> 27 KiB on 2026-10-12 (test image): the SD driver's
    // recovery for slow and failing reads (block-by-block fallback, CMD12 +
    // CMD13 recovery, slow-clock retry), found on the card; 24.5 KiB
    // measured, +~10%. Ratcheted 27 -> 30 KiB on 2026-10-12 (test image):
    // SD DMA (the DMA channel driver and the controller's DMA path) and a
    // 64-block read row and its on-target check; 28.1 KiB measured, +~7%.
    // Ratcheted 30 -> 34 KiB on 2026-10-12 (test image): SHA-256 and HMAC
    // checked on the target and timed (opt-level 3: the hash is hot code
    // for TLS later); 32.9 KiB measured, +~3%. Ratcheted 34 -> 46 KiB on
    // 2026-10-12 (test image): the pixel paths (item 52, `rp-gfx`)
    // benchmarked and checked on the target: fills, the glass tint, alpha
    // icons, photo rows, framebuffer flushes, and the per-channel reference
    // they're compared with; 39.6 KiB measured, +~16% (left there for the
    // iWMMXt paths to come). Ratcheted 46 -> 54 KiB on 2026-10-12 (test
    // image): the interface layer (item 60 follow-on, `rp_gfx::layer`)
    // benchmarked and checked: glass, a glyph over glass, dithered and 8888
    // flushes and the per-pixel reference; 48.2 KiB measured with the slow
    // "over" path kept out of line, +~12%.
    Budget {
        image: "rp-bench",
        // Ratcheted 54 -> 75 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 67.8 KiB measured, +~10%.
        // Ratcheted 75 -> 104 KiB on 2026-10-28 (test image): the 3D
        // renderer's CPU set-up benchmarked (R88, R78 item 3: `rp-mbx3d-
        // render` whole, its frames into a stand-in bus); 96.6 KiB measured,
        // +~8%.
        // Ratcheted 104 -> 106 KiB on 2026-12-04 (test image): the 3D renderer's perspective quads and row-order textures (SPB-3a, the carousel: `Paint::Projected`, `Texture::rows_at`, the modulate word for tinted opaque textures; Claude's call, the owner's delegation 2026-11-30); 107,648 B
        // measured.
        // 106 -> 107 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 109,268 B measured.
        // 107 -> 109 KiB on 2026-12-15 (test image, R813): the 1 KiB table
        // that blends a list's see-through pixels without a divide
        // (rp_gfx::layer), and fill_over's runs; 110,988 B measured.
        // 109 -> 110 KiB on 2026-12-16 (test image, R817; Claude's call, the owner's
        // array written by the tiles that changed alone, each tile's list kept
        // changed alone, each tile's list kept (2,400 B of RAM); 112,212 B measured.
        // +1 KiB on 2026-12-26 (test image): every start clears an FIQ left
        // waiting and a stray one is named in the report (~230 B).
        // 111 -> 112 KiB on 2026-12-31 (test image, Claude's call): a
        // fault's report reads the crashed code's own stack, so it names who
        // called it (R1508); 114,152 B measured.
        max_load: 112 * 1024,
        // Zeroed RAM ratcheted to 32 KiB on 2026-10-22 (test image): LZ4's
        // table kept in static memory as the kernel keeps it (8 KiB, ADR-0001
        // "Why, and what was fixed"); 27.7 KiB measured, +~15%.
        // Ratcheted 32 -> 48 KiB on 2026-10-26 (test image): the stack
        // 16 -> 32 KiB (it overflowed into `.bss`, quality audit C90).
        // Ratcheted 48 -> 68 KiB on 2026-10-28 (test image): the binner's
        // scratch for R78 item 4's off-screen scene (18.8 KiB in `.bss`,
        // the stack holding a renderer already).
        // Zeroed RAM 72 KiB on 2026-12-16 (test image, R817): its stack 32 -> 40 KiB.
        max_zero: 72 * 1024,
        device: OnDevice::NeverReturns,
    },
    // The kernel: frame-allocator bookkeeping for 48 MiB (60 KiB), page-table
    // bookkeeping (9 KiB), stacks including a 4 KiB abort stack. Load budget
    // raised 32 -> 38 KiB on 2026-10-11 (approved): compressed RAM landed
    // (LZ4 codec, compressed page store, fault-path restore: ~8 KiB); the
    // image crate is already built for size and its printing trimmed.
    // Ratcheted to the measured 34.9 KB + ~10%.
    Budget {
        image: "rp-kernel",
        // Raised 38 -> 46 KiB on 2026-10-12 (approved): IPC (ADR-0016) landed:
        // the system-call path, migrating call and return, unwinding a faulted
        // server (~6 KB), plus the IPC test (~1.3 KB; its user programs are
        // copied into a frame at start, not a page-aligned page in the image).
        // Measured 41.3 KiB + ~10%. The handle tables are 4 KiB of zeroed RAM,
        // sized to CE5's 31 process slots, inside the existing zero budget.
        // Raised 46 -> 55 KiB on 2026-10-12 (approved): the scheduler
        // (ADR-0010) joined the kernel image: threads, events, preemption and
        // the idle loop, with two client threads in a server at once. Measured
        // 50.1 KiB + ~10%. Building the start-up code as Thumb was tried and
        // grew the image (helpers it inlined were outlined), so it stays ARM.
        // Raised 55 -> 65 KiB on 2026-10-12 under the standing rule (a planned
        // kernel subsystem lands: measured + ~10%, logged; ask if one step
        // adds over 8 KB): PE images loaded into processes (ADR-0009): parse,
        // demand page loads with relocation, W^X, the page cache's fill (~5
        // KB), plus the test's image writer and checks (~2.5 KB).
        // `rp-kernel-pe` built for size (cold: once per page per image).
        // Measured 58.9 KiB + ~10%. Raised 65 -> 76 KiB on 2026-10-12 under
        // the standing rule: supervised driver hosts (ADR-0016 step 3):
        // restart on fault with in-flight calls failed, SYS_GRANT, caller
        // identity, plus two more test processes (a host and the service
        // manager; their address spaces are 1.6 KB each of initialised data).
        // Measured 69.1 KiB + ~10%. Follow-up: address spaces allocated per
        // process at start, not static (queued). Raised 76 -> 84 KiB on
        // 2026-10-12 under the standing rule: processes started and ended at
        // run time (SYS_SPAWN/SYS_EXIT, exit cleanup, a reusable process
        // table: 5 records of 1.6 KB, initialised data). Measured 76.6 KiB +
        // ~10%. Next: region storage from a shared pool instead of 64 per
        // record (ADR queued, item 47). Lowered 84 -> 82 KiB on 2026-10-12:
        // ADR-0019 landed (item 48): regions in per-process pages, so each
        // record shrank from 1.6 KB to ~60 B (-6.0 KB), less the 300-region
        // check (+1.8 KB). Measured 76.7 KiB; the room goes back. Raised 82 ->
        // 95 KiB on 2026-10-13 (approved +10% rule): a real driver in a host
        // (item 46): the display host's image embedded (2 KB), device and
        // interrupt grants, restarts of a host's own threads, pages loaded
        // straight from the embedded file (~5.3 KB), and the test's checks
        // (~2.3 KB). 88,260 B measured. Raised 95 -> 112 KiB on 2026-10-21
        // under the standing rule (a planned step adds under 8 KB: +6.6 KB):
        // quality audit C38, every crash through rp-image: the crash's line on
        // the card (the card log's writer, ~4 KB), the crash path and the
        // fault's word and SPSR; the kernel never takes the display, so no
        // crash box. Measured 100.9 KiB + ~10%. Raised 112 -> 124 KiB on
        // 2026-11-23 under the standing rule (a planned kernel subsystem: Game
        // Mode, design B, steps G1-G3, each under 8 KB): `Vm::freeze` and its
        // check, the scheduler's freeze/thaw and its live check, and the
        // return record (A/B commit, checks, XXH32: ~2.6 KB of code, kept
        // non-generic so each caller costs a call, not a copy) with its check.
        // 115,584 B measured (104,236 before G1; the stack guard of item 5 is
        // in between). Measured 112.9 KiB + ~10%. Raised 124 -> 136 KiB on
        // 2026-11-23 under the standing rule (G8, +7.7 KB, under 8 KB): Game
        // Mode's full tier (the store's frames out to the card and back,
        // `Frames::take`, the store parked and taken back with every link
        // checked, handles rehomed) and its emulator check with a RAM stand-in
        // for the card. 128,984 B measured (121,328 after G4). Measured 126.0
        // KiB + ~8%. Raised 136 -> 152 KiB on 2026-11-23, G7a: +13.4 KB in one
        // step, over the standing rule's 8 KB, **approved** (R388). Game
        // Mode's one program, its cache and DMA calls (a chain read from the
        // game's own memory, checked, split and translated, the channel
        // started; the game's way out taking it all back), the embedded test
        // game (1.5 KB), the kernel stacks' guard and check, and the DMA HAL
        // now linked into the kernel. Trimmed first (147,240 -> 143,592 B):
        // the channel's stop read as one bit, not the HAL's streaming `done`;
        // one copy of the chain splitter; the channel kept out of `RUN`, so
        // that record went back to `.bss`. 130,176 B before (138ddc6f),
        // 143,592 B measured. Measured 140.2 KiB + ~8%. G7a-2 (2026-11-23)
        // inside it: 147,564 B after its first batch; its second (the game's
        // second thread, clock profiles, write-allocate sections, the
        // profiler) measured 159,180 B, so trimmed first: `with_vm` a shim
        // over one non-generic body (it was copied into each of ~40 callers):
        // 146,008 B with all of it.
        max_load: 152 * 1024,
        // Raised 100 -> 112 KiB with the load budget (approved): the 12 KiB
        // compression buffers live here, not on a kernel stack (on the 4 KiB
        // abort stack they overflowed into the frame allocator). Raised 112
        // -> 120 KiB on 2026-10-12 (approved): the scheduler's thread and
        // event tables (4.3 KiB). Already cut to fit: thread contexts on each
        // thread's own stack (512 B for 128 threads, not 5 KiB), the port
        // table without `Option`, and callers' slots kept in their kernel
        // stack frames, not an IPC table. Measured 112.9 KiB + ~6%. Raised
        // 120 -> 128 KiB on 2026-11-23 under the standing rule (G8): the
        // compressed store's frame set (2 KiB, one bit a frame: the tier's
        // page map, no table a page) and the tier's map while a game runs
        // (2.4 KiB: the store parked, a hash a run). 123,844 B measured.
        // Measured 120.9 KiB + ~6%.
        max_zero: 128 * 1024,
        device: OnDevice::NeverReturns,
    },
    // The display+input driver host (ADR-0016, item 46): a user process
    // embedded in the kernel image, so it counts against that budget too.
    // First budget = measured + ~10% (1,140 B of code, no data; its stack
    // is the kernel's mapping, not the image's).
    Budget {
        image: "rp-display-host",
        max_load: 1280,
        max_zero: 256,
        device: OnDevice::NeverReturns,
    },
    // Game Mode's test game (G7a), embedded in the test kernel and started
    // there as Game Mode's one program. First budget = measured + ~10%
    // (992 B of code, no data; its stack and large region are the kernel's
    // mappings, not the image's).
    // Raised 1088 -> 1536 B on 2026-11-23 (a test image, ratcheted freely):
    // G7a-2's checks (the media unit, a timed sleep, the I-cache lock, four
    // more refusals). 1,396 B measured + ~10%.
    // Raised 1536 -> 2624 B on 2026-11-23 (a test image, ratcheted
    // freely): G7a-2's second batch (the second thread, the clock
    // profiles, write-allocate sections, the profiler's drain and its
    // samples checked, six more refusals). 2,384 B measured + ~10%.
    // Raised 2624 -> 3776 B on 2026-12-04 (a test image, ratcheted
    // freely): O4c-5's checks under the runner's grants (the board page,
    // every megabyte of a region sized by free memory, the run log, the
    // bulk chain and a read of the 2700G's memory, the audio ring, seven
    // more refusals). 3,428 B measured + ~10%. Raised 3776 -> 4416 B on
    // 2026-12-11 (test image, ratcheted freely): no code of its own
    // changed; its shared crates at opt-level "z" (R690); 4,012 B
    // measured + ~10%. Raised 4416 -> 5056 B on 2026-12-28 (test image):
    // 4,576 B measured + ~10%.
    Budget {
        image: "rp-game-probe",
        max_load: 5056,
        max_zero: 256,
        device: OnDevice::NeverReturns,
    },
    // The Windows Mobile personality (ADR-0043), a file on storage read
    // only when an old program starts, never part of the OS image. 512 KiB
    // with what it zeroes (the decision of 2026-12-28; 128 before 3D,
    // sound and a program's recording were in it), held only while an old
    // program runs: `emu-game --ce` compares the free memory after.
    Budget {
        image: "rp-ce",
        max_load: OLD_PROGRAMS - 4096,
        max_zero: 4096,
        device: OnDevice::NeverReturns,
    },
    // Threads test harness (ADR-0010): scheduler tables (~4 KiB, .bss) and
    // the harness itself; one image per subsystem's test keeps each budget
    // honest instead of piling every test into one image.
    Budget {
        image: "rp-threads",
        // First budget = measured + ~10% (13.2 KiB load; 26.4 KiB zeroed: boot
        // stacks, scheduler tables, 128 thread contexts). Raised 15 -> 17 KiB
        // on 2026-10-11 (approved): the user-mode preemption test (16.0 KiB
        // measured, ratcheted +~9%). Raised 17 -> 27 KiB on 2026-10-11
        // (approved): ADR-0010's mutexes with priority inheritance (~2 KiB of
        // scheduler code), the user-fault path, lazy iWMMXt switching (~1.3 KiB
        // of HAL code, in this image only) and interrupts as waitable objects,
        // plus their live tests (23.9 KiB measured, +~10%). Ratcheted 27 -> 32
        // KiB on 2026-10-12 (test image, the rule): results teed into the run
        // log and a return to the loader, so the real X51v's switch and
        // interrupt numbers reach the PC, plus the shared crash path; 28.1 KiB
        // measured, +~10%. Ratcheted 32 -> 40 KiB on 2026-10-20 (test image):
        // the card log for every run the loader starts (rp_hal_x51v:cardsink,
        // quality audit C24: each line onto the SD or CF card the loader set
        // up, ~4.5 KiB of sector writes and the sync); 33.5 KiB measured, +
        // ~10%. Ratcheted 40 -> 44 KiB on 2026-12-13 (test image rule):
        // kernel-mode preemption's live test (R779 M1a: a held section and a
        // spinner cut on time) and the masked switch point; 41,600 B measured,
        // + ~8%.
        max_load: 44 * 1024,
        // Lowered 30 -> 27 KiB on 2026-10-12: thread contexts moved onto the
        // threads' own stacks (24.3 KiB measured, +~10%). Ratcheted 27 -> 31
        // KiB on 2026-10-15 (test image rule): 255 threads instead of 128
        // (the vote), the scheduler's and HAL's per-thread tables; 27.9 KiB
        // measured, +~10%.
        max_zero: 31 * 1024,
        device: OnDevice::Returns,
    },
    // Quantum test image (ADR-0010 amendment): touch latency, frame timing
    // and switch cost under each time-slice policy. First budget =
    // measured + ~10% (30.2 KiB load; 24.4 KiB zeroed: boot stacks,
    // scheduler tables, 128 thread contexts).
    Budget {
        image: "rp-quantum",
        // Ratcheted 34 -> 39 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 34.7 KiB measured, +~10%.
        // 40 KiB on 2026-12-15 (Claude's call): the alarm that is always
        // ahead of the counter (`OsTimer::alarm_surely`, the loop's hang).
        max_load: 40 * 1024,
        // KiB on 2026-10-15 (test image rule): 255 threads instead of 128
        // threads' tables; 27.3 KiB measured, +~10%.
        max_zero: 31 * 1024,
        device: OnDevice::Returns,
    },
    // Diagnostics only, never part of the OS: register names and report text
    // dominate. Built for size (opt-level "s"). Raised 40 -> 45 KiB on
    // 2026-10-11 (approved): the run log and return-to-loader path
    // (ADR-0012), 40.9 KiB measured, +~10%. Ratcheted 45 -> 53 KiB on
    // 2026-10-11 (test image, the rule): the card's FAT32 root listing
    // (ADR-0013), 47.5 KiB measured, +~10%. Ratcheted 53 -> 60 KiB on
    // 2026-10-12 (test image): the PC Card registers and CF line, and the
    // exFAT reader for SDXC cards (the probe's emulated card is exFAT); 54.6
    // KiB measured, +~10%. Ratcheted 60 -> 70 KiB on 2026-10-12 (diagnostics
    // image): the pixel paths' benchmarks and on-target check (item 52), so
    // the real X51v measures them too; `Dirty::add` rewritten as a loop on
    // the way (-1.8 KB); 64.1 KiB measured, +~9%. Ratcheted 70 -> 77 KiB on
    // 2026-10-15 (test image): DMA transfers of any length streamed through
    // each channel's ring (storage speed-ups item 1) on top of the DMA
    // channel map; 70.0 KiB measured, +~10%.
    Budget {
        image: "rp-probe",
        // Ratcheted 77 -> 85 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 77.1 KiB measured, +~10%.
        // Ratcheted 85 -> 96 KiB on 2026-10-22 (test image): the
        // performance gate's CPU benchmarks (cache walk, copy and prefetch
        // sweeps, SRAM patterns, DMA as a copy engine); 85.3 KiB measured.
        // Ratcheted 96 -> 100 KiB on 2026-10-22 (test image): the card log
        // no longer waits on a busy card (quality audit C59: sends, polls,
        // catches up at check-ins); 96.4 KiB measured.
        // Ratcheted 100 -> 112 KiB on 2026-10-22 (test image): the multiply
        // by multiplier size rows and LZ4's event counts (ADR-0001 "Why,
        // and what was fixed"); 102.3 KiB measured, +~10%.
        // Ratcheted 112 -> 182 KiB on 2026-12-12 (test image): the music
        // player's MP3 decoder measured on the X51v (R708 step 4): rp-mp3's
        // code and tables (Huffman lookups, the transforms' constants, the
        // compiler-built n^(4/3)) and a second of LAME-made sound (16.7 KB)
        // checked by hash; 165.7 KiB measured, +~10%.
        // Ratcheted 182 -> 530 KiB on 2026-12-13 (test image): the player's
        // newer decoders measured on the X51v (R758, boot/suite/src/codecs.rs):
        // rp-aac with SBR, rp-vorbis, rp-opus with SILK, rp-flac (their code
        // and tables, the same rp-today carries) and seven fixtures (49 KB)
        // checked by hash; 481.2 KiB measured, +~10%.
        max_load: 530 * 1024,
        // Zeroed RAM ratcheted 20 -> 40 KiB on 2026-10-22 (test image): a
        // 32 KiB stack (the device's runs used 16,076-16,268 of 16 KiB and
        // one crashed); 35.7 KiB measured, +~12%.
        // Ratcheted 40 -> 48 KiB on 2026-10-22 (test image): LZ4's table kept
        // in static memory as the kernel keeps it (8 KiB); 43.7 KiB measured.
        // Ratcheted 48 -> 74 KiB on 2026-12-12 (test image): the MP3
        // decoder's state and a frame's PCM in static memory (24 KiB, so no
        // stack frame holds them); 67.5 KiB measured, +~10%.
        // Ratcheted 74 -> 356 KiB on 2026-12-13 (test image): the newer
        // decoders' zeroed work, the shared 128 KiB arena and FLAC's 128 KiB
        // block, in static memory; 323.6 KiB measured, +~10%.
        max_zero: 356 * 1024,
        device: OnDevice::Returns,
    },
    // Bring-up: the USB link test (ADR-0012 U1): 17.9 KiB measured, +~10%.
    // Ratcheted 20 -> 22 KiB on 2026-10-12 (test image): the crash box
    // reads the 2700G's registers to draw on the plane actually on screen
    // (Windows Mobile's, at offset 0); 20.5 KiB measured, +~7%.
    // Ratcheted 22 -> 25 KiB on 2026-10-16 (test image): the UDC driver's
    // double-buffered endpoints, settled OUT reads and DMA hand-off (item
    // 74); 22.2 KiB measured, +~10%.
    Budget {
        image: "rp-usb",
        // Ratcheted 25 -> 34 KiB on 2026-10-21 (test image): quality audit
        // C38, every crash through rp-image (the card-log line, the crash
        // box, the fault's word and SPSR). 30.2 KiB measured, +~10%. 34 ->
        // 36 KiB on 2026-12-07 (test image): it presents itself by the host
        // controller's SE0 unplug, as the loader does (R572; GPIO2 does
        // nothing on the X51v), 34,860 B measured. 36 -> 37 KiB on
        // 2026-12-28 (test image; Claude's call): the running OS's own
        // product id and the device side it shares with the cards on the PC
        // (finding 25), 36,868 B measured, 4 over.
        max_load: 37 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::NeverReturns,
    },
    // Bring-up: the resident loader (ADR-0012 U3): 19.6 KiB measured, +~10%.
    // It must also stay inside its 1 MiB home (boot/loader/link.x). Ratcheted
    // 22 -> 41 KiB on 2026-10-11 (test image, the rule): SD card writes and
    // the FAT32 copy-then-swap (ADR-0013), ~37 KiB measured. Ratcheted 41 ->
    // 52 KiB on 2026-10-12 (test image): the SD card as a USB drive
    // (ADR-0014: composite descriptors, the Bulk-Only/SCSI stack, 2.6 KiB of
    // it in rp-usb-msc), 46.6 KiB measured, +~10%. Ratcheted 52 -> 58 KiB on
    // 2026-10-12 (test image): card diagnostics over USB (`drive status`,
    // `card scan`), which found the slow card block, and the USB layout
    // fallback; 52.2 KiB measured, +~10%. Ratcheted 58 -> 70 KiB on
    // 2026-10-12 (test image): creating files on the card (rp-fat: long
    // names, ~N short names, root growth; ~5 KiB) and the SD driver's
    // slow-read recovery; 62.0 KiB measured, +~10%. When rp-fat moves into
    // the OS it counts against rp-kernel's strict budget. Ratcheted 70 -> 78
    // KiB on 2026-10-12 (test image): card repair tools (scrub, repair,
    // peek), SD hot swap and the lock switch; 70.3 KiB measured, +~10%.
    // Ratcheted 78 -> 87 KiB on 2026-10-12 (test image): card folders (paths,
    // mkdir, put creating parents) and the backlight command; 79.0 KiB
    // measured, +~10%. Ratcheted 87 -> 96 KiB on 2026-10-12 (test image):
    // exFAT reading and writing for SDXC cards (put and crash reports on
    // either file system, ~16 KiB at opt-level 3); the loader is now built
    // for size like the other cold images, which took 11 KiB back; 89.8 KiB
    // measured, +~7%. Ratcheted 96 -> 104 KiB on 2026-10-12 (test image;
    // never in a release, docs/security.md): CompactFlash (driver, `cf`, the
    // drive's second unit) and exFAT folders; 98.2 KiB measured, +~6%.
    // Ratcheted 104 -> 112 KiB on 2026-10-12 (test image): audio (I2C, the
    // WM8750, I2S streamed from a DMA ring, the headphone jack) for the
    // `tone` command; 104.6 KiB measured, +~7%. Ratcheted 112 -> 124 KiB on
    // 2026-10-12 (test image): browsing the card from the PC (`ls`, `get`)
    // and the read-only file system check (`card check`, FAT32 and exFAT);
    // 118.0 KiB measured, +~5%. Ratcheted 124 -> 128 KiB on 2026-10-12 (test
    // image): SHA-256 fingerprints, idling, `rm`; 124.7 KiB measured.
    // ADR-0015 (Thumb for cold code, proposed) would give ~20 KiB of the
    // loader back. Lowered 128 -> 101 KiB on 2026-10-12: built as Thumb
    // (ADR-0015, accepted), 124.7 -> 92.0 KiB; measured + ~10%. Raised 101 ->
    // 112 KiB on 2026-10-13 (approved +10% rule): the drive's overlapped
    // reads and read-ahead (item 58: the card's DMA waits send the previous
    // chunk to the PC); 104,476 B measured. Room for DMA writes and ACMD23
    // next. Raised 112 -> 116 KiB on 2026-10-16 (approved): the CPLD's shared
    // shadow table at hand-over (items 72/77: ~750 B, the driver every
    // program uses) and its diagnostics (`handoff`, the shadow in `cpld`:
    // ~830 B); 116,276 B measured after a 364 B trim. The loader never ships
    // (docs/security.md). A loader diet (diagnostics whose questions are
    // answered, e.g. the raw `cpld` dump) is queued for the next time it
    // needs room, before any further raise. Lowered 116 -> 112 KiB the same
    // day by the loader diet: the audio check (`tone`, the WM8750, I2C, I2S
    // streaming, the headphone jack; 3.5 KiB) moved to its own test image,
    // rp-tone; 112,680 B measured. Raised 112 -> 124 KiB on 2026-10-20
    // (approved): the card log for every run (quality audit C24): the loader
    // reserves each run's rplog/<image>-NNNN.txt on the SD and CF cards
    // (rp-fat's reserve, the cleanup of old ones), leaves the state for the
    // program, closes the log when the run comes back (or at the next start),
    // and `ls`/`get` read the CF card (`cf:`) for the half a program kept
    // there; one copy of the file systems for both cards. 121,224 B measured
    // (Thumb). Raised 124 -> 128 KiB on 2026-10-25 (approved): the CF card's
    // write timing (the ruling A, R28: rule M for writes, measured once per
    // card on its own test sectors and kept in rplog/cfwrite.txt), after the
    // CF drive's guard and put (ruling A, ADR-0014); 128,222 B measured
    // (Thumb). Ratcheted 128 -> 156 KiB on 2026-10-25 (test image, ADR-0013's
    // rule; ADR-0036): FAT12 and FAT16, the boot-file guard on every format
    // (exFAT's entry sets, bitmap and boot region), the formatter
    // (`rp_fat::mkfs`: FAT12/16/32 and exFAT, the up-case table's ranges) and
    // the `format` command; 145,926 B measured (Thumb), + ~9%. 156 -> 244 KiB
    // on 2026-10-25 (approved 2026-10-26, R55) (ADR-0037, R53): the cards
    // over MTP (`rp-usb-mtp`'s responder, its card layer on rp-fat's node
    // layer, the loader's glue and the keypad for a format's yes); one disk
    // type for the drive and MTP keeps rp-fat built once (9 KB saved);
    // 228,650 B measured (Thumb), + ~9%. Ratcheted 244 -> 248 KiB on
    // 2026-12-02 (test image, ADR-0013's rule): MTP's data by the UDC's DMA
    // (quality audit C86: the responder's whole packets, the drive's hooks
    // shared), the card's AU for `format` (C84), the PC's name kept on the
    // card (C87), the timed SD power-up (C76); 250,836 B measured (Thumb).
    // Ratcheted 248 -> 250 KiB on 2026-12-02 (the same rule): the drive's
    // record of what the PC saw, kept across a run (C82), and a folder
    // another writer left unable to grow re-placed before MTP writes into it
    // (C85); `settle` kept out of line didn't shrink it; 254,176 B measured
    // (Thumb). Ratcheted 250 -> 254 KiB on 2026-12-04 (the same rule): the OS
    // build started from the card (docs/design/os-build.md O2: the manifest
    // read and the image checked by SHA-256 before it may run, the countdown
    // and Record to stay); built as Thumb it grew 688 B more, so it stays
    // ARM; 257,872 B measured.
    Budget {
        image: "rp-loader",
        // 255 KiB on 2026-12-06 (Claude's call; a development tool,
        // never shipped): the card log's vouching says why a card is
        // left for the PC to re-read (R556: GitHub's emulator job failed
        // on a refusal no line named); 260,236 B measured. 255 -> 258
        // KiB on 2026-12-08 (the same call): R615, the card log's tail
        // ring and its spill after a note at the run's close; 261,576 B
        // measured, +~1%. 258 -> 260 KiB on 2026-12-11 (the same call):
        // the loader back at opt-level "s" (R690 had built it at "z",
        // 258,992 B, but its main's frame grew 7,088 -> 9,808 B and the
        // deepest stack path passed the stack rule's 75%); 265,288 B
        // measured. R691: shrink main's frame so "z" fits the stack,
        // then this comes back down.
        max_load: 260 * 1024,
        // Zeroed RAM 20 -> 36 KiB on 2026-10-25 (approved): the loader's
        // stack 16 -> 32 KiB, after the CF card's timing searches at the
        // attach overflowed 16 (17,376 B deepest; quality audit C83); 36,656
        // B measured, the stack in its own 1 MiB home. 36 -> 42 KiB on
        // 2026-11-07 (approved 2026-11-07; quality audit C89,
        // docs/reports/decisions-2026-11-06.md): the two card LUNs moved from
        // main's frame into static slots (5.6 KiB), so the stack's deepest
        // path fell 87% -> 67%; the same bytes, counted here instead of in
        // the stack. 42,304 B measured.
        max_zero: 42 * 1024,
        device: OnDevice::Loader,
    },
    // Test image: the crash path (panics on purpose); 6.6 KiB measured, +~10%.
    // Ratcheted 8 -> 14 KiB on 2026-10-12 (test image): it now draws the
    // crash box every image draws (the console and font), on a plane it
    // moves to offset 0 as Windows Mobile leaves it; 12.9 KiB measured, +~9%.
    // Ratcheted 14 -> 20 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 17.5 KiB measured, + ~10%.
    // Ratcheted 20 -> 23 KiB on 2026-10-21 (test image): its data-abort
    // variant (RP_CRASH_DATA) is 20,668 B with C38's crash path, caught by
    // the variant size check (quality audit C45); + ~10%.
    // Ratcheted 23 -> 26 KiB on 2026-10-22 (test image): built with frame
    // pointers and the backtrace walker (ADR-0001), its run-limit variant
    // (RP_CRASH_RUN_LIMIT) is 23,768 B; + ~10%.
    // Ratcheted 26 -> 29 KiB on 2026-12-15 (test image): its misaligned
    // doubleword variant (RP_CRASH_LDRD, K11 / R790) with frame pointers is
    // 26,960 B; + ~10%.
    Budget {
        image: "rp-crash",
        max_load: 29 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: the soft run limit (runs forever on purpose); 7.8 KiB
    // measured, +~10%; then 9 -> 10 KiB (2026-10-14): every image now
    // reports its deepest stack on the way back to the loader (formatting
    // linked in), 9.1 KiB measured.
    // Ratcheted 10 -> 20 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 17.4 KiB measured, + ~10%.
    Budget {
        image: "rp-hang",
        max_load: 20 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::NeverReturns,
    },
    // Test image: shows a UI concept picture on the real panel for 20 s,
    // then returns. Almost all of it is the 600 KiB picture (480 x 640
    // RGB565); 609.6 KiB measured, the picture fixed in size.
    Budget {
        image: "rp-picture",
        max_load: 640 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: plane blending at scan-out (overnight item 60); the scene
    // is generated, not stored. 19.2 KiB measured, + ~10%. Ratcheted 22 ->
    // 34 KiB on 2026-10-12 (test image): stage F draws the scene through
    // `rp-gfx` (layer, glyph masks, dirty flushes: ~4 KiB of the library, ~4
    // KiB of scene code) and times each stage's drawing; 29.7 KiB measured,
    // + ~14%. Test image (item 68): steps the 2700G's chip-select timing and
    // verifies 2700G memory at each step. Budget set from the first build;
    // 2026-10-19 with a 2D fill check per step and the soak (the 2D engine's
    // driver): 18.2 KiB measured, + ~13%. Ratcheted 21 -> 29 KiB on
    // 2026-10-20 (test image): the card log for every run the loader starts
    // (rp_hal_x51v:cardsink, quality audit C24: each line onto the SD or CF
    // card the loader set up, ~4.5 KiB of sector writes and the sync); 26.3
    // KiB measured, + ~10%. Test image (reminder R8): the CPLD's bus timing,
    // reads stepped and a watched backlight blink. 30.1 KiB measured
    // (2026-10-24), + ~13%.
    Budget {
        image: "rp-cpldbus",
        max_load: 34 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    Budget {
        image: "rp-cs3bus",
        // Ratcheted 29 -> 32 KiB on 2026-10-22 (test image): rp-image's
        // finish prints the deepest stack on serial when no loader is
        // there (quality audit C50); 29.1 KiB measured, + ~10%. Ratcheted
        // 32 -> 40 KiB on 2026-10-27 (test image): run 2's grid of every CS3
        // timing combination (reminder R3) and its screen label; 37.9 KiB
        // measured, + ~5%.
        // 40 -> 41 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 41,732 B measured.
        // 41 -> 42 KiB on 2026-12-25 (test image, R847: one shared path
        // for every lock, as rp-refresh); 41,992 B measured.
        // 41 -> 42 KiB on 2026-12-25 (test image, R1110): timed waits
        // that end with the timer dead, the crash's last line on the card;
        // 42,104 B measured.
        // 42 -> 43 KiB on 2026-12-31 (test image, R1335): the locks' shorter
        // way in and out; 43,072 B measured.
        max_load: 43 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Ratcheted 34 -> 40 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 39.5 KiB measured, + ~10%.
    Budget {
        image: "rp-blend",
        // Ratcheted 40 -> 47 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 42.6 KiB measured, +~10%.
        // Ratcheted 47 -> 52 KiB on 2026-10-24 (test image): the scale
        // variant loads the scaler's filter (quality audit C73); 47.7 KiB
        // measured, +~10%.
        // Ratcheted 52 -> 62 KiB on 2026-10-25 (test image): run P9d, the
        // scaler filter computed for any scale (rp_drv_mbx_display::filter,
        // quality audit C73), its stripe pattern and steps; 56.3 KiB
        // measured, +~10%.
        // Ratcheted 62 -> 68 KiB on 2026-12-08 (test image): the 2700G
        // unknowns' runs (the register load list, the keys, cursor, gamma
        // tables and chains, blend-0011 to -0015) grew the filter variant
        // (RP_BLEND_FILTER with RP_BLEND_SECONDS) to 63,624 B, 136 over,
        // which only GitHub's emulator job builds (its run on 7cbbaae7);
        // 62.1 KiB measured, + ~10%.
        max_load: 68 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (ADR-0021): the shell's Today screen. Carries the 450 KiB 4:2:0 wallpaper and ~33 KiB of glyphs (the OS will load both from flash or the card instead). 538.5 KiB measured (450 KiB of it the wallpaper), + ~10%. Zeroed RAM 20 -> 30
    // KiB (2026-10-14): its stack is 24 KiB, not 16 (the shell's frame and the GPU renderer's tables on it; 12.6 of 16 KiB used on the device), 26.1 KiB measured. 592 -> 610 KiB (2026-10-15, test image): the Today screen on the graphics service
    // (ADR-0030: rp-graphics with the 3D renderer it owns, ~10.7 KiB of code); 596.0 KiB measured, + ~10% of the code (the wallpaper isn't code). 610 -> 780 KiB (2026-10-17, test image): the six weather pictures of the Today screen are baked in
    // until the card can supply them (one 175 x 120 and five 58 x 40, straight ARGB8888, 139 KiB); 599.4 KiB measured without them, 727.0 KiB with, + ~7%. 780 -> 900 KiB (2026-10-17, owner: the big icon looked small): the icons are cropped to what
    // is drawn and scaled to the mock-ups' boxes (the big one 250 x 174, 170 KiB, the small ones 66 px wide); 833.8 KiB measured in all, + ~8%. Zeroed RAM 30 -> 46 KiB (the same day): its stack 24 -> 40 KiB, 23.5 KiB of it used (96%) and a deeper
    // path froze the device. Zeroed RAM 46 -> 36 KiB (the same day, stack audit): 22 KiB of that depth was `main`'s frame holding the long-lived objects; they are in `rt::Slot`s in `.bss` now (19 KiB, counted here) and the stack is 12 KiB, 6.0 of
    // it used (50%): 32.8 KiB in all, + ~10%. Then 36 -> 31 KiB: the graphics service's 3D state (~5 KiB, unused here) is lent only by programs that use 3D: 27.9 KiB, + ~11%. Then 31 -> 40 KiB: the 16-bit wallpaper comparison keeps its dither rows
    // in `.bss` (7.5 KiB, off the 12 KiB stack): 35.4 KiB, + ~13%. Kept at 900 KiB with the Weather app (2026-10-30): the app, the shared weather model and the sample's icons (seven at row size, five at card size) came to 919 KiB, and with its .bss
    // and stack ran over the vector page (it never took the screen in the emulator; the end-of-area check below came from that). The pictures are now run-length packed and unpacked at start into the RAM pool (R129): -48 KiB loaded. 2026-10-30, the
    // Weather app's speed and room sheets: the wallpaper is packed (460,800 -> ~137,500 bytes, unpacked into the RAM pool at start), 586 KB loaded; zeroed RAM 40 -> 48 KiB for the 2D renderer's per-command background keys and clips (~5.6 KiB in
    // `.bss`): 42.9 KiB measured, + ~12%. The load budget stays 900 KiB: the room is for settings, the keyboard and the radar. 2026-10-31: zeroed RAM 48 -> 56 KiB for the seven icon packs read from the SD card (their picture tables, 66 a pack, ~5.5
    // KiB) and the dock link's question buffer: 52.2 KiB measured, + ~7%. Then 56 -> 64 KiB: the stack 12 -> 20 KiB (the card read; 54.3 KiB with the pack tables in `.bss` + 8). Then 64 -> 72 KiB: Hourly's 49 curve pieces' table, the station's and
    // the real radar's state (64.5 KiB measured, + ~11%). Then 72 -> 80 KiB: the stack 16 -> 24 KiB (today-0036 on the X51v overflowed 16 KiB decoding the real radar's PNG tiles; 74.9 KiB with it). Then 80 -> 84 KiB (option C, 2026-10-31): the
    // picture store's table (96 slots, 1.9 KiB) beside R146's pack tables until they go (82.0 KiB measured); back down when they do. Then 84 -> 76 KiB (option C's step 6): the pack tables, the built-in pictures' and the 49 line pieces' descriptions
    // gone, a frame 208 commands not 256 (68.1 KiB measured, + ~11%). Then 76 -> 80 KiB on 2026-11-09 (test image): the 2D renderer's glyph pairs 16 -> 32 slots (R172's return leg: Today with the sky and Weather in both looks draw 25 pairs; each
    // slot's glyph table cut 160 -> 130 entries and one 256-byte chunk table for all, ~3.4 KiB more in `.bss`); 78.6 KiB measured. Then 80 -> 84 KiB on 2026-11-13 (test image): the organiser apps' state in the shell (the targets on screen, the
    // calculator, the form's numbers: 1.9 KiB; their store and lists are in the RAM pool); 80.9 KiB measured. The zeroed RAM and stacks lie above the image area since the same day (boot/link.x, `__ram_at`), so the area holds the loaded bytes.
    // Loaded bytes 900 -> 912 KiB on 2026-11-14 (test image): the organiser store on the card (shell/today/src/organiser.rs and the loop's load and save) brought the image to 909,936 B and its look-check variant (the replay and the look judge built
    // in) to 923,164 B, 1,564 B over 900 KiB (emu-today's look check refused it). The image area holds 950,272 B and the span check below holds every build to it. 2026-11-14: 920 KiB (938,380 B plain) for the version 2 apps' host, kit and the 30 px
    // title font while the version 1 apps are still in the image; the apps leave the image as their own programs (2026-11-14), which brings it back down: with them out, 880,920 B plain (the program host and the title font in), so 880 KiB.
    // 2026-11-14 evening: 912 KiB (approval), for the design language's version 3 materials: the window glass and the light gel keys (six panel arts, ~13 KB), the window backdrop's painter and the renderers' floor; 913,936 B measured with them. The
    // image area holds 950,272 B. 912 -> 916 KiB on 2026-11-24 (test image): an app's window opening on the 2D engine's layers (R395: the shell's capture, steps and landing, the renderer's plain card copy, band and record of what a show left, a
    // capture in any number of parts, the run log's "open:" line): 923,484 B plain (+4,408 over 919,076), its look-check variant ~935.0 KB, past 912 KiB. Cut first: `Show`'s band a row count (a rectangle grew every frame's command slots, +2 KiB
    // zeroed RAM), the list check a plain comparison (no second `changed_areas`), the renderer's rectangle checks out of line. 916 -> 920 KiB on 2026-11-25 (test image): the 2D renderer skips what a later fill or panel's clear writes over (R414,
    // Notes' paper): 940,408 B plain measured, +2,424 over 916 KiB. 920 -> 928 KiB, the image area itself, on 2026-11-25 (test image): the apps' moving lists composed by the 3D core (R414 build step 4, docs/design/list-3d-compose.md): the compose
    // (rows ring, tile kinds, the per-tile objects) and the 3D renderer's set-up and slot code this 2D-only image never linked, ~+24 KB with the scene's room kept for reuse. Cut first (ADR-0005 rule 8, cold code for size): the graphics service
    // (control code), the touch calibration's fit, and the image's `main` (start-up and the loop's glue), map keeping and page building at size, ~-18 KB: 947,240 B measured (3.0 KB inside the area). Its look-check variant (+13.9 KB) was already
    // past the area before this step (~954 KB): a follow-up. 928 -> 936 KiB on 2026-12-01 (Claude's call), the first step past the old area that R208 opened (the area is 4,064 KiB now; this budget stays the ratchet): P7's kept forecast (R155: the
    // card file's read and write, the shell's rules, its log lines), ~5.3 KB, 954,772 B measured. Past 928 KiB the image loads only on a loader built since R208: the next kit installs it first (R208's row). 936 -> 944 KiB on 2026-12-01 (Claude's
    // call): R442 L4's cross-fade (approval the same day): the service's fade (~1.2 KB: start, step, end) and the loop's call to it, which moved the inlining of the image's 129 KB `main` by ~2.4 KB however it was written (out of line, an exact wake
    // or the 1 ms one: within 72 B of each other); 961,744 B measured, ~5 KB left for the next step. 944 -> 952 KiB on 2026-12-01 (Claude's call): R447, Auto's set-time picker (the pick of look sheet item 11, A): the picker's panel, keys and taps,
    // the sheet's time keys, the record's version 3 and the day/night rule for either order, ~6.4 KB: 971,448 B measured. Tried first: the picker's functions out of line (`inline(never)`), +524 B worse, taken out. ~4.4 KB left for the next step.
    // 952 -> 960 KiB on 2026-12-02 (Claude's call): R465, the 2D picture cache's uploads staged in SRAM and sent by DMA (run E: 29.6 ms a MiB against the CPU's 40.5). 974,360 B before, 979,776 B with it (+5.4 KB: the DMA engine's copy path, never
    // linked here before (arm, done, abort, the chain's top-up, ~2.4 KB), the staging (~1.5 KB), the run-log line). Tried first: the CPU's store out of line, +4.6 KB worse, taken out; the sender optimized for size, -100 B, kept. ~3.2 KB left for
    // the next step. 960 -> 968 KiB on 2026-12-03 (Claude's call): R469, Weather in the one app frame (approval 2026-12-03): the kit's band, its three-dot menu and About page drawn by the shell, the kit foot tabs (the old header, tab strip and
    // Station button gone). 979,776 B before, 982,880 B the plain image and 984,444 B the replay-profile variant with it (+3.1 KB; the variant 1.4 KB over 960 KiB). The parts are the kit's, the same code the programs draw with (no copy of the
    // menu's drawing). ~6.6 KB left for the next step. 968 -> 1008 KiB on 2026-12-04 (Claude's call): the OS build's O3 (2026-12-04): the system's settings kept on the card (two sectors in turn), the wallpaper pack read and shown, the user's own
    // JPEG made the wallpaper once (rp_pim's decoder, ~10 KB, the largest part), the glass at eleven darknesses, the desktop host and the keyboard routed to a desktop's Start. 987,532 B before, 1,063,260 B first built. Cut first: rp-fat compiled
    // twice (the new card code took `&mut &mut SdCard`: taken by reference now, -33 KB), the system's log lines as the record's numbers, not derived `Debug` text (-3 KB), the new cold code built for size (-1 KB): 1,026,024 B measured, ~6 KB left
    // for the next step. Classic itself is its own program (57 KB, rp-app-classic), none of it here. 1008 -> 1024 KiB on 2026-12-04 (Claude's call): the kernel under the shell (os-build.md O4a, CE 6.0's model: the shell in the kernel's image): the
    // kernel's map built and switched to, the first-level table moved into on-chip SRAM, the frame allocator and the page tables' code (rp-kernel-mm, the test kernel's own), the OS's RAM lent and given back; and the HAL's DMA taking physical
    // addresses (`devmap::pa`) so the 2700G's uploads run under the kernel's map. 1,026,024 B before, 1,041,624 B with it (+15.6 KB). 1091 KiB on 2026-12-04 (Claude's call): Game Mode under the shell (os-build.md O4b): the scheduler, the game's
    // process (the VM's fault, map, unmap and copy-on-write paths over the kernel's frames, 26 KB), the PE loader, LZ4 both ways and the compressed store (the freeze), G7's checked calls ported from the test kernel (cache, DMA, threads, clocks,
    // I-cache, profiler: 34 KB with the run's setup and take-back), and the shell's hand-over through G6's mode manager (rp-mode: the one way in and out, the 5 s watchdog); 1,116,788 B measured (+75.2 KB). Shrunk before measuring: the image's page
    // rights as a byte each and the copy page out of the kernel's record (12 KB of loaded `.data` moved to `.bss`). 1092 KiB on 2026-12-04 (Claude's call): O4c's kernel side so far: a DMA chain's memory asked once a contiguous run, not once a page
    // (`GameMemory:: span`), and a game image linked at the large region mapped there (os-build.md O4c-6: the runner's modules reach it with a plain branch); 1,117,380 B measured (+592 B). Found on the way: a field with a non-zero start value moved
    // the 5 KB loaded-image record from `.bss` into the file (kept zero: a flag, not an address). 1112 KiB on 2026-12-04 (Claude's call): O4c-5, the kernel's grants for the port runner: every window, the 2700G's sections, their clocks, the board
    // page, the image area's tail and the large region sized by free memory, the shell's DMA channels lent, the bulk chain call (3.4 KB), the audio ring's calls (2 KB with the HAL's ring start at a physical address), the run log call (1 KB) and the
    // HAL's safe lends (the kernel forbids `unsafe`); 1,137,768 B measured (+20.4 KB), all code, no one part over 3.4 KB. 1136 KiB on 2026-12-04 (Claude's call): Game Mode's full tier (os-build.md O4c-6c): the swap card (the tier's runs through the
    // card driver, which the shell and the kernel now share as one type, `CardHost`: a second copy for the kernel's DMA engine had cost 6 KB more), ChaCha12 and the key's SHA-256, the tier's out and back with the frozen table's rehoming (built for
    // size: they run once a game), the swap file's finding and making, the card log's hold; 1,159,728 B measured (+21.96 KB) for the game's 3.6 MiB of the shell's store freed. 1141 KiB on 2026-12-04 (Claude's call): a game's own icon from its files
    // (the user; shell/today/src/gameicon.rs: ICO and TGA read with every bound checked, the black backing taken off, the cubic resample with the edge kept sharp; built for size, it runs once a pack); 1,167,388 B measured (+4.1 KB). 1146 KiB on
    // 2026-12-04 (Claude's call): O4c-7's 2700G hand-back (the display's registers kept and put back where a game changed them, the renderer's and the service's copies in the chip's memory forgotten, the last screen kept in the page layer's scratch
    // and shown at once on the way back, the wallpaper, pages and radar bands made again; built for size, it runs once a game); 1,172,684 B measured (+5.3 KB). 1148 KiB on 2026-12-04: the 3D renderer's perspective quads and row-order textures
    // (SPB-3a, the carousel: `Paint::Projected`, `Texture::rows_at`, the modulate word for tinted opaque textures; Claude's call); 1,174,752 B measured (+2.1 KB).
    Budget {
        image: "rp-today",
        // 1151 KiB on 2026-12-04 (Claude's call): the frost (SPB-7b: `rp_draw::frost`'s
        // blur and bilinear rows, the renderer's frost rows and its clear under Aero
        // glass, every kept picture made again when a frost starts or is whole);
        // 1,177,704 B measured. 1152 KiB the same day: Vista's streaks lit into the
        // frost (SPB-7c, their 833-byte table made offline); 1,178,632 B measured. 1155
        // KiB on 2026-12-05 (Claude's call): the glass corners' frost under their curve
        // (kit); 1,182,552 B measured. 1186 KiB the same day (Claude's call; the
        // user's): the carousel (SPB-3e): `rp-ring`'s geometry and motion (~11 KB), the
        // image's faces and scene (~7 KB), the shell's carousel state (~4 KB), the f32
        // helpers it links (2.4 KB, quality audit C108), each built for size and out of
        // line; 1,213,848 B measured. 1189 KiB with the focus glow (its quad and 64 x
        // 64 texture made at start) and the carousel's frame-time line (R502);
        // 1,216,560 B measured. 1190 KiB the same day (Claude's call): the carousel's
        // close kept until the service has closed the scene (a close refused as Busy
        // had left it live, refusing every face after it: emu-happy); 1,217,544 B
        // measured (8 B over). 1195 KiB the same day (Claude's call): the carousel's
        // glass orb in the bar's middle (the ask, 2026-12-05), its 34 px picture 4,624
        // B (made offline, `tools/shell-assets/orb_art.py`) and its tap, drag up and
        // D-pad; 1,222,080 B measured. 1200 KiB the same day (Claude's call; the run's
        // answers): the app entrance on the spring, the window's picture scaled into
        // its card, the D-pad down to the orb and Home at home lifting the ring, the
        // carousel made again after a game (the service's memory epoch) and its faces
        // through a band held for life; 1,224,464 B measured. 1211 KiB the same day
        // (Claude's call; the run os-0007): the CPU renderer's window glass lit by the
        // streaks (R509, Weather's pages as every app's, 1,231,524 B) and every
        // carousel face drawn behind Today before the ring first lifts (R504: the pages
        // program held unseen, its card questions answered, composed into the kept
        // picture and halved; the backdrop's paint made one out-of-line function for
        // both callers); 1,239,556 B measured. 1220 KiB the same day (Claude's call;
        // the user's): the carousel in both looks (R511: the light stage, its glow and
        // focus glow, the far pages' fade toward it, remade at a look switch,
        // `rp_ring::scene_each` slot by slot), and the stack rule's frames (the
        // backdrop's rows a row a write, the aurora's rows out of line); 1,249,028 B
        // measured. 1221 KiB the same day: the pick of the light stage, L2 pearl (its
        // shading quad from the view's top to the floor); 1,249,936 B measured. 1234
        // KiB the same day (Claude's call): the rule 0 deep dive's branch merged in
        // (the app opening in depth and its closing, R521; the app background's ten
        // styles and its Settings page, R523; the lit backdrop copy for the glass in
        // every app and under a moving list, R536; the formula textures, R535), both
        // branches' work in one kit; 1,263,216 B measured. 1245 KiB the same day
        // (Claude's call; the run os-0008): the carousel's faces kept on the card and
        // brought back at start, after a game and at a look switch (R504, `facecard`),
        // the card's answers kept in RAM (R541, `askcache`), a program's file read only
        // when the buffer holds another, and a panel cut by the screen's top drawn
        // (R540); 1,274,256 B measured. 1247 KiB the same day (Claude's call): the
        // light look's level (R235, R542: the backlight dimmed while the light look is
        // up, the backlight driver in the image) and its record beside the settings;
        // 1,275,692 B measured before two dead stores were taken out. 1248 KiB the same
        // day (Claude's call): the light look's glass streaks at a quarter (R542, the
        // pick), an 833-byte table made when the image is built rather than a shift a
        // pixel (~2 ms an app's opening); 1,277,232 B measured. 1252 KiB the next day
        // (Claude's call): the rule 0 deep dive's branch merged in again: the app
        // background painted ahead of its window in bands (R547, +2.3 KB on its branch)
        // and programs read straight into their slots (R548, the 256 KiB file buffer
        // gone from RAM); 1,281,680 B measured. 1282 KiB on 2026-12-06 (Claude's call;
        // the user's): the screen recorder (R554, ADR-0028): `rp-capture`'s recorder
        // and its LZ77 against the last frame (built for size, ADR-0005 rule 8), the
        // card writer and its ring, the shade's RECORD SCREEN key, the bar's dot and
        // time and the saved banner, every recorder function out of line and built for
        // size; 1,311,908 B measured (+30.2 KB). 1283 KiB the same day (Claude's call):
        // the recorder's own cost counted (CPU a frame, the card's writes, logged at
        // each stop for the device run to measure), its card helpers all built for size
        // and its calls' shared body made once; 1,312,708 B measured. 1288 KiB on
        // 2026-12-06 (Claude's call): the glass's three sliders (R560): the transform
        // each panel's art carries applied to its fills and, once a setting, to its
        // corners (`rp_draw::Xf`, both renderers' corner paths), the streaks' strength,
        // the sliders' records; 1,317,856 B measured. 1290 KiB on 2026-12-06 (Claude's
        // call): the sky's clouds at 30 fps (R565: 24 more cloud glyph entries sharing
        // the 8 covers, `Glyph::row_into`, the renderers' moved-glyph paths) and the
        // recorder's picture share a frame (R561); 1,320,728 B measured. 1292 KiB on
        // 2026-12-06 (Claude's call): a moving app list refused for room borrows the
        // pages' pictures as the radar does, with its log line (R559); 1,322,208 B
        // measured. 1294 KiB on 2026-12-06 (Claude's call): the PC's time taken from
        // the dock link's ping (R564: `clock::from_ping`, a 12-digit reader instead of
        // the library's parser, 1.4 KB less); 1,323,560 B measured. 1296 KiB on
        // 2026-12-06 (Claude's call): an app's lists given their room as it opens
        // (R559) and the notice ways for the pick (R558); the replay variant 1,325,132
        // B measured. 1300 KiB the same day (Claude's call): the carousel recorded
        // (R576: its notes, the faces read out of the chip's memory a part a pass);
        // 1,329,196 B measured. 1302 KiB the same day: the recording's card run found
        // ahead while the screen is still and claimed whole at RECORD, cut to its
        // length at the save (R573, R578: `RunSearch`, `truncate` for FAT and exFAT,
        // built for size); 1,332,436 B measured. 1304 KiB the same day (Claude's call):
        // the fps-60 session's R571 merge (the ring's first frame ends an opening or
        // closing under it; each slow frame's cause counted and logged); 1,334,032 B
        // measured. 1307 KiB on 2026-12-07 (Claude's call): the recording through a
        // game (R570: the hand-over, `Ring::sync`, the recording on after it) and the
        // carousel's drag both ways (R577: the nearness solved from the front card's
        // height, the D-pad's Up and Down); 1,337,996 B measured with the real built-in
        // sunset (97,794 B packed). cb79255a's 1304 KiB pass was measured in a checkout
        // whose `local/wallpapers` had been emptied (the 523-byte stand-in packed
        // instead): a kit is staged only with the pack now (osbuild:stage). 1308 KiB
        // the same day (Claude's call): a game that closed itself when Power asked
        // (R570) named in the run log as such (`Outcome::Asked`: the line and its four
        // report words); 1,339,252 B measured. 1310 KiB the same day (Claude's call):
        // the recorder's start timed part by part in its line (R573: os-0011's 10.5 s
        // was one number for the card's settling, the name, the claim and the header
        // with the wallpaper); 1,340,340 B measured. 1311 KiB the same day (Claude's
        // call): the carousel's faces taken again when the glass sliders move (R560,
        // os-0011), the dock's time kept as the clock's anchor (R587), and a screen the
        // recording lacks drawn again until it is in (a frame that waited for its
        // pictures, the shade's close); 1,342,028 B measured. 1312 KiB the same day
        // (Claude's call): the wallpaper recorded packed, as the X51v keeps it (R573:
        // os-0011's raw planes were 460,802 B of the 898 KB before its first frame), a
        // pack's file streamed from the card a piece at a time; 1,343,228 B measured.
        // 1314 KiB the same day (Claude's call): the fps-60 session's steady-scene plan
        // merged (the ring's frames planned at 5/4 of their render, its copy put off,
        // the outran count in its closing line; R571); 1,345,104 B measured with the
        // art. 1315 KiB on 2026-12-07 (Claude's call): One Settings (R586, the pick A):
        // the shade's All settings key, the look made one setting (the shade's and
        // Weather settings' look kept with the system's and told to the open program),
        // the apps' settings places; 1,346,376 B measured. 1316 KiB the same day
        // (Claude's call): the rest of A, Start's three tools opened as Settings'
        // places and the start's check for Settings on the card; 1,347,332 B measured,
        // its replay-profile variant (emu-today) 1,348,760 B: 1318 KiB to hold the
        // variant too. 1320 KiB the same day (Claude's call; run os-0012's faults, the
        // fix everything): Weather's STATION key, Settings' cards cut at the screen's
        // top, Start over the carousel, the ahead page kept off the hands' frames, the
        // compose's wide layout (R592) and the wallpaper as a floor (R594); 1,349,792 B
        // measured, 1320 KiB with room for the replay-profile variant's ~1.4 KB. 1344
        // KiB the same day (Claude's call): R588, a killed game's demo kept at the next
        // start and every other cut-short claim freed: the card's claim recovery (FAT
        // and exFAT) linked into the OS for the first time (nothing ever ran
        // `node_recover`, so each killed game leaked its 64 MiB claim). It can only
        // live here: after a power cut nothing else runs before the recording is read.
        // 1,374,812 B measured (+25,020), with room for the variant. 1346 KiB on
        // 2026-12-08 (Claude's call): the contrast dial (display-calibration.md's
        // 2026-10-17 ruling, Settings > SCREEN): its 13 curves' 221 bytes, the per-load
        // 256-byte table and the wallpaper loaded through it, the picture's kept
        // record; 1,377,552 B measured (+1,308), with room for the variant. 1348 KiB
        // the same night (Claude's call, the same delegation): the dial reaching the
        // icons and the theme's colors (R629: the icon maker's map as each big picture
        // inflates, the keeper's remake, the shell's color pass after the look's);
        // 1,379,388 B measured (+1,836), with room for the variant. 1352 KiB on
        // 2026-12-09 (Claude's call, the same delegation): the dial reaching the glass
        // panels (R630: both renderers' `rp_draw::DialMap` and the panels' fills and
        // corners through it, the 2700G renderer's corners dropped on a change);
        // 1,382,372 B measured (+2,984). 1353 KiB the same day (Claude's call, the same
        // delegation): the look's cross-fade noted in a recording (R557), the frames
        // that land on the shown screen mid-opening counted (R489), and the slow answer
        // line's engine pixels (R473: what the 2D engine spends Reveal's 32 ms on, the
        // measurement the 30 fps floor needs); 1,384,556 B measured (+2,184 since
        // 1,382,372). 1355 KiB the same day (Claude's call, the same delegation): a
        // keyboard's and a mouse's actions in the shell (ADR-0033 P4, P5:
        // `Shell::typed`, `Shell::pointed`, the pointer's state and the input and tick
        // wrappers that keep the last program and lift a right button's hold) and
        // compose's ten named room refusals (R581); 1,385,736 B measured (+1,180), with
        // room for the replay-profile variant's ~1.4 KB. 1410 KiB on 2026-12-10
        // (Claude's call; the user's, R667): Bluetooth input in the OS: HCI, L2CAP,
        // SDP's reader, pairing's events, HID's report parser and keymap, TI's set-up
        // script runner, Dell's power sequence, the sealed bond store
        // (ChaCha20-Poly1305, FAT writes), the pointer on the cursor plane; the
        // Bluetooth crates built for size (8.7 KB less than at level 3; the service
        // made in its slot, never on the 40 KiB stack); 1,439,892 B measured (+54,156).
        // 1433 KiB the same day (Claude's call, the same delegation, R667): pairing
        // inside the OS, from the Wireless app: the search (inquiry and names) and the
        // pairing without blocking, the app-to-radio link through the shell, the radio
        // switched on and off within a run (the bring-up split in two, the BTUART given
        // back), ADR-0029's generator (source A's pool and its health tests, 5 KB), the
        // bond's name, the store read and sealed through the radio's scratch; every new
        // part out of line and built for size; 1,466,908 B measured (+27,016). 1438 KiB
        // the same day (Claude's call, R667): the generator seeded a slice a pass
        // beside the search (quality audit C113), and a controller paired in the OS
        // reading its SDP record into its bond (its layout); 1,471,160 B measured. 1439
        // KiB on 2026-12-10 (Claude's call, the same delegation): the same code in
        // emu-today's replay-and-profile build measures 1,472,788 B, 276 B past 1438
        // (the profiler's hooks sit beside R667's new paths); nothing new. 1440 KiB on
        // 2026-12-10 (Claude's call): rp-hid reads every controller axis with its range
        // (X to dial, DirectInput's order) for the device database's controller maps;
        // 1,473,728 B measured (+0.2 KB). 1441 KiB the same day (same call): a voice
        // link a secure headset asks for itself (its button) accepted, and a voice
        // link's completion kept out of the link table (a plain SCO call's end no
        // longer drops the headset); 1,474,664 B measured. 1448 KiB the same day (same
        // call, R670: every classic device): the OS reads a controller's Device ID
        // after its HID record and keeps it in a version 3 bond (version 2 still
        // opened), streams the controller list from the card on each connect (`bt_map`,
        // 1.6 KB with its log lines) and maps a listed controller's buttons by name
        // (`mapped`, 1.3 KB, the list's `Pad::apply` inlined), and Wireless's pairing
        // pages a missed device again; measured symbol by symbol, nothing else pulled
        // in; 1,481,640 B measured. 1562 KiB on 2026-12-10 (Claude's call; the user's,
        // R681): the OS's own Wi-Fi (ADR-0041 S3): rp-wifi's session and radio,
        // rp-wlan's WPA2 and WPA3 handshakes and SAE, rp-net's DHCP and ARP, the ACX100
        // driver and `oswifi` (87 KB measured symbol by symbol), the P-256 and
        // SHA-1/PBKDF2 they call (~25 KB); the control path built for size (opt-level
        // "s", 26 KB less than at 3), the ciphers left at 3; 1,599,460 B measured. 1568
        // KiB on 2026-12-11 (the same call): the plain look's tagline rule (R663, ~0.8
        // KB) and Today's card slot (R665: the slot, its dots, the Wireless card,
        // Settings > Today's cards and its record, ~3.5 KB); 1,603,816 B measured. 1616
        // KiB on 2026-12-11 (the same call, M6, the ask for the A50's sound from the
        // OS): the headset's session in the OS's Bluetooth service, its SBC encoder,
        // AVDTP's source and AVRCP's volume (the same code rp-bta2dp proved on the A50;
        // ~44 KB, no second copy); 1,650,044 B measured. 1624 KiB on 2026-12-11 (the
        // same call, M7b and M6c: the ask for Half-Life's sound on the A50 and a robust
        // headset): the headset's stream handed to Game Mode's game and back (the
        // record, its checks, the stream started before the game), the send pair shared
        // with the runner, the learned level held for each play and each play judged
        // and kept in the bond; 1,655,852 B measured with M7b alone. 1626 KiB on
        // 2026-12-11 (the same call, the kit os-0016 asks): Bluetooth's forget (the
        // shell's half: the bond out, the store sealed again, the app told) and R688's
        // layer fix (a page lost for room takes the layer down and turns the plane path
        // off until the pages are held); 1,662,412 B measured, the replay-and-profile
        // build 1,663,048 B, 72 B past 1624 KiB. 1600 KiB on 2026-12-11 (R690): the
        // size-built crates moved to opt-level "z" where it measured smaller (29 of 34;
        // rp-bt-x51v, rp-wlan, rp-net, rp-drv-acx100 and rp-touch-cal grew at "z" and
        // stay "s"), which links now that hal/mem gives ARMv5 the run-time ABI's
        // unaligned helpers; 1,634,744 B measured (27.7 KB less, no code taken out).
        // 1616 KiB on 2026-12-11 (Claude's call; the WM parity asks for Wireless the
        // same day): the connection check, ping, renew and the details, JOIN with a
        // typed password kept sealed, ADD with hidden networks probed by name, the
        // firmware's revision, R688's three fixes (~25 KB), less 8.9 KB won back (the
        // radio asks' log form by hand, the saved list as marks); 1,651,196 B measured.
        // R690's next step (image:main's cold parts split out and built for size) is
        // the shrink owed. 1632 KiB on 2026-12-11 (the same call; the user on kit
        // os-0018, and the reports from the run): every call into an app guarded (a
        // fault closes the app, the OS goes on: the runtime's guarded call, the shell's
        // Guarded wrapper, ~4.5 KB), the Wireless button (R696), the radios told to an
        // app as it opens, the keyboard's own button; 1,660,728 B measured before the
        // last two. R690's shrink still owed. 1640 KiB on 2026-12-11 (the same call;
        // the picks on kit os-0019's mock-ups): one glass everywhere with Aero's glow
        // under the words (glow_ring, the fonts' glowing twins, ~1 KB: every word at
        // WCAG AA on the thin glass over any wallpaper), the Bluetooth link's signal
        // read for the hero (~1.2 KB), the page behind told of radio changes (R699's
        // label), and the standby face's outline weather glyphs drawn from shapes (~4.5
        // KB at "z", no icon files); 1,678,884 B measured. 1644 KiB the same day: the
        // glow feathered in three bands that never overlap (a single plate read as a
        // box behind each word; every pixel still blended once), 1,683,356 B measured.
        // R690's shrink still owed. 1648 KiB on 2026-12-11 (Claude's call; the kit
        // os-0020 reports and): R724's radio notices (built for size), R725's one-tap
        // pair and connect with the page searching as it opens, R727's power-up asks a
        // pass late so the tap's answer draws first, R728's one answer to "connected",
        // and R731's DMA sender kept across power-downs (five of the run's six
        // Bluetooth starts had sent by the CPU); 1,686,888 B measured. 1650 KiB on
        // 2026-12-12 (Claude's call; the kit os-0021 reports): R698's Hourly page
        // patched in place as the pen moves (the marks, the card and two cells drawn
        // and written alone), and R722's glow from the word's own glyphs (the
        // renderers' glyph loop out of line, drawn at the ring's twelve offsets);
        // 1,688,956 B measured. 1653 KiB the same day: R724's Wireless button card
        // (what a second press does, the 5 seconds' bar, each radio's key) and R738's
        // radio power-bits line at each radio change; 1,692,048 B measured. 1655 KiB
        // the same day: R722's glow made once per glyph as a 4 bpp mask
        // (`Glyph::glow_row`, the 2700G's coverage blit, the CPU's mask rows; twelve
        // blends a glyph had drifted from the CPU's picture by up to 7 and overflowed
        // the text memory); 1,694,036 B measured. R690's shrink still owed. 1657 KiB on
        // 2026-12-12 (Claude's call; kit os-0022's three reports): R697's read of the
        // video plane off the chip against both bars and the Start menu, R743's watch
        // on the headset's sends with its log lines; 1,696,008 B measured. 1672 KiB the
        // same day (Claude's call, as above; kit os-0023's reports): R743's link
        // policy, flush and mode changes with their log lines, R697's band clip, and
        // the one glass for every pane (the keys, the bars and the desktop's tiles in
        // the settings' sets). 1713 KiB on 2026-12-12 (Claude's call; R708 step 5, a
        // planned subsystem): the music player in the OS itself, so a song plays on
        // under any app: the MP3 decoder (`rp-mp3`: its Huffman, scale and window
        // tables and the fixed-point IMDCT and synthesis at speed, about 45 KB), the
        // player's engine, its pass in the loop and the card's song reads; 1,752,972 B
        // measured (+52.9 KB). 1729 KiB the same day (the same call; R749, the user's):
        // the song's own words and cover (`rp_mp3::id3`), the card's cover pieces and a
        // found cover kept for its album, the Music page's cover and its online search;
        // the once-a-song code built for size and the card reads shared, not a second
        // copy (32 KB first); 1,769,644 B measured (+16.7 KB). 1731 KiB the same day
        // (R708, R745): the player's meters from the decoder's subbands in its answer,
        // the Music page's glass floor and the headset link's doze between sounds;
        // 1,771,312 B measured. 1740 KiB the same day (R741, R749): the battery's
        // thermistor and heat limits (Dell's jobs as the floor), the songs' album
        // folders and their Folder.jpg, find-all-missing-covers and a cover chosen by
        // hand copied on the card; 1,781,464 B measured (+10.2 KB). 1741 KiB the same
        // day (R753, Claude's call; the user's): music mode's loop wake, its lead from
        // the headset's delay report and the song's counts every 10 s; 1,781,912 B
        // measured (+0.4 KB). 1745 KiB the same day (R755, R738, Claude's call; the
        // user's): the speaker road (the song through the I2S ring under DMA) and the
        // notification light put out with both radios off; 1,783,756 B measured before
        // the light (+1.8 KB). 1790 KiB on 2026-12-13 (R758, R756, Claude's call; the
        // and): rp-flac (frames, subframes, Rice residuals, CRC-8/16), WAV's PCM at 8
        // to 32 bits, the FLAC and WAV tags, each song's length, seek, the OS's queue
        // (shuffle, repeat), the paged library answer, and the Home program's Music app
        // (its pages, library and queue); 1,831,992 B measured (+48.2 KB). 1860 KiB on
        // 2026-12-13 (R758, Claude's call; the modern codecs): rp-aac, AAC-LC from M4A
        // and ADTS (its codebooks, band edges, windows and twiddles proven offline, 40
        // KB; the decoder built for size, 13 KB), the player's MP4 walk, sample-table
        // batches and edit-list trim, the M4A tags and length, the meters for AAC, FLAC
        // and WAV; 1,903,964 B measured (+72 KB; 117 KB at opt-level 3 before). 1892
        // KiB on 2026-12-13 (R758, Claude's call): rp-vorbis, Ogg Vorbis (setup into
        // the shared block, floor 1, residues 0-2, coupling, both windows; 15 KB),
        // rp-mdct (the one IMDCT both codecs use, its twiddles made at a stream's
        // start: AAC's 6.6 KB of tables and its own FFT dropped, -12 KB), the player's
        // Ogg pages, granule trim and seek (10 KB), the Ogg tags and length; 1,936,704
        // B measured (+32.7 KB). 1934 KiB on 2026-12-13 (R758, Claude's call; the
        // user's): rp-opus, Opus' CELT layer (the range decoder, energies, the
        // allocation and pulse cache, PVQ by CWRS, band splits, folding, anti-collapse,
        // the post-filter, deemphasis; 29 KB built for size, its 15 tables proven
        // against libopus' 3 KB), rp-mdct's mixed-radix FFT for CELT's 60 to 480-point
        // transforms, the player's Opus heads, pre-skip, pre-roll and seek; every state
        // and buffer in FLAC's block (zeroed RAM unchanged); 1,979,896 B measured
        // (+43.2 KB). 1969 KiB the same day (R758, Claude's call): Opus' SILK and
        // hybrid layers (SILK's symbols and its 60 tables, its LPC path, LTP and LPC
        // synthesis, mid-side stereo, the resampler to 48 kHz; hybrid, redundancy, the
        // soft clip), each channel's history in the arena after CELT's (zeroed RAM
        // unchanged); 2,015,948 B measured (+36.1 KB). 1978 KiB the same night (R759,
        // Claude's call): Apple Lossless (rp-alac, decoded in place in the shared
        // block; the M4A walk's ALAC entry and frame length); 2,024,468 B measured
        // (+8.5 KB). 1984 KiB the same night (R760, Claude's call): Ogg songs' covers
        // (the comment packet walked page by page, base64 decoded straight from it a
        // piece at a time); 2,030,776 B measured (+6.3 KB). 2044 KiB the same night
        // (C120, R758, Claude's call): The user-AAC, SBR in rp-aac (the QMF banks, the
        // HF generator's LPC, the envelope, noise and sinusoid adjustment in integers;
        // 33.5 KB measured by building with its entry points stubbed, its stages kept
        // out of line, 2 KB less than inlined), the core's explicit and implicit
        // signals, the 64-bit TNS, the player's 2048-sample frames served in pieces
        // from the decoder; 2,092,008 B measured (+61.2 KB). 2060 KiB the next morning
        // (C122, Claude's call): Opus' bridge at a mode switch with no redundant frame,
        // SILK's concealment and comfort noise to the bit and CELT's pitch and noise
        // concealment (its pitch search, a 24th-order Levinson, the LPC filters), each
        // stage out of line and its sums in 64 bits where 128 were not needed (18.9 KB
        // first, 15.4 KB kept); 2,108,428 B measured. 2064 KiB on 2026-12-13 (CPU C6,
        // Claude's call): the codecs' speed-ups measured on the X51v (SBR's banks by
        // DCT-IVs, The user-AAC 20.5% faster; rp-mdct's radix-3 and -5 butterflies,
        // Opus 11%; Vorbis' register bit reader, its refill out of line: 29 KB inlined
        // first, 4.7 KB kept) and the standby clock's codec rule; 2,113,116 B measured.
        // 2069 KiB the same day (R763, R764, R769, Claude's call): the OS player's
        // volume on the codec's taper and a headset's AVRCP absolute volume, its
        // queue's play next, add, remove and clear, and the speaker ring's eight parts
        // with their gap and lap counts; 2,117,860 B measured. 2070 KiB the same day
        // (R763, the same delegation): the player's sleep timer and its 20 s fade;
        // 2,119,156 B measured. 2084 KiB the same day (R763, the same delegation):
        // Windows Media Player parity's card side and player: playlists read, saved and
        // deleted, a song deleted from the card, genres, ReplayGain from every format's
        // tags, gapless MP3 (LAME's priming and padding) with the next song started
        // inside the same output block, and the equalizer's biquads. A second copy of
        // the FAT and exFAT drivers (28 KB, the card mounted through a second
        // reference) was found by symbol diff and removed first, the cold card and word
        // paths built for size; 2,133,612 B measured. 2145 KiB the same evening (R763,
        // the same delegation): internet radio over the X51v's own Wi-Fi, the first TCP
        // sockets in the shell (rp-net's stack: TCP, DNS, ARP; 35 KB of code) and the
        // station's buffers, 22 KB stored in the image because four of its empty values
        // are encoded as 2; R773 builds them in a .bss slot and takes those 22 KB back.
        // 2,195,548 B measured. 2147 KiB (R777, R763; Claude's call, the same
        // delegation): each slow movement's cost line (asleep, music, card asks:
        // counters outside the loop) and the checks where a program's text and names
        // cross into the shell (os-0030's crash). 2,197,220 B measured; R773's 22 KB
        // follow. 2147 -> 2143 KiB (R773, R779 M1b-1; Claude's call, the same
        // delegation): the station's 21,904 B moved to a .bss slot (made on first use)
        // and the song cache's code (+1.6 KB) in; 2,192,960 B measured. 2143 -> 2147
        // KiB (R778, Claude's call, the same delegation): the title-bar volume the pick
        // was (C, 2026-12-13): the speaker in the bar, its sheet (- slider +, PLAYING
        // ON, MUTE, SETTINGS) by pen and D-pad, chimes kept quiet while muted, the
        // image's level and output from it. Its functions kept out of line measured 460
        // B larger than inlined; 2,198,192 B measured. 2147 -> 2153 KiB (R781, R777;
        // Claude's call, the same delegation, under the 8 KB step): Settings' Sounds &
        // notifications kept on the card and honored by the chimes (the reminders' and
        // the alarms' rules, the volume and mute asked through the shell), and R777's
        // grading of every opening on its own frames (the Reveal's commits, the window
        // in depth) with the holds that keep a wanted frame back. The slow movement's
        // lines moved out of the loop; 2,203,824 B measured. 2153 -> 2155 KiB (R783,
        // R777; the same call and delegation): Brightness & power's standby times kept
        // and honored, the charge told to the open program, Weather's backdrop painted
        // ahead from idle, and one pen-down test for every gate (the replay's drags
        // held to a finger's rules), Buttons & input's program per button; 2,205,232 B
        // measured. 2155 -> 2158 KiB (R783, R777; the same call and delegation): Memory
        // & programs' answer (the card's space counted a piece a question, built for
        // size; the RAM free), the living sky's steps kept out of the movements graded,
        // the Reveal's steps timed in two halves, no backdrop painted ahead under a
        // drag; 2,208,784 B measured. 2158 -> 2164 KiB (R779 M1b-2, the same call and
        // delegation): the sound thread (the kernel's scheduler made at the shell's
        // start, the thread, its rescue from the song cache, the shared parts' lock,
        // the alarm shared by the loop and the scheduler) and the Reveal's 2D renderer
        // counts in the log; 2,215,024 B measured (about 4 KB of it new code, the rest
        // the compiler's inlining moved: run_game's body out of main). 2166 KiB to hold
        // its emulator check's variant too (RP_TODAY_SOUND_TEST: 2,216,488 B, the
        // test's steps built in), as the replay variants before it. 2172 KiB on
        // 2026-12-14 (R779 M1b-3, Claude's call): the headset kept fed by the sound
        // thread (Bluetooth's state behind its own lock, each of the loop's Bluetooth
        // steps a closure on it, the radio's answers queued for the loop, the rescue
        // from the song cache): 2,220,452 B measured; its check's variant
        // (RP_TODAY_SOUND_TEST=2, the image pairing the emulator's headset by itself)
        // on top. 2192 KiB (2026-12-14, the same delegation): storage's worker (M2) and
        // the scheduler nap that lets it run, a page made a band a pass (M3a), and the
        // lock (R784: look B, PBKDF2, the waits; resident so a missing card never skips
        // it): 2,238,656 B measured, the headset variant ~4 KB on top. 2208 KiB
        // (2026-12-14, the same delegation): M2's group freeze and idle handoff, M3b's
        // program file read on the press (the resumable reader, the slot lent with the
        // card, pieces sized to the time free) and M4a's pen thread (a tap never lost
        // to a busy loop: the sampler, its queue, the touch controller behind a lock
        // with its own pins): 2,250,176 B measured, the headset check's variant ~4 KB
        // on top. 2232 KiB (2026-12-14, the same delegation): R787a's loop cut into 26
        // named jobs (the loop's state one struct reached through a pointer, each job
        // out of line so no build folds them back into one function past a branch's
        // reach, R749): ~12 KB in the image's functions after the 17 cold ones (logs,
        // checks, leaving, the system's and the relay's passes) were built for size
        // (8.4 KB back; the frame's, the pages' and the player's stay built for speed);
        // M5c's frozen pictures (rp_draw:frozen, LZ4's compressor): 2,279,524 B
        // measured, the headset check's variant ~4 KB on top. 2240 KiB (2026-12-15, the
        // same delegation, one planned step): K10's card tier (rp_draw:frozen's copy,
        // release and read-back; the frozen swap file found or made; the idle step and
        // the warm opening's read-back): 2,288,052 B measured. 2248 KiB (2026-12-15,
        // the same delegation, one planned step): K9's storage fixes (songs and packs
        // read straight off the card in one run, pieces sized to the time left, the
        // read-ahead's first piece waiting for a long enough sleep, the waits named in
        // the run log) and the sleep that ends at its own deadline: 2,293,784 B
        // measured, 24 B past 2240. 2256 KiB (2026-12-15, the same delegation, one
        // planned step): K9 and K10 from the X51v's motion runs: the shell's card reads
        // by DMA with the loader's self-test, a see-through dim under a moving list
        // composed by the 3D core (laid on the strip's bare pixels), the compose held
        // through an app's opening, the card tier's idle passes counted, the realtime
        // replay fed at the pen thread's pace, each fresh 2D frame of the Reveal
        // counted once, each carousel frame's render logged: 2,302,620 B measured on
        // the replay's build before the last (668 B past 2248). 2256 -> 2259 KiB on
        // 2026-12-15 (Claude's call): to hold K9's clock check's variant
        // (RP_TODAY_CLOCK_TOP: the 2700G at ADR-0035's top rung, a test image only), as
        // the replay and sound variants before it; 2,312,532 B measured, the kit itself
        // unchanged. 2259 -> 2261 KiB the same day (the same call): the motion replay's
        // variant with K9's job trace (each change of the engine's job timed, printed
        // with a finger drag's line; the kit carries none of it); 2,314,512 B measured.
        // 2261 -> 2266 KiB the same day (the same call): K9's rows drawn ahead (the
        // graphics service's `rows_ahead`, the loop's frame built while the engine
        // works); 2,319,224 B measured on the replay's build. 2266 -> 2267 KiB (the
        // same call): the replay variant's stroke and pass trace (replay builds only);
        // 2,321,200 B measured. 2267 -> 2269 KiB (the same call): K9's measurement
        // lines (the 2D part riding each list frame's copy, its rectangles); 2,322,544
        // B on the replay's build. They go when K9's drag closes, and the budget back
        // with them. 2269 -> 2274 KiB (the same day): the OS's 2700G clock in every kit
        // (the vote 2026-12-15, ADR-0035: its step at start and after a game) and K9's
        // render costs by tile kind (a measurement, to go with the others); 2,328,012 B
        // on the replay. 2274 -> 2276 KiB (the same evening): os-0038's fixes (the
        // speaker's stall watchdog, the headset called at power-up, Windows Mobile's
        // clock put back before a game, R808) and their log lines (pairings refused,
        // the controller's actions, the radio's buffers); 2,328,648 B. 2276 -> 2282 KiB
        // (the same evening): a headset and a controller at once, each link with its
        // own channels (R804), the volume's tick (R806), any device let go and shown
        // connected; 2,335,640 B. 2293 KiB on 2026-12-15 (Claude's call): the sure
        // alarm and its crash line, Music's pictures read ahead, the radio raised
        // across passes, the 3D check's reasons, Bluetooth presses in the trail. 2309
        // KiB, one planned step the same evening (Claude's call): the three picks (the
        // more-below cue, Classic's pages, Now Playing N1) and the headset thread's
        // counts. 2309 -> 2324 KiB on 2026-12-16 (O5, one planned step, Claude's call):
        // every app called as one checked message in user mode behind the MMU's rights,
        // and a picture decoded a piece a pass (R801). 2324 -> 2352 KiB on 2026-12-16
        // (O5, both halves of the wall; Claude's call): an app's calls made of checked
        // bytes in a room of their own, its drawing checked, its pictures and settings
        // asked for by system call, and the image's parts on pages of their own (about
        // 8 KB of it); 2,395,212 B measured. 2352 -> 2372 KiB the same day (O5 P5, one
        // planned step; Claude's call): each app's memory taken from the free pages and
        // given back, a whole app put away and brought back, the radio's bring-up a
        // step a pass (R805), and the paging test's own build beside them: 2,426,580 B.
        // 2372 -> 2714 KiB on 2026-12-16, a planned subsystem (K12b, R642; Claude's
        // call): TLS 1.3 for https stations and LegacySync's stream, out of
        // networking's 2 MiB in ALLOTMENTS; 341 KB of it. It was 2,996,426 at opt-level
        // 3: the handshake and certificates are built for size, the ciphers for speed.
        // 2714 -> 2734 KiB the same day (R479, one planned step; Claude's call under
        // the same delegation): the task switcher, its cards' pictures and scene, the
        // pull-down's row, and the press's reading ahead; 2,433,308 B measured before
        // TLS (2,456,720 until a clamp with changing ends, which brings decimal
        // printing in with it, was said as min and max). 2755 KiB on 2026-12-16
        // (Claude's call): the switcher's line and the Music, Spotify and Wi-Fi line in
        // one image, each within the old budget alone, and R823's backgrounds built for
        // speed; 2,820,742 B measured. 2759 KiB the same day: a fading card cut to the
        // strip that shows, the card log held off a cover's reads; 2,821,262 B
        // measured. 2763 KiB the same day: an app's background painted during a tap in
        // the Start menu, and the card log's turns counted. 2769 KiB the same day
        // (Claude's call): a list's next frame composed during the render (R824: its
        // stores kept, what it was made of checked, its rows landed); 2,834,198 B
        // measured. 2772 KiB the same day (Claude's call): the organizer kept the same
        // as LegacySync's while the X51v runs (R826: when to connect, the log's tail
        // both ways, the battery, the address asked of the dock), its link built for
        // size first (2.5 KB less); 2,836,754 B measured. 2776 KiB the same day
        // (Claude's call; the user's): a moving list slid by the display's layer (R524:
        // its rows drawn once into the picture, the backdrop behind them repainted
        // where glass came or went, the hand-over each way) and the switch between it
        // and the 3D compose; 11.1 KB, its control built for size; 2,841,754 B
        // measured. 2778 KiB on 2026-12-17 (the same call): the slide's fixes from nine
        // X51v runs (waiting on its own move, only while it moves, the compose's room,
        // the list's own ring, the client closed) and its rows' twins copied by the 2D
        // engine; 2,843,818 B measured. 2784 KiB, both merged on 2026-12-17: 2,850,290
        // B measured. 2790 KiB the same day (Claude's call; the user's): Windows
        // Mobile's parity rows for the radios: a paired device renamed into its sealed
        // bond, Bluetooth's rune in the title bar, Wi-Fi's power save (R693, put back),
        // Wi-Fi off on a low battery and new networks told once; 5.7 KB together;
        // 2,855,986 B measured. 2806 KiB on 2026-12-17 (Claude's call; the user's,
        // then): Windows Mobile's parity rows across the apps (Calendar's More page,
        // year, five-day week, categories, lunar dates and go-to-date; Contacts' name
        // parts and addresses; Tasks' start date, notes and copy; Notes' templates,
        // folders, EDIT and ZOOM; Settings' Clock & alarms, Start's list, Remove
        // programs, Region; Wi-Fi's proxy; the headset's buttons) and IMA ADPCM WAV in
        // the player; 16.4 KB together; 2,872,446 B measured. 2808 KiB later on
        // 2026-12-17 (Claude's call; the user's): kit os-0041's fixes: the music's dive
        // judged, the headset called again, the bond store sealed after the tap,
        // Wi-Fi's switch kept; 2,873,810 B measured. 2816 KiB the same day: R840's
        // check of the composed lists in a kit when nothing moves (it was in replay
        // builds only), which heals a wrong tile by a whole redraw; 2,882,182 B
        // measured. 2824 KiB the same day: R842's recordings sent to LegacySync over
        // the organizer's link (read from the card a bite at a time); 2,886,858 B
        // measured. 2828 KiB on 2026-12-17 (Claude's call; the work order, multitasking
        // and structure): O5 P6a, the driver hosts as domains opened by the fault (the
        // kernel's map, the switch, the abort's opening, the log) with O12c's page
        // slices and O12b's counts; the kernel's 4 KB bounce page dropped to fit the
        // image's line; 2,894,306 B measured. 2832 KiB the same day (Claude's call, the
        // same delegation): the game delete made crash-safe (R851: Ports' folder
        // renamed out first, rp-fat's rename linked in, each delete logged), O5 P6b's
        // grants (each helper thread's hosts, a touch outside them counted and logged)
        // and the recorder banner's grace (R852); Wi-Fi's and the recorder's state
        // moved to the RAM pool to keep the line; 2,899,350 B measured. 2836 KiB the
        // same day (the same call): each thread's grants said once at start and the
        // outside touches capped in the log (the replay's grants kept one number off,
        // found by it); the engines', music app's and press trail's state moved to the
        // RAM pool for the line; 2,901,210 B measured. 2840 KiB the same night (the
        // same call): R850's Bluetooth sound (the stream's START asked again until it
        // plays, the radio's lost reports reclaimed, the volume's tick mixed over a
        // song, a headset that ended its own session called back); the song queue's,
        // the song's words', the windowless frames' and the pen queue's state moved to
        // the RAM pool for the line. 2844 KiB on 2026-12-18 (the same call): R865's
        // minimize and X on a full-screen app's title bar and R867's softkeys; the two
        // cards' handles and the covers' places (2 KB) moved to the RAM pool for the
        // line; 2,909,766 B measured. 2848 KiB the same day (the same call): R868's
        // run-log lines for the keyboard's button and DONE, the covers' places made by
        // a function of their own (rp-today's stack back to 73%); 2,912,318 B measured,
        // the image still below Game Mode's megabyte.
        max_load: 2848 * 1024,
        // 100 KiB since 2026-11-14: the stack 24 -> 40 KiB (the app programs
        // run on it; shell/today/build.rs). 101 KiB on 2026-11-23 (test
        // image): Today's calendar panel keeps its feed from the store
        // (shell/core/src/today_feed.rs, ~170 B) so the records are walked
        // once a change, not once a frame; 102,464 B measured with it. 102 KiB
        // on 2026-11-25 (test image): the 2D renderer remembers the last
        // frame's glass by key (48 of them, 192 B) so moving glass is drawn in
        // place, not rebuilt into the background every frame (R414: a dragged
        // list's frames 66 -> ~45 ms priced); 103,584 B measured. 109 KiB on
        // 2026-11-25 (test image): the service's 3D state lent (R414 step 4:
        // the scene, the texture blocks, the tile kinds and the compose's
        // state, 7,528 B; the compose's ~50 KB of rows and keys are in the RAM
        // pool); 111,128 B measured. 110 KiB on 2026-12-02 (Claude's call):
        // R465's DMA channel for uploads (its 8-descriptor chain, 128 B, in
        // every DMA image) and the staging's state in the renderer (148 B);
        // 111,632 B measured. 119 KiB on 2026-12-04 (Claude's call): O3's
        // glass at eleven darknesses (their art and corner pictures'
        // descriptions, 7,368 B; their pixels, 205 KB, are in the RAM pool)
        // and the picture store's 40 more slots for Classic's icons (800 B);
        // 120,800 B measured. 191 KiB on 2026-12-04 (Claude's call): the
        // kernel under the shell (os-build.md O4a): its frame allocator over
        // the OS's 58 MiB (14,848 frames at 5 B each, 74,240 B: the buddy
        // lists the test kernel keeps for its 48 MiB) and its page tables'
        // counts; 195,080 B measured. 240 KiB on 2026-12-04 (Claude's call):
        // Game Mode (O4b): the scheduler's records (7.4 KB), LZ4's table and a
        // work page shared by the freeze and the VM (16 KB), the loaded
        // image's frames and rights (5 KB), the compressed store's classes (2
        // KB), the DMA chain (1.5 KB), the HAL's stack lengths (1 KB); the
        // frozen shell's table is in the kernel's own pages, sized to the
        // shell (a static for all 14,848 pages was 59 KB); 245,440 B measured.
        // 244 KiB on 2026-12-04 (Claude's call): the full tier's page map (the
        // store's frame set and a hash a run, 2,428 B, G8's map; the hashes
        // never leave RAM); 248,124 B measured. 263 KiB on 2026-12-04
        // (Claude's call): the frost's small copy (SPB-7b: the wallpaper's 8 x
        // 8 blocks, 60 x 80 words, 19,200 B, summed as the wallpaper's rows
        // are made, so no second pass over the wallpaper; the full-size blur
        // would be 600 KB) and a row of block sums (720 B); 268,300 B
        // measured. 264 KiB on 2026-12-05 (Claude's call): the picture store's
        // 8 more slots for Settings' ten App background style tiles (160 B;
        // their pixels, 152 KB at 16 bits, are in the RAM pool) and the
        // wallpaper's leading hue (1 B); 269,388 B measured. 266 KiB the same
        // day (Claude's call): the app background's painter kept between
        // passes (R547: two rows of nodes and the grain's rows, ~1.7 KB, so
        // the background is painted ahead of its window in slices and not
        // inside the frame that opens it); 271,068 B measured. 267 KiB on
        // 2026-12-06 (Claude's call): the screen recorder's state (R554: its
        // tables of what it defined, the ring's place, the live recording's
        // name and stores, ~0.9 KB) in a slot rather than the main loop's
        // frame, which the stack rule refused at 76% (74% after); 272,732 B
        // measured. 309 KiB on 2026-12-06 (Claude's call): the glass's records
        // for every slider setting (R560: eleven shades by eleven
        // transparencies, eight panels each, ~50 KB, no pixels: each points at
        // the approved art with its transform) in a slot, where the ten
        // darkness levels' pixels took 205 KB of the RAM pool, now freed: 163
        // KB less RAM in all; 315,708 B measured. 310 KiB on 2026-12-06
        // (Claude's call): the input trail (1,808 B) in a slot rather than the
        // main loop's frame, which the stack rule refused at 75.1% (72% after:
        // the same bytes, moved); 317,308 B measured. 311 KiB on 2026-12-08
        // (Claude's call, the same delegation): the shell's contrast map
        // (R629, 256 B, kept with the shell so a frame's pass is a lookup, not
        // the map made again); 317,692 B measured. 319 KiB on 2026-12-10
        // (Claude's call, the same delegation, R667): Bluetooth input's state
        // in a slot (the host's packet and frame, four bonds with their
        // descriptors, the port's framer), 7.5 KB; 326,156 B measured. 321 KiB
        // the same day (Claude's call, R667's pairing): the search's 16
        // devices and their numbers in the slot, the generator, the app link's
        // queue; 328,500 B measured. 322 KiB with the seeding's state (its
        // pool) and the SDP read's place; 328,692 B measured. 324 KiB the same
        // day (Claude's call, the same delegation, R670): the Bluetooth host's
        // ACL piece buffer at a radio's full 1,021 bytes (it was 300, under
        // the BRF6150's 339 pieces, and no long frame was ever sent), the
        // send-time measures and the delivered-byte ring the music's rate
        // control reads; 331,612 B measured. Missed for six commits: `cargo
        // xtask load` checks only the image it sends (R672), so rp-today's
        // size went unseen. 325 KiB the same day (same call): each input
        // layout's 64 fields keep their logical maximum; 331,900 B measured.
        // 328 KiB on 2026-12-10 (the same call, R681): Wi-Fi's slot (the
        // session, its kept network and its handshake's copy of the router's
        // element) and its ask queue; 334,932 B measured. 330 KiB on
        // 2026-12-11 (the same call, M6): the headset's session (its stream's
        // state and SBC encoder) in Bluetooth's slot and the chime being sent;
        // 337,540 B measured. 331 KiB the same night (the same call, M7a): the
        // BTUART's two 512-byte send buffers on cache lines and its channel's
        // two descriptors; 338,772 B measured. 332 KiB the same night (the
        // same call, M7b and M6c): the record handed to a game and the
        // kernel's copy of it, the headset's play judge and learned level in
        // its session; 338,844 B measured with M7b alone. 333 KiB on
        // 2026-12-11 (the same call): the guard's record, the Wireless
        // button's and the keyboard button's state; 340,024 B. 335 KiB on
        // 2026-12-11 (Claude's call; R731, the user's): the radio's DMA sends
        // six buffers deep (the third piece of a burst spun the CPU 3.7-5.6
        // ms: Half-Life 15.4 fps on the headset against 24.0), right-sized 512
        // -> 352 B each so six cost 1,088 B, not 2,048; the radio notices' 40
        // words (R724); 342,200 B measured. 337 KiB on 2026-12-12 (the same
        // call; R722): the 2700G keeps 40 text atlases, not 32 (each glowing
        // font's glow is a pair of its own; 36 is the fewest that keeps the
        // look route's pairs, 40 leaves room for an app's), ~290 B each;
        // 344,536 B measured. 374 KiB the same day (Claude's call; R746, the
        // user's): the glass sets hold the keys, the pressed keys and the
        // chosen glow at every setting too (six more 52 B records in each of
        // 121 sets, 37,752 B; no pixels); 382,296 B measured. R747 shrinks it
        // (the glow needs 11 records, not 242). 376 KiB the same day (the same
        // call; R743, Bluetooth first): the radio's send
        // buffers are two of 2,112 B, so a look at the queue starts everything
        // waiting as one transfer (one piece a look starved music under an
        // animation), 2,112 B more. 408 KiB on 2026-12-12 (the same call, R708
        // step 5): the player's slot (the decoder's state, 22 KB: two
        // channels' overlap, spectrum and synthesis history, the bit
        // reservoir; the file's 8 KiB window; one frame's samples); 416,856 B
        // measured (+32.4 KB). 582 KiB on 2026-12-13 (R758, Claude's call; the
        // user's): FLAC's block, two channels of 16,384 32-bit samples (the
        // subset's largest block, 128 KiB), and the window 8 -> 64 KiB so a
        // hi-res frame is held whole; 595,544 B measured (+178 KB). Tonight's
        // codecs (R719, R758) share one decoder memory, the largest's size,
        // and FLAC's second channel is streamed onto the first in place (64
        // KiB back): this budget comes down with them. 595 KiB on 2026-12-13
        // (R758, Claude's call): AAC's state (each channel's side data, the
        // frame's samples, 10 KB) and the MP4 tables' batches (3.8 KB); its
        // spectra, overlaps and IMDCT work (36 KB) live in FLAC's block, lent
        // to whichever codec plays (the shared memory, done); 609,016 B
        // measured (+13.5 KB). FLAC's second channel can't be streamed in
        // place after all: its stereo modes need both channels' residuals
        // whole before either sample is known, so the block stays two
        // channels. 597 KiB on 2026-12-13 (R758, Claude's call): Vorbis'
        // decoder (its books', floors', residues' and mappings' places, the
        // floor posts, 1.4 KB) and the Ogg state; the setup, tables and every
        // buffer in FLAC's block; 610,456 B measured. 608 KiB the same night
        // (C120, R758, Claude's call): The user-AAC's state that lives from
        // frame to frame (each channel's envelopes, noise floors and grid, the
        // band tables) and the decoder's frame of samples, 2048 a channel; the
        // filter banks' history and every work buffer in FLAC's block with the
        // core's; 622,488 B measured (+12 KB). 609 KiB with C122: each SILK
        // channel's concealment and comfort-noise state (its taps, filter,
        // gains, seeds, smoothed spectrum) and CELT's background levels;
        // 623,192 B measured. 609 -> 637 KiB zeroed on 2026-12-13 (R761,
        // Claude's call): kit os-0027 froze the X51v twice, the Music app's
        // first song overflowing the 40 KiB stack; the stack 64 KiB (+24 KiB,
        // in the gap below the next megabyte Game Mode never lends) and the
        // music state in its slot; 649,284 B measured. 637 -> 657 KiB zeroed
        // on 2026-12-13 (R773, Claude's call): the radio station's 21,904 B
        // moved here from the image's .data (the same RAM, now zeroed and not
        // stored in the image; the load budget lowered with it); 671,672 B
        // measured. 657 -> 662 KiB zeroed on 2026-12-14 (R779 M4a, the same
        // call and delegation): the pen thread's queue (64 samples with their
        // settle traces, 320 ms of a busy loop) and its state; 676,236 B
        // measured. +1 KiB on 2026-12-15 (R804): the second link's channels
        // and frame; 678,656 B. 663 -> 716 KiB on 2026-12-16 (R642, the same
        // step): the relay between the station and the TLS worker (15 KB) and
        // the stream's body (32 KB); 731,360 B measured. 716 -> 749 KiB on
        // 2026-12-16 (R801, one planned step, Claude's call): the card's last
        // eight 4 KB pieces kept (shell/today/src/sectors.rs): a folder walk's
        // one-sector commands were most of a song's start and of every picture
        // and list read. 696 -> 750 KiB on 2026-12-16 (O5 P3, the same step):
        // the apps' own stack (32 KiB) and answer room, one block of pages
        // with the frame and the picture store's handles (apart they rounded
        // up 8 KB more), and what the shell lends an app; 766,448 B measured,
        // 767,800 B with the wall's self-test. 750 -> 512 KiB the same day
        // (O5, P5's first piece: memory by need): the song decoders' 248,840 B
        // moved to the RAM pool, so the image ends clear of the game's
        // megabyte (`IMAGE_TAIL`); 517,608 B expected. 512 -> 384 KiB the same
        // day: the shell's frame, the picture store's handles and the glass's
        // art moved to the RAM pool, on pages an app can't reach (or, the art,
        // only read); 374,496 B measured. 384 -> 300 KiB the same day, R642
        // joined to O5: with TLS's code in it the image ended 85,208 B past
        // the game's megabyte. The station, its answers' room, TLS's relay and
        // the card's kept sectors (102 KB) moved to the RAM pool, and
        // Bluetooth's state (20 KB) to its own scratch: 42,352 B under it;
        // 302,932 B measured. 300 -> 273 KiB the same day: the wallpaper's
        // rows (27 KB) to the RAM pool: with the joined code the X51v's image
        // ended 5,288 B past it. 273 -> 240 KiB the same day: the 2D engine's
        // and the 3D core's state (34 KB) to the RAM pool. 240 -> 244 KiB the
        // same day (R801, Claude's call): where 64 songs' covers lie on the
        // card (1 KB), so a cover is one read and no search; and the log's
        // counts.
        max_zero: 244 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (R110, approval 2026-10-29 on its sheet): a 3D scene
    // through the graphics service at two clocks, every refresh judged by
    // DSIG. Set at its first build on 2026-10-29: 132.8 KiB loaded, +
    // ~10%; zeroed RAM 34.8 KiB (the service, its 3D state, the 2D
    // renderer and the frame in `.bss`, 16.0 KiB; the stack 18 KiB),
    // + ~10%. Ratcheted 146 -> 165 KiB on 2026-10-29 (test image): the tear diagnosis (runs 2-3: signatures read, pictures compared band by band, each frame's render seen by the core's done bit), the 2D flip phase (R113) and the lists-on-die comparison (R116); 149.6 KiB measured, +
    // ~10%. Zeroed RAM 38 -> 44 KiB on 2026-10-30 (test image): the 2D renderer's per-command background keys and its kept row ring (the Weather app's speed sheet), ~4.2 KiB in `.bss`; 40.9 KiB measured, + ~8%. Zeroed RAM 44 -> 48 KiB on 2026-10-31 (test image): a frame holds 256
    // commands, not 160 (Hourly drawn on screen 0 needs 185 with its line pieces; 160 dropped its tabs without a word), the 2D renderer's per-command arrays with it; 45.4 KiB measured. Then 48 -> 46 KiB (option C's step 6: Hourly's graph one picture, a frame 208 commands): 43.3 KiB
    // measured, + ~6%. Then 46 -> 48 KiB on 2026-11-01 (test image): the 2D renderer's glyph atlas slots 8 -> 16 (Today's living sky and its card's shadows draw text in 10 font and colour pairs; 8 reset the cache every frame), ~2.6 KiB; 46.6 KiB measured. Then 48 -> 50 KiB the same
    // day: a frame 256 commands again, not 224 (the light look's glass fades at its edges, five pieces a panel), the renderer's per-command arrays with it; 48.0 KiB measured. Then load 165 -> 168 KiB (2026-11-01): the glass panel command (drawn from pre-rendered art: rows, rim,
    // corners), 165.0 KiB measured. Then 168 -> 170 KiB (2026-11-06, test image): the 2D renderer's wallpaper bands and their redraw areas (R184 step 2, the radar's loop), 168.1 KiB measured. Then 170 -> 174 KiB (2026-11-06, test image): the divide-1 variant's P8 (the cures left to
    // the clock, ADR-0035 amendment proposed) and the service's rung read, 172.1 KiB measured. Then 174 -> 177 KiB (2026-11-07, test image): the 2D renderer's atlases evicted singly, the frame's own pinned (R172, fix c), the divide-1 variant 179,808 B (175.6 KiB) measured. Zeroed RAM
    // 50 -> 53 KiB on 2026-11-09 (test image): the 2D renderer's glyph pairs 16 -> 32 slots (R172's return leg), 52.1 KiB measured. Then load 177 -> 180 KiB (2026-11-12, test image): the 2D renderer's kept screen and the service's start from it (the ruling on R191: Today's return a
    // copy, not a redraw), 182,636 B (178.4 KiB) measured. Then load 180 -> 184 KiB (2026-11-12 evening, test image): the 2D renderer draws nothing under a panel's body (the ruling (b) on R191's Start menu: the panel search 1.9 KB, the pieces 0.7 KB), 186,976 B (182.6 KiB) measured.
    // Then load 184 -> 186 KiB (2026-11-14, test image): the renderer's floor, an app's own window under its glass (R201, ADR-0023), 189,140 B (184.7 KiB) measured. Then load 186 -> 187 KiB (2026-11-15, test image): the renderer's rows stepped without a division a column and
    // one-colour rows shared by every width (R209, R221), 190,480 B (186.0 KiB) measured, 16 B over. Then load 187 -> 188 KiB (2026-11-15, test image): the renderers' coverage picture (`Cmd::Cover`, ink a sheet at an eighth of the bytes: R215, R221), 191,552 B (187.1 KiB) measured.
    // Then load 188 -> 190 KiB (2026-11-23, test image): the renderers' 16-bit picture (`Cmd::Pic16`, a program's map at half the bytes) and a zoom's layers (`Cmd::Layers`: a frame captured into layer B, shown as two 16-bit copies, Calendar's zoom D), 193,760 B (189.2 KiB) measured;
    // 191 KiB with the capture in two parts (one a frame inside the budget), 194,748 B (190.2 KiB) measured. Then load 191 -> 194 KiB (2026-11-24, test image): an app's window opening on the layers (R395): a show's plain 1:1 copy, its title-bar band and the per-screen record of what
    // a show left (the whole layer copied only when the back picture lacks it), a capture in any number of parts and taking the kept screen: 198,068 B (193.4 KiB) measured, 3,276 B over 194,792. Zeroed RAM +40 B (the record): `Show`'s band is a row count, not a rectangle, so no
    // frame's command slots grew. Then load 194 -> 198 KiB (2026-11-25, test image): the 2D renderer skips what a later fill or panel's clear writes over (R414: Notes' paper, two crossing fills a sheet over its binding, copied 2.1 and blended 1.7 times its damage a frame), its pieces
    // joined where they share an edge: 201,456 B (196.7 KiB) measured, +3,280 over 198,176. Zeroed RAM 53 -> 55 KiB (2026-11-25, test image): the 3D state's tile kinds (the renderer's per-tile selection, 600 B) and the 3D compose's state (R414 step 3, ~400 B): 55,256 B measured; its
    // load 3 KB smaller (the graphics service built for size, ADR-0005 rule 8). Then load 198 -> 200 KiB and zeroed RAM 55 -> 56 KiB (2026-12-04, test image): the 3D renderer's perspective quads and row-order textures (SPB-3a, the carousel: `Paint::Projected`, `Texture::rows_at`, the
    // modulate word for tinted opaque textures; Claude's call); 204,672 B and 56,400 B measured (the textures' two new fields in the service's tables). Then load 200 -> 201 KiB (2026-12-04, test image): the 2D renderer's frost rows and its clear under Aero glass (SPB-7b); 204,804 B
    // measured, 4 B over. 202 KiB on 2026-12-05 (test image): the service's `Fill::Projected` (the carousel's perspective quads, SPB-3d) in its quad path; 206,304 B measured. 203 KiB the same day (test image): the damage list folding to the one rectangle round it once its pieces add
    // up to more (`rp_draw::add_damage`, R532); 207,212 B measured. 209 KiB the same day (test image): the 2D renderer's opening in depth (`LayerOp::Depth`, R521: its two scaled copies, the border's fills and the planes' switch); 213,036 B measured.
    Budget {
        image: "rp-scene",
        // 210 KiB on 2026-12-05: `rp_draw::panel_cmds` draws a panel cut by the screen's top (R540);
        // 214,496 B measured. 211 KiB the same day: the light look's streak table (R542,
        // `rp_draw::frost:: STREAKS_LIGHT`, 833 B) the frame names; 215,424 B measured. 212 KiB the
        // next day: the deep dive's branch merged in (`rp_draw::on_glass`, the lit see-through fills,
        // R538); 216,236 B measured. 214 KiB on 2026-12-06 (Claude's call): the glass's transform on
        // every panel's fills and corners and the streaks' strength (R560); 218,292 B measured. 216 KiB
        // the same day (test image; Claude's call): a steady scene's plan and its put-off carry in the
        // graphics service, and the 3D list's 2D frames counted by reason (R571); 220,472 B measured.
        // 222 KiB on 2026-12-09 (test image; Claude's call): the contrast dial on the glass panels
        // (R630); 224,528 B measured. 224 KiB on 2026-12-11 (test image; Claude's call): the renderers
        // blend Aero's glow under a glowing font's words (rp_draw:glow_ring, one glass everywhere);
        // 228,224 B measured. RAM 58 KiB on 2026-12-12 (Claude's call; R722): the 2700G renderer keeps
        // 40 text atlases, not 32 (each glowing font's glow a pair of its own); 59,352 B measured. 224
        // -> 226 KiB on 2026-12-13 (test image, R761): every crash report flushed to the cards before
        // its box, so a crash that goes on to hang keeps its report; 230,460 B measured. 226 -> 227 KiB
        // on 2026-12-15 (test image; Claude's call): the graphics service plans a composed list's frame
        // from its own tiles (K9, Calendar's drag); 231,444 B measured, 20 B over. 229 KiB on
        // 2026-12-15 (test image, R811): glass cut at the screen's left as at its top (`Cmd::Panel`'s
        // `left`) on the CPU's and the 2D engine's paths; 233,440 B measured. 229 -> 231 KiB, RAM 59 ->
        // 61 KiB, on 2026-12-16 (test image, R817; Claude's call): the region array written by the
        // tiles that changed alone, each tile's list kept (2,400 B of RAM); 235,656 B measured. 231 KiB
        // on 2026-12-16 (test image, R822): a list's cut edge faded (`Cmd::Fade`) on the CPU's, the 2D
        // engine's and the 3D core's paths; 235,872 B measured. 233 KiB the same day (test image):
        // R817's and R822's together; 237,668 B measured. 235 KiB the same day (test image): R824's
        // frame made ahead, in the service and the 3D renderer; 240,356 B measured. 237 KiB the same
        // day (test image): R479's start planned from each frame's own prediction, and why a frame
        // wasn't made ahead counted; 242,652 B measured. 239 KiB the same day (test image): R824's
        // frame made beside a render to its end (measured again at the next size run). 240 KiB on
        // 2026-12-19 (test image; Claude's call): the renderer draws a renewed picture's newest version
        // (R906, Notes' ink blinking); 244,880 B measured. 242 KiB on 2026-12-25 (test image): letters
        // past ASCII in both renderers (R1128, `Font::more`) met kit 20's code (246,512 B measured),
        // then kit 21's corners (R1172); 247,472 B measured. 243 KiB on 2026-12-26 (test image;
        // Claude's call): the 2D renderer's changed areas a few pixels apart drawn as one (`join`,
        // R1183); 248,528 B measured. 243 KiB on 2026-12-26 (test image; Claude's call): the 2700G's
        // pool filled from both ends (R1185); 248,232 B measured. 243 KiB on 2026-12-26 (test image;
        // Claude's call): nothing is drawn under a solid 16-bit picture (edb2f5485); 248,348 B
        // measured, 540 over. 244 KiB on 2026-12-26 (test image; Claude's call): the three met in kit
        // 22's join. 246 KiB on 2026-12-26 (test image; Claude's call): 249,832 B measured with kit
        // 22's join, 24 short of the limit. 246 to 250 KB, 2026-12-28: 188 bytes over with the next
        // kit's code (a test image).
        max_load: 250 * 1024,
        // RAM 58 -> 59 KiB on 2026-12-15 (test image; the same call):
        // K9's copy waits and their window in the service; 59,400 B.
        // 62 KiB on 2026-12-16 (test image; the same call): where a list
        // was last placed, so one that only slid sets four words a layer;
        // 62,472 B, 8 over. 64 KiB later the same day (test image; the
        // same call): the glass behind a slid list's rows in the lent 3D
        // state (R524, three records of the lit pieces); 64,064 B.
        max_zero: 64 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (item 69): the first GPU-drawn rectangle (MBX 2D engine),
    // with the display driver to adopt the screen and the CPU fill to time
    // against. 16.7 KiB measured (2026-10-13), + ~10%; then 19 -> 27 KiB
    // for the copy checks (step 2: off-screen, overlapping, colour-keyed,
    // timed), 23.7 KiB measured, + ~10%; then 27 -> 38 KiB for the DMA
    // timing and the past-16-MiB probe (ADR-0022 open questions 1-2), 34.0
    // KiB measured, + ~10%; then 38 -> 44 KiB for every way to copy down
    // over itself, checked and timed (2026-10-14), 39.1 KiB measured, + ~10%;
    // then 44 -> 50 KiB for the completion and interrupt-line stages (ADR-0022
    // question 5), 44.8 KiB measured, + ~10%.
    // Ratcheted 50 -> 59 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 57.3 KiB measured, + ~10%.
    Budget {
        image: "rp-mbx",
        // Ratcheted 59 -> 68 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 61.7 KiB measured, +~10%.
        max_load: 68 * 1024,
        // 20 -> 21 KiB on 2026-12-25 (test image, R847: one shared path
        // for every lock, as rp-refresh); 20,500 B measured.
        max_zero: 21 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (renderer step 1, ADR-0022): the blend-state and display-
    // event probe (2026-10-14): 37.4 KiB measured, + ~10%; then 42 -> 51
    // KiB for B6 (ADR-0023's unknowns: stride 0, 32 bpp blending and
    // scan-out, an ARGB4444 destination), 46.1 KiB measured, + ~10%.
    // Ratcheted 51 -> 57 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 55.0 KiB measured, + ~10%.
    Budget {
        image: "rp-mbx-blend",
        // Ratcheted 57 -> 65 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 58.6 KiB measured, +~10%.
        // 65 -> 66 KiB on 2026-12-25 (test image, R847: one shared path
        // for every lock, as rp-refresh); 66,564 B measured.
        // 66 -> 67 KiB on 2026-12-31 (test image, R1335): the locks' shorter
        // way in and out; 67,692 B measured.
        max_load: 67 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (ADR-0024 M4): the MBX 3D core's first triangle. 19.9 KiB
    // measured (2026-10-14), + ~10%; then 22 -> 25 KiB for version 2 (the
    // parameter memory set-up, the clock vote, two table tries), 22.6 KiB
    // measured, + ~10%; then 25 -> 29 KiB for version 7 (the textured
    // square's format sweep), 26.2 KiB measured, + ~10%; then 29 -> 33 KiB
    // for version 8 (8 forms of the square first), 30.1 KiB, + ~10%; then
    // 33 -> 36 KiB for version 22 (recovery after a timed-out render, the
    // alpha-source and filtering sweeps), 33.1 KiB measured; then 36 -> 42
    // KiB for version 24 (T10-T13: the interrupt line, depth across
    // renders, filtering and mipmaps, 32-bit and PVRTC textures), 39.3 KiB
    // measured, + ~7%; tightened 42 -> 35 KiB for version 26 (the clock
    // and 16-bit target stages; texture helpers gone), 31.2 KiB measured;
    // raised to 44 KiB for version 29 (option A's clock and CS3 bus-timing
    // steps: per-step flush, read-back, all-free-memory patterns, the
    // report lines), 41.0 KiB measured.
    // Test image (ADR-0026, 2026-10-18): the alpha test, depth "less"
    // without it and 8-bit grey textures; rp-mbx3d's proven set-up only.
    // 20.3 KiB measured, + ~15%.
    // Ratcheted 24 -> 32 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 28.7 KiB measured, + ~10%.
    // Ratcheted 32 -> 40 KiB on 2026-10-22 (test image): test M, the second
    // texture unit through the tile accelerator (the gate's P5); 35.1 KiB
    // measured, + ~10%.
    // Ratcheted 53 -> 61 KiB on 2026-10-23 (test image): test G3, Dell's
    // colour clear and the backgrounds at three divide-1 clocks; the G3
    // variant 55.4 KiB, + ~10%.
    // Ratcheted 46 -> 53 KiB on 2026-10-23 (test image): test G2, the TA's
    // choices one at a time through the direct path (per-tile lists, the
    // four-corner and clear objects); the G2 variant 48.1 KiB, + ~10%.
    // Ratcheted 40 -> 46 KiB on 2026-10-23 (test image): the on-screen
    // label (every device program shows its step) and test G, Gouraud at
    // the cores' divide 1 through the TA (the G variant, the larger build,
    // 41.6 KiB measured, + ~10%).
    // Ratcheted 74 -> 112 KiB on 2026-10-23 (test image): test G7 with the
    // emulator's frame embedded (our own scene, 30 KiB of region array and
    // objects); the variant 98.4 KiB, + ~10%. (The device's G7 variant
    // carries Dell's 177 KiB frame: a measurement variant, not held.)
    // Ratcheted 61 -> 74 KiB on 2026-10-23 (test image): test G5, Dell's
    // chip state copied under the loader, then halved (the state compared
    // word by word, the inherited way); the G5 variant with the emulator's
    // culprit 67.8 KiB, + ~10%.
    // Ratcheted 112 -> 128 KiB on 2026-10-24 (test image): test G15, the
    // CPU's operating point and core voltage per way (rp-hal-pxa27x's
    // clocks, the GPIO driver, the voltage codes) beside G14; the G15
    // variant with the emulator's frame 113.2 KiB, + ~10%.
    // Ratcheted 128 -> 140 KiB on 2026-10-27 (test image): the G17-G20
    // variants with the emulator's frame grew past 128 (128.5 KiB at most,
    // R58's run of every G test) as rp-mbx3d's TA set-up and quad streams
    // moved in (audit C81, P4); + ~9%.
    Budget {
        image: "rp-glesfeat",
        max_load: 140 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Ratcheted 44 -> 51 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 46.0 KiB measured, + ~10%.
    Budget {
        image: "rp-mbx3d",
        // Ratcheted 51 -> 58 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 52.1 KiB measured, +~10%.
        max_load: 58 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (ADR-0029): the RNG's noise sources measured, samples to
    // the card. 94.3 KiB measured (2026-10-15), + ~10%; most of it is
    // rp-fat's writes for both FAT32 and exFAT cards, as in the loader;
    // then 104 -> 117 KiB for interrupt-timestamped ticks (the IRQ
    // dispatch code), 106.5 KiB measured, + ~10%.
    // Ratcheted 117 -> 130 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 117.3 KiB measured, + ~10%.
    Budget {
        image: "rp-noise",
        max_load: 130 * 1024,
        // 20 -> 21 KiB on 2026-12-25 (test image, R847): 12 B more than
        // it had, the locks' words; 20,492 B measured.
        max_zero: 21 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (ADR-0026): RetroPane's own 3D renderer through its API,
    // reproducing rp-mbx3d versions 19-23 (stages S1-S7). 50.8 KiB measured
    // (2026-10-15), + ~10%; then 56 -> 70 KiB for run 3 (S8, the "less"
    // exploration, and exact render times), 64.8 KiB measured, + ~8%; then
    // tightened 70 -> 66 KiB for run 4 (S8 done and removed), 60.0 KiB
    // measured, + ~10%; then 66 -> 72 KiB for S5's "less" and alpha-test
    // cases (ADR-0026 option a, 2026-10-18), 66.0 KiB measured, + ~9%.
    // Ratcheted 72 -> 83 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 74.6 KiB measured, + ~10%.
    // Ratcheted 83 -> 91 KiB on 2026-10-28 (test image): the renderer it
    // drives grew (R78 item 3's four-corner objects, R88's set-up: the
    // tile walk, the hashed list cache and its eviction); 83.1 KiB
    // measured, + ~9%.
    Budget {
        image: "rp-mbx3d-api",
        // 91 -> 92 KiB on 2026-12-16 (test image, R817; Claude's call): the region
        // array written by the tiles that changed alone, each tile's list kept
        // (2,400 B of RAM); 93,424 B measured.
        max_load: 92 * 1024,
        // Zeroed RAM 24 KiB on 2026-12-16 (test image, R817): its stack 16 -> 20 KiB.
        max_zero: 24 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (the performance gate's P4, docs/design/p4-ta-speed.md):
    // the tile accelerator against the CPU binner, six content sets, six
    // ways; its quads made as they are wanted and its buffers in the SDRAM
    // pool, so the zeroed RAM is the runtime's alone. 55.5 KiB measured
    // (2026-10-25), + ~10%.
    Budget {
        image: "rp-tabench",
        // 62 KiB on 2026-12-28 (test image; Claude's call): the shared start and
        // card code joined from the drivers' branch; 62,680 B measured.
        max_load: 62 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (docs/design/ui.md, the 3D compositor proposal's GPU
    // facts): run A (fill rate, layers, partial frames, rectangular
    // textures, uploads, frame-event watch tests) and run B (texture-word
    // probes). 95.9 KiB measured (2026-10-19), + ~10%; zeroed RAM 19.7 KiB
    // (the renderer's state), + ~12%. Ratcheted 2026-10-20 (test image,
    // the rule): the run log on the card as the run goes (rp-cardlog: the
    // SD driver and FAT32 + exFAT, ~52 KiB of it the file systems, to
    // reserve the file; quality audit C24 has the smaller design, the
    // loader reserving it): 178.0 KiB measured, + ~10%; zeroed RAM 23.7
    // KiB (+ the 4 KiB reservation scratch), + ~10%. Lowered 196 -> 117
    // KiB on 2026-10-20: the card log is the loader's now (every run keeps
    // one, quality audit C24), so the image no longer carries the SD
    // driver and the file systems; 109.5 KiB measured,
    // + ~10%; zeroed RAM 26 -> 22 KiB (no reservation scratch). Zeroed RAM
    // ratcheted 22 -> 24 KiB on 2026-10-21 (test image): run FF's 2D
    // renderer frame (`FF_FRAME`), 22,840 B measured. Ratcheted 117 -> 140
    // KiB on 2026-10-23 (test image): run GC3 carries run FT2 and GC2's
    // machinery in one image, 128,680 B measured. Zeroed RAM 24 -> 32 KiB
    // the same day: the stack 16 -> 24 KiB (runs GC2H, GC2H2 and GC3 near
    // 80% of 16), 28,408 B measured. Ratcheted 140 -> 170 KiB on 2026-10-24
    // (test image): runs GC2O-GC2Q (the tile orders, the one-pass check,
    // the write-out search and the climb above 133.25 / 1); GC2Q's variant
    // 152,952 B measured, + ~10%. Zeroed RAM ratcheted 32 -> 40 KiB on
    // 2026-10-25 (test image): the stack 24 -> 32 KiB (the GC2 soaks'
    // shared code at 80% of 24, GC2Y 19,928 B in the emulator), 34,912 B.
    // Ratcheted 170 -> 192 KiB on 2026-10-25 (test image): runs GC2AE and
    // GC2AF (R69: the source search, the display's fetch and the CPU's
    // status reads switched per run); GC2Q's write-out variant 175,248 B
    // measured, + ~10%. Zeroed RAM ratcheted 40 -> 48 KiB the same day: the
    // stack 32 -> 40 KiB (run GC2AG's second renderer, 29,256 B deep in the
    // emulator). Zeroed RAM ratcheted 48 -> 56 KiB on 2026-10-27: the stack
    // 40 -> 48 KiB (run GC2BG runs the tile-order soak's plans inside its
    // warm-up's frame with the on-die renderer beside the first, 33,744 B
    // deep in the emulator); 52,968 B measured. Loaded ratcheted 192 -> 196
    // KiB on 2026-10-27 (test image): run GC2BS (the port's cures, the
    // scene-3 forms, the paired proof) put the biggest variant (GC2Q's
    // write-out one) at 197,360 B. Loaded ratcheted 196 -> 200 KiB on
    // 2026-10-27 (test image): runs GC2BT-GC2BV (the region array on the
    // die, the diagonal's forms, the seals) put the biggest variant at
    // 201,716 B. Zeroed RAM ratcheted 56 -> 64 KiB on 2026-10-27: the stack
    // 48 -> 56 KiB (run GC2BT, 40,456 B deep in the emulator); 59,496 B
    // expected. Zeroed RAM ratcheted 64 -> 76 KiB on 2026-10-28 (test
    // image, R94): GC2CP's two long-lived renderers moved off the stack
    // into `.bss` (its stack was 79.9% deep on the X51v); 70,448 B
    // measured. 2026-10-29 (the overnight order, item 10: growth is a
    // budget decision, never a silent guard raise): the day's renderer
    // growth (quads, R88's list cache 128 -> 192) took plain GC2CA's stack
    // to 50,808 of 57,344 B (89%) in the emulator, failing its 80% check.
    // The stack stays 56 KiB: GC2CA's renderer moved into `.bss` too
    // (`GC2CA_HELD`), as GC2CP's, GC2CY's and GC2DA's are; GC2CA back under
    // 75%, every GC2C run's check passing; GC2CP 41,048 B (72%) on the
    // X51v. Zeroed RAM within 76 KiB (GC2CA's variant 61,160 B): no change.
    // Load 200 -> 204 KiB on 2026-11-07 (test image): the GC2 writeout,
    // renders and force variant measured 207,108 B with every image's stack
    // guard check (quality audit C27) and the service's cures by clock
    // (ADR-0035 amendment E, proposed). Load 204 -> 208 KiB on 2026-12-05
    // (test image, the budget rule): the shared renderers' growth since
    // (the carousel's 3D service, R509's glass) put the same variant at
    // 210,120 B (the emulator suite's build in the CI worktree).
    Budget {
        image: "rp-gpubench",
        max_load: 208 * 1024,
        max_zero: 76 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (docs/research/storage-speed.md): the CF socket's timings,
    // the card's CIS and IDENTIFY, five read paths timed; report only. 32.8
    // KiB measured (2026-10-15), + ~10%. Ratcheted 37 -> 45 KiB on
    // 2026-10-20 (test image): the card log for every run the loader starts
    // (rp_hal_x51v:cardsink, quality audit C24: each line onto the SD or CF
    // card the loader set up, ~4.5 KiB of sector writes and the sync); 44.6
    // KiB measured, + ~10%. Ratcheted 45 -> 50 KiB on 2026-10-24 (test
    // image): the card log's slots (reminder R22: `cardsink::taken` marks
    // the CF card the image takes); 46,124 B measured, + ~10%.
    Budget {
        image: "rp-cftime",
        max_load: 50 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (docs/research/storage-speed.md): the SD card's registers
    // and speeds by size, DMA, pre-erase, clock code and FAT layer. 74.7
    // KiB measured (2026-10-15, most of it the FAT layer, which also makes
    // the test file), + ~10%.
    // Ratcheted 82 -> 94 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 84.9 KiB measured, + ~10%.
    Budget {
        image: "rp-sdtime",
        max_load: 94 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Device test (docs/research/storage-speed.md items 1-4): CF read paths
    // and attach cycles, SD reads by size, an SD DMA write soak across a
    // card swap and the lock switch. Provisional until measured.
    Budget {
        image: "rp-storfast",
        // Ratcheted 96 -> 108 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 98.1 KiB measured, +~10%.
        // Ratcheted 108 -> 120 KiB on 2026-10-24 (test image): C4-C5, the
        // CF card's own timing and its margin (reminder R7); 111.8 KiB
        // measured once the size check read the real build (arm_release).
        // Ratcheted 120 -> 148 KiB on 2026-10-24 (test image): C7, the CF
        // write test (rp-fat built a second time, for the CF card) and C8,
        // the CPLD interrupt reads (R28, R24); 133.8 KiB measured.
        // Ratcheted 148 -> 164 KiB on 2026-10-25 (test image): C9-C13, the
        // CF write ladders, each write's phases timed, fresh sectors and the
        // rewrite cost, the CFA erase commands, the rewrite cost by size
        // (R28); 150.9 KiB measured.
        max_load: 164 * 1024,
        // +2 KiB on 2026-12-28 (test image): its stack, over the 75% rule.
        // +1 KiB on 2026-12-31 (test image): 22,536 B measured, 8 over, with
        // the locks' shorter way in and out (R1335).
        max_zero: 23 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (ADR-0025 S0-S2): the MVED1 video decoder's clock, reset
    // and frame conversion. 27.7 KiB measured (2026-10-14; 36.6 KiB with
    // Debug formatting in its log, replaced by plain hex), + ~10%.
    // Ratcheted 31 -> 40 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 36.1 KiB measured, + ~10%.
    // Ratcheted 40 -> 42 KiB on 2026-10-22 (test image): the card log
    // no longer waits on a busy card (quality audit C59: sends, polls,
    // catches up at check-ins); 40.7 KiB measured.
    Budget {
        image: "rp-mved",
        // Ratcheted 42 -> 50 KiB on 2026-10-25 (test image): the on-screen
        // step label from the first moment (the label-the-screen rule) and
        // the results screen's prompt; 45.8 KiB measured, +~10%. Ratcheted
        // 50 -> 73 KiB on 2026-12-25 (test image): the S9 build (the driver
        // itself, the ideal transform, whole-frame feeds and the display's
        // signature); 66.5 KiB measured, + ~10%.
        max_load: 73 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image (ADR-0031, audit item 67): the PXA270's clocks taken,
    // every operating point measured, turbo and relock costs. 28.7 KiB
    // measured (2026-10-15), + ~10%; then 32 -> 36 KiB for version 3
    // (breadcrumbs on screen and in 2700G memory after run 1 never
    // returned), 31.9 KiB measured, + ~12%.
    // Ratcheted 36 -> 41 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 40.2 KiB measured, + ~10%.
    Budget {
        image: "rp-clocks",
        // Ratcheted 41 -> 51 KiB on 2026-10-21 (test image): quality audit
        // C38, every crash through rp-image (the card-log line, the crash
        // box, the fault's word and SPSR). 46.3 KiB measured, +~10%.
        // Ratcheted 51 -> 71 KiB on 2026-10-30 (test image): stage C2b
        // (`RP_CLOCKS_OC`, the core past 624 MHz, approval): its checks
        // and the touch controller as a thermometer (SSP and the TSC2046
        // driver). 64.2 KiB measured with it, + ~10%; the default build
        // stays at 48 KiB (the stage compiled out).
        max_load: 71 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Bring-up experiment: USB reconnect candidates (ADR-0012). Provisional.
    // Ratcheted 24 -> 34 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 30.2 KiB measured, + ~10%.
    Budget {
        image: "rp-reconnect",
        // Load 34 -> 35 KiB on 2026-11-07 (test image): every image's stack
        // guard check in rt:check_in (quality audit C27), ~450 B measured.
        // 35 -> 36 KiB on 2026-12-13 (test image, R761): every crash report
        // flushed to the cards before its box, so a crash that goes on to
        // hang keeps its report; 36,840 B measured. 37 KiB on 2026-12-15
        // (Claude's call): the alarm that is always ahead of the counter
        // (`OsTimer::alarm_surely`, the loop's hang). 38 KiB on 2026-12-28
        // (Claude's call, a test image): 4 bytes were left, and the shared
        // USB, card and start code joined from the drivers' branch added
        // 64; 37,948 B measured.
        max_load: 38 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Bring-up experiment: the USB disconnect hunt (docs/hw/udc.md T4).
    // Provisional, as rp-reconnect.
    // Ratcheted 24 -> 34 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 29.7 KiB measured, + ~10%.
    Budget {
        image: "rp-unplug",
        // Load 34 -> 35 KiB on 2026-11-07 (test image): every image's stack
        // guard check in rt:check_in (quality audit C27), ~450 B measured.
        // 35 -> 36 KiB on 2026-12-13 (test image, R761): every crash report
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 36,576 B measured.
        // 36 -> 37 KiB on 2026-12-25 (test image, R847): every lock taken
        // through one shared path, 10 KB off the OS image and ~200 B on
        // the smallest ones; 36,872 B measured.
        // 37 -> 38 KiB on 2026-12-31 (test image, R1335): the locks' shorter
        // way in and out; 37,952 B measured.
        max_load: 38 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Diagnostics only: the first-light image (14.3 KiB measured, +~10%).
    // Ratcheted 16 -> 18 KiB on 2026-10-12: the shared crash path (crash
    // reports marked for the loader, kept on the card); 16.1 KiB measured.
    // 18 -> 21 KiB on 2026-10-15: the hand-off line (what the 2700G waited
    // for, item 72) and the CPLD shadow adopted from the shared table (item
    // 77); 19.0 KiB measured, +~10%.
    // Ratcheted 21 -> 27 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 23.6 KiB measured, + ~10%.
    Budget {
        image: "rp-light",
        // 28 KiB on 2026-12-04 (diagnostics): every image's IRQ entry
        // stirs its cycle count into the interrupt-timing pool (ADR-0029's
        // source A, `rt::irq_pool`), +20 B, and this one sat 20 B under 27.
        // 28 -> 29 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 29,104 B measured.
        // +1 KiB on 2026-12-26 (test image): every start clears an FIQ left
        // waiting and a stray one is named in the report (~230 B).
        max_load: 30 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // R740 (2026-12-26): one board bit changed and put back, a test image
    // (35,332 bytes: 0.8 KB of it the way back from a fault in the change,
    // 1.3 KB the card's lines low before its power goes).
    Budget {
        image: "rp-boardbit",
        max_load: 36 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // R740 (2026-12-26): three registers read as found, a test image.
    Budget {
        image: "rp-asfound",
        max_load: 27 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Diagnostics only: hand-over facts (items 72 and 77). Set at its first
    // build on 2026-10-15: 18.8 KiB measured, +~10%.
    // Ratcheted 21 -> 26 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 23.0 KiB measured, + ~10%.
    Budget {
        image: "rp-handover",
        // 26 -> 27 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 26,924 B measured.
        // +1 KiB on 2026-12-26 (test image): every start clears an FIQ left
        // waiting and a stray one is named in the report (~230 B).
        max_load: 28 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Diagnostics only: the night-light experiment (item 76), for a look by
    // eye and ears. Set at its first build on 2026-10-15: 19.6 KiB measured,
    // +~10%. Ratcheted 22 -> 28 KiB on 2026-10-20 (test image): the card log
    // for every run the loader starts (rp_hal_x51v:cardsink, quality audit
    // C24: each line onto the SD or CF card the loader set up, ~4.5 KiB of
    // sector writes and the sync); 24.4 KiB measured, + ~10%. Ratcheted 28
    // -> 30 KiB on 2026-10-22 (test image): the card log no longer waits on
    // a busy card (quality audit C59: sends, polls, catches up at
    // check-ins); 28.5 KiB measured.
    Budget {
        image: "rp-nightlight",
        // 30 -> 31 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 31,448 B measured.
        // 31 -> 32 KiB on 2026-12-25 (test image, R847: one shared path
        // for every lock, as rp-refresh); 31,856 B measured.
        // 31 -> 32 KiB on 2026-12-25 (test image, R1110): timed waits
        // that end with the timer dead, the crash's last line on the card;
        // 31,932 B measured.
        max_load: 32 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Diagnostics only: CF detect with the slot unpowered (the re-insert
    // fix, docs/hw/cf.md). Set at its first build on 2026-10-16: 18.3 KiB
    // measured, +~10%.
    // Ratcheted 21 -> 26 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 22.7 KiB measured, + ~10%.
    // Test image: Wi-Fi's first device step (R444, read only). Set at its
    // first build: measured, +~10%.
    Budget {
        image: "rp-wifiprobe",
        // +1 KiB on 2026-12-26 (test image): every start clears an FIQ left
        // waiting and a stray one is named in the report (~230 B).
        max_load: 30 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: Wi-Fi's second device step (R569, the MAC firmware
    // started by our driver). Set at its first build: measured, +~10%;
    // 2026-12-08 the memory map, radio and a scan (steps 5-7, frame
    // parsing): 70,264 B measured, +~3%. 76 KiB the same night (test
    // images ratchet freely): Windows Mobile's bring-up (the map laid
    // area by area, WEP options, the templates, the pools, INIT_MEMORY)
    // and the passive scan of channels 1-11; 76,496 B measured.
    // Bluetooth's first device step (wireless.md step 4): TI's script
    // checked and run, HCI's version and the radio's address. Set at its
    // first build (2026-12-08, test image): 65,368 B measured, +~10%.
    // 80 KiB (2026-12-09, test image; Claude's call): step 7, rp-bt's
    // inquiry and names; 77,520 B measured. 88 KiB (2026-12-09, test
    // image; Claude's call): step 3's tries, the line's state as found
    // and the radio's own reset, from the X51v's first run; 82,176 B
    // measured.
    Budget {
        image: "rp-btstart",
        // 89 KiB on 2026-12-11 (test image, M7a): the sends by DMA (the
        // send pair, the channel's arming); 90,148 B.
        // 89 -> 90 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 91,292 B measured.
        // +2 KiB on 2026-12-16: the radio's bring-up a step at a time
        // (R805), shared with the OS.
        // +1 KiB on 2026-12-26 (test image): every start clears an FIQ left
        // waiting and a stray one is named in the report (~230 B).
        // 93 -> 94 KiB on 2026-12-31 (test image, Claude's call): a
        // fault's report reads the crashed code's own stack, so it names who
        // called it (R1508); 95,636 B measured.
        max_load: 94 * 1024,
        // 24 KiB on 2026-12-10 (test image): its stack 16 -> 20 KiB, TI's
        // script read under the bring-up (the stack rule); 24,480 B. 26 KiB
        // on 2026-12-11 (M7a): the two 512-byte send buffers; 25,560 B.
        // 27 KiB on 2026-12-11 (test image, R731): the six DMA send
        // buffers; 26,656 B measured.
        // +2 KiB on 2026-12-12 (R743): the radio's send buffers are two of
        // 2,112 B (everything queued leaves as one transfer), 2,112 B more.
        // +2 KiB on 2026-12-28 (test image): its stack, over the 75% rule.
        max_zero: 31 * 1024,
        device: OnDevice::Returns,
    },
    // Bluetooth's keyboard step (ADR-0033 P-S3): rp-btstart's set-up
    // (rp-bt-x51v), ADR-0029's generator, pairing, L2CAP and HIDP, rp-hid's
    // boot keyboard and keymap. Set at its first build (2026-12-09, test
    // image; Claude's call): 123,216 B measured, 20,424 B zeroed, +~10%.
    // 156 KiB (2026-12-09, test image; Claude's call): a game controller
    // (its SDP record read into a layout, its reports shown) and step 11's
    // echo stream; 141,804 B measured. 188 KiB (2026-12-10, test image;
    // Claude's call): the bond sealed on the card (ADR-0033 R6: FAT's
    // writes, ChaCha20-Poly1305); 174,132 B measured. 196 KiB and 26 KiB
    // zeroed (2026-12-10, test image; Claude's call): the controller's
    // Device ID read from SDP and the controller list (SDL_GameControllerDB
    // packed, rp-devdb) streamed from the card, its map applied to each
    // report; 195,112 B and 24,536 B measured. 200 KiB the same day (test
    // image; Claude's call): Android's interop list streamed from the card
    // for the device found, its quirks shown and a fixed-PIN keyboard or a
    // no-guessing device acted on; 200,988 B measured.
    Budget {
        image: "rp-bthid",
        // 201 KiB on 2026-12-12 (test image, R745): the headset link dozes
        // between sounds and wakes before the next; 204,904 B measured.
        // 204 KiB on 2026-12-15 (test image, R804): two links at once;
        // 208,300 B measured.
        // +3 KiB on 2026-12-16: the radio's bring-up a step at a time
        // (R805), shared with the OS.
        // 208 KiB on 2026-12-19 (test image; Claude's call): the link's
        // QoS trial (R909, HCI QoS_Setup asked for and its answer read),
        // shared with the OS; 212,016 B measured.
        // 212 KiB on 2026-12-21 (test image; Claude's call): R945's link
        // events, 8 channels a link and the authentication asked again,
        // shared with the OS; 214,188 B measured.
        // 216 KiB on 2026-12-25 (test image; the owner's ruling: the device
        // lists inside the OS, never on the card): the controllers' and
        // Bluetooth quirks' lists, 8,727 B, are part of the image now, the
        // card's streaming reader gone; 217,848 B measured.
        // 217 KiB on 2026-12-27 (test image; Claude's call): the SD card's
        // driver sends a run its DMA failed at once more without it, shared
        // with the OS; 221,332 B measured.
        // 218 KiB on 2026-12-28 (test image; Claude's call): that driver cuts
        // a long write into runs of a ceiling (R1344's data loss), shared
        // with the OS; 222,384 B measured.
        // 218 -> 219 KiB on 2026-12-31 (test image, Claude's call): a
        // fault's report reads the crashed code's own stack, so it names who
        // called it (R1508); 223,244 B measured.
        max_load: 219 * 1024,
        // 27 KiB on 2026-12-11 (test image, R731): the six DMA send
        // buffers; 26,708 B measured.
        // +2 KiB on 2026-12-12 (R743): the radio's send buffers are two of
        // 2,112 B (everything queued leaves as one transfer), 2,112 B more.
        // 32 KiB zeroed on 2026-12-25 (test image; Claude's call): the
        // generator's ring, 2 KiB, filled by the crystal's interrupt
        // (ADR-0029); 30,896 B measured.
        max_zero: 32 * 1024,
        device: OnDevice::Returns,
    },
    // Bluetooth's sound step (ADR-0033 P-S4): rp-bthid's host, AVDTP,
    // A2DP's packer and steering, rp-sbc's encoder. Set at its first build
    // (2026-12-09, test image; Claude's call): 135,660 B measured, 20,368 B
    // zeroed, +~10%. Raised 2026-12-10 (test image, Claude's call): the
    // song from the card and the packets sent written back to it (FAT's
    // writer) and its SDP server: 170,328 B, 24,488 B zeroed. Raised
    // again 2026-12-10 (test image, Claude's call): AVRCP, SCMS-T and the
    // link's set-up and measures while music plays (bta2dp-0017):
    // 188,028 B. Raised again 2026-12-10 evening (test image, Claude's
    // call): the rate control's floor, stall rule and reasons, the lines
    // kept while music plays and shown after, the quality changes listed
    // (bta2dp-0025, -0026): 208,076 B measured. Zeroed raised the same
    // evening (test image, Claude's call): a 60 s song's lines kept while
    // it plays, 6 KiB. Loaded raised again the same evening (test image,
    // Claude's call): the link's settings confirmed before the first note
    // and the radio's answers served on every pass (bta2dp-0031: a loop
    // always behind never read them), the power-save mode shown:
    // 214,428 B measured. Raised again 2026-12-10 night (test image,
    // Claude's call): each headset's learned level, the channel scores,
    // the link's measures, and the encoder's measured joint stereo
    // (bta2dp-0042 to -0045): 223,444 B measured. 226 KiB on 2026-12-11
    // (test image, Claude's call): no code of its own changed; the crates
    // it shares with the shell built at opt-level "z" (R690: the shell
    // 27.7 KB smaller) cost it 2.4 KB of calls; 230,284 B measured.
    // 227 KiB on 2026-12-12 (test image, Claude's call, R738): the radio's
    // power-up and power-down drive the blue light's GPIO22 as Dell's
    // driver does; 231,512 B measured.
    Budget {
        image: "rp-bta2dp",
        // 230 KiB on 2026-12-15 (test image, R804): two links at once;
        // 235,460 B measured.
        // 231 KiB on 2026-12-15 (Claude's call): the alarm that is always
        // ahead of the counter (`OsTimer::alarm_surely`, the loop's hang).
        // +3 KiB on 2026-12-16: the radio's bring-up a step at a time
        // (R805), shared with the OS.
        // 236 KiB on 2026-12-21 (test image; Claude's call): R945's link
        // events, 8 channels a link and the authentication asked again,
        // shared with the OS; 240,308 B measured.
        // 237 KiB on 2026-12-23 (test image; Claude's call): R1021's
        // resync after a START refused as BAD_STATE, shared with the OS;
        // 241,720 B measured.
        // 238 KiB on 2026-12-30 (test image; Claude's call): the battery's
        // and the drivers' work joined, each within it alone; 242,928 B
        // measured.
        max_load: 238 * 1024,
        // 33 KiB on 2026-12-11 (test image, R731): the radio's DMA sends
        // six 352-byte buffers deep (were two of 512), so a burst of a
        // sound packet's pieces never spins the CPU; 32,840 B measured.
        // +2 KiB on 2026-12-12 (R743): the radio's send buffers are two of
        // 2,112 B (everything queued leaves as one transfer), 2,112 B more.
        max_zero: 35 * 1024,
        device: OnDevice::Returns,
    },
    // Bluetooth's call audio step (ADR-0033 P-S5): rp-bta2dp's host,
    // RFCOMM, the audio gateway (rp_bt::hfp), the voice link and its
    // tone and level (rp_bt::sco). Set at its first build (2026-12-10,
    // test image; Claude's call): 131,496 B measured, 24,480 B zeroed
    // (the 20 KiB stack), +~10%.
    Budget {
        image: "rp-bthfp",
        // 145 KiB on 2026-12-11 (test image, Claude's call): the runtime's
        // abort and undefined entries ask whether a guarded call is armed
        // (R694, 20 B); 147,476 B measured.
        // 146 KiB on 2026-12-12 (test image, R745): the link's doze and
        // wake; 148,488 B measured.
        // 148 KiB on 2026-12-15 (test image, R804): two links at once;
        // 151,512 B measured.
        // 149 KiB on 2026-12-15 (Claude's call): the alarm that is always
        // ahead of the counter (`OsTimer::alarm_surely`, the loop's hang).
        // +3 KiB on 2026-12-16: the radio's bring-up a step at a time
        // (R805), shared with the OS.
        // 154 KiB on 2026-12-21 (test image; Claude's call): R945's link
        // events, 8 channels a link and the authentication asked again,
        // shared with the OS; 156,640 B measured.
        // 156 KiB on 2026-12-21 (test image, R945, Claude's call): HCI
        // command flow control in the port (one command a credit, the
        // rest held); 157,944 B measured.
        // 156 -> 157 KiB on 2026-12-31 (test image, Claude's call): a
        // fault's report reads the crashed code's own stack, so it names who
        // called it (R1508); 159,760 B measured.
        max_load: 157 * 1024,
        // +2 KiB on 2026-12-12 (R743): the radio's send buffers are two of
        // 2,112 B (everything queued leaves as one transfer), 2,112 B more.
        max_zero: 29 * 1024,
        device: OnDevice::Returns,
    },
    // Bluetooth's power on its own (R667): bring_up with Dell's power-up
    // and power-down. Set at its first build (2026-12-10, test image;
    // Claude's call), +~10% over what's measured.
    Budget {
        image: "rp-btpower",
        max_load: 96 * 1024,
        // +2 KiB on 2026-12-12 (R743): the radio's send buffers are two of
        // 2,112 B (everything queued leaves as one transfer), 2,112 B more.
        max_zero: 26 * 1024,
        device: OnDevice::Returns,
    },
    // Both radios alone, unattended (the night of 2026-12-24, test image;
    // Claude's call): rp-wifinet's join without its TCP stack, and
    // rp-btpower's bring-up. Set at its first build, + ~10%. Zeroed 52 KiB
    // (2026-12-25): its stack 16 -> 20 KiB (41,624 B), and Bluetooth's two
    // receive buffers (R748, 4,224 B), + ~10%.
    Budget {
        image: "rp-radios",
        max_load: 320 * 1024,
        max_zero: 52 * 1024,
        device: OnDevice::Returns,
    },
    // R627 (2026-12-09, test image): the transmit chains and step 7's padded probe, 81,616 B measured, +~10%. 120 KiB (2026-12-09, test image; Claude's call): steps 8 and 9, the join and WPA2 (SHA-1, PBKDF2, AES, CCM, the handshake); 118,136 B measured. 132 KiB (2026-12-09, test image; Claude's call): step 10,
    // rp-net's IPv4, ARP and DHCP; 133,432 B measured. 136 KiB (2026-12-09, test image; Claude's call): the driver's WPA3 join (SAE's commit and confirm tries, the token, the RSN offers and selectors) linked in ahead of the image trying it (R643); 137,028 B measured. WPA3's CMAC and SHA-256 KDF stay out
    // (rp-wlan's key management is a type). 140 KiB (2026-12-09, test image; Claude's call): a wildcard probe on each channel and the table of every transmitter heard (R650's proof, R648's descriptor tail); 141,512 B measured. 200 KiB (2026-12-09, test image; Claude's call): WPA3's join with the network (SAE's
    // P-256 password element both ways, its commit and confirm, WPA3's SHA-256 KDF and CMAC MICs) and ADR-0029's generator (the pool, its health tests, ChaCha20); 200,452 B. 204 KiB: the network listened for and the join's evidence (208 KiB); a probe naming it on each channel (212 KiB); the antennas measured (216
    // KiB); the chip's state logged when the radio stops (220 KiB); R652's 8 s listen with no commands (224 KiB); the retry limits and the join frame's header (228 KiB); what hears us and the radio settings read back (236 KiB); the register window dumped (240 KiB); Windows Mobile's register values tried and the
    // beacon test (244 KiB); the interrupt gate and its stress test (248 KiB); its timings (252 KiB); R655's rejoin from the kept SAE key (260 KiB); its rate chooser and send measure (272 KiB); its SA Query (280 KiB); its power-save test (296 KiB), the battery meter's AUX survey (304 KiB); the open link and the
    // sleeping idle (312 KiB). R659: the battery states (the meter, the backlight, the console); set at its first build, + ~10%.
    Budget {
        image: "rp-power",
        // R659 step 5 (the parts, 2026-12-10): 45,544 B.
        // 45 -> 46 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 46,764 B measured.
        // 47 KiB on 2026-12-15 (Claude's call): the alarm that is always
        // ahead of the counter (`OsTimer::alarm_surely`, the loop's hang).
        // 47 -> 52 KiB on 2026-12-25 (test image, R659): step 5 turns
        // the parts off one after another, the radios by their own
        // drivers' power-off; 51,324 B measured.
        // 52 -> 56 KiB on 2026-12-28 (test image, R740): the voltage up
        // before a crash's report, and the stop that asks for a reset;
        // 55,736 B measured.
        max_load: 56 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // ADR-0041 S3: the Wi-Fi service alone (the radio, the session, the
    // board's files and generator, the console); set at its first build,
    // + ~10%.
    Budget {
        image: "rp-wifinet",
        // 216.7 KiB measured (SAE's and CCMP's code the most of it); 245.9
        // KiB with the stack's TCP and DNS (ADR-0041 S3c)
        max_load: 272 * 1024,
        // 33.6 KiB measured: the frame buffers and the held lines; +14 KiB
        // for the stack's two connections (ADR-0041 S3c)
        max_zero: 54 * 1024,
        device: OnDevice::Returns,
    },
    Budget {
        image: "rp-wifistart",
        // 331 KiB on 2026-12-10: Wi-Fi's control path built for size (the
        // OS's Wi-Fi, R681) inlines differently here; 338,400 B measured.
        // 332 KiB on 2026-12-15 (Claude's call): the alarm that is always
        // ahead of the counter (`OsTimer::alarm_surely`, the loop's hang).
        max_load: 332 * 1024,
        // R652: the radio phase's lines held in memory (32 KiB, HELD_BYTES)
        max_zero: 56 * 1024,
        device: OnDevice::Returns,
    },
    Budget {
        image: "rp-cfdetect",
        // Ratcheted 26 -> 29 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 26.3 KiB measured, +~10%.
        // 29 -> 30 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 30,700 B measured.
        // 31 KiB on 2026-12-15 (Claude's call): the alarm that is always
        // ahead of the counter (`OsTimer::alarm_surely`, the loop's hang).
        // 32 KiB on 2026-12-30 (test image; Claude's call): the same join;
        // 31,752 B measured, 8 over.
        max_load: 32 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: the audio check, moved out of the loader (its `tone`
    // command) in the loader diet of 2026-10-16. Set at its first build:
    // 22.7 KiB measured, +~10%. 2026-10-18: + the codec's power (CPLD 0x1C
    // bit 1 through the shared shadow) and its I2C gate: 26.1 KB measured,
    // 25 -> 28 KiB; then run 3 (four probe ways, the speaker amplifier, the
    // jack on GPIO83): 27.7 KiB measured, 28 -> 31 KiB; then 31 -> 35 KiB
    // for the I2C and DMA diagnostics and the I2S off-time measurement
    // (quality-audit B8), 31.6 KiB measured. Ratcheted 35 -> 41 KiB on
    // 2026-10-20 (test image): the card log for every run the loader starts
    // (rp_hal_x51v:cardsink, quality audit C24: each line onto the SD or CF
    // card the loader set up, ~4.5 KiB of sector writes and the sync); 36.7
    // KiB measured, + ~10%.
    Budget {
        image: "rp-tone",
        // Ratcheted 41 -> 46 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 41.1 KiB measured, +~10%.
        // Ratcheted 46 -> 50 KiB on 2026-12-26 (test image): the check that
        // raises the core's voltage before a faster clock or a sound or
        // card device (ADR-0031, R659), in every image. 47,124 B measured
        // (16 B were left before it), +~9%.
        max_load: 50 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: audio service step S1 (ADR-0032), everything through
    // rp-audio. Set at its first build on 2026-10-18: 33.3 KiB measured,
    // +~10%. Then 37 -> 43 KiB for the speaker amplifier diagnostic
    // (`RP_AUDIO_AMP_TEST`, runs 2-3's unheard note): 38.7 KiB measured.
    // Ratcheted 43 -> 48 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v:cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 43.3 KiB measured, + ~10%.
    Budget {
        image: "rp-audio-s1",
        // Ratcheted 48 -> 54 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 48.4 KiB measured, +~10%.
        // 54 -> 56 KiB on 2026-12-16 (test image, R801): the codec brought
        // up in steps; 55,284 B measured, 12 B under the old line.
        max_load: 56 * 1024,
        // +1 KiB on 2026-12-26 (test image): every start clears an FIQ left
        // waiting and a stray one is named in the report (~230 B).
        max_zero: 21 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: audio service step S2 (ADR-0032), the mixer through
    // rp-audio on the X51v's wiring (rp-audio-x51v). Set at its first build
    // on 2026-10-19: 70.1 KiB measured, +~10%. Then 77 -> 90 KiB the same
    // night: the 48 kHz coefficient table (6.5 KB, read-only), the faster
    // block path and the measurement modes (cycle counts, the bench):
    // 81.4 KiB measured.
    Budget {
        image: "rp-audio-s2",
        // Ratcheted 90 -> 100 KiB on 2026-10-21 (test image): quality
        // audit C38, every crash through rp-image (the card-log line, the
        // crash box, the fault's word and SPSR). 90.8 KiB measured, +~10%.
        // 100 -> 101 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 102,568 B measured.
        // 101 -> 104 KiB on 2026-12-16 (test image, R801): the codec brought
        // up in steps; 105,536 B measured.
        // 104 -> 114 KiB on 2026-12-26 (test image, R1330): the audio
        // service's headphone and wide-sound paths from the drivers' branch;
        // 106,560 B measured, +~7%.
        max_load: 114 * 1024,
        // 20 -> 21 KiB on 2026-12-25 (test image, R847: one shared path
        // for every lock, as rp-refresh); 20,488 B measured.
        max_zero: 21 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: films played whole (ADR-0042), this build without any
    // (`RP_FILM` packs them in). Set at its first build on 2026-12-25:
    // 81.9 KiB loaded, +~10%; 237.0 KiB zeroed (AAC's decoder and arena,
    // MP3's and the film's decoder, all made in place), +~8%.
    // 280 KiB zeroed from 256 (2026-12-27): Windows Media's decoders beside
    // them (B5, B6): 264.6 KiB.
    Budget {
        image: "rp-film",
        max_load: 90 * 1024,
        max_zero: 280 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: display calibration C1 (docs/design/display-calibration.md),
    // the gamma table judged by eye. Set at its first build on 2026-10-17:
    // 25.9 KiB measured, +~10%. Raised for the guided run 5 (six dials,
    // saturation redraw, steps): 28.8 KiB measured, +~10%. Test image: the
    // screen's patches for a colorimeter (`cargo xtask measure`). Set at its
    // first build on 2026-10-17: 17.3 KiB measured, +~10%. 2026-10-17 (C6): +
    // the 8 KiB program room the PC writes a measurement program into (28.4 KB
    // measured). Ratcheted 30 -> 37 KiB on 2026-10-20 (test image): the card
    // log for every run the loader starts (rp_hal_x51v:cardsink, quality audit
    // C24: each line onto the SD or CF card the loader set up, ~4.5 KiB of
    // sector writes and the sync); 32.5 KiB measured, + ~10%. Ratcheted 37 ->
    // 39 KiB on 2026-10-22 (test image): the card log no longer waits on a
    // busy card (quality audit C59: sends, polls, catches up at check-ins);
    // 37.0 KiB measured.
    Budget {
        image: "rp-screen-measure",
        // 39 -> 40 KiB on 2026-12-13 (test image, R761): every crash
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 40,696 B measured.
        // 40 -> 41 KiB on 2026-12-25 (test image, R847 and R1110 joined:
        // one shared path for every lock, timed waits that end with the
        // timer dead), as rp-refresh; 41,136 B measured.
        max_load: 41 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: the refresh-rate test (display calibration C3). Set at
    // its first build on 2026-10-17: 24.1 KiB measured, +~10%.
    // Ratcheted 27 -> 32 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 28.4 KiB measured, + ~10%.
    // Ratcheted 32 -> 34 KiB on 2026-10-22 (test image): the card log
    // no longer waits on a busy card (quality audit C59: sends, polls,
    // catches up at check-ins); 32.7 KiB measured.
    Budget {
        image: "rp-refresh",
        // Load 34 -> 35 KiB on 2026-11-07 (test image): every image's stack
        // guard check in rt:check_in (quality audit C27), ~450 B measured.
        // 35 -> 36 KiB on 2026-12-13 (test image, R761): every crash report
        // report flushed to the cards before its box, so a crash that
        // goes on to hang keeps its report; 36,696 B measured.
        // 36 -> 37 KiB on 2026-12-25 (test image, R847): every lock taken
        // through one shared path, 10 KB off the OS image and ~200 B on
        // the smallest ones; 37,036 B measured.
        // 36 -> 37 KiB on 2026-12-25 (test image, R1110): timed waits
        // that end with the timer dead, the crash's last line on the card;
        // 37,032 B measured.
        max_load: 37 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Ratcheted 32 -> 40 KiB on 2026-10-20 (test image): the card log for
    // every run the loader starts (rp_hal_x51v::cardsink, quality audit C24:
    // each line onto the SD or CF card the loader set up, ~4.5 KiB of sector
    // writes and the sync); 35.3 KiB measured, + ~10%.
    // Ratcheted 40 -> 44 KiB on 2026-10-24 (test image): the card log sets
    // the CF socket to Windows Mobile's timing before each write (R7);
    // 40.1 KiB measured.
    Budget {
        image: "rp-display-cal",
        max_load: 44 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // Test image: the C6 looks test (two LZ4-packed photos, chart, ramps
    // under the measured tables). Set at its first build on 2026-10-17 to
    // the loader's own ceiling for a loaded image (928 KiB): the photos
    // decide its size, and a test image's size doesn't matter.
    Budget {
        image: "rp-looks",
        max_load: 928 * 1024,
        max_zero: 20 * 1024,
        device: OnDevice::Returns,
    },
    // OS component, set at its first build on 2026-12-22 (os-slim F5): the
    // music decoders as their own program, read from the card and laid out
    // in a room by the shell while music plays (its code out of rp-today's
    // line, its state out of the RAM pool while none does). Never started
    // by the loader: a program the shell calls. Its zeroed data is the six
    // decoders' state, their 128 KB work block and the call area.
    // OS component, set at its first build on 2026-12-22 (os-slim F6): TLS
    // as its own program (rustls, the certificates' parser, the keys and
    // their 104 KB heap in its own `.bss`), laid out in a room by the
    // shell while a station is on https://. Never started by the loader.
    // R1056 (2026-12-24, today-0266: half the https stations silent):
    // Mozilla's roots (about 55 KB) and TLS 1.2's suites to come: 448 KiB.
    // Laid into its own pages as it is read (R1057): no buffer its size.
    Budget {
        image: "rp-tls-program",
        max_load: 448 * 1024,
        max_zero: 128 * 1024,
        device: OnDevice::NeverReturns,
    },
    // R1111 (2026-12-25): the film engine as its own program, its ring
    // (384 KB), the decoder's 60 KB of tables and the mail in its `.bss`.
    // Never started by the loader.
    // 176 KiB from 128 (2026-12-27): Windows Media Video 7 and 8, MP42 and
    // MP43 (ADR-0042 B5), 42,552 B after making them small (54,684 at first):
    // 172,888 B measured.
    // 248 KiB from 176 (2026-12-27): Windows Media Video 9 (B6), 76 KB of
    // which 7 are tables, the pixel loops alone built for speed (92 KB
    // before); its decoder's 18 KB of state zeroed. Its pictures take none.
    // 276 KiB from 248 the same day: what the chip can't draw of Windows
    // Media 7 and 8 (B7), 27.8 KB; 276,480 B measured.
    // 324 KiB from 276 the same day: H.263, Flash's kind and QuickTime's and
    // the WAV format's old sounds (B8) 7.3 KB, Motion JPEG (B9) 13, MKV and
    // FLV files (B10) 31, their readers and the join; 328,680 B measured.
    // Zeroed 496 from 488: Motion JPEG's tables and a unit's words, 11.5 KB.
    // Zeroed 560 from 496 the same day (B11): the ring is 448 KB, 48 of it a
    // Windows Media film's sound alone, which the pictures had kept from
    // being read; RAM taken only while Videos is open.
    // 340 KiB from 332 (2026-12-31, R1253): Windows Media 9 drawn by the
    // processor's media unit, its filters, transform, edges and their test at
    // the opening 7 KB, 5 KB of doubled plain code out; a third fewer
    // instructions a picture. 343,744 B measured; RAM only while Videos is open.
    // 344 KiB from 340 (2026-12-31, R1253; Claude's call under the owner's
    // delegation of 2026-11-30): the band, still areas passed over, a
    // coefficient in one load, whole pictures handed over (10.2 KB), after
    // 3 KB out by building the engine and its files' readers at the
    // decoder's own level; 351,016 B measured, the zeroed 1 KB less.
    Budget {
        image: "rp-film-program",
        max_load: 344 * 1024,
        max_zero: 560 * 1024,
        device: OnDevice::NeverReturns,
    },
    // R1111 (2026-12-25, kit 20's size a yardstick, not a wall): Windows
    // Media Audio 1 and 2 (29,424 B loaded, a third of it tables; 656 B of
    // state, its work in the block the others share): 328 KiB, 3.8 KB spare.
    // 2026-12-27 (ADR-0042 B11, B12): Windows Media Audio Professional and
    // Lossless, which the X51v's own player takes, for 26.5 KB of the two
    // together, no memory of their own: 358,504 B measured, 352 KiB.
    Budget {
        image: "rp-decode",
        max_load: 352 * 1024,
        max_zero: 264 * 1024,
        device: OnDevice::NeverReturns,
    },
];

/// The device's RAM (docs/memory-budget.md).
pub const DEVICE_RAM: u64 = 64 << 20;
/// What the OS must leave for apps: at least what Windows Mobile leaves on
/// the X51v (about 52 MB free).
pub const APP_RAM_FLOOR: u64 = 52 << 20;

/// A part of the OS and the RAM it may take, top-down
/// (docs/memory-budget.md). The images listed count against it with their
/// whole budgets (loaded + zeroed).
pub struct Allotment {
    /// What it is.
    pub part: &'static str,
    /// Its share of RAM.
    pub bytes: u64,
    /// The images built so far that belong to it.
    pub images: &'static [&'static str],
}

const MIB: u64 = 1 << 20;

/// The OS's parts: together at most `DEVICE_RAM - APP_RAM_FLOOR`.
pub const ALLOTMENTS: &[Allotment] = &[
    Allotment {
        part: "kernel image (code, data, static tables, stacks)",
        bytes: MIB,
        images: &["rp-kernel"],
    },
    Allotment {
        part: "kernel memory in use (page tables, compressed store, thread stacks)",
        bytes: MIB,
        images: &[],
    },
    Allotment {
        part: "driver hosts (storage, display+input, audio, connectivity, power)",
        bytes: MIB,
        images: &[],
    },
    Allotment {
        part: "service manager and system services (files, registry)",
        bytes: MIB,
        images: &[],
    },
    Allotment {
        part: "window manager (GWES), shell, Today screen",
        bytes: 3 * MIB,
        images: &[],
    },
    Allotment {
        part: "Windows Mobile libraries (coredll, aygshell, GDI, GAPI; shared code)",
        bytes: 2 * MIB,
        images: &[],
    },
    Allotment {
        part: "networking (TCP/IP, TLS 1.3, Wi-Fi)",
        bytes: 2 * MIB,
        images: &[],
    },
    Allotment {
        part: "headroom",
        bytes: MIB,
        images: &[],
    },
];

/// Checks the top-down budget: the parts and the apps' floor fit the
/// device, each image belongs to one part at most, and each part's images'
/// budgets fit inside it.
pub fn check_allotments(
    budgets: &[Budget],
    allotments: &[Allotment],
    device: u64,
    floor: u64,
) -> Result<(), String> {
    let total: u64 = allotments.iter().map(|a| a.bytes).sum();
    if total + floor > device {
        return Err(format!(
            "the OS's parts take {} KiB: with {} KiB kept for apps that is more than the device's {} KiB (docs/memory-budget.md)",
            total / 1024,
            floor / 1024,
            device / 1024
        ));
    }
    for a in allotments {
        let mut used = 0;
        for image in a.images {
            if allotments
                .iter()
                .filter(|o| o.images.contains(image))
                .count()
                > 1
            {
                return Err(format!(
                    "{image} is counted in two parts of the memory budget"
                ));
            }
            let b = budgets
                .iter()
                .find(|b| b.image == *image)
                .ok_or_else(|| format!("{image} is in the memory budget but has no size budget"))?;
            used += b.max_load + b.max_zero;
        }
        if used > a.bytes {
            return Err(format!(
                "{}: its images' budgets ({} KiB) exceed its share ({} KiB) of the memory budget (docs/memory-budget.md)",
                a.part,
                used / 1024,
                a.bytes / 1024
            ));
        }
    }
    Ok(())
}

/// Where the loader puts every image, and where its area ends (the
/// resident loader's home, R208): `rp_hal_x51v::devices::IMAGE_BASE` and
/// `IMAGE_MAX`, docs/hw/memory-map.md.
pub const IMAGE_BASE: u64 = 0xA800_8000;
pub const IMAGE_END: u64 = 0xA840_0000;
/// Where the OS's own image must end: the area's last megabyte is Game
/// Mode's (the game's file is read there, its swap staged through it, then
/// the game has it as RAM: `rp_hal_x51v::devices::take_image_tail`). On
/// 2026-12-16 the image ended 30,864 B past this within every other budget,
/// and Half-Life no longer started.
pub const IMAGE_TAIL: u64 = IMAGE_END - (1 << 20);

/// Why an image spanning `span` leaves Game Mode no megabyte, if so.
fn tail_taken(image: &str, span: Option<(u64, u64)>) -> Option<String> {
    let (_, hi) = span?;
    (image == "rp-today" && hi > IMAGE_TAIL).then(|| {
        format!(
            "rp-today ends at {hi:#x}, {} B past {IMAGE_TAIL:#x}: no megabyte is left for Game Mode to read a game into, and no game would start. Move zeroed RAM into the RAM pool (as the music player's)",
            hi - IMAGE_TAIL
        )
    })
}

/// Loaded and zero-initialised byte counts of an ELF32 image.
#[derive(Debug, PartialEq, Eq)]
pub struct Sizes {
    /// PROGBITS sections that occupy memory.
    pub load: u64,
    /// NOBITS sections that occupy memory (.bss, stack).
    pub zero: u64,
    /// The lowest and highest address the allocated sections cover.
    pub span: Option<(u64, u64)>,
    /// The same for the loaded (PROGBITS) sections alone, and for the
    /// zeroed (NOBITS) ones.
    pub load_span: Option<(u64, u64)>,
    /// See [`Sizes::load_span`].
    pub zero_span: Option<(u64, u64)>,
}

const SHF_ALLOC: u32 = 0x2;
const SHT_NOBITS: u32 = 8;
const SHT_SYMTAB: u32 = 2;

/// Measures an ELF32 little-endian image by its section headers.
pub fn measure(elf: &[u8]) -> Result<Sizes, String> {
    measure_as(elf, false)
}

/// [`measure`] of a program xtask packages (`userimg`): its file leaves
/// the zeros at a section's end to the loader (os-slim F6), so they are
/// zeroed RAM, not loaded bytes, as the X51v takes them.
pub fn measure_packed(elf: &[u8]) -> Result<Sizes, String> {
    measure_as(elf, true)
}

fn measure_as(elf: &[u8], packed: bool) -> Result<Sizes, String> {
    let u16_at = |o: usize| elf.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| {
        elf.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    if elf.get(0..5) != Some(&[0x7F, b'E', b'L', b'F', 1]) {
        return Err("not an ELF32 file".into());
    }
    let shoff = u32_at(0x20).ok_or("truncated ELF header")? as usize;
    let shentsize = usize::from(u16_at(0x2E).ok_or("truncated ELF header")?);
    let shnum = usize::from(u16_at(0x30).ok_or("truncated ELF header")?);
    let mut sizes = Sizes {
        load: 0,
        zero: 0,
        span: None,
        load_span: None,
        zero_span: None,
    };
    for i in 0..shnum {
        let sh = shoff + i * shentsize;
        let kind = u32_at(sh + 4).ok_or("truncated section header")?;
        let flags = u32_at(sh + 8).ok_or("truncated section header")?;
        let addr = u64::from(u32_at(sh + 12).ok_or("truncated section header")?);
        let size = u64::from(u32_at(sh + 20).ok_or("truncated section header")?);
        if flags & SHF_ALLOC == 0 {
            continue;
        }
        // a packaged program's section: its zeros at the end are zeroed
        // RAM (the packager's own rule, `userimg::package_at`)
        let zeros = if packed && kind != SHT_NOBITS {
            let off = u32_at(sh + 16).ok_or("truncated section header")? as usize;
            let bytes = elf
                .get(off..off + size as usize)
                .ok_or("a section outside the file")?;
            let end = bytes
                .iter()
                .rposition(|&b| b != 0)
                .map_or(0, |i| (i + 4) & !3);
            size - (end as u64).min(size)
        } else {
            0
        };
        if size > 0 {
            let grow = |span: &mut Option<(u64, u64)>| {
                let (lo, hi) = span.unwrap_or((addr, addr + size));
                *span = Some((lo.min(addr), hi.max(addr + size)));
            };
            grow(&mut sizes.span);
            grow(if kind == SHT_NOBITS {
                &mut sizes.zero_span
            } else {
                &mut sizes.load_span
            });
        }
        if kind == SHT_NOBITS {
            sizes.zero += size;
        } else {
            sizes.load += size - zeros;
            sizes.zero += zeros;
        }
    }
    Ok(sizes)
}

/// Images allowed to link software floating-point helpers, with the reason
/// (the no-float rule: the PXA270 has no FPU, so a float operation costs
/// tens to over a hundred cycles; hot code uses fixed point, and floats
/// the 3D core consumes are built from integers or folded at compile
/// time).
const FLOAT_ALLOWED: &[(&str, &str)] = &[
    (
        "rp-port-runner",
        "times the compiler's generic float routines against ours with `-rpfloat` (R282): the generic ones are what it measures",
    ),
    (
        "rp-today",
        "the carousel's ring (rp-ring, SPB-3e) is the f32 geometry runs CR1-CR4 timed on the X51v, bit for bit with the 3D core's model: a few hundred float operations a frame while it moves (~0.2 ms), none at rest; its fixed-point form is quality audit C108",
    ),
];

/// Images where only the named functions may use floats: the image, a part of
/// each such function's name, and the reason. A float anywhere else in the
/// image is still refused, which `FLOAT_ALLOWED` can't do. The image must be
/// linked with `--emit-relocs` ([`crate::callers`]).
const FLOAT_CALLERS: &[(&str, &[&str], &str)] = &[(
    "rp-ce",
    &[
        "compiler_builtins",
        "rp_hal_ce6floats",
        "rp_hal_ce7numbers5split",
        "rp_ce_load3sys3crt",
        "rp_ce_load3sys4scan",
        "ldexp",
        "floor",
    ],
    "an old program's own floats: its compiler's helpers and coredll's (sqrtf, fmod, sscanf's %f), asked for by name (ADR-0043); our drawing, 3D and sound for it are fixed point",
)];

/// The functions among `callers` that `image` may not use floats in; `None`
/// when the image has no list of its own.
fn stray_floats(image: &str, callers: &[String]) -> Option<Vec<String>> {
    let (_, may, _) = FLOAT_CALLERS.iter().find(|(i, ..)| *i == image)?;
    let stray = |c: &&String| !may.iter().any(|m| c.contains(m));
    Some(callers.iter().filter(stray).cloned().collect())
}

/// Whether `name` is a software floating-point helper (EABI or
/// compiler-rt names) or float formatting (`core::fmt` printing an `f32`
/// costs ~20 KiB of integer code: `rp-mbx3d` version 21, 2026-10-15).
fn is_float_helper(name: &str) -> bool {
    if name.contains("float_to_decimal") || name.contains("flt2dec") {
        return true;
    }
    if let Some(f) = name.strip_prefix("__aeabi_") {
        // Every EABI float routine starts with f or d (fadd, dmul, f2iz,
        // d2uiz, fcmpeq...) or converts to one (i2f, ul2d...); none of the
        // integer ones (uidiv, ldivmod, memcpy...) does.
        return f.starts_with('f') || f.starts_with('d') || f.ends_with("2f") || f.ends_with("2d");
    }
    name.starts_with("__float")
        || name.starts_with("__fix")
        || ["sf3", "df3", "sf2", "df2"]
            .iter()
            .any(|t| name.starts_with("__") && name.ends_with(t))
}

/// The software floating-point helpers an ELF32 image's symbol table names.
pub fn float_helpers(elf: &[u8]) -> Result<Vec<String>, String> {
    let u16_at = |o: usize| elf.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| {
        elf.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let shoff = u32_at(0x20).ok_or("truncated ELF header")? as usize;
    let shentsize = usize::from(u16_at(0x2E).ok_or("truncated ELF header")?);
    let shnum = usize::from(u16_at(0x30).ok_or("truncated ELF header")?);
    let section = |i: usize| -> Result<(u32, usize, usize, usize), String> {
        let sh = shoff + i * shentsize;
        let field = |o: usize| u32_at(sh + o).ok_or("truncated section header");
        Ok((
            field(4)?,
            field(16)? as usize,
            field(20)? as usize,
            field(24)? as usize,
        ))
    };
    let mut found = Vec::new();
    for i in 0..shnum {
        let (kind, off, size, link) = section(i)?;
        if kind != SHT_SYMTAB {
            continue;
        }
        let (_, str_off, str_size, _) = section(link)?;
        let strtab = elf
            .get(str_off..str_off + str_size)
            .ok_or("string table out of range")?;
        for sym in (off..off + size).step_by(16) {
            let name_at = u32_at(sym).ok_or("symbol out of range")? as usize;
            let name = strtab.get(name_at..).unwrap_or(&[]);
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            let name = String::from_utf8_lossy(&name[..end]);
            if is_float_helper(&name) && !found.iter().any(|n: &String| *n == name) {
                found.push(name.into_owned());
            }
        }
    }
    Ok(found)
}

/// Checks every budget against the built images.
pub fn check(release_dir: &Path, images: &[&str]) -> Result<(), String> {
    check_allotments(BUDGETS, ALLOTMENTS, DEVICE_RAM, APP_RAM_FLOOR)?;
    art_present(
        &crate::workspace_root(),
        std::env::var_os("GITHUB_ACTIONS").is_some(),
    )?;
    // Every image needs a budget: an unbudgeted image would grow unseen.
    if let Some(missing) = images
        .iter()
        .find(|i| BUDGETS.iter().all(|b| b.image != **i))
    {
        return Err(format!(
            "{missing} has no size budget in xtask/src/size.rs (ADR-0005 rule 7)"
        ));
    }
    // Every image is measured before any over its budget fails the check:
    // one change that grows many images shows its whole cost at once.
    let mut over = Vec::new();
    for b in BUDGETS {
        let path = release_dir.join(b.image);
        let elf = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let s = if crate::userimg::IMAGES.contains(&b.image) {
            measure_packed(&elf)?
        } else {
            measure(&elf)?
        };
        if b.image == "rp-today" {
            crate::builds::keep(&crate::workspace_root(), &path);
            if let Err(e) = crate::builds::one_file_system(&path) {
                eprintln!("    {}: {e}", b.image);
                over.push(b.image);
            }
        }
        eprintln!(
            "    {}: {} B loaded (budget {}), {} B zeroed RAM (budget {})",
            b.image, s.load, b.max_load, s.zero, b.max_zero
        );
        // the sound test's own build keeps the records `check_variant`
        // allows it in the emulator (1 KiB); never the OS's own budget
        let record = if b.image == "rp-today" && std::env::var_os("RP_TODAY_SOUND_TEST").is_some() {
            1024
        } else {
            0
        };
        // and its own steps (2026-12-16, Claude's call: 2,365,628 B
        // where the OS itself is 2,359,100, the OS's budget unchanged)
        let steps = if record != 0 { 8 * 1024 } else { 0 };
        // a replay's own build carries the recorded strokes it plays
        // (19,760 B for the motion replay of 2026-12-15) and its checks'
        // timers; the OS without them is held to its own budget, which the
        // strokes had been eating; 34 KiB since 2026-12-16 (33,612 B over the
        // OS's own image, today's strokes and checks)
        let strokes = if b.image == "rp-today" && std::env::var_os("RP_TODAY_REPLAY").is_some() {
            34 * 1024
        } else {
            0
        };
        // (the emulator's own build of the old programs' part: its names and
        // its pictures' unpacking, as its pages are allowed; the X51v's build
        // is held to the owner's 512 KiB as before)
        let model = crate::userimg::for_the_model(b.image) as u64;
        if s.load > b.max_load + strokes + steps + model || s.zero > b.max_zero + record {
            over.push(b.image);
        }
        // An image loaded where the loader puts every image must end, zeroed
        // data and stacks included, before the resident loader's home
        // (2026-10-30: rp-today's .bss and stack once ran over the vector
        // page, then the area's end, and it never took the screen in the
        // emulator; R208, 2026-12-01: the area runs to the loader, 4,064
        // KiB, and every image keeps its zeroed RAM after its loaded bytes).
        if let Some((lo, hi)) = s.span
            && lo == IMAGE_BASE
            && hi > IMAGE_END
        {
            return Err(format!(
                "{}: ends at {hi:#x}, past the image area's end {IMAGE_END:#x} (the resident loader): loaded {} B + zeroed RAM and stacks {} B must fit {} B",
                b.image,
                s.load,
                s.zero,
                IMAGE_END - IMAGE_BASE
            ));
        }
        // A replay's build may reach into Game Mode's megabyte by its strokes
        // (it starts no game, and the OS's own check stops nothing:
        // `take_image_tail` gives a game only whole megabytes past the
        // running image, none here); the OS without them is held to the line
        // exactly (2026-12-17, Claude's call: the motion replay's build
        // 27,600 B past it, the OS 1 KB short of it)
        if let Some(why) = tail_taken(
            b.image,
            s.span.map(|(lo, hi)| (lo, hi.saturating_sub(strokes))),
        ) {
            return Err(why);
        }
        if strokes != 0 && tail_taken(b.image, s.span).is_some() {
            eprintln!(
                "    {}: this replay build reaches into Game Mode's megabyte: no game starts in it (the OS's own build keeps the line)",
                b.image
            );
        }
        let floats = match stray_floats(b.image, &[]) {
            Some(_) => {
                let from = crate::callers::callers(&elf, is_float_helper)?;
                let stray = stray_floats(b.image, &from).unwrap_or_default();
                if !stray.is_empty() {
                    return Err(format!(
                        "{} uses floats outside the functions that may ({}): the PXA270 has no FPU. Use fixed point there, or add the function to FLOAT_CALLERS with a reason",
                        b.image,
                        stray.join(", ")
                    ));
                }
                Vec::new()
            }
            None => float_helpers(&elf)?,
        };
        if !floats.is_empty() && FLOAT_ALLOWED.iter().all(|(i, _)| *i != b.image) {
            return Err(format!(
                "{} links software floating point ({}): the PXA270 has no FPU. Use fixed point, or fold it at compile time, or add the image to FLOAT_ALLOWED with a reason",
                b.image,
                floats.join(", ")
            ));
        }
    }
    if !over.is_empty() {
        return Err(format!(
            "{} exceed{} {} size budget (ADR-0005). Shrink, or justify raising the budget in review",
            over.join(", "),
            if over.len() == 1 { "s" } else { "" },
            if over.len() == 1 { "its" } else { "their" }
        ));
    }
    Ok(())
}

/// Checks one build of `image` (a test image's variant, built in its own
/// folder by the emulator checks) against the image's budget, as `cargo
/// xtask load` would on the device day (quality audit C45: run FF passed
/// the emulator 312 B over and was refused at the Axim). The wallpaper the
/// budgets are measured with (R591): `rp-today` carries it packed, ~97 KB,
/// and builds with a generated sky of a few hundred bytes when it is
/// missing, so a checkout whose art was lost passed this check ~95 KB
/// small on 2026-12-07 (ci on 447948ac, after the art was deleted through
/// a worktree's link at 14:22). GitHub's CI has no art and measures the
/// sky by design (`github`).
pub const MEASURED_ART: &str = "local/wallpapers/sunset/sunset.yuv";

/// An error when this checkout should have the owner's art and hasn't.
pub fn art_present(root: &Path, github: bool) -> Result<(), String> {
    if github || root.join(MEASURED_ART).is_file() {
        return Ok(());
    }
    Err(format!(
        "{MEASURED_ART} is missing: rp-today would be measured with the generated sky, ~95 KB small (R591). Restore local/wallpapers, icons, maps and concept from the owner's copy before the size check"
    ))
}

pub fn check_variant(elf_path: &Path, image: &str) -> Result<(), String> {
    let b = BUDGETS.iter().find(|b| b.image == image).ok_or_else(|| {
        format!("{image} has no size budget in xtask/src/size.rs (ADR-0005 rule 7)")
    })?;
    let elf = std::fs::read(elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let s = measure(&elf)?;
    // a check's own build keeps a record of what it watches (the headset
    // thread's looks, 898 B): 1 KiB, never the OS's own budget
    let record = if elf_path.components().any(|c| c.as_os_str() == "variants") {
        1024
    } else {
        0
    };
    // and its own steps, as `check` allows the sound test's build (8 KiB:
    // the two had drifted apart, and a check's variant 5.5 KB over the OS
    // failed here while `check` passed it, 2026-12-17)
    let steps = if record != 0 { 8 * 1024 } else { 0 };
    // Some builds are nearly programs of their own.
    // The films' builds carry two small ones, and what plays them: the
    // decoder bench its 60 KB of state; `rp-film` the engine and the three
    // decoders with their tables, which its build without films leaves
    // out (341 KB with the films; 2026-12-25).
    let films = elf_path
        .components()
        .find_map(|c| match c.as_os_str().to_str() {
            // 168 from 160 (2026-12-25): the chip's own transform beside the
            // ideal one, 242,896 B measured.
            Some("rp_mved_s10") => Some((64 * 1024, 168 * 1024)),
            Some("rp_film") => Some((record, 376 * 1024)),
            // `rp-usb` answering the PC's file orders (R1151): the SD
            // driver and the card's file systems, FAT and exFAT, with their
            // writers; 98,856 B measured, +~8%, `rp-usb` itself unchanged.
            Some("rp_usb_link") => Some((record, 68 * 1024)),
            // `rp-power`'s watched standby run (R136) and its forced faults:
            // the voltage's way, the panel's order, the alarm shown first,
            // every register raw on both sides; 71,556 B measured, +~3%.
            Some(n) if n.starts_with("rp_power_standby") => Some((record, 16 * 1024)),
            // the drivers' test in the whole OS: what its Wi-Fi sends (4,693 B)
            // and what its rounds found; 3,272 B over the OS measured
            // (2026-12-30, the battery's and the drivers' work joined).
            Some(n) if n.contains("rp_today_drivers") => Some((4 * 1024, steps)),
            // the film test's 2,604 looks at where the processor is (R1253):
            // 20,832 B, in no other build (a long name is cut to "auto_film").
            Some(n) if n.contains("auto_film") => Some((22 * 1024, steps)),
            _ => None,
        });
    let (record, steps) = films.unwrap_or((record, steps));
    if s.load > b.max_load + steps || s.zero > b.max_zero + record {
        return Err(format!(
            "{} ({}) exceeds its size budget (ADR-0005): {} B loaded (budget {} + {steps} for a check's steps), {} B zeroed RAM (budget {} + {record})",
            image,
            elf_path.display(),
            s.load,
            b.max_load,
            s.zero,
            b.max_zero
        ));
    }
    // A check's build may reach into Game Mode's megabyte by its own steps
    // and no further (it never starts a game; the OS image is held to the
    // line exactly, in `check`): 2026-12-17, emu-today-hs-sound's build
    // ended 1,416 B past it, the OS itself 7.7 KB short of it.
    tail_taken(image, s.span.map(|(lo, hi)| (lo, hi.saturating_sub(steps)))).map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_size_check_refuses_a_checkout_without_the_owner_s_art() {
        let base = std::env::temp_dir().join(format!("rp-art-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        assert!(super::art_present(&base, false).is_err());
        // GitHub's CI measures the generated sky by design.
        assert!(super::art_present(&base, true).is_ok());
        let art = base.join(super::MEASURED_ART);
        std::fs::create_dir_all(art.parent().unwrap()).unwrap();
        std::fs::write(&art, b"yuv").unwrap();
        assert!(super::art_present(&base, false).is_ok());
        std::fs::remove_dir_all(&base).unwrap();
    }

    use super::*;

    #[test]
    fn the_os_must_leave_game_mode_its_megabyte() {
        let ends = |hi| Some((IMAGE_BASE, hi));
        assert!(tail_taken("rp-today", ends(IMAGE_TAIL)).is_none());
        assert!(tail_taken("rp-today", ends(IMAGE_TAIL + 1)).is_some());
        // the image that stopped Half-Life (2026-12-16)
        assert!(tail_taken("rp-today", ends(0xA830_7890)).is_some());
        assert!(tail_taken("rp-loader", ends(IMAGE_END)).is_none());
    }

    /// A minimal ELF32 with three sections: alloc PROGBITS, alloc NOBITS,
    /// and non-alloc (debug) PROGBITS.
    fn elf(sections: &[(u32, u32, u32)]) -> Vec<u8> {
        let shoff = 0x40usize;
        let mut d = vec![0u8; shoff + sections.len() * 40];
        d[0..5].copy_from_slice(&[0x7F, b'E', b'L', b'F', 1]);
        d[0x20..0x24].copy_from_slice(&(shoff as u32).to_le_bytes());
        d[0x2E..0x30].copy_from_slice(&40u16.to_le_bytes());
        d[0x30..0x32].copy_from_slice(&(sections.len() as u16).to_le_bytes());
        for (i, &(kind, flags, size)) in sections.iter().enumerate() {
            let sh = shoff + i * 40;
            d[sh + 4..sh + 8].copy_from_slice(&kind.to_le_bytes());
            d[sh + 8..sh + 12].copy_from_slice(&flags.to_le_bytes());
            d[sh + 20..sh + 24].copy_from_slice(&size.to_le_bytes());
        }
        d
    }

    #[test]
    fn counts_only_allocated_sections() {
        let d = elf(&[
            (1, SHF_ALLOC | 0x4, 1000),
            (SHT_NOBITS, SHF_ALLOC | 0x1, 500),
            (1, 0, 99_999),
        ]);
        assert_eq!(
            measure(&d).unwrap(),
            Sizes {
                load: 1000,
                zero: 500,
                span: Some((0, 1000)),
                // Loaded and zeroed apart (the test's sections all sit
                // at 0): what the image-area check reads.
                load_span: Some((0, 1000)),
                zero_span: Some((0, 500)),
            }
        );
    }

    #[test]
    fn a_packaged_programs_zeros_at_a_sections_end_are_zeroed_ram() {
        // one written section of 16 bytes at the file's start: the ELF's
        // own first bytes, `7F 45 4C 46 01` then zeros, so its last word
        // with a byte in it ends at 8
        let d = elf(&[(1, SHF_ALLOC | 0x1, 16)]);
        let s = measure_packed(&d).unwrap();
        assert_eq!((s.load, s.zero), (8, 8));
        // as the bare image's loader takes it: every byte loaded
        let s = measure(&d).unwrap();
        assert_eq!((s.load, s.zero), (16, 0));
        // a section past the file's end is refused, not read
        assert!(measure_packed(&elf(&[(1, SHF_ALLOC, 1 << 20)])).is_err());
    }

    #[test]
    fn rejects_non_elf() {
        assert!(measure(b"MZ\x90\x00").is_err());
        assert!(measure(&[0x7F, b'E', b'L', b'F', 1]).is_err());
    }

    #[test]
    fn the_os_leaves_apps_their_floor() {
        // The real table holds.
        assert_eq!(
            check_allotments(BUDGETS, ALLOTMENTS, DEVICE_RAM, APP_RAM_FLOOR),
            Ok(())
        );
        let b = [Budget {
            image: "k",
            max_load: 600 * 1024,
            max_zero: 500 * 1024,
            device: OnDevice::Returns,
        }];
        let a = |bytes, images: &'static [&'static str]| Allotment {
            part: "p",
            bytes,
            images,
        };
        // An image whose budget outgrows its part.
        assert!(check_allotments(&b, &[a(MIB, &["k"])], 64 * MIB, 52 * MIB).is_err());
        assert!(check_allotments(&b, &[a(2 * MIB, &["k"])], 64 * MIB, 52 * MIB).is_ok());
        // Parts that leave apps less than the floor.
        assert!(check_allotments(&b, &[a(13 * MIB, &["k"])], 64 * MIB, 52 * MIB).is_err());
        // Counted twice, or with no size budget.
        assert!(check_allotments(&b, &[a(2 * MIB, &["k"]), a(MIB, &["k"])], 64 * MIB, 0).is_err());
        assert!(check_allotments(&b, &[a(MIB, &["nope"])], 64 * MIB, 0).is_err());
    }

    #[test]
    fn images_that_never_return_are_known() {
        assert_eq!(on_device("rp-bench"), Some(OnDevice::NeverReturns));
        assert_eq!(on_device("rp-probe"), Some(OnDevice::Returns));
        assert_eq!(on_device("rp-loader"), Some(OnDevice::Loader));
        assert_eq!(on_device("nope"), None);
    }

    /// An ELF32 whose only sections are a symbol table naming `names` and
    /// its string table.
    fn elf_with_symbols(names: &[&str]) -> Vec<u8> {
        let mut strtab = vec![0u8];
        let mut symtab = vec![0u8; 16];
        for n in names {
            let at = strtab.len() as u32;
            strtab.extend_from_slice(n.as_bytes());
            strtab.push(0);
            let mut sym = [0u8; 16];
            sym[..4].copy_from_slice(&at.to_le_bytes());
            symtab.extend_from_slice(&sym);
        }
        let shoff = 0x40usize;
        let sym_off = shoff + 3 * 40;
        let str_off = sym_off + symtab.len();
        let mut d = vec![0u8; str_off];
        d[0..5].copy_from_slice(&[0x7F, b'E', b'L', b'F', 1]);
        d[0x20..0x24].copy_from_slice(&(shoff as u32).to_le_bytes());
        d[0x2E..0x30].copy_from_slice(&40u16.to_le_bytes());
        d[0x30..0x32].copy_from_slice(&3u16.to_le_bytes());
        // Section 1: the symbol table, linked to section 2; 2: strings.
        for (i, (kind, off, size, link)) in [
            (SHT_SYMTAB, sym_off, symtab.len(), 2u32),
            (3, str_off, strtab.len(), 0),
        ]
        .into_iter()
        .enumerate()
        {
            let sh = shoff + (i + 1) * 40;
            d[sh + 4..sh + 8].copy_from_slice(&kind.to_le_bytes());
            d[sh + 16..sh + 20].copy_from_slice(&(off as u32).to_le_bytes());
            d[sh + 20..sh + 24].copy_from_slice(&(size as u32).to_le_bytes());
            d[sh + 24..sh + 28].copy_from_slice(&link.to_le_bytes());
        }
        d[sym_off..str_off].copy_from_slice(&symtab);
        d.extend_from_slice(&strtab);
        d
    }

    #[test]
    fn a_float_outside_the_named_functions_is_refused() {
        let from = |n: &[&str]| n.iter().map(|n| (*n).to_string()).collect::<Vec<_>>();
        let own = from(&["_RNvNtNtCs8_10rp_ce_load3sys4scan4scan", "floorf"]);
        assert_eq!(stray_floats("rp-ce", &own), Some(vec![]));
        let bad = from(&["floorf", "_RNvNtNtCs8_10rp_ce_load3sys4wave3mix"]);
        assert_eq!(stray_floats("rp-ce", &bad), Some(bad[1..].to_vec()));
        assert_eq!(stray_floats("rp-kernel", &bad), None);
    }

    #[test]
    fn float_helpers_are_found_and_integer_ones_are_not() {
        let e = elf_with_symbols(&[
            "__aeabi_memcpy",
            "__aeabi_uidivmod",
            "__aeabi_ldivmod",
            "__aeabi_fmul",
            "__aeabi_ui2f",
            "__aeabi_d2iz",
            "__addsf3",
            "__floatsisf",
            "_RNvNtNtCs1_4core3fmt5float32float_to_decimal_common_shortest",
            "main",
        ]);
        assert_eq!(
            float_helpers(&e).unwrap(),
            [
                "__aeabi_fmul",
                "__aeabi_ui2f",
                "__aeabi_d2iz",
                "__addsf3",
                "__floatsisf",
                "_RNvNtNtCs1_4core3fmt5float32float_to_decimal_common_shortest"
            ]
        );
        assert!(
            float_helpers(&elf_with_symbols(&["__aeabi_memset", "main"]))
                .unwrap()
                .is_empty()
        );
    }
}
