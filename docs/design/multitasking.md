# Multitasking: the shell on the kernel's threads, by deadline

**Written 2026-12-13** at the owner's ask ("I want to build in REAL
cleverly done, smart rule 0 multitasking"), after kit os-0030 showed what
one loop costs: the speaker starved for up to 836 ms while the loop read
a song's details (748 ms) or loaded an app (746 ms), and finger movements
at 17-30 fps while each frame needed ~2 ms of drawing. An architectural
line by the owner's yes (CLAUDE.md rule 1); it amends ADR-0010's use, not
its rules.

## What we have (as built)

- **The kernel's scheduler** (ADR-0010, `kernel/sched`): 256 priorities,
  strict preemption, a 20 ms quantum and a 1 ms wake slice measured on
  the X51v, tickless, O(1) by `CLZ`, all zeros when empty.
- **Proven in the OS**: Game Mode runs Half-Life's threads on it
  (`kernel/os/src/target/game.rs`, `rt::set_preempt_hook`).
- **Interrupts signal, owners serve** (ADR-0007): a first-level handler
  masks a line and wakes its owner; the owner runs the device.
- **The shell is one loop** (`shell/today`): drawing, touch, music,
  Bluetooth, Wi-Fi and every card read take turns in it. Anything long in
  one turn delays all the others.

## What others do (findings, to beat)

| System | How | What it costs |
|---|---|---|
| Windows CE / Mobile 5 | Priority threads; audio in a driver IST at a high priority refilling DMA buffers; apps are processes, all kept running, "X" only hides them | Every hidden app still holds RAM and wakes; priorities set by hand, no notion of a frame |
| Android | Linux CFS/EEVDF; a FastMixer audio thread at SCHED_FIFO with ~2-5 ms buffers; apps cached and killed by memory pressure; a choreographer ticks the UI each vsync | Big buffers and big RAM; jank when background work lands on the UI's core |
| iOS | Apps suspended in the background; a few modes may run (audio, location, VoIP); one render server composites at vsync | Simple and frugal, but an app that isn't in a mode can't keep working |
| Linux desktops | CFS/EEVDF fairness; PREEMPT_RT for audio | Fair isn't on time: fairness doesn't know a frame is due |

## Ours: deadlines, not just priorities

The X51v has one 624 MHz core and 64 MB. Fairness wastes it and RAM
can't hold many live apps, so each kind of work gets the treatment its
deadline needs:

1. **Every thread is given a role and a deadline source**, and priority
   follows from it, never set by hand:
   - **Sound** (the speaker's and the headset's streams): woken by the
     audio DMA's half-ring interrupt; its deadline is the ring's other
     half. Highest of the shell's threads. It decodes only from RAM, so it
     never waits on the card, and each wake does a bounded slice (one ring
     part, ~2-4 ms), never a whole song step.
   - **Radios** (Bluetooth's and Wi-Fi's links): woken by their
     controllers' interrupts; deadline the link's own timers.
   - **The frame** (the shell's loop as it is today, touch and drawing):
     woken by the pen and the display's frame event; its deadline is the
     next refresh. It does nothing that can take longer than a frame.
   - **Background** (card reads, song details, covers, page pictures,
     prefetch, app loading): a worker that runs whenever the others are
     idle, in slices, **paused by the scheduler before the frame's
     deadline** (the compositor tells it when the next refresh's work
     must start), so it can never cost a frame.
2. **The card has one owner**, the storage server thread, with a queue
   ordered by deadline: the sound stream's prefetch first (large reads,
   seconds ahead into RAM), then the frame's needs, then background.
   Nothing else touches the card, so nothing re-enters its driver, and a
   long read never blocks sound or a frame.
3. **Frame-aware scheduling** (what none of the four does on a single
   core): the frame thread's work is priced before it starts (the
   compositor's measured table, compositor.md section 3); background work
   is cut off with time left for it. The motion verdict (R777) checks it.
4. **Apps stay as they are, services run on**: one app program loaded at
   a time (app-scope.md: its state saved, restored on return), while the
   OS's services (music, Bluetooth transfers, downloads, the radio) keep
   working behind it, iOS's background modes without the app needing a
   mode. A second live app is a later step, priced in RAM first.
