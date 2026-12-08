# The optimizations' backlog (payoff order)

The owner's restructure (2026-10-22, [gate-classification.md](gate-classification.md)):
the gate keeps only the architectural lines; every optimization (`opt` in
the two ledgers, [2700g-full-potential.md](2700g-full-potential.md) and
[cpu-full-potential.md](cpu-full-potential.md)) is here, ordered by payoff
against the device time it costs, and worked continuously from the top.
Each lands with its benchmark in the ratchet (`cargo xtask perf`,
[perf-floors.md](../perf-floors.md)). A line is **declined** when its
expected payoff is smaller than the device time it costs, with that reason
in its ledger row. An architectural line's leftovers once ticked appear as
`<line> (rest)`. `cargo xtask gate` checks this table holds every unticked
optimization exactly once.

Payoffs are estimates from the measurements so far (named), not results;
each is replaced by the measured number when the line lands. Device cost
counts runs on the X51v (U = unattended, W = the owner watching).

| Rank | Line | What's left | Payoff (estimate) | Device cost | Next step |
|---|---|---|---|---|---|
| 1 | CPU C6 | **Mixer done on the X51v 2026-10-22: -8 to -12% on every filtered rate (48 kHz 819 to 721 cycles a frame).** Left: the other hot paths | The filter's dot product 1.46x (probe `dot48`, 16.5 against 11.3 us a block): the mixer at 48 kHz below its 669 cycles a frame (4.7% of the CPU), roughly a fifth off; also 22.05/11.025 kHz | 1 U run a path | Colour conversion (the wallpaper's YUV to RGB), T5's converters, the virtual bass filter, each with its probe row |
| 3 | CPU C8 | **Counters proven on the X51v 2026-10-22** (the known answers exact; copies 81% stalled on write buffers). Left: counts around the other benches, and counts into the ratchet (steadier than times) | Every later line measured by its cause | 1 U probe run | `pmu` around lz4, the chase and the gfx rows; `cargo xtask perf` learns `count` rows |
| 5 | CPU T2 (rest) | The SRAM staging wired into the OS's upload path. **2026-12-02:** the staging built (`rp_vram_map::Staged`, host-tested) and in rp-gpubench run E as E1f/E1g, emu passing; the X51v run picks the way each path uploads (R465). **The X51v 2026-12-02 (run E):** a plain 1 MiB copy staged 29.6 ms (35 MB/s) against one DMA from SDRAM 34.1 and the CPU 40.5; the reorder through `Staged` 34.0 against the hand-built 32.1: left, wire it in (R465) **Wired 2026-12-02:** `rp_vram_map::StagingMem` is `rp-today`'s 2D renderer memory (pictures staged, DMA channel `UPLOAD`); Half-Life's square uploads and the 3D service's 8 x 8 texture left on the CPU (too short to pay). Waits for the X51v's Today run (R465). | Uploads 34.8 to 32.2 ms a MiB (the bus's 32 MB/s) with the CPU free 7.4 ms of it (run E1e) | 1 U run (gpubench E) | The staging buffers' addresses in `docs/hw/memory-map.md`; the upload path borrows them |
| 6 | CPU C3 (rest) | The shared SRAM layout built (table, staging, kept log, stacks and run queues). **2026-12-02: the table built** (`rp_hal_pxa27x::sram_map`, 407a6c2f: one owner a range, checked by the build; `diag::take_sram_range`); left: the kernel's stacks and run queues moved into their ranges when the kernel's process model places them | Holds the measured wins (TLB spills 5.2x cheaper with the table there) as more moves in | Emulator first, 1 U run | The layout in `memory-map.md`, one owner per range, a check that nothing overlaps |
| 7 | 2700G P13 | Lines and the brush palette on the 2D engine | Interface lines and patterns drawn with no CPU (GDI's `LineTo`, borders) | 1 U run (`rp-mbx-blend` B12, shared with 8-10) | B12: lines, brush palette, 2/4 bpp sources, Dell's remaining command words |
| 8 | 2700G P7 | 2 and 4 bpp sources through the palette, the brush palette | Smaller pictures for icons and glyphs (4 bpp half of 8) | in B12 | as rank 7 |
| 9 | 2700G V3 | 2 and 4 bpp sources (Dell's format table) | as rank 8 (the same run checks the claim) | in B12 | as rank 7 |
| 10 | 2700G V15 | Dell's 2D command words not yet proven | Each proven word usable; none expected to be fast in itself | in B12 | as rank 7 |
| 11 | 2700G P6 | The scaler (proven, 18.7 ms a full-screen 2x) used where the compositor zooms or makes thumbnails | Zoom and thumbnails at the engine's speed, not the CPU's | 0 (proven); waits for the compositor's code | Wire it when the compositor needs zoom |
| 12 | CPU V1 | The I-cache's and mini data cache's real sizes | Sizes for C5's tuning; on its own none | in a probe run (ranks 2-3) | A walk over 16-64 KiB of code and of mini-cached data |
| 13 | CPU C5 | The mini data cache for streaming data, line locking for hot loops | A few percent where streaming data evicts hot data (uploads, audio rings); unmeasured | 1-2 U probe runs | Mark a streaming buffer mini-cached, time a mixed workload |
| 14 | CPU V8 | DMA priorities under contention (SD or CF with audio) | Audio kept steady under heavy card traffic; nothing seen to slip yet | 1 U run | Audio ring and an SD soak together, by priority |
| 15 | 2700G P12 | DMA burst and width settings into 2700G memory | Small: the bus paces the 2700G at 30-33 MB/s whatever the DMA does | 1 U run | The burst sweep (as V8's) into local memory |
| 16 | CPU T5 | The 16-bit reorder timed | None expected: uploads are bus-limited, and the 32-bit reorder already outruns the bus (E1a, E1e) | 1 U run | Time it in gpubench E; likely declined then |
| 17 | 2700G V17 | Status bit 10's meaning | None known (2D waits stay polled; bit 3 seen) | 1 U run | Watch bit 10 across a TA job and a scan-out change **2026-12-07: a payoff found in Dell's code: bit 10 is the 2D engine's job-end mark (the word `0xF0000000`), so a 2D wait can sleep on the interrupt instead of polling a fence through the bus; B13a built (R600), the gain to be measured after it.** |
| 18 | 2700G V16 | The plane formats left: indexed, inverse alpha, packed YUV | Indexed plane: a smaller screen buffer; packed YUV only with video (phase 7) | 1 W run (a picture to look at) | `rp-blend` with each format **2026-12-07: `rp-blend` planes built (R602).** |
| 19 | 2700G V7 | Colour keys at scan-out | Cut-outs with no drawing; the compositor doesn't need them | 1 W run | With P10's run (phase 9) **2026-12-07: `rp-blend` planes steps 3-8 built (R602).** |
| 20 | 2700G P5 | The second texture unit: a mask times a picture in one pass | Effects in one pass instead of two; needs the TA path, which hangs (C53) and whose use is P4's (architectural) answer | Several runs, each hang needs a restart | After P4 and C53 **2026-12-07: `rp-glesfeat` U built (R599): ADD and DECAL in one pass, cut-outs with right depth (bit 14), depth kept between renders.** |
| 21 | 2700G V9 | The second unit's words, fog bit 24, TSP bit 14 | as rank 20 | as rank 20 | as rank 20 **2026-12-07: as rank 20 (R599).** |

Declined: CPU C9 (the owner, 2026-10-22: opt-level 3 measured not worth 14 KB for at most 2%). Ticked: CPU C11 (2026-10-22: the polling audit measured, CF no gain). Declined from the backlog: CPU C12 (the owner, 2026-10-22: battery only, no battery reading exists, as P16).
