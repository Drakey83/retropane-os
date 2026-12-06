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

## R435: one tick a frame, the hit-box hulls kept, the step memory's pass (no device run)

The owner, 2026-11-28: "not 'first', do all of the fixes all at once".
ADR-0039. Worked from run 433a's log and samples and the code.

### One server tick a frame

**Measured (433a):** the think report comes every 500 ticks, and came
every 25 s exactly: 20 ticks a second while the crowd drew 14 to 17
frames a second.

**Proven in the code** (`sv_main.c` `SV_RunGameFrame`, kit 106's 20 Hz
tick): `while( time owed >= a tick ) SV_Physics();`. A frame of 66 ms
runs the server's physics 1.3 times on average; the frame after one of
150 ms runs it three times; the frame after the save's 234 ms, four. A
slow frame makes the next ones slow. The think budget and the search
window are a tick's, so they doubled and tripled with it.

**Others:** the fixed tick with catch-up is every networked engine's way
(a server must not tick by a client's frames). GoldSrc itself, single
player, takes the frame's time as its tick.

**Ours:** at most one tick a frame. One tick owed: the tick as ever (50
ms, the rest stays owed). Two or more owed: one tick of all the time
owed, 0.1 s at most. At 20 frames a second and more nothing changes (the
owner's 20 Hz, 2026-11-18); below it the game keeps real time down to 10
frames a second, as before. `-rpcatchup`: the fixed ticks. The report
line counts both kinds.

### The hit-box hulls kept for a crowd

**Measured (433a):** five frames of 145-218 ms at 72-77 s, 35-44% float
helpers under `R_StudioCalcBones`, `Matrix3x4_ConcatTransforms`,
`QuaternionSlerp`, `Mod_SetStudioHullPlane`: a monster's hit-box hulls
built again and again in one frame.

**Proven in the code** (`mod_studio.c`): the engine keeps 16 entries
whose hulls share one pool of 128, and empties the whole cache when the
pool is full. At about 20 hit boxes a monster that is every seventh
monster a trace meets.

**Ours:** 32 entries, each with its own 24 hulls, the oldest written
over, emptied only at a new map. An entry answers only the exact model,
frame, sequence, angles, origin, size, controllers and blending it was
built for, as before. Cost: 104 KiB more of the engine's zeroed memory
(12,216 to 12,320 KiB). `-rpscachecheck` builds every kept answer again
and counts differences.

### The step memory's pass

`RP_StepFrame` (R432) read every edict's fields each tick: 2.1% of
433a's slow frames. Only edicts in an area list are read now (an edict
in none is clipped by nothing, and its coming and going are marked where
they happen).

### Emulator (rp-v0.35.0, c2a5f)

| Check | Result |
|---|---|
| The walk, `-rpstepcheck`, with the pass over linked edicts only | 7,971 steps asked, 0 remembered and differing |
| The tick rule in the walk | 497 ticks of the tick's length, 0 longer (the PC never owes two): the fast path is unchanged; the longer tick was not exercised |
| The game's files | all 4,289 the same byte for byte |
| The hit-box cache's check in the scripted fight | not exercised: the script asked for no hit-box hull. Read in the code only; the X51v's line "hit-box hulls N asked and M from the cache" says what it does |

### What would overturn this

- The X51v's line showing ticks "longer" in few frames while frames
  over 100 ms stay as many: the catch-up was not what made them.
- Hit-box hulls asked far more often than found in the cache: the keys
  change between traces (the cache cannot help, and the bones' cost
  itself is the lever).
- Anything in the game moving wrongly at low frame rates (a door, a
  lift, a thrown grenade): a tick of 0.1 s where the fixed 50 ms hid it.

### Found and not built (on the reminders, R436)

- The screen's pump on clock reads: 4.3% of 433a's slow frames (about
  330 chip status reads a slow frame). Reading less often while the chip
  has no frame in flight would save most of it, but it changes the
  timing of the code that watches for render hangs: the chip thread's.
- The 8-bit texture ring in fights: 246 textures rebuilt, 119 dropped
  in 433a (up to 9 ms each).
- The save's own 129 ms of building its state.
- The 2700G's render hangs (20 in 433a, frames of 144-204 ms).

## Run 435a (X51v, 2026-11-28): the owner's crowd play with kit 435a

Log and samples: `local/half-life/run435a/`.

| | 431b | 432b | 433a | 435a |
|---|---|---|---|---|
| Average fps | 18.2 | 23.2 | 22.6 | 21.6 |
| Frames | 4,250 | 5,250 | 5,250 | 5,000 |
| Over 50 ms | 1,801 | 1,454 | 1,504 | 1,819 |
| Over 100 ms | 314 | 62 | 52 | 23 |
| The slowest frame | 1,151 ms | 469 ms | 234 ms | 258 ms (the save) |
| The slowest but the save | | | 223 ms | 167 ms |

The plays differ: in 435a the fight began within the first 250 frames
(24.3 fps there; 40.0 in 433a), so more of the run is fight.

- **A single think:** 20.2 ms at most, then 11-16 ms (433a: 84, 54, 50).
  The most thinks in one tick 26 ms (433a: 84). The longest wait 13
  frames once, 1-6 otherwise.
- **Ticks:** 3,567 of the tick's length, 430 longer (two or more owed):
  one frame in nine would have run the server's physics twice or more.
- **Hit-box hulls:** 4,347 asked in the reported windows, 3,065 from the
  cache (70%); the bursts of bone maths are not among the slow frames'
  profile.
- **The save:** 166 ms by its stages (120, 23, 23); its frame 258 ms.
- **The 2700G:** 16 render hangs, no reset.
- **No texture read in play.**
- **The frames of 50 ms and more:** 932 sampled, 64 ms on average (433a:
  879, 69 ms). By kind, 433a then 435a: the server's physics and traces
  22.5% then 18.8%; drawing the world 14.4% then 18.1%; drawing models
  13.7% then 13.6%; float and copy helpers 11.2% and 11.2%; the client
  7.3% and 7.4%; the clock and the wait for the chip 7.8% then 6.8%; the
  game's code 3.5% then 5.2%; sound 3.7% then 4.2%.
- **The think budget of 10 ms** was passed in 1,372 of 3,997 ticks, by up
  to twice (the turns' stop at 20 ms): the turns are counted by the
  average think (0.06-0.66 ms), which a few thinks of 10 ms and more are
  far from.

The frames under 10 fps fell again by half. The count over 50 ms and the
average did not improve: the crowd's frame is about 64 ms, half of it
drawing.

## R437: four more costs of the crowd's frame (after run 435a, no device run)

The owner, 2026-11-28: "were not looking to hit 20 fps, we are still
wanting 30-40 fps, the slowest should only be 20 fps and the average
should be atleast 30". ADR-0039.

**Measured (435a's 932 slow frames, 64 ms on average):** the profile is
flat; nothing is over 5%. What stands out, each read in the code:

| What | Share | Ours |
|---|---|---|
| The monsters' thinks pass their 10 ms in a third of the ticks, by up to twice | up to 10 ms of those ticks | the oldest-due stop at the budget itself, the others at half of it (the turns were counted by the average think, which a few thinks of 10 ms are far from) |
| The screen's pump on clock reads (`rp_time_us` 4.5%: about 330 reads of the 2700G's status a frame) | ~3 ms a frame | with nothing of a frame in flight (`Screen::idle`), a pump every 2 ms, not every 0.2 ms; a frame handed over is pumped at 0.2 ms again from its call. `-rppumpall`: every read, as before R360 |
| The autoaim's scan of every edict slot at every weapon frame (1.6%) | ~1 ms | the aimable slots listed every 16th call, the same tests on the list |
| The HUD's and the text's pictures (12% of the frame's float adds, 18% of its divisions) | ~0.3 ms | a picture drawn whole has its corners at x, y, x + w, y + h exactly: no divisions |

**Others:** Quake-family engines poll nothing (their GPU driver has
interrupts); the SDK scans every slot (a 1998 PC reads memory fast); the
software renderer copies a HUD picture's texels directly.

**Checks:** a new test in `ports/sys` (an idle screen pumped every 2 ms,
at 0.2 ms again from a frame's call, every read with the old way); the
emulator's walk with drawing on ran as before (81 textures placed, the
same frames). The pump's effect on the 2700G's render hangs is the
X51v's to show: it reads the chip less only while the chip has nothing
to do.

**What this is expected to do, and what it is not:** about 64 ms to
about 57 ms for the crowd's frame (17-18 fps). The owner's goal needs 33
to 40 ms there. What is left after this kit, by the samples: the
server's tick about 15 ms (physics, traces, the game's code, the
packet to the client), drawing the world about 11 ms, drawing models
about 9 ms with their bones about 5 ms more, sound about 3 ms, the rest
in small parts. No no-cost change found reaches the goal; the ones that
could each trade something and are the owner's to rule on (the reminders,
R438).

## R438: three trade-offs under load (the owner's yes, 2026-11-28, no device run yet)

The owner was shown the three with their costs and answered "Yes, build
all three". ADR-0039. They act only while the frames are slow, and each
has its own way back.

| What | When | Ours | Cost (agreed) | Way back |
|---|---|---|---|---|
| The server's tick 10 times a second, not 20 | the frame's time, averaged over about eight frames, past 52 ms (under 19 fps); over when back under 42 ms | a tick waits for two ticks' time and takes 0.1 s: the same game time, half the passes over the entities (`sv_main.c` `RP_Load`, `RP_OneTick`) | a monster's move or hit shows up to 0.1 s later; a frame with a tick is longer than one without | `-rptick20` |
| The monsters' thinks: half the budget a tick (5 ms) | the same | the oldest-due think first, as R433 (`sv_phys.c` `rp_think_stop_us`) | monsters react later in a crowd | `-rpthinkfull` |
| A monster's pose every other frame | the client's frame time, averaged, past 36 ms (under 28 fps); over under 30 ms | the bones' own matrices kept an entity (32 monsters, 64 bones, 96 KiB) and joined onto this frame's place and turn: the monster moves and turns every frame, its limbs step at half the frame rate; half the monsters on even frames, half on odd; a new sequence at once (`StudioModelRenderer.cpp` `RP_Pose`) | animation at half the frame rate | `-rpbonesfull` |

`-rpnoload` turns all three off; `-rpload` holds them on (the emulator's
processor is never slow).

**Others:** networked engines keep their tick whatever a frame costs
(many clients share one server); ours is one player on one machine. The
player's own moves and shots are not the tick's and are worked every
frame as ever. Today's engines update far or crowded characters'
animation at a lower rate (Unreal's update rate optimisation), with the
root motion kept every frame: the same idea, by load here, not distance.

**Expected, not measured:** about 7 ms, up to 3 ms (less than the 5 ms
said for it alone: at 10 ticks a second the thinks' budget is already
spent half as often) and about 3 ms of a crowd frame: with R437 about
64 ms to 44-47 ms (21-23 fps) in the heaviest crowd. Still short of 33
ms there. The played run reads: the frames over 50 ms, `rp-think`'s
"R438 under load" counts and its longest wait, `rp-bones: R438`, and
the owner's eye on the monsters' animation and reactions.

## Run 438a (the X51v, 2026-11-29, played, kit 438a: R437 and R438 together)

The owner played the c2a5f crowd for 240 s at 5% volume
(`local/half-life/run438a/`, card log port-runner-0508). Each played run
is a different fight, so the runs compare roughly, not frame for frame.

| | 431b | 432b | 433a | 435a | **438a** |
|---|---|---|---|---|---|
| Average fps | 18.2 | 23.2 | 22.6 | 21.6 | **25.9** (6,000 frames in 231.6 s) |
| Frames over 50 ms | 1,801 | 1,454 | 1,504 | 1,819 | **921** |
| Frames over 100 ms | 314 | 62 | 52 | 23 | **5** |
| The slowest frame | | 469 ms | 234 ms | 258 ms | **260 ms** (the autosave; 166 ms otherwise) |
| 2700G render hangs | | | | 16 | **0** |

- The slow frames the samples hold (the first 126 s): 905 of 58 ms on
  average (435a: 932 of 64 ms).
- By 250 frames: 19.9 to 41.8 fps; 6 of the 24 windows had no frame
  over 50 ms.
- `rp-think`: 648 of 3,997 ticks under load (10 a second, half the
  budget); the longest one think 14 ms; the longest wait 43 frames.
- `rp-bones`: 2,730 poses kept and 2,863 worked in one 2,048-frame
  window, 1,113 and 1,259 in the next.
- R437 and R438 ran together: this run does not say what each gave.
- R437's HUD fast path: `RP_EmitPic` is still 8.9% of the slow frames'
  float adds; whether the path is taken there is not read yet.

Against the goal (30 fps on average, no frame under 20): the average is
25.9 and 921 frames (15%) are still under 20 fps. How the monsters'
animation and reactions looked is the owner's to say; nothing here is
a decision.

## R440: the monsters' movement after run 438a (the owner: "the moster movements didnt look as smooth")

ADR-0039. No device run yet.

**Measured (438a's log beside 435a's):** 17,470 monster thinks put off
against 2,645; the longest wait 26 to 43 ticks in four of eight reports
(435a: 1 to 13). R438 gave the thinks a quarter of 435a's time a second
(half the ticks, half the budget) while a crowd of 16 to 24 due monsters
at 0.25 to 1.1 ms each asks for about as much as 435a's whole. A monster
whose think waits stands (the client carries it on along its last step
for a second at most), then makes the ground up in one step. Half its
poses were kept a frame as well, at any distance.

**Others:** the engine thinks inside the tick; today's engines spread AI
updates over frames by a time budget (the same R433 does) and lower the
animation rate by distance or screen size, not for what is near.

**Ours (built):**

1. **The half budget is off** (`-rpthinkhalf` brings R438's back).
2. **The next tick's monster thinks begin in the frame between ticks**
   (`sv_phys.c` `RP_ThinksBetween`, under load only): the same thinks at
   the same game time the tick would give them, the oldest-due first in
   the same 10 ms budget, a frame earlier on the clock; the tick finds
   them done. As much thinking a second as before R438, and no frame
   carries a tick and all its thinks. `-rpnobetween`: inside the tick
   only.
3. **A pose is kept a frame only for a monster 768 units and more from
   the eye** (a limb's step there is under a pixel or two);
   `-rpbonesnear`: R438's way.

The tick at 10 a second under load stays: a monster thinks every 0.1 s
of game time whatever the tick, and the client draws it between its
last two thinks, so the tick's rate is not what its movement shows.

**Emulator (`-rpload`, a 2 ms budget to force put-offs):** 4,749 thinks
made in 387 frames between ticks; the longest wait 1 to 4 ticks (the
same run before: 26); poses kept only for the few far monsters.

**What it gives back:** about 3 ms of the thinks' saving and most of the
poses' 3 ms in a close fight: expected between 435a's and 438a's frame.
The played run reads the put-off count and the longest wait beside
438a's, the frames over 50 ms, and the owner's eye.

## Run 440a (the X51v, 2026-11-29, played, kit 440a: R440)

The owner played the c2a5f crowd for 240 s at 5% volume
(`local/half-life/run440a/`, card log port-runner-0509) and said of the
monsters' movement: "that looked better". This fight began in the crowd
at once (the first 250 frames 18.8 fps; 438a's were 40.9 fps), so the
averages compare roughly.

| | 435a | 438a | **440a** |
|---|---|---|---|
| Average fps | 21.6 | 25.9 | **21.6** (4,750 frames in 219.8 s) |
| Frames over 50 ms | 1,819 | 921 | **1,491** |
| Frames over 100 ms | 23 | 5 | **24** |
| The slowest frame | 258 ms | 260 ms | **205 ms** (the autosave) |
| 2700G render hangs | 16 | 0 | **1** |
| The slow frames in the samples | 932 of 64 ms | 905 of 58 ms | **958 of 60 ms** |
| The longest wait of a think | 1-13 ticks | up to 43 | **4-16** |

- By 250 frames: 13.5 to 29.7 fps.
- `rp-think`: 12,632 thinks made in 726 frames between ticks; 1,018
  ticks at 10 a second; the most thinking in one pass 20 ms. The
  put-off count (25,092) counts the passes between ticks as well and
  does not compare with 438a's.
- `rp-bones`: about half the far monsters' poses kept (2,110 of 4,325,
  then 1,676 of 3,426 a 2,048-frame window).

The movement is back by the owner's eye; the frame is back near 435a's.
Against the goal (30 fps on average, none under 20): 21.6 and 1,491
frames (31%) under 20 fps. Nothing here is a decision.
