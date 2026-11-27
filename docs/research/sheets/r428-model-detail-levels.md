# R428: detail levels for Half-Life's models in crowds (rule 0 sheet, 2026-11-26)

The owner, 2026-11-25: "we also need to do the model fix for when there
are bunch of bad guys on the screen all at once". **Nothing here is built
yet**; this sheet is the plan put to him, after the check below.

## What is measured

- Run 381a (the owner from c2a5f's entrance, 4 min, `scene-parts.txt`):
  least squares over 228 seconds, ~2.4 ms of render a 1,000 model words
  and ~0 a 1,000 world words; the slowest renders (100-220 ms) had
  14,000-38,000 model words. Models' correlation with render ms 0.47, the
  world's 0.24.
- Run 376a (the fixed fight on c2a5f: 19 soldiers, 4 alien slaves, an
  alien grunt, hands-free, the same frames every run): frames 1-250 in
  9,074 ms (27.5 fps), 110 model meshes a frame.
- Not yet measured: how much of a model's cost goes away when it has
  fewer triangles. `-rphalfmodels` (32a400e2) drops every other triangle
  of every model but the weapon in the hands (the models show holes: a
  test of the cost only). The check below answers it.

## Measured since (2026-11-26, runs 428a-428e)

- `-rphalfmodels` works (it now counts what it drops: 331 a frame in the
  emulator's walk), but the scripted fight sends only ~180 model
  triangles a frame from its own spot (run 428c), and the crowd did not
  come to run 381a's start spot either (run 428d): A/B by halving there
  measures nothing.
- **The cost of a model word, measured directly** (runs 428d and 428e:
  the same fixed fight, normal culling against `+rp_cull 0`, every model
  triangle sent): ~22,500 more model words a frame cost ~6 ms, **~0.27
  ms a 1,000 words**, both halves of the fight. Run 381a's ~2.4 ms was a
  correlation: its slow seconds had something else as well.
- So the detail levels below would save ~2.7 ms a frame on a
  20,000-word crowd (~8% at 30 fps), plus the CPU's per-vertex work the
  cull test does not reach. **Owner's ruling asked:** build them for that,
  or first sample the CPU in his own crowd play to find what made 381a's
  100-220 ms seconds.

## The owner's ruling and the PC simplifier (2026-11-26)

Run 428f (his crowd play, CPU sampled) found no single cause: model
drawing and lighting 15.7% of a slow crowd frame, collision traces 10.8%,
helpers 21%. **The owner: "Both, models first"** (traces: R430). Built:
`tools/mdllod/` (`mdl.py` reads version 10 models and poses them at any
sequence frame; `simplify.py` makes the levels; `render.py` and
`mockup.py` draw the pictures). Three findings changed the design while
it was built (rule 0, each measured on the grunt):

- **The textbook quadric order is the wrong order here.** It knows
  nothing of the skin: its first collapse on the grunt's body already
  shifted the texture 0.6 units. The collapses are ordered instead by the
  error each one measures: every original corner and triangle centre
  tracked on a live triangle of its own chart (Hoppe's progressive
  meshes), its distance and its texture's shift in model units.
- **Locking seams and creases (the textbook) leaves nothing to cut:** the
  gun is creases everywhere (94 of 94 vertices locked: 0 collapses), the
  body 118 of 261. Wedge collapses (Hoppe 1996) slide a vertex along the
  seam or crease between its two wedges: now 0 locked on the gun and 8
  on the body (the open outlines where parts join).
- **One pose is not enough:** triangles across a joint bend with the pose.
  Cut on the standing pose, the body reaches 270 triangles at 2 units, but
  measured over 12 poses from every sequence its error is 3.6. The
  collapse cost now takes the largest error over all 12 poses, and
  each level is measured again over them.

The grunt's levels (error measured over 12 poses, model units; a unit is
an inch):

| Part | Full | Levels (triangles at error) |
|---|---|---|
| body | 490 | 486 at 0.23, 450 at 0.94, 320 at 1.99, 236 at 3.26 |
| head | 61 | 57 at 0.36, 47 at 0.73, 29 at 1.82, 21 at 3.71 |
| gun | 180 | 170 at 0.22, 166 at 0.81, 154 at 1.57, 148 at 3.11 |

The mock-ups (`local/half-life/r428-mockups/`: the owner's own game
files, not in the repo): the grunt mid-run, full against the level the
half-pixel rule picks, at the X51v's pixels, with the difference x8:

| Distance | Triangles sent | Fewer | Pixels that differ |
|---|---|---|---|
| 25 ft | 713 of 731 | 2% | 6 of 1,342 (texel picks at sub-pixel shifts) |
| 50 ft | 699 of 731 | 4% | 8 of 342 |
| 100 ft | 633 of 731 | 13% | 11 of 87 |
| 200 ft | 405 of 731 | 45% | 15 of 23 (the grunt is 10 pixels tall) |

The fight's aliens: the alien slave (504 triangles) keeps all 504 to
100 ft and 472 at 200 ft (its first level is already at 1.95 units);
the alien grunt (822) keeps 806 at 25 ft, 776 at 50 ft, 734 at 100 ft
and 668 at 200 ft (2-19% fewer).

**What it means:** Half-Life's models are already low-poly, so the
half-pixel rule cuts little at fighting distance (2-4% at 25-50 ft) and
a lot only far away. The gain on a crowd frame depends on how far its
enemies stand: all at 25-50 ft, about 0.5% of the frame; a crowd spread
to 100-200 ft, a few percent. That is far below the ~8-10% this sheet
estimated from halving.

## The device side (the owner, 2026-11-26: "Yes, build it")

Built:

- **The card file in the kit.** `cargo xtask xash-kit` runs
  `tools/mdllod/pack.py --kit` into `target/mdllod`.
  - It covers every model part of 150 triangles or more, except the
    weapons in the hands (`v_*.mdl`).
  - A level is kept only if it sends fewer corners than the finer one
    before it.
  - Each level is new strips in the game's own command form.
  - The result: 74 models, 91 parts, 298 levels, 1.2 MiB.
  - The kit checks the file the way the game reads it
    (`mdllod_checked`) and copies it as `rp-xash/mdl-lod.bin` through
    drive mode.
- **Caching.** The first build took 69 minutes over the card reader,
  every part made in parallel. Later builds reuse the parts by hash.
  - The cache key covers what makes a part (`mdl.py`, `simplify.py`,
    `parts.py`), not `pack.py`, which only lays the parts out.
- **The pick in ref_rp** (`RP_StudioLod`, called from
  `R_StudioDrawPoints` in the engine patch). Per part, each frame, it
  takes the coarsest level whose error is under half a pixel at the
  part's nearest depth.
  - Integers only: depth > 2 × error × xscale.
  - The level replaces only the mesh's triangle commands.
- **Guard tests.** `tools/mdllod/selftest.py` has 7, run before every
  pack. `xtask` checks the file's layout and where it lands on the card.

The emulator found three faults before any device run:

1. **The model's header length can't identify it on the X51v.** The
   low-memory engine cuts the texture data and rewrites `length`
   (`Mod_MaybeTruncateStudioTextureData`), and it does the same when it
   merges a t.mdl. Every model came out "not the one measured".
   - Fix: a shape key. FNV-1a over the header's bone, sequence and
     body-part counts and offsets, which neither texture handling
     touches. The packer and the game compute the same key, and a guard
     test covers it.
2. **The game's name search set its upper bound before the file was
   opened.** The first model looked up (the grunt) was never found.
3. **The emulator check ran without the 2700G** (`+rp_emit 2`), so the
   pick was never called. Device kits name it in their extra words, as
   run 428d did.

Then, in the emulator:

| Run | What | Result |
|---|---|---|
| Run 428d's fight spot (c2a5f, `-rpfight`) | levels picked by distance | 3 parts a frame, all whole: the farthest stood 157 units from its nearest point, and its first level needs 1,250 (the alien slave's 1.95-unit level × 2 × xscale 320). The pick is right: the enemies there are close. |
| The same, `-rplodcoarse` | every part at its coarsest level (a check switch, not play) | 2 parts a frame at level 2, 0 refused, 0 lazy corners unfilled. The run log fills with the emulator's TA hangs, which happen under `-rpfight` before any level is used (run 3: 83 hangs). |
| c1a0 (the tram), `+rp_emit 2 -rplodcoarse` | the whole run | `emu-xash-kit OK`, the program returned 0; 5 parts a frame at level 4+, 0 refused |
| c1a0, `+rp_emit 2` | levels picked by distance | `emu-xash-kit OK`; 2 parts a frame at level 1 and 2 at level 2 (the farthest 600 units out, its first level from 316), 3 with no level (parts under 150 triangles), 0 refused |

