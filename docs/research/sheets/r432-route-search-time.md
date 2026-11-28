# R432: the monsters' route searches, a frame's time for them and the steps remembered

The owner, 2026-11-28, after run 431b: "keep working until you figure it
out and stop making me do all these pointless test that dont work ...
concentrate more on frame timing and get that smooth ... for no matter
what is on the screen ... rule 0 it ... find a clever way to smooth out
the frame rate with this hardware with clever software". The goal stands:
30-40 fps on average, no frame under 20 fps (50 ms).

ADR-0039 (the port layer and the ports). No device run was made for this
sheet: it is worked from run 431b's log and samples and from the
emulator.

## What is measured (run 431b, [r431-hitches.md](r431-hitches.md))

- 314 frames over 100 ms, 1,801 over 50 ms, 18.2 fps over 4,250 frames.
- The six slowest sampled frames are 287-336 ms. Five of them are 46-56%
  the server's traces plus 25-28% float helpers called from those traces,
  all under `pfnWalkMove`: monsters' **trial steps** (a monster asks "can
  I walk from here to there?" and the engine walks its box along the line
  16 units at a time, each step a hull trace against the world and every
  entity near it, then the ground under its four corners).
- 300 route searches logged (the log's cap) with 146,613 trial steps; 273
  of them one kind: an alien slave's Chase Enemy, 300-480 steps each, the
  same counts repeating (477, 305, 477, 305).
- Frame 332 (337 ms) holds 865 logged steps: about 0.3 ms a step in the
  crowd. R318's budget (300 steps a think) assumed run 317's 0.067 ms.
- R318's budget stops a search only between a detour search's attempts
  (one attempt is 300-480 steps here), each monster has its own 300, a
  search that has stopped three times runs out in one think, and a
  monster put off three frames thinks whatever the frame has cost.

So one blocked chase costs 0.1 to 0.15 s of processor each time it is
tried, several land in a frame, and they are tried again and again.

## What others do (findings, not the answer)

- **Quake, GoldSrc, Xash (the vendor way):** a route search runs whole in
  the think that asks, every trial step worked from nothing. Valve's own
  note in `CheckLocalMove`: "!!!PERFORMANCE - should we try to load
  balance this?" A 1998 PC with an FPU does a step in microseconds.
- **Today's engines** (Unreal's and Unity's navigation, Recast/Detour's
  sliced queries): path queries have a time budget a frame and go on over
  frames; results of static queries are cached and dropped when an
  obstacle moves near them.
- **Half-Life's node graph** would answer a blocked chase cheaply, but
  the game tries the straight walk and eight detours first, and changing
  that order changes the routes monsters take: not done.

## Ours (built)

Two parts. The first makes the work cheaper without changing any answer;
the second bounds what is left by the clock.

1. **A trial step remembered** (engine: `sv_game.c` `RP_StepAsk`,
   `sv_world.c` the changes' map). A check-only step of a walking monster
   is a pure question: the same entity at the same place bit for bit, the
   same yaw, distance, hull and flags, with nothing changed near it, gets
   the same answer. The answer (where it ends, its ground and ground
   flags, the result, the trace the game reads afterwards) is kept in a
   4,096-place table (about 360 KiB) and given back while nothing but the
   monster itself has changed in the step's box since it was worked.
   "Changed" is known exactly, not guessed: a map of 64-unit cells holds
   the serial of the last time any entity was put into or taken out of
   the area lists there (every move of a solid entity does both) or had a
   field the clip filters read change where it stands (checked once a
   frame); a cell also keeps who changed it last, so a monster's own
   trial walk does not forget its own steps. An answer older than two
   seconds is worked again whatever the map says. Flyers, swimmers and
   real moves are worked as ever. `-rpstepcheck` works every remembered
   step too and counts differences (must be 0); `-rpnostep` turns it off.

   Why it beats the vendor way: the blocked chase that repeats with
   nothing changed costs a table lookup a step instead of 0.3 ms.

2. **One window of real time a frame for all route searching** (game:
   `schedule.cpp` `RP_SearchUp`, `monsters.cpp`). Past 8 ms from the
   server frame's start a search stops at the very step it is on, inside
   a trial walk, and the monster keeps: the walk and its place in it (it
   goes on from that step at its next think), the walks of this search
   already finished, and the goal of a search to a moving enemy (for
   three seconds at most). No count of stops: a search is never run out
   in one frame. A think that goes on with a search makes six steps
   whatever the clock says, so every search advances at each think. A
   route's smoothing stops between its points and leaves the rest of the
   route as it is (a good route, smoothed further at the next think).
   `-rpsearchsteps N` (a test) stops after N steps a think whatever the
   clock; `-rpnosearchtime` gives R318's count back.

   Why it beats the vendor way: a frame's cost for route searching is
   bounded by the clock, whatever the monsters want; the same search with
   the same steps, spread over frames instead of frozen in one.

What changes for the player: under a heavy load a monster may take a few
tenths of a second longer to start along a new route. Nothing drawn or
heard changes.

## Emulator checks (rp-v0.35.0, `-rpwalk` on c2a5f, drawing off)

The emulator's chip model stalls on every frame of this kit's drawing (a
TA hang a frame: about 80 frames in 40 s), so the scripted fight could
not exercise this; and its player stands in noclip, which makes no route
search at all (0 steps asked). The scripted walk (`-rpwalk`, god mode,
the player walking through the map's soldiers and aliens) does: the
slaves and soldiers chase him.

| Run | Trial steps in 500 frames | Remembered | Differing (`-rpstepcheck`) |
|---|---|---|---|
| Table of 2,048, stops forced every 12 steps | 9,825 then 6,426 | 26%, 23% | 0 |
| Table of 2,048, the clock's window | 29,464 | 38% (26% more lost their place to another) | 0 |
| Table of 4,096, the clock's window | 19,819 | 38% (8% lost their place; 24% had a change near them or were old) | 0 |

The stops, forced every 12 steps (the hardest case): 95 searches stopped
inside a walk and 84 walks were gone on with from their step, 100 walks
answered from the search's kept ones; the trace shows one slave's
1,191-unit walk going on 192, 384, 576, 768 units over four thinks. Found
and fixed on the way: the walk's start was a reference to the monster's
own origin (which the walk moves), and the monster's look-ahead walk
while moving dropped the kept walk; both made every stopped search start
over.

A moving player is the memory's worst case (every chaser's goal moves and
the player's own cell changes each frame); run 431b's pattern, blocked
chasers repeating one search, is its best.

The emulator's frame times say nothing here (its software renderer draws
with the chip off, and its clock is not the X51v's): what a frame costs
on the X51v is the next device run's to measure.

## What would overturn this

- `-rpstepcheck` counting a difference: the memory is wrong somewhere
  (a field a clip reads that the changes' map does not watch).
- The next crowd run still showing frames of 150 ms and more whose
  samples are trial steps: the window is not holding (a single walk step
  or a forced think costing more than measured).
- Monsters visibly standing about in a crowd: the window is too tight for
  the load, and the steps need to be cheaper still (the entity lists
  gathered once a walk, the next lever).

## Not in this sheet

- **The save's freeze** (1,151 ms, 431b): about 125 ms a file in the file
  system's own card writes, four files. Its fix (the writes spread over
  frames, or fewer of them a file) is R431's next lever.
- **A sentence word's first read in play** (44 in 431b): read once now;
  reading a map's words before play needs the map's list of them.
