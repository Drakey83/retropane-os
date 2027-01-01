# The standby clock in 8 colors on the X51v, (2026-12-31): two runs found a fault, two after it was mended

- **Unit:** an X51v, docked, nobody there. RetroPane OS from RAM, nothing installed.
- **Image:** `clocksoak-636e91550.bin` (sha256 `5266d6b553dc806d`), the same file that had passed
  `cargo xtask emu-clocksoak`. Every saving on.
- **What it does:** the clock comes up, the panel goes to its 8 colors, a touch's way back to every
  color, the light off and on, the screen off and on, the states cut in on each other; then the loader.

| | Run 1 | Run 2 |
|---|---|---|
| Rounds in 12 minutes | 7 | 7 |
| To 8 colors, back to every color | 39, 39 | **0, 0** |
| Lines saying BAD | 0 | **1: `panel: BAD left on: Found { supplies: 0, more: 0, ..}`** |
| Log lost | 0 bytes | 0 bytes |
| Battery, its first and last readings | 39.2, 34.8 C | 35.0, 32.7 C |
| Back at the loader by itself | yes, 750 s | yes, 750 s |

## What went wrong, a fault of ours

**Run 1 ended with the screen off, and the OS went back to the loader without giving the panel its
supplies again.** Its last lines say so: `board bits put back as found: 14=0000`, `14=0008` in every run
before. Run 2 found the panel off, took that for a strange board, and left it alone: no 8 colors, and by
the supplies the screen was dark for all of it, and at the loader before and after (nobody was there to
see). In use the same would follow a restart or a way back to the loader made with the screen off.

**The PC's check had shown it:** the same line stands in its log of this very file, and the check didn't
read it. Its last picture was right because the emulator shows a picture without a panel's supplies.

Mended the same night, both ends: the way out brings the panel up first, and a start that finds every
supply off brings it up in the usual order (some on and some off is still left alone). The soak now
always ends with the screen off, and its check fails unless `14=0008` is there.

## Mended, twice in a row on the X51v (the same night)

`clocksoak-993b55f63.bin` (sha256 `9244668c7b0ab153`), passed by the PC's check first, then run 3 (the
panel found off, as run 2 left it) and run 4 (after a run that ended with the screen off):

| | Run 3 | Run 4 |
|---|---|---|
| Rounds; to 8 colors and back | 7; 39, 39 | 7; 39, 39 |
| Lines saying BAD; log lost | 0; 0 bytes | 0; 0 bytes |
| The end | `panel: brought up for what comes next`, `14=0008` | the same |
| Battery, first and last | 37.2, 33.6 C | 33.6, 32.2 C |
| Movements with a frame under 30 a second, the worst | 10, 247 ms | 11, 200 ms |

By the log the panel comes up both ways; no one has looked at it yet. The slow frames are still there.

## What run 1 does show

The switch works by itself on the X51v each way, every time it was asked for: that is the log's word.
**Nobody looked at the screen,** so the look (white and whole letters, no wrong colors on the way back) is
still owed (R1495), and so is what the clock draws with every saving on (R136): docked, the meter doesn't read it.

**Not passed: motion.** 8 movements in run 1 and 13 in run 2 had a frame under 30 a second, the worst 155
and 203 ms between two frames. This run cuts the clock's coming and going short 40 to 300 ms in, faster
than a hand does. Whether an ordinary touch meets it isn't known: to be read in the log of the battery
visit's step 1, where the clock comes and goes once in peace.
