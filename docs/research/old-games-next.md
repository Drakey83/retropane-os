# Old Windows Mobile games and programs: where it stands, and what comes next

Paused 2026-12-30 for the drivers and the battery. This page is the place to
start again. Each line's full story is its row in
[reminders.md](../reminders.md); the layer's rules are in
[ADR-0043](../adr/0043-running-windows-mobile-programs.md).

## How it stands

The X51v's last test (games6, 2026-12-30): Half-Life opens; Duke Nukem 3D,
Quake 3, Pocket Cube and Solterra start and draw. None of the installed
programs worked, and the test looked much like the one before it.

Written after that test and **not in any build for the X51v**:

| What | How far it is shown |
|---|---|
| A program that calls a function we don't have is told so and goes on | PC tests only; not tried with the programs |
| A jump by Windows Mobile's old slot address (UC Browser) | the same |
| A setup library that breaks no longer ends the start (Opera 10) | the same |
| A small starter gives way to the program it starts (Opera 9.5) | the same |
| `FindFirstFlashCard`, `FindNextFlashCard`, `CoCreateGuid` | the same |
| A game's whole recorded time in its video (R1486) | see "The checks" |
| The frame counter in the video (R1487); it no longer flashes while recording (R1477) | see "The checks" |

## Before anything is loaded again

1. Each thing below is tried first with the very same files that failed, and
   what still fails is said before the test, not found in it.
2. Speed is measured on the X51v. The emulator said a recording costs 5%;
   the X51v said 25 to 35%.

## The list, in this order

**First: what was reported from the last test**

1. **Installed programs** (R1478, R1483, R1464, R1467). Run the nine again:
   `target/hf/his9.sh` (its first line waits for an old job: take it out).
   - Scrabble: runs, but its picture stays black. Its own 480x640 bitmap is
     never drawn in: find what it waits for.
   - DragonBall: still on its first picture at 30 s, reading; run it longer.
   - UC Browser, Opera 9.5, Opera 10, Google Maps 2 and 4, Torrent: the fixes
     above. Skyfire opened and took taps.
   - Two installers called damaged: Opera 9.5 build 1938, VPMobileGLES.
   - Elecont Weather needs COM; AppZone ends with 1.
2. **Buttons** (R1484, R1485).
   - One page that changes the buttons of any old game, kept by game. The
     place in the code is `key()` in `personality/ce/host/src/device.rs`.
     Its look: at least three pictures from the real pages, to be picked.
   - Duke Nukem 3D gets buttons to begin with: its own file has Fire on Ctrl,
     Open on Space, Jump on A, Crouch on Z.
   - Solterra: it does look for the four front buttons (0xC1 to 0xC4) and
     the middle one, and has a "button configuration" page. See in the
     emulator whether they reach it in play.
3. **Recording's cost** (R1477, R1472): Pocket Cube lost 17.7 s of 50, Duke a
   quarter. The aim is next to nothing: the Axim only notes, LegacySync does
   the work. Reading the picture back for the tape is the large part.
4. **Settings and saves of games on the CF card** (R1479, R1445): kept on the
   SD card, laid over the game's folder. Quake 3's sound is off at each start
   because its settings file can't be written.
5. **Quake 3's speed and its stuttering sound** (R1480): 19 to 45 pictures a
   second with stops of 0.4 to 1.5 s. A run without a recording comes first.
6. **Duke Nukem 3D's speed** (R1461): 10 to 13 pictures a second; Windows
   Mobile is much faster. The picture is copied by the processor.
7. **Pocket Cube's own count says more than ours** (R1481).
8. **Classic's icons went and came back** (R1482): the log has "list: refused
   for room" and "Classic loaded" at about 2,775 s and again 100 s later.

**Then: to be picked, each with its pictures**

- The remapping page (above).
- How a sideways game's video looks (R1456); the choices are drawn, C
  recommended.
- Half-Life's touch keys: shown before the suit too, and how strong.
- The sunrise under our own games: too strong or too weak (R1459).
- A game never played: its large picture. No choices drawn yet.
- A Trash can on Classic (R1475).
- Did the screen still shake as a game starts?

**Then: the rest**

- Games page: how it follows the finger (R1463). File Explorer's four looks
  (R1476). Classic's Programs list edge (R1458), folders there (R1474).
- Starting a recording inside a game (R1451); a stalled card write (R1460);
  Hexen's status bar (R1471); one page of memory lost at the first end (R1473).
- Kinds of program the layer refuses (R1454), common controls (R1455),
  `GetThreadContext` (R1457), POWDER (R1453), what 3D isn't drawn (R1350,
  R1354).
- Toward 30 pictures a second, never faster than the game meant (R1441,
  R1442).
- The three write tests on the new SD card, then the loader that leaves the
  CF card alone (R1444, R1445): both need the owner's yes.
- A full `cargo xtask ci` before any push: it was not run on this work.

## Limits to know

- The layer has 512 KB and is full. A new part needs room made first.
- An emulator build of the layer (`RP_CE_MODEL=1`) is never for the X51v, and
  an X51v build freezes 3D games in the emulator.
- The loader on the X51v's card is an old one that may write to both cards.
  Nothing is written until the safe loader is in: `target/hf/games-load6.sh`.

## The checks

- The layer's tests on the PC: 175 passed, 5 left out as ever.
- The X51v's build of the layer: 517,364 bytes loaded, all 512 KB laid out.
- The 2026-12-30 recording (Duke, Pocket Cube, Solterra) made into a video
  again: 392 s, where the installed LegacySync gave 349. The 43 s are the
  games' dark starts, which it used to cut. The desktop standing still after
  Pocket Cube is real: its clock goes on.
- The counter in a video: tests only. It needs a new recording, made by a new
  build on the X51v **and** the new LegacySync on the PC (`target/hf/look/legacysync-new/`, by `target/hf/install.sh`);
  the installed one can't read the new recordings. Neither is installed.
- Still to see: a game's start is black in the video. What the X51v shows
  meanwhile isn't known; if it is our own screen, the video should have it.
- The emulator's build with all of this is made (2026-12-30 18:03,
  `target/hf/xt-emu.exe` and `target/emu/`): the nine programs can be run in
  it at once. None has been yet.
