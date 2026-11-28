# R433: a wall first seen costs nothing in play; the monsters' thinks take turns

The owner, 2026-11-28, after run 432b: "i dont want this to be a chase I
want you to do all of the planning and thinking here and now and just come
up with a fix ... think and figure out the best fix that will work before
testing anything". The goal stands: 30-40 fps on average, no frame under
20 fps (50 ms).

ADR-0039 (the port layer and the ports). No device run was made for this
sheet: it is worked from run 432b's log and samples
(`local/half-life/run432b/`), the code, and the emulator.

## What is measured (run 432b, [r431-hitches.md](r431-hitches.md))

1. **The fight's first frames** (578, 579, 620, 621, 700: 181-358 ms).
   Sampled whole: frame 578 is 72.6% the card's `read`, frame 579 63.8%,
   frame 620 60.9% with another 13.6% in `RP_TexPlace` and its copy to
   the chip. Not the monsters' route searches, as the log beside them
   suggested: wall textures first seen as the owner walked into the
   fight, read from the card's `tex-pvrtc.bin`.
2. **Why a 43 KiB read took over 100 ms** (proven in the code): the C
   library's `fread` was its small one, a byte at a time through a
   512-byte buffer, so every sector of a texture was its own card command
   (86 for a 256 x 256 texture, about 1.2 ms each). The samples show it:
   `fread`, `getc_unlocked`, `__bufio_get` under `read`.
3. **The crowd's own worst frames** (141, 143 ms): the server's traces.
   The monsters' think budget (R318, 10 ms a frame) was overrun in 292
   frames, by up to 73 ms. Proven in the code: a due monster was put off
   only once the budget was spent, in the edicts' order, so the
   low-numbered monsters took each frame's budget; and one put off three
   frames thought whatever the frame had cost, so those that waited came
   due together.
4. **The save's queue** drained one sector a frame (in the sheet above).

## What others do (findings, not the answer)

- **picolibc's default** is the small `fread`/`fwrite` (its `fast-bufio`
  option is off): made for microcontrollers reading a serial port.
  Every desktop C library reads a large request straight into the
  caller's memory.
- **Dell's driver, ref_gl, every GL game:** a texture is uploaded when
  first drawn. On a PC that is a copy from RAM; ours comes from the card.
  Today's engines stream textures ahead of need, or load a level's set
  with the level.
- **Quake, GoldSrc, Xash:** every think runs in the frame it is due.
  Today's engines give AI a time slice a frame and serve the
  longest-waiting first.

## Ours (built)

1. **The C library's large reads and writes go straight to their place**
   (`ports/libc/picolibc.h`, `__FAST_BUFIO`). A texture read in play is
   one read call (the emulator: 43,680 bytes in one). This is the class:
   every `fread` and `fwrite` of 512 bytes or more in every port.
2. **A map's wall textures are placed while it loads**
   (`r_emit.c` `RP_TexWarm`, called from `RP_EmitNewMap` beside R428's
   model levels): every texture a face of the map draws that is on the
   card as PVRTC, most-used first, into the pool. In play a wall first
   seen is there already: no card read, no copy. The pool is filled no
   further than walking the whole map would fill it and never into its
   last two pages (the menu's picture borrows those). c2a5f: 81 textures,
   868-920 KiB of the pool's 2,048 KiB above the ring; c2a5g 996 KiB,
   c1a0 955 KiB (worked from the maps and the pack on the PC). What does
   not fit, textures not on the card, and everything after a pool or chip
   reset are placed when first drawn, as before, now with the fast read.
   `-rpnowarm`: none placed in the load.
3. **The monsters' thinks take turns, oldest first** (`sv_phys.c`
   `RP_ThinkFrame`, `SV_RunThink`). Before a frame's physics the monsters
   due are counted; the oldest-due of them, as many as 10 ms holds at the
   thinks' running average cost, have this frame's turn. The others wait.
   Nobody is forced: the oldest is always served, so none starves, and a
   frame's thinks stop at 20 ms whatever they are. A monster moves and
   animates by the time since its last think (the game's own way), so a
   late think covers the same ground. The report line now names the
   longest single think and its monster, and the longest wait.
   `-rpnothinkbudget`: the engine's way.
4. **The save's queue gets a turn every 11 ms** (in the sheet above).

What changes for the player: a map's load is about a second longer. In a
crowd a monster may react some tenths of a second later than before.
Nothing drawn or heard changes.

## Emulator checks (rp-v0.35.0, c2a5f)

| Check | Result |
|---|---|
| The load's placing (`+rp_emit 2`) | 81 textures from the card (868 KiB), 0 left, in 1.15 s of the emulator's time |
| A texture read after the emulator's chip resets | one read call for the whole texture (43,680, 10,912, 2,720 bytes) |
| The thinks' turns, the walk with a test budget of 150 us (`-rpthinkturns -rpthinkus 150`) | 3,653 thinks put off, 1 to 3 turns a frame of 17-23 due, the longest wait 11 frames once settled; the run ended as it should, the game's files untouched |
| Two forced autosaves with the fast `fwrite` and the 11 ms turn | all 4,289 game files the same byte for byte; the first save's 1,819 sectors on the card in 8.4 s (before: still queued at the second save); 0 writes refused |

The emulator's chip model resets every few frames on this kit's drawing,
which loses the textures each time: so it shows the placing and the
reads, not a play without them. Its times are the PC's. In the walk a
single alien slave's think took 24-39 ms of the emulator's time: a long
single think exists there, and the X51v's report line will say whether it
does in the owner's play.

## What this does not remove

- **The 2700G's render hangs and reset** (frames 3935-4113 of 432b, up
  to 469 ms): the chip, not the processor. After a reset the view's
  textures are read again (now about 5 ms each, not 60-110).
