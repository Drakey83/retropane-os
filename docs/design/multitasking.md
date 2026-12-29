# Multitasking: the shell on the kernel's threads, by deadline

**Written 2026-12-13** at the ask, after kit os-0030 showed what one loop
costs: the speaker starved for up to 836 ms while the loop read a song's
details (748 ms) or loaded an app (746 ms), and finger movements at 17-30
fps while each frame needed ~2 ms of drawing. An architectural line by
approval (CLAUDE.md rule 1); it amends ADR-0010's use, not its rules.

## What we have (as built)

- **The kernel's scheduler** (ADR-0010, `kernel/sched`): 256 priorities,
  strict preemption, a 20 ms quantum and a 1 ms wake slice measured on
  the X51v, tickless, O(1) by `CLZ`, all zeros when empty.
- **Proven in the OS**: Game Mode runs Half-Life's threads on it
  (`kernel/os/src/target/game.rs`, `rt::set_preempt_hook`).
- **Interrupts signal, owners serve** (ADR-0007): a first-level handler
  masks a line and wakes its owner; the user runs the device.
- **The shell is one loop beside one thread** (`shell/today`): drawing,
  touch, music, Bluetooth, Wi-Fi and every card read still take turns in
  the loop, so anything long in one turn delays the others; since M1b-2
  the sound thread cuts in to keep the speaker fed (M1b-3: the headset;
  M2-M4 take the rest off the loop).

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

## M1b-2: the sound thread, as built (2026-12-14)

**What changed from the plan, and why.** The plan moved the player into
the thread and sent it words. Built instead: **the loop stays the player
and the thread is its safety net.** The loop keeps the card reads, the
gapless song changes, the queue and every control, as before; the thread
wakes every half part (46 ms), looks at the speaker's ring, and only when
3 parts or fewer of sound remain ahead of the DMA does it refill the stale
parts from the song cache (M1b-1), never the card. Rule 0: Windows Mobile
refilled audio in a driver IST at a high priority (the whole player in
interrupt context's shadow); Linux gives a sound server a real-time
priority. Ours costs the thread almost nothing when the loop keeps up
(one look per 46 ms, no copy), takes over only when the loop is late,
and leaves one owner of every decision (the loop), so nothing the player
does had to be rewritten into messages.

- **One scheduler for the OS**, the kernel's (`kernel/os` `target/game.rs`
  `SCHED`), made at the shell's start (`shell_threads_start`): the shell
  runs as its thread (`SHELL_PRIORITY`, 90), the sound thread more urgent
  (80: CE numbering, **0 the most urgent**; `shell_priority_ok` holds the
  direction at compile time), the idle thread at the bottom. Kernel-mode
  preemption is on outside games and off inside `run_game`.
- **`shell_spawn(priority, entry, arg, stack)`**: the thread's 32 KB stack
  carved from the shell's pool; `ShellEvent` (wake, resume), `ShellMutex`
  (priority inheritance) and `ShellShared<T>` (the player, the DMA channel
  and the ring behind the mutex, lent by `rt::Lend`: the only `unsafe` is
  in the HAL).
- **One OS-timer match, two deadlines**: match 1 serves the loop's sleep
  (`SLEEP_AT`) and the scheduler's next deadline (`SCHED_AT`); it is armed
  for the sooner still ahead, and **re-armed from its own interrupt** for
  the later one (channels 4-11 share the run limit's FIQ, match 2 is the
  spare sampler's).
- **Games**: the thread is parked before `run_game` (`sound::park`: the
  shell's RAM, its stack with it, is frozen) and resumed after.
- **The card log tells the truth**: "N parts refilled by the sound
  thread", and a ring counted as lapped only when nobody (loop or thread)
  refilled it for a whole ring.

**Three bugs the emulator check found before any device saw them:**
1. The timer: match 1 is one-shot; when the loop's sleep fired first, the
   scheduler's later deadline was never armed while the loop stayed busy.
   Fixed by the re-arm above.
2. The priority's direction: 95 was read as "above 90"; in CE numbering it
   is below, so the thread never ran (3,819 interrupts cut in, 0
   switches). Now 80, held by a compile-time assert.
3. An overflow: the half part's ticks (4,096 frames x 3,250,000) wrapped
   32 bits and the thread woke every 2 ms instead of every 46. Worked in
   64 bits; the same product in the game timer capped.

**A fourth, found by the Bluetooth keyboard check (2026-12-15): a lost
alarm hung the loop.** `emu-today-bt` ended at the 30 s run limit in about
3 runs of 7. The crash readout added for it (`rt::alarm_note`) showed match
1 still at the scheduler's deadline, already past, its interrupt enabled
and no status recorded. The alarm wrote the match before it enabled the
interrupt, and a match met while its interrupt is off sets no status: the
deadline went by unrecorded, and the loop's own, 0.9 ms later, was never
armed over it. The old code reported a missed deadline to its caller, whose
second try could be missed the same way. Now `OsTimer::alarm_surely` clears
the old status, enables first, then writes the match and moves it on (20
us, 40, 80) until it is ahead of the counter, so an interrupt always
comes; the wait loop writes its deadline again right before it idles,
unless the match was met already. The emulator met it often because its
timer can fire a tick early; on the X51v the window is a few bus cycles,
which a device that runs for days would still find.

**Proven by `cargo xtask emu-today-sound`** (in the emulator suite): the
OS plays a 20 s FLAC chirp (400 Hz rising 40 Hz a second, made and
round-trip tested against our own decoder in xtask) from the card and its
loop is held busy 2 s mid-song. The speaker's recording must rise the
whole way with no repeat and no quiet stretch over 40 ms, the log must
show the thread's refills and no lap; built without the thread
(`RP_TODAY_SOUND_THREAD=0`) the same check must show the fault. 2026-12-14:
with the thread 20 parts refilled through the hold, the chirp unbroken;
without it the sound replayed from the ring twice. (A WAV first: the
256 KB song cache holds only 1.5 s of uncompressed sound, against about
16 s of a 128 kbps MP3, so the check uses a compressed song as the cache
is sized for.)

## M1b-3: the headset on the sound thread, as built (2026-12-14)

The same safety net for a Bluetooth headset. Rule 0: Windows Mobile sent
A2DP from its Bluetooth stack's own threads, each with its locks, and a
stalled shell still starved it when the stack waited on the UI's
messages; Android's audio flinger owns its output thread outright.
Ours keeps the loop as the headset's one feeder and lets the thread step
in only when the loop has left it half its lead unfed, so nothing about
how the stream is started, paused, turned or handed to a game changed.

- **Bluetooth's state behind its own lock** (`sound::bt`, a second
  `ShellShared`). The loop takes it only around Bluetooth's work: its
  pass, Wi-Fi's word with it, the headset's chime, the music's pass, the
  game hand-over; **never across a card read** (`card_asked` takes it
  only for the music word itself, so a 750 ms song-details read leaves
  the headset to the thread). The thread only **tries** the lock
  (`ShellShared::try_with`, `ShellMutex::try_lock`: the user looked up
  in the scheduler, no wait), so the parts' lock and Bluetooth's can be
  taken in either order without a deadlock.
- **The thread's look** (`headset_rescue`, every 40 ms while a song
  streams): when the stream's pace owes half its lead (75-150 ms of
  sound, `music_lead`), it reads the radio's answers first (the sends'
  credits come back in them), keeping what they ask of the OS (input,
  events) in a small queue the loop's next Bluetooth pass handles as if
  just read, then sends the blocks due from the song cache, never the
  card. A song's end is the loop's (gapless changes stay in one place).