The emulator's frame rate and pictures say nothing about the X51v: its
TA never finishes, so the 2700G's picture is not drawn there. Whether the
levels look the same and save time is the device run's question.

**The device run:** run 428d's fight at the crowd spot, twice in one kit:
A with levels on, B with `-rpnomodellod`. Then the owner's crowd play from
381a's start (as run 428f) with levels on, for the crowd's slow frames
against 428f's 16-21 fps.

**Runs 428g and 428h (2026-11-27, the X51v, one kit, hands-free):** run
428d's fight at its start spot. A had the levels on (428g); B had
`-rpnomodellod` (428h).

| Run | Frames 1-250 | Frames 251-500 | Slowest frame | Levels |
|---|---|---|---|---|
| 428d (2026-11-26, before R428) | 7,592 ms (32.9 fps) | 6,464 ms | | |
| 428g, A: levels on | 7,718 ms (32.3 fps) | 6,491 ms (38.5 fps) | frame 101: 173 ms | 3 parts a frame, all whole (the farthest 158 units from its nearest point, its first level from 1,250); 6 models' levels read |
| 428h, B: `-rpnomodellod` | 7,610 ms (32.8 fps) | 6,480 ms (38.5 fps) | frame 101: 89 ms | |

**What it means:**

- At this spot no level is used. The enemies stand within about 160
  units (13 ft), and the alien slave's first level starts at about
  100 ft, so the device picks whole models, as the emulator did.
