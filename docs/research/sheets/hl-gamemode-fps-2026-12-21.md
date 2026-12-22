# Half-Life's frame rate in Game Mode: baseline, where the time goes, the ranked list (2026-12-21 night)

Claude's overnight work (the owner asleep; no device run, nothing pushed).
Every fps here is from a recorded X51v card log; none from the emulator or
the PC.

## The baseline (recorded X51v runs only)

**Game Mode, the OS kits (the game as the owner plays it now).** The
runner's own 5-second lines (`rp-note: frame rate`) in the card logs:

| run | what | play's 5 s readings (fps) |
|---|---|---|
| today-0188 (kit de482bca) | free play, headset | 21.8-29.0, most 28.1-29.0 |
| today-0199 (kit 7223a5fc) | free play | 19.1-28.0 (one 32.2) |
| today-0201 (kit 89737dc4) | three games, headset and controller | 21.7-27.8, then 22.4-23.4; 21.9-30.7; 18.9-25.7 |

So **about 22-29 fps in play, ~26 typical**. Earlier Game Mode readings:
the owner's c0a0 tape replayed in Game Mode 37.4 fps (os-0021, R734), the
two t0a0 tapes 28.2 and 25.0 (bare 33.0 and 28.1).

**The bare runner (test image, no OS), the last yardsticks:** kit 106
cascade 29.8 calm / 22.9 heavy, fight 21.6 / 23.8 (ROADMAP Half-Life 7c);
run 441a free play 15.1-29.2 a 5 s reading.

Goals: 30 fps minimum, 45+ average, 60 stretch (R324, retropane-hl-45fps).

## Where the time goes (from those logs)

The runner's `rp-gfx` lines, Game Mode (today-0201's play) against the
bare runner (run 441a), per frame:

| | bare (run 441a) | Game Mode (today-0201) |
|---|---|---|
| frame words, strips | 22,700-29,600, 680-830 | 25,800-29,600, 700-840 |
| descriptors a frame | 2,229-2,777 | 2,398-2,804 |
| **the CPU feeding the frame** | **1.0-1.2 ms** | **3.2-3.9 ms** |
| TA done seen after the arm | 9.9-11.3 ms | 15.8-17.8 ms |
| **the TA's done seen late by (mean bound)** | **0.9-1.0 ms** | **8.8-10.2 ms** |
| waiting at the frame call for the last render | 0-1.1 ms | 5.7-10.8 ms |
| a render, start to done | 15-20 ms | 21-27 ms |

Read together:

1. **The GPU path is serial**: each frame's TA waits for the last render
   (kit 113's overlap is off by the owner's ruling on R423). So a frame is
   at least TA + render: ~7-8 ms + ~21 ms here.