- **Proven by `cargo xtask emu-today-hs-sound`**: the image (built with
  `RP_TODAY_SOUND_TEST=2`) switches the emulator's radio on, searches,
  pairs the first headset on the fixed PINs, streams the chirp to it and
  holds its loop 2 s; with the thread the stream never falls behind its
  lead and the thread's blocks are counted, built without it the stream
  falls the hold's 2 s behind.

## Apps: warm, frozen, saved (2026-12-13)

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
   code) compressed with our LZ4 (`lib/lz4`) into a frozen pool; its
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

## M2: storage's worker, as built (2026-12-14)

Rule 0: Windows CE's storage manager read on the caller's thread under
the volume's lock (a slow read held the UI); Linux reads ahead from a
kernel thread that competes with everything. Ours (`shell/today/src/storage.rs`):

- **The loop stays the card's owner and lends it at each sleep** to a
  worker less urgent than itself (95, the kernel's new
  `shell_background_ok` band: below the shell, above idle), taking it
  back on waking. None of the loop's ~180 card uses changed.
- **Deadline-aware pieces:** the worker starts a piece only when its own
  measured time for one (the longest lately, decaying an eighth a piece)
  fits before the loop's wake, and reads 8 KB pieces where the loop reads
  32 KB: os-0030's card took up to 41 ms for 32 KB on the X51v (the
  emulator under 0.3 ms), so a piece must fit in the sleep between two
  frames of a movement.
- **The loop reads for itself only when the player would wait** (a jump,
  or under half the cache held: what is held rides out a stall of the
  loop; a quarter, 1.3 s of the check's song, ran the speaker dry 720 ms
  under its 2 s hold), or with no worker. A piece put off for time also
  shrinks the worker's estimate an eighth, so one slow piece (a first
  mount, a preemption) can't keep every later sleep too short.
- **The loop's sleep is a nap** (`rt::sleep_until`'s idle hook): the
  shell's thread waits in the scheduler until its deadline or any
  interrupt, so the less urgent worker runs. Before, the loop idled the CPU
  inside its own thread and to the scheduler never slept: the check's
  3,897 lends read nothing. It naps only when a thread is ready to use the
  time; the idle thread, if it ever runs under a nap, hands the CPU
  straight back (its one page can't take the shell's interrupts), and a
  shell thread about to block wakes the napping shell first.
- **Parked before a game, and frozen as a group** (the kernel's
  `HELPERS` process, the scheduler's Game Mode freeze): the park stops
  each at a clean point; the freeze makes a late one harmless. The
  emulator found the race: the worker said parked, the loop (more
  urgent) took the CPU before the worker blocked, and the worker, still
  ready, ran on its frozen stack as the game's threads first waited.
- Its counts in the run log (lends, pieces, takes that waited, pieces put
  off for time, wakes, wakes that found the card taken back).
- **Proven by** `emu-today-sound`: with the threads the song's card reads
  happen in the loop's sleeps (116 pieces in run 14, none before the nap).

## M3: what the background worker takes first (from os-0030's log, 2026-12-14)

The kit's slowest answers (the time from a touch to its frame) were CPU
work done inside a frame, not card reads: 458, 454 and 445 ms as the
Pages program opened (its first frame's CPU 195-211 ms), with the
carousel's page pictures drawn by the CPU in 198-238 ms each (and 57 ms
each to write) on the same frames; a program pack's read is 150-160 ms
(252 KB at ~1.6 MB/s), its load 5 ms. So M3's worker (the same band as
storage's, below the loop, preempted by it at every interrupt) takes, in
order: the page pictures' CPU drawing into their buffers (the loop only
writes the finished picture); the program pack read ahead from the card
the moment a press lands on an app (the tap's ~100-150 ms covers most of
it); then the program's own first-frame work where the app API allows a
frame to be shown before it's whole. Each is proven by the motion
verdict (R777) and by the "slow answer" lines falling under one frame.