- A ran 108 ms slower over frames 1-250, and frame 101 accounts for 84
  ms of it (173 ms against 89). Frame 101 is when a new model first
  draws: A read that model's levels from the card in the middle of the
  fight. The other 249 frames differ by about 0.1 ms a frame, within
  run-to-run noise.
- Frames 251-500 are the same within 11 ms.

**Fixed:** `RP_LodPreload` reads every precached studio model's levels
at the new map, while the map loads. The cache now holds a whole map
(256 slots, 13 KiB), and each map frees the last map's chunks.

- Emulator, c1a0: all 74 studio models looked up during the load; 20
  models' levels read (238 KiB of heap) in 192 ms of emulated time.
- The same picks as before (4 parts a frame at levels 1-2), 0 refused,
  `emu-xash-kit OK`.

**Run 428i (A2, 2026-11-27, the X51v, the same kit with the fix, levels
on):** frames 1-250 7,648 ms (32.6 fps), frames 251-500 6,491 ms (38.5
fps); frame 101 took 91 ms (B 89, 428g 173). The map's load read 22 of
its 80 studio models' levels (245 KiB of heap) in 498 ms. Against B's
7,610 ms the difference is 38 ms over 250 frames (0.15 ms a frame), within
run-to-run noise (428d 7,592). The fix works: the levels no longer cost a
frame in play. The memory cost is 245 KiB a map while the map is loaded,
plus about half a second of load time.

Next: the saving itself needs a crowd farther away than the fight's spot:
the owner's crowd play from 381a's start, as run 428f, with levels on.

## The check (one kit, two hands-free runs, ~4 min each with the load)

| Run | Line | Answers |
|---|---|---|
| A | `-rpfight` | the fight with every map's PVRTC file (R429) against 376a's 9,074 ms |
| B | `-rpfight -rphalfmodels` | the fight with half the models' triangles sent |