2. **Game Mode starts each render late**: the TA finishes ~7-8 ms after the
   arm (the arm-to-seen time less the late bound, in every Game Mode log
   from today-0180 to today-0201), but is noticed 7-10 ms later on
   average, where the bare runner's 1 kHz interrupt notices it within
   1 ms. The render starts only when it is noticed, so that time is added
   to every frame (38 ms frames = 8 + 9 + 21). The cause is not proven:
   the pump thread beats at 1 kHz (`PUMP_HZ`) and the main thread pumps
   at its 34 clock reads a frame, yet for those milliseconds neither
   looked. The candidates: the pump woken late (the CPU in a system call,
   which the kernel never cuts, or in a more urgent shell thread: the
   headset's encoder), the beat left for the main thread's unmask, or the
   frame feed's own kernel calls.
3. **Game Mode's feed costs 2.2-2.7 ms more CPU a frame**: the kernel
   checks and translates every descriptor of the chain
   (`gdma::translate_bulk`). It kept one run of the game's memory, but the
   chain alternates between the table of constants (a strip's header and
   end) and the frame's words on nearly every descriptor, and every
   target is the TA's window: a table walk every other side and a grant
   search every descriptor.
4. **The hot code is off the SRAM in Game Mode**: "runner: sram.bin: a
   range outside the modules' code: no SRAM" in every Game Mode log; the
   user build refuses it (R484). On the bare runner it was worth 25.6 ->
   27.4 calm and 15.5 -> 17.7 heavy (kit 93, +7% / +14%).
5. The bare runner's last whole profile (run 441a, play): `rp_gfx_frame_parts`
   13.3% (the frame call, its wait for the last render included),
   `rp_time_us` 4.1%, the float helpers ~8% (`rp_fadd`, `rp_fmul`,
   `rp_fdot3`, `rp_fcmpeq`, `rp_fdiv`), the model path ~7% (`RP_StudioCmdSend`,
   `CmdLit`, `VertsFixed`), sound 2.5% (`rp_snd_write`). No Game Mode
   profile exists yet, and `-rpsample` in Game Mode stopped the pump
   thread from starting (the bare sampler's tick ran it): fixed tonight,
   so the kit's profile run is the game as played.

## The ranked list

Each with its expected gain on the Game Mode play above (~38 ms a frame,
~26 fps). Rule 0 for each: the textbook or vendor way, ours, why ours wins.

| # | item | expected gain | status |
|---|---|---|---|
| 1 | **Why the render starts late** (R959): the pump thread's beats due, run and left, its late wakes, the longest gap, and the kernel's chain and cache calls' times, every 5 s in the log. Textbook: guess and tune the timer; ours: measure which of the three causes it is first (the owner's rule), at no cost to the game. | none itself; it points the fix at up to ~7-9 ms a frame (38 -> ~30 ms, 26 -> ~33 fps) | built |
| 2 | **The kernel's chain check keeps two runs and the device window** (`translate_bulk`, and `translate` through the same checker). Linux's `dma_map_sg` walks the tables per entry; our first form kept one run; ours keeps the two the chain alternates between (the last used in front) and the TA's window, the misses out of line. Exact: the same chain written, host-tested. A four-run form cost 1,176 B, past Game Mode's line; this one fits by compiling one checker for both chain forms, not two. | ~1-2 ms of the 2.2-2.7 ms Game Mode feed: 38 -> ~36.5 ms (~+4%) | built |
| 3 | **Hot code on the SRAM in Game Mode** (R484): a kernel grant of SRAM pages mapped at the game's own code addresses. Textbook: leave the I-cache to replacement (Xash, GoldSrc) or hand overlays (consoles); ours: the profile's hottest pages on the PXA270's SRAM at the same addresses, as kit 93 proved bare. | +7% calm / +14% heavy (kit 93) | next |
| 4 | **The render started where the TA's done is seen**, once item 1 names the cause: if the CPU is in a long kernel call, the kernel starts the render (its pump at the call's end); if a shell thread, the pump's priority above it while a frame is in flight; if the mask, the beat at the unmask is already there. Rule 0: Dell and Linux poll in the driver; ours puts the look where the CPU is. | up to ~7-9 ms a frame | waits on item 1's run |
| 5 | **The TA's done as an interrupt** (GPIO85): the 2700G's display events reach GPIO85 (2700g.md); whether the core's TA-done bit (0x12C bit 4, enable 0x130) does is unproven. If it does, the render starts in the interrupt, no polling at all. | the rest of item 4's time, and the 1 kHz beat's own cost | a probe first |
| 6 | **The overlap again** (kit 113, R423): TA of frame N+1 while frame N renders, the GPU's two stages in parallel. The owner ruled it off after glitches (R352's write-after-read on textures); a rule-0 answer to the hazard (textures written only between renders, as R340's hold does) would make it safe. | TA's ~7-8 ms off every frame | the owner's ruling (a trade-off) |

What's left beyond tonight: items 3-6, and the CPU side once the GPU path
is no longer the limit (the float helpers, the models' path, sound).

## Found overnight: Game Mode never had its pump thread (R959, 1bd2f2b9)

The emulator's Game Mode run (`cargo xtask emu-game --xash`, c1a0) with
item 1's lines said **"rt: R959 no thread for the pump: its beats run only
at the main thread's unmasks"**. The runner is linked at the large
region's base (0x78000000: its modules reach it with a plain branch,
ADR-0039 rule 2), and `SYS_THREAD` refused any entry at or above the
32 MiB slot. So the runner's pump thread was refused in every Game Mode
run, and the runner fell back silently to beating at each unmask. Every
TA done and every render end was then seen only when the main thread
next unmasked or read the clock: the 7-10 ms late of the X51v's logs.
None of item 4's three candidates (a long call, a more urgent thread,
the mask) was the cause.