**M3a, as built (2026-12-14): a page made ahead, a band a pass.** A
Weather page made again ahead while the screen is still (a look switch, a
new hour, a page given back by the radar) was drawn whole in one pass
(200-290 ms on the X51v: a touch landing then waited that long). Now its
build is a job (`PageJob`: `page_begin`, `page_step`, `page_end` in
`shell/today/src/image/pages.rs`): one 96-row band drawn **and its rows written**
each pass, so the CPU's plane holds nothing between passes and every other
use of it (the shown page made at once, Hourly's patch) can come between.
The page counts as missing meanwhile (the lent mark), so if it's wanted
the shown path makes it at once and the job is dropped. The synchronous
builds call the same three, unchanged.

**And the storage worker's nap (found by emu-today-sound, 3,897 lends and
no piece read):** the loop's sleep idled the CPU inside the shell's own
thread, so the scheduler never saw it asleep and a less urgent thread never
ran. `rt::sleep_until` now naps in the scheduler (a kernel hook,
`shell_nap`: the shell waits on an event until its deadline, and every
interrupt's return sets it), so storage's worker, and M3's next jobs, run
in the loop's sleeps.

**M3b, as built (2026-12-14): a program's file read on the press.** An
opening read the app's file only on the tap's release (154-169 KB at
~1.6 MB/s: 100 ms before its first frame could start). Now the press
itself says which program its release will open (`Shell::press_opens`,
the same choices as the release's, held together for every target on
Today and in the Start menu by the test
`a_press_predicts_exactly_the_program_its_release_opens`), and the file is
read from that moment into the program slot by storage's worker in the
loop's sleeps (`rp_today::program::PackRead`, a read that resumes where
its last piece stopped; the slot is lent with the card for each sleep,
`storage::Ahead`). The opening finishes what's left at once and logs how
much the press had read. Each piece is sized to the time free: half the
ticks left before the loop's wake at the card's measured rate (1 KB to
64 KB), because while the pen is down the loop samples it every 5 ms,
leaving ~4 ms a sleep. One reader for both paths: `read_pack` is the
same `PackRead` read whole. Since M5a each program has its own slot, so
the read goes on whatever else is open (not when that program is open,
held behind Today or warm). The Classic desktop's icons answer the same
question through its own program (`Home::press_opens`, held to its lift
by a test pressing every 6th pixel). Not covered: the hardware app
buttons (they open on the key's first event, there is no press to read
in). Rule 0: Windows Mobile read an
app on the release; Android and iOS keep processes warm or prewarm what a
model predicts; ours reads on the one moment the next app is certain, in
time that was idle, into the slot the opening uses anyway (no second
buffer, no guess).

**M3b changed (R1189, 2026-12-26): the press's read goes straight into the
program's own memory.** Since O5 P5 a program has no slot: its file went
into a buffer of 352 KiB, held for good and used for under a second an
opening, then was laid out in pages the kernel gave it. The buffer is gone.
`rp_today::program::Coming` is a program part way in: the first piece holds
the headers, so its memory is made then, and every piece after is copied to
where it will run. The tap reads what is left and moves the addresses.

- **A press is a guess.** Its memory comes only from what is free over the
  1 MiB always left free; no kept app and no picture is moved for it. With
  too little free it reads nothing ahead, and the tap makes room as before.
- **Given back** when the stylus slides off, is let go without opening it,
  or presses another program; when a game starts; when the card was out;
  and first of all when an opening or a program called by the shell (TLS,
  the music decoders) needs the room.
- **Never run half laid:** the pages are mapped for the shell alone, and
  there is no entry until the file is whole and its addresses moved. A
  piece a fault ended is never gone on with; the tap starts over.
- **The pieces come through Game Mode's 64 KB buffer**, idle outside a
  game's start: a card command costs its start-up whatever its length, so
  short pieces would have made an opening with no press slower.
- **The build holds each app to its own size** (`userimg::TAKES`): the
  buffer was what stopped the largest from growing, by chance.

