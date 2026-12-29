# The 2700G asleep on a still screen (R659, ADR-0031)

**Status:** written 2026-12-25 (`shell/today/src/image/still.rs`), **off in
every normal build** (`RP_STILL_SLEEP=1` builds it in). It goes on by default
once the X51v has shown what it saves, how long the way back takes, and that
the memory stops refusing (two of five tries in the first parts run). Shown
so far: host tests of the picture's move and of the sleep's order; it has
run neither in the emulator nor in the OS on the X51v (there the parts run
put the memory to sleep 20 of 20 times with a read first, 25 mA less).

**What Windows Mobile does (a finding):** a background thread sleeps ten
seconds at a time and, if nothing is pending, puts the chip's local memory in
self-refresh and its clock on the slow display PLL (2700g.md "The local
memory's sleep").

**Ours:** the shell knows when it is done; it needs no timer to guess.

1. **Where:** the loop's one sleep (`cost::sleep_until`, shell/today), on the
   way in, only when the screen is still and nothing is queued for the 2D
   engine or the 3D core. A radio or a timer waking the processor does not
   wake the chip.
2. **The picture on the chip:** the memory can sleep only if the shown screen
   lies below `0xB0000`: screen 0. When a movement ends on screen 1, the
   changed rectangles go into screen 0 by the 2D engine (~5 ms for a whole
   screen, G20) and it is flipped to, once, before the first sleep. The
   picture is the same, so nothing is seen.
3. **Overlays:** a film (video plane) or the cursor shown keeps it awake
   (`memsleep::sleep` refuses).
4. **Waking:** before the first access to the chip after a touch, a key or a
   due frame. **The rule: the way back must fit in the frame it wakes for**;
   if the X51v's worst is over 1 ms, the nap waits for a longer still time
   instead, so no movement starts late.
5. **Everything that touches the chip goes through one owner.** The register
   bus is held by `memsleep::Asleep` meanwhile, so code that would touch it
   does not compile. The crash path calls `memsleep::rescue` first. The game
   hand-over and the return to the loader wake it.

**Open, for the X51v:** the saving in mA; the worst time each way; whether
the core PLL can stop too (Windows Mobile leaves it running: more to win, at
the price of its relock); whether the 149.50 MHz rung's timing (ADR-0035)
comes back as it was, since Windows Mobile only ever slept from 99.67.

## As built

- **The chip sleeps exactly as long as the loop does**: down just before the
  loop's sleep, up right after it, before any code of the next pass. So the
  processor's writes past `0xB0000` (the wallpaper store, glyphs) always come
  after the wake, with nothing to add at each of them. The price: a wake that
  draws nothing (a radio's, a timer's) wakes the chip too. The log counts the
  sleeps; if they are many and short on the X51v, the wake moves to the first
  use.
- **Only sleeps of 50 ms or more**, with the screen still
  (`player::LOG_STILL`: no movement, touch, frame, commit or engine work).
- **Screen 0 shown:** `Mbx2dRenderer::rest_on_screen_0` copies the last
  frame's changes into it and flips; that sleep is taken awake and the next
  one asleep.
- **The film's thread** has its own handle on the chip, outside the user in
  5. It uses it only with a film open, and the video plane is lent to it from
  before that until after, so a lent plane keeps the chip awake.
- **A crash** wakes it first (`still::rescue`, in the crash path that puts
  the clocks back). The game hand-over and the return to the loader are code
  of a pass: the chip is awake there already.
- **One refusal and it stays awake until the next start**, with a `BAD` line
  saying what the chip answered. Every minute a line gives the sleeps, their
  time, the longest both ways and the writes that had to be made again.

**The other users of the sleeping memory (kit 21's code, read 2026-12-25):**
the round corners, the lyrics' letter sets and Radar's bands are all written
by the shell's own pass, through the one owner, so never during a sleep, and
the memory keeps them (self-refresh). The one other handle is the film's.

**The check: `cargo xtask emu-still`** (written 2026-12-25). The emulator's
chip answers while asleep, so a screenshot proves nothing there. The check's
build (`RP_STILL_SLEEP=2`) closes the chip's whole window in the page table
from asleep to awake (`diag::close_2700g`): any thread or interrupt that
touches it stops with its address in the log. It also sums the shown picture
and a 256 KB piece of the sleeping memory before and after each sleep (all of
it every 62), and the picture across the move to screen 0. Parts: a touch on
purpose that must be stopped; Today, a touch, a song with rolling lyrics, two
apps; then the Radar and Videos walks on the same build. The same build on
the X51v says whether its memory really keeps its contents, which the
emulator can't. Not for measuring mA: the sums take longer than the sleep's
two ways.

**With a song playing** (found 2026-12-26 by this check: no sleep at all from
a song's first note, over any page). The loop woke every 4 ms to feed the
song, and the chip sleeps only through a wait of 50 ms. The speaker's ring
holds 743 ms, so with a card's song on it, the ring nearly full, Music not in
front and nothing drawn for 100 ms, the loop now sleeps as with no song
(`naps::song_rides`). Music's own pages (lyrics, meters), a Bluetooth headset,
a station and a film are fed as before, so with those the chip still stays
awake. No figure on the X51v yet.

**Open besides the X51v's figures:** a watchdog reset with the chip asleep.
The loader and Windows Mobile then start with the 2700G as the reset left it;
whether the reset reaches the chip is to be read before this goes on by
default.