The fix: `layout::game_entry` takes the game's slot and its large
region, host-tested, and the runner logs both a refusal and the thread's
start. In the emulator, after the fix: "the pump's thread runs", ~4,900
beats per 5 s, 5 or fewer woken over 2 ms late, the TA's done seen at
most 0.5 ms late (1.3-2.0 before), and 23.1 / 35.4 / 33.3 fps against
22.7 / 34.3 / 32.5. The emulator gains little because its late look was
small. On the X51v up to 7-10 ms a frame should come back: 38 -> ~29-31
ms, 26 -> ~32-34 fps, to be measured. Also seen: ~80% of beats find the
mask held (the main thread inside a system call into the runner) and run
at its unmask, at most 0.3 ms later in the emulator. The X51v run says
whether that holds there.

Item 2 (the chain check's kept runs): the kernel's chain call took
1.0-1.1 ms each in the emulator with it.

Rule 0: a textbook kernel checks a thread's entry against the process's
one code segment, and a silent fallback hid the refusal for weeks. Ours
checks the game's whole own address space (as its memory checks already
did) and says every refusal in the log.

## The morning kit (one change each, unattended, 5% volume)

The card must be staged again: the runner changed. `cargo xtask xash-os`
with `RETROPANE_XASH_EXTRA='+map c1a0 -rpend 150'`, `os-build --stage I:`,
then each image built with `RP_KIT_QUIET=1 RP_TODAY_AUTO_GAME=10
RP_TODAY_AUTO_GAME_END=200` and `cargo xtask load rp-today`.

1. **The pump's thread (1bd2f2b9), the change that matters:** the R959
   lines and the frame rate, against today-0201's ~26 fps and 7-10 ms
   late. Expected: the TA's done seen within ~1 ms, ~32-34 fps.
2. **Before it, if time allows: the same image at 2cfeb05a's kernel**
   (no pump thread, the chain check in), for the like-for-like
   difference on the same map (the R959 line then says "no thread").
3. **The owner's play**, with the controller and the headset off, as
   today-0201, for the number he sees.

The first unattended run tonight (00:14, HEAD 5f57f7cb's tree with the
auto-game switch) was still up in the OS at 01:25 (RP26-0001 listed).
Nothing crashed (the owner, morning): the step missing was
`cargo xtask home` at the run's end, which Claude didn't send, so the
night's further runs waited on a hand at the device. The run script now
sends it itself (R962). Its card log says why the image's own return
didn't come. That image's R959 line said nothing either way: it had no
pump thread.

## Item 5's design: the pump woken by the GPU's line (R960)

- **Dell:** SYSINTR 27 is GPIO85. One kernel thread serves it and
  dispatches status bits 2 (render done) and 4 (TA done) among others,
  with `0x130` = `0x87F5`, so bit 15 is the master enable and bit 4 is
  enabled (2700g.md "Interrupts (Dell's driver)", static (A)). On the
  X51v, render done on GPIO85 is proven (T10). TA done is Dell's code
  only, so it is a claim until a run shows it.
- **Textbook:** an interrupt handler per device that does the work in
  the interrupt (the render started in the ISR). Under Game Mode that
  would mean kernel code touching the game's GPU state: a second owner
  of the chip and a new security edge.
- **Ours:** the kernel claims GPIO85's edges while a game runs and does
  nothing in the interrupt except set one event. The game's pump thread
  sleeps "until 1 ms or the GPU's line" (a flag on `SYS_SLEEP`), so it
  wakes within microseconds of TA done or render done and does the look
  it already does. The chip keeps one owner, the game's runner. A
  missing edge (bit 4 not wired, or an enabled status bit held) costs
  nothing: the 1 ms deadline is today's behavior. The kernel counts
  edges, so the run's log says whether TA done reaches the line.