Shown so far: PC tests (`rp_today::program`), the pages compared with the
PE reader's own. Not yet run on the emulator or the X51v; whether an opening
is as fast is for the X51v's log to say, by the sum of its line's two times
(the read's now holds the laying too, which the second held before).

**M3c, as built (2026-12-17): background drawing cut to a slice (O12c).**
Kit os-0042's card log (`local/cardlog/os-0042-0001.txt`): a Weather page
made ahead while still drew a 96-row band a pass, 14 ms of CPU and 8 ms
written (page 0: 98 ms drawn and 58 ms written over 7 passes), so a touch
landing in a pass waited up to 22 ms for its frame. Each pass now draws only
as many rows as fit a 4 ms slice (`rp_today::SLICE_TICKS`, a quarter of a
refresh) at the rows' measured cost (`row_cost`: up at once, down an eighth
a piece, per page), at least 8 rows; a page's first band, nothing measured
yet, is drawn whole and measured. The page's key still folds whole bands, so
the check that compares it is unchanged; each piece is the page's own patch
(`page_patch`), proven pixel for pixel the same as whole bands on all three
pages (`a_page_made_in_pieces_is_the_page_made_in_bands`). The recorder
takes each piece as it is drawn, as LegacySync replays it. *Why a slice in
the loop and not a thread:* the CPU's drawing reads the picture store, which
the loop changes (pictures freed, frozen, put back); a worker thread drawing
beside it would need that store locked across a band, so the loop would wait
on the lock instead of the band. The slice bounds a touch's wait the same (4
ms), with nothing shared and no lock, and the compiler still proves it. Rule
0: Windows Mobile and Android's idle handlers run a background item whole
whatever it costs; ours sizes each piece to the time measured for it. *Card
reads by class (O12b, 2026-12-17):* storage's worker now counts its turns by
class (a program's file, a song, the card log: how many, the time in all,
the longest), said at each program's start (`storage: the worker's turns
since the last program, by class`), M2's.

## M4a: the pen's thread, as built (2026-12-14)

emu-happy found a tap lost: Settings' Done, pressed and lifted inside the
loop's 200 ms of work on a new wallpaper, was never seen (the loop sampled
the pen only between its passes), so Settings stayed on the Wallpaper page
and the check's next tap picked another wallpaper. On the X51v the same
loses any quick tap during a long pass (an app's opening, 450 ms in
os-0030). It belongs in M4: input is a service the loop's work must not
starve.

Rule 0: Windows CE sampled the touch screen in its driver's interrupt
thread, above the apps, into a queue the UI read; Linux's touch drivers
use a threaded interrupt handler the same way; our loop polled the pen
itself. Ours (`shell/today/src/image/pen.rs`): a thread more urgent than
the loop (85: below the sound's 80) samples the pen at the rate the filter
was proven at (every 5 ms while it's down) into a 64-sample queue (320 ms
of a busy loop; past that the newest moves are dropped, never a press or a
lift); the loop drains one a pass through the same filter, each with its
own time, and comes straight back while samples wait. A busy loop answers
a tap late; it never loses one. Idle costs nothing: with the loop asleep
and the pen up the thread waits untimed (the loop's wake, which a pen
interrupt brings, wakes it); only while the loop is busy does it look at
the pen line every 5 ms (one register read). The touch controller is
shared with the battery gauge (its auxiliary inputs) under one lock, and
its chip select and pen line are the thread's own pins
(`rp_drv_pxa_gpio::OwnPin`, `rt::take_gpio_pin`: single accesses of the set,
clear and level registers, which never race the loop's GPIO owner). Parked
with the sound and storage before a game; the run log's touch summary
counts its samples, dropped moves and the most held for a busy loop.

## M4b: the radios behind a busy loop, as built (2026-12-14)

M4's line was "Bluetooth sound unbroken through app loads (R765)": the
sound thread already keeps the headset fed through a held loop (M1b-3,
`emu-today-hs-sound`), reading the radio's answers itself and queuing what
they ask of the loop. What was left, found by reading every radio path:

- **A station** (R763, the Wi-Fi's internet radio): the sound thread's
  speaker and headset rescues skipped it, so a long pass ran its sound dry.
  Now they feed the player from the bytes the Wi-Fi's pass already
  received (`rescue_feed`: the station's 16 KiB, a second of a 128 kbit/s
  stream, through an app's 450 ms opening), never the network; a station
  that stopped is still the loop's to say. Not covered by an emulator
  check (the emulator has no Wi-Fi): host-built and reasoned, proven on
  the X51v with the kit.
- **A controller's input and every other Bluetooth answer**: no thread,
  Claude's call. The radio's UART runs with RTS/CTS flow control, so a
  busy loop holds the radio's bytes in the radio, never loses them; and a
  thread that read them earlier would only queue them for the loop's next
  pass, the same moment the loop reads them now. A thread there buys
  nothing a measurement could show.
- **The Wi-Fi link itself**: likewise the loop's. Its packets wait in the
  chip and TCP paces itself; what must not wait (the station's sound) is
  covered above.

## M5a, M5b: a slot each, kept warm, as built (2026-12-14)

**Rule 0.** Windows Mobile never closed an app (its X hid it) and ran
out of memory for it; Windows Phone 7.5 kept the last few suspended and
tombstoned the rest; Android and iOS keep processes cached and kill the
least recent under pressure. Each of those chooses *which* apps to keep
because an app is tens of megabytes. Ours are 90-250 KB, and there are
nine programs: the budget above ("a warm pool of about 4 MB") holds every
one of them. So nothing is chosen by recency at all:

- **M5a, a slot each:** the image carves one `SLOT` (320 KiB) per
  program, 2.8 MiB of the pool (26.8 of 60.8 MB used before, the rest
  given back to the kernel's frames, 8,214 free on os-0030's log, about
  7,570 now). A program is read into its own slot and laid out there, so
  opening one never overwrites another. (Since O5 P5 a program has pages
  of its own instead, and since R1189 no buffer.) M3b's read on the press goes into
  the pressed program's slot whatever else is open (before, only with
  nothing open). A fault in any slot names it: "app slot 3 + 0x1f40".
  In Game Mode the slots are frozen with the rest of the shell's RAM; an
  unused one is zeros, which the freeze keeps for nothing.
- **M5b, kept warm:** a program left (Today, another app) keeps its
  object in its slot, nothing of it running (`shell/core/src/warm.rs`).
  Opened again, it carries on where it was, with no card read, no layout
  and no first frame rebuilt, when nothing it saw has moved: no fault, no
  question of its unanswered, the same day, all its pictures still there,
  and an intent it takes (`Program::reopen`, by default only a plain
  opening; a "new note" or "this settings page" opens it fresh unless the
  app takes that itself). It is then told the settings as they are now.
  Anything else opens it fresh, as before, so a warm opening is never
  wrong, only faster. Logged: "program: Calendar back warm in N us".
- **Every app takes its own openings warm:** the ring turns to the page
  a carousel card names (the busiest opening of all), Notes starts Today's
  new note, Settings goes to Wallpaper or Sounds, Wireless to the tab its
  row names, and every app with settings to its settings page (Settings >
  YOUR APPS). A host test holds each to what a fresh opening for the same
  intent draws, in both looks (`a_warm_program_opened_for_something_draws_what_a_fresh_one_does`,
  in `cargo xtask ci`; a ring that didn't turn fails it). emu-happy counts
  an opening by "read in" or "back warm" alike.
- **Pressure is the picture store, not RAM:** each program asks for
  pictures under an owner of its own (16 + its number). When the open
  program finds no free slot, it takes one from a warm program
  (`Pics::alloc`, never the shell's or its own), and that program is
  marked (`Pics::lost`): it opens fresh next time. The ring page held
  behind Today and a warm ring page share the ring's slot, so loading the
  faces lets a warm ring page go.
- **Frozen and saved, where the pressure really is (M5c):** program
  memory never runs short (a slot each), so freezing a program's slot
  would free nothing anyone asks for. What does run short is the picture
  store: a warm program losing a picture opened fresh (its covers read
  from the card and decoded again). See "M5c" below.

M4a's first emulator run found its boot order wrong (the controller put
in after the pen's lock attached, which refuses it: a crash at every
boot); `pen::start` now takes the controller, so the order can't be
wrong again.

Tests: `a_program_left_is_kept_warm_and_opens_again_where_it_was` and
`an_intent_it_doesn_t_take_or_a_new_day_opens_it_fresh` (rp-shell),
`a_full_store_takes_a_warm_program_s_picture_and_says_so` (rp-draw).

## M5c: frozen pictures, as built (2026-12-14)

**Rule 0.** Windows Mobile's apps redrew whatever they lost; Android and
iOS drop a cached app's bitmaps under pressure and the app decodes them
again; zRAM and iOS's compressor keep whole pages compressed in RAM. Here
a warm program loses nothing but pictures (its memory has its own slot),
so the frozen tier is for pictures:

- **Frozen** (`drivers/draw/src/frozen.rs`): when the open program needs
  a picture slot a warm program holds, that picture is compressed with
  LZ4 (`lib/lz4`, 16 KiB blocks; a piece that doesn't shrink is kept raw)
  into the frozen store before the slot is reused (`Pics::alloc_in`).
- **Thawed under its own handle:** opened again, the program's pictures
  go back into their own slots under their own generations
  (`Pics::thaw`, from `Shell::take_warm`), so its handles draw again and
  a renderer's copy kept by the handle shows the same pixels; a program
  holding one of those slots now has its picture frozen in turn. A
  slot's generations only count up from the highest it has issued
  (`Slot::top`), so a key never names two pictures
  (`no_key_names_two_pictures`). Only a picture that can't be kept marks
  the program lost: then it opens fresh, the saved tier (its state
  restored, as every app already does).
- **Sized from the numbers:** one store of program pictures, 4.4 MB of
  the pool (the worst case, every other program's pictures frozen at
  once, would be 8 times that, more than the pool holds); LZ4 keeps the
  glass and icons at a fraction, so it holds two or three programs' whole
  sets, and when it's full the program frozen longest ago gives way. Its
  unused part is zeros, which Game Mode keeps for nothing. Each warm
  opening logs the pictures frozen, put back and refused and the bytes
  held.
- **Not to a card yet (R788), by measurement:** the card tier would take
  what this store refuses; the run log's refusals say when one would
  help, and until then no card write is spent (a boost, never a need).

Tests (rp-draw): `a_taken_picture_comes_back_under_its_own_handle`,
`no_key_names_two_pictures`, `a_full_frozen_store_lets_the_oldest_go`,
`no_room_is_lost_and_a_program_let_go_takes_its_frozen_pictures`,
`the_frozen_store_keeps_pictures_exactly`; the first three each fail
with the bug they guard put back (mutation checked).

## Paging to a card (2026-12-14)

This reverses part of ADR-0005 ("Swap to SD: too slow and wears the
card"), so it's built as an amendment to ADR-0005 and ADR-0011, on
approval. Rule 0, the findings: Windows Mobile never paged data to storage
(only code, re-read from its image); Linux swaps 4 KB pages wherever they
fall, the pattern that is slowest on an SD card and wears it most; Android
and iOS keep anonymous memory in compressed RAM and kill apps rather than
swap to flash. Ours, a third tier under ADR-0011's two:

1. Clean pages (program code, pictures read from the card) are dropped
   and read again, as now.
2. Idle apps' pages are compressed in RAM (ADR-0011), as now.
3. **New:** when compressed RAM itself runs short and a card (SD or CF)
   is in, the coldest compressed pages go to one swap file on it,
   **already compressed** (2-3x fewer bytes than raw pages) and written
   **as a log in large sequential runs** (the one write pattern SD and CF
   handle fast and with the least wear), never page by page. A page faults
   back in from the file and is decompressed; the file's space is
   reclaimed log-wise. Never the foreground app, the shell, sound or a
   game (Game Mode's RAM stays resident), and never a card that isn't
   there: with the OS on flash and no card, tiers 1 and 2 only (storage
   follows the install). A card pulled out with pages on it: those apps
   are closed cleanly, nothing else.
4. **A boost, never a need** (2026-12-14): the OS is sized, built and
   tested to multitask fully on RAM alone (tiers 1-2); a card found at
   start is measured and only then used, so more apps stay alive in the
   background with their place kept (M5's "saved"); none waits for a card,
   and a card pulled leaves the OS as if it had never been there.
5. **CF first, SD as the fallback** (2026-12-14): a CF card is a small
   disk with its own controller (wear spread over spare space, small
   repeated writes handled well), most SD cards a camera's minimal one; so
   the swap file goes on CF whenever one is in, on SD only when it's the
   only card, unless the CF card is measured too slow to help (an app
   brought back in over about a second), logged when it happens.
6. Wear and speed are measured, not assumed: the card's sequential write
   rate and the bytes written per day are logged; the file is sized from
   free space and capped.

Step: with M5 (apps kept warm, frozen or saved), whose "saved" is this
tier; R788.

### As built (2026-12-15, K10)

What the tier pages is what a warm program loses: its frozen pictures
(M5c), already LZ4-compressed. Rule 0 again, at the build: Linux writes a
page out at the moment memory runs short, so making room waits on the
card; ours **writes behind**:

- **Copied while idle** (`Frozen::copy_step`, from the loop's long sleeps
  with nothing moving, `frozen_idle` in rp-today): the oldest frozen blob
  not yet on the card, one step at a time, end to end into a log over the
  swap file. A step is sized from the card's measured write rate to about
  8 ms (`FROZEN_STEP_MS`: SD about 16 KiB, a slow CF card less), so a
  touch landing in one waits a few milliseconds at most; the rate is
  re-measured on every step.
- **Room made for free** (`Frozen::release_one`, from `Pics::freeze_out`):
  when the store is full, a blob already copied gives up its RAM before
  any program is let go; nothing is written at that moment. Never the
  program being thawed (`Pics::thawing`).
- **Read back before a warm open** (`Frozen::bring_back`, from the
  program's opening, `frozen_bring_back`): its blobs kept only on the card
  come back into the store, other programs' card copies giving up their
  RAM for the room, so `Pics::thaw` stays in RAM.
- **Never a missing picture:** a blob whose log space was written over,
  a failed write, or a card gone marks its owner gone
  (`Frozen::take_gone`), and the program opens fresh (its state restored,
  as every app does).
- **The file** (`swapfile::open_frozen`, `RPSYS/FROZEN.SWP`, 16 MiB) is
  found or made the first time anything is frozen, on the CF card when one
  is in, else the SD card (the rule, as Game Mode's), apart from Game
  Mode's file (each game writes over that one). It is made with `stage`
  and `commit`: a run of clusters linked with nothing written into it (the
  tier reads only what it wrote), in milliseconds instead of the ~5 s
  zeros would take.
- **Logged:** the file found or made (card, block, time); each warm
  opening's pictures read back; a failed write turning the tier off.

Tests: rp-draw `a_picture_on_the_card_gives_up_its_ram_and_comes_back_exact`,
`a_picture_lost_on_the_card_opens_its_program_fresh` (written over, and
the card pulled), `no_card_no_card_tier`, `a_big_blob_goes_over_several_steps`;
rp-today `the_frozen_swap_is_made_with_nothing_written_into_it`. Proven on
the X51v when a run opens enough programs to fill the store (its log's
"frozen:" lines).

## Steps

As built: M1a (kernel-mode preemption, ba4fe476, the emulator's "THREADS
kernel preempted"); M1b-1 (the song cache, 40b0aaf0: the decoder served
from RAM only, the card read ahead in 32 KB pieces); M1b-2 (the sound
thread, the speaker's safety net: `emu-today-sound`); M1b-3 (the
headset on it: `emu-today-hs-sound`); M2 (storage's worker in the loop's
sleeps). Next M3.

**2026-12-15, on the X51v and the host:** M5's warm switch proven on the
device (every Start program opened twice by the motion replay: each back
warm in about 1 ms, local/runs/os-0036-m5-replay.txt). M2's card log no
longer waits for the card's programming in the loop's sleeps (R795,
baa58b81: sent, polled, settled before any other use of the card). M3's
Reveal: the shell's damage list folded everything into one rectangle when
full, so with the engine busy the glide drew its whole window (283,000 px
a frame); it now merges only touching or cheapest pieces (a0eafd38, host:
20-55 K px a frame). M4's emulator proof now loads an app's file off the
card mid-song (93f895be).

**2026-12-15 morning, on the X51v and in the emulator:** M2: the shell's
card reads multi-block runs by DMA (the loader's self-test first; writes
stay programmed I/O; Game Mode borrows the channel from the frozen shell),
and storage's worker never starts a read while the card programs a card
log sector (it polls and gives the sleep back): program files open in
19-48 ms on the device, from ~100-120 ms (b2ad6ded). M4 in the emulator:
an app's whole file read off the card mid-song, the speaker 0 ms behind
and the headset 25 ms, the same in every run once the emulator's clock no
longer followed the PC's (R793, `-icount sleep=off`). M5c on the device:
pictures frozen and put back with the store cut to 96 KiB (the paging
test), every program back warm in 1-10 ms; the card tier not set up in
that run (K10, its idle passes now logged). M3: the motion verdict still
fails; what each failure was and what was done is on the roadmap's K9.

**2026-12-15 midday, on the X51v (unattended, the speaker at level 22):**
- **M1, proven:** os-0037-sound-1 played song 0 for 10 s through a 2 s held loop with the speaker's ring never lapped (0 ms behind, 0 frames skipped); smoke-grade's M1 check PASS. The headset's half waits for the A50.
- **M2, working:** storage's worker took 2,025-2,575 lends a 10 s run, 1,500-2,200 song pieces in them, the longest take 0.5 ms.
- **K10 (paging), proven:** os-0037-paging-10 copied, released and read back 9 pictures off the CF card; every program came back warm (see ROADMAP K10). Two starvations were found on the way: the card tier never got a sleep longer than its step while music woke the loop every 4 ms (3b0de33d: it now steps on still passes too, one each 40 ms), and the paging test never ran short of room again, so nothing was released (1f7589b3).
- **M4, not yet:** Music's file, asked during play, read 0 bytes in every run (os-0037-sound-1..6). Every lend that saw the read had under 2 ms left (the most 952 us) because the loop's wait was 1 ms: a 2D frame was still in the engine at each pass, and frames came about 5 a second. The 12 ms pause given to a waiting read under music (8954b7cc) never applied, since the engine's branch comes first. os-0037-sound-7 counts the engine's job at every waiting pass. It found the engine never idle (the 3D area's aside copy waiting for its line 1,641 passes, copies 340, 2D 106), and each wait was 1 ms although the service had said when it next wanted a look. The loop now waits to that time, up to 16 ms (668b0da5).
- **M4, proven:** os-0037-sound-8 read Music's whole file (187,904 bytes) while the song played through a 2 s held loop, the ring never lapping; every smoke-grade sound check PASS (M1 and M4 among them).

| Step | What | Proves itself by |
|---|---|---|
| M1 | The sound thread: the speaker's and the headset's streams decoded from a RAM prefetch, woken by the DMA, the card read ahead by the loop for now | os-0030's longest gap (836 ms) gone: the card log's "speaker's longest gap" under one ring part with an app opening and song details read during play (R776) |
| M2 | The storage server (the SD card, CF or flash, whichever the OS is installed on: storage follows the install): one owner, the deadline queue, the prefetch moved into it | Song details and app loads never delay sound or a frame; card reads logged by class |
| M3 | The background worker with the frame's cut-off: song details, covers, page pictures, app loading moved off the frame | The motion verdict passing (R777): no movement under 60 under the finger |
| M4 | The radios' threads | Bluetooth sound unbroken through app loads (R765) |
| M5 | Services behind any app; apps kept warm, frozen or saved by the budget above, with prediction | The music and the radio keep playing through every app; a switch back to a recent app logged under one frame |

Each step names ADR-0010 (the threads) and ADR-0007 (the interrupts) in
its commits; the kernel's rules aren't changed, only used by the shell.

## The task switcher (R479; design 2026-12-16, being built)

**Where it stands (2026-12-16):** in the build, in both looks; not yet run on
the X51v, so no frame rate is claimed.

| Part | In the code |
|---|---|
| The way in: OPEN APPS in the pull-down, only with an app open | `shell/core/src/shade.rs`, `apps_key` |
| Order, motion, stylus, D-pad, opening and closing | `shell/core/src/switcher.rs` |
| The cards' pictures and their 3D scene | `shell/today/src/image/cards.rs` |
| Classic's Running Programs (C10) | `apps/classic/src/running.rs`, told by `Home::running`, answering `Reply::Stop` (a desktop's alone: from an app it does nothing) |
| Its movements in the unattended replay | `xtask/src/lookcheck.rs`, the end of `motion_recording` |

A picture is taken as anything first covers the app (the pull-down, a menu,
Home), while the screen still shows it clean; its cost is in the run log
("switcher: app n's picture taken in"). A card whose picture went, or was taken
in the look or glass before, is drawn again behind Today while it is still: the
kept app draws one frame of itself unseen (`Shell::kept_frame`: not opened, no
event reaches it), halved as any other card, one a pass ("app n's card drawn
behind Today in"). Left to do: that waits for Today, so a look switched inside
an app shows old cards until Today has been up a moment, and a lost picture is
a plain colored card till then.

A screen recording shows the switcher too: each frame is its quads as set, 11
bytes a card (`rp_capture::cards`, event `CARDS`), and each picture is one byte
where the replay can halve its own screen, its pixels only where it can't (taken
before the recording began, or behind Today), read out once the switcher shows
it. Found by that replay's test: the core doesn't darken an opaque picture on a
plain textured quad, so the cards behind wouldn't have dimmed on the X51v; they
are set as the ring's are now ("projected", flat).

**Decided already, so no new pick:** Modern shows the open apps as a stack of
cards (ui.md, idea 5; 2026-12-10, R664), Classic a glass list, WM5's Running
Programs modernized (C10, voted 2026-12-04). Mock-ups A and D of
`xtask/src/switcher_mockups.rs` (`RP_PREVIEW_ONLY=r664`).

**What others do (findings):** WM5 hid running programs in Settings > Memory,
names only. Android and iOS keep a compressed picture of each task, decoded as
the switcher opens. Vista's Flip 3D drew live windows, each one redrawn.

**Ours:**
- **What is listed:** the app open now and every warm one (`warm.rs`), the last
  left first. The ring's pages aren't apps and aren't listed.
- **A card's picture** is the screen as the app was left, halved by the 2700G
  from the buffer already shown, as the carousel's faces are (`Ring`): no app
  is woken, no redraw, nothing decoded. An app whose picture went (a game, low
  memory) shows its icon and name on glass.
- **The scene** is the ring's renderer with the open apps as its cards: its
  springs, focus glow and finger rules are proven, and the two are never up at
  once, so they share the scene's memory.
- **The way in:** a row in the shade (a tap on the status bar; Up from its
  keys by the D-pad), in both looks. No button gets a new job (I9 A). The row
  shows only with an app open.
- **In it** (as built to kit 21; the user turned the directions round on 2026-12-26, see "The
  pick"): left and right (finger or D-pad) go through the cards; a tap or Enter opens the one
  in front where it was; a flick up, or the right softkey, closes it (`drop_warm`, its memory
  given back); the left softkey leaves. Classic: the list with Stop and Stop All, by stylus
  and D-pad.
- **Why it beats them:** the picture costs one 2D halving as an app is left,
  and opening the switcher wakes and decodes nothing, so its first frame is a
  scene the core already draws.
- **Proof before it counts as built:** host tests for the order, the close and
  the D-pad's walk; both looks' previews by eye; the X51v's motion verdict for
  a drag through the cards (60 under the finger, 30 the floor); the memory
  given back by a close, from the log.

### A quicker way in (kit 22; the question, 2026-12-26; built, not yet run on the X51v)

From the test of kit 21. This reopens I9 (interaction.md), picked A (the
status bar only). Shown:
[mockups/app-switch-sheet.png](mockups/app-switch-sheet.png) and
[mockups/app-switch.webp](mockups/app-switch.webp).

**The pick (2026-12-26, R1197):**. Taken as the choices drawn as ours: C (the
swipe up from the bar, and Home held) and 1 (a quick flick goes to Today). With
the directions: [mockups/app-switch-2.webp](mockups/app-switch-2.webp). In the
stack:

**Changed 2026-12-27 (R1245, pick A):** any stroke up from the bar opens the
open apps, slow or fast; a second one, or Home, goes to Today. Brought back
down before it lifts, it goes back into the app. Where the table below says a
flick goes to Today, read the second stroke.

| Input | Does |
|---|---|
| A drag down, up | Through the cards, one scrub, the front card with the stylus pixel for pixel: down to the older ones (it goes under the bottom bar), up back to the newer. A flick runs on and settles on a card |
| A drag left or right | The front card goes with the stylus and closes on that side; let go early, it comes back |
| Which of the two | Chosen once a stroke, by its first clear direction, so a slanted scrub closes nothing |
| The stroke that opened the stack | Only opens it; the next one scrubs |
| D-pad | Up and Down as the drag, the center opens. Left and Right do nothing, so a wrong press closes nothing |
| Softkeys | Back, and Close for the card in front |

The pull-down's way in is the same stack with the same rules. Classic's list
stays as it is. Down for the older and how far a flick runs are Claude's
call: a card can only leave the way it isn't covered, and the older ones
stand behind and above; the user sees both in the mock-up. Where the text
below says otherwise, this table holds.

**As built (2026-12-26, `shell/core/src/switcher.rs`).** The calls below are
Claude's:

| What | How |
|---|---|
| Up from the bar, in an app | Past the 28 px slop, straight up more than across, the app's window shrinks into its card: its foot goes a pixel for a pixel of the stylus, 88 px in all, a third as far past that. It starts from where the stylus is then, so nothing jumps |
| Let go slowly | It stays in the stack. Under half the way (its speed counted in), back into the app |
| Let go at 1,000 px/s or more | Today fades in as the card flies on up, 0.3 s in all, as in the mock-up. The fade is the display's own mixer, a register a refresh. The card moves in the picture that fades: one 2D copy of itself up and a strip of what it lay on, drawn once by the 3D core as the stylus lifts (`services/graphics/src/fly.rs`). It keeps its size (the mock-up's shrinks by an eighth: scaling it would be a 3D render a refresh, which no fading plane may run beside, ADR-0034 amendment P). What Today's kept picture lacks is drawn after, or as the stylus comes down |
| The front card's glow | None while the stroke lifts it; it comes 167 to 300 ms after, as in the mock-up |
| Why 1,000 | His recorded strokes (`drivers/touch-cal/tests/data`): of 44 up or down the screen 28 lift at that or more and 16 slower. None of them is a stroke up from the bar, so it is a first value. Every lift is logged with its speed, to fit it better |
| From Today, a ring page, Weather | The stack comes forward by itself. The orb's own drag stays the ring's. It stays whatever the speed; a second stroke up the bar goes to Today |
| No app open | On Today nothing; from a ring page or Weather, Today |
| Home held 500 ms | The stack over Today. On Today the press lifts the ring as before, and it gives way; with no app open it stays. Counted from the button's own press |
| Classic | Running Programs, as the stroke lifts |
| A keyboard's Alt+Tab | In an app, the one used before it (it went to Today); in the stack, the next card |
| The first frame | The front card is the screen's whole copy, halved only once the stack has gone (halving held that frame 19 to 29 ms). Today isn't drawn under the stack at all (42 ms of it in kit 21) |

The app is left as the stroke passes the slop, not on the lift as proposed below:
going back opens it from its kept state, as the pull-down's Back does. The bars
go with the card in 16 steps (`shell/core/src/bar_mix.rs`): the app's words out
by half the way, the switcher's in from there, over one background mixed of the
two; the words both have (Start, Back) stay. Today comes back from its kept
picture after the stack too (kit 21 drew all of it, 42 ms). After a flick too
short for all 16 steps they go on in the picture that fades, a step a refresh, as
the pick was on 2026-12-26 (the whole swipe's picture): the same drawing, in the
renderer's back picture, no memory more (`Service::fade_draw`). The run log's
"switcher: Today in" line has the refreshes, the longest time between two and the
bars' own time.

**What others do (findings):**

| System | The way in | Worth taking, or not |
|---|---|---|
| iPhone | Swipe up from the bottom edge and hold in the middle: the open apps; with a Home button, press it twice ([Apple](https://support.apple.com/118408)). Sideways along the edge goes to the next app ([iOS 14 guide](https://support.apple.com/en-asia/guide/iphone/iph1a1f981ad/14.0/ios)) | One stroke, the app under the finger. But it must stop and wait to tell the list from Home |
| Android | The same stroke; a pause is found from the finger's speed, with a 300 ms timer as the fallback, 36 dp at least from the app ([MotionPauseDetector](https://android.googlesource.com/platform/packages/apps/Launcher3/+/refs/heads/main/quickstep/src/com/android/quickstep/util/MotionPauseDetector.java), [its sizes](https://android.googlesource.com/platform/packages/apps/Launcher3/+/refs/heads/main/quickstep/res/values/dimens.xml)) | The same wait |
| webOS | A flick up, or a tap, on a touch strip under the screen makes the app a card; a card thrown up closes ([Palm Pixi manual](https://www.manualslib.com/manual/360788/Palm-Pixi.html?page=36)) | Ours closes a card the same way. The strip is hardware the X51v lacks |
| Windows Phone 7.5 | Back held: the last five as cards ([Microsoft, 2011](https://blogs.windows.com/windowsexperience/2011/07/08/navigation-improvements-coming-in-mango/)) | A held key needs no stylus. The X51v has no Back key |
| Pocket PC | Dell's Switcher Bar on the Axim X5, a tapped list of names ([Dell](https://camera.manualsonline.com/manuals/mfg/dell/axim_x5.html?p=31)); HP's Tasks key held ([HP](https://www.manualslib.com/manual/72022/Hp-560-Series.html?page=29)) | A held key was already how a Pocket PC did it |
| SPB Mobile Shell | A Task Manager to open; the shell itself by a drag down from the top bar ([review](https://www.windowscentral.com/review-spb-mobile-shell)). No switching stroke found in what we read | Nothing to take |

**Ours, proposed:**

- **The stroke.** From the bottom bar (y 600 to 640), up past the measured
  28 px slop (R841). The card's foot stays level with the stylus: the whole
  shrink is 88 px of travel, 0.4 inch on
  the 3.7 inch screen, and a pull past it moves it a third as far.
- **No wait.** Where the stroke ends is read from its speed as it lifts (the
  64 ms fit the ring uses), so nothing has to be held still: slow stays in the
  stack, a flick is the question 2, less than half way goes back into the app.
  The speed that parts a flick from a slow lift must be fitted to the recorded
  strokes, not guessed.
- **Home held, about half a second.** Home still acts on the press, so a
  short press is not a millisecond slower; held on, the stack comes forward
  over Today. Pressed on Today it opens the ring, so there the ring has to
  give way to the stack: to be settled in the build. The times come from the
  key tracker (`keytrack.rs`), which keeps each change with its own time.
- **Why it wins:** the picture is the screen already shown, so no app is
  asked for one and nothing is decoded; no pause to wait out; and there is a
  way in with no stylus out.

**What the bar's strokes do now (read in the code, 2026-12-26):**

| Where | Now | With the stroke |
|---|---|---|
| Modern, in an app | Softkeys act on the lift, so a stroke off them does nothing. There is no orb. The page is sent the moves, without a press | Free to take; the page no longer sees those moves |
| Today and the ring's pages | A stroke up from the orb (x 220 to 260) lifts the ring | Stays. From the rest of the bar: the stack comes forward |
| Keyboard up | Its keys end above the bar; its button is in the bar and acts on the lift | The same stroke works. The card shows the keys, as leaving by Home does |
| A menu, the pull-down, the volume sheet or a notice up | They take the touch first | Stays theirs |
| Full-screen film | Takes every touch (`whole_input`) | Stays |
| Game Mode | The game owns the screen | Left out |
| Classic | The shell's bars; under them its own list | On the lift, Running Programs. No cards and no drag |
| D-pad | Left and right through the stack, the center opens, Home leaves | Up and Down through it; the rest stays |
| A keyboard's Esc | **Does nothing in the stack:** `hwkeys::back` sees Today under it | To be fixed in the build: it leaves the stack |
| A keyboard's Alt+Tab | Between Today and the last app, never app to app | To be looked at with this |

**What the first frame needs.** The scene can't open today until the app's
picture is halved, and that has taken a median 19 ms and at most 29 ms on the
X51v (147 pictures in its card logs): more than a 60 Hz frame. So:

1. The pen down on the bar copies the shown screen with the one 2D command
   that leaving an app uses already (`keep_rows`). A tap frees it again.
2. The front card is drawn from that whole copy, and halved only once
   nothing moves. It is also the sharper picture for a card near full size.
3. The app is left only on the lift, so going back into it costs nothing.
4. The bars' words change once, fading, not each frame.
5. An app with a layer of its own up (a film) can't share the screen with the
   3D scene (`LayerAnd3d`): the layer has to be folded in first.

**60 a second isn't there yet.** On the X51v kit 21 (os-slim's k21.txt,
2026-12-26) opened the stack four times: 56, 28, 19 and 28 ms a frame on
average (6, 177, 54 and 36 frames), the longest 81 to 99 ms. The nine older
card logs that have it (today-0134 to 0158, up to 2026-12-17) say 23 to 31
ms, the longest 46 to 98. One cause is found: the rain on Today went on being
drawn under the cards, unseen, in 48 of the 72 slow answers with the stack
up (`sky_live` held it for
the ring, K9, but not for the stack; 7389abfae, R1192, ends that, not in kit 21). The opening
is another: Today was drawn again behind the first frame in 42 ms of CPU, and
the picture halved. These and the frames' own cost have to be fixed with
this, and shown by an X51v log. Of the frames' own cost, one part is found by
reading the code (2026-12-26): the front card's glow stayed on for a whole
drag, and the 3D core draws it in full though its middle, 120,320 of its
173,261 pixels, is clear and under the card. Now only its rim is drawn, and it
fades as the stack moves off the card instead of popping. What that gains on
the X51v isn't measured. The copy's own time at the pen down, and a
full-size card's render, are not measured yet.