If B is not clearly faster than A in the fight's first 250 frames, the
triangle count is not the crowd's cost, and the plan below is the wrong
lever (the cost is then per model or per bone: R428 turns to those).
Note: `-rphalfmodels` still lights and places every corner on the CPU;
real detail levels also cut those, so B understates the gain.

## The lever: screen-error detail levels

| | What it does |
|---|---|
| GoldSrc (1998) | one mesh a model, drawn whole at every distance; the bodygroups only swap parts |
| Windows Mobile ports / Dell | the same (no ports of their own) |
| Source (2004), the textbook | an artist's 2-4 levels a model, switched at set distances (`$lod 25` etc.): a visible pop at each switch, and distances tuned per model by hand |
| Today (Nanite, meshoptimizer) | levels made by quadric-error simplification with a measured error bound, the level picked each frame by its error on the screen (under a pixel: no pop) |
| **Ours** | Each Half-Life model simplified **on the PC** (quadric error, Garland-Heckbert): edges collapsed only between corners bound to the **same bone**, never across a texture seam or a part's outline, so animation and skins stay exact; each level's largest distance from the original surface (its Hausdorff error, in model units) measured and stored. Each frame, per model: error x scale x the view's pixels a unit at its depth, the coarsest level under **half a pixel** chosen: one multiply and compare a model. The levels in one card file keyed like `tex-pvrtc.bin` (R429: built by the kit, by hash). |
| Why ours wins | no artist work and no distances to tune (the error picks the level); under half a pixel the outline can't move a pixel, so no pop and no visible change (the owner's agreed look stays); a far soldier a few dozen pixels tall keeps only the triangles that change its outline by half a pixel (how many: the PC's error report, step 2); it cuts the CPU's corner work (lighting, placing) as well as the 2700G's words, which `-rphalfmodels` does not |
| Old way | `-rpnomodellod` (every model whole, as today) |
| What overturns it | run B not faster than A; or the crowd's renders with levels not faster than without in the same kit; or any picture difference the owner sees at the same game frame (the fight's fixed frames give pictures to compare) |

## Mock-ups before building

With the levels made on the PC, the owner gets side-by-side pictures of
the soldiers at the distances the fight shows them (full, the level the
half-pixel rule picks, their difference x8), drawn by the same PC renderer
that measures the error, before any device code is written.

## Steps (after the owner's go on this sheet)

1. Run A and B (above); the result in R428 with what it means.
2. If B wins: the PC simplifier (`tools/mdllod/`), its error report per
   model, and the mock-up pictures to the owner.
3. On his go: the card file in the kit, the per-frame pick in ref_rp, and
   a fight run with and without (`-rpnomodellod`).

**Run 428j (2026-11-27, 428f's play line with levels on):** no button
reached the game in its 4 minutes (no `in_rp` line, where 428f has them),
so the player stayed at the start spot: 9,750 frames at 42.3 fps, the
slowest 44 ms, no level used. Not a crowd result; the crowd play is to be
run again with the steps given first.

**Run 428k (2026-11-27, the owner's crowd play with levels on, the steps
given first):** 5,750 frames in 234 seconds, 24.5 fps on average (428f:
24.8 over its 1,750 frames). In the crowd the 250-frame blocks ran
16.1-21.8 fps (428f: 16.1-21.0). Each play differs, so this is not like
for like, but there is no gain to see.

The levels' own counters say why: of the 2-12 model parts drawn a frame,
at most 1 was drawn at a level. The rest were too near, or belonged to
models under 150 triangles, which have no levels. Enemies did stand far
away (up to 1,639 units, about 136 ft), so the pick worked; Half-Life's
models are too light for levels to remove much. The crowd's cost is per
enemy on the CPU (428f's profile: drawing and lighting 16%, traces and
physics 11%, float helpers 21%), not triangles.

Results for the owner's ruling: keep the levels (they cost nothing in
play now, and 245 KiB a map) or take them out; and which crowd lever is
next: R430's traces, or the far enemies' bones and lighting done less
often.