5. **Measured, always**: each thread's CPU time, wakes and missed
   deadlines in the card log; a missed sound deadline is a FAIL line, the
   same as a slow movement.

## How the shell's threads preempt (found 2026-12-13, before M1)

ADR-0010 rule 4 keeps the kernel non-preemptive: `rt::set_preempt_hook`
runs only when an interrupt lands in **user** mode (Game Mode's game).
The shell runs in kernel mode, so as built a sound thread could never cut
into the loop. Ours, Linux's PREEMPT model on our terms:

- **Shell threads are preemptible on an interrupt's return**, unless a
  preemption count is held. `rt::Global::with` already masks interrupts
  for every shared object, so no thread is ever switched inside one; the
  count covers the few longer sections that need it (the card driver's
  transfer, the graphics engine's command stream), each one named.
- **Each thread owns its data outright**: the sound thread its decoder,
  its RAM prefetch and the ring; the loop sends it words through a
  `Global` queue ("play n", "seek", "level"). No `&mut` crosses threads,
  so the compiler still proves the rest.
- **Kernel data stays non-preemptive** (ADR-0010 rule 4 holds for the
  kernel's own tables): only the shell's own threads, which hold none of
  them, switch on an interrupt's return.
- **Every switch point runs with interrupts masked** (found 2026-12-13
  writing M1's first piece): from choosing the next thread to switching
  stacks, the previous mask kept on the switching thread's own stack and
  restored when it runs again (a new thread starts unmasked). An
  interrupt between the two would save the CPU as the wrong thread: the
  rare crash kernel preemption is known for. The preemption count is
  global, as a thread never switches away while holding it (a voluntary
  switch inside one is a bug, Linux's "scheduling while atomic").
- **As built (R779 M1a):** `rt::set_kernel_preemption`, `preempt_disable`,
  `preempt_enable` (pays a preemption owed at once) and `preempt_count`;
  proven by `rp-threads`' "THREADS kernel preempted": a kernel thread
  spinning without a scheduler call is cut on time by a more urgent one,
  never inside a held section, and at once when it ends.
- **Stacks**: each shell thread's from the kernel's pages (4 KiB chunks,
  as `boot/kernel`), the sound thread's sized by the stack check
  (`xtask stacks`) like the loop's.

## M1b-2: the sound thread, how it's built (planned 2026-12-13)

- **One scheduler for the OS**, the kernel's (`kernel/os` `target/game.rs`
  `SCHED`, Game Mode's today): made at the shell's start, not at a game's
  (`prepare` split: the shell's thread, the idle thread and the hooks at
  boot; a game's threads added and taken back per game as now). The shell
  then always runs as thread 1 (`SHELL_PRIORITY`), the sound thread above
  it, the idle thread at the bottom; Game Mode keeps its own rules
  (kernel-mode preemption off while a game's system calls run).
- **`rp_kernel_os::thread::spawn(priority, entry, stack)`** for the shell,
  stacks from the kernel's pages (4 KiB chunks, sized by `xtask stacks`).
- **The loop's sleeps go through the scheduler** (`sleep_until` as a
  scheduler wait), so the sound thread runs whenever the loop sleeps and
  cuts in whenever it doesn't (M1a).
- **The sound thread owns the speaker's refill**: woken by the I2S DMA's
  part interrupt (ADR-0007: masked, signalled, served by its owner) or a
  timer at the part's end, it fills the parts the engine left from the
  player, the player fed only from the song cache (M1b-1). The loop keeps
  the library, the queue and the controls and sends words ("play n",
  "pause", "seek", "level") through a `Global` mailbox; the player state
  moves behind a scheduler mutex (priority inheritance, ADR-0010), never
  an interrupt mask (USB and Bluetooth keep their interrupts).
- **Proven by**: an emulator check where the loop is made to block 2 s
  (a long card read) during play and the speaker's longest gap stays
  under one part (93 ms); then os-0031's card log on the X51v.

## Apps: warm, frozen, saved (the owner 2026-12-13: "cleverly only loading the last 2 ran apps or something, look on line and see how other low ram modern os's handle it")

**What the low-memory systems do (findings, 2026-12-13):**

| System | Its RAM | How apps are kept |
|---|---|---|
| Windows Phone 7.5 | 256-512 MB | Up to five apps in the back stack; the last ones kept in memory with their threads suspended ("fast app switching"), older ones *tombstoned* (their state saved, the process gone) and restored on return; each app capped at 90 MB, smaller apps kept alive longer |
| Android Go | 512 MB-1 GB | Recent apps kept cached; `lmkd` kills the least important under memory pressure (`ro.config.low_ram`); zRAM compresses memory in RAM as swap |
| KaiOS (Firefox OS) | 256-512 MB | zRAM compression; a killer daemon; apps killed under pressure stay in the card view and are revived from their saved state when picked |
| Palm webOS | 256 MB | Every card a live app, as a PC: rich, but memory ran out; a flick up killed the app |
| iOS | | Apps suspended, then killed by the system under pressure; state restoration and a snapshot picture make a killed app look as it was |

**What's different here:** our apps are tiny. Each app's program is
90-250 KB (Calculator 89,600 B, Music 252,416 B) and its state a few to
tens of KB, against Windows Phone's 90 MB per app. 64 MB holds many of
ours at once. So the question isn't "which two apps can we afford" but
"how do we keep every recent app instant without ever risking the
foreground's or the services' memory".

**Ours: three tiers, chosen by a memory budget, not a count:**

1. **Warm** (Windows Phone's fast switching): the last apps used stay
   loaded with their state, their threads asleep, waking nothing. A
   switch back is instant: no card read, no rebuild. Kept by recency
   inside a warm pool (a budget, about 4 MB to start: ten or more of
   today's apps), each app's real size known from its program file.
2. **Frozen** (zRAM's idea, done per app): an app pushed out of the warm
   pool has only its *changed* memory (its state and buffers, not its
   code) compressed with our LZ4 (`kernel/lz4`) into a frozen pool; its
   code is read again from the card when it returns. Back in tens of
   milliseconds instead of a cold start, at a fraction of its size.
3. **Saved** (tombstoning, which every app here already does): the app's
   state written as it is today (app-scope.md) and its last picture kept
   for the task switcher (iOS's snapshot), so even a cold return looks
   and lands exactly where it was.

Plus:

- **Pressure goes down the tiers, never up into the foreground or the
  services:** the foreground app, the shell and the services (music,
  Bluetooth, the radio) have reserved memory; when a pool fills, the
  least recent app moves down a tier. Nothing is killed at random
  (Android's lmkd) and nothing is ever lost (every tier can come back).
- **Prediction:** the background worker loads the app you're most likely
  to open next while idle (Music while the Music page shows, the app
  behind a card your finger rests on), so a first open is warm too.
- **Measured:** every switch logs its tier and time; the task switcher
  shows the warm ones live.

## Steps

As built: M1a (kernel-mode preemption, ba4fe476, the emulator's "THREADS
kernel preempted"); M1b-1 (the song cache, 40b0aaf0: the decoder served
from RAM only, the card read ahead in 32 KB pieces). Next M1b-2 (the
sound thread on the cache) and M1b-3 (Bluetooth's sound on it).

| Step | What | Proves itself by |
|---|---|---|
| M1 | The sound thread: the speaker's and the headset's streams decoded from a RAM prefetch, woken by the DMA, the card read ahead by the loop for now | os-0030's longest gap (836 ms) gone: the card log's "speaker's longest gap" under one ring part with an app opening and song details read during play (R776) |
| M2 | The storage server (the SD card, CF or flash, whichever the OS is installed on: storage follows the install): one owner, the deadline queue, the prefetch moved into it | Song details and app loads never delay sound or a frame; card reads logged by class |
| M3 | The background worker with the frame's cut-off: song details, covers, page pictures, app loading moved off the frame | The motion verdict passing (R777): no movement under 60 under the finger |
| M4 | The radios' threads | Bluetooth sound unbroken through app loads (R765) |
| M5 | Services behind any app; apps kept warm, frozen or saved by the budget above, with prediction | The music and the radio keep playing through every app; a switch back to a recent app logged under one frame |

Each step names ADR-0010 (the threads) and ADR-0007 (the interrupts) in
its commits; the kernel's rules aren't changed, only used by the shell.