- **The many frames of 50-90 ms in the crowd** (897 sampled, 66 ms on
  average): no one part. By kind: the server's physics and traces 23%,
  drawing the world 18%, drawing models 12% and their bones 5%, float
  and copy helpers 11%, the clock and the wait for the chip 8%, the
  game's own code 4%, sound 4%. The turns bound the thinks' share; the
  rest is the crowd's cost itself.
- **A model's skin first drawn** (`RP_StudioSkin`, 16 ms in frame 700)
  and **a sound's first read** (94 opens in play): from RAM and from the
  card as before.

## What would overturn this

- A played run still showing `read` in the samples of the frames where
  new walls come into view, or "read in play: 14" lines in play without
  a chip or pool reset before them: the placing missed textures.
- The pool filling in play (a pool reset counted): the load placed more
  than the map's play needed room for.
- The think line still showing frames far over 20 ms: a single think is
  that long (the line now names it), and the cost is inside one think,
  not in how many run.
- Monsters visibly standing about: the turns are too few for the crowd.

## Run 433a (X51v, 2026-11-28): the owner's crowd play with kit 433a

Log and samples: `local/half-life/run433a/`.

| | 431b | 432b | 433a |
|---|---|---|---|
| Average fps | 18.2 | 23.2 | 22.6 |
| Frames | 4,250 | 5,250 | 5,250 |
| Over 50 ms | 1,801 | 1,454 | 1,504 |
| Over 100 ms | 314 | 62 | 52 |
| The slowest frame | 1,151 ms | 469 ms | 234 ms |

The plays differ run to run; the average and the count over 50 ms did not
move.

- **Wall textures:** 81 placed in the load in 0.29 s; no read of the
  texture file in play (432b: the fight's first frames). The frames of
  216-358 ms as the fight starts are gone; that stretch's worst is 154
  ms, a frame of the server's traces.
- **The thinks' turns:** the longest wait 3 frames, 359 thinks put off
  (432b: 2,877). But the frames over the budget are single thinks: one
  alien slave's think took 84 ms, 54 ms, 50 ms, 24 ms (a grunt's 21 ms).
  The cost is inside one think, which turns cannot split. The log has
  slaves' Chase Enemy with up to 330 trial walks at one start; and a
  think's `Move` (the walk along the route, with its own detour search
  when blocked) runs outside the search window, which is switched on
  only inside `MaintainSchedule` (read in the code, not yet measured).
- **The save:** 191 ms by its stages (129, 22, 40); its frame 234 ms.
  The queue: 897 sectors on the card in 17 s, 0 refused.
- **The 2700G:** 20 render hangs, no reset; frames 4091-4094 (144-204
  ms) are render hangs.
- **Five frames of 145-218 ms at 72-77 s** are 35-44% float helpers
  under the engine's bone maths and hit-box hulls: traces against
  monsters' hit boxes in bursts (0-3 a frame on average).
- **The many frames of 50-90 ms:** 879 sampled, 69 ms on average, as in
  432b.

## R434: the whole think under the search's budget (after run 433a, no device run)

The owner, 2026-11-28: "Yes, no test yet". ADR-0039.

**Measured (433a):** one alien slave's think of 84, 54 and 50 ms.

**Proven in the code:** R432's window for route searches was open only
inside `MaintainSchedule`. A monster's think does route work in three more
places, all outside it, each run whole:

- `Move`, when the look ahead finds the way blocked: the detour search
  (`FTriangulate`: eight attempts of two trial walks);
- the route built again when that detour fails (`FRefreshRoute`, with its
  own straight walk and detour search);
- the enemy check's route refresh in `RunAI`, and `AdvanceRoute`'s.

A slave blocked by other slaves does the first two at every think: the
blocked chase run 431b showed.

**Others:** Valve's own note in `Move`: "If this fails, it should be
because of some dynamic entity blocking this guy ... we should wait and
time out"; the SDK waits only for a moving blocker and searches whole for
the rest. Today's engines slice path queries per frame wherever they are
asked from.

**Ours (built):** the think itself opens the search's budget
(`MonsterThink`: over `RunAI` and over `Move`); `MaintainSchedule`'s is a
part of it, with one floor of six steps a think. A search that stops in
`Move` is not a failure: the monster stands (it was blocked) and the search
goes on at its next think from the walk it stopped in, as the schedule's
do. `Move`'s look ahead (200 units at most: the monster's own next step)
is never stopped. Also: the turns' pass over every edict (1.1% of 433a's
slow frames) now walks a list of the monsters, made again every 16 frames.

**What changes for the player:** a monster blocked in a crowd may stand a
moment longer before it finds its way round.

**Emulator (rp-v0.35.0, the walk on c2a5f):**

| Check | Before | Now |
|---|---|---|
| The longest single think (alien slave), same walk, same test budget | 24.6, 39.8, 38.6 ms | 12.1, 15.2, 12.0, 9.6 ms |
| Searches forced to stop every 12 steps (`-rpsearchsteps 12`) | | 218 stopped inside a walk in 500 frames, 95 walks gone on with, 165 answered from the kept ones; 0 remembered steps differing; the run ended as it should |
| The game's files | | all 4,289 the same byte for byte |

The emulator's times are the PC's: the X51v's report line (`rp-think:
R433 ... the longest one think`) says what a think costs there.

**What would overturn this:** the X51v's line still naming single thinks
of 40 ms and more (route work somewhere still outside, or a think's cost
that is not route work); monsters standing blocked for seconds in a
crowd (six steps a think is too few when the frame's time is always
spent).

**Not built:** the hit-box trace bursts (five frames of 145-218 ms in
433a); the crowd's frames of 50-90 ms (no one part); the 2700G's render
hangs.
