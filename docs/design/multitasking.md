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
2. **The card has one owner**, the card server thread, with a queue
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

## Steps

| Step | What | Proves itself by |
|---|---|---|
| M1 | The sound thread: the speaker's and the headset's streams decoded from a RAM prefetch, woken by the DMA, the card read ahead by the loop for now | os-0030's longest gap (836 ms) gone: the card log's "speaker's longest gap" under one ring part with an app opening and song details read during play (R776) |
| M2 | The card server: one owner, the deadline queue, the prefetch moved into it | Song details and app loads never delay sound or a frame; card reads logged by class |
| M3 | The background worker with the frame's cut-off: song details, covers, page pictures, app loading moved off the frame | The motion verdict passing (R777): no movement under 60 under the finger |
| M4 | The radios' threads | Bluetooth sound unbroken through app loads (R765) |
| M5 | Services behind any app; a second live app priced | The music and the radio keep playing through every app and screen |

Each step names ADR-0010 (the threads) and ADR-0007 (the interrupts) in
its commits; the kernel's rules aren't changed, only used by the shell.