- **Why ours wins:** after R959 the look comes 0-1 ms late (0.5 ms on
  average); with the line it comes in microseconds, ~0.5 ms a frame.
  Once edges are proven, the deadline can go from 1 ms to 4 ms, cutting
  ~75% of the pump's 1,000 wakes a second (each a switch and a
  syscall), which is CPU the game gets back. The device run's R959 line
  gives the beats' real cost before that step.

## Item 3's design: hot code on the SRAM in Game Mode (R484)

- **Dell and WM:** Windows Mobile maps the SRAM and leaves it unused
  (cpu-full-potential.md C3).
- **Linux:** hands the SRAM out at run time (`sram_alloc`), not for code.
- **Textbook:** leave the I-cache to replacement (GoldSrc, Xash).
- **Bare RetroPane (kit 93):** the linker gathers the profile's hottest
  functions into `.rp_hot` (whole 64 KiB pages), and 64 KiB large pages
  point those addresses at the SRAM: +7% calm, +14% heavy.
- **Why it's refused in Game Mode:** the kernel's first-level table
  sits in the SRAM's first 32 KiB, so the user HAL refuses the whole
  grant.
- **Ours:** the kernel lends the game the SRAM that nothing uses during
  a game: `KERNEL_LOW` 32 KiB, `KERNEL_MID` 48 KiB and `KERNEL_HIGH`
  48 KiB, all marked "not built" in `sram_map.rs`, 128 KiB in all. It
  never lends the tables, the kept log or the shell's staging. None of
  those three pieces is 64 KiB-aligned, so the lending goes 4 KiB page
  by page:
  - The kernel's own `PageTable::split` turns the module's section into
    large, then small, pages in place, never unmapping it.
  - The kernel copies the page to its SRAM page and points the small
    page there, at the same address: no veneers, nothing relinked.
  - The game's space goes at its end, so nothing has to be put back.
- **Which 128 KiB:** 246 KiB is hot, so the PC picks the hottest 128 KiB
  by the profile's own rank (sram-hot.txt is in sample order across
  both modules). That gives each module's prefix of `.rp_hot` in 4 KiB
  pages, written to `sram.bin` for the OS card.
- **Expected:** most of kit 93's gain, since the profile is steep (the
  float and division routines are the first 16 KiB). A run measures it.
- **Cost:** the kernel call's bytes against Game Mode's line: shrink
  elsewhere to fit, never raise the budget.

## 2026-12-22 morning: the 1 fps was the map, not the thread (WRONG: see below)

- **What the X51v showed:** c1a0 (`+map c1a0`, the unattended test's map
  since last night) runs at **1.1 fps in Game Mode with the pump thread
  on (today-0211) and off (today-0212)**: about 850 ms of CPU a frame,
  the GPU side ~11 ms feeding and ~23 ms TA.
- **Every earlier Game Mode run played t0a0** (today-0162 to 0201, ~22-40
  fps, 0201 ~26). c1a0 had never run in Game Mode. In the bare runner it
  ran ~20 fps with 85 model meshes (port-runner-0040, Nov 16).
- **c1a0 against t0a0, a frame:** 81 model meshes against 7, 54 physics
  traces against 7, 942 entity tests against 81, 1,543 model vertices
  against 199. Memory is not it (50 large sections both, no paging, the
  heap reached 29 MiB in 0201 at full speed); the clocks and the command
  line match; the card reads are the same totals.
- **So:** the thread fix's test was on the wrong map. It is tested again
  on t0a0 against 0201's ~26. Why c1a0 is 20x slower in Game Mode than
  in the bare runner is worked from a sampled run (`-rpsample`), not
  guessed.
- **Found on the way (R968; R964 on its branch):** `target/ports-src` is shared by every
  worktree (a junction), so one session's engine edits reach another's
  kit; this worktree now has its own copy.

## 2026-12-22, 09:45: the 1 fps was the sound mixer's rewrites (R967)

- **The map premise above is wrong.** today-0213 played t0a0 on the same
  build and ran at the same 1.1 fps, constant from the first frame, thread
  on or off. A fixed ~850 ms a frame on any map: a fault, not a workload.
