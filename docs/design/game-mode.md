# Game Mode: the brief and first thoughts

**Status: brief recorded (2026-11-01); sheet A approved 2026-11-07
(alternative 3); design B drafted ([game-mode-b.md](game-mode-b.md)), for
approval.** Kept here so it isn't forgotten.
Per the brief itself, no code, ADR, roadmap or other doc changes until
the design is approved. Deliverables when the work
starts: A, a one-page alternatives sheet; B, the full design document
(both defined below). Reminder R173 brings it up when the process model
is designed.

## The brief (2026-11-01)

The brief, in short:

- **One kernel, two profiles.** The full OS and Game Mode are user-space
  profiles over the same resident kernel and drivers: no kernel or driver
  reload, no panel power cycle, no card remount. Rebooting into a separate
  game image (option 1) is rejected, also as a first step or a fallback; the
  alternatives sheet lists it with the reason.
- **Nothing lost.** Open apps, documents, saves and the session are there on
  the way back. Where the RAM budget can't keep an app's whole memory, the
  design says so, gives the cost and proposes the closest way; no app is
  ended in silence.
- **Fast.** Under 2 seconds each way, measured on the device; a game's own
  loading is counted apart. Services can be stopped or suspended quickly from
  the start, the return state sits in a small reserved part of RAM, and no
  switch waits on a full sync of the card.
- **Only what a game doesn't need stops:** the shell, the compositor's
  effects, background services, animations. Kept: the kernel, the 2700G
  driver, display, input, audio, SD and the file system, save handling, and
  for old games the CE personality and libGLES_CL. The game alone has the
  display, input and audio.
- **Memory is the point:** as much of the 64 MB as can be had goes to the
  game. The design holds a budget in measured numbers: kernel and drivers,
  the full OS's services, what is freed, the reserve for the return state
  (and what it buys), what the game gets, and any service that can't be freed
  cleanly, with the reason.
- **Failures come back too:** a game that crashes, hangs or is closed by force
  returns to the full OS with its state and the saves whole (watchdog,
  timeout, clean-up).
- **One way in and out** for native GLES ports and old programs alike.

Deliverables, each approved before any code: **A**, a one-page alternatives
sheet in plain English first (at least three, with "do nothing" and the
rejected reboot; for each the original way, the modern way, why ours wins and
the measurement that would overturn it); **B**, the full design (the kernel
and user-space split, each service's life, how the return state is kept and
its cost, the steps in and out with their times, what the drivers share, the
memory budget, the way back after a failure, the tests). The tests include at
least: the time in and out, the RAM freed, the session whole after return, a
game crash, a native port and an old program.

Conflicts with an ADR, a driver or the no-loss rule are put up for a decision,
never settled by changing the rule in silence. If speed, no loss and the most
RAM can't all be had at once in 64 MB, the design says which gives way and by
how much.

## The later decision (2026-11-01)

The saved state may go to internal flash, and to the SD card where it doesn't
fit; Game Mode may need a card to work in full. A switch of 45 seconds to a
minute is too long; about 15 seconds before and after a game is a fair price
for the best frame rate.

So the brief's "under 2 s" holds where nothing has to be written out, and
a transition may take **up to ~15 s each way** when saving app state frees
more RAM for the game. State that won't fit in internal flash goes to the
SD card; Game Mode's full-RAM tier requires one.

## First thoughts (Claude, 2026-11-01; for the design, not decisions)

- **Fits the OS as built.** One kernel, resident drivers, the graphics
  service and the 2700G driver shared: exactly how today's image works.
  Option 1 (reboot into a game image) would cost both no-loss and speed
  on this hardware; rejected, as the brief says.
- **Where the RAM comes from.** Most of what Full Mode holds and can be
  freed fast is caches, not state: today's measurements are the picture
  store ~1.4 MB, the icon pack's file ~1.5 MB, the page pictures, the
  wallpaper copies, the 2D engine's caches (glyph atlases 512 KiB,
  pictures 256 KiB, areas). Dropped on entry and rebuilt on return, they
  lose nothing. The design measures each (the brief: numbers, not
  guesses).
- **The tension, named.** Real app state can't be freed without being
  kept somewhere. Our own apps can each write a small "hibernate" record
  (milliseconds). Unmodified legacy WinMo programs can't: kept resident
  (frozen, never killed) or their whole memory written out (to internal
  flash if it fits, else SD, the decision above): ~30 MB at 2-5 MB/s is
  ~6-15 s each way, to be measured on this X51v's card and flash first.
  Internal flash is slower to write than SD and wears, so it suits the
  small records best.
- **The return must be fast.** Today rebuilding the Today screen's
  pictures alone takes ~1.5 s (70-130 ms a picture): the return needs the
  snapshot start already planned (R153), the shell's own state restored
  rather than recomputed.
- **Crash safety needs isolation.** A game that crashes must not take
  the OS with it: the game in its own protected address space, a
  watchdog and a cleanup path that returns the display, input and audio
  to Full Mode. That depends on the process model (an architectural line
  of the kernel phase), which the design will name before relying on it.
- **Graphics memory too.** The 2700G's local memory is shared by the
  shell's screens and caches and a game's textures: Game Mode frees the
  shell's (the wallpaper, both screens' worth of pictures, the atlases)
  for the game, and the design's budget counts it as well as RAM.
