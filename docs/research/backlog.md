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
| 7 | 2700G P13 | **Answered** (B12, mbx-blend-0050, -0051): pattern brushes and 4/2/1 bpp brushes work; the chip has no line command. Left: a use in the OS | Interface patterns drawn with no CPU; lines stay one-pixel fills | 0 (answered on the X51v) | Used when a page draws a repeating pattern; else declined |
| 8 | 2700G P7 | **Answered** (B12): 2 and 4 bpp sources exact. Left: a use | Smaller pictures for icons and glyphs (4 bpp half of 8), at 12x a 16-bit copy's time | 0 (answered on the X51v) | A picture drawn rarely and kept long: none in the OS yet |
| 9 | 2700G V3 | **Answered** (B12): Dell's format table right. Left: a use, as rank 8 | as rank 8 | 0 (answered on the X51v) | as rank 8 |
| 10 | 2700G V15 | **Answered** (B12, mbx-blend-0052): nothing of the 2D command set left unasked. Left: a use | Each word usable; none fast in itself | 0 (answered on the X51v) | As its words find a use |
| 11 | 2700G P6 | The scaler (proven, 18.7 ms a full-screen 2x) used where the compositor zooms or makes thumbnails | Zoom and thumbnails at the engine's speed, not the CPU's | 0 (proven); waits for the compositor's code | Wire it when the compositor needs zoom |
| 12 | CPU V1 | The I-cache's and mini data cache's real sizes | Sizes for C5's tuning; on its own none | in a probe run (ranks 2-3) | A walk over 16-64 KiB of code and of mini-cached data |
| 13 | CPU C5 | The mini data cache for streaming data, line locking for hot loops | A few percent where streaming data evicts hot data (uploads, audio rings); unmeasured | 1-2 U probe runs | Mark a streaming buffer mini-cached, time a mixed workload |
| 14 | CPU V8 | DMA priorities under contention (SD or CF with audio) | Audio kept steady under heavy card traffic; nothing seen to slip yet | 1 U run | Audio ring and an SD soak together, by priority |
| 16 | CPU T5 | The 16-bit reorder timed | None expected: uploads are bus-limited, and the 32-bit reorder already outruns the bus (E1a, E1e) | 1 U run | Time it in gpubench E; likely declined then |
| 17 | 2700G V17 | Bit 10, the 2D engine's job-end mark, reaches GPIO85 and wakes a sleeping CPU (night-2700g-line: 400 of 400 jobs, never before the fence, the CPU awake 4-8 us where a poll holds it 6-31 ms). Built into the graphics service and the shell's loop 2026-12-25. Left: what the OS's own frames gain | A 2D wait asleep instead of a loop pass every 200 us | 1 rp-today run | The log's "gpu line (V17)" line: wakes about one a 2D frame, looks far below one per 200 us |
| 18 | 2700G V16 | **Answered** (blend-0008 to -0010, -0014): the indexed plane, codes C-F and every blend code. Left: a use | Indexed plane: a smaller screen buffer; packed YUV with video | 0 (answered on the X51v) | With a page or a decoder that wants one |
| 19 | 2700G V7 | **Answered** (blend-0014, -0015): the video and cursor planes key, the graphics plane's own pixels never do. Left: a use | Cut-outs with no drawing; the compositor doesn't need them | 0 (answered on the X51v) | R610's video-window forms |
| 20 | 2700G P5 | **Answered** (glesfeat-0028, -0040, -0041): both units, all five modes, fog. In use in Half-Life's lightmaps. Left: the other modes used | Effects in one pass instead of two | 0 (answered on the X51v) | Ports whose scenes need them |
| 21 | 2700G V9 | as rank 20 (the same runs) | as rank 20 | 0 (answered on the X51v) | as rank 20 |

Declined: CPU C9 (the owner, 2026-10-22: opt-level 3 measured not worth 14 KB for at most 2%). Ticked: CPU C11 (2026-10-22: the polling audit measured, CF no gain); 2700G P12 (2026-12-25, on run BX: the shipped DMA setting is the best of six). Declined from the backlog: CPU C12 (the owner, 2026-10-22: battery only, no battery reading exists, as P16).