- **The X51v's own counters named it.** Today-0211 to 0213: the mixer
  mixed 113,121,120 frames, 106,038,656 of them re-mixed by 10,314
  rewrites (~10,300 frames each, the whole ring). In today-0201 at ~26 fps
  it was 1,771,520 frames and 47 rewrites. s_rp asked the OS ~90 times a
  frame against ~5.
- **The loop:**
  - At the test's 5% (`-rpgamevol 22`, R912), s_rp copied the game's sound
    in 512-frame pieces (11.6 ms), one write each.
  - A piece shorter than the mixer's 35 ms short lead leaves the stream
    dry at once.
  - A dry stream has no data end (`Slot::data_end`), so the next wake
    mixed the whole ring (~10,800 frames) of silence ahead for it.
  - The next piece re-mixed all of it.
  - Each piece then cost about as long as it plays, so the game never got
    back ahead: ~86 pieces a frame times a whole ring is ~1 s a frame.
  - It sustains itself. My runs fell in at the `+map` start: Game Mode had
    never been started with `+map` before (every earlier `+map` run was on
    the bare runner). The owner's runs stayed out of it (8-9 dry stretches
    a session), but any long hitch could drop a game into it.
- **Not the cause** (each checked against today-0201's log):
  - the kernel's chain check (2cfeb05a)
  - the R953 counters (5f57f7cb: compares a beat; run 0212 had no thread)
  - the speaker against the headset (0201's speaker sessions ran ~25)
  - SRAM (the same "no SRAM" line in 0201)
  - the CF card (the same in 0201)
- **Fixed (R967, one commit), two halves:**
  - **services/audio mixer:** a game's own-pace stream that ran dry within
    the last second is waited for at the short lead. Its return re-mixes
    ~1,250 frames, not ~10,500. Programs fed by the wakes (music decoders)
    keep the long lead: their refill comes on a later wake.
  - **s_rp.c:** the test level goes on in place, once per sample, so a
    frame goes in one write (two at the ring's wrap).
  - Guard: `a_game_a_second_behind_its_sound_costs_the_mixer_little` takes
    the device's case on the host: 21.6x the frames written before the
    fix, 3.5x after.
- **Next:** the X51v run on t0a0 with this fix (thread off) against 0201's
  ~26, then the thread fix and R484 measured against it.

## 2026-12-22, 10:30: the rest of the gap was the core at 208 MHz (R969)

- **What today-0214 showed** (the R967 fix, t0a0): 15.7 fps steady, the
  spiral gone (35 rewrites). But every piece of work took ~2-3x the wall
  time:
  - The mixer's own math: 1,190 "cycles" a frame against 611. Game Mode's
    `rt::cycles` is the OS timer x 192, so these are wall time.
  - The CPU feeding the TA: 8.3 ms against 3.8.
  - The TA: 27 ms against 17.
- **The shell's start-up, before any game, is 2.9x slower too:**

  | Start-up step | today-0201 | today-0214 |
  |---|---|---|
  | Wallpaper convert | 139 ms | 411 ms |
  | Frost blur | 4.4 ms | 12.7 ms |

  2.9x is 624 against 208 MHz.
- **Bisected by the logs:** every run up to today-0210 (08:03) converts in
  ~139 ms, and every run from today-0211 (08:15) on in ~411 ms, whatever
  the build. today-0210 is last night's unattended OS: "standby: up at
  300016 ms" (turbo off, R136), then "RPCMD HOME, back to the loader".
  The way home put back only the 2700G's clock. Nothing in an image sets
  the core's clock, so the loader and every image after it ran at 208 MHz.
- **The 512-sample profile didn't help:** Game Mode's sampler keeps the
  first 512 samples of each step, so "the play" was the map's first
  half-second (texture loads). Worth fixing so a profile covers the
  steady play (on the reminders).
- **Fixed (R969):** rp-today turns turbo on at start, and on the way home,
  when it finds the standby screen's point (run 208, turbo off, no PLL
  relock), and logs the core's clock both times.
- **Next:** the X51v run on R967 + R969 against ~26.
