# R430: Half-Life crowds, the collision traces (rule 0 sheet, 2026-11-27)

The owner, 2026-11-27, after run 428k showed the model detail levels don't
reach the crowd: **"R430 traces first"**. **Nothing here is built yet**;
this sheet is the plan put to him.

## What is measured

- **Run 428f** (his crowd play from 381a's start, CPU sampled, 822 slow
  frames of 71 ms on average): traces and physics 10.8% of a slow frame,
  plus their share of the float helpers. By function:
  - `RP_HullCheckQ` 2.3% itself, about 3.9% with its float helpers;
  - `RP_TraceContents` 1.6%, `SV_ClipToEntity` 1.2%, `SV_Physics` 1.2%,
    `SV_WaterLinks` 0.8%, `PM_PlayerTraceExt` about 1.4% with helpers;
  - `Mod_HullForStudio` (a monster's hit boxes made into a hull for a
    trace) 8.5% of the memory copies;
  - the server's autoaim (`CBasePlayer::AutoaimDeflection`) 1.2% itself,
    about 2% with its float helpers: every frame it looks at every
    monster and traces a line to the ones in its cone.
- **Run 428k** (his crowd play with levels, 2026-11-27), kit 80's counters:
  17-49 player-movement traces a frame, testing **129-773 entities**
  between them (6-17 entities a trace).
- **The walk down the map's hull is already tuned.** Kits 61 and 109 and
  R358 settle the planes by compare and by cooked integers (66-416
  sloped nodes a frame by the integers, 10-152 by the floats in 428k).
  What's left is less the cost of one trace than **how many traces, and
  how many entities each one tests**.

## What the engines do (findings, not the answer)

- **Xash3D (our engine), `PM_PlayerTraceExt` (pm_trace.c:793):** every
  movement trace walks the whole list of nearby entities and, for each
  one, builds a hull (a box, a brush model's hull or a monster's hit
  boxes) and runs the full hull walk, even when the line passes nowhere
  near it. There is no bounding-box test first.
- **Quake and GoldSrc's server side (`SV_ClipToLinks`):** a box test
  first (the move's box against the entity's), the hull walk only for
  boxes that overlap. The movement code never got that test.
- **Xash's hit-box hulls (`Mod_HullForStudio`, mod_studio.c:41):** a
  16-slot cache, reused only by the same monster at the same animation
  frame. A crowd of more than 16 monsters, each traced several times a
  frame, can evict its own entries before they're reused.
- **Today's physics engines** (Jolt, PhysX, Bullet; to check against
  their docs, not assumed): a broad phase (a tree or sorted boxes) finds
  the few pairs that can touch, then the exact test runs only on those.
  Query results are often reused within a step.

## The levers (ours), each giving the same game

Every lever below must give the **same results, trace for trace**. Each
gets a check mode that runs the old path and the new one side by side and
counts every difference; it must count 0 before it counts as done, as
`RP_HullCheckBoth` does for the hull walk.

1. **A box test before every entity's hull walk** (the movement traces).
   The trace's swept box (start to end, grown by the player's hull)
   against the entity's box, in the cooked integers. A miss can't hit,
   so it's skipped. Rotated brush entities keep the full walk unless
   their bounding sphere misses. **Expected:** most of the 129-773 entity
   tests a frame skip their hull build and walk.
2. **Hit-box hulls cached per frame for the whole crowd:** the 16 slots
   become one slot per entity per frame (found directly, not by scanning
   all 16). A monster traced five times a frame builds its hit boxes
   once.
3. **The movement traces' entity list built once per move, not per
   trace:** one player move makes several traces in a small area; the
   entities that box can touch are found once and reused.
4. **Autoaim:** a box or cone test in integers before its line trace,
   and the same answer as today. It must never aim differently.
5. **The float helpers left in the hull walk's crossing math** (the mid
   point's float divide and lerp, about 1% of a slow frame). Only if
   1-4 leave it worth doing: the R358 integers already cover most nodes.

What we won't do: think the monsters less often, trace fewer times, or
change hit boxes. Those change the game.

## Step 1: count before building (no change to the game)

Counters added to the kit, measured in the **emulator** (counts don't
depend on timing, so no device run is needed for this step):

- entity tests a frame, and how many of them lever 1's box test would
  skip;
- hit-box hull builds a frame, and the 16-slot cache's hits and misses;
- player moves a frame and traces per move (lever 3);
- autoaim traces a frame (lever 4);
- the client's prediction: how many commands it replays a frame
  (`CL_PredictMovement` made 39% of 428f's memory copies; a local game
  should replay about 1).

Plus run 428k's CPU samples (already on the card, not yet read) for a
second crowd's profile beside 428f's.

## Step 2: build the levers the counts justify, in one kit

Each lever with its check mode (0 differences in the emulator), then
**one device run**: the owner's crowd play again with the levers on,
against 428k's 24.5 fps on average and 16-22 fps in the crowd, with the
CPU sampled to see what the traces cost then.

## What would overturn this

- The counters show most entity tests already overlapping (a tight
  crowd): lever 1 saves little, and lever 2 or the hull walk itself
  leads.
- The cache shows hits already: lever 2 drops.
- The levers together save under 1 ms a slow frame on the device: the
  traces stop being the next lever, and the CPU's model work (bones and
  lighting) leads.

