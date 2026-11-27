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
