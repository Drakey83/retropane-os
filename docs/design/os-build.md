# The OS build: everything as one RetroPane

Part of the design area: [README.md](README.md). **Planned 2026-12-04**
(the owner: "I want to work more at bringing everything we have worked on
as a cohesive OS that actually works as a whole, not just the individual
parts of it ... build out an OS build that packages everything we have so
far together").

## The happy path (the owner's words, the build's exit)

1. Launch the OS onto the X51v **from the SD card** (no PC needed).
2. Switch between the **Classic and Modern** looks.
3. Open **all six apps**: Weather, Calendar, Contacts, Tasks, Notes,
   Calculator.
4. **Change the wallpaper** (the owner, 2026-12-04: "bare minimal
   functionality"): pick one of the ten approved wallpapers, or a picture
   of your own from the card.
5. Tap the **Half-Life icon** in the OS: Game Mode starts and the game
   launches cleanly.
6. Close the game: the OS comes back **working, where it was**.

## Where each piece stands (2026-12-04, read from the code and the docs)

| Piece | Today | Gap to the happy path |
|---|---|---|
| Boot | Windows Mobile starts HaRET by hand, HaRET starts the loader (`retropane.bin` on the card); the loader **waits for the PC** to send an image over USB | the loader can't start the OS from the card by itself |
| The shell (`rp-today`) | the Today screen, Start menu, Weather, settings, keyboard: a **bare test image** the PC sends | not a build of its own; not under the kernel (K2, [game-mode-build.md](game-mode-build.md)) |
| Apps | Calendar, Contacts, Tasks, Notes, Calculator: PE programs (`xtask/src/userimg.rs`) the shell loads into its app slot from the card; Weather inside the shell | already one system; they travel in the kit, not in an OS build |
| Classic / Modern | Modern built; **Classic built 2026-12-04** (`apps/classic`, the owner's votes C1-C10 "Take all"), the switch in Settings, the settings and the arrangement kept on the card (O3, below) | proven in the emulator, then on the X51v (O7) |
| Half-Life | Xash3D's runner as a **bare image** (`cargo xtask xash-kit`), its files from `rp-xash/` and `Ports/valve` on the card | not started from the OS *(2026-12-04: the runner's user build is Game Mode's game on the OS card, O4c-8)* |
| Game Mode | G1-G5 on the X51v or the emulator, G6 protocol and G8 tier logic, G7a kernel side (the game as a checked user process: cache, DMA, iWMMXt, I-cache, clocks, profiler) | G7b-G7d (the runner as that process), the real hosts (K2), the return (G9) |

## Rule 0: what others do, ours, and why it wins

- **Windows Mobile** shipped the OS as one ROM image built by Platform
  Builder, games as ordinary programs that took the screen through GAPI
  and gave it back if they behaved; a game that died left the 2700G half
  set. **Consoles** (PS3/PS4, Switch) suspend the system UI to a small
  resident and give the game the machine, with the system's state kept
  in RAM. **Linux handhelds** (Batocera, the Anbernic stocks) boot one
  image from the card and launch an emulator as a separate process,
  relaunching the frontend afterwards from scratch.
- **The textbook first draft** would be to chain images: the shell saves
  a file, the loader starts the game's bare image, the game's end
  restarts the shell, which reads its file back. That is the Linux
  handheld's relaunch, a cold start each way and a separate game image,
  which the owner ruled out on 2026-11-15 (ports run in Game Mode, the
  session returned, never a separate game image).
- **Ours:** one OS build on the card: the kernel, the shell and the
  game all as processes under `rp-kernel` (**revised at O4**, below: the
  shell inside the kernel's image as CE 6.0 put GWES, the game alone a
  user process). The trick that makes it
  buildable now rather than after all of K2: **the shell becomes a
  process the same way the game does.** G7 already plans every
  privileged thing the runner does as a kernel grant (device windows
  mapped in and taken back, DMA chains checked, cache calls, clocks by
  profile). The shell's drivers are the same `rp-hal-pxa27x` code, so
  **one user build of the HAL (G7b) serves both**, and Game Mode is then:
  revoke the shell's grants, freeze it (G1, G2: compressed, ~3.7 MiB
  measured), grant the devices to the game, run it; on its way out
  (any way out: G6's one exit), take the grants back, thaw the shell,
  give them back, and the shell re-sends its 2700G state (pictures,
  atlases: the game owned that memory) and draws the screen it left.
- **Why it wins:** a return in the time a thaw takes, not a cold boot
  (the console's resident without its RAM cost, since the frozen shell is
  compressed); a crash can't leave the chip half set (every grant taken
  back, which WM never had); one kernel path for the shell and the game,
  so every later port and every later OS service uses what this build
  proves. The cost is that the shell must run as a user process before
  the happy path works at all; the build order below keeps a working OS
  at every step so nothing waits on the last one to be seen.

## The build order (each step ends with something the owner can run)

- **O1. The OS build, packaged.** `cargo xtask os-build` lays out
  `target/os/` as the card wants it: `RetroPane/` with the loader, the
  OS image, the app programs, the icon pack, the wallpaper, and
  `rp-xash/` with the runner and its modules; a manifest with every
  file's SHA-256 and size. `--stage` copies it to the card and checks
  each file by `cargo xtask hash` (the card-copy rule, 2026-11-25).
  First content: today's `rp-today` as the OS image.
  *`--stage <drive>` built 2026-12-04 (Claude's call, the owner's
  delegation 2026-11-30): it was never built (the plan said it; the
  command had only `--check`).* The card in the PC's reader: every file
  of the manifest copied, the drive's cache written out
  (`Write-VolumeCache`, the 2026-11-25 lesson: a card pulled with the
  copy cached lost it), then `--check`. Where `cargo xtask hash` would
  read each file back through the X51v, the device checks for itself
  what it runs: the loader the OS image against the manifest (O2), the
  runner each module's XXH32 (ADR-0039), the shell each program's PE
  layout; so a stale or damaged copy is refused on the device, said on
  its screen, never run.
  *The boot files too (2026-12-04):* the first stage said "the card
  matches" over a loader older than O2, which would have waited for the
  PC instead of counting down to the OS. `--stage` and `--check` now
  build the SD kit fresh and compare the card's boot files (HaRET, its
  script, the loader, the drive's icons) with it, failing with the way
  to fix it: they are read only and system on the card, so
  `cargo xtask install` writes them through the X51v's loader.
- *O1 built 2026-12-04 (`xtask/src/osbuild.rs`): `target/os/card/`, 43
  files; the manifest's lines are checked as the loader will read them
  (a hash of 64 lowercase hex digits, a size, a path with no `..`, no
  backslash and no leading `/`).* **Found on the way:** the shell's clock
  starts only from the PC's time (`RPTIM`, sent by every load); started
  from the card it would show the time of the last load. O2 reads the
  PXA270's real-time clock, which Windows Mobile keeps running, so the
  OS knows the time with no PC (what it counts, UTC or local, is
  checked on the X51v against the PC's time in the kit's first step:
  the verify-yourself rule).
- **O2. The loader starts the OS from the card.** When the card holds
  `RetroPane/os/os.bin` and its manifest, the loader shows a 3-second
  countdown ("Starting RetroPane, press Record for the loader") and
  starts it, checked against the manifest's hash first (a bad copy
  never runs: it says so on screen and stays in the loader). The PC
  path stays as it is. Emulator check: `emu-os` boots the card's OS
  with no PC.
- **O3. The Classic desktop and the switch** (R180), built once the owner
  has voted C1-C10; emulator checks and `ui-preview` shots of both looks.
  **How O3 is built (C1 = F-D, each desktop its own program; the owner,
  2026-12-04: "build out all of the foundation ... it needs to be able to
  be built upon"; placeholders only for what isn't started):**
  - **O3-1, the `Desktop` in the shell:** `desktop: Modern | Classic` in
    the settings record; the shell's home, Start, bars, task switcher and
    motion policy reached through one `Desktop` it holds, Modern's being
    today's code moved behind it unchanged (its tests prove nothing moved);
    `Ctx` gets no field for it (apps can't tell, by the compiler).
  - **O3-2, desktop programs:** the program API (`rp_app`) grows a desktop
    role: drawn over the wallpaper with no app window, its own bars' art
    (F-D's skin as data: bar pictures, the Start mark, icon sizes), and
    `Reply::Open(program)` to start an app. Classic is `apps/classic`
    (`rp-app-classic`), loaded into the program slot like the five apps,
    so rp-today (3.6 KB under its 991,232 B budget today) carries none of
    it.
  - **O3-3, Classic's parts as voted:** W1 the still weather widget (a tap
    opens Weather); D1 48 px icons, four columns, label pills, badges; D2
    one tap opens, hold for the icon menu; D3 hold and drag, align to grid,
    a drop makes room; D4 the desktop's menu (Arrange by, Auto arrange,
    Align to grid, Icon size, Weather widget, Change wallpaper...,
    Properties); S1 Start (the find line, six recent, the list); B4 bars
    (blue glass light, black glass dark); C10 Running Programs as a glass
    list and the shade by a tap on the status bar; C6 calm motion. The
    D-pad and the stylus reach every one of them (the owner's rule,
    2026-12-03). **Placeholders, said so on screen:** New shortcut... and
    New folder (no file manager yet), Inbox's badge (no mail yet).
  - **O3-4, the switch:** Settings > Themes & desktop: Modern / Classic,
    at once with a cross-fade from the last desktop's snapshot (C2, P4);
    the choice kept on the card with the settings.
  - **O3-5, Settings as its own program** (`apps/settings`, today the
    Start menu's "Not yet: Settings"): its list of pages, **Themes &
    desktop** built as the voted S0 (Modern / Classic, what Classic
    changes, motion Full / Calm / None) and **Wallpaper** as board P (O3b);
    the other pages listed and marked "Not yet" until their work starts
    (the owner: placeholders are fine there). A program asks the shell
    for a system change (desktop, motion, wallpaper) through one checked
    request in the program API, never by touching the shell's state.
  - **Start from what exists:** the R180 mock-ups were drawn by the
    X51v's own renderer code (`xtask/src/classic_mockups.rs`), so Classic's
    program and S0 start from that drawing code, made interactive.
  - **Proof:** host tests walk every Classic screen by D-pad and stylus;
    `ui-preview` shots of both desktops in both looks; `emu-today` switches
    both ways.
- **O3 as built (2026-12-04), and Claude's calls in it (the owner's
  delegation 2026-11-30):**
  - **The record on the card:** `RPSYS/SYSTEM.RPS`, two sectors written
    in turn (sequence number, the 8-byte `System`, the desktop's own
    arrangement up to 256 bytes, CRC-32): a pulled card keeps the last
    whole one. Windows Mobile wrote the registry hive to flash whole;
    ours writes one sector in place.
  - **Classic is `apps/classic`** (57 KB of code, loaded into a second
    256 KiB slot that stays while it is home, so an app opens over it
    without reloading it). Its icons are card files cut on the PC, one a
    size (`DKI48`, `DKI32`, `DKI24`, and `DKIWX` for the widget), the
    store's own ARGB words so the program needs no buffer, and only the
    icons shown become pictures (13 at 48 px is 120 KB; an atlas a size
    was the first draft and passed the 2700G's 384 KiB picture cache).
    The picture store went to 200 slots for them.
  - **The D-pad on Classic:** the arrows walk the widget and the icons on
    the desktop's own layout (a row scrolled out of the window is reached
    the same, and the list scrolls to it); Edit Today opens the focused
    icon's menu, or the desktop's with none focused, so both menus are
    reached by the keys; Move carries an icon with the arrows.
  - **Defaults:** Auto arrange off, Align to grid always on (free
    placement is not built: its row says "Not yet"); "Arrange icons by"
    sorts once, Auto arrange keeps it sorted, a move by hand ends it (as
    XP). The desktop's Properties shows the count and "Restore default
    icons" (the way back for a removed icon until New shortcut is built).
  - **Calm motion:** the Start menu opens from the Start corner in 150 ms
    (a clipped reveal: the renderer's positions can't go left of the
    screen) and nothing moves at rest; motion None shows it at once.
  - **Glass darkness:** eleven levels (0-100 in tens) made once at start
    (205 KB of the RAM pool; level 50 is the approved art itself), so a
    change is one pointer and the slider snaps to the levels the screen
    can show. Aero and Android recompute translucency per frame.
  - **The user's own wallpaper:** a 1.2 MB accumulator in the RAM pool
    (zeros until used), the JPEG decoded once at the screen's size.
  - **Placeholders, said so on screen:** New shortcut, New folder,
    Rename, Change icon, an icon's Properties, Inbox, Browser, Media,
    Files, My Device, Help. Running Programs (C10's list) waits with
    Modern's task switcher (R479).
- **O3b. Change the wallpaper** (ui.md, decided 2026-10-13: the ten
  approved wallpapers ship as a pack on the card, the base carries one;
  a picked one is converted once and kept, so the screen never depends
  on the card; Change wallpaper in Settings and in the desktop's menu).
  Today the wallpaper is compiled into `rp-today` (`RP_TODAY_WALLPAPER`).
  **The look is the one the owner already chose:** board P of the
  2026-10-12 concept canvas ("VClouds glass: pick a wallpaper", one of
  boards N-R: "I LOVE it"): the title bar, one glass panel headed
  "Wallpaper" with "Glass panels sit on top" at its right, a grid of
  three columns of 132 px tiles (the picture over its name, the one in
  use ringed in white), the last tile "Your own picture, from SD or CF"
  with a folder icon, then "Glass darkness" (a slider) and "Dim wallpaper
  at night" (a switch), and Done / Cancel as the softkeys. The ten and
  the own-picture tile make four rows, taller than the panel, so the
  grid scrolls 1:1 on the shared list and the D-pad walks it tile by
  tile (the owner's rule, 2026-12-03). Built: the pack in the OS build (each wallpaper packed as the image's
  planes already are, `rp_inflate::plane`), the shell's picker (a grid of
  thumbnails, the D-pad and the stylus, the shared scroll list), the
  owner's own JPEGs from the card (`rp_pim::jpeg`, scaled and cropped to
  3:4 once), and the choice kept in the shell's settings. **Rule 0:**
  Windows Mobile's picker decoded the JPEG on every Today redraw and
  stretched it; Android re-decodes from the gallery at each boot. Ours
  converts once to the exact planes the 2700G scans (no decode, no scale
  at any later draw) and keeps that copy, so a change costs one
  conversion and a start costs nothing more than today's built-in one.
- **O4-O6 revised (2026-12-04, Claude's call under the owner's delegation
  of 2026-11-30; the game's side unchanged).** Reading the shell's code
  for O5 showed what "the shell as a user process" costs: the shell owns
  the FIQ (sound), a dozen interrupt lines, WFI sleep, the app slot it
  calls programs in, and DMA on five channels; each would need a grant, a
  system call or a kernel host before the happy path could run at all,
  and none of it is what Game Mode protects against (the shell is the
  OS's own checked code, ADR-0017's hashes; the game is the outside
  code). **Rule 0 at this point:** Windows CE 5 (WM5/6) ran GWES and the
  device manager as user processes and paid a process switch on every
  draw and driver call; **CE 6.0 moved GWES, the device manager and the
  file system into the kernel** (`gwes.dll`, `device.dll`, `filesys.dll`
  as kernel-mode servers) for exactly that cost, keeping user mode for
  applications; consoles do the same (the system UI is privileged, the
  game is the sandboxed process). **Ours:** the shell is linked into the
  kernel's image and runs as the kernel's first thread, privileged, on the
  kernel's map (RAM at its own address, the devices at `devmap`'s kernel
  windows: the HAL already reaches every register through `va`); the
  game alone is a user process, with every protection G7 designed (its
  devices as grants taken back on every way out, its DMA checked
  descriptor by descriptor, its cache, clock and I-cache calls checked).
  Game Mode is then **one call** from the shell: `run_game` suspends the
  shell's devices, freezes the shell's memory (compressed into the
  kernel's store, its frames given to the game), runs the game under the
  scheduler with the shell's thread blocked in the call, and on the game's
  way out (its exit, a fault, the 5 s watchdog, Power held 3 s) takes
  every grant back, thaws the memory into the same frames and returns;
  the shell re-arms its devices, re-sends its 2700G pictures and draws
  the screen it left. **Why it wins:** the return is a function return,
  so the session is the shell's own stack and state, exact by
  construction (no record to serialise, nothing to rebuild but the
  2700G's copies); the shell keeps its measured speed (no system call per
  cache line or DMA chain, which the 2700G path makes hundreds of times a
  frame); the kernel is resident from the first instruction, so every
  later step (each app its own process, ADR-0009 and ADR-0016's driver
  hosts taking drivers out of the shell one by one) builds on this image
  rather than replacing it. The cost: a fault in the shell is a fault in
  the kernel (as on CE 6); the shell's hashes are checked before it runs
  (O2) and its code is the OS's own.
- **O4a. The kernel under the shell (`kernel/os`, `rp-kernel-os`):** the
  test kernel's run-time pieces as a library: the frames over every MiB
  of RAM the image and the loader's records don't hold (the loader is left
  behind on a card start, so about 58 MiB), the kernel's page tables with
  RAM at its own address and the device windows, the abort path, and the
  scheduler (started only for Game Mode). `rp-today` calls it first
  thing; its RAM pool is a run of frames the kernel hands it. Every
  existing emulator check of the shell then runs under the kernel.
- **O4b. Game Mode in the OS:** `run_game` as above with `rp-game-probe`
  as the game (G7a's checks, now started from the shell), the shell's
  suspend and resume (its devices, its interrupt lines, its 2700G
  pictures), the freeze and thaw of its memory, the watchdog and the
  Power button's 3 s hold (R366), and the Half-Life icon wired to it.
  *Built 2026-12-04:* `rp_kernel_os::run_game` drives G6's mode manager
  (`rp-mode`: the one way in and out, the 5 s watchdog on system calls,
  Power held 3 s as the reserved way back) over the kernel's steps: the
  image loaded into kernel frames first, the shell's RAM frozen
  (`freeze`: zero pages free, LZ4 into the compressed store, the rest
  whole), the game's process with G7's grants and checked calls, every
  thing taken back, the thaw. The shell's suspend drains the 2700G's
  queue and flushes the card log; its resume and the redraw follow the
  call. The kernel's own pages (a 4 KiB stack each for the idle thread and
  the game's two threads, the profiler's page, the frozen table sized to
  the shell) are lent once at the top of the OS's RAM; a game thread's
  stack comes back after each game (`thread::reclaim`). Proven by
  `cargo xtask emu-game` (Classic's Half-Life icon runs `rp-game-probe`;
  the probe's checks, the card log, the screen before and after). The first run's one failure, a found class: the OS kernel's DMA chain was a
  bare `[HwDesc; N]` static (4-byte aligned) and `Dma::arm_chain` refuses
  any chain off a 16-byte boundary, so every game DMA was refused; the
  alignment now lives in the type (`rp_kernel_gamemode::dma::Chain`,
  both kernels, a guard test). Parked:
  the question's look (R482), Power's pressed level (R481), the test
  kernel's duplicate (R483).
- **O4c. The runner's user build (G7b) and its load from the card
  (G7c):** `rp-hal-pxa27x`'s `user` feature (the device windows at the
  grants' user addresses, the cache, DMA, clock, I-cache and sleep calls
  in place of the privileged instructions, the tick hook as the game's
  second thread), the runner as a PE program, its modules placed in the
  large region by the build, the files read from `Ports/valve` and
  `rp-xash/` on the card; `emu-xash` under the OS. Then the X51v (R270:
  the frame time against the bare image; the owner's 45 fps floor holds).
  Found building O4b, for O4c: the runner's file is read straight into
  kernel frames (the shell's own game buffer, 64 KiB since R523, holds the
  probe, not the runner); the card log stays off the SD controller while the runner
  drives it (the shell's check-ins write it today); the shell's resume
  sets the 2700G up again and re-sends its pictures when the game drew.

  **O4c's design (2026-12-04, Claude's call under the owner's delegation
  2026-11-30; game-mode-build.md G7's table is the contract).** What
  others do: Windows Mobile's games and `libGLES_CL` ran their drivers in
  the user slot with the chip mapped in by `VirtualCopy` and interrupts
  left to the kernel; Linux user drivers (UIO) block on an interrupt file
  and take a futex where a kernel driver masks; the PSP's games drive the
  GPU in user mode with cache calls. The textbook port rewrites the
  runner against a user API. **Ours:** the runner's code stays the bare
  image's, line for line: one `user` feature in the HAL swaps what a user
  thread can't do underneath it, so G7d measures exactly the kernel's
  cost.
  - *Registers:* `devmap::va` gains a third map, the game's: each device
    the runner takes is granted at a fixed address (`rp_hal_user`'s grant
    table, one list both the kernel and the HAL read), so every driver's
    `va(phys)` lands in its window. Page windows at `GRANT_VA`; the 2700G
    (registers and 16 MiB) and the CPLD as uncached sections at the top of
    the large region (`Backing::Phys` sections, new in `rp-kernel-mm`).
  - *Masking:* `Global::with` and `irq_disable` mask the CPSR's I bit,
    which user mode silently can't. In the user build the mask is an
    owner word taken with `SWP` (the PXA270's atomic swap, a user
    instruction: no system call), owned by the thread holding it, nested
    per thread. The screen pump, a timer interrupt in the bare image, is
    the game's second thread (`SYS_THREAD`, `SYS_SLEEP` at `PUMP_HZ`):
    when the main thread holds the mask the pump's beat is left pending
    and run at the unmask, exactly as a masked interrupt fires on
    `irq_enable`. Linux's futex would cost a system call on every
    `Global::with`; ours costs two `SWP`s.
  - *Privileged instructions:* cache and write-buffer calls become
    `SYS_CACHE`; the I-cache lock `SYS_ICACHE`; `clocks::change`
    `SYS_CLOCK`'s profile; write-allocate `SYS_LARGE_CACHE`; the profiler
    `SYS_PROFILE`; the cycle counter the OS timer (diagnostics only);
    `init_mmu`, `enable_clock` and the SDRAM power-down nothing (the
    kernel set them when it granted). Hot code on the on-chip SRAM is
    refused in the user build (the kernel's first-level table lives
    there): G7d measures what it was worth (a reminder).
  - *DMA:* a user `Dma` with the same methods hands its descriptors (in
    its own addresses) to `SYS_DMA`; the audio ring gets `SYS_DMA`'s ring
    form (the kernel's chain loops; the piece's end moved by a call);
    status read from the granted status page.
  - *The image's frame:* `rp-image`'s entry, crash and finish in the user
    build: the entry is `rp-hal-user`'s, a crash logs its line and exits
    with a code, the run log is written through `SYS_LOG` (bounded, the
    kernel's run log). The modules link at the large region
    (`LARGE_BASE`) instead of the bare pool; the runner is a PE program.
  - *Steps:* O4c-1 `Backing::Phys` sections (host tests); O4c-2 the grant
    table and `SYS_LOG` / the ring form; O4c-3 the HAL's `user` feature;
    O4c-4 `rp-image`'s and the board's user handouts; O4c-5 the kernel's
    grants for the runner (windows, clocks, channels, the CPLD's shadow
    table copied in and out); O4c-6 the module pool in the large region
    and the runner's PE; O4c-7 the shell's load into kernel frames, the card
    log held off (the shell's own lines while frozen too: its "not
    responding" line goes through `log_write`, which would drive the card
    the game holds), the 2700G and the card's controller set up again on
    resume (the runner reprograms both); O4c-8 `emu-xash`
    under the OS.
  - *Found building O4c-6 (2026-12-04): the runner sits in the large
    region too.* The first link of the modules at the pool refused 35
    calls in the server alone: a module calls the runner with a plain
    branch (ADR-0039 rule 2), which reaches 32 MiB, and a game's image in
    its slot (0x00011000) is 1.9 GB below the large region. What others
    do: long-call veneers or a PLT (a load into the PC per call, which
    the XScale's branch predictor can't follow: about 6-8 cycles, and the
    renderer's GL calls cross tens of thousands of times a frame, about
    2% of the 22 ms budget). **Ours:** a game image linked at the large
    region's start (`user.x` with `__rp_image_base`, `LARGE_BASE`) is
    loaded there unmoved, in pages with each page's rights, in the
    region's first 2 MiB (`layout::LARGE_IMAGE_SPAN`); every game's
    sections start past it (`LARGE_SECTIONS`). The modules then sit 6 to
    22 MiB after the runner: every call one branch, as in the bare image.
    `cargo xtask xash-os` builds the set (the kit's engine build,
    16.1 MiB of modules) and the 534 KiB runner PE.
  - *Found building O4c-6: memory.* The kit's runs peak at 33-35 MiB of
    heap (`heap:` lines, card logs 0499-0510) beside 16.1 MiB of modules
    and the runner's 4 MiB scratch. Under the OS that is about 56.6 MiB
    with the runner, its stacks and the kernel's chain buffer, against
    the 54.4 MiB free at a game's start (O4b's measurement: 58 MiB of OS
    RAM, 3.6 MiB of it the compressed shell). Claude's call (the owner's
    delegation 2026-11-30): never shrink the engine's tables to fit
    (R277: they change the picture), but give the game what the OS
    doesn't use. Two steps: (O4c-6b) the image area's tail (the OS image
    ends 1.3 MiB into its 4 MiB) and the pool's length set by what is
    free at the start, so the heap is the rest; (O4c-6c) design B's full
    tier (G8): the compressed shell written to its swap file on the card
    while the game runs, its 3.6 MiB freed. With both the heap gets about
    38 MiB, against the kit's 36.8. *Built first (O4c-6a):* the
    modules are linked against a bound, not a size (`OS_POOL_LEN`, the
    pool to the 2700G's sections, 90 MiB); the runner takes whatever pool
    the board's handout gives (the board page's `BOARD_LARGE_WORD`, which
    the kernel fills in O4c-6b) and its heap is the rest.
  - *As built (O4c-5 and O4c-6b, 2026-12-04):* `run_game` takes the
    game's grants (`Game::grants`, the shell's `GamePort`). Each page
    window is mapped uncached in the slot, and the 2700G's 16 MiB
    (write-combining) and register megabyte (device) as sections at the
    large region's top. Each grant's clock is enabled and `CKEN` put back
    whole at the end. The board page is one of the kernel's own pages:
    the CPLD's shadow table copied in, the region's length at
    `BOARD_LARGE_WORD`, the game's table copied back before the thaw. The
    shell's audio and 2700G-feed channels are lent while it is frozen and
    halted and dropped before it thaws. `SYS_LOG` writes the run log in
    RAM only (the card log, the shell's, catches up after), and
    `SYS_DMA_CHAIN` checks a whole frame's chain in one pass into a
    256 KiB block lent through the OS RAM token (its page accessors
    refuse it while out), paced only by the lines each channel may take
    (the card's two FIFOs; none on the feed). `SYS_DMA_CTL` runs the
    audio's ring with the bare engine's code on the game's contiguous
    memory (`Dma::start_ring_at`), on the I2S transmit line only.
    `LARGE_ALL` sizes the region from the free frames less 1.5 MiB (the
    runner's deepest stack, 645 KiB, with room), the image area's tail
    (2 MiB, zeroed for every game) mapped first. Rule 0: Windows Mobile's
    `VirtualCopy` gave a driver a device at 4 KiB pages with nothing taken
    back; Linux's UIO gives registers but no DMA check; ours maps each
    grant at one TLB entry a megabyte where it is memory, checks every
    descriptor and takes every grant, clock and channel back.
    Security, found building it: the kernel never reads a game page to
    bring it in (`present` resolves the fault through the VM), so a
    pointer into a granted FIFO can't make the kernel pop it; a fault
    while the VM is held fails the read instead of re-entering the VM.
    The kernel crate forbids `unsafe`, so the raw pieces are the HAL's,
    each a safe lend: `OsRam::lend_block`, `OsRam::cpld_table` and
    `OsRam::lend_dma` (only while frozen), and `take_image_tail`.
    `emu-game` starts the probe exactly as the runner will be (its
    grants, `LARGE_ALL`), and it checks each piece and its refusals:
    54 sections (52 of frames, 2 of the tail), every check passed, the
    shell back pixel for pixel.
  - *As built (O4c-6c, 2026-12-04): design B's full tier under the OS.*
    The shell finds or makes `RPSYS/GAMEMODE.SWP` (8 MiB, one run of
    clusters, zeros the first time; `rp_today::swapfile`) at the first
    game and hands it to `run_game` (`Game::swap`) with the card as it
    drives it. After the fast freeze the kernel writes the compressed
    store out (`TierMap::swap_out`, G8's logic) and its frames become the
    game's; before the thaw it reads them back, each to the frame it left,
    rehoming the frozen table's handles for any a kernel allocation kept.
    The card is the shell's, lent while it is frozen (`OsRam::lend_mmc`,
    the card's DMA channel the kernel's): taken over as the shell left it
    going out, started afresh coming back, because the runner starts the
    card itself and may give it another address; then the shell
    (`Costs::card`) and the card log (`cardsink::sd_restarted`) drive it as
    it is. A game granted the card on the fast tier gets the same restart.
    **Rule 0 (written first):** Linux's swap writes pages in the clear
    unless the disk is encrypted, zswap's writeback decompresses first, CE
    has no swap. Ours writes only the store's packed frames, each 1 MiB
    run one DMA command (G8's measured fastest); the frames are encrypted
    (ChaCha12, Adiantum's choice for CPUs with no AES instructions, a key
    for each game, wiped after) on their way into a staging megabyte, so
    the gather a scattered store needs costs no pass of its own beyond the
    encryption every byte needs anyway; the staging megabyte is the image
    area's tail, free between games and outside the frame allocator, so it
    never stands where a store frame must come back. A card that fails
    going out leaves the store in RAM (the game runs on the fast tier,
    logged); coming back, a failure changes nothing and is tried at the
    next watch, and 5 s of failures is the crash path, named. The key comes
    from the interrupt-timing pool until ADR-0029's generator is ready
    (quality audit C106, R486).
    *Write-allocate on every megabyte (found by emu-game, 2026-12-04):*
    with the store's frames freed the region's RAM is scattered, so a
    megabyte with no free 1 MiB block is demand-paged, and
    `SYS_LARGE_CACHE` switched sections only (55 of a 56 MiB region: the
    probe's check 10 failed). **Rule 0:** Linux and CE map no page
    write-allocate (ARM's v5 small page has no room for the X bit); the
    XScale's *extended small page* does (coarse-table type `0b11`, one AP
    field, X in bit 6; QEMU's walk takes it on XScale). Ours writes a
    write-allocate 4 KiB page in that form (`arm::l2_small`), and the
    region records the policy (`Prot::allocating`), so
    `Vm::set_cache` switches the sections and pages mapped now and every
    page a fault maps later. *Why it wins:* the runner's heap allocates on
    a write miss in every megabyte, fragmented or not, with no compaction
    pass and no field more in the region list.
  - *As built (O4c-7, 2026-12-04): the 2700G given back.* A game holds
    the whole chip: its 16 MiB, its 2D and 3D cores, the display's planes,
    gamma and clock. Before `run_game` the graphics service lends it
    (`Graphics::lend`): the queue run dry, every display register the OS
    sets or depends on kept (`rp_drv_mbx_display::handback::Kept`: the
    planes' and cursor's 32, the gamma table's 17, the panel's timings and
    interrupt enables, `MBXCLK`), and the screen shown (600 KB of RGB565)
    copied into the page layer's CPU scratch, idle in a game, so the
    store freezes it with the rest of the shell. On the way back
    (`Graphics::take_back`): that screen stored into the shell's front
    screen first, then the registers the game changed put back (the
    clock first, the planes last with the video stream off meanwhile), so
    the desktop's last picture is on the panel at once and the screen
    never goes dark (game-mode-b.md's return, step 4); then the renderer
    forgets every copy it kept in the chip's memory (`memory_lost`: the
    engine reset, the dither rows stored again, images, glyph atlases,
    row ring, background, area cache, kept screen, floor and bands), the
    service its pictures' contents (stale until composed into), the
    compose its ring rows and overlay, and the shell stores the wallpaper
    again, lends its pages back (made again as the radar's way does), its
    backdrop and radar bands, and draws the whole screen behind the one
    shown. **Rule 0:** CE and Dell's driver run the whole mode set again
    on resume (the panel scanning a half-set display), and Direct3D 9's
    lost device and EGL's lost context make the program recreate every
    resource before its next draw. Ours writes back only the registers the
    game changed (a game that changed none costs no write: tested) with
    the exact values that were showing, and recovers the chip's memory by
    forgetting keys: the renderer already uploads lazily from the sources
    it keeps in RAM, so the next frame sends only what it draws.
    `rp-game-probe`'s step 16 writes over all 16 MiB and the planes,
    gamma and clock; emu-game's pixel-for-pixel check after each game is
    the proof.
  - *As built (O4c-8, 2026-12-04): Half-Life's icon starts the game.*
    `cargo xtask xash-os` lays out the OS card's `rp-xash/`
    (`target/xash-os-card`, `xashkit::os_card`): the modules linked for
    Game Mode's pool, the buttons' file, the game's prepared background,
    PVRTC textures and model levels (the kit's, address-free), and a
    command line for play (`xashkit::os_args`: the game's own menu first,
    no end, no limit, no samples, the frame rate shown, the test level's
    5%). No `sram.bin` (refused under the OS, R484) and no `lock.bin`
    (none by default). `os-build` puts the runner's PE on the card as
    Half-Life's file (`GMHLF*.PAK`) with that folder, never the bare
    kit's (its modules name the bare runner, which Game Mode's refuses).
    **Rule 0:** Windows Mobile and Linux ports ship one build and a
    launcher passing the same switches whether tested or played; a
    console's test build is a different binary. Ours is one runner and one
    set of modules for both, and the command line is the only difference
    between the emulator's check and the owner's play, made by one
    function from one list (the check adds the first map and its own end
    in front), so what is checked is what he plays. `cargo xtask
    emu-game --xash` runs it from Classic's icon under Game Mode with the
    owner's `valve` on the card (`RETROPANE_HL_FILES`, else the PC's
    copy in `local/hl`, never the repository): its first map for 15 s,
    its clean end, then everything emu-game checks of the way back. *Its
    first run (2026-12-04) stopped in the card's making: the card left
    the PC's reader; R488.* *Its first play under the OS (`emu-happy`,
    2026-12-04) ended 3 s in: `PANIC device not granted to the game` at
    `devmap.rs:196`, the runner writing the SDRAM's power-down bit
    (`MDREFR` APD, ADR-0040 step 7g6) in the memory controller, which
    Game Mode never grants. Fixed as the class:* the HAL's `clocks`
    registers (clock manager, memory controller, power manager) are no
    longer built for a game (`user`), so any such call is a compile
    error in the game rather than a refusal at run time; Game Mode turns
    the SDRAM's power-down off for the whole game and puts it back with
    the clock enables; C2's `-rpcpu` says it is not taken under the OS.
    **Rule 0:** Windows Mobile lets a game's process write the clock and
    memory controllers outright (one address space, the driver's
    rights), and Linux traps a user page fault at run time. Ours
    leaves those registers out of the game's build, so a slip shows up
    at build time, and the kernel still gives the game the measured
    lever (power-down off), so nothing is lost by taking the register
    away.
    *The X51v's first run of the OS from the card (2026-12-04, `os-0001`):
    the OS started from the card with no PC, the apps, the wallpaper and
    Classic as planned; Half-Life's icon started the game, which loaded
    and ran its menu at 11 fps, but the screen kept the runner's step
    text ("not shown in this test") and about 30 s in the OS ended,
    `FAULT RunLimit` in the game's code.* Two causes, both proven in the
    log and the code: (1) the play line left out `+rp_emit 2` (every
    played kit had added it through the kit's extra words), so the game
    drew in software into a buffer nothing shows; `os_args` now carries
    it, held by its test. (2) The shell's watcher ran at priority 150,
    below the game's 100 and 99, so while the game was busy it never ran:
    no check-in for the loader's 30 s run limit, and the 5 s watchdog and
    Power held 3 s were as deaf. It now runs at 90, above both, held by a
    compile-time assertion; it sleeps between watches, so the game loses
    microseconds every 100 ms. **Rule 0:** Windows CE's shell thread
    simply runs at a higher priority than applications, and Android's
    watchdog is a separate process. Ours keeps the one watcher thread,
    which costs nothing while it sleeps, ranked above the game, and
    checked: `emu-happy` now plays the owner's line with no end past the
    30 s limit and leaves by Power held 3 s through the emulator's
    button, as he does (the emulator draws in software: R490).
    *Both fixes proven on the X51v (2026-12-04 evening, `os-0002`), by an
    unattended game test (the owner: "test whatever on your own, the
    loader is up"):* the OS image built with `RP_TODAY_AUTO_GAME=10` (a
    test switch: the first game started 10 s in as if its icon were
    tapped, Power held for the player after `RP_TODAY_AUTO_GAME_END`
    seconds, then the loader again; `os-build` refuses to package an
    image holding it), sent over USB: the loader runs it down the same
    path as the card's start. Half-Life started under the OS, the 2700G
    drew its menu at 40.0 fps for 90 s (the last software kit counted
    11.0), no run-limit fault, no TA hang; "Half-Life ended by Power held
    3 s", Game Mode out (the shell frozen in 0.75 s, thawed in 0.20 s, the
    store's 747 frames to the card and back), the 2700G's display put
    back (17 registers), the desktop back, the loader again. **Rule 0:**
    Windows Mobile's and Android's game tests need a person or a UI
    automation layer on the device; ours drives the one real path (the
    shell's own action, the kernel's own Power watch) from a compile-time
    switch, so the PC reads the whole run's log with no one at the X51v.
    *A map under the OS (the same evening, `os-0003`): the card's play
    line with `+map c1a0` for that run only (the kit's line put back after
    it, hash checked), 240 s:* the map played at a steady 27.1 fps (25.7
    over all 46 reports, the load's included), Power held ended it, Game
    Mode out as before (the shell frozen in 0.75 s, thawed in 0.20 s). The
    last bare kits averaged 20.6-24.9 fps on c2a5f, a heavier map, so the
    figures are not like for like; what the run shows is that the OS under
    the game costs no frame rate anyone can see.
- **O5. The shell as processes, later:** the shell stays the kernel's
  privileged component in this build; each app its own process (ADR-0009)
  and the drivers moved into ADR-0016's hosts are the steps after the
  happy path, on this same image.
- **O6. The Half-Life icon when `Ports/valve` is on a card**, the mode
  manager's switch (G6's protocol, its stand-in hosts become the shell's
  suspend and resume), the 5 s watchdog and Power held 3 s: built in O4b.
  *Its picture is the game's own (the owner, 2026-12-04: "use the one
  from the game file"):* the shell fills the desktop packs' Games slot
  (`rp_app::system::GAME_ICONS`) from `Ports/valve/game.ico` (else
  `game.tga`) as it gives each pack out (`rp_today::gameicon`).
  **Rule 0:** Windows shows an exe's ICO entry nearest the size, GDI's
  nearest-neighbour stretch when none fits, the AND mask its
  transparency; Half-Life's 1998 ICO has 16 and 32 px entries drawn on
  black, its mask all opaque, so that way is a blocky black square at 48.
  Ours takes the black back off (alpha from the brightest channel, the
  colour over it: the lambda's anti-aliased edge comes back as orange
  partly covering) and enlarges by the Keys cubic with the alpha's ramp
  steepened by the scale, a distance field's edge: one pixel wide at any
  size. No file, a damaged one: the generic icon, said in the run log.
- **O7. The happy path proven:** in the emulator first (`emu-os`
  scripted: boot from the card, switch the look both ways, open each of
  the six apps, enter Half-Life, leave, the shell's screen and state the
  same), then a device kit for the owner with the five steps above.
  *As built (2026-12-04): `cargo xtask emu-happy` passes.* The card is
  `os-build`'s, file for file; the loader starts it with no PC (the
  manifest checked, the countdown); then by the stylus: the six apps
  from Start (each `program: ... read in`), Settings' Wallpaper, a tile,
  Done (`wallpaper: p2`), Themes & desktop, Classic (`desktop: Classic
  loaded`), Half-Life's icon into Game Mode and out (the desktop the
  same pixel for pixel), Classic's Settings icon, Modern again. Every
  step waits for the image's own log line; every screen is kept
  (`target/emulator/apps-happy-*.ppm`). Settings is tapped where its PC
  model drew each control (`Settings::spot`), so the taps follow the
  layout. The game is the runner with the owner's `valve` when both are
  on this PC, else the G7a probe stands in (said so). **Rule 0:** a
  scripted UI walk (Android's UI Automator, WinAppDriver) finds controls
  by name in a live accessibility tree the device must carry; ours asks
  the same program on the PC where it draws, so the image carries
  nothing for it, and checks each step by the image's own log line, not
  by timing. **Found by its first runs (2026-12-04):** the screen's soft
  keys dropped the program's answer, so Settings' Done never changed the
  wallpaper on the X51v either; a step of a program's or desktop's clock
  turned any answer into a redraw, and the image dropped the clock's
  answers. Fixed as a class: the answer returned on every path,
  `program_event` and `desk_event` `#[must_use]` (the compiler refuses a
  dropped one), the image acts on the clock's, a guard test.

## The next device run is this one (the owner, 2026-12-04)

"A working os test run like this is the next test I actually want to
run." So O1-O7 are proven in the emulator and the X51v sees them in one
kit, the five steps above; no run of a piece on its own in between
(Claude's call, the owner's delegation 2026-11-30, under his "fewer,
bigger tests"). The one honest risk: G5 needed four runs to find three
device-only faults, so the kit's first steps log each stage to the card
(the loader's start, the kernel's, the shell's, Game Mode's way in and
out) and a fault found there is fixed as a class and run again at once.

*The kit's steps (2026-12-05):* `cargo xtask os-build` writes them to
`target/os/STEPS.txt` beside the card's files (`osbuild::STEPS`): the six
above, with the glass of SPB-7b/7c/7e (R497) and the ring's seven pages of
SPB-7f (R498) folded in as the owner would use them, and Power held in
the game answering R481; twelve steps in all. A guard test checks they
name every page, every app and the programs' own key words, so a renamed
control fails on the PC. `emu-happy` drives the same walk in the
emulator first (its step 0 the pages), so a step that fails on the X51v
and passed there is a device fact. **Rule 0:** a vendor test pass hands
the tester a checklist written apart from the build; ours is written by
the build, beside its files, and checked against the programs' own
words.

## The plans this was checked against (rule 0 at each)

| Doc | What it says | What it changes here |
|---|---|---|
| [DESIGN.md](../DESIGN.md) §10c | install stages: emulator, then **SD: a folder and a launcher on the card, WM kept in flash**, then flash | O1/O2 are stage 2 done properly: the folder is the OS build, the launcher is the loader's card start |
| [memory-budget.md](../memory-budget.md) | the OS in 12 MiB, apps 52 MiB; **under the loader the kernel gets only the top 48 MiB** | the loader is left behind when the OS starts from the card, so the kernel takes **all 64 MiB** (O2); Half-Life's 23.9 MiB heap plus its modules (half-life-evaluation.md) do not fit in 48 MiB with a frozen shell beside them. O4 measures the kernel's free frames at the game's start in the emulator before the kit |
| [game-mode.md](game-mode.md), [game-mode-b.md](game-mode-b.md) (approved 2026-11-23) | one kernel, two profiles; the fast tier (under 2 s each way, programs compressed in RAM); the desktop's pictures dropped and rebuilt; the screen never dark | O6 is design B's fast tier only; the full tier (G8's swap file) waits until a game needs it, since Half-Life fits beside a compressed shell |
| [game-mode-build.md](game-mode-build.md) | G7: the runner's privileged needs as kernel grants; K2: nothing of the OS a process | the shell takes the same grants as the game (one HAL user build, O4 then O5): K2's first part done by G7's machinery, not a second design |
| [ADR-0039](../adr/0039-big-programs-and-their-libraries.md) | the game as Game Mode's one program under the kernel, its modules placed at build time | O4 as written |
| [ADR-0009](../adr/0009-pe-image-loading.md), [ADR-0016](../adr/0016-processes-and-ipc.md), apps v2 step 4 | each app a PE image; under the kernel each becomes its own process | the apps stay in the shell's slot for this build (they work there today, and this run is about the whole working); each app its own process is the step after, with its crash isolation (the app API is already events in and draw commands out, so it carries over IPC unchanged) |
| [classic-desktop.md](classic-desktop.md) (R180) | C1: one `Desktop` the shell holds, apps never told, each desktop its own program | O3 built it (2026-12-04) |
| [principles.md](principles.md) P4 | start from a snapshot | the shell's way back from a game shows its last frame at once (kept compressed with it), then rebuilds the 2700G's pictures behind it, as design B says |
| [ADR-0017](../adr/0017-securing-the-development-loader.md) | the loader's guard; its dev-only exposures never ship | the card start checks the OS build's hashes before running anything, and the PC path stays a development path |

## What waits on the owner

- ~~**C1-C10** of [classic-desktop.md](classic-desktop.md)~~: all as
  recommended, 2026-12-04 ("Take all"); O3 built on them.
- Device runs (each with steps first and his "ready").

Everything else is Claude's call (the owner's delegation 2026-11-30).