## Built (the owner, 2026-11-27: "Yes, build it")

Step 1's counters went into the kit with lever 1 and its check mode, so
one emulator pass answered both. The counts decided the rest:

| Emulator run | Movement traces a frame | Entity tests | Skipped by the box | Skipped that the walk hits | Hit-box hulls | Commands replayed a prediction |
|---|---|---|---|---|---|---|
| 428d's fight (c2a5f, `-rptraceboxcheck`) | 4 | 41 | 37 | 0 | 0 | 0.8 |
| c1a0, the tram (`-rptraceboxcheck`) | 38 | 683 | 644 | 0 | 0 | 0.5 |
| c1a0, the box on | 38 | 683 | 644 | (not walked) | 0 | 0.5 |

- **Lever 1, built:** the box test before each entity's hull
  (`RP_TraceBoxMiss`, pm_trace.c). 90-94% of the entity tests are skipped,
  and the check mode walked every skipped one: 0 would have hit. The same
  traces and tests with it on as in the check, and c1a0 ends `emu-xash-kit
  OK`. `-rpnotracebox` turns it off, `-rptraceboxcheck` checks it.
- **Lever 2, dropped:** no hit-box hull was asked for in either run; 428f
  had `Mod_HullForStudio` at 0.16% of a slow frame.
- **Lever 3, dropped:** with the box test a skipped entity costs a few
  integer compares; one list a move would save little more.
- **Lever 4, built (part):** autoaim scans every edict slot each frame
  and compared each one's `takedamage` float with the soft float compare
  (89% of the server's float compares in 428f). It now compares the
  float's bits with 2.0f's (`0x40000000`), the same answer for every
  value. Its per-monster maths is unchanged.
- **Prediction:** 0.5-0.8 commands replayed a prediction, so nothing to
  win there; 428f's prediction copies are its fixed state copies, not
  replays.
- **Lever 5, not yet:** the device run first shows what the traces cost
  with levers 1 and 4.
- The box test grew `PM_PlayerTraceExt`, so the engine's SRAM code went 1
  KiB past its three 64 KiB pages; `AngleVectors` (its least sampled
  entry) moved out of `sram-hot.txt`.

Next: the owner's crowd play with these on (run 430a), against 428k's
24.5 fps on average and 16-22 fps in the crowd.

## Run 430a (2026-11-27, the owner's crowd play with levers 1 and 4, 5% volume)

`local/half-life/run430a/` (card log, samples, profile).

| Run | Whole run | Crowd blocks (250 frames) | Slow frames (50 ms+) | Trace functions' own share of a slow frame |
|---|---|---|---|---|
| 428f (before R428 and R430) | 24.8 fps (1,750 frames) | 16.1-21.0 fps | 822, 71 ms on average | 12.3% |
| 428k (levels on) | 24.5 fps (5,750) | 16.1-21.8 fps | | |
| **430a (levels, box test, autoaim)** | **24.8 fps (5,750)** | **15.8-21.4 fps** | **852, 68 ms on average** | **12.0%** |

**What it means:**

- On the X51v the box test skipped 88-95% of the movement traces' entity
  tests (79 of 89 to 599 of 627 a frame), with 0 differences.
- But the movement traces were the smaller part: `RP_HullCheckQ` went
  from 2.3% to 1.8% of a slow frame and the server's float compares
  (autoaim) from 0.5% to 0.1%, about 0.8% in all. That is under 1 ms of
  a 68 ms frame, within the play-to-play noise of the fps.
- What's left is the **server's monster traces**, which the box test
  doesn't reach: `RP_TraceContents` 1.7% (point contents: a monster's
  ground and water checks), `SV_ClipToEntity` 1.3%, `SV_Physics` 1.3%,
  `SV_WaterLinks` 0.8%, autoaim's own loop 1.4%, and the hull walk's
  float helpers.

Results for the owner's ruling: the next trace lever is the server side
(each monster's moves and checks a frame, `SV_Move` and its point tests),
or the next crowd cost (the models' bones and lighting).

## The server's traces (the owner, 2026-11-27: "Server monster traces")

Counted first in the emulator's fight (a frame): 13 server traces looked
at 266 entities and clipped 4 of them exactly; 39 point contents, each a
walk down the world's hull; the water scan looked at 849 entities for 17
that can hold water. Built:

- **The box test before the filters** (`SV_ClipToEntity`): R358's integer
  box test now runs before the group, monster-clip, model and render
  filters. Each of those only answers "no clip", as a box miss does, and
  none changes anything, so the order gives the same answer; when a game
  sets its own filter (`pfnShouldCollide`, Half-Life doesn't), the old
  order stays.
- **The world's point contents remembered within a map**
  (`RP_WorldContents`): the world's hull never changes between map
  loads, so its answer for a point (keyed by the point's exact bits, 512
  slots, emptied at each map) is reused; water entities are still asked
  every time. `-rpwccheck` walks on every hit too and counts differences;
  `-rpnowc` turns it off.

| Emulator run | Point contents a frame | Remembered | Differing |
|---|---|---|---|
| The fight (`-rpwccheck`) | 43 | 37 | 0 |
| c1a0, the tram (`-rpwccheck`) | 130 | 127 | 0 |

c1a0 ran the same movement traces as before (38 a frame, 683 entity
tests) and ended `emu-xash-kit OK`. The device run is R431's next run.

