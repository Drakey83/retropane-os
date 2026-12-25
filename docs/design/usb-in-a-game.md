# A USB keyboard, mouse or controller inside a game

**Status: DESIGN, 2026-12-25; no code.** The owner's rulings that day: a USB
keyboard works in a game; a device pulled out in a game can come back and
the game goes on ("do B"), its RAM taken only when a device is plugged in as
the game starts. Built after the X51v's first USB host runs (R1125).

## In plain words

If a USB device is plugged in when a game starts, the OS keeps about 20 KB
awake for USB and goes on reading the devices itself, as it does outside a
game. It passes the game the key presses, the mouse's movement and the
controller's state. Pulled out and put back, a device is set up again by the
same code that always does it. With nothing plugged in, nothing is kept.

**The catch he was told of:** a first device plugged in after the game has
started does nothing until the game ends.

## The question asked: can the USB code be a piece loaded apart?

**It can be loaded, but it should not be, for two reasons** (read in the
code, 2026-12-25; nothing run yet):

1. **Not safe.** The USB controller reads and writes RAM by itself, at any
   address its lists name. A game that can reach its registers or its lists
   could write over the sleeping OS and the kernel. The kernel checks every
   DMA a game asks for to stop exactly that (ADR-0039 rule 10), and cannot
   check lists the controller reads later. This was wrong in this page's
   first draft too, which gave the controller to the runner.
2. **Not needed.** Game Mode puts only the OS's working RAM to sleep
   (`OS_RAM_BASE`, 0xA8600000 up, `kernel/os/src/freeze.rs`). The OS image,
   its code and lists, lies below that and stays. The shell's own
   `power_held` code already runs from it ten times a second during a game.
   The USB code will be in that image as soon as USB works in Today, so a
   second copy for the game would be 58 KB or more spent twice.

## Rule 0

- **What others do:** Windows Mobile has no USB host on the X51v. Linux,
  Windows and consoles keep the whole USB system running beside the game.
- **Ours:** the code that is in memory anyway, and only its working RAM
  kept awake, only when there is a device. No second copy, no hand-over
  note, no sleep and wake of the bus, no gap at the start or the end.
- **Why it wins:** B without its 72 KB: about 20 KB from the kernel's
  reserve, and nothing from the game's heap (even the smaller choice, A,
  took 11 to 14 KB of that).

## How

1. As a game starts, the shell counts its USB devices (a hub counts). None:
   the controller is stopped and reset, as today.
2. Some: every held key is let go of, and the USB room and state (the
   driver's lists, the reports, `rp-usbhost`'s book) move to whole pages of
   their own that the kernel holds for the game's run. Nothing of it may
   point into the sleeping RAM: no shell, no run log (`log_append` only).
3. The kernel answers the controller's interrupt during the game and runs
   the same `Host::pass`. The controller's registers and pages are never
   mapped for the game.
4. Keys, movement and controller states go into a small ring on the board
   page, which the kernel already shares with a game (`BOARD_QUIT_WORD`).
   The runner reads it with its other keys. No new system call.
5. The game's end, by any way out: held keys let go of, the pages back to
   the shell's state, the OS going on with the same devices.

**What the game gets:** keys by their place on the keyboard (WASD stays
WASD on a French keyboard), the mouse's movement and buttons, a
controller's whole state, in the calls the runner already gives ports.

## The game's memory comes first

- **The heap stays the same size, with or without USB.** The kernel keeps
  1,536 KB back for a game's stacks and tables (`GAME_RESERVE`; the deepest
  stack measured is 645 KB). The 20 KB comes out of that, and the game's
  region is sized as if USB were not there. So a map that fits without a
  keyboard fits with one; the tightest today is c2a5e, 1,603 KB spare in the
  emulator (R1043).
- **Order matters:** the region is counted in whole megabytes. Taken before
  the count, 20 KB could cost the game a whole megabyte. The pages come
  from the image area's side or one block taken after the region is laid.
- **If the pages can't be had**, the game starts without USB and the log
  says so. The game is never refused or made smaller.

## Cost

| | Bytes |
|---|---|
| The OS image, beyond USB in Today itself | about 1 to 3 KB (estimate) |
| RAM in a game with a USB device | about 20 KB (docs/hw/uhc.md's room and state), from the kernel's reserve |
| RAM in a game without one | 0 |
| The game's heap | 0 in both |
| Game Mode's line (`IMAGE_TAIL`) | not moved; 496,952 bytes of room in this branch's normal image, before USB's own 58 KB or more; checked by the build |
| Time | each report's interrupt; to be measured on the X51v, a held-back frame rate would fail it |

## Not proven yet

- The interrupt taken and `Host::pass` run while a game plays (step 2).
- What it costs in frames a second: only the X51v can say.
- Whether the catch above can go: a device first plugged in during a game
  would need the 20 KB kept in every game. For the owner, once it works.

## Steps

1. `rp-usbhost`'s state movable between two rooms, with nothing pointing
   out of it: PC tests, the model checking no write to the old room.
2. The kernel's side: the pages, the interrupt, the ring. The emulator: a
   game started with a keyboard, typed at, unplugged and back, ended with a
   key held; and the heap the same to the byte with and without one.
3. The runner's side, and the calls to the ports.
4. The X51v, after R1125's own steps, the owner there: Half-Life's frame
   rate with and without a keyboard.
